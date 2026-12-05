//! Automatic Russian stress for Qwen3-TTS RU-Stress and Higgs Audio v3, which
//! read U+0301 after the stressed vowel (Higgs ignores a `+` before it). The marks come from RUAccent (`ruaccent/accentuator`,
//! MIT), ported from Speech Studio: its dictionaries, the character network for
//! words outside them and the tiny2 homograph network, run on the app's shared
//! ONNX Runtime. The files (~34 MB) are downloaded on first use into
//! `<app data>/models/ruaccent/`, pinned to one revision with their SHA-256.

mod morph;
mod rules;

pub(crate) use self::rules::MARKUP;
pub(crate) use self::rules::{plus_to_acute, strip_stress_marks};
use self::rules::{acute_to_plus, Inference, Rules};
use ort::session::Session;
use ort::value::TensorRef;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Runtime};

const REVISION: &str = "b78ae5ea1e62beaf138bed1865cd8c3b0b5ca855";
const OMOGRAPH_DIR: &str = "nn/nn_omograph/tiny2";
// The accent network's 40-token training limit includes BOS and EOS.
const ACCENT_MAX_CHARS: usize = 38;
const ACCENT_MIN_SCORE: f32 = 0.55;

struct File {
    path: &'static str,
    size: u64,
    sha256: &'static str,
}

const FILES: &[File] = &[
    File { path: "nn/nn_accent/model.onnx", size: 803_402, sha256: "4e393144e45626f6f1062a0784ef06f921b97321a8e7b87ac2a09a892286500a" },
    File { path: "nn/nn_accent/config.json", size: 841, sha256: "e377f159a8fc8673e211f100d4a237d5fe3dceb3b6789a5a738bf50bda23be49" },
    File { path: "nn/nn_accent/vocab.txt", size: 140, sha256: "242882b2f27800e49a6babf46867dabf6dc9b6535b600776a68815fe4d4f4382" },
    File { path: "nn/nn_omograph/tiny2/model.onnx", size: 10_528_004, sha256: "c28840ab333be5870451a57b28839d3896e3332b791e8be29e75eb1c13338882" },
    File { path: "nn/nn_omograph/tiny2/tokenizer.json", size: 882_532, sha256: "d39943ce113bf88db2556a096c7929080b8c6afedfeefa7e3c3c736ac1eb0090" },
    File { path: "dictionary/accents.json.gz", size: 20_954_156, sha256: "aa460ebba90de00fbbf3d41d121961f605b98667e45efb7920f127473b15515e" },
    File { path: "dictionary/omographs.json.gz", size: 219_047, sha256: "04a9e81c68d65f65ba493fe0110f99e79087548c2beeec3032e2b66e28706f36" },
    File { path: "dictionary/yo_words.json.gz", size: 548_914, sha256: "a19fa89a964a0691d9fe4ee384783e3934904891843d8f59a1c480d67947a82a" },
    File { path: "dictionary/yo_homographs.json.gz", size: 5_747, sha256: "c4ee777bbbab87f9eac838f370ad92974e079d02b21903e480c54b5f0c8c60d1" },
];

fn root<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    Ok(super::commands::data_root(app)
        .map_err(|error| error.to_string())?
        .join("models")
        .join("ruaccent"))
}

fn missing(root: &Path) -> Vec<&'static File> {
    FILES
        .iter()
        .filter(|file| {
            std::fs::metadata(root.join(file.path))
                .map_or(true, |metadata| !metadata.is_file() || metadata.len() != file.size)
        })
        .collect()
}

static DOWNLOADING: AtomicBool = AtomicBool::new(false);

struct Busy;

impl Drop for Busy {
    fn drop(&mut self) {
        DOWNLOADING.store(false, Ordering::SeqCst);
    }
}

/// Download what is missing, reporting `stress-download-progress` in percent.
async fn install<R: Runtime>(app: &AppHandle<R>, root: &Path) -> Result<(), String> {
    let files = missing(root);
    if files.is_empty() {
        return Ok(());
    }
    if DOWNLOADING.swap(true, Ordering::SeqCst) {
        return Err("The stress dictionary is already downloading".into());
    }
    let _busy = Busy;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(1800))
        .build()
        .map_err(|error| error.to_string())?;
    let total: u64 = files.iter().map(|file| file.size).sum();
    let mut done = 0;
    for file in files {
        let destination = root.join(file.path);
        if let Some(parent) = destination.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|error| error.to_string())?;
        }
        let url = format!("https://huggingface.co/ruaccent/accentuator/resolve/{REVISION}/{}", file.path);
        super::install::download(&client, &url, &destination, file.size, Some(file.sha256), &mut |bytes| {
            let percent = ((done + bytes) * 100 / total.max(1)).min(99);
            let _ = app.emit("stress-download-progress", percent);
        })
        .await
        .map_err(|error| {
            log::warn!("Could not download {}: {error}", file.path);
            "Could not download the stress dictionary".to_string()
        })?;
        done += file.size;
    }
    let _ = app.emit("stress-download-progress", 100);
    Ok(())
}

struct Stresser {
    rules: Rules,
    model: Model,
}

struct Model {
    chars: HashMap<char, i64>,
    accent: Mutex<Session>,
    omograph: Mutex<Session>,
    omo_tok: tokenizers::Tokenizer,
    omo_types: bool,
}

static LOADED: LazyLock<Mutex<Option<Arc<Stresser>>>> = LazyLock::new(|| Mutex::new(None));

/// The loaded dictionaries and networks, kept for the next texts.
fn shared(root: &Path) -> Result<Arc<Stresser>, String> {
    let mut slot = LOADED.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(loaded) = slot.as_ref() {
        return Ok(loaded.clone());
    }
    crate::ensure_onnx_runtime_available().map_err(|error| error.to_string())?;
    // ort panics when its dynamic runtime cannot be loaded.
    let loaded = std::panic::catch_unwind(|| -> Result<Stresser, String> {
        Ok(Stresser { rules: Rules::load(root)?, model: Model::load(root)? })
    })
    .map_err(|_| "Could not load the stress models".to_string())??;
    let loaded = Arc::new(loaded);
    *slot = Some(loaded.clone());
    Ok(loaded)
}

fn session(path: &Path, threads: usize) -> Result<Session, String> {
    let error = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    Session::builder()
        .map_err(|e| error(&e))?
        .with_intra_threads(threads)
        .map_err(|e| error(&e))?
        .commit_from_file(path)
        .map_err(|e| error(&e))
}

impl Model {
    fn load(root: &Path) -> Result<Self, String> {
        let vocab_path = root.join("nn/nn_accent/vocab.txt");
        let vocab = std::fs::read_to_string(&vocab_path).map_err(|error| format!("{}: {error}", vocab_path.display()))?;
        let chars = vocab
            .lines()
            .enumerate()
            .filter_map(|(index, line)| {
                let mut it = line.chars();
                match (it.next(), it.next()) {
                    (Some(c), None) => Some((c, index as i64)),
                    _ => None,
                }
            })
            .collect();
        let omo_dir = root.join(OMOGRAPH_DIR);
        let omograph = session(&omo_dir.join("model.onnx"), 2)?;
        let tokenizer_path = omo_dir.join("tokenizer.json");
        let mut omo_tok = tokenizers::Tokenizer::from_file(&tokenizer_path)
            .map_err(|error| format!("{}: {error}", tokenizer_path.display()))?;
        omo_tok
            .with_truncation(Some(tokenizers::TruncationParams { max_length: 512, ..Default::default() }))
            .map_err(|error| format!("{}: {error}", tokenizer_path.display()))?;
        omo_tok.with_padding(None);
        Ok(Self {
            chars,
            accent: Mutex::new(session(&root.join("nn/nn_accent/model.onnx"), 2)?),
            omo_types: omograph.inputs().iter().any(|input| input.name() == "token_type_ids"),
            omograph: Mutex::new(omograph),
            omo_tok,
        })
    }
}

impl Inference for Model {
    fn accent_position(&self, word: &str) -> Result<Option<usize>, String> {
        let chars: Vec<char> = word.chars().collect();
        let Some(ids) = accent_ids(&chars, &self.chars) else {
            return Ok(None);
        };
        let n = ids.len();
        let mask = vec![1i64; n];
        let types = vec![0i64; n];
        let shape = vec![1i64, n as i64];
        let mut session = self.accent.lock().map_err(|_| "accent lock".to_string())?;
        let out = session
            .run(ort::inputs![
                "input_ids" => TensorRef::from_array_view((shape.clone(), ids.as_slice())).map_err(|e| e.to_string())?,
                "attention_mask" => TensorRef::from_array_view((shape.clone(), mask.as_slice())).map_err(|e| e.to_string())?,
                "token_type_ids" => TensorRef::from_array_view((shape, types.as_slice())).map_err(|e| e.to_string())?,
            ])
            .map_err(|error| format!("accent: {error}"))?;
        let logits = out.get("logits").ok_or("accent: missing logits output")?;
        let (shape, logits) = logits.try_extract_tensor::<f32>().map_err(|error| format!("accent: {error}"))?;
        accent_position(&chars, shape, logits)
    }

    fn omograph_probability(&self, context: &str, hypothesis: &str) -> Result<f32, String> {
        let encoding = self.omo_tok.encode((context, hypothesis), true).map_err(|error| error.to_string())?;
        let ids: Vec<i64> = encoding.get_ids().iter().map(|v| *v as i64).collect();
        let mask: Vec<i64> = encoding.get_attention_mask().iter().map(|v| *v as i64).collect();
        let types: Vec<i64> = encoding.get_type_ids().iter().map(|v| *v as i64).collect();
        let shape = vec![1i64, ids.len() as i64];
        let mut session = self.omograph.lock().map_err(|_| "omograph lock".to_string())?;
        let mut inputs = ort::inputs![
            "input_ids" => TensorRef::from_array_view((shape.clone(), ids.as_slice())).map_err(|e| e.to_string())?,
            "attention_mask" => TensorRef::from_array_view((shape.clone(), mask.as_slice())).map_err(|e| e.to_string())?,
        ];
        if self.omo_types {
            inputs.push((
                "token_type_ids".into(),
                TensorRef::from_array_view((shape, types.as_slice())).map_err(|e| e.to_string())?.into(),
            ));
        }
        let out = session.run(inputs).map_err(|error| format!("omograph: {error}"))?;
        let logits = out.get("logits").ok_or("omograph: missing logits output")?;
        let (shape, logits) = logits.try_extract_tensor::<f32>().map_err(|error| format!("omograph: {error}"))?;
        omograph_probability(shape, logits)
    }
}

fn accent_ids(chars: &[char], vocab: &HashMap<char, i64>) -> Option<Vec<i64>> {
    if chars.len() > ACCENT_MAX_CHARS {
        return None;
    }
    let mut ids = vec![2];
    ids.extend(chars.iter().map(|c| *vocab.get(c).unwrap_or(&1)));
    ids.push(3);
    Some(ids)
}

fn accent_position(chars: &[char], shape: &[i64], logits: &[f32]) -> Result<Option<usize>, String> {
    let n = chars.len() + 2;
    let labels = shape.get(2).and_then(|v| usize::try_from(*v).ok()).filter(|v| *v >= 2);
    let labels = labels
        .filter(|labels| shape.len() == 3 && shape[0] == 1 && shape[1] == n as i64 && n.checked_mul(*labels) == Some(logits.len()))
        .ok_or_else(|| format!("accent: invalid logits shape {shape:?} ({} values, {n} tokens)", logits.len()))?;
    if logits.iter().any(|v| !v.is_finite()) {
        return Err("accent: non-finite logits".into());
    }
    let mut best: Option<(usize, f32)> = None;
    for (i, c) in chars.iter().enumerate() {
        let row = &logits[(i + 1) * labels..(i + 2) * labels];
        let p = softmax(row, "accent")?;
        let (arg, score) = p
            .iter()
            .enumerate()
            .fold((0, f32::MIN), |m, (k, v)| if *v > m.1 { (k, *v) } else { m });
        if arg == 1 && score >= ACCENT_MIN_SCORE && rules::is_vowel(*c) && best.is_none_or(|b| score > b.1) {
            best = Some((i, score));
        }
    }
    Ok(best.map(|b| b.0))
}

fn omograph_probability(shape: &[i64], logits: &[f32]) -> Result<f32, String> {
    if shape != [1, 2] || logits.len() != 2 {
        return Err(format!("omograph: invalid logits shape {shape:?} ({} values, expected [1, 2])", logits.len()));
    }
    Ok(softmax(logits, "omograph")?[1])
}

fn softmax(x: &[f32], stage: &str) -> Result<Vec<f32>, String> {
    if x.is_empty() || x.iter().any(|v| !v.is_finite()) {
        return Err(format!("{stage}: empty or non-finite logits"));
    }
    let max = x.iter().cloned().fold(f32::MIN, f32::max);
    let exp: Vec<f32> = x.iter().map(|v| (v - max).exp()).collect();
    let sum: f32 = exp.iter().sum();
    Ok(exp.into_iter().map(|v| v / sum).collect())
}

/// Put stress marks (U+0301 after the vowel) into each text. Marks already
/// there and words with «ё» stay as they are; the dictionaries and networks
/// are downloaded on first use.
#[tauri::command]
pub async fn tts_stress_texts<R: Runtime>(app: AppHandle<R>, texts: Vec<String>) -> Result<Vec<String>, String> {
    stress_texts(&app, texts, Marks { stress: true, yo: true, content_only: false }, true)
        .await?
        .ok_or_else(|| "Could not download the stress dictionary".to_string())
}

/// What `stress_texts` puts into the text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Marks {
    /// Stress marks, U+0301 after the vowel.
    pub stress: bool,
    /// «ё» restored by the dictionary.
    pub yo: bool,
    /// Stress marks left out of function words (by ruMorph), except homographs:
    /// for Higgs, which says a marked «кото́рого» too distinctly.
    pub content_only: bool,
}

/// Stress marks and «ё» for speech: downloads what is missing when `download`,
/// or answers `None` when the files are not there.
pub(crate) async fn stress_texts<R: Runtime>(
    app: &AppHandle<R>,
    texts: Vec<String>,
    marks: Marks,
    download: bool,
) -> Result<Option<Vec<String>>, String> {
    if !marks.stress && !marks.yo {
        return Ok(Some(texts));
    }
    let root = root(app)?;
    if download {
        install(app, &root).await?;
    } else if !missing(&root).is_empty() {
        return Ok(None);
    }
    tokio::task::spawn_blocking(move || {
        let stresser = shared(&root)?;
        texts
            .iter()
            .map(|text| {
                let text = acute_to_plus(text);
                if !marks.stress {
                    return Ok(plus_to_acute(&stresser.rules.yo_only(&text)));
                }
                let function_words: Option<rules::FunctionWords> = marks.content_only.then_some(&morph::function_words);
                let stressed = stresser.rules.annotate_with(&text, &stresser.model, marks.yo, function_words)?;
                Ok(plus_to_acute(&stressed.text))
            })
            .collect::<Result<Vec<_>, String>>()
    })
    .await
    .map_err(|error| error.to_string())?
    .map(Some)
    .map_err(|error| {
        log::warn!("Could not place stress marks: {error}");
        "Could not place stress marks".into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_input_keeps_unicode_character_ids_and_the_training_length_limit() {
        let vocab = HashMap::from([('а', 12), ('я', 44)]);
        assert_eq!(accent_ids(&['а', 'ё', 'я'], &vocab).unwrap(), [2, 12, 1, 44, 3]);
        assert_eq!(accent_ids(&['а'; 38], &vocab).unwrap().len(), 40);
        assert!(accent_ids(&['а'; 39], &vocab).is_none());
    }

    fn accent_rows(rows: &[[f32; 3]]) -> (Vec<char>, Vec<i64>, Vec<f32>) {
        let chars: Vec<_> = "абуе".chars().take(rows.len()).collect();
        let mut logits = vec![0.0; 3];
        logits.extend(rows.iter().flatten());
        logits.extend([0.0; 3]);
        let shape = vec![1, (chars.len() + 2) as i64, 3];
        (chars, shape, logits)
    }

    #[test]
    fn accent_decoding_selects_a_confident_primary_stress_on_a_vowel() {
        let (chars, shape, logits) = accent_rows(&[[0.0, 2.0, 0.0], [0.0, 9.0, 0.0], [0.0, 3.0, 0.0], [0.0, 1.0, 5.0]]);
        assert_eq!(accent_position(&chars, &shape, &logits).unwrap(), Some(2));
        let (chars, shape, logits) = accent_rows(&[[0.0, 0.1, 0.0]]);
        assert_eq!(accent_position(&chars, &shape, &logits).unwrap(), None);
        let (chars, shape, logits) = accent_rows(&[[0.0, 2.0, 0.0], [0.0; 3], [0.0, 2.0, 0.0]]);
        assert_eq!(accent_position(&chars, &shape, &logits).unwrap(), Some(0));
    }

    #[test]
    fn invalid_model_outputs_are_errors() {
        for (shape, logits) in [
            (vec![], vec![]),
            (vec![1, 3], vec![0.0; 3]),
            (vec![1, 3, 1], vec![0.0; 3]),
            (vec![2, 3, 3], vec![0.0; 18]),
            (vec![1, 3, 3], vec![0.0; 8]),
            (vec![1, 3, -1], vec![]),
        ] {
            assert!(accent_position(&['а'], &shape, &logits).unwrap_err().contains("shape"));
        }
        let expected = 2.0f32.exp() / (1.0 + 2.0f32.exp());
        assert!((omograph_probability(&[1, 2], &[0.0, 2.0]).unwrap() - expected).abs() < 1e-6);
        assert!(omograph_probability(&[1, 3], &[1.0; 3]).is_err());
        for value in [f32::NAN, f32::INFINITY] {
            let mut logits = vec![0.0; 9];
            logits[4] = value;
            assert!(accent_position(&['а'], &[1, 3, 3], &logits).unwrap_err().contains("non-finite"));
        }
    }

    #[test]
    fn every_pinned_file_is_checked_and_nothing_is_missing_when_all_sizes_match() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(missing(dir.path()).len(), FILES.len());
        let file = &FILES[2];
        std::fs::create_dir_all(dir.path().join("nn/nn_accent")).unwrap();
        std::fs::write(dir.path().join(file.path), vec![0; file.size as usize]).unwrap();
        assert_eq!(missing(dir.path()).len(), FILES.len() - 1);
    }

    /// The real models: `STRESS_DIR` is a complete ruaccent directory, `ORT_DYLIB_PATH`
    /// the ONNX Runtime library (the app's `setup()` loads it otherwise).
    #[test]
    #[ignore = "needs STRESS_DIR with the downloaded RUAccent files and ORT_DYLIB_PATH"]
    fn real_models_mark_dictionary_words_and_homographs() {
        let root = PathBuf::from(std::env::var("STRESS_DIR").expect("STRESS_DIR"));
        let runtime = std::env::var("ORT_DYLIB_PATH").expect("ORT_DYLIB_PATH");
        ort::init_from(&runtime).unwrap().commit();
        let started = std::time::Instant::now();
        let stresser = Stresser { rules: Rules::load(&root).unwrap(), model: Model::load(&root).unwrap() };
        eprintln!("load {:.2}s", started.elapsed().as_secs_f64());
        let mut marked = Vec::new();
        for text in [
            "Старинный замок стоял на холме.",
            "Закрой дверь на замок, пожалуйста.",
            "Из этой муки пекут хлеб. Адские муки грешников.",
            "Необычные квакозябрики придумали глокую куздру.",
            "Ва\u{301}жно: елка стояла в углу.",
        ] {
            let started = std::time::Instant::now();
            let result = plus_to_acute(&stresser.rules.annotate(&acute_to_plus(text), &stresser.model).unwrap().text);
            eprintln!("{:.0}ms | {result}", started.elapsed().as_secs_f64() * 1000.0);
            marked.push(result);
        }
        if let Ok(probe) = std::env::var("STRESS_PROBE") {
            let result = stresser.rules.annotate(&acute_to_plus(&probe), &stresser.model).unwrap();
            eprintln!("PROBE {}", plus_to_acute(&result.text));
            let function_words: Option<rules::FunctionWords> = Some(&morph::function_words);
            let content = stresser.rules.annotate_with(&acute_to_plus(&probe), &stresser.model, true, function_words).unwrap();
            eprintln!("PROBE content-only {}", plus_to_acute(&content.text));
            for word in result.words.iter().filter(|word| !word.variants.is_empty()) {
                eprintln!("PROBE {} {:?} doubt={}", word.word, word.variants, word.doubt);
            }
        }
        assert!(marked[0].contains("за\u{301}мок"), "{}", marked[0]);
        assert!(marked[1].contains("замо\u{301}к"), "{}", marked[1]);
        assert!(marked[4].starts_with("Ва\u{301}жно") && marked[4].contains("ёлка"), "{}", marked[4]);
    }
}
