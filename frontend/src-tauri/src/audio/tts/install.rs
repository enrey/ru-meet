//! Installs what reading aloud needs: the llama.cpp runtime with `llama-tts`,
//! a Qwen3-TTS checkpoint and the reference voice it clones.
//!
//! Everything is pinned: the runtime to one llama.cpp release with its
//! SHA-256, the checkpoint to one Hugging Face revision with its file sizes.
//! Files land in a temporary name first, so an interrupted download never
//! looks installed.

use super::commands::{default_voice_path, higgs_runtime_root, models_root, runtime_root};
use super::qwen::Variant;
use anyhow::{anyhow, bail, Result};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Runtime};
use tokio::io::AsyncWriteExt;

/// The release the app was validated against (see `qwen.rs` for why the
/// released binaries rather than our bindings).
const LLAMA_RELEASE: &str = "b11120";

struct RuntimeArchive {
    name: &'static str,
    size: u64,
    sha256: &'static str,
}

#[cfg(target_os = "windows")]
const RUNTIME: Option<RuntimeArchive> = Some(RuntimeArchive {
    name: "llama-b11120-bin-win-vulkan-x64.zip",
    size: 31_971_307,
    sha256: "626d6cf928f5e98ebcaf550231a0f86c83e7a364ebabbc6674e707f64f795515",
});
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const RUNTIME: Option<RuntimeArchive> = Some(RuntimeArchive {
    name: "llama-b11120-bin-macos-arm64.tar.gz",
    size: 11_205_150,
    sha256: "f34a2df471a1a6cb4fafd5dacd5f63a54fdc43971235df4d05634ec760eff106",
});
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const RUNTIME: Option<RuntimeArchive> = Some(RuntimeArchive {
    name: "llama-b11120-bin-macos-x64.tar.gz",
    size: 11_235_287,
    sha256: "538689fdbb2695a416f4c57baaaa4cf0368774ea22f7180c2ef0e5e1f3eccdfd",
});
#[cfg(not(any(
    target_os = "windows",
    all(target_os = "macos", any(target_arch = "aarch64", target_arch = "x86_64"))
)))]
const RUNTIME: Option<RuntimeArchive> = None;

/// audio.cpp, whose server speaks Higgs (ADR 0012): the official release.
const AUDIOCPP_RELEASE: &str = "v0.9.6";

#[cfg(target_os = "windows")]
const AUDIOCPP: Option<RuntimeArchive> = Some(RuntimeArchive {
    name: "audio-v0.9.6-bin-windows-x64-vulkan.zip",
    size: 87_148_788,
    sha256: "94c6e1df6d98176eb5f0e3ad6c16e419f548bce3c65ccd8da97abf4c3966a7aa",
});
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const AUDIOCPP: Option<RuntimeArchive> = Some(RuntimeArchive {
    name: "audio-v0.9.6-bin-macos-arm64-metal.tar.gz",
    size: 40_423_741,
    sha256: "11848bf10d1142f18ec852051ff8dcd90c12b65b95e6f902b487bae565e3dfe0",
});
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const AUDIOCPP: Option<RuntimeArchive> = Some(RuntimeArchive {
    name: "audio-v0.9.6-bin-macos-x64-metal.tar.gz",
    size: 43_083_262,
    sha256: "a3e082a554a0e2752aabb610dcd30971a4bd1145d5db1e6e41b9f03e26f58c82",
});
#[cfg(not(any(
    target_os = "windows",
    all(target_os = "macos", any(target_arch = "aarch64", target_arch = "x86_64"))
)))]
const AUDIOCPP: Option<RuntimeArchive> = None;

/// Which runtime a variant speaks with: where it comes from, where it goes
/// and what of the archive it keeps.
struct RuntimeKind {
    archive: &'static RuntimeArchive,
    url: String,
    directory: PathBuf,
    executable: &'static str,
    /// An archive entry (its whole path, its file name) → where it goes
    /// inside the runtime folder, when kept.
    keep: fn(&str, &str) -> Option<PathBuf>,
}

/// llama.cpp: `llama-tts` and the libraries beside it, flattened.
fn keep_llama(_path: &str, file: &str) -> Option<PathBuf> {
    (file == super::qwen::executable_name() || file.ends_with(".dll") || file.ends_with(".dylib"))
        .then(|| PathBuf::from(file))
}

/// audio.cpp: the server, its libraries, the model specs it reads and the licence.
fn keep_audiocpp(path: &str, file: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    if let Some(index) = parts.iter().position(|part| *part == "model_specs") {
        return (file.ends_with(".json") && index + 2 == parts.len())
            .then(|| Path::new("model_specs").join(file));
    }
    // Only what sits at the archive's top (or in its one top folder): not tools/.
    if parts.len() > 2 || (parts.len() == 2 && parts[0] == "tools") {
        return None;
    }
    (file == super::higgs::executable_name()
        || file == "LICENSE"
        || file.ends_with(".dll")
        || file.ends_with(".dylib")
        || file.ends_with(".metal"))
        .then(|| PathBuf::from(file))
}

/// Higgs Audio v3 4B in Q8_0 as audio.cpp publishes it: one self-contained file.
const HIGGS_MODEL: ModelFile = ModelFile {
    repo: "audio-cpp/audio.cpp-gguf",
    revision: "260c7cdefe0c7508190235869deae079782dd5e4",
    local: "model.gguf",
    remote: "Higgs-Audio-v3-TTS-4B-GGUF/higgs-audio-v3-tts-4b-q8_0.gguf",
    size: 5_095_359_136,
    sha256: Some("cfa5cc01adcd199dfcf1baf0f610aa474cda83418fd1802aa6defa82d956a0e4"),
};

struct ModelFile {
    repo: &'static str,
    revision: &'static str,
    /// Name inside the variant directory, as `qwen.rs` expects it.
    local: &'static str,
    remote: &'static str,
    size: u64,
    sha256: Option<&'static str>,
}

const BASE_REPO: &str = "ggml-org/Qwen3-TTS-12Hz-1.7B-Base-GGUF";
const BASE_REVISION: &str = "ca27d74bc954b73dadab5b71ca265d87fc861a7c";
const BASE_CODEC: ModelFile = ModelFile {
    repo: BASE_REPO,
    revision: BASE_REVISION,
    local: "mmproj.gguf",
    remote: "mmproj-Qwen3-TTS-12Hz-1.7B-Base-Q8_0.gguf",
    size: 446_422_912,
    sha256: None,
};
const RU_STRESS_REVISION: &str = "2b715d40ea8d655fc3392802e0d0e4c6fdc0793c";

fn checkpoint(variant: Variant) -> Option<Vec<ModelFile>> {
    match variant {
        Variant::Higgs => Some(vec![HIGGS_MODEL]),
        Variant::Large => Some(vec![
            ModelFile {
                repo: BASE_REPO,
                revision: BASE_REVISION,
                local: "model.gguf",
                remote: "Qwen3-TTS-12Hz-1.7B-Base-Q4_K_M.gguf",
                size: 1_035_965_280,
                sha256: None,
            },
            BASE_CODEC,
        ]),
        Variant::RuStress => Some(vec![
            ModelFile {
                repo: "enrey/Qwen3-TTS-12Hz-1.7B-RU-Stress-CF-GGUF",
                revision: RU_STRESS_REVISION,
                local: "model.gguf",
                remote: "Qwen3-TTS-12Hz-1.7B-RU-Stress-CF-Q4_K_M.gguf",
                size: 1_035_965_344,
                sha256: Some("2038e3ff01b6012a34c893b3a06b3edbb63b2628802cfa9ac152d5a5f1492e8f"),
            },
            BASE_CODEC,
        ]),
        Variant::Small => None,
    }
}

pub(super) fn is_downloadable(variant: Variant) -> bool {
    let runtime = if variant == Variant::Higgs { AUDIOCPP.is_some() } else { RUNTIME.is_some() };
    runtime && checkpoint(variant).is_some()
}

fn runtime_kind<R: Runtime>(app: &AppHandle<R>, variant: Variant) -> Result<RuntimeKind> {
    let unavailable = || anyhow!("Reading aloud is not available on this platform");
    Ok(if variant == Variant::Higgs {
        let archive = AUDIOCPP.as_ref().ok_or_else(unavailable)?;
        RuntimeKind {
            archive,
            url: format!(
                "https://github.com/0xShug0/audio.cpp/releases/download/{AUDIOCPP_RELEASE}/{}",
                archive.name
            ),
            directory: higgs_runtime_root(app)?,
            executable: super::higgs::executable_name(),
            keep: keep_audiocpp,
        }
    } else {
        let archive = RUNTIME.as_ref().ok_or_else(unavailable)?;
        RuntimeKind {
            archive,
            url: format!(
                "https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_RELEASE}/{}",
                archive.name
            ),
            directory: runtime_root(app)?,
            executable: super::qwen::executable_name(),
            keep: keep_llama,
        }
    })
}

/// The reference recording the Base checkpoints clone.
const DEFAULT_VOICE: &[u8] = include_bytes!("../../../assets/tts-default-voice.wav");

static DOWNLOADING: AtomicBool = AtomicBool::new(false);

struct Busy;

impl Drop for Busy {
    fn drop(&mut self) {
        DOWNLOADING.store(false, Ordering::SeqCst);
    }
}

/// Byte progress across every file of one install.
struct Progress<'a, R: Runtime> {
    app: &'a AppHandle<R>,
    model: &'static str,
    total: u64,
    done: u64,
}

impl<R: Runtime> Progress<'_, R> {
    fn emit(&self, current: u64, message: &str) {
        let percent = ((self.done + current) * 100 / self.total.max(1)).min(99);
        let _ = self.app.emit(
            "tts-download-progress",
            serde_json::json!({ "model": self.model, "progress": percent, "message": message }),
        );
    }
}

/// Install the runtime, the voice and `variant`'s checkpoint, skipping what
/// is already on disk.
pub(super) async fn install<R: Runtime>(app: &AppHandle<R>, variant: Variant) -> Result<()> {
    if DOWNLOADING.swap(true, Ordering::SeqCst) {
        bail!("The speech model is already downloading");
    }
    let _busy = Busy;
    let runtime = runtime_kind(app, variant)?;
    let files = checkpoint(variant)
        .ok_or_else(|| anyhow!("{} cannot be downloaded; install it by hand", variant.label()))?;

    let model_dir = models_root(app)?.join(variant.id());
    let runtime_missing = !runtime.directory.join(runtime.executable).is_file();
    let missing: Vec<&ModelFile> = files
        .iter()
        .filter(|file| !has_size(&model_dir.join(file.local), file.size))
        .collect();
    let mut progress = Progress {
        app,
        model: variant.id(),
        total: missing.iter().map(|file| file.size).sum::<u64>()
            + if runtime_missing { runtime.archive.size } else { 0 },
        done: 0,
    };
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(3600))
        .build()?;

    if runtime_missing {
        install_runtime(&client, &runtime, &mut progress).await?;
    }
    tokio::fs::create_dir_all(&model_dir).await?;
    for file in missing {
        let url = format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            file.repo, file.revision, file.remote
        );
        let message = format!("Downloading the speech model… ({})", file.remote);
        download(
            &client,
            &url,
            &model_dir.join(file.local),
            file.size,
            file.sha256,
            &mut |bytes| progress.emit(bytes, &message),
        )
        .await?;
        progress.done += file.size;
    }

    let voice = default_voice_path(app)?;
    if !voice.is_file() {
        if let Some(parent) = voice.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&voice, DEFAULT_VOICE).await?;
    }
    let _ = app.emit(
        "tts-download-progress",
        serde_json::json!({ "model": variant.id(), "progress": 100, "message": "The speech model is ready" }),
    );
    Ok(())
}

fn has_size(path: &Path, size: u64) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() == size)
}

async fn install_runtime<R: Runtime>(
    client: &reqwest::Client,
    runtime: &RuntimeKind,
    progress: &mut Progress<'_, R>,
) -> Result<()> {
    let parent = runtime
        .directory
        .parent()
        .ok_or_else(|| anyhow!("The speech runtime directory has no parent"))?;
    tokio::fs::create_dir_all(parent).await?;
    let archive = parent.join(format!(".{}", runtime.archive.name));
    let (size, sha256) = (runtime.archive.size, runtime.archive.sha256);
    download(client, &runtime.url, &archive, size, Some(sha256), &mut |bytes| {
        progress.emit(bytes, "Downloading the speech runtime…")
    })
    .await?;
    progress.done += size;

    let target = runtime.directory.clone();
    let (name, executable, keep) = (runtime.archive.name, runtime.executable, runtime.keep);
    tokio::task::spawn_blocking(move || {
        let result = unpack_runtime(&archive, name, &target, executable, keep);
        let _ = std::fs::remove_file(&archive);
        result
    })
    .await?
}

/// Unpack into a staging directory next to `runtime_dir` and swap it in
/// only once `executable` is there.
fn unpack_runtime(
    archive: &Path,
    name: &str,
    runtime_dir: &Path,
    executable: &str,
    keep: fn(&str, &str) -> Option<PathBuf>,
) -> Result<()> {
    let folder = runtime_dir
        .file_name()
        .map_or_else(|| "tts-runtime".to_string(), |name| name.to_string_lossy().into_owned());
    let staging = runtime_dir.with_file_name(format!(".{folder}.partial"));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;
    extract(archive, name, &staging, keep)?;
    if !staging.join(executable).is_file() {
        bail!("The speech runtime archive has no {executable}");
    }
    let _ = std::fs::remove_dir_all(runtime_dir);
    std::fs::rename(&staging, runtime_dir)?;
    Ok(())
}

/// Keep what `keep` names, at the place it names inside `destination`.
fn extract(
    archive: &Path,
    name: &str,
    destination: &Path,
    keep: fn(&str, &str) -> Option<PathBuf>,
) -> Result<()> {
    let place = |relative: PathBuf| -> Result<PathBuf> {
        let path = destination.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Ok(path)
    };
    let names = |path: &Path| {
        let whole = path.to_string_lossy().replace('\\', "/");
        let file = path.file_name().map(|name| name.to_string_lossy().into_owned());
        file.map(|file| (whole, file))
    };
    if name.ends_with(".zip") {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?)?;
        for index in 0..zip.len() {
            let mut entry = zip.by_index(index)?;
            let Some((whole, file)) = entry.enclosed_name().as_deref().and_then(names) else {
                continue;
            };
            if let Some(relative) = entry.is_file().then(|| keep(&whole, &file)).flatten() {
                let mut output = std::fs::File::create(place(relative)?)?;
                std::io::copy(&mut entry, &mut output)?;
            }
        }
    } else {
        let gzip = flate2::read::GzDecoder::new(std::fs::File::open(archive)?);
        let mut tar = tar::Archive::new(gzip);
        for entry in tar.entries()? {
            let mut entry = entry?;
            let Some((whole, file)) = names(&entry.path()?) else {
                continue;
            };
            // Symlinks too: the dylibs are linked by their versioned names.
            if let Some(relative) = keep(&whole, &file) {
                entry.unpack(place(relative)?)?;
            }
        }
    }
    Ok(())
}

/// Stream `url` into `destination`, checking the size and, when given, the
/// SHA-256 before the file takes its real name.
pub(super) async fn download(
    client: &reqwest::Client,
    url: &str,
    destination: &Path,
    expected: u64,
    sha256: Option<&str>,
    on_bytes: &mut (dyn FnMut(u64) + Send),
) -> Result<()> {
    let partial: PathBuf = destination.with_extension("downloading");
    let _ = tokio::fs::remove_file(&partial).await;
    let response = client.get(url).send().await?.error_for_status()?;
    let mut stream = response.bytes_stream();
    let mut output = tokio::fs::File::create(&partial).await?;
    let mut hasher = Sha256::new();
    let mut received = 0_u64;
    let mut reported = 0_u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        output.write_all(&chunk).await?;
        hasher.update(&chunk);
        received += chunk.len() as u64;
        if received - reported >= 4 << 20 {
            reported = received;
            on_bytes(received.min(expected));
        }
    }
    output.flush().await?;
    drop(output);

    let digest = format!("{:x}", hasher.finalize());
    let problem = if received != expected {
        Some(format!("received {received} bytes, expected {expected}"))
    } else if sha256.is_some_and(|sha256| sha256 != digest) {
        Some("the checksum does not match".to_string())
    } else {
        None
    };
    if let Some(problem) = problem {
        let _ = tokio::fs::remove_file(&partial).await;
        bail!("Download of {url} failed: {problem}");
    }
    tokio::fs::rename(&partial, destination).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_voice_is_a_wav_file() {
        assert_eq!(&DEFAULT_VOICE[..4], b"RIFF");
        assert_eq!(&DEFAULT_VOICE[8..12], b"WAVE");
    }


    #[test]
    fn keeps_the_server_its_libraries_and_model_specs_from_audiocpp() {
        let server = super::super::higgs::executable_name();
        assert_eq!(keep_audiocpp(server, server), Some(PathBuf::from(server)));
        assert_eq!(keep_audiocpp("vcruntime140.dll", "vcruntime140.dll"), Some(PathBuf::from("vcruntime140.dll")));
        assert_eq!(
            keep_audiocpp("model_specs/higgs_audio_tts.json", "higgs_audio_tts.json"),
            Some(Path::new("model_specs").join("higgs_audio_tts.json"))
        );
        assert_eq!(keep_audiocpp("tools/model_manager_v2.py", "model_manager_v2.py"), None);
        assert_eq!(keep_audiocpp("tools/cmake/x.dll", "x.dll"), None);
        assert_eq!(keep_audiocpp("audiocpp_cli.exe", "audiocpp_cli.exe"), None);
    }

    /// Checks and unpacks the audio.cpp archive fetched separately: set
    /// `AUDIOCPP_ARCHIVE` to its path and run with `--ignored`.
    #[test]
    #[ignore]
    fn the_audiocpp_archive_matches_the_pin_and_unpacks() {
        let runtime = AUDIOCPP.as_ref().expect("no audio.cpp for this platform");
        let archive = std::path::PathBuf::from(std::env::var("AUDIOCPP_ARCHIVE").unwrap());
        let bytes = std::fs::read(&archive).unwrap();
        assert_eq!(bytes.len() as u64, runtime.size);
        assert_eq!(format!("{:x}", Sha256::digest(&bytes)), runtime.sha256);
        let root = tempfile::tempdir().unwrap();
        let runtime_dir = root.path().join("tts-audiocpp");
        let server = super::super::higgs::executable_name();
        unpack_runtime(&archive, runtime.name, &runtime_dir, server, keep_audiocpp).unwrap();
        assert!(runtime_dir.join("model_specs").join("higgs_audio_tts.json").is_file());
        let output = std::process::Command::new(runtime_dir.join(server)).arg("--version").output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        assert!(text.contains("0.9.6"), "unexpected audiocpp_server --version output: {text}");
    }

    /// Checks and unpacks a runtime archive fetched separately: set
    /// `TTS_RUNTIME_ARCHIVE` to its path and run with `--ignored`.
    #[test]
    #[ignore]
    fn a_fetched_runtime_archive_matches_the_pin_and_unpacks() {
        let runtime = RUNTIME.as_ref().expect("no runtime for this platform");
        let archive = std::path::PathBuf::from(std::env::var("TTS_RUNTIME_ARCHIVE").unwrap());
        let bytes = std::fs::read(&archive).unwrap();
        assert_eq!(bytes.len() as u64, runtime.size);
        assert_eq!(format!("{:x}", Sha256::digest(&bytes)), runtime.sha256);
        let root = tempfile::tempdir().unwrap();
        let runtime_dir = root.path().join("tts-runtime");
        unpack_runtime(&archive, runtime.name, &runtime_dir, super::super::qwen::executable_name(), keep_llama).unwrap();
        let executable = runtime_dir.join(super::super::qwen::executable_name());
        let output = std::process::Command::new(&executable).arg("--version").output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        assert!(text.contains("11120"), "unexpected llama-tts --version output: {text}");
    }
}
