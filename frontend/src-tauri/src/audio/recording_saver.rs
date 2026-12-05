use anyhow::Result;
use log::{error, info, warn};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Runtime};
use tokio::sync::mpsc;
use tokio::sync::Mutex as AsyncMutex;

use super::audio_processing::create_meeting_folder;
use super::incremental_saver::IncrementalAudioSaver;
use super::recording_state::RecordingFrame;

/// Structured transcript segment for JSON export
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub id: String,
    pub text: String,
    pub audio_start_time: f64, // Seconds from recording start
    pub audio_end_time: f64,   // Seconds from recording start
    pub duration: f64,         // Segment duration in seconds
    pub display_time: String,  // Formatted time for display like "[02:15]"
    pub confidence: f32,
    pub sequence_id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<crate::audio::word_timing::WordTiming>,
}

/// Meeting metadata structure
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeetingMetadata {
    pub version: String,
    pub meeting_id: Option<String>,
    pub meeting_name: Option<String>,
    pub created_at: String,
    pub completed_at: Option<String>,
    pub duration_seconds: Option<f64>,
    pub devices: DeviceInfo,
    pub audio_file: String,
    pub transcript_file: String,
    pub sample_rate: u32,
    pub status: String, // "recording", "completed", "error"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub microphone: Option<String>,
    pub system_audio: Option<String>,
}

/// New recording saver using incremental saving strategy
pub struct RecordingSaver {
    incremental_saver: Option<Arc<AsyncMutex<IncrementalAudioSaver>>>,
    meeting_folder: Option<PathBuf>,
    meeting_name: Option<String>,
    /// Started by meeting detection; only such a recording may be discarded.
    automatic: bool,
    metadata: Option<MeetingMetadata>,
    transcript_segments: Arc<Mutex<Vec<TranscriptSegment>>>,
    is_saving: Arc<Mutex<bool>>,
    accumulation_task: Option<tokio::task::JoinHandle<()>>,
    save_error_callback: Option<Arc<dyn Fn(String) + Send + Sync>>,
}

#[derive(Clone)]
pub struct DiarizationTarget {
    transcript_segments: Arc<Mutex<Vec<TranscriptSegment>>>,
    meeting_folder: Option<PathBuf>,
}

/// Session-owned sink used by transcription workers. Keeping this separate
/// from Tauri events guarantees that finalized recordings contain every
/// segment even when the UI is reloading or has no active listener.
#[derive(Clone)]
pub struct TranscriptTarget {
    transcript_segments: Arc<Mutex<Vec<TranscriptSegment>>>,
    meeting_folder: Option<PathBuf>,
}

impl TranscriptTarget {
    pub fn upsert(&self, segment: TranscriptSegment) {
        if let Ok(mut segments) = self.transcript_segments.lock() {
            if let Some(existing) = segments
                .iter_mut()
                .find(|existing| existing.sequence_id == segment.sequence_id)
            {
                *existing = segment;
            } else {
                segments.push(segment);
            }
        }
        if let Some(folder) = &self.meeting_folder {
            let segments = self.snapshot();
            let transcript_path = folder.join("transcripts.json");
            let temp_path = folder.join(".transcripts.json.tmp");
            let json = serde_json::json!({
                "version": "1.0",
                "segments": &segments,
                "last_updated": chrono::Utc::now().to_rfc3339(),
                "total_segments": segments.len(),
            });
            let persisted = serde_json::to_string_pretty(&json)
                .map_err(anyhow::Error::from)
                .and_then(|json| {
                    std::fs::write(&temp_path, json)?;
                    std::fs::rename(&temp_path, &transcript_path)?;
                    Ok(())
                });
            if let Err(error) = persisted {
                warn!("Failed to persist transcript segment: {error}");
            } else {
                write_markdown_exports(folder, &segments);
            }
        }
    }

    pub fn snapshot(&self) -> Vec<TranscriptSegment> {
        self.transcript_segments
            .lock()
            .map(|segments| segments.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod transcript_target_tests {
    use super::*;

    fn segment(sequence_id: u64, text: &str) -> TranscriptSegment {
        TranscriptSegment {
            id: format!("seg_{sequence_id}"),
            text: text.into(),
            audio_start_time: 0.0,
            audio_end_time: 1.0,
            duration: 1.0,
            display_time: "00:00:00".into(),
            confidence: 1.0,
            sequence_id,
            speaker: None,
            words: Vec::new(),
        }
    }

    #[test]
    fn worker_sink_upserts_without_tauri_events() {
        let saver = RecordingSaver::new();
        let target = saver.transcript_target();
        target.upsert(segment(7, "partial"));
        target.upsert(segment(7, "final"));
        target.upsert(segment(8, "next"));

        let snapshot = target.snapshot();
        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot[0].text, "final");
        assert_eq!(saver.get_transcript_segments().len(), snapshot.len());
    }
}

impl RecordingSaver {
    pub fn new() -> Self {
        Self {
            incremental_saver: None,
            meeting_folder: None,
            meeting_name: None,
            automatic: false,
            metadata: None,
            transcript_segments: Arc::new(Mutex::new(Vec::new())),
            is_saving: Arc::new(Mutex::new(false)),
            accumulation_task: None,
            save_error_callback: None,
        }
    }

    pub fn transcript_target(&self) -> TranscriptTarget {
        TranscriptTarget {
            transcript_segments: self.transcript_segments.clone(),
            meeting_folder: self.meeting_folder.clone(),
        }
    }

    /// Set the meeting name for this recording session
    pub fn set_meeting_name(&mut self, name: Option<String>) {
        self.meeting_name = name;
    }

    pub fn set_automatic(&mut self, automatic: bool) {
        self.automatic = automatic;
    }

    /// Set device information in metadata
    pub fn set_device_info(&mut self, mic_name: Option<String>, sys_name: Option<String>) {
        if let Some(ref mut metadata) = self.metadata {
            metadata.devices.microphone = mic_name;
            metadata.devices.system_audio = sys_name;

            // Write updated metadata to disk if folder exists
            if let Some(folder) = &self.meeting_folder {
                let metadata_clone = metadata.clone();
                if let Err(e) = self.write_metadata(folder, &metadata_clone) {
                    warn!("Failed to update metadata with device info: {}", e);
                }
            }
        }
    }

    /// Add or update a structured transcript segment (upserts based on sequence_id)
    /// Also saves incrementally to disk
    pub fn add_transcript_segment(&self, segment: TranscriptSegment) {
        if let Ok(mut segments) = self.transcript_segments.lock() {
            // Check if segment with same sequence_id exists (update it)
            if let Some(existing) = segments
                .iter_mut()
                .find(|s| s.sequence_id == segment.sequence_id)
            {
                *existing = segment.clone();
                info!(
                    "Updated transcript segment {} (seq: {}) - total segments: {}",
                    segment.id,
                    segment.sequence_id,
                    segments.len()
                );
            } else {
                // New segment, add it
                segments.push(segment.clone());
                info!(
                    "Added new transcript segment {} (seq: {}) - total segments: {}",
                    segment.id,
                    segment.sequence_id,
                    segments.len()
                );
            }
        } else {
            error!(
                "Failed to lock transcript segments for adding segment {}",
                segment.id
            );
        }

        // NEW: Save incrementally to disk
        if let Some(folder) = &self.meeting_folder {
            if let Err(e) = self.write_transcripts_json(folder) {
                warn!("Failed to write incremental transcript update: {}", e);
            }
        }
    }

    /// Legacy method for backward compatibility - converts text to basic segment
    pub fn add_transcript_chunk(&self, text: String) {
        let segment = TranscriptSegment {
            id: format!("seg_{}", chrono::Utc::now().timestamp_millis()),
            text,
            audio_start_time: 0.0,
            audio_end_time: 0.0,
            duration: 0.0,
            display_time: "[00:00]".to_string(),
            confidence: 1.0,
            sequence_id: 0,
            speaker: None,
            words: Vec::new(),
        };
        self.add_transcript_segment(segment);
    }

    /// Create the meeting folder (and, with `auto_save`, the checkpoint
    /// saver) before capture starts. With `auto_save` a failure is fatal: a
    /// recording that cannot store its audio must not look like it is running.
    pub fn prepare_folder(&mut self, auto_save: bool) -> Result<()> {
        let Some(name) = self.meeting_name.clone() else {
            return Ok(());
        };
        match self.initialize_meeting_folder(&name, auto_save) {
            Ok(()) => {
                info!("Initialized meeting folder (audio checkpoints: {auto_save})");
                Ok(())
            }
            Err(e) if auto_save => Err(e.context("Could not create the recording folder")),
            Err(e) => {
                // Transcripts-only: the meeting is still saved to the database.
                error!("Failed to initialize meeting folder: {}", e);
                Ok(())
            }
        }
    }

    /// Called with a user-facing message when recorded audio cannot be
    /// written to disk.
    pub fn set_save_error_callback(&mut self, callback: Arc<dyn Fn(String) + Send + Sync>) {
        self.save_error_callback = Some(callback);
    }

    /// Start accumulating mixed frames into the checkpoint saver prepared by
    /// `prepare_folder`. Without `auto_save` frames are discarded.
    pub fn start_accumulation(
        &mut self,
        auto_save: bool,
        mut receiver: mpsc::UnboundedReceiver<RecordingFrame>,
    ) {
        // Start accumulation task
        let is_saving_clone = self.is_saving.clone();
        let incremental_saver_arc = self.incremental_saver.clone();
        let save_audio = auto_save;
        let save_error_callback = self.save_error_callback.clone();
        let mut failing = false;

        self.accumulation_task = Some(tokio::spawn(async move {
            info!(
                "Recording saver accumulation task started (save_audio: {})",
                save_audio
            );

            while let Some(frame) = receiver.recv().await {
                // Check if we should continue
                let should_continue = if let Ok(is_saving) = is_saving_clone.lock() {
                    *is_saving
                } else {
                    false
                };

                if !should_continue {
                    break;
                }

                // Only process audio chunks if auto_save is enabled
                if save_audio {
                    if let Some(saver_arc) = &incremental_saver_arc {
                        let result = saver_arc.lock().await.add_frame(frame);
                        match result {
                            Err(e) => {
                                error!("Failed to save recording audio: {:#}", e);
                                // One notice per failure streak; the saver
                                // retries on its own.
                                if !failing {
                                    if let Some(callback) = &save_error_callback {
                                        callback(format!("{e:#}"));
                                    }
                                }
                                failing = true;
                            }
                            Ok(()) => failing = false,
                        }
                    }
                } else {
                    // auto_save is false: discard audio chunk (no-op)
                    // Transcription already happened in the pipeline before this point
                }
            }

            info!("Recording saver accumulation task ended");
        }));

        // Set saving flag
        if let Ok(mut is_saving) = self.is_saving.lock() {
            *is_saving = true;
        }
    }

    /// Discard only the folder owned by this automatic session.
    /// Capture and transcription have already stopped before this is called.
    pub async fn discard(&mut self) -> Result<()> {
        if let Ok(mut saving) = self.is_saving.lock() {
            *saving = false;
        }
        if let Some(task) = self.accumulation_task.take() {
            // The receiver can stay open while pipeline senders are owned by
            // the manager. Abort and join before touching files on disk.
            task.abort();
            let _ = task.await;
        }
        self.incremental_saver = None;
        if let Some(folder) = self.meeting_folder.take() {
            let root =
                super::recording_preferences::get_default_recordings_folder().canonicalize()?;
            let target = folder.canonicalize()?;
            anyhow::ensure!(
                target.parent() == Some(root.as_path()),
                "Refusing to discard outside recordings directory"
            );
            anyhow::ensure!(self.automatic, "Refusing to discard a manual recording");
            tokio::fs::remove_dir_all(target).await?;
        }
        Ok(())
    }

    /// Initialize meeting folder structure and metadata
    ///
    /// # Arguments
    /// * `meeting_name` - Name of the meeting
    /// * `create_checkpoints` - Whether to create .checkpoints/ directory and IncrementalAudioSaver
    fn initialize_meeting_folder(
        &mut self,
        meeting_name: &str,
        create_checkpoints: bool,
    ) -> Result<()> {
        // Load preferences to get base recordings folder
        let base_folder = super::recording_preferences::get_default_recordings_folder();

        // Create meeting folder structure (with or without .checkpoints/ subdirectory)
        let meeting_folder = create_meeting_folder(&base_folder, meeting_name, create_checkpoints)?;

        // Only initialize incremental saver if checkpoints are needed (auto_save is true)
        if create_checkpoints {
            let incremental_saver = IncrementalAudioSaver::new(meeting_folder.clone(), 48000)?;
            self.incremental_saver = Some(Arc::new(AsyncMutex::new(incremental_saver)));
            info!(
                "✅ Incremental audio saver initialized for meeting: {}",
                meeting_name
            );
        } else {
            info!("⚠️  Skipped incremental audio saver (auto-save disabled)");
        }

        // Create initial metadata
        let metadata = MeetingMetadata {
            version: "1.0".to_string(),
            meeting_id: None, // Will be set by backend
            meeting_name: Some(meeting_name.to_string()),
            created_at: chrono::Utc::now().to_rfc3339(),
            completed_at: None,
            duration_seconds: None,
            devices: DeviceInfo {
                microphone: None, // Could be enhanced to store actual device names
                system_audio: None,
            },
            audio_file: if create_checkpoints {
                "audio.mp4".to_string()
            } else {
                "".to_string()
            },
            transcript_file: "transcripts.json".to_string(),
            sample_rate: 48000,
            status: "recording".to_string(),
        };

        // Write initial metadata.json
        self.write_metadata(&meeting_folder, &metadata)?;

        self.meeting_folder = Some(meeting_folder);
        self.metadata = Some(metadata);

        Ok(())
    }

    /// Write metadata.json to disk (atomic write with temp file)
    fn write_metadata(&self, folder: &PathBuf, metadata: &MeetingMetadata) -> Result<()> {
        let metadata_path = folder.join("metadata.json");
        let temp_path = folder.join(".metadata.json.tmp");

        let json_string = serde_json::to_string_pretty(metadata)?;
        std::fs::write(&temp_path, json_string)?;
        std::fs::rename(&temp_path, &metadata_path)?; // Atomic

        Ok(())
    }

    /// Write transcripts.json to disk (atomic write with temp file and validation)
    fn write_transcripts_json(&self, folder: &PathBuf) -> Result<()> {
        // Clone segments to avoid holding lock during I/O
        let segments_clone = if let Ok(segments) = self.transcript_segments.lock() {
            segments.clone()
        } else {
            error!("Failed to lock transcript segments for writing");
            return Err(anyhow::anyhow!("Failed to lock transcript segments"));
        };

        info!(
            "Writing {} transcript segments to JSON",
            segments_clone.len()
        );

        let transcript_path = folder.join("transcripts.json");
        let temp_path = folder.join(".transcripts.json.tmp");

        // Create JSON structure
        let json = serde_json::json!({
            "version": "1.0",
            "segments": segments_clone,
            "last_updated": chrono::Utc::now().to_rfc3339(),
            "total_segments": segments_clone.len()
        });

        // Serialize to pretty JSON string
        let json_string = serde_json::to_string_pretty(&json).map_err(|e| {
            error!("Failed to serialize transcripts to JSON: {}", e);
            anyhow::anyhow!("JSON serialization failed: {}", e)
        })?;

        // Write to temp file with error handling
        std::fs::write(&temp_path, &json_string).map_err(|e| {
            error!(
                "Failed to write transcript temp file to {}: {}",
                temp_path.display(),
                e
            );
            anyhow::anyhow!("Failed to write temp file: {}", e)
        })?;

        // Verify temp file was written correctly
        if !temp_path.exists() {
            error!(
                "Temp transcript file does not exist after write: {}",
                temp_path.display()
            );
            return Err(anyhow::anyhow!("Temp file verification failed"));
        }

        // Atomic rename
        std::fs::rename(&temp_path, &transcript_path).map_err(|e| {
            error!(
                "Failed to rename transcript file from {} to {}: {}",
                temp_path.display(),
                transcript_path.display(),
                e
            );
            anyhow::anyhow!("Failed to rename transcript file: {}", e)
        })?;

        info!(
            "✅ Successfully wrote transcripts.json with {} segments",
            segments_clone.len()
        );

        write_markdown_exports(folder, &segments_clone);
        Ok(())
    }

    // in frontend/src-tauri/src/audio/recording_saver.rs
    pub fn get_stats(&self) -> (usize, u32) {
        if let Some(ref saver) = self.incremental_saver {
            if let Ok(guard) = saver.try_lock() {
                (guard.get_checkpoint_count() as usize, 48000)
            } else {
                (0, 48000)
            }
        } else {
            (0, 48000)
        }
    }

    /// Stop and save using incremental saving approach
    ///
    /// # Arguments
    /// * `app` - Tauri app handle for emitting events
    /// * `recording_duration` - Actual recording duration in seconds (from RecordingState)
    pub async fn stop_and_save<R: Runtime>(
        &mut self,
        app: &AppHandle<R>,
        recording_duration: Option<f64>,
    ) -> Result<Option<String>, String> {
        info!("Stopping recording saver");

        // Stop accumulation
        if let Ok(mut is_saving) = self.is_saving.lock() {
            *is_saving = false;
        }

        // Give time for final chunks
        tokio::time::sleep(tokio::time::Duration::from_millis(200)).await;

        // Check if incremental saver exists (indicates auto_save was enabled)
        let should_save_audio = self.incremental_saver.is_some();

        if !should_save_audio {
            info!("⚠️  No audio saver initialized (auto-save was disabled) - skipping audio finalization");
            info!("✅ Transcripts and metadata already saved incrementally");
            return Ok(None);
        }

        // Finalize incremental saver (merge checkpoints into final audio.mp4)
        let final_audio_path = if let Some(saver_arc) = &self.incremental_saver {
            let mut saver = saver_arc.lock().await;
            match saver.finalize().await {
                Ok(path) => {
                    info!("✅ Successfully finalized audio: {}", path.display());
                    path
                }
                Err(e) => {
                    error!("❌ Failed to finalize incremental saver: {}", e);
                    return Err(format!("Failed to finalize audio: {}", e));
                }
            }
        } else {
            error!("No incremental saver initialized - cannot save recording");
            return Err("No incremental saver initialized".to_string());
        };
        let trim = super::recording_preferences::load_recording_preferences(app)
            .await
            .map_or(true, |preferences| preferences.trim_silent_edges);
        let recording_duration = if trim {
            self.trim_silent_edges(&final_audio_path, recording_duration)
        } else {
            recording_duration
        };

        // Save final transcripts.json with validation
        if let Some(folder) = &self.meeting_folder {
            if let Err(e) = self.write_transcripts_json(folder) {
                error!("❌ Failed to write final transcripts: {}", e);
                return Err(format!("Failed to save transcripts: {}", e));
            }

            // Verify transcripts were written correctly
            let transcript_path = folder.join("transcripts.json");
            if !transcript_path.exists() {
                error!(
                    "❌ Transcript file was not created at: {}",
                    transcript_path.display()
                );
                return Err("Transcript file verification failed".to_string());
            }
            info!(
                "✅ Transcripts saved and verified at: {}",
                transcript_path.display()
            );
        }

        // Update metadata to completed status with actual recording duration
        if let (Some(folder), Some(mut metadata)) = (&self.meeting_folder, self.metadata.clone()) {
            metadata.status = "completed".to_string();
            metadata.completed_at = Some(chrono::Utc::now().to_rfc3339());

            // Use actual recording duration from RecordingState (more accurate than transcript segments)
            // Falls back to last transcript segment if duration not provided
            metadata.duration_seconds = recording_duration.or_else(|| {
                if let Ok(segments) = self.transcript_segments.lock() {
                    segments.last().map(|seg| seg.audio_end_time)
                } else {
                    None
                }
            });

            if let Err(e) = self.write_metadata(folder, &metadata) {
                error!("❌ Failed to update metadata to completed: {}", e);
                return Err(format!("Failed to update metadata: {}", e));
            }

            info!(
                "✅ Metadata updated with duration: {:?}s",
                metadata.duration_seconds
            );
        }

        // Emit save event with audio and transcript paths
        let save_event = serde_json::json!({
            "audio_file": final_audio_path.to_string_lossy(),
            "transcript_file": self.meeting_folder.as_ref()
                .map(|f| f.join("transcripts.json").to_string_lossy().to_string()),
            "meeting_name": self.meeting_name,
            "meeting_folder": self.meeting_folder.as_ref()
                .map(|f| f.to_string_lossy().to_string())
        });

        if let Err(e) = app.emit("recording-saved", &save_event) {
            warn!("Failed to emit recording-saved event: {}", e);
        }

        // Keep segments until the recording manager is dropped: the optional
        // post-save diarization pass needs their timestamps to attach labels.
        Ok(Some(final_audio_path.to_string_lossy().to_string()))
    }

    /// Cut silent edges off the finalized file and move the segments onto the
    /// new timeline. Returns the duration of the file as saved. A failed cut
    /// keeps the recording untouched.
    fn trim_silent_edges(&self, audio_path: &std::path::Path, duration: Option<f64>) -> Option<f64> {
        let Ok(mut segments) = self.transcript_segments.lock() else {
            return duration;
        };
        let Some((start, end)) = super::edge_trim::speech_window(&segments, duration) else {
            return duration;
        };
        if let Err(error) = super::edge_trim::trim_audio_file(audio_path, start, end) {
            warn!("Could not trim silent edges, keeping the full recording: {error}");
            return duration;
        }
        super::edge_trim::shift_segments(&mut segments, start);
        let saved = if end.is_finite() {
            Some(end - start)
        } else {
            duration.map(|duration| duration - start)
        };
        info!("Trimmed silent edges: kept {start:.1}s..{end:.1}s of {duration:?}s");
        saved
    }

    /// Get the meeting folder path (for passing to backend)
    pub fn get_meeting_folder(&self) -> Option<&PathBuf> {
        self.meeting_folder.as_ref()
    }

    /// Get accumulated transcript segments (for reload sync)
    pub fn get_transcript_segments(&self) -> Vec<TranscriptSegment> {
        if let Ok(segments) = self.transcript_segments.lock() {
            segments.clone()
        } else {
            Vec::new()
        }
    }

    /// Apply the speaker turn with the greatest temporal overlap to every ASR
    /// segment. This keeps the original ASR segmentation intact for playback.
    pub fn apply_speaker_turns(&self, turns: &[super::diarization::SpeakerTurn]) {
        if let Ok(mut segments) = self.transcript_segments.lock() {
            for segment in segments.iter_mut() {
                let best = turns
                    .iter()
                    .filter_map(|turn| {
                        let overlap = (segment.audio_end_time.min(turn.end)
                            - segment.audio_start_time.max(turn.start))
                        .max(0.0);
                        (overlap > 0.0).then_some((overlap, &turn.speaker))
                    })
                    .max_by(|left, right| left.0.total_cmp(&right.0));
                segment.speaker = best.map(|(_, speaker)| speaker.clone());
            }
        }
        if let Some(folder) = &self.meeting_folder {
            if let Err(error) = self.write_transcripts_json(folder) {
                warn!("Failed to save diarized transcript: {error}");
            }
        }
    }

    pub fn diarization_target(&self) -> DiarizationTarget {
        DiarizationTarget {
            transcript_segments: Arc::clone(&self.transcript_segments),
            meeting_folder: self.meeting_folder.clone(),
        }
    }

    /// Get meeting name (for reload sync)
    pub fn get_meeting_name(&self) -> Option<String> {
        self.meeting_name.clone()
    }
}

impl DiarizationTarget {
    pub fn apply_speaker_turns(
        &self,
        turns: &[super::diarization::SpeakerTurn],
    ) -> Vec<(u64, String)> {
        let labels = if let Ok(mut segments) = self.transcript_segments.lock() {
            for segment in segments.iter_mut() {
                let best = turns
                    .iter()
                    .filter_map(|turn| {
                        let overlap = (segment.audio_end_time.min(turn.end)
                            - segment.audio_start_time.max(turn.start))
                        .max(0.0);
                        (overlap > 0.0).then_some((overlap, &turn.speaker))
                    })
                    .max_by(|left, right| left.0.total_cmp(&right.0));
                segment.speaker = best.map(|(_, speaker)| speaker.clone());
            }
            segments
                .iter()
                .filter_map(|segment| {
                    segment
                        .speaker
                        .clone()
                        .map(|speaker| (segment.sequence_id, speaker))
                })
                .collect()
        } else {
            Vec::new()
        };
        if let Some(folder) = &self.meeting_folder {
            let segments = self
                .transcript_segments
                .lock()
                .map(|segments| segments.clone())
                .unwrap_or_default();
            let json = serde_json::json!({"version":"1.0", "segments":segments, "last_updated":chrono::Utc::now().to_rfc3339(), "total_segments":segments.len()});
            if let Err(error) = std::fs::write(
                folder.join("transcripts.json"),
                serde_json::to_string_pretty(&json).unwrap_or_default(),
            ) {
                warn!("Failed to save diarized transcript: {error}");
            }
            write_markdown_exports(folder, &segments);
        }
        labels
    }
}

/// Mirror the in-memory segments into `transcript.md` /
/// `transcript_with_speakers.md` next to `transcripts.json`.
fn write_markdown_exports(folder: &std::path::Path, segments: &[TranscriptSegment]) {
    super::transcript_export::write_transcript_exports_logged(
        folder,
        &segments
            .iter()
            .map(|segment| super::transcript_export::ExportLine {
                start_seconds: Some(segment.audio_start_time),
                text: segment.text.clone(),
                speaker: segment.speaker.clone(),
            })
            .collect::<Vec<_>>(),
    );
}

impl Default for RecordingSaver {
    fn default() -> Self {
        Self::new()
    }
}
