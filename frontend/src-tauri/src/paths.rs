//! Data root and default folder names of the app.

use once_cell::sync::Lazy;
use std::path::PathBuf;
use std::sync::OnceLock;
use tauri::{AppHandle, Manager, Runtime};

/// The Tauri identifier; the data folder is named after it (ADR 0026).
pub const IDENTIFIER: &str = "io.github.enrey.rumeet";

/// A separate data root for development profiles, set by `RU_MEET_DEV_DATA_DIR`.
static DATA_DIR: Lazy<Option<PathBuf>> = Lazy::new(|| {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("RU_MEET_DEV_DATA_DIR") {
        let path = PathBuf::from(path);
        assert!(path.is_absolute(), "RU_MEET_DEV_DATA_DIR must be absolute");
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("Cannot create {}: {error}", path.display()));
        return Some(path);
    }
    None
});

/// Per-user folders that held models and templates apart from the data
/// folder, before and after the Ru-Meet rename. Their contents are merged
/// into the data folder once (ADR 0026).
pub const LEGACY_PRODUCT_DIRS: [&str; 2] = ["Meetily", "Ru-Meet"];
const RECORDINGS_DIR: &str = "ru-meet-recordings";
const LEGACY_RECORDINGS_DIR: &str = "meetily-recordings";

/// Default recordings folder inside `base`: `meetily-recordings` when an
/// install from before the rename already records there.
pub fn recordings_dir(base: PathBuf) -> PathBuf {
    let legacy = base.join(LEGACY_RECORDINGS_DIR);
    if legacy.exists() {
        legacy
    } else {
        base.join(RECORDINGS_DIR)
    }
}

/// The data folder of the old identifier, used for a run whose move to the
/// new one failed (ADR 0026).
static LEGACY_ROOT: OnceLock<PathBuf> = OnceLock::new();

pub fn use_legacy_root(path: PathBuf) {
    let _ = LEGACY_ROOT.set(path);
}

pub fn data_root() -> Option<&'static PathBuf> {
    DATA_DIR.as_ref().or_else(|| LEGACY_ROOT.get())
}

pub fn app_data_dir<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<PathBuf> {
    match data_root() {
        Some(path) => Ok(path.clone()),
        None => app.path().app_data_dir(),
    }
}

/// The same folder as `app_data_dir`, for code without an `AppHandle`.
pub fn default_data_dir() -> Option<PathBuf> {
    data_root()
        .cloned()
        .or_else(|| Some(dirs::data_dir()?.join(IDENTIFIER)))
}

pub fn store_path(name: &str) -> PathBuf {
    match data_root() {
        Some(path) => path.join(name),
        None => PathBuf::from(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_pre_rename_recordings_folder_keeps_being_used() {
        let base = std::env::temp_dir().join(format!("ru-meet-dirs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        assert_eq!(recordings_dir(base.clone()), base.join("ru-meet-recordings"));
        std::fs::create_dir(base.join("meetily-recordings")).unwrap();
        assert_eq!(recordings_dir(base.clone()), base.join("meetily-recordings"));

        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn identifier_matches_tauri_config() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], IDENTIFIER);
    }
}
