//! Direct GigaAM v3 ONNX inference, bypassing the `transcribe-rs` crate.
//!
//! `transcribe-rs` hard-pins `ort = "=2.0.0-rc.12"`, which has a confirmed
//! deadlock bug (fixed upstream in `ort` 2.0.0-rc.13: "Don't deadlock when
//! `load-dynamic` fails.") in the dylib-loading path we depend on for
//! Parakeet/VAD. Since GigaAM's own ONNX graph is a single CTC encoder with
//! no exotic pre/post-processing, it's cheaper to talk to `ort` directly here
//! (matching the crate version used everywhere else in this app) than to
//! carry a second, pinned-to-a-buggy-version copy of the runtime.
//!
//! Vocab loading and SentencePiece detokenization below (and the mel
//! spectrogram and CTC decode now in `ru_meet_audio`) are ported from `transcribe-rs` (MIT licensed):
//! <https://github.com/cjpais/transcribe-rs/blob/main/src/onnx/gigaam/mod.rs>
//! and its sibling `features/mel.rs`, `decode/{ctc,tokens,sentencepiece}.rs>`.

use anyhow::{anyhow, Result};
use ort::inputs;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::TensorRef;
use ort::{ortsys, AsPointer};
use ru_meet_audio::ctc::{ctc_greedy_decode, CtcEmission};
use ru_meet_audio::mel::{compute_mel, MelConfig};
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::path::Path;
use std::{ptr, slice};

#[cfg(windows)]
use ort::ep::directml::DMLSessionBuilderExt;
#[cfg(target_os = "macos")]
use ort::ep::{coreml::ComputeUnits, CoreML, CPU};
#[cfg(windows)]
use ort::ep::{DirectML, CPU};

#[derive(Debug, Clone, PartialEq)]
pub struct ProviderAssignment {
    pub provider: String,
    pub node_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AcceleratorKind {
    DirectMl,
    CoreMl,
}

impl AcceleratorKind {
    fn provider_name(self) -> &'static str {
        match self {
            Self::DirectMl => "DmlExecutionProvider",
            Self::CoreMl => "CoreMLExecutionProvider",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::DirectMl => "GPU (DirectML)",
            Self::CoreMl => "CoreML",
        }
    }

    fn hybrid_label(self) -> &'static str {
        match self {
            Self::DirectMl => "GPU + CPU",
            Self::CoreMl => "CoreML + CPU",
        }
    }
}

#[cfg(test)]
mod word_timing_tests {
    use super::*;


    #[test]
    fn ctc_sentencepiece_joins_russian_subwords_and_keeps_punctuation_out_of_timing() {
        let vocab = ["▁Нач", "инаем", "?", "<unk>", "▁«", "Да", "».", "▁Дальше"].map(str::to_owned);
        let emissions: Vec<_> = [1, 4, 7, 8, 9, 10, 12, 14]
            .into_iter()
            .enumerate()
            .map(|(id, frame)| CtcEmission {
                id: id as i64,
                first_frame: frame,
                end_frame: frame + 1,
            })
            .collect();
        let result = sentencepiece_result(&emissions, &vocab, 0.04, 0.01, 1.0);
        assert_eq!(result.text, "Начинаем? «Да». Дальше");
        assert_eq!(result.words.len(), 3);
        let yes = &result.words[1];
        assert_eq!(
            &result.text[yes.byte_start..result.words[2].byte_start],
            "«Да». "
        );
        assert!((yes.start - 0.39).abs() < 1e-9);
        assert!((yes.end - 0.43).abs() < 1e-9);
    }

    #[test]
    fn first_token_at_frame_zero_moves_to_its_word_continuation() {
        // Real emissions for "Вот." after 0.3 s of leading silence.
        let vocab = ["▁В", "о", "т", ".", "▁Да"].map(str::to_owned);
        let emission = |id, frame| CtcEmission {
            id,
            first_frame: frame,
            end_frame: frame + 1,
        };
        let result = sentencepiece_result(
            &[
                emission(0, 0),
                emission(1, 10),
                emission(2, 14),
                emission(3, 26),
            ],
            &vocab,
            0.04,
            0.01,
            1.08,
        );
        assert_eq!(result.text, "Вот.");
        assert!((result.words[0].start - 0.35).abs() < 1e-9);
        // A single-token first word has no continuation to go by.
        let result =
            sentencepiece_result(&[emission(4, 0), emission(0, 10)], &vocab, 0.04, 0.01, 1.0);
        assert_eq!(result.words[0].start, 0.0);
    }
}

/// Which execution provider(s) ONNX Runtime assigned the loaded graph to.
/// This is read after graph partitioning via `Session_GetEpGraphAssignmentInfo`;
/// successful accelerator registration alone is deliberately not treated as use.
#[derive(Debug, Clone, PartialEq)]
pub enum ActiveProvider {
    Accelerated {
        accelerator: AcceleratorKind,
        assignments: Vec<ProviderAssignment>,
    },
    Hybrid {
        accelerator: AcceleratorKind,
        assignments: Vec<ProviderAssignment>,
    },
    Cpu {
        reason: Option<String>,
        assignments: Vec<ProviderAssignment>,
    },
    Unknown {
        reason: String,
        assignments: Vec<ProviderAssignment>,
    },
}

impl ActiveProvider {
    pub fn label(&self) -> &'static str {
        match self {
            ActiveProvider::Accelerated { accelerator, .. } => accelerator.label(),
            ActiveProvider::Hybrid { accelerator, .. } => accelerator.hybrid_label(),
            ActiveProvider::Cpu { .. } => "CPU",
            ActiveProvider::Unknown { .. } => "Unknown",
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            ActiveProvider::Cpu { reason, .. } => reason.as_deref(),
            ActiveProvider::Hybrid { .. } => Some("Some graph operations fell back to CPU"),
            ActiveProvider::Unknown { reason, .. } => Some(reason),
            ActiveProvider::Accelerated { .. } => None,
        }
    }

    pub fn assignments(&self) -> &[ProviderAssignment] {
        match self {
            ActiveProvider::Accelerated { assignments, .. }
            | ActiveProvider::Hybrid { assignments, .. }
            | ActiveProvider::Cpu { assignments, .. }
            | ActiveProvider::Unknown { assignments, .. } => assignments,
        }
    }

    pub(crate) fn from_assignments(
        assignments: Vec<ProviderAssignment>,
        intended_accelerator: Option<AcceleratorKind>,
        registration_error: Option<String>,
    ) -> Self {
        let assigned_accelerator = [AcceleratorKind::DirectMl, AcceleratorKind::CoreMl]
            .into_iter()
            .find(|kind| {
                assignments.iter().any(|item| {
                    item.node_count > 0 && item.provider.eq_ignore_ascii_case(kind.provider_name())
                })
            });
        let accelerator_nodes = assigned_accelerator
            .map(|kind| {
                assignments
                    .iter()
                    .filter(|item| item.provider.eq_ignore_ascii_case(kind.provider_name()))
                    .map(|item| item.node_count)
                    .sum::<usize>()
            })
            .unwrap_or(0);
        let cpu_nodes = assignments
            .iter()
            .filter(|item| item.provider.eq_ignore_ascii_case("CPUExecutionProvider"))
            .map(|item| item.node_count)
            .sum::<usize>();

        match (assigned_accelerator, accelerator_nodes > 0, cpu_nodes > 0) {
            (Some(accelerator), true, false) => Self::Accelerated {
                accelerator,
                assignments,
            },
            (Some(accelerator), true, true) => Self::Hybrid {
                accelerator,
                assignments,
            },
            (None, false, true) => Self::Cpu {
                reason: registration_error.or_else(|| {
                    intended_accelerator.map(|accelerator| {
                        format!(
                            "{} was requested, but ONNX Runtime assigned all {cpu_nodes} graph operations to CPU",
                            accelerator.label()
                        )
                    })
                }),
                assignments,
            },
            _ => Self::Unknown {
                reason: "ONNX Runtime returned no recognized accelerator or CPU graph assignments"
                    .to_string(),
                assignments,
            },
        }
    }
}

pub(crate) fn read_provider_assignments(session: &Session) -> Result<Vec<ProviderAssignment>> {
    let mut subgraphs_ptr: *const *const ort::sys::OrtEpAssignedSubgraph = ptr::null();
    let mut subgraph_count = 0usize;
    ortsys![unsafe Session_GetEpGraphAssignmentInfo(
        session.ptr(),
        &mut subgraphs_ptr,
        &mut subgraph_count
    )?];

    if subgraph_count > 0 && subgraphs_ptr.is_null() {
        return Err(anyhow!(
            "ONNX Runtime returned a null graph-assignment list with {subgraph_count} entries"
        ));
    }

    let subgraphs = if subgraph_count == 0 {
        &[][..]
    } else {
        // The pointers and strings are owned by the session. We copy all data
        // while the session is alive and never expose the borrowed pointers.
        unsafe { slice::from_raw_parts(subgraphs_ptr, subgraph_count) }
    };
    let mut totals = BTreeMap::<String, usize>::new();

    for &subgraph in subgraphs {
        if subgraph.is_null() {
            return Err(anyhow!("ONNX Runtime returned a null assigned subgraph"));
        }

        let mut provider_ptr = ptr::null();
        ortsys![unsafe EpAssignedSubgraph_GetEpName(subgraph, &mut provider_ptr)?];
        if provider_ptr.is_null() {
            return Err(anyhow!(
                "ONNX Runtime returned an assigned subgraph without a provider name"
            ));
        }
        let provider = unsafe { CStr::from_ptr(provider_ptr) }
            .to_string_lossy()
            .into_owned();

        let mut nodes_ptr: *const *const ort::sys::OrtEpAssignedNode = ptr::null();
        let mut node_count = 0usize;
        ortsys![unsafe EpAssignedSubgraph_GetNodes(
            subgraph,
            &mut nodes_ptr,
            &mut node_count
        )?];
        *totals.entry(provider).or_default() += node_count;
    }

    let mut assignments = totals
        .into_iter()
        .map(|(provider, node_count)| ProviderAssignment {
            provider,
            node_count,
        })
        .collect::<Vec<_>>();
    assignments.sort_by_key(|item| {
        if item.provider.eq_ignore_ascii_case("DmlExecutionProvider") {
            0
        } else if item.provider.eq_ignore_ascii_case("CPUExecutionProvider") {
            1
        } else {
            2
        }
    });
    Ok(assignments)
}

/// Preferred precision for ONNX model loading. Selects which model file
/// variant to load; falls back to FP32 (`model.onnx`) if the requested
/// variant isn't present on disk.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Quantization {
    #[default]
    FP32,
    FP16,
    Int8,
    Int4,
}

fn resolve_model_path(dir: &Path, name: &str, quantization: &Quantization) -> std::path::PathBuf {
    let suffix = match quantization {
        Quantization::FP32 => None,
        Quantization::FP16 => Some("fp16"),
        Quantization::Int8 => Some("int8"),
        Quantization::Int4 => Some("int4"),
    };

    if let Some(suffix) = suffix {
        let path = dir.join(format!("{}.{}.onnx", name, suffix));
        if path.exists() {
            return path;
        }
        log::warn!(
            "{} model not found at {}, falling back to {}.onnx",
            suffix,
            path.display(),
            name
        );
    }

    dir.join(format!("{}.onnx", name))
}

/// Options for transcription. GigaAM v3 is a single-language (Russian),
/// non-streaming acoustic model, so it has nothing to configure per-call;
/// this only exists so call sites can stay written against a options-style
/// API like the other engines.
#[derive(Debug, Clone, Default)]
pub struct TranscribeOptions;

#[derive(Debug, Clone)]
pub struct TranscriptionResult {
    pub text: String,
    pub words: Vec<crate::audio::word_timing::WordTiming>,
}

// ---- Vocab loading (ported from transcribe-rs `decode/tokens.rs`) --------

/// Load a vocabulary file where each line is `token id`.
///
/// Returns a Vec indexed by token ID, and the blank token index.
/// Replaces `▁` (U+2581) with space in token strings.
fn load_vocab(path: &Path) -> Result<(Vec<String>, Option<i32>)> {
    let content = std::fs::read_to_string(path)?;

    let mut max_id = 0;
    let mut tokens_with_ids: Vec<(String, usize)> = Vec::new();
    let mut blank_idx: Option<i32> = None;

    for line in content.lines() {
        let parts: Vec<&str> = line.trim_end().split(' ').collect();
        if parts.len() >= 2 {
            let token = parts[0].to_string();
            if let Ok(id) = parts[1].parse::<usize>() {
                if token == "<blk>" {
                    blank_idx = Some(id as i32);
                }
                tokens_with_ids.push((token, id));
                max_id = max_id.max(id);
            }
        }
    }

    let mut vocab = vec![String::new(); max_id + 1];
    for (token, id) in tokens_with_ids {
        vocab[id] = token.replace('\u{2581}', " ");
    }

    log::info!("Loaded {} vocab tokens from {:?}", vocab.len(), path);
    Ok((vocab, blank_idx))
}

// ---- SentencePiece detokenization (ported from `decode/sentencepiece.rs`) -

/// v3-e2e-ctc uses two time-axis convolutions with stride 2, kernel 5,
/// symmetric padding 2. Output length is ceil(mel_frames / 4).
const ENCODER_STRIDE: usize = 4;

fn sentencepiece_result(
    emissions: &[CtcEmission],
    vocab: &[String],
    frame_seconds: f64,
    first_center: f64,
    duration: f64,
) -> TranscriptionResult {
    let mut emissions = emissions.to_vec();
    // The model emits a clip's first token at encoder frame 0 even after
    // leading silence ("В" at 0, "о" at 10 for a word spoken at ~0.4 s), which
    // stretched the first word back to the clip start. When the same word
    // continues later, place that token just before its continuation.
    if let [first, next, ..] = emissions.as_mut_slice() {
        let continues = vocab.get(next.id as usize).is_some_and(|token| {
            !token.starts_with('\u{2581}') && token.chars().any(char::is_alphanumeric)
        });
        if first.first_frame == 0 && first.end_frame == 1 && next.first_frame > 1 && continues {
            first.first_frame = next.first_frame - 1;
            first.end_frame = next.first_frame;
        }
    }
    let pieces: Vec<_> = emissions
        .iter()
        .filter_map(|emission| {
            let token = vocab.get(emission.id as usize)?.as_str();
            if token == "<unk>" {
                return None;
            }
            let start =
                (first_center + (emission.first_frame as f64 - 0.5) * frame_seconds).max(0.0);
            let end = first_center + (emission.end_frame as f64 - 0.5) * frame_seconds;
            Some((token.replace('\u{2581}', " "), start, end))
        })
        .collect();
    let raw: String = pieces.iter().map(|(piece, _, _)| piece.as_str()).collect();
    let text = raw.trim().replace(" '", "'");
    let words = crate::audio::word_timing::words_from_pieces(
        &text,
        pieces
            .iter()
            .map(|(piece, start, end)| (piece.as_bytes(), *start, *end)),
        duration,
        true,
    )
    .unwrap_or_default();
    TranscriptionResult { text, words }
}

// ---- Model ------------------------------------------------------------

pub struct GigaAMModel {
    session: Session,
    mel_config: MelConfig,
    vocab: Vec<String>,
    blank_idx: i64,
    active_provider: ActiveProvider,
}

impl GigaAMModel {
    pub fn load(model_dir: &Path, quantization: &Quantization) -> Result<Self> {
        let model_path = resolve_model_path(model_dir, "model", quantization);
        let vocab_path = model_dir.join("vocab.txt");

        if !model_path.exists() {
            return Err(anyhow!(
                "GigaAM model not found at {}",
                model_path.display()
            ));
        }
        if !vocab_path.exists() {
            return Err(anyhow!(
                "GigaAM vocab not found at {}",
                vocab_path.display()
            ));
        }

        log::info!("Loading GigaAM model from {:?}...", model_path);
        let mut builder = Session::builder()
            .map_err(|error| anyhow!("failed to create GigaAM ONNX session: {error}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|error| anyhow!("failed to configure GigaAM ONNX session: {error}"))?
            .with_config_entry("session.record_ep_graph_assignment_info", "1")
            .map_err(|error| {
                anyhow!("failed to enable GigaAM provider assignment reporting: {error}")
            })?;

        // Windows only: try DirectML first, CPU is always appended as the
        // fallback `ort`/onnxruntime falls back to automatically per-graph if
        // DirectML doesn't register or can't run a given operator (this int8
        // model uses dynamic quantization ops DirectML doesn't support, so
        // partial/total CPU fallback for THIS model specifically is expected).
        #[cfg(windows)]
        let (intended_accelerator, registration_error) = {
            builder = builder
                .with_execution_providers([DirectML::default().build(), CPU::default().build()])
                .map_err(|error| {
                    anyhow!("failed to configure GigaAM execution providers: {error}")
                })?;
            match builder.dml_device() {
                Some(Ok(_)) => (Some(AcceleratorKind::DirectMl), None),
                Some(Err(error)) => (Some(AcceleratorKind::DirectMl), Some(error.to_string())),
                None => (
                    Some(AcceleratorKind::DirectMl),
                    Some("DirectML is not supported in this build of ONNX Runtime".to_string()),
                ),
            }
        };

        #[cfg(target_os = "macos")]
        let (intended_accelerator, registration_error) = {
            let cache_dir = model_dir.join("coreml-cache");
            std::fs::create_dir_all(&cache_dir).map_err(|error| {
                anyhow!(
                    "failed to create GigaAM CoreML cache {}: {error}",
                    cache_dir.display()
                )
            })?;
            builder = builder
                .with_execution_providers([
                    CoreML::default()
                        .with_compute_units(ComputeUnits::All)
                        .with_subgraphs(true)
                        .with_model_cache_dir(cache_dir.to_string_lossy())
                        .build(),
                    CPU::default().build(),
                ])
                .map_err(|error| {
                    anyhow!("failed to configure GigaAM CoreML execution provider: {error}")
                })?;
            (Some(AcceleratorKind::CoreMl), None)
        };

        #[cfg(not(any(windows, target_os = "macos")))]
        let (intended_accelerator, registration_error) = (None, None);

        let session = builder.commit_from_file(&model_path).map_err(|error| {
            anyhow!(
                "failed to load GigaAM model {}: {error}",
                model_path.display()
            )
        })?;
        let active_provider = match read_provider_assignments(&session) {
            Ok(assignments) => ActiveProvider::from_assignments(
                assignments,
                intended_accelerator,
                registration_error,
            ),
            Err(error) => ActiveProvider::Unknown {
                reason: format!("Could not read ONNX Runtime graph assignments: {error}"),
                assignments: Vec::new(),
            },
        };
        log::info!("GigaAM execution mode: {}", active_provider.label());
        for assignment in active_provider.assignments() {
            log::info!(
                "GigaAM graph assignment: {} -> {} operations",
                assignment.provider,
                assignment.node_count
            );
        }
        if let Some(reason) = active_provider.reason() {
            log::info!("GigaAM execution details: {reason}");
        }

        let (vocab, blank_idx) = load_vocab(&vocab_path)?;
        let blank_idx = blank_idx.unwrap_or(vocab.len() as i32) as i64;

        log::info!(
            "Loaded vocabulary with {} tokens, blank_idx={}",
            vocab.len(),
            blank_idx
        );

        let mel_config = MelConfig {
            sample_rate: 16000,
            num_mels: 64,
            n_fft: 320,
            hop_length: 160,
            f_min: 0.0,
            f_max: Some(8000.0),
        };

        Ok(Self {
            session,
            mel_config,
            vocab,
            blank_idx,
            active_provider,
        })
    }

    /// Which execution provider this loaded session is actually running on.
    pub fn active_provider(&self) -> &ActiveProvider {
        &self.active_provider
    }

    pub fn transcribe(
        &mut self,
        samples: &[f32],
        _options: &TranscribeOptions,
    ) -> Result<TranscriptionResult> {
        if samples.len() < self.mel_config.n_fft {
            return Ok(TranscriptionResult {
                text: String::new(),
                words: Vec::new(),
            });
        }

        // 1. Compute mel spectrogram [frames, mels]
        let mel = compute_mel(samples, &self.mel_config);
        let time_steps = mel.shape()[0];

        // 2. Prepare input tensors: features [1, n_mels, time], feature_lengths [1].
        // ONNX model expects [1, mels, time], so transpose then add batch dim.
        let features = mel.t().to_owned().insert_axis(ndarray::Axis(0)); // [1, 64, T]
        let features_dyn = features.into_dyn();
        let feature_lengths = ndarray::arr1(&[time_steps as i64]).into_dyn();

        // 3. Run ONNX forward pass
        let t_features = TensorRef::from_array_view(features_dyn.view())?;
        let t_lengths = TensorRef::from_array_view(feature_lengths.view())?;
        let outputs = self.session.run(inputs! {
            "features" => t_features,
            "feature_lengths" => t_lengths,
        })?;

        // 4. Extract log_probs [1, T', vocab_size]
        let log_probs = outputs[0].try_extract_array::<f32>()?;
        let log_probs = log_probs.to_owned().into_dimensionality::<ndarray::Ix3>()?;

        // 5. CTC greedy decode
        let num_frames = log_probs.shape()[1];
        let emissions = ctc_greedy_decode(&log_probs.view(), num_frames, self.blank_idx);
        let sample_rate = f64::from(self.mel_config.sample_rate);
        let mut result = sentencepiece_result(
            &emissions,
            &self.vocab,
            (self.mel_config.hop_length * ENCODER_STRIDE) as f64 / sample_rate,
            self.mel_config.n_fft as f64 / (2.0 * sample_rate),
            samples.len() as f64 / sample_rate,
        );
        if num_frames != time_steps.div_ceil(ENCODER_STRIDE) {
            log::warn!(
                "Unexpected GigaAM encoder length: {num_frames} for {time_steps} mel frames"
            );
            result.words.clear();
        }
        Ok(result)
    }
}
