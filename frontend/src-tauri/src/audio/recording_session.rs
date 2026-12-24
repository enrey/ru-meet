use std::sync::{atomic::Ordering, Arc, LazyLock, Mutex, MutexGuard};

use log::{info, warn};
use ru_meet_storage::repositories::recording::RecordingsRepository;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::task::JoinHandle;

use super::{
    recording_commands::{self, FinalizedRecording},
    recording_manager::RecordingStartError,
    recording_state::RecordingState,
    transcription::{self, reset_speech_detected_flag},
    RecordingManager,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPhase {
    Idle,
    Starting,
    Recording,
    Paused,
    Stopping,
}

struct SessionData {
    phase: SessionPhase,
    generation: u64,
    /// The row in `recordings` and the id of the meeting to be (ADR 0031).
    recording_id: String,
    manager: Option<RecordingManager>,
    transcription_task: Option<JoinHandle<()>>,
    device_recovery_task: Option<JoinHandle<()>>,
    automatic: bool,
    realtime_transcription: bool,
    background_priority: Option<crate::background_work::RecordingPriority>,
}

impl Default for SessionData {
    fn default() -> Self {
        Self {
            phase: SessionPhase::Idle,
            generation: 0,
            recording_id: String::new(),
            manager: None,
            transcription_task: None,
            device_recovery_task: None,
            automatic: false,
            realtime_transcription: false,
            background_priority: None,
        }
    }
}

/// The single authority for an active recording and its lifecycle resources.
/// Commands may request transitions, but cannot mutate lifecycle state directly.
pub struct RecordingSession {
    data: Mutex<SessionData>,
}

pub struct StopResources {
    pub generation: u64,
    pub recording_id: String,
    pub manager: RecordingManager,
    pub transcription_task: Option<JoinHandle<()>>,
    pub device_recovery_task: Option<JoinHandle<()>>,
    pub automatic: bool,
    pub realtime_transcription: bool,
    pub duration: f64,
}

struct StartGuard<'a>(&'a RecordingSession, u64);

impl Drop for StartGuard<'_> {
    fn drop(&mut self) {
        self.0.abort_start(self.1);
    }
}

struct StopGuard<'a>(&'a RecordingSession, u64);

impl Drop for StopGuard<'_> {
    fn drop(&mut self) {
        self.0.finish_stop(self.1);
    }
}

impl RecordingSession {
    fn new() -> Self {
        Self {
            data: Mutex::new(SessionData::default()),
        }
    }

    pub async fn start<R: Runtime>(
        &self,
        app: AppHandle<R>,
        microphone: Option<String>,
        system_audio: Option<String>,
        meeting_name: Option<String>,
    ) -> Result<(), String> {
        self.start_inner(app, microphone, system_audio, meeting_name, false)
            .await
            .map(|_| ())
    }

    pub async fn start_automatic<R: Runtime>(
        &self,
        app: AppHandle<R>,
        meeting_name: String,
        microphone: Option<String>,
        system_audio: Option<String>,
    ) -> Result<u64, String> {
        self.start_inner(app, microphone, system_audio, Some(meeting_name), true)
            .await
    }

    async fn start_inner<R: Runtime>(
        &self,
        app: AppHandle<R>,
        microphone: Option<String>,
        system_audio: Option<String>,
        meeting_name: Option<String>,
        automatic: bool,
    ) -> Result<u64, String> {
        info!(
            "Starting recording with specific devices: mic={:?}, system={:?}, meeting={:?}",
            microphone, system_audio, meeting_name
        );

        let generation = self.begin_start()?;
        self.lock().automatic = automatic;
        crate::automation::recording_speech::reset();
        let _start_guard = StartGuard(self, generation);
        let priority = crate::background_work::reserve_recording();
        self.lock().background_priority = Some(priority);
        if let Err(error) = crate::ensure_onnx_runtime_available() {
            return Err(recording_commands::map_recording_start_error(
                &app,
                RecordingStartError::TranscriptionRuntime(error),
            ));
        }

        let _ = app.emit(
            "recording-starting",
            serde_json::json!({"message": "Recording initialization started"}),
        );

        let preferences = super::recording_preferences::load_recording_preferences(&app)
            .await
            .map_err(|error| {
                warn!("Failed to load recording preferences, using defaults: {error}");
                error
            })
            .ok();
        let realtime_transcription = preferences
            .as_ref()
            .is_some_and(|p| p.realtime_transcription);
        self.lock().realtime_transcription = realtime_transcription;
        if realtime_transcription {
            if let Err(error) = transcription::ensure_transcription_model_available(&app).await {
                return Err(error);
            }
        }
        let preferred_mic = microphone.as_deref().or_else(|| {
            preferences
                .as_ref()
                .and_then(|preferences| preferences.preferred_mic_device.as_deref())
        });
        let saved_system = preferences
            .as_ref()
            .and_then(|preferences| preferences.preferred_system_device.as_deref());

        #[cfg(not(target_os = "macos"))]
        let mic_device = recording_commands::resolve_mic_or_default(&app, preferred_mic);
        let system_device =
            recording_commands::resolve_system_for_start(system_audio.as_deref(), saved_system);
        #[cfg(target_os = "macos")]
        recording_commands::prepare_audio_for_recording(system_device.as_deref()).await?;
        #[cfg(target_os = "macos")]
        let mic_device = recording_commands::resolve_mic_or_default(&app, preferred_mic);

        let mut manager = RecordingManager::new();
        let auto_save = preferences
            .as_ref()
            .map_or(true, |preferences| preferences.auto_save)
            || !realtime_transcription;
        let effective_meeting_name =
            meeting_name.unwrap_or_else(|| super::meeting_title::default_meeting_title(None));
        manager.set_meeting_name(Some(effective_meeting_name.clone()));
        manager.set_automatic(automatic);

        let app_for_error = app.clone();
        manager.set_error_callback(move |error| {
            let _ = app_for_error.emit("recording-error", error.user_message());
        });
        let app_for_save_error = app.clone();
        manager.set_save_error_callback(move |message| {
            let _ = app_for_save_error.emit("recording-save-error", message);
        });

        let transcription_receiver = manager
            .start_recording(mic_device, system_device, auto_save, realtime_transcription)
            .await
            .map_err(|error| recording_commands::map_recording_start_error(&app, error))?;
        let device_event_receiver = manager.take_device_event_receiver();
        let state = manager.get_state().clone();
        let transcript_target = manager.transcript_target();
        let recording_id = RecordingsRepository::new_id();
        self.lock().recording_id = recording_id.clone();
        let folder = manager
            .get_meeting_folder()
            .map(|path| path.to_string_lossy().to_string());
        register_recording(&app, &recording_id, &effective_meeting_name, folder.as_deref()).await;
        self.activate(generation, manager)?;

        if let Some(receiver) = device_event_receiver {
            let task =
                recording_commands::spawn_device_event_processor(app.clone(), receiver, state);
            self.install_device_recovery_task(generation, task)?;
        }

        recording_commands::MIC_FALLBACK_FAILED_ATTEMPTS.store(0, Ordering::SeqCst);
        reset_speech_detected_flag();
        if realtime_transcription {
            let task = transcription::start_transcription_task(
                app.clone(),
                transcription_receiver,
                transcript_target,
            );
            self.install_transcription_task(generation, task)?;
        } else {
            drop(transcription_receiver);
            log::info!("Recording audio with activity-only VAD; speech recognition is deferred");
        }

        let _ = app.emit(
            "recording-started",
            serde_json::json!({
                "message": "Recording started with custom devices and parallel processing",
                "devices": [
                    microphone.unwrap_or_else(|| "Default Microphone".to_string()),
                    system_audio.unwrap_or_else(|| "Default System Audio".to_string())
                ],
                "workers": 3
            }),
        );
        crate::tray::update_tray_menu(&app);
        info!("Recording started with custom devices using async-first approach");
        Ok(generation)
    }

    pub async fn stop<R: Runtime>(
        &self,
        app: AppHandle<R>,
    ) -> Result<Option<FinalizedRecording>, String> {
        let Some(resources) = self.begin_stop()? else {
            return Ok(None);
        };
        self.finalize_stop(app, resources, None).await
    }

    /// Atomically match ownership before stopping: a manual Stop/Start must
    /// never allow an old detector task to stop the new manual recording.
    pub async fn stop_automatic<R: Runtime>(
        &self,
        app: AppHandle<R>,
        generation: u64,
        detected_duration: f64,
    ) -> Result<Option<FinalizedRecording>, String> {
        let resources = self.begin_stop_matching(Some((generation, true)))?;
        match resources {
            Some(resources) => {
                self.finalize_stop(app, resources, Some(detected_duration))
                    .await
            }
            None => Ok(None),
        }
    }

    /// Stop the manual recording `generation`, if it is still the one running.
    pub async fn stop_manual<R: Runtime>(
        &self,
        app: AppHandle<R>,
        generation: u64,
    ) -> Result<Option<FinalizedRecording>, String> {
        match self.begin_stop_matching(Some((generation, false)))? {
            Some(resources) => self.finalize_stop(app, resources, None).await,
            None => Ok(None),
        }
    }

    async fn finalize_stop<R: Runtime>(
        &self,
        app: AppHandle<R>,
        resources: StopResources,
        detected_duration: Option<f64>,
    ) -> Result<Option<FinalizedRecording>, String> {
        let _stop_guard = StopGuard(self, resources.generation);
        let recording_id = resources.recording_id.clone();
        let result = self.save_stopped(app.clone(), resources, detected_duration).await;
        if let Some(state) = app.try_state::<crate::state::AppState>() {
            let pool = state.db_manager.pool();
            let updated = match &result {
                Err(_) => RecordingsRepository::interrupt(pool, &recording_id).await,
                Ok(None) => RecordingsRepository::remove(pool, &recording_id).await,
                Ok(Some(_)) => Ok(()),
            };
            if let Err(error) = updated {
                warn!("Could not update recording {recording_id}: {error}");
            }
        }
        result
    }

    async fn save_stopped<R: Runtime>(
        &self,
        app: AppHandle<R>,
        mut resources: StopResources,
        detected_duration: Option<f64>,
    ) -> Result<Option<FinalizedRecording>, String> {

        let _ = app.emit("recording-shutdown-progress", serde_json::json!({"stage":"stopping_audio", "message":"Stopping audio capture...", "progress":20}));
        resources
            .manager
            .stop_streams_and_force_flush()
            .await
            .map_err(|error| format!("Failed to stop audio streams: {error}"))?;
        if let Some(task) = resources.device_recovery_task.take() {
            task.abort();
            let _ = task.await;
        }

        let _ = app.emit("recording-shutdown-progress", serde_json::json!({"stage":"processing_transcripts", "message":"Processing remaining transcript chunks...", "progress":45}));
        if let Some(task) = resources.transcription_task.take() {
            task.await
                .map_err(|error| format!("Transcription worker failed: {error}"))?;
        }
        recording_commands::unload_transcription_engine(&app).await;

        if let Some(reason) = discard_reason(
            resources.automatic,
            detected_duration.unwrap_or(resources.duration),
            crate::automation::recording_speech::snapshot(),
        ) {
            info!("Discarding automatic recording: {reason}");
            resources
                .manager
                .discard_recording()
                .await
                .map_err(|e| e.to_string())?;
            let _ = app.emit("recording-discarded", serde_json::json!({"reason": reason}));
            crate::tray::update_tray_menu(&app);
            return Ok(None);
        }

        let meeting_name = resources
            .manager
            .get_meeting_name()
            .unwrap_or_else(|| "Meeting".to_string());
        let folder_path = resources
            .manager
            .get_meeting_folder()
            .map(|path| path.to_string_lossy().to_string());
        let _ = app.emit("recording-shutdown-progress", serde_json::json!({"stage":"finalizing", "message":"Finalizing recording...", "progress":70}));
        let audio_path = resources
            .manager
            .save_recording_only(&app)
            .await
            .map_err(|error| format!("Failed to save recording files: {error}"))?;

        let segments = resources.manager.get_transcript_segments();
        let database_segments: Vec<crate::api::TranscriptSegment> = segments
            .iter()
            .map(Into::into)
            .collect();
        let app_state = app
            .try_state::<crate::state::AppState>()
            .ok_or_else(|| "Database is unavailable; recording files were preserved".to_string())?;
        let meeting_id = resources.recording_id.clone();
        RecordingsRepository::finish(
            app_state.db_manager.pool(),
            &meeting_id,
            &meeting_name,
            chrono::Utc::now(),
            &database_segments,
            folder_path.as_deref(),
        )
        .await
        .map_err(|error| format!("Failed to persist finalized recording: {error}"))?;
        let marks = resources.manager.marks();
        if !marks.is_empty() {
            if let Err(error) =
                crate::database::repositories::meeting::MeetingsRepository::add_recording_marks(
                    app_state.db_manager.pool(),
                    &meeting_id,
                    &marks,
                )
                .await
            {
                warn!("Could not save recording marks for {meeting_id}: {error}");
            }
        }
        let config = crate::api::api::api_get_transcript_config(app.clone(), app.state(), None)
            .await
            .ok()
            .flatten()
            .unwrap_or_else(crate::api::api::TranscriptConfig::local_default);
        let post_recording_enabled = config.provider == "gigaam"
            && audio_path.is_some()
            && super::recording_preferences::load_recording_preferences(&app)
                .await
                .is_ok_and(|p| p.post_recording_transcription);
        let diarization_status = if resources.realtime_transcription && !post_recording_enabled {
            let diarization_status = super::diarization::start_recording_diarization(
                app.clone(),
                app_state.db_manager.pool().clone(),
                meeting_id.clone(),
                audio_path,
            );
            if crate::automation::auto_summary(&app) {
                if let Err(error) = crate::processing::start(app.clone(), meeting_id.clone(), false)
                {
                    warn!("Could not start processing the recording: {error}");
                }
            }

            diarization_status
        } else {
            let folder = folder_path
                .clone()
                .ok_or_else(|| "Saved recording folder is unavailable".to_string())?;
            crate::audio::retranscription::start_for_saved_recording(
                &app,
                meeting_id.clone(),
                folder,
            )
            .await;
            "queued".to_string()
        };

        let result = FinalizedRecording {
            meeting_id,
            meeting_name,
            folder_path,
            transcript_count: segments.len(),
            diarization_status,
        };
        let _ = app.emit("recording-shutdown-progress", serde_json::json!({"stage":"complete", "message":"Recording stopped successfully", "progress":100}));
        let _ = app.emit("recording-stopped", &result);
        crate::tray::update_tray_menu(&app);
        Ok(Some(result))
    }

    fn lock(&self) -> MutexGuard<'_, SessionData> {
        self.data.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn begin_start(&self) -> Result<u64, String> {
        let mut data = self.lock();
        if data.phase != SessionPhase::Idle {
            return Err(format!(
                "Cannot start recording while session is {:?}",
                data.phase
            ));
        }
        data.generation = data.generation.wrapping_add(1);
        data.phase = SessionPhase::Starting;
        Ok(data.generation)
    }

    pub fn activate(&self, generation: u64, manager: RecordingManager) -> Result<(), String> {
        let mut data = self.lock();
        if data.generation != generation || data.phase != SessionPhase::Starting {
            return Err("Recording start belongs to a stale session".into());
        }
        data.manager = Some(manager);
        data.phase = SessionPhase::Recording;
        Ok(())
    }

    pub fn install_transcription_task(
        &self,
        generation: u64,
        task: JoinHandle<()>,
    ) -> Result<(), String> {
        let mut data = self.lock();
        if data.generation != generation || data.phase != SessionPhase::Recording {
            task.abort();
            return Err("Transcription task belongs to a stale session".into());
        }
        data.transcription_task = Some(task);
        Ok(())
    }

    pub fn install_device_recovery_task(
        &self,
        generation: u64,
        task: JoinHandle<()>,
    ) -> Result<(), String> {
        let mut data = self.lock();
        if data.generation != generation || data.phase != SessionPhase::Recording {
            task.abort();
            return Err("Device recovery task belongs to a stale session".into());
        }
        data.device_recovery_task = Some(task);
        Ok(())
    }

    pub fn abort_start(&self, generation: u64) {
        let mut data = self.lock();
        if data.generation == generation && data.phase == SessionPhase::Starting {
            data.background_priority = None;
            data.manager = None;
            data.transcription_task = None;
            data.device_recovery_task = None;
            data.phase = SessionPhase::Idle;
        }
    }

    pub fn begin_stop(&self) -> Result<Option<StopResources>, String> {
        self.begin_stop_matching(None)
    }

    /// `expected` is the generation and automatic flag the caller owns; a
    /// mismatch means another recording replaced it and nothing is stopped.
    fn begin_stop_matching(
        &self,
        expected: Option<(u64, bool)>,
    ) -> Result<Option<StopResources>, String> {
        let mut data = self.lock();
        if expected.is_some_and(|(generation, automatic)| {
            generation != data.generation || automatic != data.automatic
        }) {
            return Ok(None);
        }
        match data.phase {
            SessionPhase::Idle => return Ok(None),
            SessionPhase::Starting => return Err("Recording is still starting".into()),
            SessionPhase::Stopping => return Err("Recording is already stopping".into()),
            SessionPhase::Recording | SessionPhase::Paused => {}
        }
        data.phase = SessionPhase::Stopping;
        let manager = data
            .manager
            .take()
            .ok_or_else(|| "Active recording has no manager".to_string())?;
        let duration = manager.get_recording_duration().unwrap_or(0.0);
        Ok(Some(StopResources {
            generation: data.generation,
            recording_id: data.recording_id.clone(),
            manager,
            transcription_task: data.transcription_task.take(),
            device_recovery_task: data.device_recovery_task.take(),
            automatic: data.automatic,
            realtime_transcription: data.realtime_transcription,
            duration,
        }))
    }

    pub fn finish_stop(&self, generation: u64) {
        let mut data = self.lock();
        if data.generation == generation && data.phase == SessionPhase::Stopping {
            data.background_priority = None;
            data.manager = None;
            data.transcription_task = None;
            data.device_recovery_task = None;
            data.phase = SessionPhase::Idle;
        }
    }

    pub fn phase(&self) -> SessionPhase {
        self.lock().phase
    }

    pub fn is_automatic_generation(&self, generation: u64) -> bool {
        let data = self.lock();
        data.generation == generation
            && data.automatic
            && matches!(data.phase, SessionPhase::Recording | SessionPhase::Paused)
    }

    /// The generation of the running manual recording, if one is running.
    pub fn manual_generation(&self) -> Option<u64> {
        let data = self.lock();
        (!data.automatic && matches!(data.phase, SessionPhase::Recording | SessionPhase::Paused))
            .then_some(data.generation)
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.phase(),
            SessionPhase::Starting
                | SessionPhase::Recording
                | SessionPhase::Paused
                | SessionPhase::Stopping
        )
    }

    pub fn is_live_for_state(&self, state: &Arc<RecordingState>) -> bool {
        let data = self.lock();
        matches!(data.phase, SessionPhase::Recording | SessionPhase::Paused)
            && data
                .manager
                .as_ref()
                .is_some_and(|manager| Arc::ptr_eq(manager.get_state(), state))
    }

    pub fn with_manager<T>(
        &self,
        operation: impl FnOnce(&RecordingManager) -> T,
    ) -> Result<T, String> {
        let data = self.lock();
        let manager = data
            .manager
            .as_ref()
            .ok_or_else(|| "No active recording".to_string())?;
        Ok(operation(manager))
    }

    pub fn with_manager_mut<T>(
        &self,
        operation: impl FnOnce(&mut RecordingManager) -> T,
    ) -> Result<T, String> {
        let mut data = self.lock();
        let manager = data
            .manager
            .as_mut()
            .ok_or_else(|| "No active recording".to_string())?;
        Ok(operation(manager))
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), String> {
        let mut data = self.lock();
        let expected = if paused {
            SessionPhase::Recording
        } else {
            SessionPhase::Paused
        };
        if data.phase != expected {
            return Err(format!("Invalid pause transition from {:?}", data.phase));
        }

        let manager = data
            .manager
            .as_ref()
            .ok_or_else(|| "Active recording has no manager".to_string())?;
        if paused {
            manager
                .pause_recording()
                .map_err(|error| error.to_string())?;
        } else {
            manager
                .resume_recording()
                .map_err(|error| error.to_string())?;
        }

        data.phase = if paused {
            SessionPhase::Paused
        } else {
            SessionPhase::Recording
        };
        Ok(())
    }
}

pub static RECORDING_SESSION: LazyLock<RecordingSession> = LazyLock::new(RecordingSession::new);

/// A recording must not depend on the database to start, so a failure here
/// only costs the row; saving works without it.
async fn register_recording<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    title: &str,
    folder: Option<&str>,
) {
    let Some(state) = app.try_state::<crate::state::AppState>() else {
        warn!("Database is unavailable; recording {id} is not registered");
        return;
    };
    let registered = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        RecordingsRepository::start(state.db_manager.pool(), id, title, folder),
    )
    .await;
    match registered {
        Ok(Ok(())) => {}
        Ok(Err(error)) => warn!("Could not register recording {id}: {error}"),
        Err(_) => warn!("Could not register recording {id}: the database is busy"),
    }
}

/// An automatic recording with less speech than this was never a meeting:
/// a microphone check, a call nobody joined (ADR 0004).
const MIN_AUTOMATIC_SPEECH: std::time::Duration = std::time::Duration::from_secs(10);

/// Why an automatic recording is thrown away instead of saved, if it is.
fn discard_reason(
    automatic: bool,
    duration: f64,
    speech: crate::automation::recording_speech::RecordingSpeech,
) -> Option<&'static str> {
    if !automatic {
        None
    } else if duration < 60.0 {
        Some("short_automatic_meeting")
    } else if speech.measured && speech.total < MIN_AUTOMATIC_SPEECH {
        Some("no_speech")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::recording_speech::RecordingSpeech;
    use std::time::Duration;

    fn speech(measured: bool, seconds: u64) -> RecordingSpeech {
        RecordingSpeech {
            measured,
            total: Duration::from_secs(seconds),
            last_speech: None,
        }
    }

    #[test]
    fn one_minute_threshold_only_applies_to_automatic_recordings() {
        assert_eq!(
            discard_reason(true, 59.999, speech(true, 60)),
            Some("short_automatic_meeting")
        );
        assert_eq!(discard_reason(true, 60.0, speech(true, 60)), None);
        assert_eq!(discard_reason(true, 61.0, speech(true, 60)), None);
        assert_eq!(discard_reason(false, 0.5, speech(true, 0)), None);
    }

    #[test]
    fn automatic_recordings_without_speech_are_discarded() {
        assert_eq!(
            discard_reason(true, 600.0, speech(true, 9)),
            Some("no_speech")
        );
        assert_eq!(discard_reason(true, 600.0, speech(true, 10)), None);
        assert_eq!(discard_reason(true, 600.0, speech(false, 0)), None);
        assert_eq!(discard_reason(false, 600.0, speech(true, 0)), None);
    }

    #[test]
    fn automatic_stop_cannot_take_a_new_manual_session() {
        let session = RecordingSession::new();
        let generation = session.begin_start().unwrap();
        assert!(session
            .begin_stop_matching(Some((generation, true)))
            .unwrap()
            .is_none());
        assert!(session
            .begin_stop_matching(Some((generation.wrapping_sub(1), true)))
            .unwrap()
            .is_none());
        assert_eq!(session.phase(), SessionPhase::Starting);
    }

    #[test]
    fn silence_stop_of_a_manual_recording_cannot_take_an_automatic_one() {
        let session = RecordingSession::new();
        let generation = session.begin_start().unwrap();
        session.lock().automatic = true;
        assert!(session
            .begin_stop_matching(Some((generation, false)))
            .unwrap()
            .is_none());
        assert_eq!(session.manual_generation(), None);
        assert_eq!(session.phase(), SessionPhase::Starting);
    }

    #[test]
    fn rejects_concurrent_start_and_stale_abort() {
        let session = RecordingSession::new();
        let generation = session.begin_start().unwrap();
        assert!(session.begin_start().is_err());
        session.abort_start(generation.wrapping_add(1));
        assert_eq!(session.phase(), SessionPhase::Starting);
        session.abort_start(generation);
        assert_eq!(session.phase(), SessionPhase::Idle);
    }

    #[test]
    fn rejects_stop_while_starting() {
        let session = RecordingSession::new();
        let generation = session.begin_start().unwrap();
        assert!(session.begin_stop().is_err());
        session.abort_start(generation);
    }

    #[tokio::test]
    async fn stop_resources_are_taken_once_and_stale_completion_is_ignored() {
        let session = RecordingSession::new();
        let generation = session.begin_start().unwrap();
        session
            .activate(generation, RecordingManager::new())
            .unwrap();
        session
            .install_transcription_task(generation, tokio::spawn(async {}))
            .unwrap();

        let resources = session.begin_stop().unwrap().unwrap();
        assert_eq!(resources.generation, generation);
        assert_eq!(session.phase(), SessionPhase::Stopping);
        assert!(session.begin_stop().is_err());

        session.finish_stop(generation.wrapping_add(1));
        assert_eq!(session.phase(), SessionPhase::Stopping);
        session.finish_stop(generation);
        assert_eq!(session.phase(), SessionPhase::Idle);
    }
}
