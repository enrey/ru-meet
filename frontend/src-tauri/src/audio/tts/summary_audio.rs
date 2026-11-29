//! Stream and save recap blocks, and play existing meeting readings.

use super::commands::{can_speak, data_root, engine, speaking_variant};
use super::qwen::Variant;
use super::text;
use crate::database::models::DateTimeUtc;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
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

fn pool<R: Runtime>(app: &AppHandle<R>) -> sqlx::SqlitePool {
    app.state::<crate::state::AppState>()
        .db_manager
        .pool()
        .clone()
}

/// The summary as the reading speaks it.
pub(crate) async fn summary_markdown(
    pool: &sqlx::SqlitePool,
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

pub(crate) const MEETING_RECAP_LINKED: &str = "(
    EXISTS (SELECT 1 FROM recap_sources WHERE meeting_id = m.id)
    OR EXISTS (SELECT 1 FROM recap_texts WHERE meeting_id = m.id)
    OR r.meeting_id IS NOT NULL
)";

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
    })
}

/// The recap's edited text, or the summary it started from, alongside the saved audio.
pub(crate) async fn get_meeting_recap<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
) -> Result<Option<SavedRecap>, String> {
    let pool = pool(&app);
    let query = format!(
        "SELECT COALESCE(r.title, m.title), m.folder_path, {MEETING_RECAP_LINKED}
         FROM meetings m LEFT JOIN meeting_recap_titles r ON r.meeting_id = m.id WHERE m.id = ?"
    );
    let Some((title, folder_path, linked)) =
        sqlx::query_as::<_, (String, Option<String>, bool)>(&query)
            .bind(&meeting_id)
            .fetch_optional(&pool)
            .await
            .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    let edited = sqlx::query_scalar("SELECT text FROM recap_texts WHERE meeting_id = ?")
        .bind(&meeting_id)
        .fetch_optional(&pool)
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

pub(crate) async fn save_meeting_recap_text<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
    text: String,
) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO recap_texts (meeting_id, text) VALUES (?, ?) \
         ON CONFLICT(meeting_id) DO UPDATE SET text = excluded.text",
    )
    .bind(meeting_id)
    .bind(text)
    .execute(&pool(&app))
    .await
    .map_err(|error| error.to_string())?;
    Ok(())
}

/// List the audio already on disk, independently of the current text and TTS settings.
pub(crate) async fn list_meeting_recaps<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Vec<SavedSummaryAudio>, String> {
    let query = format!(
        "SELECT m.id, COALESCE(r.title, m.title), m.created_at, m.folder_path, {MEETING_RECAP_LINKED}
         FROM meetings m LEFT JOIN meeting_recap_titles r ON r.meeting_id = m.id
         ORDER BY m.created_at DESC, m.id"
    );
    let meetings = sqlx::query_as::<_, (String, String, DateTimeUtc, Option<String>, bool)>(&query)
        .fetch_all(&pool(&app))
        .await
        .map_err(|error| error.to_string())?;

    tokio::task::spawn_blocking(move || -> Result<Vec<SavedSummaryAudio>> {
        let mut readings = Vec::new();
        for (meeting_id, title, created_at, folder, linked) in meetings {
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
    Chunk { audio: SavedAudioFile, last: bool },
    Ready { audio: SavedAudioFile },
}

/// Read the current draft of a recap block using the same engine and sentence cache as summaries.
#[tauri::command]
pub async fn tts_recap_block_audio<R: Runtime>(
    app: AppHandle<R>,
    text: String,
    regenerate: Option<bool>,
    on_audio: tauri::ipc::Channel<RecapBlockAudioEvent>,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || -> Result<()> {
        let regenerate = regenerate.unwrap_or_default();
        let variant = speaking_variant(&app);
        let folder = recap_block_folder(&recap_block_root(&app, variant)?, &text);
        if regenerate || saved_audio_in(&folder).is_none() {
            if !can_speak(&app) {
                bail!("Recap speech is turned off or not installed");
            }
            std::fs::create_dir_all(&folder)?;
            let built = build_audio(
                &app,
                &text,
                &folder,
                variant,
                regenerate,
                || true,
                |done, total, path| {
                    let (samples, rate) = read_wav(path)?;
                    if rate == 0 || samples.is_empty() {
                        bail!("Speech synthesis produced no audio");
                    }
                    let duration = samples.len() as f32 / rate as f32;
                    let audio = allow_saved_audio(&app, path.to_path_buf(), duration)?;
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
        }
        let (path, duration) =
            saved_audio_in(&folder).context("The block audio could not be prepared")?;
        let audio = allow_saved_audio(&app, path, duration)?;
        let _ = on_audio.send(RecapBlockAudioEvent::Ready { audio });
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

/// Whether each exact block text already has a playable audio file.
#[tauri::command]
pub async fn tts_recap_blocks_ready<R: Runtime>(
    app: AppHandle<R>,
    texts: Vec<String>,
) -> Result<Vec<bool>, String> {
    let root = recap_block_root(&app, speaking_variant(&app)).map_err(|error| error.to_string())?;
    tokio::task::spawn_blocking(move || {
        texts
            .iter()
            .map(|text| {
                !text.trim().is_empty()
                    && saved_audio_in(&recap_block_folder(&root, text)).is_some()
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
) -> Result<Option<Vec<SavedAudioFile>>, String> {
    if texts.is_empty() {
        return Ok(None);
    }
    let selected = speaking_variant(&app);
    let roots = std::iter::once(selected)
        .chain(
            Variant::all()
                .into_iter()
                .filter(|variant| *variant != selected),
        )
        .map(|variant| recap_block_root(&app, variant))
        .collect::<Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    tokio::task::spawn_blocking(move || {
        let mut files = Vec::with_capacity(texts.len());
        for text in texts {
            let Some((path, duration)) = roots
                .iter()
                .find_map(|root| saved_audio_in(&recap_block_folder(root, &text)))
            else {
                return Ok(None);
            };
            files.push(allow_saved_audio(&app, path, duration).map_err(|error| error.to_string())?);
        }
        Ok(Some(files))
    })
    .await
    .map_err(|error| error.to_string())?
}

fn recap_block_root<R: Runtime>(app: &AppHandle<R>, variant: Variant) -> Result<PathBuf> {
    let root = data_root(app)?.join("recap-block-speech");
    // Preserve access to the existing base-model audio.
    Ok(if variant == Variant::RuStress {
        root.join(variant.id())
    } else {
        root
    })
}

fn recap_block_folder(root: &Path, text: &str) -> PathBuf {
    root.join(format!("{:x}", md5::compute(text.as_bytes())))
}

fn build_audio<R: Runtime>(
    app: &AppHandle<R>,
    markdown: &str,
    folder: &Path,
    variant: Variant,
    regenerate: bool,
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
    let wanted = digest(variant.id(), &chunks);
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
    let fresh_sentences = folder.join("fresh-sentences");
    drop(preparation_permit);
    for (index, (_, chunk)) in chunks.iter().enumerate() {
        if !keep_running() {
            return Ok(false);
        }
        let path = if regenerate {
            fresh_sentences.join(format!("{index}.wav"))
        } else {
            sentence_path(app, variant.id(), chunk)?
        };
        if regenerate || !path.is_file() {
            let partial = path.with_extension("partial.wav");
            if !engine(app, variant)?.synthesize(chunk, &partial, &keep_running)? {
                return Ok(false);
            }
            std::fs::rename(&partial, &path)?;
            synthesized += 1;
        }
        // Cancelled or superseded while this sentence was synthesized.
        if !keep_running() {
            return Ok(false);
        }
        progress(index + 1, total, &path)?;
        sentences.push(path);
    }

    if !keep_running() {
        return Ok(false);
    }
    let (audio, duration, words) = tauri::async_runtime::block_on(
        crate::background_worker::pack_speech(app, folder, chunks, sentences, &keep_running),
    )?;
    if !keep_running() {
        return Ok(false);
    }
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

/// Samples of a mono 16-bit PCM WAV, which is what `llama-tts` writes.
fn read_wav(path: &Path) -> Result<(Vec<i16>, u32)> {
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
    let mut words: Vec<(String, f32, f32)> = Vec::new(); // text, weight, pause after
    for token in sentence.split_whitespace() {
        let letters = token.chars().filter(|c| c.is_alphanumeric()).count();
        let pause = match token.chars().last() {
            Some('.' | '!' | '?' | '…') => 4.0,
            Some(',' | ';' | ':') => 2.5,
            _ => 0.0,
        };
        if letters == 0 {
            // A dash or a stray mark: only a pause.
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

fn write_wav(path: &Path, samples: &[i16], rate: u32) -> Result<()> {
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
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
        // The comma's pause separates the words.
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
