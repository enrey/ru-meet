use std::sync::Mutex as StdMutex;
// Removed unused import

// Performance optimization: Conditional logging macros for hot paths
#[cfg(debug_assertions)]
macro_rules! perf_debug {
    ($($arg:tt)*) => {
        log::debug!($($arg)*)
    };
}

#[cfg(not(debug_assertions))]
macro_rules! perf_debug {
    ($($arg:tt)*) => {};
}

#[cfg(debug_assertions)]
macro_rules! perf_trace {
    ($($arg:tt)*) => {
        log::trace!($($arg)*)
    };
}

#[cfg(not(debug_assertions))]
macro_rules! perf_trace {
    ($($arg:tt)*) => {};
}

// Re-export async logging macros for external use (removed due to macro conflicts)

// Declare audio module
pub mod anthropic;
pub mod api;
pub mod audio;
pub mod automation;
mod background_process;
mod background_work;
mod background_worker;
#[cfg(debug_assertions)]
mod bindings;
pub mod config;
pub mod console_utils;
pub mod database;
pub mod gigaam_engine;
pub mod gigaam_onnx;
pub mod groq;
pub mod i18n;
pub mod logging;
pub mod notifications;
pub mod ollama;
pub mod onboarding;
pub mod openai;
pub mod openrouter;
pub mod parakeet_engine;
pub mod portable;
pub mod processing;
mod recap_documents;
mod recap_markup;
mod recaps;
pub mod release_notes;
pub use audio::tts::server::run_if_requested as run_tts_server;
pub use background_worker::run_if_requested as run_background_worker;
pub mod state;
pub mod summary;
mod tasks;
pub mod tray;
mod tray_badge;
pub mod utils;
pub mod whisper_engine;

use audio::{list_audio_devices, trigger_audio_permission, AudioDevice};
use log::{error as log_error, info as log_info};
use notifications::commands::NotificationManagerState;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::RwLock;

#[cfg(target_os = "windows")]
enum OnnxRuntimeState {
    Pending,
    Ready,
    Failed(String),
}

#[cfg(target_os = "windows")]
static ONNX_RUNTIME_STATE: std::sync::LazyLock<(StdMutex<OnnxRuntimeState>, std::sync::Condvar)> =
    std::sync::LazyLock::new(|| {
        (
            StdMutex::new(OnnxRuntimeState::Pending),
            std::sync::Condvar::new(),
        )
    });

/// Blocks (with a timeout) until the background ONNX Runtime init started in
/// `setup()` has finished. On some Windows machines, ONNX Runtime's native
/// `CreateEnv` call itself can hang indefinitely (independent of model, file,
/// optimization level, or telemetry setting - reproduced with a minimal,
/// single-threaded `ort` session builder outside Tauri entirely). When that
/// happens there's no code-level fix on our side; the best we can do is fail
/// fast with a clear error instead of leaving the caller (e.g. start_recording)
/// hanging forever, which previously showed up as an infinite "Start Recording"
/// spinner with no feedback at all.
pub(crate) fn ensure_onnx_runtime_available() -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    {
        let (lock, cvar) = &*ONNX_RUNTIME_STATE;
        let state = lock.lock().unwrap();
        let (state, wait_result) = cvar
            .wait_timeout_while(state, std::time::Duration::from_secs(20), |s| {
                matches!(s, OnnxRuntimeState::Pending)
            })
            .unwrap();
        if wait_result.timed_out() {
            anyhow::bail!(
                "ONNX Runtime failed to initialize (timed out). This can happen if security \
                 software is intercepting the process; try adding an exclusion for Ru-Meet, or \
                 restart the app."
            );
        }
        if let OnnxRuntimeState::Failed(error) = &*state {
            anyhow::bail!("{error}");
        }
    }

    Ok(())
}

#[cfg(target_os = "windows")]
fn catch_onnx_runtime_init<F, E>(init: F) -> Result<(), String>
where
    F: FnOnce() -> Result<(), E>,
    E: std::fmt::Display,
{
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(init)) {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("unknown panic");
            Err(format!("ONNX Runtime initialization panicked: {message}"))
        }
    }
}

#[cfg(target_os = "windows")]
fn record_onnx_runtime_failure(error: String) {
    log::error!("{error}");
    let (lock, cvar) = &*ONNX_RUNTIME_STATE;
    *lock.lock().unwrap() = OnnxRuntimeState::Failed(error);
    cvar.notify_all();
}

#[cfg(target_os = "windows")]
fn record_onnx_runtime_success() {
    let (lock, cvar) = &*ONNX_RUNTIME_STATE;
    *lock.lock().unwrap() = OnnxRuntimeState::Ready;
    cvar.notify_all();
}

#[cfg(all(test, target_os = "windows"))]
mod onnx_runtime_tests {
    use super::catch_onnx_runtime_init;

    #[test]
    fn catch_onnx_runtime_init_converts_errors_and_panics() {
        assert!(catch_onnx_runtime_init(|| Ok::<(), &str>(())).is_ok());
        assert_eq!(
            catch_onnx_runtime_init(|| Err::<(), _>("initializer error")),
            Err("initializer error".to_string())
        );

        let error = catch_onnx_runtime_init(|| -> Result<(), &str> {
            panic!("synthetic loader panic");
        })
        .unwrap_err();
        assert!(error.contains("synthetic loader panic"));
    }
}

// Global language preference storage (default to "auto-translate" for automatic translation to English)
static LANGUAGE_PREFERENCE: std::sync::LazyLock<StdMutex<String>> =
    std::sync::LazyLock::new(|| StdMutex::new("auto-translate".to_string()));

#[tauri::command]
async fn stop_recording<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Option<audio::recording_commands::FinalizedRecording>, String> {
    log_info!("Attempting to stop recording...");

    // Call the actual audio recording system to stop
    match audio::recording_commands::stop_recording(app.clone()).await {
        Ok(result) => {
            tray::update_tray_menu(&app);

            // Show recording stopped notification through NotificationManager
            // This respects user's notification preferences
            let notification_manager_state = app.state::<NotificationManagerState<R>>();
            if let Err(e) = notifications::commands::show_recording_stopped_notification(
                &app,
                &notification_manager_state,
            )
            .await
            {
                log_error!("Failed to show recording stopped notification: {}", e);
            } else {
                log_info!("Successfully showed recording stopped notification");
            }

            Ok(result)
        }
        Err(e) => {
            log_error!("Failed to stop audio recording: {}", e);
            tray::update_tray_menu(&app);
            Err(format!("Failed to stop recording: {}", e))
        }
    }
}

#[tauri::command]
async fn is_recording() -> bool {
    audio::recording_commands::is_recording().await
}

/// F12 in every build, release included: the console is how users and we
/// find frontend errors. WebView2 handles F12 itself; WKWebView has no such
/// shortcut, so the page asks for it.
#[tauri::command]
fn open_devtools<R: Runtime>(window: tauri::WebviewWindow<R>) {
    if window.is_devtools_open() {
        window.close_devtools();
    } else {
        window.open_devtools();
    }
}

#[tauri::command]
fn read_audio_file(file_path: String) -> Result<Vec<u8>, String> {
    match std::fs::read(&file_path) {
        Ok(data) => Ok(data),
        Err(e) => Err(format!("Failed to read audio file: {}", e)),
    }
}

#[tauri::command]
async fn save_transcript(file_path: String, content: String) -> Result<(), String> {
    log_info!("Saving transcript to: {}", file_path);

    // Ensure parent directory exists
    if let Some(parent) = std::path::Path::new(&file_path).parent() {
        if !parent.exists() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create directory: {}", e))?;
        }
    }

    // Write content to file
    std::fs::write(&file_path, content)
        .map_err(|e| format!("Failed to write transcript: {}", e))?;

    log_info!("Transcript saved successfully");
    Ok(())
}

// Audio level monitoring commands
#[tauri::command]
async fn start_audio_level_monitoring<R: Runtime>(
    app: AppHandle<R>,
    device_names: Vec<String>,
) -> Result<(), String> {
    log_info!(
        "Starting audio level monitoring for devices: {:?}",
        device_names
    );

    audio::level_monitor::start_monitoring_thread(app, device_names)
        .map(|_| ())
        .map_err(|e| format!("Failed to start audio level monitoring: {}", e))
}

#[tauri::command]
async fn stop_audio_level_monitoring() -> Result<(), String> {
    log_info!("Stopping audio level monitoring");

    audio::level_monitor::stop_monitoring()
        .map_err(|e| format!("Failed to stop audio level monitoring: {}", e))
}

#[tauri::command]
async fn is_audio_level_monitoring() -> bool {
    audio::level_monitor::is_monitoring()
}

// Whisper commands are now handled by whisper_engine::commands module

#[tauri::command]
async fn get_audio_devices() -> Result<Vec<AudioDevice>, String> {
    list_audio_devices()
        .await
        .map_err(|e| format!("Failed to list audio devices: {}", e))
}

#[tauri::command]
async fn trigger_microphone_permission() -> Result<bool, String> {
    trigger_audio_permission()
        .map_err(|e| format!("Failed to trigger microphone permission: {}", e))
}

#[tauri::command]
async fn start_recording_with_devices_and_meeting<R: Runtime>(
    app: AppHandle<R>,
    mic_device_name: Option<String>,
    system_device_name: Option<String>,
    meeting_name: Option<String>,
) -> Result<(), String> {
    log_info!("🚀 CALLED start_recording_with_devices_and_meeting - Mic: {:?}, System: {:?}, Meeting: {:?}",
             mic_device_name, system_device_name, meeting_name);

    // Clone meeting_name for notification use later
    let meeting_name_for_notification = meeting_name.clone();

    let recording_result = audio::recording_commands::start_recording_with_devices_and_meeting(
        app.clone(),
        mic_device_name,
        system_device_name,
        meeting_name,
    )
    .await;

    match recording_result {
        Ok(_) => {
            log_info!("Recording started successfully via tauri command");

            // Show recording started notification through NotificationManager
            // This respects user's notification preferences
            let notification_manager_state = app.state::<NotificationManagerState<R>>();
            if let Err(e) = notifications::commands::show_recording_started_notification(
                &app,
                &notification_manager_state,
                meeting_name_for_notification.clone(),
            )
            .await
            {
                log_error!("Failed to show recording started notification: {}", e);
            }

            Ok(())
        }
        Err(e) => {
            log_error!("Failed to start recording via tauri command: {}", e);
            Err(e)
        }
    }
}

#[tauri::command]
async fn set_language_preference(language: String) -> Result<(), String> {
    let mut lang_pref = LANGUAGE_PREFERENCE
        .lock()
        .map_err(|e| format!("Failed to set language preference: {}", e))?;
    log_info!("Setting language preference to: {}", language);
    *lang_pref = language;
    Ok(())
}

// Internal helper function to get language preference (for use within Rust code)
pub fn get_language_preference_internal() -> Option<String> {
    LANGUAGE_PREFERENCE.lock().ok().map(|lang| lang.clone())
}

pub fn run() {
    log::set_max_level(log::LevelFilter::Info);

    let mut context = tauri::generate_context!();
    #[cfg(target_os = "windows")]
    let portable_window = if portable::data_root().is_some() {
        // Create the window in setup so its WebView profile can live beside the exe.
        Some(context.config_mut().app.windows.remove(0))
    } else {
        None
    };

    let mut builder = tauri::Builder::default();

    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    {
        if portable::data_root().is_none() {
            builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
                log_info!(
                    "Second app instance requested with args: {:?}, cwd: {:?}",
                    args,
                    cwd
                );

                tray::focus_main_window(app);
            }));
        }
    }

    builder
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .manage(whisper_engine::parallel_commands::ParallelProcessorState::new())
        .manage(Arc::new(RwLock::new(
            None::<notifications::manager::NotificationManager<tauri::Wry>>,
        )) as NotificationManagerState<tauri::Wry>)
        .manage(audio::init_system_audio_state())
        .manage(summary::summary_engine::ModelManagerState(Arc::new(
            tokio::sync::Mutex::new(None),
        )))
        .manage(state::DatabaseStartupStatus::default())
        .setup(move |_app| {
            logging::attach(_app.handle());
            #[cfg(debug_assertions)]
            match bindings::write_changed() {
                Ok(changed) if !changed.is_empty() => {
                    log::info!("Regenerated frontend bindings: {changed:?}")
                }
                Ok(_) => {}
                Err(error) => log::warn!("Failed to write frontend bindings: {error}"),
            }
            #[cfg(target_os = "windows")]
            if let (Some(root), Some(window_config)) =
                (portable::data_root(), portable_window.as_ref())
            {
                _app.asset_protocol_scope().allow_directory(root, true)?;
                tauri::WebviewWindowBuilder::from_config(_app, window_config)?
                    .data_directory(root.join("webview"))
                    .build()?;
            }
            #[cfg(target_os = "windows")]
            match _app
                .path()
                .resolve("onnxruntime.dll", tauri::path::BaseDirectory::Resource)
            {
                Ok(runtime_path) => {
                    let runtime_path = runtime_path.to_string_lossy().into_owned();
                    // `ort` rc.12 may block while dynamically loading a DLL on
                    // Windows. Never do that work on Tauri's setup/UI thread: a
                    // blocked loader otherwise creates a permanent white window.
                    if let Err(error) = std::thread::Builder::new()
                        .name("onnx-runtime-init".to_string())
                        .spawn(move || {
                            match catch_onnx_runtime_init(|| {
                                ort::init_from(&runtime_path)?
                                    .with_telemetry(false)
                                    .commit();
                                Ok::<(), ort::LoadDynamicError>(())
                            }) {
                                Ok(()) => {
                                    log::info!(
                                        "Initialized bundled ONNX Runtime from {}",
                                        runtime_path
                                    );
                                    record_onnx_runtime_success();
                                }
                                Err(error) => record_onnx_runtime_failure(format!(
                                    "Failed to initialize bundled ONNX Runtime from {}: {}",
                                    runtime_path, error
                                )),
                            }
                        })
                    {
                        record_onnx_runtime_failure(format!(
                            "Failed to start ONNX Runtime initialization thread: {}",
                            error
                        ));
                    }
                }
                Err(error) => record_onnx_runtime_failure(format!(
                    "Failed to resolve bundled ONNX Runtime resource: {}",
                    error
                )),
            };

            // Open the recordings folder to the webview so the transcript's
            // per-phrase player can read the audio. Preferences load from the
            // store, so do it off the setup thread.
            let app_for_recordings = _app.handle().clone();
            tauri::async_runtime::spawn(async move {
                match audio::recording_preferences::load_recording_preferences(&app_for_recordings)
                    .await
                {
                    Ok(preferences) => audio::recording_preferences::allow_recordings_folder(
                        &app_for_recordings,
                        &preferences.save_folder,
                    ),
                    Err(error) => log::warn!(
                        "Could not read recording preferences to grant audio access: {error}"
                    ),
                }
            });

            log::info!("Application setup complete");

            // Initialize system tray
            if let Err(e) = tray::create_tray(_app.handle()) {
                log::error!("Failed to create system tray: {}", e);
            }

            // Initialize notification system with proper defaults
            log::info!("Initializing notification system...");
            let app_for_notif = _app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let notif_state = app_for_notif.state::<NotificationManagerState<tauri::Wry>>();
                match notifications::commands::initialize_notification_manager(
                    app_for_notif.clone(),
                )
                .await
                {
                    Ok(manager) => {
                        // Set default consent and permissions on first launch
                        if let Err(e) = manager.set_consent(true).await {
                            log::error!("Failed to set initial consent: {}", e);
                        }
                        if let Err(e) = manager.request_permission().await {
                            log::error!("Failed to request initial permission: {}", e);
                        }

                        // Store the initialized manager
                        let mut state_lock = notif_state.write().await;
                        *state_lock = Some(manager);
                        log::info!("Notification system initialized with default permissions");
                    }
                    Err(e) => {
                        log::error!("Failed to initialize notification manager: {}", e);
                    }
                }
            });

            // Set models directory to use app_data_dir (unified storage location)
            whisper_engine::commands::set_models_directory(&_app.handle());

            // Initialize Whisper engine on startup
            tauri::async_runtime::spawn(async {
                if let Err(e) = whisper_engine::commands::whisper_init().await {
                    log::error!("Failed to initialize Whisper engine on startup: {}", e);
                }
            });

            // Set Parakeet models directory
            parakeet_engine::commands::set_models_directory(&_app.handle());

            // Initialize Parakeet engine on startup
            tauri::async_runtime::spawn(async {
                if let Err(e) = parakeet_engine::commands::parakeet_init().await {
                    log::error!("Failed to initialize Parakeet engine on startup: {}", e);
                }
            });

            if let Err(error) = audio::diarization::load_diarization_settings(&_app.handle()) {
                log::warn!("Failed to load diarization settings: {}", error);
            }

            // GigaAM uses the same app data model root as the other local engines.
            gigaam_engine::set_models_directory(&_app.handle());
            tauri::async_runtime::spawn(async {
                if let Err(e) = gigaam_engine::gigaam_init().await {
                    log::error!("Failed to initialize GigaAM engine on startup: {}", e);
                }
            });

            // Silero VAD used a separate, legacy `%APPDATA%/Meetily/models`
            // directory keyed off the OS default rather than the app
            // identifier; unify it with everyone else's app_data_dir-based
            // location.
            audio::vad::set_models_directory(&_app.handle());

            // Reading a summary aloud loads ~1 GB of model files; do it now so
            // the first Play does not wait for it.
            audio::tts::load_settings(&_app.handle());
            audio::tts::preload(&_app.handle());

            // Forward built-in-model generation progress to the UI. Registered
            // here because this is where the concrete AppHandle lives; the
            // summary pipeline only knows about the closure.
            let app_handle_for_progress = _app.handle().clone();
            summary::summary_engine::client::set_progress_emitter(Box::new(move |progress| {
                let _ = app_handle_for_progress.emit("summary-progress", progress);
            }));

            // Initialize ModelManager for summary engine (async, non-blocking)
            let app_handle_for_model_manager = _app.handle().clone();
            tauri::async_runtime::spawn(async move {
                match summary::summary_engine::commands::init_model_manager_at_startup(
                    &app_handle_for_model_manager,
                )
                .await
                {
                    Ok(_) => log::info!("ModelManager initialized successfully at startup"),
                    Err(e) => {
                        log::warn!("Failed to initialize ModelManager at startup: {}", e);
                        log::warn!("ModelManager will be lazy-initialized on first use");
                    }
                }
            });

            // Trigger system audio permission request on startup (similar to microphone permission)
            // #[cfg(target_os = "macos")]
            // {
            //     tauri::async_runtime::spawn(async {
            //         if let Err(e) = audio::permissions::trigger_system_audio_permission() {
            //             log::warn!("Failed to trigger system audio permission: {}", e);
            //         }
            //     });
            // }

            // Initialize database (handles first launch detection and conditional setup)
            if let Err(error) = tauri::async_runtime::block_on(async {
                database::setup::initialize_database_on_startup(&_app.handle()).await
            }) {
                // Do not abort the process: the renderer can offer to preserve
                // and reinitialize the database through a confirmed recovery
                // action. There is deliberately no automatic reset here.
                log::error!("Database startup failed: {}", error);
                _app.state::<state::DatabaseStartupStatus>()
                    .set_error(error);
            }

            tasks::initialize(_app.handle().clone());

            if let Err(error) = audio::recording_sources::initialize(_app.handle()) {
                log::error!("Could not initialize recording sources: {error}");
            }
            if let Err(error) = automation::initialize(_app.handle()) {
                log::error!("Could not initialize meeting automation: {error}");
            }

            // Initialize bundled templates directory for dynamic template discovery
            log::info!("Initializing bundled templates directory...");
            if let Ok(resource_path) = _app.handle().path().resource_dir() {
                let templates_dir = resource_path.join("templates");
                log::info!(
                    "Setting bundled templates directory to: {:?}",
                    templates_dir
                );
                summary::templates::set_bundled_templates_dir(templates_dir);
            } else {
                log::warn!("Failed to resolve resource directory for templates");
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    if let Err(e) = window.hide() {
                        log::error!("Failed to hide main window on close request: {}", e);
                    } else {
                        log::info!("Main window hidden to tray on close request");
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            i18n::set_ui_language,
            tasks::get_tasks,
            tasks::retry_task,
            tasks::dismiss_task,
            automation::get_automation_preferences,
            automation::set_auto_record_meetings,
            automation::set_launch_at_login,
            automation::set_auto_record_excluded_apps,
            automation::set_auto_record_call_apps,
            automation::set_auto_record_option,
            automation::get_manual_silence_stop,
            automation::set_manual_silence_stop,
            automation::set_meeting_playback_active,
            stop_recording,
            audio::diarization::set_diarization_settings,
            audio::diarization::get_diarization_settings,
            audio::diarization::get_diarization_status,
            audio::diarization::get_meeting_speaker_turns,
            audio::diarization::rename_meeting_speaker,
            audio::diarization::rerun_diarization,
            audio::diarization::cancel_diarization,
            audio::diarization::download_diarization_models,
            audio::diarization::get_diarization_model_statuses,
            audio::voiceprint::get_voice_enrollment_candidates,
            audio::voiceprint::remember_voice,
            audio::voiceprint::get_meeting_voice_links,
            audio::voiceprint::confirm_voice_suggestion,
            audio::voiceprint::reject_voice_suggestion,
            audio::voiceprint::refresh_voice_suggestions,
            audio::voiceprint::match_voice_library,
            audio::voiceprint::list_voice_profiles,
            audio::voiceprint::rename_voice_profile,
            audio::voiceprint::delete_voice_profile,
            audio::voiceprint::delete_voice_sample,
            is_recording,
            open_devtools,
            read_audio_file,
            save_transcript,
            whisper_engine::commands::whisper_init,
            whisper_engine::commands::whisper_get_available_models,
            whisper_engine::commands::whisper_load_model,
            whisper_engine::commands::whisper_get_current_model,
            whisper_engine::commands::whisper_is_model_loaded,
            whisper_engine::commands::whisper_has_available_models,
            whisper_engine::commands::whisper_validate_model_ready,
            whisper_engine::commands::whisper_transcribe_audio,
            whisper_engine::commands::whisper_get_models_directory,
            whisper_engine::commands::whisper_download_model,
            whisper_engine::commands::whisper_cancel_download,
            whisper_engine::commands::whisper_delete_corrupted_model,
            // Parakeet engine commands
            parakeet_engine::commands::parakeet_init,
            parakeet_engine::commands::parakeet_get_available_models,
            parakeet_engine::commands::parakeet_load_model,
            parakeet_engine::commands::parakeet_get_current_model,
            parakeet_engine::commands::parakeet_is_model_loaded,
            parakeet_engine::commands::parakeet_has_available_models,
            parakeet_engine::commands::parakeet_validate_model_ready,
            parakeet_engine::commands::parakeet_transcribe_audio,
            parakeet_engine::commands::parakeet_get_models_directory,
            parakeet_engine::commands::parakeet_download_model,
            parakeet_engine::commands::parakeet_retry_download,
            parakeet_engine::commands::parakeet_cancel_download,
            parakeet_engine::commands::parakeet_delete_corrupted_model,
            parakeet_engine::commands::open_parakeet_models_folder,
            // GigaAM commands
            gigaam_engine::gigaam_init,
            gigaam_engine::gigaam_get_available_models,
            gigaam_engine::gigaam_has_available_models,
            gigaam_engine::gigaam_load_model,
            gigaam_engine::gigaam_unload_model,
            gigaam_engine::gigaam_is_model_loaded,
            gigaam_engine::gigaam_get_current_model,
            gigaam_engine::gigaam_get_active_provider,
            gigaam_engine::gigaam_validate_model_ready,
            gigaam_engine::gigaam_transcribe_audio,
            gigaam_engine::gigaam_download_model,
            audio::saved_transcription::term_correction_model_available,
            audio::saved_transcription::install_term_correction_model,
            gigaam_engine::gigaam_delete_model,
            gigaam_engine::gigaam_get_models_directory,
            // Parallel processing commands
            whisper_engine::parallel_commands::initialize_parallel_processor,
            whisper_engine::parallel_commands::start_parallel_processing,
            whisper_engine::parallel_commands::pause_parallel_processing,
            whisper_engine::parallel_commands::resume_parallel_processing,
            whisper_engine::parallel_commands::stop_parallel_processing,
            whisper_engine::parallel_commands::get_parallel_processing_status,
            whisper_engine::parallel_commands::get_system_resources,
            whisper_engine::parallel_commands::check_resource_constraints,
            whisper_engine::parallel_commands::calculate_optimal_workers,
            whisper_engine::parallel_commands::prepare_audio_chunks,
            whisper_engine::parallel_commands::test_parallel_processing_setup,
            get_audio_devices,
            trigger_microphone_permission,
            start_recording_with_devices_and_meeting,
            start_audio_level_monitoring,
            stop_audio_level_monitoring,
            is_audio_level_monitoring,
            // Recording pause/resume commands
            audio::recording_commands::pause_recording,
            audio::recording_commands::resume_recording,
            audio::recording_commands::is_recording_paused,
            audio::recording_commands::get_recording_state,
            audio::recording_commands::get_meeting_folder_path,
            audio::recording_commands::open_active_recording_folder,
            audio::recording_commands::get_meeting_audio_path,
            // Reload sync commands (retrieve transcript history and meeting name)
            audio::recording_commands::get_transcript_history,
            audio::recording_commands::get_recording_meeting_name,
            // Playback device detection (Bluetooth warning)
            audio::recording_commands::get_active_audio_output,
            // Reading the summary aloud
            audio::tts::summary_audio::tts_recap_block_audio,
            audio::tts::summary_audio::tts_recap_stop,
            audio::tts::summary_audio::pick_recap_audio_path,
            audio::tts::summary_audio::tts_recap_export_audio,
            audio::tts::voices::tts_list_voices,
            audio::tts::voices::tts_add_voices,
            audio::tts::voices::tts_remove_voice,
            audio::tts::summary_audio::tts_recap_blocks_ready,
            audio::tts::summary_audio::tts_recap_spoken_texts,
            audio::tts::pronunciation::tts_pronunciation_entries,
            audio::tts::pronunciation::tts_save_pronunciation_entries,
            audio::tts::summary_audio::tts_recap_cached_audio,
            recap_documents::pick_recap_documents,
            recap_documents::read_recap_document,
            recap_documents::read_recap_document_bytes,
            recap_documents::recap_media_extensions,
            recap_documents::stash_recap_media,
            recaps::list_recaps,
            recaps::get_recap,
            recaps::meeting_recap_status,
            recaps::create_meeting_recap,
            recaps::rename_recap,
            recaps::create_recap_voiceover,
            recaps::save_voiceover_text,
            recaps::rename_voiceover,
            recaps::delete_voiceover,
            recaps::create_recap,
            recaps::pick_recap_media,
            recaps::list_recap_transcripts,
            recaps::add_recap_source,
            recaps::edit_recap_source,
            recaps::remove_recap_source,
            recaps::reorder_recap_sources,
            recaps::generate_recap,
            recaps::improve_recap,
            audio::tts::tts_get_status,
            audio::tts::tts_set_settings,
            audio::tts::tts_download_model,
            audio::tts::stress::tts_stress_texts,
            processing::process_meeting,
            automation::get_auto_summary,
            automation::set_auto_summary,
            audio::vad::vad_model_status,
            audio::vad::download_vad_model,
            // Audio recovery commands (for transcript recovery feature)
            audio::incremental_saver::recover_audio_from_checkpoints,
            audio::incremental_saver::cleanup_checkpoints,
            audio::incremental_saver::has_audio_checkpoints,
            console_utils::show_console,
            console_utils::hide_console,
            console_utils::toggle_console,
            ollama::get_ollama_models,
            ollama::pull_ollama_model,
            ollama::delete_ollama_model,
            ollama::get_ollama_model_context,
            openai::openai::get_openai_models,
            anthropic::anthropic::get_anthropic_models,
            groq::groq::get_groq_models,
            api::api_get_meetings,
            api::api_match_saved_recordings,
            api::api_search_transcripts,
            api::api_search_meeting_transcript,
            api::api_get_profile,
            api::api_save_profile,
            api::api_update_profile,
            api::api_get_model_config,
            api::api_save_model_config,
            api::api_get_api_key,
            api::api_get_transcript_config,
            api::api_save_transcript_config,
            api::api_get_transcript_api_key,
            api::api_delete_meeting,
            api::api_get_meeting,
            api::api_get_meeting_metadata,
            api::api_get_meeting_transcripts,
            api::api_find_transcript_at_time,
            api::api_save_meeting_title,
            api::api_set_meeting_favorite,
            api::api_save_transcript,
            api::api_update_transcript_speakers,
            api::open_meeting_folder,
            api::test_backend_connection,
            api::debug_backend_connection,
            api::open_external_url,
            release_notes::fetch_release_history,
            logging::get_log_tail,
            logging::open_logs_folder,
            release_notes::get_cached_release_history,
            release_notes::save_release_history,
            // Custom OpenAI commands
            api::api_save_custom_openai_config,
            api::api_get_custom_openai_config,
            api::api_test_custom_openai_connection,
            // Summary commands
            summary::commands::api_process_transcript,
            summary::commands::api_get_summary,
            summary::commands::api_save_meeting_summary,
            summary::commands::api_get_meeting_summary_language,
            summary::commands::api_save_meeting_summary_language,
            summary::commands::api_get_meeting_detected_summary_language,
            summary::commands::api_save_meeting_detected_summary_language,
            summary::commands::api_detect_transcript_summary_language,
            summary::commands::api_cancel_summary,
            // Template commands
            summary::template_commands::api_list_templates,
            summary::template_commands::api_get_template_details,
            summary::template_commands::api_validate_template,
            // Built-in AI commands
            summary::summary_engine::commands::builtin_ai_list_models,
            summary::summary_engine::commands::builtin_ai_get_model_info,
            summary::summary_engine::commands::builtin_ai_download_model,
            summary::summary_engine::commands::builtin_ai_cancel_download,
            summary::summary_engine::commands::builtin_ai_delete_model,
            summary::summary_engine::commands::builtin_ai_is_model_ready,
            summary::summary_engine::commands::builtin_ai_get_available_summary_model,
            summary::summary_engine::commands::builtin_ai_get_recommended_model,
            openrouter::get_openrouter_models,
            audio::recording_preferences::get_recording_preferences,
            audio::recording_commands::switch_recording_devices,
            audio::recording_commands::switch_recording_microphone,
            audio::recording_commands::switch_recording_system_audio,
            audio::recording_commands::get_active_recording_devices,
            audio::recording_commands::get_recording_source_mutes,
            audio::recording_commands::set_recording_source_muted,
            audio::recording_preferences::set_recording_preferences,
            audio::recording_preferences::get_default_recordings_folder_path,
            audio::recording_preferences::open_recordings_folder,
            audio::recording_preferences::select_recording_folder,
            audio::recording_preferences::get_available_audio_backends,
            audio::recording_preferences::get_current_audio_backend,
            audio::recording_preferences::set_audio_backend,
            audio::recording_preferences::get_audio_backend_info,
            // Language preference commands
            set_language_preference,
            // Notification system commands
            notifications::commands::get_notification_settings,
            notifications::commands::set_notification_settings,
            notifications::commands::request_notification_permission,
            notifications::commands::show_notification,
            notifications::commands::show_test_notification,
            notifications::commands::is_dnd_active,
            notifications::commands::get_system_dnd_status,
            notifications::commands::set_manual_dnd,
            notifications::commands::set_notification_consent,
            notifications::commands::clear_notifications,
            notifications::commands::is_notification_system_ready,
            notifications::commands::initialize_notification_manager_manual,
            notifications::commands::test_notification_with_auto_consent,
            notifications::commands::get_notification_stats,
            // System audio capture commands
            audio::system_audio_commands::start_system_audio_capture_command,
            audio::system_audio_commands::list_system_audio_devices_command,
            audio::system_audio_commands::check_system_audio_permissions_command,
            audio::system_audio_commands::start_system_audio_monitoring,
            audio::system_audio_commands::stop_system_audio_monitoring,
            audio::system_audio_commands::get_system_audio_monitoring_status,
            // Screen Recording permission commands
            audio::permissions::check_screen_recording_permission_command,
            audio::permissions::request_screen_recording_permission_command,
            audio::permissions::trigger_system_audio_permission_command,
            // Database import commands
            database::commands::check_first_launch,
            database::commands::get_database_startup_error,
            database::commands::select_legacy_database_path,
            database::commands::detect_legacy_database,
            database::commands::check_default_legacy_database,
            database::commands::check_homebrew_database,
            database::commands::import_and_initialize_database,
            database::commands::initialize_fresh_database,
            database::commands::backup_and_reinitialize_database,
            // Database and Models path commands
            database::commands::get_database_directory,
            database::commands::open_database_folder,
            whisper_engine::commands::open_models_folder,
            // Onboarding commands
            onboarding::get_onboarding_status,
            onboarding::save_onboarding_status_cmd,
            onboarding::reset_onboarding_status_cmd,
            onboarding::complete_onboarding,
            // System settings commands
            #[cfg(target_os = "macos")]
            utils::open_system_settings,
            // Retranscription commands
            audio::retranscription::start_retranscription_command,
            audio::retranscription::cancel_retranscription_command,
            audio::retranscription::is_retranscription_in_progress_command,
            // Import audio commands
            audio::import::select_and_validate_audio_command,
            audio::import::validate_audio_file_command,
            audio::import::start_import_audio_command,
            audio::import::cancel_import_command,
            audio::import::is_import_in_progress_command,
        ])
        .build(context)
        .expect("error while building tauri application")
        .run(|_app_handle, event| {
            match event {
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen { .. } => {
                    tray::focus_main_window(_app_handle);
                }
                tauri::RunEvent::Exit => {
                    log::info!("Application exiting, cleaning up resources...");
                    tauri::async_runtime::block_on(async {
                        // Clean up database connection and checkpoint WAL
                        if let Some(app_state) = _app_handle.try_state::<state::AppState>() {
                            log::info!("Starting database cleanup...");
                            if let Err(e) = app_state.db_manager.cleanup().await {
                                log::error!("Failed to cleanup database: {}", e);
                            } else {
                                log::info!("Database cleanup completed successfully");
                            }
                        } else {
                            log::warn!(
                                "AppState not available for database cleanup (likely first launch)"
                            );
                        }

                        // Clean up sidecar
                        log::info!("Cleaning up sidecar...");
                        if let Err(e) = summary::summary_engine::force_shutdown_sidecar().await {
                            log::error!("Failed to force shutdown sidecar: {}", e);
                        }
                    });
                    log::info!("Application cleanup complete");
                }
                _ => {}
            }
        });
}

/// Initialize the same bundled runtime in the headless process before native work.
fn init_worker_onnx(path: Option<&std::path::Path>) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        let path = path.ok_or_else(|| anyhow::anyhow!("Bundled ONNX Runtime path is missing"))?;
        catch_onnx_runtime_init(|| {
            ort::init_from(path)?.with_telemetry(false).commit();
            Ok::<(), ort::LoadDynamicError>(())
        })
        .map_err(anyhow::Error::msg)?;
        record_onnx_runtime_success();
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(())
}
