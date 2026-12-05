//! A long-lived speech process that keeps Qwen3-TTS loaded between sentences.
//!
//! `llama-tts` loads both GGUF models and encodes the reference voice on every
//! run: about 5.6 s per sentence on an RTX 5060 Ti, against ~9 s of actual
//! synthesis for a 7 s sentence. This process (`meetily --tts-server`) loads
//! the llama.cpp libraries of the installed runtime once and repeats
//! `llama-tts`'s pipeline for every request: same backend, sampler chain and
//! model-metadata sampling parameters, fresh KV cache and sampler state.
//!
//! The process is a background child like every other heavy computation
//! (ADR 0006): it runs only while it holds a background permit, starting a
//! recording kills it, and an idle one is unloaded after the configured time.

use super::llama_ffi as ffi;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::ffi::{CStr, CString};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FLAG: &str = "--tts-server";
const REPLY: &str = "RU_MEET_TTS ";
/// Context for one sentence: voice and text prompt plus at most `MAX_FRAMES`
/// generated frames, one position each.
const N_CTX: u32 = 4096;
/// `llama-tts`'s default `-n` limit.
const MAX_FRAMES: i32 = 512;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub(super) struct Paths {
    pub runtime: PathBuf,
    pub model: PathBuf,
    pub codec: PathBuf,
    pub speaker: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Request {
    text: String,
    output: PathBuf,
}

// ---------------------------------------------------------------------------
// Client (application side)
// ---------------------------------------------------------------------------

struct Server {
    paths: Paths,
    process: Arc<crate::background_process::Process>,
    replies: Mutex<mpsc::Receiver<String>>,
    busy: AtomicBool,
    last_used: Mutex<Instant>,
}

static SERVER: Mutex<Option<Arc<Server>>> = Mutex::new(None);
static WATCHDOG: std::sync::Once = std::sync::Once::new();

fn current() -> Option<Arc<Server>> {
    SERVER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Stop the process unless `keep` says otherwise; never waits for it.
fn retire(keep: impl Fn(&Server) -> bool) {
    let mut slot = SERVER.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_some_and(|server| !keep(server)) {
        if let Some(server) = slot.take() {
            server.process.stop();
            log::info!("Speech model unloaded");
        }
    }
}

/// Recording gets the machine: an idle speech process goes too.
fn stop_for_recording() {
    retire(|_| false);
    super::higgs::unload();
}

fn idle_limit() -> Option<Duration> {
    match super::commands::settings().unload_after_minutes {
        0 => None,
        minutes => Some(Duration::from_secs(u64::from(minutes) * 60)),
    }
}

fn start_watchdog() {
    WATCHDOG.call_once(|| {
        crate::background_work::on_recording(stop_for_recording);
        let _ = std::thread::Builder::new()
            .name("tts-idle".into())
            .spawn(|| loop {
                std::thread::sleep(Duration::from_secs(10));
                let Some(limit) = idle_limit() else { continue };
                super::higgs::unload_idle(limit);
                retire(|server| {
                    server.busy.load(Ordering::SeqCst)
                        || server.last_used.lock().unwrap_or_else(|e| e.into_inner()).elapsed() < limit
                });
            });
    });
}

/// Unload now, e.g. after the settings changed the model: every engine.
pub(super) fn unload() {
    retire(|_| false);
    super::higgs::unload();
}

/// Whether the Qwen process is up with its models loaded.
pub(super) fn is_loaded() -> bool {
    current().is_some_and(|server| matches!(server.process.try_wait(), Ok(None)))
}

/// Unload the Qwen process alone, before another engine takes the card.
pub(super) fn unload_qwen() {
    retire(|_| false);
}

/// Make sure the idle and recording rules cover a process started elsewhere.
pub(super) fn watch() {
    start_watchdog();
}

/// Speak `text` into the WAV `output` with a resident model.
///
/// `Ok(None)` means the speech process could not be started at all (an older
/// runtime, missing symbols): the caller falls back to `llama-tts`.
/// `Ok(Some(false))` means the work was cancelled or preempted by recording.
pub(super) fn synthesize(
    paths: &Paths,
    text: &str,
    output: &Path,
    keep_running: &dyn Fn() -> bool,
) -> Result<Option<bool>> {
    start_watchdog();
    loop {
        let Some(permit) =
            tauri::async_runtime::block_on(crate::background_work::acquire_while(keep_running))
        else {
            return Ok(Some(false));
        };
        let interrupted = permit.interruption();
        let server = match ensure(paths, keep_running, &interrupted)? {
            Some(server) => server,
            None if interrupted.is_cancelled() || !keep_running() => {
                drop(permit);
                if !keep_running() {
                    return Ok(Some(false));
                }
                continue;
            }
            None => return Ok(None),
        };
        let stop = server.process.clone();
        permit.stop_on_recording(Arc::new(move || stop.stop()));

        server.busy.store(true, Ordering::SeqCst);
        let result = request(&server, text, output, keep_running, &interrupted);
        server.busy.store(false, Ordering::SeqCst);
        *server.last_used.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
        drop(permit);

        match result {
            Ok(true) => return Ok(Some(true)),
            Ok(false) => {
                // Cancelled or preempted mid-sentence: the process is gone.
                retire(|current| !std::ptr::eq(current, &*server));
                let _ = std::fs::remove_file(output);
                if !keep_running() {
                    return Ok(Some(false));
                }
            }
            Err(error) => {
                retire(|current| !std::ptr::eq(current, &*server));
                return Err(error);
            }
        }
    }
}

/// The running process for `paths`, starting one if needed. `None` when it
/// did not come up (or was interrupted while loading).
fn ensure(
    paths: &Paths,
    keep_running: &dyn Fn() -> bool,
    interrupted: &tokio_util::sync::CancellationToken,
) -> Result<Option<Arc<Server>>> {
    if let Some(server) = current() {
        if server.paths == *paths && matches!(server.process.try_wait(), Ok(None)) {
            return Ok(Some(server));
        }
    }
    retire(|_| false);
    // One engine on the card: Higgs goes first.
    super::higgs::unload();

    let started = Instant::now();
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg(FLAG)
        .current_dir(&paths.runtime)
        .env("PATH", prepend_path(&paths.runtime))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (process, stdout) = crate::background_process::Process::spawn(&mut command)?;
    let stdout = stdout.context("The speech process has no output")?;
    let (sender, replies) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("tts-replies".into())
        .spawn(move || {
            for line in std::io::BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(reply) = line.strip_prefix(REPLY) {
                    if sender.send(reply.to_string()).is_err() {
                        break;
                    }
                }
            }
        });
    process.send(&serde_json::to_vec(paths)?)?;

    let server = Arc::new(Server {
        paths: paths.clone(),
        process,
        replies: Mutex::new(replies),
        busy: AtomicBool::new(true),
        last_used: Mutex::new(Instant::now()),
    });
    match wait_reply(&server, keep_running, interrupted)? {
        Some(reply) if reply == "ready" => {
            log::info!("Speech model loaded in {:.1}s", started.elapsed().as_secs_f32());
            server.busy.store(false, Ordering::SeqCst);
            *SERVER.lock().unwrap_or_else(|e| e.into_inner()) = Some(server.clone());
            Ok(Some(server))
        }
        Some(reply) => {
            server.process.stop();
            log::warn!("Speech process did not start ({reply}); using llama-tts");
            Ok(None)
        }
        None => {
            server.process.stop();
            Ok(None)
        }
    }
}

fn request(
    server: &Server,
    text: &str,
    output: &Path,
    keep_running: &dyn Fn() -> bool,
    interrupted: &tokio_util::sync::CancellationToken,
) -> Result<bool> {
    let request = Request {
        text: text.to_string(),
        output: output.to_path_buf(),
    };
    server.process.send(&serde_json::to_vec(&request)?)?;
    match wait_reply(server, keep_running, interrupted)? {
        Some(reply) if reply == "done" => {
            if !output.is_file() {
                bail!("speech synthesis produced no audio");
            }
            Ok(true)
        }
        Some(reply) => Err(anyhow!(
            "speech synthesis failed: {}",
            reply.strip_prefix("error ").unwrap_or(&reply)
        )),
        None => Ok(false),
    }
}

/// The next reply; `None` after stopping the process because the work was
/// cancelled or recording started. A process that exits is an error.
fn wait_reply(
    server: &Server,
    keep_running: &dyn Fn() -> bool,
    interrupted: &tokio_util::sync::CancellationToken,
) -> Result<Option<String>> {
    let replies = server.replies.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if interrupted.is_cancelled() || !keep_running() {
            server.process.stop();
            return Ok(None);
        }
        match replies.recv_timeout(Duration::from_millis(50)) {
            Ok(reply) => return Ok(Some(reply)),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if interrupted.is_cancelled() || !keep_running() {
                    return Ok(None);
                }
                bail!("the speech process exited unexpectedly");
            }
        }
    }
}

fn prepend_path(directory: &Path) -> std::ffi::OsString {
    let mut paths = vec![directory.to_path_buf()];
    if let Some(existing) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&existing));
    }
    std::env::join_paths(paths).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Server (child process side)
// ---------------------------------------------------------------------------

/// Called before Tauri starts, like the background worker.
pub fn run_if_requested() {
    if !std::env::args_os().any(|arg| arg == FLAG) {
        return;
    }
    let result = serve();
    if let Err(error) = &result {
        log::error!("Speech process: {error:#}");
        reply(&format!("error {error:#}"));
    }
    std::process::exit(if result.is_ok() { 0 } else { 1 });
}

fn reply(message: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{REPLY}{}", message.replace('\n', " "));
    let _ = stdout.flush();
}

fn serve() -> Result<()> {
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let paths: Paths = serde_json::from_str(&lines.next().context("No speech setup")??)?;
    let mut engine = unsafe { Engine::load(&paths)? };
    reply("ready");
    // The parent's death closes stdin and ends the loop.
    for line in lines {
        let request: Request = serde_json::from_str(&line?)?;
        match unsafe { engine.speak(&request.text) } {
            Ok(wav) => {
                let partial = request.output.with_extension("writing");
                std::fs::write(&partial, wav)?;
                std::fs::rename(&partial, &request.output)?;
                reply("done");
            }
            Err(error) => reply(&format!("error {error:#}")),
        }
    }
    Ok(())
}

/// Logs below a warning stay out of the application log: loading alone
/// prints hundreds of lines.
unsafe extern "C" fn quiet_log(
    level: ffi::ggml_log_level,
    text: *const std::os::raw::c_char,
    _: *mut std::os::raw::c_void,
) {
    if level >= ffi::GGML_LOG_LEVEL_WARN && level != ffi::GGML_LOG_LEVEL_CONT && !text.is_null() {
        let text = CStr::from_ptr(text).to_string_lossy();
        eprint!("[tts] {text}");
    }
}

struct Sampling {
    top_k: i32,
    top_p: f32,
    min_p: f32,
    temp: f32,
    penalty_last_n: i32,
    penalty_repeat: f32,
}

struct Engine {
    api: ffi::LlamaApi,
    model: *mut ffi::llama_model,
    context: *mut ffi::llama_context,
    mtmd: *mut ffi::mtmd_context,
    speaker: *mut ffi::mtmd_bitmap,
    sampler: *mut ffi::llama_sampler,
    sampling: Sampling,
    lang: CString,
}

fn library_names() -> [&'static str; 3] {
    if cfg!(windows) {
        ["ggml.dll", "llama.dll", "mtmd.dll"]
    } else {
        ["libggml.dylib", "libllama.dylib", "libmtmd.dylib"]
    }
}

unsafe fn open_library(path: &Path) -> Result<libloading::Library> {
    #[cfg(windows)]
    {
        // Resolve the library's own dependencies (ggml-base, ...) next to it.
        let library = libloading::os::windows::Library::load_with_flags(
            path,
            libloading::os::windows::LOAD_WITH_ALTERED_SEARCH_PATH,
        )
        .with_context(|| format!("Could not load {}", path.display()))?;
        Ok(library.into())
    }
    #[cfg(not(windows))]
    {
        libloading::Library::new(path).with_context(|| format!("Could not load {}", path.display()))
    }
}

fn c_path(path: &Path) -> Result<CString> {
    CString::new(path.to_string_lossy().as_bytes()).context("Path contains a NUL byte")
}

impl Engine {
    unsafe fn load(paths: &Paths) -> Result<Self> {
        let [ggml, llama, mtmd] = library_names().map(|name| paths.runtime.join(name));
        let api = ffi::LlamaApi::from_libraries(open_library(&ggml)?, open_library(&llama)?, open_library(&mtmd)?)
            .context("The speech runtime lacks a required function")?;

        (api.llama_log_set)(Some(quiet_log), std::ptr::null_mut());
        (api.mtmd_helper_log_set)(Some(quiet_log), std::ptr::null_mut());
        // `llama-tts` loads every backend next to its executable.
        (api.ggml_backend_load_all_from_path)(c_path(&paths.runtime)?.as_ptr());
        (api.llama_backend_init)();

        let mut model_params = (api.llama_model_default_params)();
        model_params.n_gpu_layers = 99; // `-ngl 99`: everything on the GPU
        let model = (api.llama_model_load_from_file)(c_path(&paths.model)?.as_ptr(), model_params);
        if model.is_null() {
            bail!("Could not load {}", paths.model.display());
        }

        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8) as i32;
        let mut context_params = (api.llama_context_default_params)();
        context_params.n_ctx = N_CTX;
        context_params.n_threads = threads;
        context_params.n_threads_batch = threads;
        context_params.embeddings = true; // hidden states feed the audio helper
        let context = (api.llama_init_from_model)(model, context_params);
        if context.is_null() {
            (api.llama_model_free)(model);
            bail!("Could not create the speech context");
        }

        let mut mtmd_params = (api.mtmd_context_params_default)();
        mtmd_params.use_gpu = true; // `--mmproj-offload`
        let mtmd = (api.mtmd_init_from_file)(c_path(&paths.codec)?.as_ptr(), model, mtmd_params);
        if mtmd.is_null() {
            (api.llama_free)(context);
            (api.llama_model_free)(model);
            bail!("Could not load {}", paths.codec.display());
        }

        let wrapper = (api.mtmd_helper_bitmap_init_from_file)(
            mtmd,
            c_path(&paths.speaker)?.as_ptr(),
            false,
            (api.mtmd_helper_init_opt_default)(),
        );
        if wrapper.bitmap.is_null() {
            bail!("Could not load the reference voice {}", paths.speaker.display());
        }

        let sampling = Self::sampling(&api, model);
        let sampler = Self::sampler_chain(&api, model, &sampling);
        Ok(Self {
            api,
            model,
            context,
            mtmd,
            speaker: wrapper.bitmap,
            sampler,
            sampling,
            lang: CString::new("russian").unwrap(),
        })
    }

    /// `llama-tts` defaults, overridden by the model's `general.sampling.*`
    /// metadata the way `common_init_sampler_from_model` does it.
    unsafe fn sampling(api: &ffi::LlamaApi, model: *const ffi::llama_model) -> Sampling {
        let meta = |key: &str| -> Option<String> {
            let key = CString::new(key).ok()?;
            let mut buffer = [0 as std::os::raw::c_char; 128];
            let written = (api.llama_model_meta_val_str)(model, key.as_ptr(), buffer.as_mut_ptr(), buffer.len());
            (written > 0).then(|| CStr::from_ptr(buffer.as_ptr()).to_string_lossy().into_owned())
        };
        let int = |key, default: i32| meta(key).and_then(|value| value.trim().parse().ok()).unwrap_or(default);
        let float = |key, default: f32| meta(key).and_then(|value| value.trim().parse().ok()).unwrap_or(default);
        Sampling {
            top_k: int("general.sampling.top_k", 40),
            top_p: float("general.sampling.top_p", 0.95),
            min_p: float("general.sampling.min_p", 0.05),
            temp: float("general.sampling.temp", 0.80),
            // `llama-tts` sets -1, which the penalties sampler clamps to 0: off.
            penalty_last_n: int("general.sampling.penalty_last_n", -1),
            penalty_repeat: float("general.sampling.penalty_repeat", 1.05),
        }
    }

    /// `common_sampler`'s default order with the neutral stages left out:
    /// penalties, top-k, top-p, min-p, temperature, then the random pick.
    unsafe fn sampler_chain(
        api: &ffi::LlamaApi,
        model: *const ffi::llama_model,
        sampling: &Sampling,
    ) -> *mut ffi::llama_sampler {
        let chain = (api.llama_sampler_chain_init)((api.llama_sampler_chain_default_params)());
        let add = |sampler| (api.llama_sampler_chain_add)(chain, sampler);
        if sampling.penalty_last_n > 0 && sampling.penalty_repeat != 1.0 {
            let vocab = (api.llama_model_get_vocab)(model);
            add((api.llama_sampler_init_penalties)(
                (api.llama_vocab_n_tokens)(vocab),
                sampling.penalty_last_n,
                sampling.penalty_repeat,
                0.0,
                0.0,
            ));
        }
        add((api.llama_sampler_init_top_k)(sampling.top_k));
        add((api.llama_sampler_init_top_p)(sampling.top_p, 0));
        add((api.llama_sampler_init_min_p)(sampling.min_p, 0));
        add((api.llama_sampler_init_temp_ext)(sampling.temp, 0.0, 1.0));
        add((api.llama_sampler_init_dist)(ffi::LLAMA_DEFAULT_SEED));
        chain
    }

    /// One sentence, as a mono 16-bit WAV.
    unsafe fn speak(&mut self, text: &str) -> Result<Vec<u8>> {
        let api = &self.api;
        // A fresh `llama-tts` starts empty: no cached positions, no sampler history.
        (api.llama_memory_clear)((api.llama_get_memory)(self.context), true);
        (api.llama_sampler_reset)(self.sampler);

        let generator = (api.mtmd_helper_gen_audio_init)(self.context, self.mtmd);
        if generator.is_null() {
            bail!("the model does not support audio generation");
        }
        struct Generator<'a>(&'a ffi::LlamaApi, *mut ffi::mtmd_helper_gen_audio);
        impl Drop for Generator<'_> {
            fn drop(&mut self) {
                unsafe { (self.0.mtmd_helper_gen_audio_free)(self.1) }
            }
        }
        let generator = Generator(api, generator);

        let prompt = text.as_bytes();
        let input = ffi::mtmd_helper_gen_audio_inp {
            seq_id: 0,
            prompt: prompt.as_ptr().cast(),
            prompt_len: prompt.len(),
            speaker_ref: self.speaker,
            lang: self.lang.as_ptr(),
            top_k: self.sampling.top_k,
            top_p: self.sampling.top_p,
            seed: ffi::LLAMA_DEFAULT_SEED,
            out_type: ffi::MTMD_HELPER_GEN_AUDIO_OUTTYPE_WAV,
        };
        if (api.mtmd_helper_gen_audio_set_input)(generator.1, &input) != 0 {
            bail!("set_input failed");
        }
        loop {
            match (api.mtmd_helper_gen_audio_step_prompt)(generator.1, 2048) {
                0 => break,
                remaining if remaining > 0 => {}
                _ => bail!("prompt processing failed"),
            }
        }

        let mut sampled = (api.llama_sampler_sample)(self.sampler, self.context, -1);
        let mut state: *const f32 = (api.llama_get_embeddings_ith)(self.context, -1);
        let mut frames = 0;
        let mut stop = false;
        while !stop && frames < MAX_FRAMES {
            let mut next: *const f32 = std::ptr::null();
            if (api.mtmd_helper_gen_audio_step_gen)(generator.1, sampled, state, &mut next, &mut stop) != 0 {
                bail!("generation failed at frame {frames}");
            }
            if next.is_null() {
                break;
            }
            frames += 1;
            state = next;
            sampled = (api.llama_sampler_sample)(self.sampler, self.context, -1);
        }

        let mut rate = 0;
        let mut data: *const std::os::raw::c_char = std::ptr::null();
        let mut length = 0usize;
        let mut samples = 0i64;
        if (api.mtmd_helper_gen_audio_get_output)(generator.1, &mut rate, &mut data, &mut length, &mut samples) != 0
            || data.is_null()
        {
            bail!("no audio was produced");
        }
        Ok(std::slice::from_raw_parts(data.cast::<u8>(), length).to_vec())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            (self.api.llama_sampler_free)(self.sampler);
            (self.api.mtmd_bitmap_free)(self.speaker);
            (self.api.mtmd_free)(self.mtmd);
            (self.api.llama_free)(self.context);
            (self.api.llama_model_free)(self.model);
        }
    }
}
