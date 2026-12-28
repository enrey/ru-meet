use crate::audio::word_timing::WordTiming;
use crate::gigaam_onnx::TranscriptionResult;
use anyhow::{anyhow, bail, Context, Result};
use libloading::Library;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{LazyLock, OnceLock};

pub(crate) const RELEASE: &str = "0.6.0";

pub(crate) struct RuntimeArchive {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub(crate) const RUNTIME: Option<RuntimeArchive> = Some(RuntimeArchive {
    name: "transcribe-native-0.6.0-windows-x86_64-cpu-vulkan.tar.gz",
    size: 18_044_508,
    sha256: "d30604227513b5b6545544940806379b5d4e2349efd47265d4db6611cdab453f",
});
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(crate) const RUNTIME: Option<RuntimeArchive> = Some(RuntimeArchive {
    name: "transcribe-native-0.6.0-macos-arm64-metal.tar.gz",
    size: 2_823_711,
    sha256: "fd0449374270bf29e38669dbb503d9ab646b0ee6f04a6fff208f2e76c41bde2a",
});
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
pub(crate) const RUNTIME: Option<RuntimeArchive> = Some(RuntimeArchive {
    name: "transcribe-native-0.6.0-macos-x86_64-cpu.tar.gz",
    size: 1_913_238,
    sha256: "0b5382a82b973c6d2bed58a6fb309af0eb863fc3296a220d5f548dc2c7c3967f",
});
#[cfg(not(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(
        target_os = "macos",
        any(target_arch = "aarch64", target_arch = "x86_64")
    )
)))]
pub(crate) const RUNTIME: Option<RuntimeArchive> = None;

pub(crate) fn runtime_url(archive: &RuntimeArchive) -> String {
    format!(
        "https://github.com/handy-computer/transcribe.cpp/releases/download/v{RELEASE}/{}",
        archive.name
    )
}

pub(crate) fn library_name() -> &'static str {
    if cfg!(windows) {
        "transcribe.dll"
    } else {
        "libtranscribe.dylib"
    }
}

pub(crate) fn keep_runtime_file(path: &str, file: &str) -> Option<PathBuf> {
    if file.ends_with(".dll") || file.ends_with(".dylib") {
        return Some(PathBuf::from(file));
    }
    path.split_once("/licenses/")
        .filter(|_| file == "LICENSE")
        .map(|(_, rest)| Path::new("licenses").join(rest))
}

const MIN_SAMPLES: usize = 1600;

const STATUS_OK: c_int = 0;
const STATUS_OUTPUT_TRUNCATED: c_int = 18;
const STATUS_OUTPUT_REPETITION: c_int = 19;
const STATUS_INPUT_TOO_SHORT: c_int = 21;
const TIMESTAMPS_TOKEN: c_int = 4;
const LOG_LEVEL_WARN: c_int = 2;
const LOG_LEVEL_ERROR: c_int = 3;

#[repr(C)]
struct ModelLoadParams {
    struct_size: u64,
    backend: c_int,
    device: *mut c_void,
    no_mmap: bool,
    metadata_only: bool,
}

#[repr(C)]
struct SessionParams {
    struct_size: u64,
    n_threads: c_int,
    kv_type: c_int,
    n_ctx: i32,
}

#[repr(C)]
struct RunParams {
    struct_size: u64,
    task: c_int,
    timestamps: c_int,
    pnc: c_int,
    itn: c_int,
    diarize: c_int,
    language: *const c_char,
    target_language: *const c_char,
    keep_special_tags: bool,
    family: *const c_void,
    spec_k_drafts: i32,
    vocabulary: *const *const c_char,
    n_vocabulary: i32,
    prompt: *const c_char,
    prefix: *const c_char,
    transcript_style: c_int,
}

#[repr(C)]
struct Token {
    struct_size: u64,
    id: c_int,
    p: f32,
    t0_ms: i64,
    t1_ms: i64,
    seg_index: c_int,
    word_index: c_int,
    text: *const c_char,
}

type LogCallback = unsafe extern "C" fn(c_int, *const c_char, *mut c_void);

macro_rules! api {
    ($($field:ident: fn($($argument:ty),*) $(-> $result:ty)?;)*) => {
        struct Api {
            $($field: unsafe extern "C" fn($($argument),*) $(-> $result)?,)*
            _library: Library,
        }

        impl Api {
            unsafe fn resolve(library: Library) -> Result<Self> {
                Ok(Self {
                    $($field: *library
                        .get(concat!("transcribe_", stringify!($field), "\0").as_bytes())
                        .context(concat!("transcribe.cpp has no ", stringify!($field)))?,)*
                    _library: library,
                })
            }
        }
    };
}

api! {
    version: fn() -> *const c_char;
    abi_struct_size: fn(c_int) -> usize;
    log_set: fn(Option<LogCallback>, *mut c_void);
    init_backends: fn(*const c_char) -> c_int;
    status_string: fn(c_int) -> *const c_char;
    model_load_params_init: fn(*mut ModelLoadParams);
    model_load_file: fn(*const c_char, *const ModelLoadParams, *mut *mut c_void) -> c_int;
    model_free: fn(*mut c_void);
    model_backend: fn(*const c_void) -> *const c_char;
    session_params_init: fn(*mut SessionParams);
    session_init: fn(*mut c_void, *const SessionParams, *mut *mut c_void) -> c_int;
    session_free: fn(*mut c_void);
    run_params_init: fn(*mut RunParams);
    run: fn(*mut c_void, *const f32, c_int, *const RunParams) -> c_int;
    full_text: fn(*const c_void) -> *const c_char;
    n_tokens: fn(*const c_void) -> c_int;
    token_init: fn(*mut Token);
    get_token: fn(*const c_void, c_int, *mut Token) -> c_int;
}

static API: OnceLock<Api> = OnceLock::new();
static API_LOADING: std::sync::Mutex<()> = std::sync::Mutex::new(());

unsafe extern "C" fn forward_log(level: c_int, message: *const c_char, _: *mut c_void) {
    if (LOG_LEVEL_WARN..=LOG_LEVEL_ERROR).contains(&level) && !message.is_null() {
        let message = CStr::from_ptr(message).to_string_lossy();
        log::warn!("transcribe.cpp: {}", message.trim());
    }
}

unsafe fn text(pointer: *const c_char) -> String {
    if pointer.is_null() {
        String::new()
    } else {
        CStr::from_ptr(pointer).to_string_lossy().into_owned()
    }
}

fn c_path(path: &Path) -> Result<CString> {
    CString::new(path.to_string_lossy().as_bytes()).context("Path contains a NUL byte")
}

impl Api {
    fn get(runtime: &Path) -> Result<&'static Self> {
        let _loading = API_LOADING
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(api) = API.get() {
            return Ok(api);
        }
        let path = runtime.join(library_name());
        let api = unsafe { Self::resolve(open_library(&path)?)? };
        api.check_abi()?;
        unsafe { (api.log_set)(Some(forward_log), ptr::null_mut()) };
        let directory = c_path(runtime)?;
        api.check(
            unsafe { (api.init_backends)(directory.as_ptr()) },
            "initialize the compute backends",
        )?;
        Ok(API.get_or_init(|| api))
    }

    fn check_abi(&self) -> Result<()> {
        let version = unsafe { text((self.version)()) };
        if version != RELEASE {
            bail!("transcribe.cpp {RELEASE} is expected, found {version}");
        }
        for (id, size) in [
            (0, size_of::<ModelLoadParams>()),
            (1, size_of::<SessionParams>()),
            (2, size_of::<RunParams>()),
            (8, size_of::<Token>()),
        ] {
            let actual = unsafe { (self.abi_struct_size)(id) };
            if actual != size {
                bail!("transcribe.cpp struct {id} has {actual} bytes, expected {size}");
            }
        }
        Ok(())
    }

    fn check(&self, status: c_int, action: &str) -> Result<()> {
        if status == STATUS_OK {
            return Ok(());
        }
        let reason = unsafe { text((self.status_string)(status)) };
        Err(anyhow!("transcribe.cpp could not {action}: {reason}"))
    }
}

unsafe fn open_library(path: &Path) -> Result<Library> {
    #[cfg(windows)]
    let library = libloading::os::windows::Library::load_with_flags(
        path,
        libloading::os::windows::LOAD_WITH_ALTERED_SEARCH_PATH,
    )
    .map(Library::from);
    #[cfg(not(windows))]
    let library = Library::new(path);
    library.with_context(|| format!("Could not load {}", path.display()))
}

pub struct GgufModel {
    api: &'static Api,
    model: *mut c_void,
    session: *mut c_void,
    backend: String,
}

unsafe impl Send for GgufModel {}

impl GgufModel {
    pub fn load(runtime: &Path, file: &Path) -> Result<Self> {
        let api = Api::get(runtime)?;
        let path = c_path(file)?;
        let mut loaded = Self {
            api,
            model: ptr::null_mut(),
            session: ptr::null_mut(),
            backend: String::new(),
        };
        unsafe {
            let mut params: ModelLoadParams = std::mem::zeroed();
            (api.model_load_params_init)(&mut params);
            params.no_mmap = true;
            api.check(
                (api.model_load_file)(path.as_ptr(), &params, &mut loaded.model),
                "load the model",
            )?;
            let mut params: SessionParams = std::mem::zeroed();
            (api.session_params_init)(&mut params);
            api.check(
                (api.session_init)(loaded.model, &params, &mut loaded.session),
                "start a session",
            )?;
            loaded.backend = text((api.model_backend)(loaded.model));
        }
        log::info!("transcribe.cpp model runs on {}", loaded.backend);
        Ok(loaded)
    }

    pub fn backend(&self) -> &str {
        &self.backend
    }

    pub fn transcribe(&mut self, samples: &[f32]) -> Result<TranscriptionResult> {
        let empty = TranscriptionResult {
            text: String::new(),
            words: Vec::new(),
        };
        if samples.len() < MIN_SAMPLES {
            return Ok(empty);
        }
        let api = self.api;
        let status = unsafe {
            let mut params: RunParams = std::mem::zeroed();
            (api.run_params_init)(&mut params);
            params.timestamps = TIMESTAMPS_TOKEN;
            (api.run)(
                self.session,
                samples.as_ptr(),
                c_int::try_from(samples.len())?,
                &params,
            )
        };
        match status {
            STATUS_INPUT_TOO_SHORT => return Ok(empty),
            STATUS_OUTPUT_TRUNCATED | STATUS_OUTPUT_REPETITION => {
                log::warn!("transcribe.cpp cut a phrase short")
            }
            status => api.check(status, "transcribe the audio")?,
        }
        let text = unsafe { text((api.full_text)(self.session)) }
            .trim()
            .to_string();
        let words = crate::audio::word_timing::words_from_pieces(
            &text,
            self.pieces()?,
            samples.len() as f64 / 16_000.0,
            false,
        )
        .unwrap_or_else(|| {
            log::warn!("No word times: the tokens do not add up to the recognized text");
            Vec::new()
        });
        Ok(russian_murmur(TranscriptionResult { text, words }))
    }

    fn pieces(&self) -> Result<Vec<(String, f64, f64)>> {
        let count = unsafe { (self.api.n_tokens)(self.session) };
        (0..count)
            .map(|index| unsafe {
                let mut token: Token = std::mem::zeroed();
                (self.api.token_init)(&mut token);
                self.api.check(
                    (self.api.get_token)(self.session, index, &mut token),
                    "read a token",
                )?;
                Ok((
                    text(token.text).replace('\u{2581}', " "),
                    token.t0_ms as f64 / 1000.0,
                    token.t1_ms as f64 / 1000.0,
                ))
            })
            .collect()
    }
}

impl Drop for GgufModel {
    fn drop(&mut self) {
        unsafe {
            if !self.session.is_null() {
                (self.api.session_free)(self.session);
            }
            if !self.model.is_null() {
                (self.api.model_free)(self.model);
            }
        }
    }
}

fn russian_murmur(heard: TranscriptionResult) -> TranscriptionResult {
    static MURMUR: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)^(?:(?:m+-?h+m+|uh-huh)[\s.,!]*)+$").unwrap());
    if !MURMUR.is_match(&heard.text) {
        return heard;
    }
    let words = match (heard.words.first(), heard.words.last()) {
        (Some(first), Some(last)) => vec![WordTiming {
            byte_start: 0,
            start: first.start,
            end: last.end,
        }],
        _ => Vec::new(),
    };
    TranscriptionResult {
        text: "Угу.".into(),
        words,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_english_murmur_becomes_russian() {
        let hear = |text: &str| {
            let words = text
                .split_whitespace()
                .enumerate()
                .map(|(index, _)| WordTiming {
                    byte_start: index,
                    start: index as f64,
                    end: index as f64 + 0.5,
                })
                .collect();
            russian_murmur(TranscriptionResult {
                text: text.into(),
                words,
            })
        };
        for text in ["Mm-hmm.", "mhm", "Uh-huh.", "Mm-hmm. Mm-hmm."] {
            let heard = hear(text);
            assert_eq!(heard.text, "Угу.", "{text}");
            assert_eq!(heard.words.len(), 1);
        }
        assert_eq!(hear("Mm-hmm. Mm-hmm.").words[0].end, 1.5);
        for text in ["", "Hmm.", "Okay.", "MCP", "Mm-hmm, давай."] {
            assert_eq!(hear(text).text, text);
        }
    }

    #[test]
    fn keeps_the_libraries_and_every_licence_apart() {
        let root = "transcribe-native-windows-x86_64-cpu-vulkan";
        let keep = |path: &str| {
            let whole = format!("{root}/{path}");
            keep_runtime_file(&whole, path.rsplit('/').next().unwrap())
        };
        assert_eq!(keep("ggml-vulkan.dll"), Some("ggml-vulkan.dll".into()));
        assert_eq!(
            keep("libtranscribe.dylib"),
            Some("libtranscribe.dylib".into())
        );
        assert_eq!(
            keep("licenses/ggml/LICENSE"),
            Some(Path::new("licenses").join("ggml/LICENSE"))
        );
        assert_eq!(keep("contract.json"), None);
    }

    #[tokio::test]
    #[ignore = "needs RU_MEET_MODELS with GigaAM v4 Dev installed and RU_MEET_WAV (16 kHz mono)"]
    async fn a_worker_transcribes_a_real_recording_with_word_times() {
        use crate::audio::transcription::{ProviderId, TranscriptionEngine};

        let models = PathBuf::from(std::env::var("RU_MEET_MODELS").unwrap());
        let audio = std::fs::read(std::env::var("RU_MEET_WAV").unwrap()).unwrap();
        let samples: Vec<f32> = audio[44..]
            .chunks_exact(2)
            .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0)
            .collect();
        let name = crate::gigaam_engine::DEV_MODEL_NAME;
        let engine = TranscriptionEngine::for_worker(models, ProviderId::GigaAm, name)
            .await
            .unwrap();
        assert_eq!(engine.get_current_model().await.as_deref(), Some(name));
        for silence in [100, MIN_SAMPLES] {
            let result = engine.transcribe(vec![0.0; silence], None).await.unwrap();
            assert!(result.text.is_empty());
        }
        let mut spoken = 0;
        for chunk in samples.chunks(20 * 16_000) {
            let result = engine.transcribe(chunk.to_vec(), None).await.unwrap();
            if !result.text.is_empty() {
                spoken += 1;
                assert!(!result.words.is_empty());
                assert!(result
                    .words
                    .windows(2)
                    .all(|pair| pair[0].start <= pair[1].start));
            }
        }
        assert!(spoken > 0);
    }
}
