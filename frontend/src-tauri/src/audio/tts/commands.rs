//! TTS settings and the speech engine shared by everything that speaks.
//! Recap blocks are synthesized in `summary_audio.rs`.

use super::qwen::{QwenTts, Variant};
use anyhow::{anyhow, Result};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

const SETTINGS_FILE: &str = "tts-settings.json";

/// What the user chose on the settings screen.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsSettings {
    pub enabled: bool,
    /// Which Qwen3-TTS checkpoint reads recap blocks.
    pub model: Variant,
    /// Minutes without speech after which the resident model is unloaded;
    /// 0 keeps it loaded until the app closes or a recording starts.
    #[serde(default = "default_unload_after_minutes")]
    pub unload_after_minutes: u32,
    /// Which voice the Base checkpoints clone, see `voices.rs`.
    #[serde(default = "default_voice")]
    pub voice: String,
}

fn default_voice() -> String {
    super::voices::DEFAULT_VOICE.to_string()
}

fn default_unload_after_minutes() -> u32 {
    15
}

impl Default for TtsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            model: Variant::RuStress,
            unload_after_minutes: default_unload_after_minutes(),
            voice: default_voice(),
        }
    }
}

/// Everything the settings screen needs, without loading the model - which
/// takes a minute once the accelerated graphs are built.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsModel {
    pub id: String,
    pub label: String,
    /// Whether this checkpoint is actually on disk.
    pub installed: bool,
    /// Whether the app can download it (with the runtime) on this platform.
    pub downloadable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsStatus {
    pub enabled: bool,
    /// The selected checkpoint.
    pub model: String,
    pub unload_after_minutes: u32,
    pub voice: String,
    pub models: Vec<TtsModel>,
    /// Why the feature is unavailable, when it is.
    pub problem: Option<String>,
}

static SETTINGS: Lazy<Mutex<TtsSettings>> = Lazy::new(|| Mutex::new(TtsSettings::default()));

static ENGINE: Lazy<Mutex<Option<Arc<QwenTts>>>> = Lazy::new(|| Mutex::new(None));

pub(super) fn data_root<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf> {
    crate::paths::app_data_dir(app)
        .map_err(|error| anyhow!("Cannot resolve the application data directory: {error}"))
}

/// Checkpoints live in `<app data>/models/tts/qwen/<variant>/`.
pub(super) fn models_root<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf> {
    Ok(data_root(app)?.join("models").join("tts").join("qwen"))
}

/// The llama.cpp binaries that run the pipeline.
pub(super) fn runtime_root<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf> {
    Ok(data_root(app)?.join("tts-runtime"))
}

/// audio.cpp's server, which speaks Higgs (ADR 0012); apart from `tts-runtime`,
/// which a llama.cpp update replaces whole.
pub(super) fn higgs_runtime_root<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf> {
    Ok(data_root(app)?.join("tts-audiocpp"))
}

/// What the Higgs server needs on disk: its program, the model, its own folder.
pub(super) fn higgs_paths<R: Runtime>(app: &AppHandle<R>) -> Result<super::higgs::Paths> {
    Ok(super::higgs::Paths {
        runtime: higgs_runtime_root(app)?,
        model: models_root(app)?.join(Variant::Higgs.id()).join("model.gguf"),
        data: data_root(app)?.join("tts-higgs"),
    })
}

/// The bundled reference recording, the voice cloned unless another is chosen.
pub(super) fn default_voice_path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf> {
    Ok(data_root(app)?.join("voices").join("default.wav"))
}

fn is_installed<R: Runtime>(app: &AppHandle<R>, variant: Variant) -> bool {
    if variant == Variant::Higgs {
        return higgs_paths(app).is_ok_and(|paths| {
            paths.model.is_file() && paths.runtime.join(ru_meet_audiocpp::SERVER).is_file()
        });
    }
    models_root(app)
        .map(|root| {
            let directory = root.join(variant.id());
            directory.join("model.gguf").is_file() && directory.join("mmproj.gguf").is_file()
        })
        .unwrap_or(false)
}

pub(super) fn settings() -> TtsSettings {
    SETTINGS
        .lock()
        .map(|settings| settings.clone())
        .unwrap_or_default()
}

/// Read the stored settings at startup, before anything else touches them.
pub fn load_settings<R: Runtime>(app: &AppHandle<R>) {
    let Ok(store) = app.store(crate::paths::store_path(SETTINGS_FILE)) else {
        return;
    };
    let Some(value) = store.get("settings") else {
        return;
    };
    match serde_json::from_value::<TtsSettings>(value.clone()) {
        Ok(stored) => {
            if let Ok(mut current) = SETTINGS.lock() {
                *current = stored;
            }
        }
        Err(error) => log::warn!("Ignoring unreadable TTS settings: {error}"),
    }
}

/// What the settings screen shows: which checkpoints exist on disk and which
/// one is selected. Nothing is loaded here - that costs seconds.
#[tauri::command]
pub fn tts_get_status<R: Runtime>(app: AppHandle<R>) -> TtsStatus {
    let settings = settings();
    let models: Vec<TtsModel> = Variant::all()
        .into_iter()
        .map(|variant| TtsModel {
            id: variant.id().to_string(),
            label: variant.label().to_string(),
            installed: is_installed(&app, variant),
            downloadable: super::install::is_downloadable(variant),
        })
        .collect();

    let problem = if models.iter().all(|model| !model.installed) {
        Some(format!(
            "No speech model is installed in {}",
            models_root(&app)
                .map(|path| path.display().to_string())
                .unwrap_or_default()
        ))
    } else if speaking_variant(&app) != Variant::Higgs
        && !runtime_root(&app)
        .map(|path| {
            path.join(if cfg!(windows) {
                "llama-tts.exe"
            } else {
                "llama-tts"
            })
            .is_file()
        })
        .unwrap_or(false)
    {
        Some("The speech runtime is not installed".to_string())
    } else {
        None
    };

    TtsStatus {
        enabled: settings.enabled,
        model: settings.model.id().to_string(),
        unload_after_minutes: settings.unload_after_minutes,
        voice: settings.voice,
        models,
        problem,
    }
}

/// Store the settings.
#[tauri::command]
pub fn tts_set_settings<R: Runtime>(
    app: AppHandle<R>,
    settings: TtsSettings,
) -> Result<(), String> {
    let store = app
        .store(crate::paths::store_path(SETTINGS_FILE))
        .map_err(|error| error.to_string())?;
    store.set(
        "settings",
        serde_json::to_value(&settings).map_err(|error| error.to_string())?,
    );
    store.save().map_err(|error| error.to_string())?;
    let previous = std::mem::replace(
        &mut *SETTINGS
            .lock()
            .map_err(|_| "The TTS settings lock is unavailable")?,
        settings.clone(),
    );
    if previous.model != settings.model || previous.voice != settings.voice || !settings.enabled {
        super::server::unload();
    }
    Ok(())
}

/// Download the runtime, the voice and `model`, then speak with it.
/// Progress arrives as `tts-download-progress`.
#[tauri::command]
pub async fn tts_download_model<R: Runtime>(app: AppHandle<R>, model: String) -> Result<(), String> {
    let variant =
        Variant::from_id(&model).ok_or_else(|| format!("Unknown speech model: {model}"))?;
    super::install::install(&app, variant)
        .await
        .map_err(|error| error.to_string())?;
    let next = TtsSettings {
        enabled: true,
        model: variant,
        ..settings()
    };
    tts_set_settings(app.clone(), next)?;
    preload(&app);
    Ok(())
}

/// Whether `variant`'s model is in memory, so speech starts without loading it.
pub(crate) fn engine_loaded(variant: Variant) -> bool {
    if variant == Variant::Higgs {
        super::higgs::is_loaded()
    } else {
        super::server::is_loaded()
    }
}

/// Reading aloud is turned on and everything it needs is installed.
pub(crate) fn can_speak<R: Runtime>(app: &AppHandle<R>) -> bool {
    let status = tts_get_status(app.clone());
    status.enabled && status.problem.is_none()
}

/// The checkpoint that will actually speak, falling back to an installed model
/// while the selected one is unavailable.
pub(super) fn speaking_variant<R: Runtime>(app: &AppHandle<R>) -> Variant {
    let chosen = settings().model;
    match is_installed(app, chosen) {
        true => chosen,
        false => Variant::all()
            .into_iter()
            .find(|variant| is_installed(app, *variant))
            .map(|fallback| {
                log::info!(
                    "TTS: {} is not installed, using {} instead",
                    chosen.id(),
                    fallback.id()
                );
                fallback
            })
            .unwrap_or(chosen),
    }
}

/// The engine of `wanted` cloning `voice`, loaded when another one is.
/// `reference_text` replaces the voice's transcript for Higgs (stress-marked,
/// so that it follows the marks of what it says).
pub(super) fn engine<R: Runtime>(
    app: &AppHandle<R>,
    wanted: Variant,
    voice: &str,
    reference_text: Option<&str>,
) -> Result<Arc<QwenTts>> {
    let mut guard = ENGINE
        .lock()
        .map_err(|_| anyhow!("The TTS engine lock is poisoned"))?;
    let speaker = super::voices::speaker_path(app, voice)?;
    let reference_text = (wanted == Variant::Higgs)
        .then(|| reference_text.map(str::to_string).or_else(|| super::voices::transcript(app, voice)))
        .flatten();
    if let Some(engine) = guard.as_ref() {
        if engine.variant() == wanted
            && engine.speaker() == speaker
            && engine.reference_text() == reference_text.as_deref()
        {
            return Ok(engine.clone());
        }
    }
    let loaded = Arc::new(if wanted == Variant::Higgs {
        QwenTts::load_higgs(higgs_paths(app)?, &speaker, reference_text)?
    } else {
        QwenTts::load(&runtime_root(app)?, &models_root(app)?, &speaker, wanted)?
    });
    *guard = Some(loaded.clone());
    Ok(loaded)
}

/// Load the model at startup, the way the transcription engines do, so the
/// first Play does not pay for reading ~1 GB of model files and building the
/// accelerated graphs. Silent when no package is installed.
pub fn preload<R: Runtime>(app: &AppHandle<R>) {
    if !settings().enabled {
        log::info!("TTS is turned off; not loading the model");
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if speaking_variant(&app) == Variant::Higgs {
            match super::install::refresh_higgs_runtime(&app).await {
                Ok(true) => log::info!("The Higgs runtime was updated"),
                Ok(false) => {}
                Err(error) => log::warn!("The Higgs runtime could not be updated, the old one goes on: {error:#}"),
            }
        }
        let _ = tokio::task::spawn_blocking(move || {
            let started = std::time::Instant::now();
            match engine(&app, speaking_variant(&app), &super::voices::resolve(&app, None), None) {
                Ok(_) => log::info!(
                    "TTS engine ready in {:.1}s",
                    started.elapsed().as_secs_f32()
                ),
                Err(error) => log::info!("TTS engine not available: {error}"),
            }
        })
        .await;
    });
}
