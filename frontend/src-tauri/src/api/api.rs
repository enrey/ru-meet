use log::{error as log_error, info as log_info, warn as log_warn};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};

use crate::{
    database::{
        models::MeetingModel,
        repositories::{
            meeting::{meeting_preview, MeetingsRepository},
            setting::SettingsRepository,
            transcript::TranscriptsRepository,
        },
    },
    state::AppState,
    summary::CustomOpenAIConfig,
};
use super::dto::{
    CustomOpenAIConfigDto, MeetingDetails, MeetingTranscript, RecordingRecoveryCandidateDto,
    RecordingRecoveryMatchDto, TranscriptSearchResult, TranscriptSegmentDto,
};

#[derive(Debug, Serialize, Deserialize)]
pub struct ApiResponse<T> {
    pub success: bool,
    pub data: Option<T>,
    pub error: Option<String>,
}

/// A meeting as the library list shows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingListItem {
    pub id: String,
    pub title: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    /// End of the last transcript segment; `None` when segments carry no timing.
    pub duration_seconds: Option<f64>,
    /// Distinct diarized speakers; 0 when diarization has not run.
    pub speaker_count: i64,
    /// Speakers that were given a name, most talkative first.
    pub speaker_names: Vec<String>,
    /// Names the voice library suggests for unnamed speakers, not confirmed yet.
    pub suggested_speaker_names: Vec<String>,
    /// Lowercased `summary_processes.status`, `None` when no summary was requested.
    pub summary_status: Option<String>,
    pub has_summary: bool,
    pub preview: Option<String>,
    /// Where each processing step of the meeting stands.
    pub stages: MeetingStages,
    /// The step the background processing (`crate::processing`) is on.
    pub processing: Option<crate::processing::Step>,
    pub is_favorite: bool,
}

/// Names the meeting list query joins with U+001F.
fn split_names(names: Option<&str>) -> Vec<String> {
    names
        .map(|names| names.split('\u{1f}').map(str::to_owned).collect())
        .unwrap_or_default()
}

/// What the background processing needs to know about one meeting: the same
/// stages the library shows, so both always agree.
pub(crate) struct MeetingSnapshot {
    pub folder_path: Option<String>,
    pub stages: MeetingStages,
}

pub(crate) async fn meeting_snapshot<R: Runtime>(
    app: &AppHandle<R>,
    pool: &ru_meet_storage::SqlitePool,
    meeting_id: &str,
) -> Result<Option<MeetingSnapshot>, String> {
    let rows = MeetingsRepository::get_meeting_list(pool)
        .await
        .map_err(|error| error.to_string())?;
    Ok(rows.into_iter().find(|row| row.id == meeting_id).map(|row| {
        let has_summary = row_has_summary(&row);
        MeetingSnapshot {
            stages: meeting_stages(app, &row, has_summary),
            folder_path: row.folder_path.clone(),
        }
    }))
}

pub(crate) fn row_has_summary(row: &crate::database::models::MeetingListRow) -> bool {
    row.summary_status.as_deref() == Some("completed")
        && row
            .summary_markdown
            .as_deref()
            .is_some_and(|markdown| !markdown.trim().is_empty())
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum StageState {
    /// Not done (or not applicable).
    None,
    Running,
    Done,
    Failed,
}

/// One processing step of a meeting, with what went wrong when it failed.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingStage {
    pub state: StageState,
    pub error: Option<String>,
}

impl MeetingStage {
    fn new(state: StageState) -> Self {
        Self { state, error: None }
    }

    fn failed(error: Option<String>) -> Self {
        Self {
            state: StageState::Failed,
            error,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingStages {
    pub transcript: MeetingStage,
    pub speakers: MeetingStage,
    pub summary: MeetingStage,
    /// The summary read aloud.
    pub speech: MeetingStage,
}

fn meeting_stages<R: Runtime>(
    app: &AppHandle<R>,
    row: &crate::database::models::MeetingListRow,
    has_summary: bool,
) -> MeetingStages {
    let transcript = MeetingStage::new(if row.transcript_count > 0 {
        StageState::Done
    } else {
        StageState::None
    });

    let speakers = match crate::audio::diarization::meeting_job(&row.id) {
        Some(job) if job.in_progress => MeetingStage::new(StageState::Running),
        Some(job) if job.message == crate::audio::diarization::DIARIZATION_FAILED => {
            MeetingStage::failed(None)
        }
        _ if row.speaker_count > 0 => MeetingStage::new(StageState::Done),
        _ => MeetingStage::new(StageState::None),
    };

    let summary = match row.summary_status.as_deref() {
        Some("pending" | "processing" | "summarizing" | "regenerating") => {
            MeetingStage::new(StageState::Running)
        }
        Some("failed" | "error") => MeetingStage::failed(row.summary_error.clone()),
        _ if has_summary => MeetingStage::new(StageState::Done),
        _ => MeetingStage::new(StageState::None),
    };

    let speech = MeetingStage::new(if crate::audio::tts::summary_audio::has_saved_reading(
        app, &row.id, row.folder_path.as_deref(),
    ) {
        StageState::Done
    } else {
        StageState::None
    });

    MeetingStages {
        transcript,
        speakers,
        summary,
        speech,
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SearchRequest {
    pub query: String,
}


#[derive(Debug, Serialize, Deserialize)]
pub struct ModelConfig {
    pub provider: String,
    pub model: String,
    #[serde(rename = "whisperModel")]
    pub whisper_model: String,
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
    #[serde(rename = "ollamaEndpoint")]
    pub ollama_endpoint: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveModelConfigRequest {
    pub provider: String,
    pub model: String,
    #[serde(rename = "whisperModel")]
    pub whisper_model: String,
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
    #[serde(rename = "ollamaEndpoint")]
    pub ollama_endpoint: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GetApiKeyRequest {
    pub provider: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TranscriptConfig {
    pub provider: String,
    pub model: String,
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
}

impl TranscriptConfig {
    /// What a database with no saved transcript settings falls back to - a
    /// fresh install, or one whose database was reinitialized. It has to match
    /// the provider onboarding preselects, or a reset silently moves the user
    /// to a different engine than the one the setup flow offered them.
    pub fn local_default() -> Self {
        Self {
            provider: "gigaam".to_string(),
            model: crate::config::DEFAULT_GIGAAM_MODEL.to_string(),
            api_key: None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveTranscriptConfigRequest {
    pub provider: String,
    pub model: String,
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeleteMeetingRequest {
    pub meeting_id: String,
}



/// Meeting metadata without transcripts (for pagination)
#[derive(Debug, Serialize, Deserialize)]
pub struct MeetingMetadata {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_path: Option<String>,
}

/// Paginated transcripts response with total count
#[derive(Debug, Serialize)]
pub struct PaginatedTranscriptsResponse {
    pub transcripts: Vec<MeetingTranscript>,
    pub total_count: i64,
    pub has_more: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveMeetingTitleRequest {
    pub meeting_id: String,
    pub title: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveMeetingSummaryRequest {
    pub meeting_id: String,
    pub summary: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub struct SaveTranscriptRequest {
    pub meeting_title: String,
    pub transcripts: Vec<TranscriptSegmentDto>,
}

pub use ru_meet_storage::types::TranscriptSegment;

#[tauri::command]
pub async fn api_get_meetings<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    auth_token: Option<String>,
) -> Result<Vec<MeetingListItem>, String> {
    log_info!(
        "api_get_meetings called with auth_token(native) : {}",
        auth_token.is_some()
    );
    let pool = state.db_manager.pool();

    match MeetingsRepository::get_meeting_list(pool).await {
        Ok(rows) => {
            log_info!("Successfully got {} meetings", rows.len());

            let result = rows
                .into_iter()
                .map(|row| {
                    let has_summary = row_has_summary(&row);
                    let preview = meeting_preview(
                        row.summary_markdown.as_deref(),
                        row.first_transcript.as_deref(),
                    );
                    let stages = meeting_stages(&app, &row, has_summary);
                    let processing = crate::processing::current_step(&row.id);
                    MeetingListItem {
                        id: row.id,
                        title: row.title,
                        created_at: row.created_at.0,
                        duration_seconds: row.duration_seconds,
                        speaker_count: row.speaker_count,
                        speaker_names: split_names(row.named_speakers.as_deref()),
                        suggested_speaker_names: split_names(row.suggested_speakers.as_deref()),
                        summary_status: row.summary_status,
                        has_summary,
                        preview,
                        stages,
                        processing,
                        is_favorite: row.is_favorite,
                    }
                })
                .collect();
            Ok(result)
        }
        Err(e) => {
            log_error!("Error getting meetings: {}", e);
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_search_transcripts<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    query: String,
    auth_token: Option<String>,
) -> Result<Vec<TranscriptSearchResult>, String> {
    log_info!(
        "Transcript search requested; query_chars={}, auth_present={}",
        query.chars().count(),
        auth_token.is_some()
    );

    let pool = state.db_manager.pool();

    match TranscriptsRepository::search_transcripts(pool, &query).await {
        Ok(results) => {
            log_info!(
                "Search completed successfully with {} results.",
                results.len()
            );
            Ok(results.into_iter().map(TranscriptSearchResult::from).collect())
        }
        Err(e) => {
            log_error!("Transcript search failed");
            Err(format!("Failed to search transcripts: {}", e))
        }
    }
}

#[tauri::command]
pub async fn api_get_model_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    _auth_token: Option<String>,
) -> Result<Option<ModelConfig>, String> {
    log_info!("api_get_model_config called (native)");
    let pool = state.db_manager.pool();

    match SettingsRepository::get_model_config(pool).await {
        Ok(Some(config)) => {
            log_info!(
                "✅ Found model config in database: provider={}, model={}, whisperModel={}, ollamaEndpointSet={}",
                &config.provider,
                &config.model,
                &config.whisper_model,
                config.ollama_endpoint.is_some()
            );
            match SettingsRepository::get_api_key(pool, &config.provider).await {
                Ok(api_key) => {
                    log_info!("Successfully retrieved model config and API key.");
                    Ok(Some(ModelConfig {
                        provider: config.provider,
                        model: config.model,
                        whisper_model: config.whisper_model,
                        api_key,
                        ollama_endpoint: config.ollama_endpoint,
                    }))
                }
                Err(e) => {
                    log_error!(
                        "Failed to get API key for provider {}: {}",
                        &config.provider,
                        e
                    );
                    Err(e.to_string())
                }
            }
        }
        Ok(None) => {
            log_warn!("⚠️ No model config found in database - database may be empty or settings table not initialized");
            Ok(None)
        }
        Err(e) => {
            log_error!("❌ Failed to get model config from database: {}", e);
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_save_model_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    provider: String,
    model: String,
    whisper_model: String,
    api_key: Option<String>,
    ollama_endpoint: Option<String>,
    _auth_token: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "💾 api_save_model_config called (native): provider='{}', model='{}', whisperModel='{}', ollamaEndpointSet={}",
        &provider,
        &model,
        &whisper_model,
        ollama_endpoint.is_some()
    );
    let pool = state.db_manager.pool();

    if let Err(e) = SettingsRepository::save_model_config(
        pool,
        &provider,
        &model,
        &whisper_model,
        ollama_endpoint.as_deref(),
    )
    .await
    {
        log_error!("❌ Failed to save model config to database: {}", e);
        return Err(e.to_string());
    }

    if let Some(key) = api_key {
        if !key.is_empty() && provider != "custom-openai" {
            log_info!("🔑 API key provided, saving...");
            if let Err(e) = SettingsRepository::save_api_key(pool, &provider, &key).await {
                log_error!("❌ Failed to save API key: {}", e);
                return Err(e.to_string());
            }
        }
    }

    if let Err(e) = crate::summary::summary_engine::client::shutdown_sidecar_gracefully().await {
        log_warn!("Failed to initiate graceful sidecar shutdown: {}", e);
    }

    log_info!("✅ Successfully saved model configuration to database");
    Ok(
        serde_json::json!({ "status": "success", "message": "Model configuration saved successfully" }),
    )
}

#[tauri::command]
pub async fn api_get_api_key<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    provider: String,
    _auth_token: Option<String>,
) -> Result<String, String> {
    log_info!(
        "api_get_api_key called (native) for provider '{}'",
        &provider
    );
    match SettingsRepository::get_api_key(&state.db_manager.pool(), &provider).await {
        Ok(key) => {
            log_info!(
                "Successfully retrieved API key for provider '{}'.",
                &provider
            );
            Ok(key.unwrap_or_default())
        }
        Err(e) => {
            log_error!("Failed to get API key for provider '{}': {}", &provider, e);
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_get_transcript_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    _auth_token: Option<String>,
) -> Result<Option<TranscriptConfig>, String> {
    log_info!("api_get_transcript_config called (native)");
    let pool = state.db_manager.pool();

    match SettingsRepository::get_transcript_config(pool).await {
        Ok(Some(config)) => {
            log_info!(
                "Found transcript config: provider={}, model={}",
                &config.provider,
                &config.model
            );
            match SettingsRepository::get_transcript_api_key(pool, &config.provider).await {
                Ok(api_key) => {
                    log_info!("Successfully retrieved transcript config and API key.");
                    Ok(Some(TranscriptConfig {
                        provider: config.provider,
                        model: config.model,
                        api_key,
                    }))
                }
                Err(e) => {
                    log_error!(
                        "Failed to get transcript API key for provider {}: {}",
                        &config.provider,
                        e
                    );
                    Err(e.to_string())
                }
            }
        }
        Ok(None) => {
            log_info!("No transcript config found, returning default.");
            Ok(Some(TranscriptConfig::local_default()))
        }
        Err(e) => {
            log_error!("Failed to get transcript config: {}", e);
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_save_transcript_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    provider: String,
    model: String,
    api_key: Option<String>,
    _auth_token: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "api_save_transcript_config called (native) for provider '{}'",
        &provider
    );
    let pool = state.db_manager.pool();

    if let Err(e) = SettingsRepository::save_transcript_config(pool, &provider, &model).await {
        log_error!("Failed to save transcript config: {}", e);
        return Err(e.to_string());
    }

    if let Some(key) = api_key {
        if !key.is_empty() {
            log_info!("API key provided, saving for transcript provider...");
            if let Err(e) = SettingsRepository::save_transcript_api_key(pool, &provider, &key).await
            {
                log_error!("Failed to save transcript API key: {}", e);
                return Err(e.to_string());
            }
        }
    }

    log_info!("Successfully saved transcript configuration.");
    Ok(
        serde_json::json!({ "status": "success", "message": "Transcript configuration saved successfully" }),
    )
}

#[tauri::command]
pub async fn api_get_transcript_api_key<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    provider: String,
    _auth_token: Option<String>,
) -> Result<String, String> {
    log_info!(
        "api_get_transcript_api_key called (native) for provider '{}'",
        &provider
    );
    match SettingsRepository::get_transcript_api_key(&state.db_manager.pool(), &provider).await {
        Ok(key) => {
            log_info!(
                "Successfully retrieved transcript API key for provider '{}'.",
                &provider
            );
            Ok(key.unwrap_or_default())
        }
        Err(e) => {
            log_error!(
                "Failed to get transcript API key for provider '{}': {}",
                &provider,
                e
            );
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_delete_api_key<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    provider: String,
    _auth_token: Option<String>,
) -> Result<(), String> {
    log_info!(
        "log_api_delete_api_key called (native) for provider '{}'",
        &provider
    );
    match SettingsRepository::delete_api_key(&state.db_manager.pool(), &provider).await {
        Ok(_) => {
            log_info!("Successfully deleted API key for provider '{}'.", &provider);
            Ok(())
        }
        Err(e) => {
            log_error!(
                "Failed to delete API key for provider '{}': {}",
                &provider,
                e
            );
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_delete_meeting<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    meeting_id: String,
    auth_token: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "api_delete_meeting called for meeting_id(native): {}, auth_token: {}",
        meeting_id,
        auth_token.is_some()
    );

    let pool = state.db_manager.pool();
    let folder = MeetingsRepository::folder_path(pool, &meeting_id)
        .await
        .ok()
        .flatten();

    match MeetingsRepository::delete_meeting(pool, &meeting_id).await {
        Ok(true) => {
            log_info!("Successfully deleted meeting {}", meeting_id);
            let trashed = match folder {
                Some(folder) => trash_recording_folder(pool, folder).await,
                None => false,
            };
            Ok(serde_json::json!({
                "status": "success",
                "message": "Meeting deleted successfully",
                "folderTrashed": trashed
            }))
        }
        Ok(false) => {
            log_warn!("Meeting not found or already deleted: {}", meeting_id);
            Err(format!(
                "Meeting not found or could not be deleted: {}",
                meeting_id
            ))
        }
        Err(e) => {
            log_error!("Error deleting meeting {}: {}", meeting_id, e);
            Err(format!("Failed to delete meeting: {}", e))
        }
    }
}

/// Moves the folder of a deleted meeting (its audio, transcript and summary
/// files) to the system trash, so the deletion can still be undone there. A
/// folder that is not a directory, or that holds or is held by the folder of a
/// remaining meeting, stays.
async fn trash_recording_folder(pool: &ru_meet_storage::SqlitePool, folder: String) -> bool {
    let path = std::path::PathBuf::from(&folder);
    if folder.trim().is_empty() || !path.is_dir() {
        return false;
    }
    let shared = match MeetingsRepository::get_meeting_list(pool).await {
        Ok(rows) => rows.iter().filter_map(|row| row.folder_path.as_deref()).any(|other| {
            let other = std::path::Path::new(other);
            other.starts_with(&path) || path.starts_with(other)
        }),
        Err(error) => {
            log_warn!("Kept the folder of the deleted meeting, the meeting list failed: {}", error);
            return false;
        }
    };
    if shared {
        log_warn!("Kept {}: another meeting uses it", folder);
        return false;
    }
    match tokio::task::spawn_blocking(move || trash::delete(&path)).await {
        Ok(Ok(())) => {
            log_info!("Moved the recording folder to the trash: {}", folder);
            true
        }
        Ok(Err(error)) => {
            log_warn!("Could not move {} to the trash: {}", folder, error);
            false
        }
        Err(error) => {
            log_warn!("Could not move {} to the trash: {}", folder, error);
            false
        }
    }
}

#[tauri::command]
pub async fn api_get_meeting<R: Runtime>(
    _app: AppHandle<R>,
    meeting_id: String,
    state: tauri::State<'_, AppState>,
    auth_token: Option<String>,
) -> Result<MeetingDetails, String> {
    log_info!(
        "api_get_meeting called(native) for meeting_id: {}, auth_token: {}",
        meeting_id,
        auth_token.is_some()
    );

    let pool = state.db_manager.pool();

    match MeetingsRepository::get_meeting(pool, &meeting_id).await {
        Ok(Some(meeting)) => {
            log_info!("Successfully retrieved meeting {}", meeting_id);
            Ok(meeting.into())
        }
        Ok(None) => {
            log_warn!("Meeting not found: {}", meeting_id);
            Err(format!("Meeting not found: {}", meeting_id))
        }
        Err(e) => {
            log_error!("Error retrieving meeting {}: {}", meeting_id, e);
            Err(format!("Failed to retrieve meeting: {}", e))
        }
    }
}

/// Get meeting metadata without transcripts (for pagination)
#[tauri::command]
pub async fn api_match_saved_recordings(
    state: tauri::State<'_, AppState>,
    candidates: Vec<RecordingRecoveryCandidateDto>,
) -> Result<Vec<RecordingRecoveryMatchDto>, String> {
    let candidates: Vec<_> = candidates.into_iter().map(Into::into).collect();
    let matches = MeetingsRepository::match_saved_recordings(state.db_manager.pool(), &candidates)
        .await.map_err(|error| error.to_string())?;
    log_info!("Recovery reconciliation: {} of {} browser drafts already saved in SQLite", matches.len(), candidates.len());
    Ok(matches.into_iter().map(RecordingRecoveryMatchDto::from).collect())
}

#[tauri::command]
pub async fn api_get_meeting_metadata<R: Runtime>(
    _app: AppHandle<R>,
    meeting_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<MeetingMetadata, String> {
    log_info!(
        "api_get_meeting_metadata called for meeting_id: {}",
        meeting_id
    );

    let pool = state.db_manager.pool();

    match MeetingsRepository::get_meeting_metadata(pool, &meeting_id).await {
        Ok(Some(meeting)) => {
            log_info!("Successfully retrieved meeting metadata {}", meeting_id);
            Ok(MeetingMetadata {
                id: meeting.id,
                title: meeting.title,
                created_at: meeting.created_at.0.to_rfc3339(),
                updated_at: meeting.updated_at.0.to_rfc3339(),
                folder_path: meeting.folder_path,
            })
        }
        Ok(None) => {
            log_warn!("Meeting not found: {}", meeting_id);
            Err(format!("Meeting not found: {}", meeting_id))
        }
        Err(e) => {
            log_error!("Error retrieving meeting metadata {}: {}", meeting_id, e);
            Err(format!("Failed to retrieve meeting metadata: {}", e))
        }
    }
}

/// Get paginated transcripts for a meeting
#[tauri::command]
pub async fn api_get_meeting_transcripts<R: Runtime>(
    _app: AppHandle<R>,
    meeting_id: String,
    limit: i64,
    offset: i64,
    state: tauri::State<'_, AppState>,
) -> Result<PaginatedTranscriptsResponse, String> {
    log_info!(
        "api_get_meeting_transcripts called for meeting_id: {}, limit: {}, offset: {}",
        meeting_id,
        limit,
        offset
    );

    let pool = state.db_manager.pool();

    match MeetingsRepository::get_meeting_transcripts_paginated(pool, &meeting_id, limit, offset)
        .await
    {
        Ok((transcripts, total_count)) => {
            log_info!(
                "Successfully retrieved {} transcripts for meeting {} (total: {})",
                transcripts.len(),
                meeting_id,
                total_count
            );

            if offset == 0 && !transcripts.is_empty() {
                crate::audio::transcript_export::export_meeting_transcripts_if_missing(
                    pool,
                    &meeting_id,
                )
                .await;
            }

            let ids: Vec<String> = transcripts.iter().map(|t| t.id.clone()).collect();
            let mut word_starts = TranscriptsRepository::word_starts(pool, &meeting_id, &ids)
                .await
                .unwrap_or_else(|e| {
                    log_warn!("Word timings unavailable for meeting {}: {}", meeting_id, e);
                    Default::default()
                });

            let meeting_transcripts = transcripts
                .into_iter()
                .map(|t| MeetingTranscript {
                    word_starts: word_starts.remove(&t.id),
                    id: t.id,
                    text: t.transcript,
                    timestamp: t.timestamp,
                    audio_start_time: t.audio_start_time,
                    audio_end_time: t.audio_end_time,
                    duration: t.duration,
                    speaker: t.speaker,
                })
                .collect::<Vec<_>>();

            let has_more = (offset + meeting_transcripts.len() as i64) < total_count;

            Ok(PaginatedTranscriptsResponse {
                transcripts: meeting_transcripts,
                total_count,
                has_more,
            })
        }
        Err(e) => {
            log_error!(
                "Error retrieving transcripts for meeting {}: {}",
                meeting_id,
                e
            );
            Err(format!("Failed to retrieve transcripts: {}", e))
        }
    }
}

#[tauri::command]
pub async fn api_find_transcript_at_time(
    state: tauri::State<'_, AppState>,
    meeting_id: String,
    speaker: String,
    time: f64,
) -> Result<Option<serde_json::Value>, String> {
    if !time.is_finite() || time < 0.0 {
        return Err("Invalid timeline position".into());
    }
    TranscriptsRepository::find_transcript_at_time(
        state.db_manager.pool(),
        &meeting_id,
        &speaker,
        time,
    )
    .await
    .map(|match_| match_.map(|(id, offset)| serde_json::json!({ "id": id, "offset": offset })))
    .map_err(|error| format!("Failed to find transcript at this time: {error}"))
}

/// Lines of one meeting matching `query`, with their pagination offsets.
#[tauri::command]
pub async fn api_search_meeting_transcript(
    state: tauri::State<'_, AppState>,
    meeting_id: String,
    query: String,
) -> Result<Vec<serde_json::Value>, String> {
    TranscriptsRepository::search_meeting_transcript(state.db_manager.pool(), &meeting_id, &query)
        .await
        .map(|matches| {
            matches
                .into_iter()
                .map(|(id, offset)| serde_json::json!({ "id": id, "offset": offset }))
                .collect()
        })
        .map_err(|error| format!("Failed to search the transcript: {error}"))
}

#[tauri::command]
pub async fn api_save_meeting_title<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    meeting_id: String,
    title: String,
    auth_token: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "api_save_meeting_title called for meeting_id: {}, auth_token: {}",
        meeting_id,
        auth_token.is_some()
    );
    let pool = state.db_manager.pool();
    match MeetingsRepository::update_meeting_title(pool, &meeting_id, &title).await {
        Ok(true) => {
            log_info!("Successfully saved meeting title");
            Ok(serde_json::json!({"message": "Meeting title saved successfully"}))
        }
        Ok(false) => {
            log_error!("No meeting found with id {}", meeting_id);
            Err(format!("No meeting found with id {}", meeting_id))
        }
        Err(e) => {
            log_error!("Failed to update meeting {}", e);
            Err(format!("Failed to update meeting: {}", e))
        }
    }
}

#[tauri::command]
pub async fn api_set_meeting_favorite(
    state: tauri::State<'_, AppState>,
    meeting_id: String,
    favorite: bool,
) -> Result<(), String> {
    match MeetingsRepository::set_favorite(state.db_manager.pool(), &meeting_id, favorite).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!("No meeting found with id {meeting_id}")),
        Err(error) => Err(format!("Failed to update favorite: {error}")),
    }
}

#[tauri::command]
pub async fn api_save_transcript<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    meeting_title: String,
    transcripts: Vec<serde_json::Value>,
    folder_path: Option<String>,
    auth_token: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "Transcript save requested; segments={}, folder_present={}, auth_present={}",
        transcripts.len(),
        folder_path.is_some(),
        auth_token.is_some()
    );

    let transcripts_to_save: Vec<TranscriptSegment> = transcripts
        .into_iter()
        .map(|value| serde_json::from_value::<TranscriptSegmentDto>(value).map(TranscriptSegment::from))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| {
            log_error!("Failed to parse transcript segments");
            format!(
                "Invalid transcript data format: {}. Please check the data structure.",
                e
            )
        })?;

    let pool = state.db_manager.pool();

    match TranscriptsRepository::save_transcript(
        pool,
        &meeting_title,
        &transcripts_to_save,
        folder_path,
    )
    .await
    {
        Ok(meeting_id) => {
            log_info!(
                "Successfully saved transcript and created meeting with id: {}",
                meeting_id
            );
            Ok(serde_json::json!({
                "status": "success",
                "message": "Transcript saved successfully",
                "meeting_id": meeting_id
            }))
        }
        Err(e) => {
            log_error!("Transcript save failed");
            Err(format!("Failed to save transcript: {}", e))
        }
    }
}

/// Opens the meeting's recording folder in the system file explorer
#[tauri::command]
pub async fn open_meeting_folder<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    meeting_id: String,
) -> Result<(), String> {
    log_info!("open_meeting_folder called for meeting_id: {}", meeting_id);

    let pool = state.db_manager.pool();

    let meeting: Option<MeetingModel> = MeetingsRepository::get_meeting_metadata(pool, &meeting_id)
        .await
        .map_err(|e| format!("Database error: {}", e))?;

    match meeting {
        Some(m) => {
            if let Some(folder_path) = m.folder_path {
                log_info!("Opening meeting folder: {}", folder_path);

                let path = std::path::Path::new(&folder_path);
                if !path.exists() {
                    log_warn!("Folder path does not exist: {}", folder_path);
                    return Err(format!("Recording folder not found: {}", folder_path));
                }

                #[cfg(target_os = "macos")]
                {
                    std::process::Command::new("open")
                        .arg(&folder_path)
                        .spawn()
                        .map_err(|e| format!("Failed to open folder: {}", e))?;
                }

                #[cfg(target_os = "windows")]
                {
                    std::process::Command::new("explorer")
                        .arg(&folder_path)
                        .spawn()
                        .map_err(|e| format!("Failed to open folder: {}", e))?;
                }

                #[cfg(target_os = "linux")]
                {
                    std::process::Command::new("xdg-open")
                        .arg(&folder_path)
                        .spawn()
                        .map_err(|e| format!("Failed to open folder: {}", e))?;
                }

                log_info!("Successfully opened folder: {}", folder_path);
                Ok(())
            } else {
                log_warn!("Meeting {} has no folder_path set", meeting_id);
                Err("Recording folder path not available for this meeting".to_string())
            }
        }
        None => {
            log_warn!("Meeting not found: {}", meeting_id);
            Err("Meeting not found".to_string())
        }
    }
}

#[tauri::command]
pub async fn open_external_url(url: String) -> Result<(), String> {
    use std::process::Command;

    let result = if cfg!(target_os = "windows") {
        Command::new("cmd").args(&["/C", "start", &url]).output()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(&url).output()
    } else {
        Command::new("xdg-open").arg(&url).output()
    };

    match result {
        Ok(_) => Ok(()),
        Err(e) => Err(format!("Failed to open URL: {}", e)),
    }
}

/// Saves the custom OpenAI configuration
/// This configuration is stored as JSON and includes endpoint, apiKey, model, and optional parameters
#[tauri::command]
pub async fn api_save_custom_openai_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    endpoint: String,
    api_key: Option<String>,
    model: String,
    max_tokens: Option<i32>,
    temperature: Option<f32>,
    top_p: Option<f32>,
) -> Result<serde_json::Value, String> {
    log_info!("Custom OpenAI config save requested");

    if endpoint.trim().is_empty() {
        return Err("Endpoint URL is required".to_string());
    }
    if model.trim().is_empty() {
        return Err("Model name is required".to_string());
    }

    if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
        return Err("Endpoint must start with http:// or https://".to_string());
    }

    if let Some(temp) = temperature {
        if !(0.0..=2.0).contains(&temp) {
            return Err("Temperature must be between 0.0 and 2.0".to_string());
        }
    }
    if let Some(top) = top_p {
        if !(0.0..=1.0).contains(&top) {
            return Err("Top P must be between 0.0 and 1.0".to_string());
        }
    }
    if let Some(tokens) = max_tokens {
        if tokens < 1 {
            return Err("Max tokens must be at least 1".to_string());
        }
    }

    let config = CustomOpenAIConfig {
        endpoint: endpoint.trim().to_string(),
        api_key: api_key.filter(|k| !k.trim().is_empty()),
        model: model.trim().to_string(),
        max_tokens,
        temperature,
        top_p,
    };

    let pool = state.db_manager.pool();

    match SettingsRepository::save_custom_openai_config(pool, &config).await {
        Ok(()) => {
            log_info!("Custom OpenAI config saved");
            Ok(serde_json::json!({
                "status": "success",
                "message": "Custom OpenAI configuration saved successfully"
            }))
        }
        Err(e) => {
            log_error!("Failed to save custom OpenAI config");
            Err(format!("Failed to save custom OpenAI configuration: {}", e))
        }
    }
}

/// Gets the custom OpenAI configuration
#[tauri::command]
pub async fn api_get_custom_openai_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
) -> Result<Option<CustomOpenAIConfigDto>, String> {
    log_info!("api_get_custom_openai_config called");

    let pool = state.db_manager.pool();

    match SettingsRepository::get_custom_openai_config(pool).await {
        Ok(config) => {
            log_info!("Custom OpenAI config lookup; found={}", config.is_some());
            Ok(config.map(CustomOpenAIConfigDto::from))
        }
        Err(e) => {
            log_error!("Failed to get custom OpenAI config");
            Err(format!("Failed to get custom OpenAI configuration: {}", e))
        }
    }
}

/// Tests the connection to a custom OpenAI-compatible endpoint
/// Makes a minimal request to verify the endpoint is reachable and responds correctly
#[tauri::command]
pub async fn api_test_custom_openai_connection<R: Runtime>(
    _app: AppHandle<R>,
    endpoint: String,
    api_key: Option<String>,
    model: String,
) -> Result<serde_json::Value, String> {
    log_info!("Custom OpenAI connection test requested");

    if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
        return Err("Endpoint must start with http:// or https://".to_string());
    }

    let url = format!("{}/chat/completions", endpoint.trim_end_matches('/'));

    let test_request = serde_json::json!({
        "model": model,
        "messages": [
            {
                "role": "user",
                "content": "Hi"
            }
        ],
        "max_tokens": 5
    });

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))?;

    let mut request = client
        .post(&url)
        .header("Content-Type", "application/json")
        .json(&test_request);

    if let Some(key) = api_key.filter(|k| !k.trim().is_empty()) {
        request = request.header("Authorization", format!("Bearer {}", key));
    }

    match request.send().await {
        Ok(response) => {
            let status = response.status();
            let response_text = response.text().await.unwrap_or_default();

            if status.is_success() {
                match serde_json::from_str::<serde_json::Value>(&response_text) {
                    Ok(json) => {
                        if let Some(choices) = json.get("choices") {
                            if let Some(choices_array) = choices.as_array() {
                                if !choices_array.is_empty() {
                                    if let Some(first_choice) = choices_array.get(0) {
                                        let has_message_structure = first_choice
                                            .get("message")
                                            .and_then(|m| {
                                                m.get("content")
                                                    .or_else(|| m.get("reasoning_content"))
                                            })
                                            .is_some();

                                        if has_message_structure {
                                            log_info!("✅ Custom OpenAI connection test successful - response validated");
                                            return Ok(serde_json::json!({
                                                "status": "success",
                                                "message": "Connection successful and response validated",
                                                "http_status": status.as_u16()
                                            }));
                                        }
                                    }
                                }
                            }
                        }

                        log_warn!(
                            "Custom OpenAI response is not compatible; status={}, response_bytes={}",
                            status,
                            response_text.len()
                        );
                        Err("Endpoint is reachable but doesn't appear to be OpenAI-compatible. Response is missing 'choices' array or 'message.content' / 'message.reasoning_content' field.".to_string())
                    }
                    Err(e) => {
                        log_warn!(
                            "Custom OpenAI response is not valid JSON; status={}, response_bytes={}",
                            status,
                            response_text.len()
                        );
                        Err(format!(
                            "Endpoint is reachable but returned invalid JSON: {}. Response: {}",
                            e, response_text
                        ))
                    }
                }
            } else {
                log_warn!(
                    "Custom OpenAI connection test failed; status={}, response_bytes={}",
                    status,
                    response_text.len()
                );
                Err(format!(
                    "Connection failed with status {}: {}",
                    status, response_text
                ))
            }
        }
        Err(e) => {
            log_error!(
                "Custom OpenAI connection test failed; timeout={}, connect={}",
                e.is_timeout(),
                e.is_connect()
            );
            if e.is_timeout() {
                Err("Connection timed out. Please check the endpoint URL.".to_string())
            } else if e.is_connect() {
                Err("Could not connect to endpoint. Please verify the URL is correct and the server is running.".to_string())
            } else {
                Err(format!("Connection failed: {}", e))
            }
        }
    }
}
