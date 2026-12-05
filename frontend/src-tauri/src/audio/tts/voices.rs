//! The voices the Base checkpoints clone: the bundled one and recordings the
//! user adds. Each is a short reference WAV in `<app data>/voices/`; the
//! selected one is `TtsSettings::voice`.
//!
//! An added recording is brought to what the model reads best: 24 kHz mono,
//! leading silence trimmed, an even level, and at most `MAX_SECONDS` cut at a
//! pause (the RU-Stress fine-tune was trained on references that short).

use super::commands::{data_root, settings};
use super::summary_audio::{read_wav, write_wav};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_dialog::DialogExt;

/// The bundled voice, `voices/default.wav`.
pub const DEFAULT_VOICE: &str = "default";
const LIBRARY_FILE: &str = "library.json";
/// What is said in each voice's recording, by voice id: Higgs clones better with it.
const TRANSCRIPTS_FILE: &str = "transcripts.json";
const SAMPLE_RATE: u32 = 24_000;
const MAX_SECONDS: f32 = 10.0;
/// A cut is looked for at the quietest moment after this.
const MIN_SECONDS: f32 = 6.0;
/// Recordings the dialog offers.
const EXTENSIONS: &[&str] = &["wav", "mp3", "flac", "ogg", "opus", "m4a", "aac", "wma", "webm", "mp4"];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LibraryEntry {
    id: String,
    name: String,
}

/// One voice as the settings screen shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceInfo {
    pub id: String,
    /// Empty for the bundled voice: the screen names it in its own language.
    pub name: String,
    pub built_in: bool,
    /// The reference itself, to listen to.
    pub path: String,
    pub duration: f32,
}

fn voices_root<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf> {
    Ok(data_root(app)?.join("voices"))
}

fn voice_file(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{id}.wav"))
}

fn read_library(root: &Path) -> Vec<LibraryEntry> {
    std::fs::read(root.join(LIBRARY_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_library(root: &Path, entries: &[LibraryEntry]) -> Result<()> {
    std::fs::create_dir_all(root)?;
    let partial = root.join(format!("{LIBRARY_FILE}.partial"));
    std::fs::write(&partial, serde_json::to_vec_pretty(entries)?)?;
    std::fs::rename(&partial, root.join(LIBRARY_FILE))?;
    Ok(())
}

fn read_transcripts(root: &Path) -> std::collections::BTreeMap<String, String> {
    std::fs::read(root.join(TRANSCRIPTS_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn store_transcript(root: &Path, id: &str, text: &str) -> Result<()> {
    let mut transcripts = read_transcripts(root);
    transcripts.insert(id.to_string(), text.trim().to_string());
    let partial = root.join(format!("{TRANSCRIPTS_FILE}.partial"));
    std::fs::write(&partial, serde_json::to_vec_pretty(&transcripts)?)?;
    std::fs::rename(&partial, root.join(TRANSCRIPTS_FILE))?;
    Ok(())
}

/// What is said in the selected voice's recording, when known.
pub(super) fn transcript<R: Runtime>(app: &AppHandle<R>, voice: &str) -> Option<String> {
    let root = voices_root(app).ok()?;
    read_transcripts(&root)
        .remove(voice)
        .filter(|text| !text.trim().is_empty())
}

/// Make `voice`'s transcript known, recognizing its recording with GigaAM
/// when no transcript came with it. A failure leaves Higgs cloning without one.
pub(crate) async fn ensure_transcript<R: Runtime>(app: &AppHandle<R>, voice: &str) {
    if transcript(app, voice).is_some() {
        return;
    }
    let Ok(root) = voices_root(app) else {
        return;
    };
    let audio = voice_file(&root, &voice);
    let recognized = crate::background_worker::transcribe(
        app,
        audio,
        None,
        Some("gigaam"),
        None,
        None,
        false,
        None,
        || true,
        |_| {},
    )
    .await;
    match recognized {
        Ok((_, turns, _, _)) => {
            let text = turns.into_iter().map(|turn| turn.0).collect::<Vec<_>>().join(" ");
            if text.trim().is_empty() {
                log::warn!("No speech recognized in the voice {voice}; Higgs clones it without a transcript");
            } else if let Err(error) = store_transcript(&root, &voice, &text) {
                log::warn!("Could not keep the transcript of the voice {voice}: {error}");
            } else {
                log::info!("Recognized the voice {voice}: {text}");
            }
        }
        Err(error) => log::warn!("Could not recognize the voice {voice}: {error}"),
    }
}

fn present<R: Runtime>(app: &AppHandle<R>, voice: &str) -> bool {
    voice == DEFAULT_VOICE || voices_root(app).is_ok_and(|root| voice_file(&root, voice).is_file())
}

/// The voice that speaks: `wanted` (a block's own) when its recording is
/// there, otherwise the selected one when it is, otherwise the bundled one.
pub(super) fn resolve<R: Runtime>(app: &AppHandle<R>, wanted: Option<&str>) -> String {
    let selected = settings().voice;
    let voice = [wanted, Some(selected.as_str())]
        .into_iter()
        .flatten()
        .find(|voice| !voice.is_empty() && present(app, voice))
        .unwrap_or(DEFAULT_VOICE)
        .to_string();
    voice
}

/// The reference recording of `voice`, which the models clone.
pub(super) fn speaker_path<R: Runtime>(app: &AppHandle<R>, voice: &str) -> Result<PathBuf> {
    Ok(voice_file(&voices_root(app)?, voice))
}

/// What sets the audio of one voice apart in the caches: nothing for the
/// bundled voice, so audio voiced before voices could be chosen stays valid.
pub(super) fn cache_tag(voice: &str) -> String {
    match voice {
        DEFAULT_VOICE => String::new(),
        voice => format!("@{voice}"),
    }
}

fn duration_of(path: &Path) -> f32 {
    read_wav(path)
        .map(|(samples, rate)| samples.len() as f32 / rate.max(1) as f32)
        .unwrap_or(0.0)
}

#[tauri::command]
pub fn tts_list_voices<R: Runtime>(app: AppHandle<R>) -> Result<Vec<VoiceInfo>, String> {
    let root = voices_root(&app).map_err(|error| error.to_string())?;
    let mut voices = Vec::new();
    let bundled = voice_file(&root, DEFAULT_VOICE);
    let entries = std::iter::once(LibraryEntry { id: DEFAULT_VOICE.into(), name: String::new() })
        .chain(read_library(&root));
    for entry in entries {
        let path = voice_file(&root, &entry.id);
        if !path.is_file() {
            continue;
        }
        app.asset_protocol_scope()
            .allow_file(&path)
            .map_err(|error| error.to_string())?;
        voices.push(VoiceInfo {
            built_in: path == bundled,
            duration: duration_of(&path),
            path: path.to_string_lossy().into_owned(),
            id: entry.id,
            name: entry.name,
        });
    }
    Ok(voices)
}

/// Pick recordings and add each as a voice; the ones added come back.
#[tauri::command]
pub async fn tts_add_voices<R: Runtime>(app: AppHandle<R>) -> Result<Vec<String>, String> {
    let dialog = app.clone();
    let picked = tokio::task::spawn_blocking(move || {
        dialog
            .dialog()
            .file()
            .add_filter("Audio", EXTENSIONS)
            .blocking_pick_files()
    })
    .await
    .map_err(|error| error.to_string())?
    .unwrap_or_default();
    let paths: Vec<PathBuf> = picked
        .into_iter()
        .filter_map(|path| path.into_path().ok())
        .collect();
    tokio::task::spawn_blocking(move || {
        let mut added = Vec::new();
        for path in paths {
            added.push(add_voice(&app, &path).map_err(|error| format!("{}: {error}", path.display()))?);
        }
        Ok(added)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn tts_remove_voice<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
    if id == DEFAULT_VOICE {
        return Err("The bundled voice cannot be removed".into());
    }
    let root = voices_root(&app).map_err(|error| error.to_string())?;
    let mut library = read_library(&root);
    library.retain(|entry| entry.id != id);
    write_library(&root, &library).map_err(|error| error.to_string())?;
    let _ = std::fs::remove_file(voice_file(&root, &id));
    if settings().voice == id {
        super::server::unload();
    }
    Ok(())
}

/// The name a recording goes by: from a `metadata.jsonl` beside it (as in
/// voice collections), otherwise its file name.
fn voice_name(path: &Path) -> String {
    let file = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let listed = path
        .parent()
        .and_then(|folder| std::fs::read_to_string(folder.join("metadata.jsonl")).ok())
        .and_then(|metadata| {
            metadata.lines().find_map(|line| {
                let entry: serde_json::Value = serde_json::from_str(line).ok()?;
                (entry.get("file")?.as_str()? == file)
                    .then(|| entry.get("name")?.as_str().map(str::to_owned))
                    .flatten()
            })
        });
    listed.unwrap_or_else(|| {
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Voice")
            .replace('_', " ")
    })
}

fn add_voice<R: Runtime>(app: &AppHandle<R>, source: &Path) -> Result<String> {
    let ffmpeg = crate::audio::ffmpeg::find_ffmpeg_path().ok_or_else(|| anyhow!("ffmpeg is needed to add a voice"))?;
    import_voice(&ffmpeg, &voices_root(app)?, source)
}

/// Add `source` to the library in `root`; the voice id comes back.
fn import_voice(ffmpeg: &Path, root: &Path, source: &Path) -> Result<String> {
    std::fs::create_dir_all(root)?;
    let decoded = root.join(format!("import-{}.partial.wav", std::process::id()));
    let result = (|| {
        decode(ffmpeg, source, &decoded)?;
        let (samples, rate) = read_wav(&decoded)?;
        let whole = samples.len();
        let samples = cut_at_pause(&samples, rate);
        if samples.len() < rate as usize {
            bail!("The recording has less than a second of speech");
        }
        let digest = md5::compute(samples.iter().flat_map(|sample| sample.to_le_bytes()).collect::<Vec<_>>());
        let id = format!("{}-{}", slug(source), &format!("{digest:x}")[..8]);
        write_wav(&voice_file(root, &id), &samples, rate)?;
        let mut library = read_library(root);
        if !library.iter().any(|entry| entry.id == id) {
            library.push(LibraryEntry { id: id.clone(), name: voice_name(source) });
            write_library(root, &library)?;
        }
        // A transcript beside the recording says what the whole of it says: it
        // fits the voice only when nothing was cut off.
        if let Some(text) = transcript_beside(source).filter(|_| samples.len() == whole) {
            store_transcript(root, &id, &text)?;
        }
        log::info!("Added voice {id}: {:.1}s", samples.len() as f32 / rate as f32);
        Ok(id)
    })();
    let _ = std::fs::remove_file(&decoded);
    result
}

/// `<recording>.txt` beside the recording, as voice collections keep it.
fn transcript_beside(source: &Path) -> Option<String> {
    std::fs::read_to_string(source.with_extension("txt"))
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

fn slug(path: &Path) -> String {
    let stem = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("voice");
    let slug: String = stem
        .chars()
        .map(|character| if character.is_ascii_alphanumeric() { character.to_ascii_lowercase() } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let slug: String = slug.chars().take(40).collect();
    if slug.is_empty() { "voice".into() } else { slug }
}

/// Any recording to 24 kHz mono 16-bit, leading silence off, an even level.
fn decode(ffmpeg: &Path, source: &Path, destination: &Path) -> Result<()> {
    let mut command = std::process::Command::new(ffmpeg);
    command
        .args(["-y", "-loglevel", "error", "-i"])
        .arg(source)
        .args([
            "-vn",
            "-af",
            "silenceremove=start_periods=1:start_threshold=-45dB,loudnorm=I=-18:TP=-2:LRA=11",
            "-t",
            "30",
            "-ac",
            "1",
            "-ar",
            &SAMPLE_RATE.to_string(),
            "-c:a",
            "pcm_s16le",
        ])
        .arg(destination);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().context("Could not run ffmpeg")?;
    if !output.status.success() {
        bail!("ffmpeg could not read the recording: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(())
}

/// At most `MAX_SECONDS`, ended at the quietest 40 ms after `MIN_SECONDS`,
/// with a short fade so the cut does not click.
fn cut_at_pause(samples: &[i16], rate: u32) -> Vec<i16> {
    let max = (MAX_SECONDS * rate as f32) as usize;
    if samples.len() <= max {
        return samples.to_vec();
    }
    let window = (rate as usize / 25).max(1);
    let step = (window / 4).max(1);
    let from = (MIN_SECONDS * rate as f32) as usize;
    let energy = |start: usize| -> f64 {
        samples[start..start + window]
            .iter()
            .map(|sample| f64::from(*sample).powi(2))
            .sum()
    };
    let cut = (from..max - window)
        .step_by(step)
        .min_by(|a, b| energy(*a).total_cmp(&energy(*b)))
        .map_or(max, |start| start + window / 2);
    let mut kept = samples[..cut].to_vec();
    let fade = (rate as usize / 50).min(kept.len());
    let length = kept.len();
    for (offset, sample) in kept[length - fade..].iter_mut().enumerate() {
        *sample = (f32::from(*sample) * (1.0 - offset as f32 / fade as f32)) as i16;
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::{cut_at_pause, import_voice, slug};
    use std::path::Path;

    /// `FFMPEG=… VOICE_SOURCE=…mp3 VOICES_DIR=<app data>/voices cargo test -- --ignored import_a_voice`
    #[test]
    #[ignore = "needs ffmpeg and a recording"]
    fn import_a_voice() {
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
        let id = import_voice(Path::new(&var("FFMPEG")), Path::new(&var("VOICES_DIR")), Path::new(&var("VOICE_SOURCE"))).unwrap();
        println!("imported {id}");
    }

    #[test]
    fn cuts_a_long_recording_at_its_pause() {
        let rate = 1_000;
        // Loud everywhere but a quiet stretch at 8 s.
        let samples: Vec<i16> = (0..15_000)
            .map(|index| if (8_000..8_200).contains(&index) { 0 } else if index % 2 == 0 { 8_000 } else { -8_000 })
            .collect();
        let cut = cut_at_pause(&samples, rate);
        assert!((8_000..8_200).contains(&cut.len()), "cut at {}", cut.len());
        assert_eq!(cut_at_pause(&samples[..5_000], rate).len(), 5_000);
    }

    #[test]
    fn names_files_safely() {
        assert_eq!(slug(Path::new("D:/v/RU_Male_volodarskiy_leonid.mp3")), "ru-male-volodarskiy-leonid");
        assert_eq!(slug(Path::new("Голос.wav")), "voice");
    }
}
