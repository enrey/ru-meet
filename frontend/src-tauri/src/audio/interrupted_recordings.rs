//! Recordings cut off before they were saved: listing, recovery, removal
//! (ADR 0031). Everything needed is in the database row and the recording
//! folder; the webview only shows it.

use std::path::Path;

use ru_meet_storage::repositories::recording::{InterruptedRecording, RecordingsRepository};
use serde::Serialize;
use tauri::{AppHandle, Runtime};
use ts_rs::TS;

use super::incremental_saver::{
    cleanup_checkpoints, has_audio_checkpoints, recover_audio_from_checkpoints,
};
use super::recording_saver::TranscriptSegment;
use crate::state::AppState;

const PREVIEW_LINES: usize = 10;
const NOTHING_TO_RECOVER: &str =
    "Neither a transcript nor audio could be recovered for this meeting";

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct InterruptedRecordingDto {
    pub id: String,
    pub title: String,
    pub folder_path: Option<String>,
    pub started_at: String,
    pub has_audio: bool,
    pub transcript_count: usize,
    /// The first lines of the transcript.
    pub preview: Vec<InterruptedLineDto>,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct InterruptedLineDto {
    pub text: String,
    pub start_seconds: f64,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecoveredRecordingDto {
    pub meeting_id: String,
    pub has_audio: bool,
    /// There was no text, so the audio is being transcribed.
    pub transcribing: bool,
}

#[tauri::command]
pub async fn list_interrupted_recordings(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<InterruptedRecordingDto>, String> {
    let found = RecordingsRepository::interrupted(state.db_manager.pool())
        .await
        .map_err(|error| error.to_string())?;
    let mut recordings = Vec::with_capacity(found.len());
    for recording in found {
        recordings.push(describe(recording).await);
    }
    Ok(recordings)
}

#[tauri::command]
pub async fn recover_interrupted_recording<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<RecoveredRecordingDto, String> {
    let pool = state.db_manager.pool();
    let recording = RecordingsRepository::interrupted_by_id(pool, &id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or("Meeting metadata not found")?;
    let recovered = recover(pool, &recording).await?;
    if recovered.transcribing {
        if let Some(folder) = recording.folder_path {
            super::retranscription::start_for_saved_recording(&app, id, folder).await;
        }
    }
    Ok(recovered)
}

/// Forget the recording. Its folder stays on disk.
#[tauri::command]
pub async fn discard_interrupted_recording(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    RecordingsRepository::remove(state.db_manager.pool(), &id)
        .await
        .map_err(|error| error.to_string())
}

/// Turn the recording into a meeting. The checkpoints go only once the
/// merged audio belongs to a saved meeting.
async fn recover(
    pool: &ru_meet_storage::SqlitePool,
    recording: &InterruptedRecording,
) -> Result<RecoveredRecordingDto, String> {
    let folder = recording.folder_path.as_deref();
    let segments = folder.map(saved_segments).unwrap_or_default();
    let has_audio = match folder {
        Some(folder) => merge_audio(folder).await,
        None => false,
    };
    if segments.is_empty() && !has_audio {
        return Err(NOTHING_TO_RECOVER.into());
    }
    let segments: Vec<crate::api::TranscriptSegment> = segments.iter().map(Into::into).collect();
    RecordingsRepository::finish(
        pool,
        &recording.id,
        &recording.title,
        recording.started_at,
        &segments,
        folder,
    )
    .await
    .map_err(|error| error.to_string())?;
    if let (Some(folder), true) = (folder, has_audio) {
        if let Err(error) = cleanup_checkpoints(folder.to_owned()).await {
            log::warn!("Could not remove the checkpoints of a recovered recording: {error}");
        }
    }
    Ok(RecoveredRecordingDto {
        meeting_id: recording.id.clone(),
        has_audio,
        transcribing: segments.is_empty(),
    })
}

/// Without checkpoints the audio was merged before the interruption, so the
/// file next to them is already whole.
async fn merge_audio(folder: &str) -> bool {
    if !has_audio_checkpoints(folder.to_owned()).await.unwrap_or(false) {
        return has_merged_audio(folder);
    }
    match recover_audio_from_checkpoints(folder.to_owned(), 48000).await {
        Ok(status) if status.status == "success" => true,
        Ok(status) => {
            log::error!("Could not merge an interrupted recording: {}", status.message);
            false
        }
        Err(error) => {
            log::error!("Could not merge an interrupted recording: {error}");
            false
        }
    }
}

fn has_merged_audio(folder: &str) -> bool {
    std::fs::metadata(Path::new(folder).join("audio.mp4")).is_ok_and(|file| file.len() > 0)
}

/// The live transcript the recording kept in its folder.
fn saved_segments(folder: &str) -> Vec<TranscriptSegment> {
    #[derive(serde::Deserialize)]
    struct Saved {
        segments: Vec<TranscriptSegment>,
    }
    let Ok(json) = std::fs::read(Path::new(folder).join("transcripts.json")) else {
        return Vec::new();
    };
    match serde_json::from_slice::<Saved>(&json) {
        Ok(saved) => saved.segments,
        Err(error) => {
            log::warn!("Could not read the transcript of an interrupted recording: {error}");
            Vec::new()
        }
    }
}

async fn describe(recording: InterruptedRecording) -> InterruptedRecordingDto {
    let folder = recording.folder_path.as_deref();
    let segments = folder.map(saved_segments).unwrap_or_default();
    let has_audio = match folder {
        Some(folder) => {
            has_audio_checkpoints(folder.to_owned()).await.unwrap_or(false)
                || has_merged_audio(folder)
        }
        None => false,
    };
    InterruptedRecordingDto {
        has_audio,
        transcript_count: segments.len(),
        preview: segments
            .into_iter()
            .take(PREVIEW_LINES)
            .map(|segment| InterruptedLineDto {
                text: segment.text,
                start_seconds: segment.audio_start_time,
            })
            .collect(),
        started_at: recording.started_at.to_rfc3339(),
        id: recording.id,
        title: recording.title,
        folder_path: recording.folder_path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::meeting::MeetingsRepository;

    async fn interrupted(folder: Option<&Path>) -> (ru_meet_storage::SqlitePool, InterruptedRecording) {
        let pool = ru_meet_storage::testing::memory_pool().await;
        let folder = folder.map(|folder| folder.to_string_lossy().to_string());
        RecordingsRepository::start(&pool, "meeting-1", "Созвон", folder.as_deref()).await.unwrap();
        RecordingsRepository::interrupt_all(&pool).await.unwrap();
        let recording = RecordingsRepository::interrupted(&pool).await.unwrap().remove(0);
        (pool, recording)
    }

    #[tokio::test]
    async fn live_text_is_recovered_from_the_recording_folder() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(
            folder.path().join("transcripts.json"),
            r#"{"version":"1.0","segments":[{"id":"seg_1","text":"Привет","audio_start_time":3.0,
                "audio_end_time":4.0,"duration":1.0,"display_time":"[00:03]","confidence":1.0,"sequence_id":1}]}"#,
        )
        .unwrap();
        let (pool, recording) = interrupted(Some(folder.path())).await;

        let shown = describe(recording.clone()).await;
        assert_eq!((shown.transcript_count, shown.has_audio), (1, false));
        assert_eq!(shown.preview[0].text, "Привет");

        let recovered = recover(&pool, &recording).await.unwrap();
        assert!(!recovered.transcribing);
        let meeting = MeetingsRepository::get_meeting_metadata(&pool, "meeting-1").await.unwrap().unwrap();
        assert_eq!(meeting.created_at.0, recording.started_at);
        assert!(RecordingsRepository::interrupted(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn audio_merged_before_the_crash_is_kept_and_transcribed() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("audio.mp4"), b"merged").unwrap();
        let (pool, recording) = interrupted(Some(folder.path())).await;

        let recovered = recover(&pool, &recording).await.unwrap();

        assert!(recovered.has_audio && recovered.transcribing);
        assert_eq!(std::fs::read(folder.path().join("audio.mp4")).unwrap(), b"merged");
    }

    #[tokio::test]
    async fn with_neither_text_nor_audio_the_recording_stays() {
        let folder = tempfile::tempdir().unwrap();
        let (pool, recording) = interrupted(Some(folder.path())).await;
        assert_eq!(recover(&pool, &recording).await.unwrap_err(), NOTHING_TO_RECOVER);
        assert_eq!(RecordingsRepository::interrupted(&pool).await.unwrap().len(), 1);
    }
}
