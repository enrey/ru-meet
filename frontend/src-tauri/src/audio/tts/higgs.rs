//! Higgs Audio v3 through audio.cpp's `audiocpp_server` (ADR 0012).
//!
//! The server runs as a child process on a free localhost port with one model
//! in its config. Each sentence is one offline `POST /v1/audio/speech` that
//! answers with a WAV, written as the 16-bit mono file the rest of the
//! pipeline reads. The process follows the rules of the resident Qwen process
//! (ADR 0010): a scheduler permit per sentence, stopped by a recording, and
//! unloaded when idle.

use anyhow::{anyhow, bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The model's id in the server config.
const MODEL_ID: &str = "higgs";
/// How long the server may take to answer `/health`; it loads no model at start.
const READY_WITHIN: Duration = Duration::from_secs(60);
/// The longest a sentence may take, the model's first load included.
const SENTENCE_WITHIN: Duration = Duration::from_secs(600);
/// Higgs counts `max_tokens` in codec frames of 40 ms, and the codebooks add
/// a few frames after the last sound.
const FRAMES_PER_SECOND: f64 = 25.0;
const CODEBOOK_DELAY: u32 = 8;
/// Seconds of sound per letter past which a take speaks on after its phrase.
const RUNAWAY_PER_CHAR: f64 = 0.13;
const RUNAWAY_SLACK: f64 = 3.0;
/// Takes of one sentence before the shortest runaway is kept.
const ATTEMPTS: u32 = 3;
/// The reference length the codec takes: whole hops of 960 samples at 24 kHz.
const REFERENCE_RATE: u32 = 24_000;
const REFERENCE_HOP: usize = 960;

/// Everything one server needs, resolved by the caller.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Paths {
    /// The folder of `audiocpp_server` and its libraries.
    pub runtime: PathBuf,
    pub model: PathBuf,
    /// Where the config, the server's output and prepared references go.
    pub data: PathBuf,
}

/// The voice to clone and what is said in it.
pub(super) struct Reference<'a> {
    pub audio: &'a Path,
    pub text: Option<&'a str>,
}

/// Sentences one pass of the model speaks together: the lanes of the pinned
/// release, or 1 while the folder holds another one.
pub(super) fn lanes(paths: &Paths) -> usize {
    ru_meet_audiocpp::RELEASE
        .as_ref()
        .filter(|release| release.is_in(&paths.runtime))
        .map_or(1, |release| release.lanes)
}

struct Server {
    paths: Paths,
    process: Arc<crate::background_process::Process>,
    base: String,
    busy: AtomicBool,
    last_used: Mutex<Instant>,
    /// The model answered once: it is in memory (the server loads it lazily).
    loaded: AtomicBool,
}

static SERVER: Mutex<Option<Arc<Server>>> = Mutex::new(None);

fn current() -> Option<Arc<Server>> {
    SERVER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Stop the server unless `keep` says otherwise; never waits for it.
fn retire(keep: impl Fn(&Server) -> bool) {
    let mut slot = SERVER.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_some_and(|server| !keep(server)) {
        if let Some(server) = slot.take() {
            server.process.stop();
            log::info!("Higgs speech model unloaded");
        }
    }
}

/// Whether the model is in memory now, so a sentence starts without loading it.
pub(super) fn is_loaded() -> bool {
    current().is_some_and(|server| {
        server.loaded.load(Ordering::SeqCst) && matches!(server.process.try_wait(), Ok(None))
    })
}

/// Unload now: the settings changed, or a recording starts.
pub(super) fn unload() {
    retire(|_| false);
}

/// Unload when no sentence came for `limit`; called by the speech watchdog.
pub(super) fn unload_idle(limit: Duration) {
    retire(|server| {
        server.busy.load(Ordering::SeqCst)
            || server.last_used.lock().unwrap_or_else(|e| e.into_inner()).elapsed() < limit
    });
}

fn http() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("an HTTP client")
    })
}

/// The seed every sentence starts from, unless `SEED_PER_SENTENCE`.
pub(super) const VOICE_SEED: u64 = 1_234_567;
/// Each sentence takes a seed of its own text, mixed with the block's seed.
/// Off: one seed for all of them keeps the timbre of a paragraph steadier
/// (heard on Vysotskiy's voice against a seed per sentence; a lower temperature was worse).
const SEED_PER_SENTENCE: bool = false;

/// The first seed of the takes of `text`.
fn first_seed(text: &str, seed: u64) -> u64 {
    if !SEED_PER_SENTENCE {
        return seed;
    }
    let key = if seed == VOICE_SEED { text.to_string() } else { format!("{text}\u{0}{seed}") };
    let digest = md5::compute(key.as_bytes()).0;
    u64::from_le_bytes(digest[..8].try_into().expect("eight bytes")) % (1 << 31)
}

/// Speak `text` into the WAV `output`. `Ok(false)`: cancelled or preempted by
/// a recording. `seed` is the take's seed, `VOICE_SEED` unless a block is
/// voiced anew.
pub(super) fn synthesize(
    paths: &Paths,
    text: &str,
    reference: Option<Reference>,
    output: &Path,
    seed: u64,
    keep_running: &dyn Fn() -> bool,
) -> Result<bool> {
    let reference = match reference {
        Some(reference) => Some((prepared_reference(&paths.data, reference.audio)?, reference.text)),
        None => None,
    };
    let (chars, limit) = length_limit(text);
    let mut best: Option<(f64, Vec<i16>)> = None;
    let first = first_seed(text, seed);
    for attempt in 0..ATTEMPTS {
        let seed = attempt_seed(first, attempt);
        let Some(samples) = take(paths, text, reference.as_ref().map(|(path, text)| (path.as_path(), *text)), seed, limit, keep_running)? else {
            return Ok(false);
        };
        let seconds = samples.len() as f64 / REFERENCE_RATE as f64;
        let runs_on = chars > 0 && seconds > limit;
        if starts_mid_sound(&samples) {
            log::debug!("Higgs take {} starts mid-sound", attempt + 1);
        }
        if !runs_on {
            write_wav(output, &smoothed(samples))?;
            return Ok(true);
        }
        log::warn!(
            "Higgs take {} of {ATTEMPTS} ran on: {seconds:.1}s for {chars} letters (limit {limit:.1}s)",
            attempt + 1
        );
        if best.as_ref().is_none_or(|(known, _)| seconds < *known) {
            best = Some((seconds, samples));
        }
    }
    let (_, samples) = best.context("Higgs gave no take")?;
    write_wav(output, &smoothed(samples))?;
    Ok(true)
}

/// The letters of `text` and the seconds past which its take ran on.
fn length_limit(text: &str) -> (usize, f64) {
    let chars = super::expression::strip(text).chars().filter(|c| c.is_alphanumeric()).count();
    let tags = super::expression::tags(text).len();
    let pace = if tags > 0 { 1.6 } else { 1.0 };
    (chars, RUNAWAY_PER_CHAR * chars as f64 * pace + RUNAWAY_SLACK + 1.5 * tags as f64)
}

fn attempt_seed(first: u64, attempt: u32) -> u64 {
    (first + u64::from(attempt) * 7919) % (1 << 31)
}

fn max_tokens(limit: f64) -> u32 {
    ((((limit + 1.0) * FRAMES_PER_SECOND).ceil() as u32) + CODEBOOK_DELAY).clamp(64, 2048)
}

/// One sentence of `synthesize_many` and the WAV it goes to.
pub(super) struct Wanted {
    pub text: String,
    pub output: PathBuf,
}

/// The sentences of one request: the scheduler's permit is held for all of
/// them, so other background work waits no longer than this takes.
const SENTENCES_PER_REQUEST: usize = 48;

/// The takes of one sentence so far.
struct Takes {
    index: usize,
    attempt: u32,
    best: Option<Vec<i16>>,
}

/// What came of one request.
enum Round {
    Done,
    Cancelled,
    /// The server went down for a recording; the rest is asked for again.
    Interrupted,
}

/// Speak `sentences` together, `lanes` at a time (ADR 0044). Every take is
/// held to the same length as in `synthesize`, and one that ran on is taken
/// again with the next seed. `Ok(false)`: cancelled.
pub(super) fn synthesize_many(
    paths: &Paths,
    sentences: &[Wanted],
    reference: Option<Reference>,
    seed: u64,
    keep_running: &dyn Fn() -> bool,
    spoken: &mut dyn FnMut(usize) -> Result<()>,
) -> Result<bool> {
    let reference = match reference {
        Some(reference) => Some((prepared_reference(&paths.data, reference.audio)?, reference.text)),
        None => None,
    };
    let reference = reference.as_ref().map(|(path, text)| (path.to_string_lossy(), *text));
    let mut waiting: std::collections::VecDeque<Takes> =
        (0..sentences.len()).map(|index| Takes { index, attempt: 0, best: None }).collect();
    while !waiting.is_empty() {
        let count = waiting.len().min(SENTENCES_PER_REQUEST);
        let mut asked: Vec<Option<Takes>> = waiting.drain(..count).map(Some).collect();
        let body = {
            let asked: Vec<ru_meet_audiocpp::batch::Sentence> = asked
                .iter()
                .flatten()
                .map(|takes| {
                    let text = sentences[takes.index].text.as_str();
                    ru_meet_audiocpp::batch::Sentence {
                        text,
                        seed: attempt_seed(first_seed(text, seed), takes.attempt),
                        max_tokens: max_tokens(length_limit(text).1),
                    }
                })
                .collect();
            let voice = reference
                .as_ref()
                .map(|(audio, text)| ru_meet_audiocpp::batch::Voice { audio: audio.as_ref(), text: *text });
            ru_meet_audiocpp::batch::request(MODEL_ID, voice.as_ref(), &asked)
        };
        let round = with_server(paths, keep_running, |server, interrupted| {
            speak_together(server, &body, keep_running, interrupted, &mut |position, wav| {
                let Some(mut takes) = asked.get_mut(position).and_then(Option::take) else {
                    bail!("Higgs answered for a sentence it was not asked for");
                };
                let wanted = &sentences[takes.index];
                let samples = decode_wav(&wav)?;
                let (chars, limit) = length_limit(&wanted.text);
                let seconds = samples.len() as f64 / f64::from(REFERENCE_RATE);
                takes.attempt += 1;
                if chars > 0 && seconds > limit {
                    log::warn!(
                        "Higgs take {} of {ATTEMPTS} ran on: {seconds:.1}s for {chars} letters (limit {limit:.1}s)",
                        takes.attempt
                    );
                    if takes.best.as_ref().is_none_or(|best| samples.len() < best.len()) {
                        takes.best = Some(samples);
                    }
                    if takes.attempt < ATTEMPTS {
                        waiting.push_back(takes);
                        return Ok(());
                    }
                } else {
                    takes.best = Some(samples);
                }
                let best = takes.best.context("Higgs gave no take")?;
                write_wav(&wanted.output, &smoothed(best))?;
                spoken(takes.index)
            })
        })?;
        for takes in asked.into_iter().flatten().rev() {
            waiting.push_front(takes);
        }
        match round {
            Some(Round::Done) | Some(Round::Interrupted) => {}
            Some(Round::Cancelled) | None => return Ok(false),
        }
    }
    Ok(true)
}

/// Runs `work` on the running server under a scheduler permit. `None` when
/// cancelled before it began.
fn with_server(
    paths: &Paths,
    keep_running: &dyn Fn() -> bool,
    work: impl FnOnce(&Server, &tokio_util::sync::CancellationToken) -> Result<Round>,
) -> Result<Option<Round>> {
    loop {
        let Some(permit) = tauri::async_runtime::block_on(crate::background_work::acquire_while(keep_running)) else {
            return Ok(None);
        };
        let interrupted = permit.interruption();
        let Some(server) = ensure(paths, keep_running, &interrupted)? else {
            drop(permit);
            if !keep_running() {
                return Ok(None);
            }
            continue;
        };
        let stop = server.process.clone();
        permit.stop_on_recording(Arc::new(move || stop.stop()));
        server.busy.store(true, Ordering::SeqCst);
        let round = work(&server, &interrupted);
        server.busy.store(false, Ordering::SeqCst);
        *server.last_used.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
        drop(permit);
        return match round {
            Ok(Round::Interrupted) => {
                retire(|current| !std::ptr::eq(current, &*server));
                Ok(Some(Round::Interrupted))
            }
            Ok(round) => {
                server.loaded.store(true, Ordering::SeqCst);
                Ok(Some(round))
            }
            Err(error) if matches!(server.process.try_wait(), Ok(Some(_))) => {
                retire(|current| !std::ptr::eq(current, &*server));
                Err(anyhow!("{error:#} ({})", output_tail(&paths.data)))
            }
            Err(error) => Err(error),
        };
    }
}

/// Sends one batch and hands over each sentence as it comes. A cancelled one
/// is only hung up on: the server drops it at the next finished sentence and
/// keeps the model loaded.
fn speak_together(
    server: &Server,
    body: &serde_json::Value,
    keep_running: &dyn Fn() -> bool,
    interrupted: &tokio_util::sync::CancellationToken,
    on_wav: &mut dyn FnMut(usize, Vec<u8>) -> Result<()>,
) -> Result<Round> {
    let stopped = || {
        if interrupted.is_cancelled() {
            server.process.stop();
            Some(Round::Interrupted)
        } else if !keep_running() {
            Some(Round::Cancelled)
        } else {
            None
        }
    };
    let result = tauri::async_runtime::block_on(async {
        let mut response = {
            let request = http()
                .post(format!("{}{}", server.base, ru_meet_audiocpp::batch::PATH))
                .timeout(SENTENCE_WITHIN)
                .json(body)
                .send();
            tokio::pin!(request);
            loop {
                tokio::select! {
                    answer = &mut request => break answer?,
                    _ = tokio::time::sleep(Duration::from_millis(50)) => {
                        if let Some(round) = stopped() {
                            return Ok(round);
                        }
                    }
                }
            }
        };
        let status = response.status();
        if !status.is_success() {
            bail!("Higgs answered {status}: {}", server_error(&response.bytes().await?));
        }
        let mut events = ru_meet_audiocpp::batch::Events::default();
        loop {
            let bytes = tokio::select! {
                bytes = response.chunk() => bytes?,
                _ = tokio::time::sleep(Duration::from_millis(50)) => {
                    match stopped() {
                        Some(round) => return Ok(round),
                        None => continue,
                    }
                }
            };
            let Some(bytes) = bytes else { bail!("Higgs stopped in the middle of a batch") };
            for event in events.push(&bytes)? {
                match event {
                    ru_meet_audiocpp::batch::Event::Spoken { index, wav } => on_wav(index, wav)?,
                    ru_meet_audiocpp::batch::Event::Done => return Ok(Round::Done),
                }
            }
        }
    });
    if result.is_err() && interrupted.is_cancelled() {
        return Ok(Round::Interrupted);
    }
    result
}

/// A take loud from its first 10 ms began mid-sound: Higgs went on from the
/// reference and cut the first syllable. A clean one starts in near-silence.
const CUT_START_LEVEL: i16 = 2000;

fn starts_mid_sound(samples: &[i16]) -> bool {
    let head = &samples[..samples.len().min(REFERENCE_RATE as usize / 100)];
    head.iter().any(|sample| sample.saturating_abs() > CUT_START_LEVEL)
}

/// Fade in and out over a few milliseconds, so a take that starts or stops
/// in sound does not click against the silence it is put next to.
const EDGE_FADE_SECONDS: f32 = 0.008;

fn smoothed(mut samples: Vec<i16>) -> Vec<i16> {
    let fade = ((EDGE_FADE_SECONDS * REFERENCE_RATE as f32) as usize).min(samples.len() / 2);
    let length = samples.len();
    for index in 0..fade {
        let gain = index as f32 / fade as f32;
        samples[index] = (samples[index] as f32 * gain) as i16;
        samples[length - 1 - index] = (samples[length - 1 - index] as f32 * gain) as i16;
    }
    samples
}

/// One take at `seed`, 24 kHz mono; `None` when cancelled.
fn take(
    paths: &Paths,
    text: &str,
    reference: Option<(&Path, Option<&str>)>,
    seed: u64,
    limit: f64,
    keep_running: &dyn Fn() -> bool,
) -> Result<Option<Vec<i16>>> {
    loop {
        let Some(permit) =
            tauri::async_runtime::block_on(crate::background_work::acquire_while(keep_running))
        else {
            return Ok(None);
        };
        let interrupted = permit.interruption();
        let server = match ensure(paths, keep_running, &interrupted)? {
            Some(server) => server,
            None => {
                drop(permit);
                if !keep_running() {
                    return Ok(None);
                }
                continue;
            }
        };
        let stop = server.process.clone();
        permit.stop_on_recording(Arc::new(move || stop.stop()));

        let mut body = serde_json::json!({
            "model": MODEL_ID,
            "input": text,
            "response_format": "wav",
            "options": {
                "temperature": 0.8,
                "top_k": 30,
                "top_p": 0.8,
                "seed": seed,
                "max_tokens": max_tokens(limit),
                "allow_incomplete_generation": true,
            },
        });
        if let Some((audio, transcript)) = reference {
            body["voice_ref"] = serde_json::json!({ "type": "path", "path": audio.to_string_lossy() });
            if let Some(transcript) = transcript.filter(|text| !text.trim().is_empty()) {
                body["reference_text"] = serde_json::json!(transcript);
            }
        }

        server.busy.store(true, Ordering::SeqCst);
        let answer = speak(&server, &body, keep_running, &interrupted);
        server.busy.store(false, Ordering::SeqCst);
        *server.last_used.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
        drop(permit);

        match answer {
            Ok(Some(wav)) => {
                server.loaded.store(true, Ordering::SeqCst);
                return decode_wav(&wav).map(Some);
            }
            Ok(None) => {
                retire(|current| !std::ptr::eq(current, &*server));
                if !keep_running() {
                    return Ok(None);
                }
            }
            Err(error) => {
                if matches!(server.process.try_wait(), Ok(Some(_))) {
                    retire(|current| !std::ptr::eq(current, &*server));
                    bail!("{error:#} ({})", output_tail(&paths.data));
                }
                return Err(error);
            }
        }
    }
}

/// The WAV the server answers with; `None` after stopping the process because
/// the work was cancelled or a recording started.
fn speak(
    server: &Server,
    body: &serde_json::Value,
    keep_running: &dyn Fn() -> bool,
    interrupted: &tokio_util::sync::CancellationToken,
) -> Result<Option<Vec<u8>>> {
    tauri::async_runtime::block_on(async {
        let request = async {
            let response = http()
                .post(format!("{}/v1/audio/speech", server.base))
                .timeout(SENTENCE_WITHIN)
                .json(body)
                .send()
                .await?;
            let status = response.status();
            let bytes = response.bytes().await?;
            if !status.is_success() {
                bail!("Higgs answered {status}: {}", server_error(&bytes));
            }
            Ok(bytes.to_vec())
        };
        tokio::pin!(request);
        loop {
            tokio::select! {
                answer = &mut request => return answer.map(Some),
                _ = tokio::time::sleep(Duration::from_millis(50)) => {
                    if interrupted.is_cancelled() || !keep_running() {
                        server.process.stop();
                        return Ok(None);
                    }
                }
            }
        }
    })
}

fn server_error(body: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|value| value.pointer("/error/message").and_then(|m| m.as_str()).map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(body).chars().take(300).collect())
}

/// The running server for `paths`, started when needed. `None` when the work
/// was cancelled while it started.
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
    super::server::unload_qwen();
    super::server::watch();

    let executable = paths.runtime.join(ru_meet_audiocpp::SERVER);
    if !executable.is_file() {
        bail!("The Higgs runtime is missing: {}", executable.display());
    }
    std::fs::create_dir_all(&paths.data)?;
    let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let threads = std::thread::available_parallelism().map_or(8, |count| count.get()).min(16);
    let lanes = lanes(paths);
    let session_options = if lanes > 1 {
        serde_json::json!({ "higgs_audio_tts.batch_lanes": lanes.to_string() })
    } else {
        serde_json::json!({})
    };
    let config = serde_json::json!({
        "host": "127.0.0.1",
        "port": port,
        "backend": ru_meet_audiocpp::BACKEND,
        "device": 0,
        "threads": threads,
        "lazy_load": true,
        "max_loaded_models": 0,
        "log_request_body": false,
        "models": [{
            "id": MODEL_ID,
            "family": ru_meet_audiocpp::FAMILY,
            "path": paths.model,
            "task": "tts",
            "mode": "offline",
            "session_options": session_options,
        }],
    });
    let config_path = paths.data.join("audiocpp_server.json");
    std::fs::write(&config_path, serde_json::to_vec_pretty(&config)?)?;
    let output = std::fs::File::create(paths.data.join("audiocpp_server.out"))?;

    let started = Instant::now();
    let mut command = Command::new(&executable);
    command
        .arg("--config")
        .arg(&config_path)
        .arg("--no-ui")
        .current_dir(&paths.runtime)
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output);
    let (process, _) = crate::background_process::Process::spawn(&mut command)
        .with_context(|| format!("Could not start {}", executable.display()))?;
    let server = Arc::new(Server {
        paths: paths.clone(),
        process,
        base: format!("http://127.0.0.1:{port}"),
        busy: AtomicBool::new(false),
        last_used: Mutex::new(Instant::now()),
        loaded: AtomicBool::new(false),
    });

    loop {
        if interrupted.is_cancelled() || !keep_running() {
            server.process.stop();
            return Ok(None);
        }
        if let Ok(Some(status)) = server.process.try_wait() {
            bail!("The Higgs server exited ({status}): {}", output_tail(&paths.data));
        }
        let health = tauri::async_runtime::block_on(
            http()
                .get(format!("{}/health", server.base))
                .timeout(Duration::from_secs(2))
                .send(),
        );
        if health.is_ok_and(|response| response.status().is_success()) {
            break;
        }
        if started.elapsed() > READY_WITHIN {
            server.process.stop();
            bail!("The Higgs server did not start: {}", output_tail(&paths.data));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    log::info!("Higgs server ready in {:.1}s", started.elapsed().as_secs_f32());
    *SERVER.lock().unwrap_or_else(|e| e.into_inner()) = Some(server.clone());
    Ok(Some(server))
}

/// The last lines the server printed, for an error.
fn output_tail(data: &Path) -> String {
    let text = std::fs::read_to_string(data.join("audiocpp_server.out")).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(6)..].join(" | ")
}

/// The reference as the codec takes it, kept by its content in `data/refs`:
/// 24 kHz mono 16-bit, padded with silence to whole hops.
fn prepared_reference(data: &Path, source: &Path) -> Result<PathBuf> {
    let (samples, rate) = super::summary_audio::read_wav(source)?;
    if rate != REFERENCE_RATE {
        bail!("The voice {} is not 24 kHz", source.display());
    }
    let digest = md5::compute(samples.iter().flat_map(|sample| sample.to_le_bytes()).collect::<Vec<_>>());
    let prepared = data.join("refs").join(format!("{digest:x}-{REFERENCE_VERSION}.wav"));
    if !prepared.is_file() {
        std::fs::create_dir_all(prepared.parent().expect("a refs folder"))?;
        write_wav(&prepared, &padded(samples))?;
    }
    Ok(prepared)
}

/// Bumped when `padded` changes, so references prepared before are redone.
const REFERENCE_VERSION: &str = "quiet1";
/// Bumped when takes come out otherwise (the reference, the seed, the edges),
/// so the sentences and blocks voiced before are voiced again.
pub(super) const TAKES_VERSION: &str = if SEED_PER_SENTENCE { "quiet1-edges1" } else { "quiet1-seed1" };
/// Higgs speaks on from where the reference ends: one ending in sound (a breath,
/// a word cut off) starts the take mid-sound, its first syllable cut. A second
/// of silence after it makes far fewer takes start so. Measured on
/// Vysotskiy's voice: 6 of 12 takes started loud, 2 of 12 with the silence.
const REFERENCE_FADE_SECONDS: f32 = 0.03;
const REFERENCE_SILENCE_SECONDS: f32 = 1.0;

fn padded(mut samples: Vec<i16>) -> Vec<i16> {
    let fade = ((REFERENCE_FADE_SECONDS * REFERENCE_RATE as f32) as usize).min(samples.len());
    let start = samples.len() - fade;
    for (offset, sample) in samples[start..].iter_mut().enumerate() {
        *sample = (*sample as f32 * (1.0 - (offset + 1) as f32 / fade as f32)) as i16;
    }
    let silent = samples.len() + (REFERENCE_SILENCE_SECONDS * REFERENCE_RATE as f32) as usize;
    let length = silent.div_ceil(REFERENCE_HOP).max(REFERENCE_RATE as usize / REFERENCE_HOP) * REFERENCE_HOP;
    samples.resize(length, 0);
    samples
}

fn write_wav(path: &Path, samples: &[i16]) -> Result<()> {
    let partial = path.with_extension("writing");
    super::summary_audio::write_wav(&partial, samples, REFERENCE_RATE)?;
    std::fs::rename(&partial, path)?;
    Ok(())
}

/// The server's WAV as 24 kHz mono 16-bit samples: PCM16 or float32, any
/// channel count, mixed down.
fn decode_wav(bytes: &[u8]) -> Result<Vec<i16>> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        bail!("Higgs did not answer with a WAV");
    }
    let mut at = 12;
    let mut format: Option<(u16, u16, u32, u16)> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into()?) as usize;
        let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
        if id == b"fmt " && body.len() >= 16 {
            let mut tag = u16::from_le_bytes(body[0..2].try_into()?);
            if tag == 0xFFFE && body.len() >= 26 {
                tag = u16::from_le_bytes(body[24..26].try_into()?);
            }
            format = Some((
                tag,
                u16::from_le_bytes(body[2..4].try_into()?),
                u32::from_le_bytes(body[4..8].try_into()?),
                u16::from_le_bytes(body[14..16].try_into()?),
            ));
        } else if id == b"data" {
            let (tag, channels, rate, bits) = format.ok_or_else(|| anyhow!("The Higgs WAV has no format"))?;
            if rate != REFERENCE_RATE {
                bail!("Higgs answered at {rate} Hz, not {REFERENCE_RATE}");
            }
            let channels = usize::from(channels.max(1));
            let values: Vec<f32> = match (tag, bits) {
                (1, 16) => body
                    .chunks_exact(2)
                    .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0)
                    .collect(),
                (3, 32) => body
                    .chunks_exact(4)
                    .map(|four| f32::from_le_bytes([four[0], four[1], four[2], four[3]]))
                    .collect(),
                _ => bail!("Higgs answered with an unsupported WAV (format {tag}, {bits} bits)"),
            };
            return Ok(values
                .chunks_exact(channels)
                .map(|frame| {
                    let mixed = frame.iter().sum::<f32>() / channels as f32;
                    (mixed.clamp(-1.0, 1.0) * 32767.0) as i16
                })
                .collect());
        }
        at += 8 + size + (size & 1);
    }
    bail!("The Higgs WAV has no audio data")
}

#[cfg(test)]
mod tests {
    use super::{decode_wav, padded, smoothed, starts_mid_sound};

    fn wav(format: u16, bits: u16, channels: u16, data: &[u8]) -> Vec<u8> {
        let mut bytes = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&format.to_le_bytes());
        bytes.extend_from_slice(&channels.to_le_bytes());
        bytes.extend_from_slice(&24_000u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&bits.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
        bytes.extend_from_slice(data);
        bytes
    }

    #[test]
    fn reads_pcm16_and_float_and_mixes_channels_down() {
        let pcm: Vec<u8> = [16384i16, -16384].iter().flat_map(|s| s.to_le_bytes()).collect();
        assert_eq!(decode_wav(&wav(1, 16, 1, &pcm)).unwrap(), vec![16383, -16383]);
        let float: Vec<u8> = [0.5f32, 0.0, -1.0, -1.0].iter().flat_map(|s| s.to_le_bytes()).collect();
        assert_eq!(decode_wav(&wav(3, 32, 2, &float)).unwrap(), vec![8191, -32767]);
        assert!(decode_wav(b"not a wav").is_err());
    }

    /// Higgs on the real server: `HIGGS_RUNTIME` (the server's folder),
    /// `HIGGS_MODEL` (the GGUF), `HIGGS_REF` (a 24 kHz voice) and optionally
    /// `HIGGS_REF_TEXT`; the sentences land in `HIGGS_OUT` (a folder).
    #[test]
    #[ignore = "needs audio.cpp, the Higgs model and a card"]
    fn speaks_on_the_real_server() {
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _reactor = runtime.enter();
        let out = std::path::PathBuf::from(var("HIGGS_OUT"));
        std::fs::create_dir_all(&out).unwrap();
        let paths = super::Paths {
            runtime: var("HIGGS_RUNTIME").into(),
            model: var("HIGGS_MODEL").into(),
            data: out.join("server"),
        };
        let reference = std::path::PathBuf::from(var("HIGGS_REF"));
        let reference_text = std::env::var("HIGGS_REF_TEXT").ok();
        let given = std::env::var("HIGGS_SENTENCES").ok();
        let sentences: Vec<&str> = match &given {
            Some(lines) => lines.lines().filter(|line| !line.trim().is_empty()).collect(),
            None => vec![
                "Память не хранит прошлое, она каждый раз собирает его заново.",
                "Именно поэтому два свидетеля одного события так часто рассказывают о нём по-разному.",
                "Да.",
            ],
        };
        for (index, sentence) in sentences.iter().enumerate() {
            let started = std::time::Instant::now();
            let output = out.join(format!("{index}.wav"));
            let reference = super::Reference { audio: &reference, text: reference_text.as_deref() };
            assert!(super::synthesize(&paths, sentence, Some(reference), &output, super::VOICE_SEED, &|| true).unwrap());
            let (samples, rate) = crate::audio::tts::summary_audio::read_wav(&output).unwrap();
            let seconds = samples.len() as f32 / rate as f32;
            let took = started.elapsed().as_secs_f32();
            eprintln!("{index}: {seconds:.1}s of speech in {took:.1}s ({:.2}x real time): {sentence}", seconds / took);
        }
        let wanted: Vec<super::Wanted> = sentences
            .iter()
            .enumerate()
            .map(|(index, text)| super::Wanted { text: text.to_string(), output: out.join(format!("batch-{index}.wav")) })
            .collect();
        let started = std::time::Instant::now();
        let mut heard = vec![0; wanted.len()];
        let voice = super::Reference { audio: &reference, text: reference_text.as_deref() };
        let whole = super::synthesize_many(&paths, &wanted, Some(voice), super::VOICE_SEED, &|| true, &mut |index| {
            heard[index] += 1;
            Ok(())
        });
        assert!(whole.unwrap());
        assert!(heard.iter().all(|times| *times == 1));
        let took = started.elapsed().as_secs_f32();
        let seconds: f32 = wanted
            .iter()
            .map(|wanted| {
                let (samples, rate) = crate::audio::tts::summary_audio::read_wav(&wanted.output).unwrap();
                samples.len() as f32 / rate as f32
            })
            .sum();
        eprintln!("together: {seconds:.1}s of speech in {took:.1}s ({:.2}x real time)", seconds / took);

        let heard = std::cell::Cell::new(0);
        let voice = super::Reference { audio: &reference, text: reference_text.as_deref() };
        let whole = super::synthesize_many(&paths, &wanted, Some(voice), super::VOICE_SEED, &|| heard.get() == 0, &mut |_| {
            heard.set(heard.get() + 1);
            Ok(())
        });
        assert!(!whole.unwrap());
        assert!(super::is_loaded());
        let started = std::time::Instant::now();
        let output = out.join("after-cancel.wav");
        let voice = super::Reference { audio: &reference, text: reference_text.as_deref() };
        assert!(super::synthesize(&paths, sentences[0], Some(voice), &output, super::VOICE_SEED, &|| true).unwrap());
        eprintln!("a sentence after a cancelled batch took {:.1}s", started.elapsed().as_secs_f32());
        super::unload();
    }

    #[test]
    fn pads_a_reference_to_whole_hops_and_a_second_at_least() {
        assert_eq!(padded(vec![1; 30_000]).len(), 54_720);
        assert_eq!(padded(vec![1; 30_720]).len(), 54_720);
        assert_eq!(padded(vec![1; 100]).len(), 24_960);
    }

    #[test]
    fn a_take_loud_from_its_start_began_mid_sound() {
        let mut clean = vec![0i16; 240];
        clean.extend(vec![9000; 2400]);
        assert!(!starts_mid_sound(&clean));
        assert!(starts_mid_sound(&vec![9000; 2400]));
    }

    #[test]
    fn a_take_fades_in_and_out() {
        let take = smoothed(vec![10_000; 24_000]);
        assert_eq!(take[0], 0);
        assert_eq!(*take.last().unwrap(), 0);
        assert_eq!(take[12_000], 10_000);
    }

    #[test]
    fn a_reference_fades_into_silence() {
        let padded = padded(vec![10_000; 48_000]);
        assert_eq!(padded[0], 10_000);
        assert!(padded[47_999].abs() < 100);
        assert!(padded[48_000..].iter().all(|sample| *sample == 0));
    }
}
