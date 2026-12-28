use crate::audio::transcription::{TranscriptResult, TranscriptionError, TranscriptionProvider};
use crate::gigaam_onnx::{ActiveProvider, GigaAMModel, Quantization, TranscribeOptions};
use crate::parakeet_engine::{DownloadProgress, ModelInfo, ModelStatus, QuantizationType};
use crate::transcribe_cpp::{self, GgufModel};
use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{command, AppHandle, Emitter, Manager, Runtime};
use tokio::fs;
use tokio::io::AsyncWriteExt;

pub const MODEL_NAME: &str = "gigaam-v3-e2e-ctc";
const MODEL_DIR: &str = "giga-am-v3-int8";
const MODEL_URL: &str =
    "https://huggingface.co/istupakov/gigaam-v3-onnx/resolve/main/v3_e2e_ctc.int8.onnx";
const VOCAB_URL: &str =
    "https://huggingface.co/istupakov/gigaam-v3-onnx/resolve/main/v3_e2e_ctc_vocab.txt";
const MODEL_SHA256: &str = "2e3fcb7a7b66030336fd10c2fcfb033bd1dc7e1bf238fe5cfd83b1d0cfc9d28e";
const VOCAB_SHA256: &str = "142de7570b3de5b3035ce111a89c228e80e6085273731d944093ddf24fa539cd";
const MODEL_SIZE_MB: u32 = 186;

pub const DEV_MODEL_NAME: &str = "gigaam-dev-q8";
const DEV_MODEL_DIR: &str = "gigaam-dev-q8";
const DEV_MODEL_FILE: &str = "model.gguf";
const DEV_MODEL_URL: &str = "https://huggingface.co/alesha-pro/GigaAM-Dev-GGUF/resolve/102584fc3d286fb9bbfdffdec223141fe8000a2f/GigaAM-Dev-Q8_0.gguf";
const DEV_MODEL_BYTES: u64 = 255_076_352;
const DEV_MODEL_SHA256: &str = "058bf20a7e3ad2184b25178aa4ec00fcaf6f7622d4563641521d0e98f6b7448b";
const DEV_MODEL_SIZE_MB: u32 = 243;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GigaAmVariant {
    V3,
    Dev,
}

impl GigaAmVariant {
    fn parse(name: &str) -> Result<Self> {
        match name {
            MODEL_NAME => Ok(Self::V3),
            DEV_MODEL_NAME => Ok(Self::Dev),
            other => Err(anyhow!("Unknown GigaAM model: {other}")),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::V3 => MODEL_NAME,
            Self::Dev => DEV_MODEL_NAME,
        }
    }
}

enum LoadedModel {
    V3(GigaAMModel),
    Dev(GgufModel),
}

impl LoadedModel {
    fn variant(&self) -> GigaAmVariant {
        match self {
            Self::V3(_) => GigaAmVariant::V3,
            Self::Dev(_) => GigaAmVariant::Dev,
        }
    }

    fn active_provider(&self) -> ActiveProvider {
        match self {
            Self::V3(model) => model.active_provider().clone(),
            Self::Dev(model) => ActiveProvider::from_ggml_backend(model.backend()),
        }
    }
}

pub(crate) fn runtime_dir(gigaam: &Path) -> PathBuf {
    gigaam.join(format!("transcribe-cpp-{}", transcribe_cpp::RELEASE))
}

pub(crate) fn dev_model_file(gigaam: &Path) -> PathBuf {
    gigaam.join(DEV_MODEL_DIR).join(DEV_MODEL_FILE)
}

fn runtime_installed(gigaam: &Path) -> bool {
    runtime_dir(gigaam).join(transcribe_cpp::library_name()).is_file()
}

pub static GIGAAM_ENGINE: Mutex<Option<Arc<GigaAmEngine>>> = Mutex::new(None);
static MODELS_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

pub struct GigaAmEngine {
    models_dir: PathBuf,
    model: tokio::sync::Mutex<Option<LoadedModel>>,
    downloading: AtomicBool,
    downloading_dev: AtomicBool,
    last_known_provider: std::sync::Mutex<Option<(GigaAmVariant, ActiveProvider)>>,
}

impl GigaAmEngine {
    pub(crate) fn new(models_dir: PathBuf) -> Result<Self> {
        let models_dir = models_dir.join("gigaam");
        std::fs::create_dir_all(&models_dir)?;
        Ok(Self {
            models_dir,
            model: tokio::sync::Mutex::new(None),
            downloading: AtomicBool::new(false),
            downloading_dev: AtomicBool::new(false),
            last_known_provider: std::sync::Mutex::new(None),
        })
    }

    fn download_flag(&self, variant: GigaAmVariant) -> &AtomicBool {
        match variant {
            GigaAmVariant::V3 => &self.downloading,
            GigaAmVariant::Dev => &self.downloading_dev,
        }
    }

    fn dev_model_info(&self) -> ModelInfo {
        let file = dev_model_file(&self.models_dir);
        let bytes = std::fs::metadata(&file).map(|metadata| metadata.len()).ok();
        let status = if self.downloading_dev.load(Ordering::Acquire) {
            ModelStatus::Downloading { progress: 0 }
        } else {
            match bytes {
                Some(DEV_MODEL_BYTES) if runtime_installed(&self.models_dir) => {
                    ModelStatus::Available
                }
                Some(DEV_MODEL_BYTES) | None => ModelStatus::Missing,
                Some(file_size) => ModelStatus::Corrupted {
                    file_size,
                    expected_min_size: DEV_MODEL_BYTES,
                },
            }
        };
        ModelInfo {
            name: DEV_MODEL_NAME.to_string(),
            path: self.models_dir.join(DEV_MODEL_DIR),
            size_mb: DEV_MODEL_SIZE_MB,
            quantization: QuantizationType::Int8,
            speed: "Fast".to_string(),
            status,
            description: "Russian speech with English IT terms.".to_string(),
        }
    }

    fn model_path(&self) -> PathBuf {
        self.models_dir.join(MODEL_DIR)
    }

    fn validate_model(path: &Path) -> Result<()> {
        let onnx = path.join("model.int8.onnx");
        let fallback_onnx = path.join("model.onnx");
        if (!onnx.is_file() && !fallback_onnx.is_file()) || !path.join("vocab.txt").is_file() {
            return Err(anyhow!(
                "GigaAM model must contain model.int8.onnx (or model.onnx) and vocab.txt"
            ));
        }
        Ok(())
    }

    pub fn discover_models(&self) -> Vec<ModelInfo> {
        let path = self.model_path();
        let status = if self.downloading.load(Ordering::Acquire) {
            ModelStatus::Downloading { progress: 0 }
        } else if !path.exists() {
            ModelStatus::Missing
        } else if Self::validate_model(&path).is_ok() {
            ModelStatus::Available
        } else {
            ModelStatus::Corrupted {
                file_size: directory_size(&path),
                expected_min_size: MODEL_SIZE_MB as u64 * 1024 * 1024,
            }
        };

        let v3 = ModelInfo {
            name: MODEL_NAME.to_string(),
            path,
            size_mb: MODEL_SIZE_MB,
            quantization: QuantizationType::Int8,
            speed: "Fast".to_string(),
            status,
            description: "Russian speech recognition. Fast and accurate.".to_string(),
        };
        let mut models = vec![v3];
        if transcribe_cpp::RUNTIME.is_some() {
            models.push(self.dev_model_info());
        }
        models
    }

    pub async fn load_model(&self, model_name: &str) -> Result<()> {
        let variant = GigaAmVariant::parse(model_name)?;
        {
            let mut model = self.model.lock().await;
            if model.as_ref().is_some_and(|loaded| loaded.variant() == variant) {
                return Ok(());
            }
            model.take();
        }

        let loaded = match variant {
            GigaAmVariant::V3 => {
                let path = self.model_path();
                Self::validate_model(&path)?;
                crate::ensure_onnx_runtime_available()?;
                tokio::task::spawn_blocking(move || {
                    GigaAMModel::load(&path, &Quantization::Int8).map(LoadedModel::V3)
                })
                .await
            }
            GigaAmVariant::Dev => {
                let file = dev_model_file(&self.models_dir);
                if !file.is_file() || !runtime_installed(&self.models_dir) {
                    return Err(anyhow!("GigaAM v4 Dev is not downloaded"));
                }
                let runtime = runtime_dir(&self.models_dir);
                tokio::task::spawn_blocking(move || {
                    GgufModel::load(&runtime, &file).map(LoadedModel::Dev)
                })
                .await
            }
        }
        .context("GigaAM model load task failed")?
        .map_err(|error| anyhow!("Failed to load GigaAM model: {error}"))?;

        *self
            .last_known_provider
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some((variant, loaded.active_provider()));

        *self.model.lock().await = Some(loaded);
        Ok(())
    }

    pub async fn unload_model(&self) -> bool {
        self.model.lock().await.take().is_some()
    }

    pub async fn is_model_loaded(&self) -> bool {
        self.model.lock().await.is_some()
    }

    /// Human-readable execution provider label ("CPU" / "GPU (DirectML)") for
    /// GigaAM, plus why (when it's CPU-by-fallback rather than CPU-by-platform)
    /// and whether the model is loaded right now vs this being carried over
    /// from the last time it was. `None` only when nothing has ever loaded
    /// this session.
    async fn active_provider_status(&self) -> Option<(GigaAmVariant, ActiveProvider, bool)> {
        if let Some(model) = self.model.lock().await.as_ref() {
            return Some((model.variant(), model.active_provider(), true));
        }

        let (variant, last_known) = self
            .last_known_provider
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()?;
        Some((variant, last_known, false))
    }

    pub async fn transcribe_audio(&self, audio: Vec<f32>) -> Result<String> {
        Ok(self.transcribe_with_words(audio).await?.text)
    }

    async fn transcribe_with_words(
        &self,
        audio: Vec<f32>,
    ) -> Result<crate::gigaam_onnx::TranscriptionResult> {
        let mut model = self.model.lock().await;
        let model = model
            .as_mut()
            .ok_or_else(|| anyhow!("No GigaAM model loaded"))?;
        match model {
            LoadedModel::V3(model) => model.transcribe(&audio, &TranscribeOptions::default()),
            LoadedModel::Dev(model) => model.transcribe(&audio),
        }
        .map_err(|error| anyhow!("GigaAM transcription failed: {error}"))
    }

    async fn download_model<F>(&self, model_name: &str, progress: F) -> Result<()>
    where
        F: Fn(DownloadProgress) + Send + Sync + 'static,
    {
        let variant = GigaAmVariant::parse(model_name)?;
        let downloading = self.download_flag(variant);
        if downloading
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(anyhow!("GigaAM model download is already in progress"));
        }

        let result = match variant {
            GigaAmVariant::V3 => self.download_model_inner(progress).await,
            GigaAmVariant::Dev => self.download_dev_model(progress).await,
        };
        downloading.store(false, Ordering::Release);
        result
    }

    async fn download_dev_model<F>(&self, progress: F) -> Result<()>
    where
        F: Fn(DownloadProgress) + Send + Sync + 'static,
    {
        use crate::audio::tts::install::{download, unpack_runtime};

        let archive = transcribe_cpp::RUNTIME
            .ok_or_else(|| anyhow!("GigaAM v4 Dev is not available on this platform"))?;
        let file = dev_model_file(&self.models_dir);
        let directory = self.models_dir.join(DEV_MODEL_DIR);
        fs::create_dir_all(&directory).await?;
        let runtime_missing = !runtime_installed(&self.models_dir);
        let model_missing =
            !std::fs::metadata(&file).is_ok_and(|metadata| metadata.len() == DEV_MODEL_BYTES);
        let runtime_bytes = if runtime_missing { archive.size } else { 0 };
        let total = runtime_bytes + if model_missing { DEV_MODEL_BYTES } else { 0 };
        let started = Instant::now();
        let report = |downloaded: u64| {
            let speed =
                downloaded as f64 / started.elapsed().as_secs_f64().max(0.001) / 1_048_576.0;
            progress(DownloadProgress::new(downloaded, total, speed));
        };
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(3600))
            .build()?;

        if runtime_missing {
            let packed = self.models_dir.join(format!(".{}", archive.name));
            download(
                &client,
                &transcribe_cpp::runtime_url(&archive),
                &packed,
                archive.size,
                Some(archive.sha256),
                &mut |bytes| report(bytes),
            )
            .await?;
            let target = runtime_dir(&self.models_dir);
            tokio::task::spawn_blocking(move || {
                let result = unpack_runtime(
                    &packed,
                    archive.name,
                    &target,
                    transcribe_cpp::library_name(),
                    transcribe_cpp::keep_runtime_file,
                );
                let _ = std::fs::remove_file(&packed);
                result
            })
            .await??;
        }
        if model_missing {
            download(
                &client,
                DEV_MODEL_URL,
                &file,
                DEV_MODEL_BYTES,
                Some(DEV_MODEL_SHA256),
                &mut |bytes| report(runtime_bytes + bytes),
            )
            .await?;
        }
        progress(DownloadProgress::new(total, total, 0.0));
        Ok(())
    }

    async fn download_model_inner<F>(&self, progress: F) -> Result<()>
    where
        F: Fn(DownloadProgress) + Send + Sync + 'static,
    {
        fs::create_dir_all(&self.models_dir).await?;
        let download_path = self.models_dir.join(format!(".{MODEL_DIR}.downloading"));
        let final_path = self.model_path();
        if download_path.exists() {
            fs::remove_dir_all(&download_path).await?;
        }
        fs::create_dir_all(&download_path).await?;

        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(600))
            .build()?;
        let response = client.get(MODEL_URL).send().await?.error_for_status()?;
        let total = response
            .content_length()
            .unwrap_or(MODEL_SIZE_MB as u64 * 1024 * 1024);
        let mut stream = response.bytes_stream();
        let model_path = download_path.join("model.int8.onnx");
        let mut file = fs::File::create(&model_path).await?;
        let mut hasher = Sha256::new();
        let mut downloaded = 0u64;
        let started = Instant::now();

        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            file.write_all(&chunk).await?;
            hasher.update(&chunk);
            downloaded += chunk.len() as u64;
            let speed =
                downloaded as f64 / started.elapsed().as_secs_f64().max(0.001) / 1_048_576.0;
            progress(DownloadProgress::new(downloaded, total, speed));
        }
        file.flush().await?;
        drop(file);

        let actual_hash = format!("{:x}", hasher.finalize());
        if actual_hash != MODEL_SHA256 {
            let _ = fs::remove_dir_all(&download_path).await;
            return Err(anyhow!("GigaAM model checksum mismatch"));
        }

        let vocab = client
            .get(VOCAB_URL)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        if format!("{:x}", Sha256::digest(&vocab)) != VOCAB_SHA256 {
            let _ = fs::remove_dir_all(&download_path).await;
            return Err(anyhow!("GigaAM vocabulary checksum mismatch"));
        }
        fs::write(download_path.join("vocab.txt"), vocab).await?;
        Self::validate_model(&download_path)?;
        if final_path.exists() {
            fs::remove_dir_all(&final_path).await?;
        }
        fs::rename(&download_path, &final_path).await?;
        progress(DownloadProgress::new(total, total, 0.0));
        Ok(())
    }

    pub async fn delete_model(&self, model_name: &str) -> Result<()> {
        let variant = GigaAmVariant::parse(model_name)?;
        {
            let mut model = self.model.lock().await;
            if model.as_ref().is_some_and(|loaded| loaded.variant() == variant) {
                model.take();
            }
        }
        let path = match variant {
            GigaAmVariant::V3 => self.model_path(),
            GigaAmVariant::Dev => self.models_dir.join(DEV_MODEL_DIR),
        };
        if path.exists() {
            fs::remove_dir_all(path).await?;
        }
        Ok(())
    }
}

#[async_trait]
impl TranscriptionProvider for GigaAmEngine {
    async fn transcribe(
        &self,
        audio: Vec<f32>,
        _language: Option<String>,
    ) -> std::result::Result<TranscriptResult, TranscriptionError> {
        self.transcribe_with_words(audio)
            .await
            .map(|result| TranscriptResult {
                text: result.text,
                confidence: None,
                is_partial: false,
                words: result.words,
            })
            .map_err(|error| TranscriptionError::EngineFailed(error.to_string()))
    }

    async fn is_model_loaded(&self) -> bool {
        self.is_model_loaded().await
    }

    async fn get_current_model(&self) -> Option<String> {
        self.model
            .lock()
            .await
            .as_ref()
            .map(|loaded| loaded.variant().name().to_string())
    }

    fn provider_name(&self) -> &'static str {
        "GigaAM"
    }
}

fn directory_size(path: &Path) -> u64 {
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                directory_size(&path)
            } else {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}

pub fn set_models_directory<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(path) = crate::paths::app_data_dir(&app) {
        *MODELS_DIR.lock().unwrap() = Some(path.join("models"));
    }
}

#[command]
pub async fn gigaam_init() -> Result<(), String> {
    let mut engine = GIGAAM_ENGINE.lock().unwrap();
    if engine.is_none() {
        let models_dir = MODELS_DIR
            .lock()
            .unwrap()
            .clone()
            .ok_or("GigaAM models directory is not initialized")?;
        *engine = Some(Arc::new(
            GigaAmEngine::new(models_dir).map_err(|e| e.to_string())?,
        ));
    }
    Ok(())
}

fn engine() -> Result<Arc<GigaAmEngine>, String> {
    GIGAAM_ENGINE
        .lock()
        .unwrap()
        .as_ref()
        .cloned()
        .ok_or_else(|| "GigaAM engine is not initialized".to_string())
}

#[command]
pub async fn gigaam_get_available_models() -> Result<Vec<ModelInfo>, String> {
    Ok(engine()?.discover_models())
}

#[command]
pub async fn gigaam_has_available_models() -> Result<bool, String> {
    Ok(engine()?
        .discover_models()
        .iter()
        .any(|model| matches!(model.status, ModelStatus::Available)))
}

#[command]
pub async fn gigaam_load_model(model_name: String) -> Result<(), String> {
    crate::audio::transcription::change_model_from_settings(async {
        engine()?
            .load_model(&model_name)
            .await
            .map_err(|e| e.to_string())
    })
    .await
}

/// Explicit unload, for the Settings "test which provider this actually
/// uses" button (`GigaAMModelManager.tsx`): load, read the now-live status,
/// unload again - so trying it doesn't leave the model sitting in memory
/// afterward, matching the unload after a recording stops. Returns whether a model was actually loaded to unload.
#[command]
pub async fn gigaam_unload_model() -> Result<bool, String> {
    crate::audio::transcription::change_model_from_settings(async {
        Ok(engine()?.unload_model().await)
    })
    .await
}

#[derive(Clone, serde::Serialize)]
pub struct ProviderAssignmentStatus {
    pub provider: String,
    pub node_count: usize,
}

/// Reports the provider assignment produced by ONNX Runtime after it partitions
/// the GigaAM graph. Unlike provider registration, this detects partial and full
/// CPU fallback. The last assignment is retained after the model is unloaded.
#[derive(serde::Serialize)]
pub struct ActiveProviderStatus {
    pub model: Option<String>,
    pub label: Option<String>,
    pub fallback_reason: Option<String>,
    pub provider_assignments: Vec<ProviderAssignmentStatus>,
    pub is_live: bool,
}

#[command]
pub async fn gigaam_get_active_provider() -> Result<ActiveProviderStatus, String> {
    let (model, label, fallback_reason, provider_assignments, is_live) =
        match engine()?.active_provider_status().await {
            Some((variant, provider, is_live)) => (
                Some(variant.name().to_string()),
                Some(provider.label().to_string()),
                provider.reason().map(str::to_string),
                provider
                    .assignments()
                    .iter()
                    .map(|item| ProviderAssignmentStatus {
                        provider: item.provider.clone(),
                        node_count: item.node_count,
                    })
                    .collect(),
                is_live,
            ),
            None => (None, None, None, Vec::new(), false),
        };
    Ok(ActiveProviderStatus {
        model,
        label,
        fallback_reason,
        provider_assignments,
        is_live,
    })
}

pub async fn gigaam_validate_model_ready_with_config<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<String, String> {
    let configured = crate::api::api::api_get_transcript_config(app.clone(), app.state(), None)
        .await
        .map_err(|e| e.to_string())?
        .filter(|config| config.provider == "gigaam" && !config.model.is_empty())
        .map(|config| config.model)
        .unwrap_or_else(|| MODEL_NAME.to_string());
    let engine = engine()?;
    engine
        .load_model(&configured)
        .await
        .map_err(|e| e.to_string())?;
    Ok(configured)
}

#[command]
pub async fn gigaam_download_model<R: Runtime>(
    app: AppHandle<R>,
    model_name: String,
) -> Result<(), String> {
    let engine = engine()?;
    let progress_app = app.clone();
    let progress_model = model_name.clone();
    let result = engine
        .download_model(&model_name, move |progress| {
            let _ = progress_app.emit(
                "gigaam-model-download-progress",
                serde_json::json!({
                    "modelName": progress_model,
                    "progress": progress.percent,
                    "downloaded_mb": progress.downloaded_mb,
                    "total_mb": progress.total_mb,
                    "speed_mbps": progress.speed_mbps,
                    "status": if progress.percent == 100 { "completed" } else { "downloading" }
                }),
            );
        })
        .await;

    match result {
        Ok(()) => {
            let _ = app.emit(
                "gigaam-model-download-complete",
                serde_json::json!({ "modelName": model_name }),
            );
            crate::tray::update_tray_menu(&app);
            Ok(())
        }
        Err(error) => {
            let _ = app.emit(
                "gigaam-model-download-error",
                serde_json::json!({ "modelName": model_name, "error": error.to_string() }),
            );
            Err(error.to_string())
        }
    }
}

#[command]
pub async fn gigaam_delete_model(model_name: String) -> Result<(), String> {
    engine()?
        .delete_model(&model_name)
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_both_models_and_wants_the_runtime_for_dev() {
        let dir = tempfile::tempdir().unwrap();
        let engine = GigaAmEngine::new(dir.path().to_path_buf()).unwrap();
        let gigaam = dir.path().join("gigaam");
        let dev = |engine: &GigaAmEngine| {
            engine
                .discover_models()
                .into_iter()
                .find(|model| model.name == DEV_MODEL_NAME)
                .map(|model| model.status)
        };
        assert_eq!(engine.discover_models()[0].name, MODEL_NAME);
        if transcribe_cpp::RUNTIME.is_none() {
            assert!(dev(&engine).is_none());
            return;
        }
        assert!(matches!(dev(&engine), Some(ModelStatus::Missing)));

        std::fs::create_dir_all(gigaam.join(DEV_MODEL_DIR)).unwrap();
        let file = std::fs::File::create(dev_model_file(&gigaam)).unwrap();
        file.set_len(10).unwrap();
        assert!(matches!(dev(&engine), Some(ModelStatus::Corrupted { .. })));
        file.set_len(DEV_MODEL_BYTES).unwrap();
        assert!(matches!(dev(&engine), Some(ModelStatus::Missing)));

        std::fs::create_dir_all(runtime_dir(&gigaam)).unwrap();
        std::fs::write(runtime_dir(&gigaam).join(transcribe_cpp::library_name()), []).unwrap();
        assert!(matches!(dev(&engine), Some(ModelStatus::Available)));
    }

    #[test]
    fn validates_required_gigaam_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("model.int8.onnx"), []).unwrap();
        assert!(GigaAmEngine::validate_model(dir.path()).is_err());
        std::fs::write(dir.path().join("vocab.txt"), []).unwrap();
        assert!(GigaAmEngine::validate_model(dir.path()).is_ok());
    }
}
