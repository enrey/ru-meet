//! Speech synthesis with Qwen3-TTS, run through llama.cpp's `llama-tts`.
//!
//! The pipeline is two GGUF models - a backbone LLM that turns text into
//! semantic codes and a codec that turns those codes into a waveform - and
//! llama.cpp runs both on the GPU through Vulkan. Both models are "Base"
//! checkpoints, which means the voice is not a name but a short reference
//! recording they clone, so every synthesis takes a speaker file.
//!
//! Why a separate process rather than the `llama-helper` sidecar this app
//! already runs: the pipeline lives in llama.cpp's mtmd layer, and the version
//! of it vendored by our Rust bindings crashes in the Vulkan backend on this
//! graph (`GGML_ASSERT` in `GET_ROWS`, fixed upstream later). The released
//! binaries do not, so the app drives those until the bindings catch up.
//!
//! Sentences normally go to the resident speech process in `server.rs`,
//! which keeps the models loaded and drives the same libraries through their
//! C API; `llama-tts` is the fallback when that process cannot start.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Which Qwen3-TTS checkpoint to speak with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Variant {
    /// Qwen3-TTS 12Hz 0.6B, the smaller base checkpoint.
    #[serde(rename = "0.6b")]
    Small,
    /// Qwen3-TTS 12Hz 1.7B - slower, more natural.
    #[serde(rename = "1.7b")]
    Large,
    /// Qwen3-TTS 12Hz 1.7B fine-tuned for explicit Russian stress.
    #[serde(rename = "1.7b-ru-stress")]
    RuStress,
    /// Higgs Audio v3 4B in Q8_0, run by audio.cpp rather than llama.cpp (ADR 0012).
    #[serde(rename = "higgs-v3-q8")]
    Higgs,
}

impl Variant {
    pub fn id(self) -> &'static str {
        match self {
            Variant::Small => "0.6b",
            Variant::Large => "1.7b",
            Variant::RuStress => "1.7b-ru-stress",
            Variant::Higgs => "higgs-v3-q8",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Variant::Small => "Qwen3-TTS 0.6B (faster)",
            Variant::Large => "Qwen3-TTS 1.7B Base",
            Variant::RuStress => "Qwen3-TTS 1.7B RU-Stress",
            Variant::Higgs => "Higgs Audio v3 4B (Q8_0)",
        }
    }

    pub fn all() -> [Variant; 4] {
        [Variant::RuStress, Variant::Small, Variant::Large, Variant::Higgs]
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Variant::all()
            .into_iter()
            .find(|variant| variant.id() == id)
    }
}

/// Everything the engine needs on disk, resolved once.
pub struct QwenTts {
    runtime: PathBuf,
    executable: PathBuf,
    model: PathBuf,
    codec: PathBuf,
    speaker: PathBuf,
    variant: Variant,
    /// Set for Higgs, which audio.cpp's server speaks instead of llama.cpp.
    higgs: Option<super::higgs::Paths>,
    /// What is said in the reference, which Higgs clones better with.
    reference_text: Option<String>,
}

impl QwenTts {
    /// Higgs Audio v3 on audio.cpp's server, cloning `speaker`.
    pub(super) fn load_higgs(paths: super::higgs::Paths, speaker: &Path, reference_text: Option<String>) -> Result<Self> {
        let executable = paths.runtime.join(ru_meet_audiocpp::SERVER);
        if !executable.is_file() {
            bail!("The Higgs runtime is missing: {}", executable.display());
        }
        if !paths.model.is_file() {
            bail!("The Higgs model is missing: {}", paths.model.display());
        }
        if !speaker.is_file() {
            bail!("The reference voice is missing: {}", speaker.display());
        }
        Ok(Self {
            runtime: paths.runtime.clone(),
            executable,
            model: paths.model.clone(),
            codec: PathBuf::new(),
            speaker: speaker.to_path_buf(),
            variant: Variant::Higgs,
            higgs: Some(paths),
            reference_text,
        })
    }

    /// What this engine was told is said in its reference.
    pub fn reference_text(&self) -> Option<&str> {
        self.reference_text.as_deref()
    }

    /// `runtime` holds the llama.cpp binaries, `models` the unpacked
    /// checkpoints, `speaker` the reference recording to clone.
    pub fn load(runtime: &Path, models: &Path, speaker: &Path, variant: Variant) -> Result<Self> {
        let executable = runtime.join(executable_name());
        if !executable.is_file() {
            bail!("The speech runtime is missing: {}", executable.display());
        }
        let directory = models.join(variant.id());
        let model = directory.join("model.gguf");
        let codec = directory.join("mmproj.gguf");
        for (what, path) in [("model", &model), ("codec", &codec)] {
            if !path.is_file() {
                bail!(
                    "The {what} for {} is missing: {}",
                    variant.id(),
                    path.display()
                );
            }
        }
        if !speaker.is_file() {
            bail!("The reference voice is missing: {}", speaker.display());
        }

        Ok(Self {
            runtime: runtime.to_path_buf(),
            executable,
            model,
            codec,
            speaker: speaker.to_path_buf(),
            variant,
            higgs: None,
            reference_text: None,
        })
    }

    pub fn variant(&self) -> Variant {
        self.variant
    }

    /// The reference recording this engine clones.
    pub fn speaker(&self) -> &Path {
        &self.speaker
    }

    /// How many sentences `synthesize_many` speaks together; 1 when it cannot.
    pub(super) fn lanes(&self) -> usize {
        self.higgs.as_ref().map_or(1, super::higgs::lanes)
    }

    /// Speak several sentences together, each into its own WAV. `spoken` hears
    /// of every finished one at once, in any order.
    pub(super) fn synthesize_many(
        &self,
        sentences: &[super::higgs::Wanted],
        seed: u64,
        continue_work: &dyn Fn() -> bool,
        spoken: &mut dyn FnMut(usize) -> Result<()>,
    ) -> Result<bool> {
        let paths = self.higgs.as_ref().context("Only Higgs speaks sentences together")?;
        let reference = super::higgs::Reference { audio: &self.speaker, text: self.reference_text.as_deref() };
        super::higgs::synthesize_many(paths, sentences, Some(reference), seed, continue_work, spoken)
    }

    /// Speak one chunk of text straight into `output`, which receives a WAV.
    /// `seed` picks the Higgs take; the other models do not take one.
    pub fn synthesize(
        &self,
        text: &str,
        output: &Path,
        seed: u64,
        continue_work: impl Fn() -> bool,
    ) -> Result<bool> {
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        if let Some(paths) = &self.higgs {
            let reference = super::higgs::Reference { audio: &self.speaker, text: self.reference_text.as_deref() };
            return super::higgs::synthesize(paths, text, Some(reference), output, seed, &continue_work);
        }
        let unmarked;
        let text = if self.variant == Variant::RuStress {
            text
        } else {
            unmarked = text.replace('\u{301}', "");
            unmarked.as_str()
        };

        let paths = super::server::Paths {
            runtime: self.runtime.clone(),
            model: self.model.clone(),
            codec: self.codec.clone(),
            speaker: self.speaker.clone(),
        };
        if let Some(done) = super::server::synthesize(&paths, text, output, &continue_work)? {
            return Ok(done);
        }

        let mut command = Command::new(&self.executable);
        command
            .arg("-m")
            .arg(&self.model)
            .arg("-mm")
            .arg(&self.codec)
            .arg("-ngl")
            .arg("99")
            .arg("--mmproj-offload")
            .arg("--tts-lang")
            .arg("russian")
            .arg("--tts-speaker-file")
            .arg(&self.speaker)
            .arg("-p")
            .arg(text)
            .arg("-o")
            .arg(output);

        let mut diagnostics = tempfile::tempfile()?;
        command
            .stdout(Stdio::null())
            .stderr(diagnostics.try_clone()?);
        let status = crate::background_process::run_blocking(&mut command, continue_work, || {
            let _ = std::fs::remove_file(output);
        })?;
        let Some(status) = status else {
            return Ok(false);
        };
        if !status.success() {
            diagnostics.seek(SeekFrom::Start(0))?;
            let mut stderr = String::new();
            diagnostics.read_to_string(&mut stderr)?;
            let reason = stderr
                .lines()
                .rev()
                .find(|line| line.contains("error") || line.contains("failed"))
                .unwrap_or("see the log for details");
            return Err(anyhow!("speech synthesis failed: {reason}"));
        }

        if !output.is_file() {
            bail!("speech synthesis produced no audio");
        }
        Ok(true)
    }
}

pub(super) fn executable_name() -> &'static str {
    if cfg!(windows) {
        "llama-tts.exe"
    } else {
        "llama-tts"
    }
}
