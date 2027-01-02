//! Stream and save recap blocks, and play existing meeting readings.

use super::commands::{can_speak, data_root, engine, engine_loaded, speaking_variant};
use super::qwen::Variant;
use super::{expression, text};
use crate::database::models::DateTimeUtc;
use crate::database::repositories::recap::{MeetingRecap, RecapRepository};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, Runtime};

const FILE_STEM: &str = "summary-speech";
const TIMINGS_FILE: &str = "summary-speech.json";
/// Bumped when the stitching or the timings change, so old files are redone.
const FORMAT_VERSION: u32 = 2;
const SENTENCE_GAP_SECONDS: f32 = 0.35;
const PARAGRAPH_GAP_SECONDS: f32 = 0.8;

/// One spoken word and when it is heard. Times are estimated: the model gives
/// no alignment, so each sentence's speech is shared between its words by
/// length, with pauses after punctuation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpokenWord {
    pub text: String,
    pub start: f32,
    pub end: f32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Timings {
    version: u32,
    digest: String,
    /// File name of the audio, in the same folder.
    audio: String,
    duration: f32,
    words: Vec<SpokenWord>,
}

/// One synthesis at a time: they all share the GPU.
static WORKER: Mutex<()> = Mutex::new(());

/// The player's queue of recap blocks being voiced; 0 when none. A block of
/// another queue stops before its next sentence, so the blocks voiced ahead
/// of a queue left behind do not hold the GPU from the new one.
static RECAP_QUEUE: AtomicU64 = AtomicU64::new(0);

/// How a recap block is turned into speech, chosen on the recap page.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeechOptions {
    /// Stress marks by RUAccent, for the checkpoint that reads them.
    pub stress: bool,
    /// «ё» put back by RUAccent's dictionary, for every model.
    pub yo: bool,
    /// Numbers, dates, money and units read as words in their case.
    pub normalize_text: bool,
    /// Silence trimmed and every sentence brought to one loudness.
    pub even_loudness: bool,
}

/// The texts blocks are spoken from under `options`: numbers as words, then
/// «ё» and stress marks. RU-Stress and Higgs read the marks: base Qwen gets
/// them, manual `+` included, removed. `None` when the dictionary is wanted
/// but not downloaded and `download` is off.
async fn speech_texts<R: Runtime>(
    app: &AppHandle<R>,
    texts: Vec<String>,
    options: SpeechOptions,
    variant: Variant,
    download: bool,
) -> Result<Option<Vec<String>>, String> {
    let texts: Vec<String> = if options.normalize_text {
        texts.iter().map(|text| super::normalize::normalize(text).text).collect()
    } else {
        texts
    };
    let entries = super::pronunciation::load(app);
    let texts: Vec<String> = texts.iter().map(|text| super::pronunciation::apply(&entries, variant, text)).collect();
    let reads_marks = matches!(variant, Variant::RuStress | Variant::Higgs);
    let marks = super::stress::Marks {
        stress: options.stress && reads_marks,
        yo: options.yo,
        content_only: variant == Variant::Higgs,
    };
    let Some(texts) = super::stress::stress_texts(app, texts, marks, download).await? else {
        return Ok(None);
    };
    Ok(Some(
        texts
            .iter()
            .map(|text| {
                if reads_marks {
                    super::stress::plus_to_acute(text)
                } else {
                    super::stress::strip_stress_marks(text)
                }
            })
            .collect(),
    ))
}

/// A recap block as it is voiced: by which voice, in what manner, saying what.
struct BlockSpeech {
    voice: String,
    /// The block's own Higgs tags, for every sentence; empty for other models.
    tags: String,
    spoken: String,
}

/// Whether Higgs is given its voice's transcript stress-marked: it follows
/// the marks of what it says only when the transcript has them too.
fn stressed_reference(variant: Variant, options: SpeechOptions) -> bool {
    variant == Variant::Higgs && options.stress
}

/// The transcript of `voice` stress-marked as Higgs reads what it says, or
/// `None` when the voice has none or the marks cannot be placed.
async fn stressed_transcript<R: Runtime>(app: &AppHandle<R>, voice: &str, options: SpeechOptions) -> Option<String> {
    let transcript = super::voices::transcript(app, voice)?;
    let marks = super::stress::Marks { stress: true, yo: options.yo, content_only: true };
    match super::stress::stress_texts(app, vec![transcript], marks, true).await {
        Ok(Some(marked)) => marked.into_iter().next(),
        Ok(None) => None,
        Err(error) => {
            log::warn!("Could not stress-mark the voice transcript: {error}");
            None
        }
    }
}

impl BlockSpeech {
    fn folder<R: Runtime>(&self, app: &AppHandle<R>, variant: Variant, options: SpeechOptions) -> Result<PathBuf> {
        let mut said = format!("{}{}", self.tags, self.spoken);
        if stressed_reference(variant, options) {
            said.push_str("\u{0}stressed-reference");
        }
        if variant == Variant::Higgs {
            said.push_str(&format!("\u{0}reference-{}", super::higgs::TAKES_VERSION));
        }
        Ok(recap_block_folder(&recap_block_root(app, variant, &self.voice)?, &block_key(&said, options)))
    }
}

/// Blocks as `variant` voices them: their settings split off, the rest
/// prepared by `speech_texts`.
async fn block_speech<R: Runtime>(
    app: &AppHandle<R>,
    texts: Vec<String>,
    options: SpeechOptions,
    variant: Variant,
    download: bool,
) -> Result<Option<Vec<BlockSpeech>>, String> {
    let mut settings = Vec::with_capacity(texts.len());
    let mut bodies = Vec::with_capacity(texts.len());
    for text in &texts {
        let leading = expression::leading(text);
        let voice = super::voices::resolve(app, leading.voice.as_deref());
        let tags = if variant == Variant::Higgs { leading.tags } else { String::new() };
        settings.push((voice, tags));
        bodies.push(leading.rest.to_string());
    }
    let Some(spoken) = speech_texts(app, bodies, options, variant, download).await? else {
        return Ok(None);
    };
    Ok(Some(
        settings
            .into_iter()
            .zip(spoken)
            .map(|((voice, tags), spoken)| BlockSpeech { voice, tags, spoken })
            .collect(),
    ))
}

/// The cache key of a block: what it says, and whether its loudness is evened.
fn block_key(text: &str, options: SpeechOptions) -> String {
    if options.even_loudness {
        format!("{text}\u{0}even")
    } else {
        text.to_string()
    }
}

fn pool<R: Runtime>(app: &AppHandle<R>) -> ru_meet_storage::SqlitePool {
    app.state::<crate::state::AppState>()
        .db_manager
        .pool()
        .clone()
}

/// The summary as the reading speaks it.
pub(crate) async fn summary_markdown(
    pool: &ru_meet_storage::SqlitePool,
    meeting_id: &str,
) -> Result<Option<String>> {
    let process =
        crate::database::repositories::summary::SummaryProcessesRepository::get_summary_data(
            pool, meeting_id,
        )
        .await
        .context("Could not load the summary")?;
    let Some(raw) = process.and_then(|process| process.result) else {
        return Ok(None);
    };
    let value: serde_json::Value =
        serde_json::from_str(&raw).context("The stored summary is not JSON")?;
    Ok(crate::summary::export::summary_to_markdown(&value)
        .filter(|markdown| !markdown.trim().is_empty()))
}

fn folder_for<R: Runtime>(
    app: &AppHandle<R>,
    folder: Option<&str>,
    meeting_id: &str,
) -> Result<PathBuf> {
    if let Some(folder) = folder.map(PathBuf::from).filter(|folder| folder.is_dir()) {
        return Ok(folder);
    }
    let digest = format!("{:x}", md5::compute(meeting_id.as_bytes()));
    Ok(data_root(app)?.join("summary-speech").join(digest))
}

fn digest(variant: &str, chunks: &[(usize, String)]) -> String {
    let mut source = format!("v{FORMAT_VERSION}\n{variant}");
    for (paragraph, chunk) in chunks {
        source.push_str(&format!("\n{paragraph}\t{chunk}"));
    }
    format!("{:x}", md5::compute(source.as_bytes()))
}

/// A synthesized sentence, cached by the checkpoint and its text.
fn sentence_path<R: Runtime>(app: &AppHandle<R>, variant: &str, sentence: &str) -> Result<PathBuf> {
    let name = format!("{:x}.wav", md5::compute(sentence.as_bytes()));
    Ok(data_root(app)?.join("tts-cache").join(variant).join(name))
}

fn read_timings(folder: &Path) -> Option<Timings> {
    let raw = std::fs::read_to_string(folder.join(TIMINGS_FILE)).ok()?;
    serde_json::from_str(&raw).ok()
}

pub(crate) struct SavedSummaryAudio {
    pub(crate) meeting_id: String,
    pub(crate) title: String,
    pub(crate) created_at: DateTimeUtc,
    pub(crate) audio: Option<SavedAudioFile>,
}

#[derive(Debug, Serialize)]
pub struct SavedAudioFile {
    path: String,
    duration: f32,
    /// When each word is heard in this file, for the recap blocks' highlight.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    words: Vec<SpokenWord>,
}

impl SavedAudioFile {
    fn with_words(mut self, words: Vec<SpokenWord>) -> Self {
        self.words = words;
        self
    }
}

/// The word times saved with the audio in `folder`.
fn saved_words(folder: &Path) -> Vec<SpokenWord> {
    read_timings(folder).map(|timings| timings.words).unwrap_or_default()
}

#[derive(Debug, Serialize)]
pub struct SavedRecap {
    pub(crate) title: String,
    #[serde(skip)]
    pub(crate) source: String,
    pub(crate) text: String,
    pub(crate) audio: Option<SavedAudioFile>,
    #[serde(skip)]
    pub(crate) linked: bool,
}

fn saved_audio_file<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    folder: Option<&str>,
) -> Result<Option<SavedAudioFile>> {
    let folder = folder_for(app, folder, meeting_id)?;
    saved_audio_in(&folder)
        .map(|(path, duration)| allow_saved_audio(app, path, duration))
        .transpose()
}

fn saved_audio_in(folder: &Path) -> Option<(PathBuf, f32)> {
    let timings = read_timings(folder)?;
    if !matches!(
        timings.audio.as_str(),
        "summary-speech.m4a" | "summary-speech.wav"
    ) || timings.duration <= 0.0
    {
        return None;
    }
    let audio = folder.join(&timings.audio);
    audio.is_file().then_some((audio, timings.duration))
}

pub(crate) fn has_saved_reading<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    folder: Option<&str>,
) -> bool {
    folder_for(app, folder, meeting_id)
        .ok()
        .and_then(|folder| saved_audio_in(&folder))
        .is_some()
}

fn allow_saved_audio<R: Runtime>(
    app: &AppHandle<R>,
    path: PathBuf,
    duration: f32,
) -> Result<SavedAudioFile> {
    app.asset_protocol_scope().allow_file(&path)?;
    Ok(SavedAudioFile {
        path: path.to_string_lossy().into_owned(),
        duration,
        words: Vec::new(),
    })
}

/// The recap's first voiceover, or the summary it started from, alongside the saved audio.
pub(crate) async fn get_meeting_recap<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
) -> Result<Option<SavedRecap>, String> {
    let pool = pool(&app);
    let Some(MeetingRecap { title, folder_path, linked, .. }) =
        RecapRepository::meeting_recap(&pool, &meeting_id)
            .await
            .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    let edited = RecapRepository::first_voiceover_text(&pool, &meeting_id)
        .await
        .map_err(|error| error.to_string())?;
    let source = summary_markdown(&pool, &meeting_id)
        .await
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    let text = edited.unwrap_or_else(|| source.clone());
    let audio = tokio::task::spawn_blocking(move || {
        saved_audio_file(&app, &meeting_id, folder_path.as_deref())
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    Ok(Some(SavedRecap {
        title,
        source,
        text,
        audio,
        linked,
    }))
}

/// List the audio already on disk, independently of the current text and TTS settings.
pub(crate) async fn list_meeting_recaps<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Vec<SavedSummaryAudio>, String> {
    let meetings = RecapRepository::meeting_recaps(&pool(&app))
        .await
        .map_err(|error| error.to_string())?;

    tokio::task::spawn_blocking(move || -> Result<Vec<SavedSummaryAudio>> {
        let mut readings = Vec::new();
        for MeetingRecap { meeting_id, title, created_at, folder_path: folder, linked } in meetings {
            let audio = saved_audio_file(&app, &meeting_id, folder.as_deref())?;
            if !linked && audio.is_none() {
                continue;
            }
            readings.push(SavedSummaryAudio {
                meeting_id,
                title,
                created_at,
                audio,
            });
        }
        Ok(readings)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RecapBlockAudioEvent {
    /// The speech model is loading before the first sentence: it can take a minute.
    Loading,
    Chunk { audio: SavedAudioFile, last: bool },
    Ready { audio: SavedAudioFile },
}

/// Read the current draft of a recap block using the same engine and sentence cache as summaries.
#[tauri::command]
pub async fn tts_recap_block_audio<R: Runtime>(
    app: AppHandle<R>,
    text: String,
    regenerate: Option<bool>,
    options: Option<SpeechOptions>,
    queue: Option<u64>,
    on_audio: tauri::ipc::Channel<RecapBlockAudioEvent>,
) -> Result<(), String> {
    if let Some(queue) = queue {
        RECAP_QUEUE.store(queue, Ordering::SeqCst);
    }
    let keep_running = move || queue.is_none_or(|queue| RECAP_QUEUE.load(Ordering::SeqCst) == queue);
    let options = options.unwrap_or_default();
    let variant = speaking_variant(&app);
    let block = block_speech(&app, vec![text], options, variant, true)
        .await?
        .and_then(|blocks| blocks.into_iter().next())
        .ok_or_else(|| "Could not prepare the block text".to_string())?;
    if variant == Variant::Higgs {
        super::voices::ensure_transcript(&app, &block.voice).await;
    }
    let reference = if stressed_reference(variant, options) {
        stressed_transcript(&app, &block.voice, options).await
    } else {
        None
    };
    tokio::task::spawn_blocking(move || -> Result<()> {
        let regenerate = regenerate.unwrap_or_default();
        let folder = block.folder(&app, variant, options)?;
        if regenerate || saved_audio_in(&folder).is_none() {
            if !can_speak(&app) {
                bail!("Recap speech is turned off or not installed");
            }
            std::fs::create_dir_all(&folder)?;
            if !engine_loaded(variant) {
                let _ = on_audio.send(RecapBlockAudioEvent::Loading);
            }
            let said: Vec<String> = text::summary_to_chunks(&block.spoken)
                .into_iter()
                .map(|(_, chunk)| text::spoken(&chunk))
                .collect();
            let built = build_audio(
                &app,
                &block.spoken,
                &folder,
                variant,
                Voicing { voice: &block.voice, tags: &block.tags, reference: reference.as_deref() },
                regenerate,
                options.even_loudness,
                keep_running,
                |done, total, path| {
                    let (samples, rate) = read_wav(path)?;
                    if rate == 0 || samples.is_empty() {
                        bail!("Speech synthesis produced no audio");
                    }
                    let duration = samples.len() as f32 / rate as f32;
                    let (from, to) = speech_span(&samples, rate);
                    let words = said
                        .get(done - 1)
                        .map(|sentence| word_times(sentence, from as f32 / rate as f32, to as f32 / rate as f32))
                        .unwrap_or_default();
                    let audio = allow_saved_audio(&app, path.to_path_buf(), duration)?.with_words(words);
                    let _ = on_audio.send(RecapBlockAudioEvent::Chunk {
                        audio,
                        last: done == total,
                    });
                    Ok(())
                },
            )?;
            if !built {
                bail!("The block audio could not be prepared");
            }
            let _ = tauri::Emitter::emit(&app, "recap-block-voiced", ());
        }
        let (path, duration) =
            saved_audio_in(&folder).context("The block audio could not be prepared")?;
        let audio = allow_saved_audio(&app, path, duration)?.with_words(saved_words(&folder));
        let _ = on_audio.send(RecapBlockAudioEvent::Ready { audio });
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

/// Stop voicing the blocks of `queue`, unless a newer queue took its place.
#[tauri::command]
pub fn tts_recap_stop(queue: u64) {
    let _ = RECAP_QUEUE.compare_exchange(queue, 0, Ordering::SeqCst, Ordering::SeqCst);
}

/// What each block says to the selected model under `options`: «ё», stress
/// marks and numbers as words, without the block's settings. `None` while the
/// stress dictionary is not downloaded; nothing is downloaded or voiced.
#[tauri::command]
pub async fn tts_recap_spoken_texts<R: Runtime>(
    app: AppHandle<R>,
    texts: Vec<String>,
    options: Option<SpeechOptions>,
) -> Result<Option<Vec<String>>, String> {
    let options = options.unwrap_or_default();
    let variant = speaking_variant(&app);
    Ok(block_speech(&app, texts, options, variant, false)
        .await?
        .map(|blocks| blocks.into_iter().map(|block| block.spoken).collect()))
}

/// Whether each exact block text already has a playable audio file under `options`.
#[tauri::command]
pub async fn tts_recap_blocks_ready<R: Runtime>(
    app: AppHandle<R>,
    texts: Vec<String>,
    options: Option<SpeechOptions>,
) -> Result<Vec<bool>, String> {
    let options = options.unwrap_or_default();
    let variant = speaking_variant(&app);
    let count = texts.len();
    let Some(blocks) = block_speech(&app, texts, options, variant, false).await? else {
        return Ok(vec![false; count]);
    };
    tokio::task::spawn_blocking(move || {
        blocks
            .iter()
            .map(|block| {
                !block.spoken.trim().is_empty()
                    && block
                        .folder(&app, variant, options)
                        .is_ok_and(|folder| saved_audio_in(&folder).is_some())
            })
            .collect()
    })
    .await
    .map_err(|error| error.to_string())
}

/// Get every saved block or report an incomplete reading, without starting synthesis.
#[tauri::command]
pub async fn tts_recap_cached_audio<R: Runtime>(
    app: AppHandle<R>,
    texts: Vec<String>,
    options: Option<SpeechOptions>,
) -> Result<Option<Vec<SavedAudioFile>>, String> {
    if texts.is_empty() {
        return Ok(None);
    }
    let options = options.unwrap_or_default();
    let selected = speaking_variant(&app);
    let mut candidates: Vec<(Variant, Vec<BlockSpeech>)> = Vec::new();
    for variant in std::iter::once(selected).chain(Variant::all().into_iter().filter(|variant| *variant != selected)) {
        if let Some(blocks) = block_speech(&app, texts.clone(), options, variant, false).await? {
            candidates.push((variant, blocks));
        }
    }
    tokio::task::spawn_blocking(move || {
        let mut files = Vec::with_capacity(texts.len());
        for index in 0..texts.len() {
            let Some((folder, (path, duration))) = candidates.iter().find_map(|(variant, blocks)| {
                let folder = blocks[index].folder(&app, *variant, options).ok()?;
                let saved = saved_audio_in(&folder)?;
                Some((folder, saved))
            }) else {
                return Ok(None);
            };
            files.push(
                allow_saved_audio(&app, path, duration)
                    .map_err(|error| error.to_string())?
                    .with_words(saved_words(&folder)),
            );
        }
        Ok(Some(files))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Where the user wants the whole recap's speech saved, asked with a save dialog.
#[tauri::command]
pub async fn pick_recap_audio_path<R: Runtime>(app: AppHandle<R>, title: String) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let name: String = title
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { '_' } else { c })
        .collect();
    let name = match name.trim().trim_end_matches('.') {
        "" => "recap".to_string(),
        name => name.to_string(),
    };
    tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .add_filter("MP3", &["mp3"])
            .set_file_name(format!("{name}.mp3"))
            .blocking_save_file()
            .map(|path| path.to_string())
    })
    .await
    .map_err(|error| error.to_string())
}

/// Save the speech of every block as an MP3 at `path`, in a task: blocks not
/// voiced yet are voiced first, saved ones are reused. Returns once queued.
#[tauri::command]
pub async fn tts_recap_export_audio<R: Runtime>(
    app: AppHandle<R>,
    recap_id: String,
    title: String,
    texts: Vec<String>,
    options: Option<SpeechOptions>,
    path: String,
) -> Result<(), String> {
    let texts: Vec<String> = texts.into_iter().filter(|text| !text.trim().is_empty()).collect();
    if texts.is_empty() {
        return Err("There is nothing to read in this recap".into());
    }
    queue_recap_audio(app, recap_id, title, texts, options.unwrap_or_default(), PathBuf::from(path))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecapAudioSaved {
    recap_id: String,
    title: String,
    path: String,
    error: Option<String>,
}

/// Queue the saving of a recap's audio, unless one for the recap is under way.
pub(crate) fn queue_recap_audio<R: Runtime>(
    app: AppHandle<R>,
    recap_id: String,
    title: String,
    texts: Vec<String>,
    options: SpeechOptions,
    path: PathBuf,
) -> Result<(), String> {
    let action = crate::tasks::Action::RecapAudio {
        recap_id: recap_id.clone(),
        title: title.clone(),
        texts: texts.clone(),
        options,
        path: path.clone(),
    };
    if crate::tasks::is_active(&action) {
        return Err("The recap audio is already being saved".into());
    }
    let task = crate::tasks::Task::register(action);
    tauri::async_runtime::spawn(async move {
        task.run(async move {
            let result = export_recap_audio(&app, texts, options, path.clone(), crate::tasks::current()).await;
            if let Err(error) = &result {
                crate::tasks::fail_current(error);
            }
            use tauri::Emitter;
            let _ = app.emit(
                "recap-audio-saved",
                RecapAudioSaved { recap_id, title, path: path.to_string_lossy().into_owned(), error: result.err() },
            );
        })
        .await;
    });
    Ok(())
}

async fn export_recap_audio<R: Runtime>(
    app: &AppHandle<R>,
    texts: Vec<String>,
    options: SpeechOptions,
    output: PathBuf,
    task: Option<u64>,
) -> Result<(), String> {
    let blocks = voiced_blocks(app, texts, options, task).await?;
    tokio::task::spawn_blocking(move || {
        join_blocks(&blocks, &output, &["-c:a", "libmp3lame", "-b:a", "128k"]).map(|_| ())
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

pub(crate) struct VoicedBlock {
    pub(crate) path: PathBuf,
    pub(crate) duration: f32,
    pub(crate) words: Vec<SpokenWord>,
}

pub(crate) fn blocks_digest<'a>(files: impl IntoIterator<Item = &'a Path>) -> String {
    let mut digest = md5::Context::new();
    for file in files {
        let changed = std::fs::metadata(file).and_then(|data| data.modified()).ok();
        digest.consume(format!("{}\0{changed:?}\0", file.display()));
    }
    format!("{:x}", digest.compute())
}

pub(crate) async fn ready_blocks_digest<R: Runtime>(
    app: AppHandle<R>,
    texts: Vec<String>,
    options: SpeechOptions,
) -> Result<Option<String>, String> {
    let variant = speaking_variant(&app);
    let Some(blocks) = block_speech(&app, texts, options, variant, false).await? else {
        return Ok(None);
    };
    tokio::task::spawn_blocking(move || {
        let files: Option<Vec<PathBuf>> = blocks
            .iter()
            .map(|block| Some(saved_audio_in(&block.folder(&app, variant, options).ok()?)?.0))
            .collect();
        files.map(|files| blocks_digest(files.iter().map(PathBuf::as_path)))
    })
    .await
    .map_err(|error| error.to_string())
}

pub(crate) async fn voiced_blocks<R: Runtime>(
    app: &AppHandle<R>,
    texts: Vec<String>,
    options: SpeechOptions,
    task: Option<u64>,
) -> Result<Vec<VoicedBlock>, String> {
    let variant = speaking_variant(app);
    let blocks = block_speech(app, texts, options, variant, true)
        .await?
        .ok_or_else(|| "Could not prepare the block text".to_string())?;
    let mut references = std::collections::HashMap::new();
    for block in &blocks {
        if references.contains_key(&block.voice) {
            continue;
        }
        if variant == Variant::Higgs {
            super::voices::ensure_transcript(app, &block.voice).await;
        }
        let reference = if stressed_reference(variant, options) {
            stressed_transcript(app, &block.voice, options).await
        } else {
            None
        };
        references.insert(block.voice.clone(), reference);
    }
    let app = app.clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<VoicedBlock>> {
        let total = blocks.len() as u32;
        let mut files = Vec::with_capacity(blocks.len());
        for (index, block) in blocks.iter().enumerate() {
            if let Some(task) = task {
                crate::tasks::set_progress(task, index as u32, total);
            }
            let folder = block.folder(&app, variant, options)?;
            if saved_audio_in(&folder).is_none() {
                if !can_speak(&app) {
                    bail!("Recap speech is turned off or not installed");
                }
                std::fs::create_dir_all(&folder)?;
                let reference = references.get(&block.voice).cloned().flatten();
                let built = build_audio(
                    &app,
                    &block.spoken,
                    &folder,
                    variant,
                    Voicing { voice: &block.voice, tags: &block.tags, reference: reference.as_deref() },
                    false,
                    options.even_loudness,
                    || true,
                    |_, _, _| Ok(()),
                )?;
                if !built {
                    bail!("The block audio could not be prepared");
                }
            }
            let (path, duration) = saved_audio_in(&folder).context("The block audio could not be prepared")?;
            files.push(VoicedBlock { path, duration, words: saved_words(&folder) });
        }
        if let Some(task) = task {
            crate::tasks::set_progress(task, total, total);
        }
        Ok(files)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

const JOINED_RATE: u32 = 24_000;

fn ffmpeg_command(ffmpeg: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(ffmpeg);
    command.args(["-y", "-loglevel", "error"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub(crate) fn join_blocks(blocks: &[VoicedBlock], output: &Path, codec: &[&str]) -> Result<Vec<f32>> {
    use std::process::Stdio;
    let ffmpeg = crate::audio::ffmpeg::find_ffmpeg_path().context("ffmpeg is needed to save the recap audio")?;
    let extension = output.extension().and_then(|extension| extension.to_str()).unwrap_or("mp3");
    let partial = output.with_extension(format!("partial.{extension}"));
    let rate = JOINED_RATE.to_string();
    let raw = ["-f", "s16le", "-ar", rate.as_str(), "-ac", "1"];
    let write = || -> Result<Vec<f32>> {
        let mut encoder = ffmpeg_command(&ffmpeg)
            .args(raw)
            .args(["-i", "-"])
            .args(codec)
            .arg(&partial)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("Could not run ffmpeg")?;
        let mut input = encoder.stdin.take().context("Could not run ffmpeg")?;
        let fed = (|| -> Result<Vec<f32>> {
            use std::io::Write;
            let mut starts = Vec::with_capacity(blocks.len());
            let mut written = 0usize;
            for (index, block) in blocks.iter().enumerate() {
                let decoded = ffmpeg_command(&ffmpeg)
                    .arg("-i")
                    .arg(&block.path)
                    .args(raw)
                    .arg("-")
                    .output()
                    .context("Could not run ffmpeg")?;
                if !decoded.status.success() {
                    bail!("ffmpeg could not read a block: {}", String::from_utf8_lossy(&decoded.stderr).trim());
                }
                starts.push(written as f32 / JOINED_RATE as f32);
                let gap = if index + 1 < blocks.len() { PARAGRAPH_GAP_SECONDS } else { 0.0 };
                let speech = (block.duration * JOINED_RATE as f32).round() as usize;
                let mut samples = decoded.stdout;
                samples.resize(speech * 2, 0);
                samples.resize((speech + (gap * JOINED_RATE as f32) as usize) * 2, 0);
                written += samples.len() / 2;
                input.write_all(&samples).context("ffmpeg stopped before the end")?;
            }
            Ok(starts)
        })();
        drop(input);
        let result = encoder.wait_with_output().context("Could not run ffmpeg")?;
        if !result.status.success() {
            bail!("ffmpeg could not save the recap audio: {}", String::from_utf8_lossy(&result.stderr).trim());
        }
        let starts = fed?;
        std::fs::rename(&partial, output).context("Could not save the recap audio")?;
        Ok(starts)
    };
    let saved = write();
    if saved.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    saved
}

fn recap_block_root<R: Runtime>(app: &AppHandle<R>, variant: Variant, voice: &str) -> Result<PathBuf> {
    let root = data_root(app)?.join("recap-block-speech");
    let root = if variant == Variant::RuStress {
        root.join(variant.id())
    } else {
        root
    };
    Ok(match super::voices::cache_tag(voice) {
        tag if tag.is_empty() => root,
        tag => root.join(format!("voice{tag}")),
    })
}

fn recap_block_folder(root: &Path, text: &str) -> PathBuf {
    root.join(format!("{:x}", md5::compute(text.as_bytes())))
}

/// Who reads a block, and the Higgs tags every sentence of it takes.
#[derive(Clone, Copy)]
struct Voicing<'a> {
    voice: &'a str,
    tags: &'a str,
    /// The voice's transcript stress-marked, for Higgs; `None` keeps its own.
    reference: Option<&'a str>,
}

fn build_audio<R: Runtime>(
    app: &AppHandle<R>,
    markdown: &str,
    folder: &Path,
    variant: Variant,
    voicing: Voicing,
    regenerate: bool,
    even: bool,
    keep_running: impl Fn() -> bool,
    progress: impl Fn(usize, usize, &Path) -> Result<()>,
) -> Result<bool> {
    let _worker = WORKER
        .lock()
        .map_err(|_| anyhow!("The speech worker lock is poisoned"))?;
    let Some(preparation_permit) =
        tauri::async_runtime::block_on(crate::background_work::acquire_while(&keep_running))
    else {
        return Ok(false);
    };
    let chunks = text::summary_to_chunks(markdown);
    if chunks.is_empty() {
        bail!("There is nothing to read in this summary");
    }
    let mut cache = format!("{}{}", variant.id(), super::voices::cache_tag(voicing.voice));
    if voicing.reference.is_some() {
        cache.push_str("+stressed-reference");
    }
    if variant == Variant::Higgs {
        cache.push_str(&format!("+{}", super::higgs::TAKES_VERSION));
    }
    let flavour = format!("{cache}{}", voicing.tags);
    let flavour = if even { format!("{flavour}+even") } else { flavour };
    let wanted = digest(&flavour, &chunks);
    if !regenerate
        && read_timings(folder).is_some_and(|timings| {
            timings.digest == wanted && folder.join(&timings.audio).is_file()
        })
    {
        return Ok(true);
    }

    let started = std::time::Instant::now();
    let total = chunks.len();
    let mut sentences: Vec<PathBuf> = Vec::with_capacity(total);
    let mut synthesized = 0;
    let mut render = Render {
        app,
        variant,
        voice: voicing.voice.to_string(),
        tags: voicing.tags.to_string(),
        reference: voicing.reference.map(str::to_string),
        cache,
        regenerate,
        seed: take_seed(regenerate),
        even,
        fresh: folder.join("fresh-sentences"),
        rate: 1.0,
        said: HashSet::new(),
        synthesized: &mut synthesized,
    };
    drop(preparation_permit);
    let finish_sentence = || true;
    while sentences.len() < total {
        if !keep_running() {
            return Ok(false);
        }
        let index = sentences.len();
        let Some(path) = render.chunk(index, &chunks[index].1, &finish_sentence)? else {
            return Ok(false);
        };
        progress(index + 1, total, &path)?;
        sentences.push(path);
        if index == 0 {
            let whole = render.say_ahead(&chunks, &keep_running, &mut |render| {
                while let Some((_, chunk)) = chunks.get(sentences.len()) {
                    let index = sentences.len();
                    if !render.is_said(index, chunk)? {
                        break;
                    }
                    let path = render.chunk(index, chunk, &finish_sentence)?.context("A spoken sentence is gone")?;
                    progress(index + 1, total, &path)?;
                    sentences.push(path);
                }
                Ok(())
            })?;
            if !whole {
                return Ok(false);
            }
        }
    }

    let spoken_chunks: Vec<(usize, String)> = chunks
        .iter()
        .map(|(paragraph, chunk)| (*paragraph, text::spoken(chunk)))
        .collect();
    let (audio, duration, words) = tauri::async_runtime::block_on(
        crate::background_worker::pack_speech(app, folder, spoken_chunks, sentences, &finish_sentence),
    )?;
    let timings = Timings {
        version: FORMAT_VERSION,
        digest: wanted,
        audio,
        duration,
        words,
    };
    let partial = folder.join(format!("{TIMINGS_FILE}.partial"));
    std::fs::write(&partial, serde_json::to_vec(&timings)?)?;
    std::fs::rename(&partial, folder.join(TIMINGS_FILE))?;
    log::info!(
        "Prepared speech: {total} sentences ({synthesized} new), {duration:.1}s of audio, in {:.1}s",
        started.elapsed().as_secs_f32()
    );
    Ok(true)
}

/// Turns chunks into sentence files: what the model says, the pauses and tempo
/// the markup asks for, and the even loudness the page asks for.
struct Render<'a, R: Runtime> {
    app: &'a AppHandle<R>,
    variant: Variant,
    voice: String,
    /// The block's Higgs tags, put before each utterance.
    tags: String,
    /// The transcript Higgs is given for the voice, when not its own.
    reference: Option<String>,
    /// The sentence cache folder: the checkpoint and the voice.
    cache: String,
    regenerate: bool,
    /// The Higgs seed of every sentence of the block.
    seed: u64,
    even: bool,
    /// Where a regenerated block keeps its sentences, apart from the cache.
    fresh: PathBuf,
    /// The tempo set by the last `[rate:…]` of the block.
    rate: f32,
    /// Files of a regenerated block that `say_ahead` already spoke anew.
    said: HashSet<PathBuf>,
    synthesized: &'a mut usize,
}

/// The utterances of chunk `index` under the names `Render::say` knows them by.
fn utterances(index: usize, chunk: &str) -> Vec<(String, String)> {
    let pieces = text::pieces(chunk);
    let whole = matches!(pieces.as_slice(), [text::Piece::Say(_)]);
    pieces
        .into_iter()
        .enumerate()
        .filter_map(|(part, piece)| match piece {
            text::Piece::Say(say) if whole => Some((index.to_string(), say.to_string())),
            text::Piece::Say(say) => Some((format!("{index}-{part}"), say.to_string())),
            _ => None,
        })
        .collect()
}

impl<R: Runtime> Render<'_, R> {
    /// What the model is given for an utterance and the file it goes to.
    fn utterance(&self, name: &str, text: &str) -> Result<(String, PathBuf)> {
        let text = if self.variant == Variant::Higgs {
            expression::with_block_tags(&self.tags, text)
        } else {
            expression::strip(text)
        };
        let path = if self.regenerate {
            self.fresh.join(format!("{name}.wav"))
        } else {
            sentence_path(self.app, &self.cache, &text)?
        };
        Ok((text, path))
    }

    fn has(&self, path: &Path) -> bool {
        path.is_file() && (!self.regenerate || self.said.contains(path))
    }

    /// Whether `chunk` needs nothing more of the model.
    fn is_said(&self, index: usize, chunk: &str) -> Result<bool> {
        if !self.regenerate && self.made_path(chunk)?.is_file() {
            return Ok(true);
        }
        for (name, text) in utterances(index, chunk) {
            if !self.has(&self.utterance(&name, &text)?.1) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Has the model speak the utterances `chunks` still lack, many at a time
    /// when it can (ADR 0044); `advance` runs after each of them. The first
    /// chunk is spoken before, alone: that way it is heard sooner.
    fn say_ahead(
        &mut self,
        chunks: &[(usize, String)],
        keep_running: &impl Fn() -> bool,
        advance: &mut dyn FnMut(&mut Self) -> Result<()>,
    ) -> Result<bool> {
        if self.variant != Variant::Higgs {
            return Ok(true);
        }
        let engine = engine(self.app, self.variant, &self.voice, self.reference.as_deref())?;
        if engine.lanes() < 2 {
            return Ok(true);
        }
        let mut wanted = Vec::new();
        let mut files: Vec<PathBuf> = Vec::new();
        for (index, (_, chunk)) in chunks.iter().enumerate().skip(1) {
            if self.is_said(index, chunk)? {
                continue;
            }
            for (name, text) in utterances(index, chunk) {
                let (text, path) = self.utterance(&name, &text)?;
                if self.has(&path) || files.contains(&path) {
                    continue;
                }
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                wanted.push(super::higgs::Wanted { text, output: path.with_extension("partial.wav") });
                files.push(path);
            }
        }
        if wanted.len() < 2 {
            return Ok(true);
        }
        engine.synthesize_many(&wanted, self.seed, keep_running, &mut |index| {
            self.keep(&wanted[index].text, &files[index])?;
            advance(self)
        })
    }

    /// Takes the finished `partial.wav` of an utterance as its file.
    fn keep(&mut self, text: &str, path: &Path) -> Result<()> {
        std::fs::rename(path.with_extension("partial.wav"), path)?;
        *self.synthesized += 1;
        if self.regenerate {
            replace_cached(path, &sentence_path(self.app, &self.cache, text)?)?;
            self.said.insert(path.to_path_buf());
        }
        Ok(())
    }

    /// The model's audio of one utterance, synthesized when missing.
    fn say(&mut self, name: &str, text: &str, keep_running: &impl Fn() -> bool) -> Result<Option<PathBuf>> {
        let (text, path) = self.utterance(name, text)?;
        let text = text.as_str();
        if !self.has(&path) {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let partial = path.with_extension("partial.wav");
            let engine = engine(self.app, self.variant, &self.voice, self.reference.as_deref())?;
            if !engine.synthesize(text, &partial, self.seed, keep_running)? {
                return Ok(None);
            }
            self.keep(text, &path)?;
        }
        Ok(Some(path))
    }

    /// Where chunk `chunk` put together from its pieces is cached.
    fn made_path(&self, chunk: &str) -> Result<PathBuf> {
        let mut key = format!("{chunk}\u{0}{}\u{0}{}", self.rate, self.even);
        if !self.tags.is_empty() {
            key.push_str(&format!("\u{0}{}", self.tags));
        }
        Ok(data_root(self.app)?
            .join("tts-cache")
            .join(&self.cache)
            .join("made")
            .join(format!("{:x}.wav", md5::compute(key.as_bytes()))))
    }

    /// The file of chunk `index`: the model's own when it is one plain
    /// utterance, otherwise its pieces put together.
    fn chunk(&mut self, index: usize, chunk: &str, keep_running: &impl Fn() -> bool) -> Result<Option<PathBuf>> {
        let pieces = text::pieces(chunk);
        let unchanged = (self.rate - 1.0).abs() < 0.01;
        if let [text::Piece::Say(say)] = pieces.as_slice() {
            if unchanged && !self.even {
                return self.say(&index.to_string(), say, keep_running);
            }
        }
        let cached = self.made_path(chunk)?;
        let made = if self.regenerate {
            self.fresh.join(format!("{index}-made.wav"))
        } else {
            cached.clone()
        };
        if !self.regenerate && made.is_file() {
            for piece in &pieces {
                if let text::Piece::Rate(rate) = piece {
                    self.rate = *rate;
                }
            }
            return Ok(Some(made));
        }
        let mut samples: Vec<f32> = Vec::new();
        let mut sample_rate = 0;
        let mut silence_ms = 0;
        for (part, piece) in pieces.iter().enumerate() {
            match piece {
                text::Piece::Rate(rate) => self.rate = *rate,
                text::Piece::Pause(ms) => silence_ms += ms,
                text::Piece::Say(say) => {
                    let Some(path) = self.say(&format!("{index}-{part}"), say, keep_running)? else {
                        return Ok(None);
                    };
                    let path = if (self.rate - 1.0).abs() < 0.01 {
                        path
                    } else {
                        let stretched = path.with_extension(format!("x{}.wav", (self.rate * 100.0).round()));
                        if self.regenerate || !stretched.is_file() {
                            stretch(&path, &stretched, self.rate)?;
                        }
                        stretched
                    };
                    let (audio, rate) = read_wav(&path)?;
                    if sample_rate == 0 {
                        sample_rate = rate;
                    } else if rate != sample_rate {
                        bail!("Sentences were synthesized at different sample rates");
                    }
                    samples.extend(std::iter::repeat(0.0).take((silence_ms as u64 * rate as u64 / 1000) as usize));
                    silence_ms = 0;
                    let audio: Vec<f32> = audio.iter().map(|sample| *sample as f32 / 32768.0).collect();
                    if self.even {
                        samples.extend(ru_meet_audio::speech::even_phrase(&audio, rate));
                    } else {
                        samples.extend(audio);
                    }
                }
            }
        }
        if sample_rate == 0 {
            bail!("Speech synthesis produced no audio");
        }
        samples.extend(std::iter::repeat(0.0).take((silence_ms as u64 * sample_rate as u64 / 1000) as usize));
        if let Some(parent) = made.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let pcm: Vec<i16> = samples.iter().map(|sample| (sample.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
        let partial = made.with_extension("partial.wav");
        write_wav(&partial, &pcm, sample_rate)?;
        std::fs::rename(&partial, &made)?;
        if self.regenerate {
            replace_cached(&made, &cached)?;
        }
        Ok(Some(made))
    }
}

/// The voice's own seed, or, for a block voiced anew, another one shared by
/// all its sentences, so they still sound alike.
fn take_seed(regenerate: bool) -> u64 {
    if !regenerate {
        return super::higgs::VOICE_SEED;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let digest = md5::compute(now.as_nanos().to_le_bytes()).0;
    u64::from_le_bytes(digest[..8].try_into().expect("eight bytes")) % (1 << 31)
}

/// Put a regenerated file in the cache in place of the take there.
fn replace_cached(fresh: &Path, cached: &Path) -> Result<()> {
    if let Some(parent) = cached.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let partial = cached.with_extension("partial.wav");
    std::fs::copy(fresh, &partial)?;
    std::fs::rename(&partial, cached)?;
    Ok(())
}

/// Change the tempo of a WAV without changing its pitch, through ffmpeg's `atempo`.
fn stretch(source: &Path, destination: &Path, rate: f32) -> Result<()> {
    let ffmpeg = crate::audio::ffmpeg::find_ffmpeg_path().context("ffmpeg is needed to change the speech tempo")?;
    let partial = destination.with_extension("partial.wav");
    let mut command = std::process::Command::new(ffmpeg);
    command
        .args(["-y", "-loglevel", "error", "-i"])
        .arg(source)
        .args(["-filter:a", &format!("atempo={rate:.3}"), "-ac", "1", "-c:a", "pcm_s16le"])
        .arg(&partial);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().context("Could not run ffmpeg")?;
    if !output.status.success() {
        bail!("ffmpeg could not change the tempo: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    std::fs::rename(&partial, destination)?;
    Ok(())
}

/// Samples of a mono 16-bit PCM WAV, which is what `llama-tts` writes.
pub(super) fn read_wav(path: &Path) -> Result<(Vec<i16>, u32)> {
    let bytes =
        std::fs::read(path).with_context(|| format!("Could not read {}", path.display()))?;
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        bail!("{} is not a WAV file", path.display());
    }
    let mut at = 12;
    let mut format: Option<(u16, u16, u32, u16)> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into()?) as usize;
        let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
        if id == b"fmt " && body.len() >= 16 {
            format = Some((
                u16::from_le_bytes(body[0..2].try_into()?),
                u16::from_le_bytes(body[2..4].try_into()?),
                u32::from_le_bytes(body[4..8].try_into()?),
                u16::from_le_bytes(body[14..16].try_into()?),
            ));
        } else if id == b"data" {
            let Some((1, 1, rate, 16)) = format else {
                bail!("{} is not mono 16-bit PCM", path.display());
            };
            let samples = body
                .chunks_exact(2)
                .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            return Ok((samples, rate));
        }
        at += 8 + size + (size & 1);
    }
    bail!("{} has no audio data", path.display())
}

/// The audible part of a sentence, in samples: synthesis pads both ends with
/// near-silence that no word should be highlighted over.
fn speech_span(samples: &[i16], rate: u32) -> (usize, usize) {
    const THRESHOLD: i32 = 600;
    let frame = (rate as usize / 100).max(1);
    let loud = |frame_samples: &[i16]| {
        frame_samples
            .iter()
            .any(|sample| (*sample as i32).abs() > THRESHOLD)
    };
    let frames: Vec<&[i16]> = samples.chunks(frame).collect();
    let first = frames.iter().position(|samples| loud(samples));
    let last = frames.iter().rposition(|samples| loud(samples));
    match (first, last) {
        (Some(first), Some(last)) => (first * frame, ((last + 1) * frame).min(samples.len())),
        _ => (0, samples.len()),
    }
}

/// Share `start..end` seconds between the words of `sentence` by length,
/// leaving a pause after punctuation.
fn word_times(sentence: &str, start: f32, end: f32) -> Vec<SpokenWord> {
    let mut words: Vec<(String, f32, f32)> = Vec::new();
    for token in sentence.split_whitespace() {
        let letters = token.chars().filter(|c| c.is_alphanumeric()).count();
        let pause = match token.chars().last() {
            Some('.' | '!' | '?' | '…') => 4.0,
            Some(',' | ';' | ':') => 2.5,
            _ => 0.0,
        };
        if letters == 0 {
            if let Some(last) = words.last_mut() {
                last.2 += 2.5;
            }
            continue;
        }
        words.push((token.to_string(), letters as f32 + 1.0, pause));
    }
    let total: f32 = words.iter().map(|(_, weight, pause)| weight + pause).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let unit = (end - start).max(0.0) / total;
    let mut cursor = start;
    words
        .into_iter()
        .map(|(text, weight, pause)| {
            let word = SpokenWord {
                text,
                start: cursor,
                end: cursor + weight * unit,
            };
            cursor += (weight + pause) * unit;
            word
        })
        .collect()
}

/// One track of all sentences, with short pauses between sentences and longer
/// ones between paragraphs, and the time of every word on it.
fn stitch(
    chunks: &[(usize, String)],
    sentences: &[PathBuf],
) -> Result<(Vec<i16>, u32, Vec<SpokenWord>)> {
    let mut samples: Vec<i16> = Vec::new();
    let mut rate = 0;
    let mut words = Vec::new();
    for (index, ((paragraph, sentence), path)) in chunks.iter().zip(sentences).enumerate() {
        let (audio, sentence_rate) = read_wav(path)?;
        if rate == 0 {
            rate = sentence_rate;
        } else if rate != sentence_rate {
            bail!("Sentences were synthesized at different sample rates");
        }
        if index > 0 {
            let gap = if chunks[index - 1].0 == *paragraph {
                SENTENCE_GAP_SECONDS
            } else {
                PARAGRAPH_GAP_SECONDS
            };
            samples.extend(std::iter::repeat(0).take((gap * rate as f32) as usize));
        }
        let offset = samples.len();
        let (from, to) = speech_span(&audio, rate);
        words.extend(word_times(
            sentence,
            (offset + from) as f32 / rate as f32,
            (offset + to) as f32 / rate as f32,
        ));
        samples.extend_from_slice(&audio);
    }
    Ok((samples, rate, words))
}

pub(super) fn write_wav(path: &Path, samples: &[i16], rate: u32) -> Result<()> {
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Save the track as AAC through the bundled ffmpeg - a tenth of the WAV's
/// size - or as the WAV itself when ffmpeg cannot. Returns the file name.
fn save_audio(folder: &Path, samples: &[i16], rate: u32) -> Result<String> {
    let wav = folder.join(format!("{FILE_STEM}.partial.wav"));
    write_wav(&wav, samples, rate)?;

    let m4a_name = format!("{FILE_STEM}.m4a");
    let wav_name = format!("{FILE_STEM}.wav");
    let encoded = folder.join(format!("{FILE_STEM}.partial.m4a"));
    let converted = crate::audio::ffmpeg::find_ffmpeg_path().is_some_and(|ffmpeg| {
        let mut command = std::process::Command::new(ffmpeg);
        command
            .args(["-y", "-loglevel", "error", "-i"])
            .arg(&wav)
            .args(["-c:a", "aac", "-b:a", "64k"])
            .arg(&encoded);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        match command.output() {
            Ok(output) if output.status.success() && encoded.is_file() => true,
            Ok(output) => {
                log::warn!(
                    "ffmpeg could not encode the summary reading: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
                false
            }
            Err(error) => {
                log::warn!("ffmpeg could not run for the summary reading: {error}");
                false
            }
        }
    });

    let (kept, name, other) = if converted {
        let _ = std::fs::remove_file(&wav);
        (encoded, m4a_name, wav_name)
    } else {
        let _ = std::fs::remove_file(&encoded);
        (wav, wav_name, m4a_name)
    };
    std::fs::rename(&kept, folder.join(&name))?;
    let _ = std::fs::remove_file(folder.join(other));
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_share_the_speech_and_pause_after_punctuation() {
        let words = word_times("Да, нет.", 1.0, 2.0);
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].text, "Да,");
        assert!((words[0].start - 1.0).abs() < 1e-6);
        assert!(words[1].start > words[0].end + 0.1);
        assert!(words[1].end <= 2.0 + 1e-6);
    }

    #[test]
    fn a_dash_is_a_pause_not_a_word() {
        let words = word_times("Итог — принято", 0.0, 1.0);
        assert_eq!(
            words
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>(),
            ["Итог", "принято"]
        );
    }

    #[test]
    fn silence_around_speech_is_trimmed() {
        let mut samples = vec![0i16; 1000];
        samples.extend(vec![5000i16; 1000]);
        samples.extend(vec![0i16; 1000]);
        let (from, to) = speech_span(&samples, 10_000);
        assert_eq!((from, to), (1000, 2000));
    }

    #[test]
    fn joined_blocks_start_where_they_are_heard() {
        if crate::audio::ffmpeg::find_ffmpeg_path().is_none() {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let blocks: Vec<VoicedBlock> = [12_000usize, 24_000, 6_000]
            .iter()
            .enumerate()
            .map(|(index, length)| {
                let path = folder.path().join(format!("{index}.wav"));
                write_wav(&path, &vec![1000; *length], JOINED_RATE).unwrap();
                VoicedBlock { path, duration: *length as f32 / JOINED_RATE as f32, words: Vec::new() }
            })
            .collect();
        let output = folder.path().join("all.wav");
        let starts = join_blocks(&blocks, &output, &["-c:a", "pcm_s16le"]).unwrap();
        for (start, expected) in starts.iter().zip([0.0, 1.3, 3.1]) {
            assert!((start - expected).abs() < 0.001, "{starts:?}");
        }
        let size = std::fs::metadata(&output).unwrap().len() as f32 / 2.0 / JOINED_RATE as f32;
        assert!((size - 3.35).abs() < 0.01, "{size}");
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 4);
    }

    #[test]
    fn a_written_wav_reads_back() {
        let folder =
            std::env::temp_dir().join(format!("summary-audio-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("test.wav");
        write_wav(&path, &[1, -2, 3], 24_000).unwrap();
        assert_eq!(read_wav(&path).unwrap(), (vec![1, -2, 3], 24_000));
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// Only called inside the killable worker; FFmpeg inherits its process group.
pub(crate) fn pack_in_worker(
    folder: &Path,
    chunks: &[(usize, String)],
    sentences: &[PathBuf],
) -> Result<(String, f32, Vec<SpokenWord>)> {
    std::fs::create_dir_all(folder)?;
    let (samples, rate, words) = stitch(chunks, sentences)?;
    let duration = samples.len() as f32 / rate as f32;
    let audio = save_audio(folder, &samples, rate)?;
    Ok((audio, duration, words))
}
