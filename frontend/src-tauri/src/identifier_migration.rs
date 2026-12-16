//! One-time move of the app data left under the `com.meetily.ai` identifier
//! (ADR 0026).

use ru_meet_storage::repositories::data_root::{relocated, DataRootRepository};
use ru_meet_storage::SqlitePool;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const LEGACY_IDENTIFIER: &str = "com.meetily.ai";
const MARKER_FILE: &str = "identifier-migration.json";
const DATABASE_FILE: &str = "meeting_minutes.sqlite";
const ONBOARDING_FILE: &str = "onboarding-status.json";
const PERMISSIONS_STEP: u64 = 4;

/// What the move did, logged once logging is attached.
#[derive(Default)]
pub struct Report {
    pub notes: Vec<String>,
    pub failure: Option<String>,
}

/// Left in the new data folder until the paths kept in the database point
/// into it.
#[derive(Serialize, Deserialize)]
struct Marker {
    from: String,
    to: String,
    stores: bool,
}

/// Moves the data folders of `LEGACY_IDENTIFIER` to those of `identifier`.
/// Runs before any webview, store or database is opened. If the data folder
/// cannot be moved, the app keeps using the old one for this run.
pub fn run(identifier: &str) -> Report {
    let mut report = Report::default();
    if crate::paths::data_root().is_some() || identifier == LEGACY_IDENTIFIER {
        return report;
    }
    let Some(data) = dirs::data_dir() else {
        return report;
    };
    let from = data.join(LEGACY_IDENTIFIER);
    let to = data.join(identifier);

    let moved = move_folder(&from, &to, true, &mut report);
    match moved {
        Ok(true) => {
            let marker = Marker {
                from: from.to_string_lossy().into_owned(),
                to: to.to_string_lossy().into_owned(),
                stores: false,
            };
            if let Err(error) = write_marker(&to, &marker) {
                report.notes.push(format!("Could not write {MARKER_FILE}: {error}"));
            }
        }
        Ok(false) => {}
        Err(error) => {
            report.failure = Some(format!(
                "Не удалось перенести данные из {} в {}: {error}. В этом запуске используется старая папка, перенос повторится при следующем запуске.",
                from.display(),
                to.display()
            ));
            crate::paths::use_legacy_root(from);
            return report;
        }
    }

    if let Some(mut marker) = read_marker(&to).filter(|marker| !marker.stores) {
        let rewritten = rewrite_stores(&to, &marker.from, &marker.to);
        report.notes.push(format!("Rewrote paths in {rewritten} store files"));
        if cfg!(target_os = "macos") && reopen_permissions_step(&to) {
            report.notes.push("Onboarding reopens at the permissions step".into());
        }
        marker.stores = true;
        if let Err(error) = write_marker(&to, &marker) {
            report.notes.push(format!("Could not update {MARKER_FILE}: {error}"));
        }
    }

    for legacy in legacy_product_dirs() {
        merge_product_dir(&legacy, &to, &mut report);
    }

    if from.exists() {
        return report;
    }
    for (old, new) in webview_folders(identifier) {
        if old == from || new == to {
            continue;
        }
        if let Err(error) = move_folder(&old, &new, false, &mut report) {
            report.notes.push(format!(
                "Webview data stays in {}: {error}",
                old.display()
            ));
        }
    }
    report
}

/// Rewrites the paths kept in the database once the data folder has moved.
pub async fn finish_database(root: &Path, pool: &SqlitePool) {
    let Some(marker) = read_marker(root) else {
        return;
    };
    match DataRootRepository::relocate(pool, &marker.from, &marker.to).await {
        Ok(changed) => {
            log::info!("Rewrote {changed} database rows to the new data folder");
            if let Err(error) = fs::remove_file(root.join(MARKER_FILE)) {
                log::warn!("Could not remove {MARKER_FILE}: {error}");
            }
        }
        Err(error) => log::error!("Could not rewrite database paths to the new data folder: {error}"),
    }
}

/// Folders `Meetily`/`Ru-Meet` beside the data folder, where diarization
/// models and custom templates were kept before ADR 0026.
fn legacy_product_dirs() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for base in [dirs::data_local_dir(), dirs::data_dir()].into_iter().flatten() {
        for name in crate::paths::LEGACY_PRODUCT_DIRS {
            let path = base.join(name);
            if path.is_dir() && !found.iter().any(|known| same_dir(known, &path)) {
                found.push(path);
            }
        }
    }
    found
}

fn same_dir(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

/// Moves `models/` and `templates/` of a legacy product folder into the data
/// folder without replacing anything already there, then removes the legacy
/// folder if nothing else is left in it.
fn merge_product_dir(legacy: &Path, root: &Path, report: &mut Report) {
    for name in ["models", "templates"] {
        let source = legacy.join(name);
        if source.is_dir() {
            let started = Instant::now();
            let kept = merge_into(&source, &root.join(name));
            report.notes.push(format!(
                "Merged {} into {} in {:?}{}",
                source.display(),
                root.join(name).display(),
                started.elapsed(),
                if kept.is_empty() { String::new() } else { format!(", kept {} already present", kept.len()) }
            ));
            for path in kept {
                report.notes.push(format!("Left {} (already present in the data folder)", path.display()));
            }
        }
    }
    remove_empty_dirs(legacy);
    if legacy.exists() {
        report.notes.push(format!("{} still holds other files and is left", legacy.display()));
    }
}

/// Moves every entry of `from` into `to`, recursing into folders both have.
/// Returns the files left because `to` already has them.
fn merge_into(from: &Path, to: &Path) -> Vec<PathBuf> {
    if !to.exists() {
        if let Some(parent) = to.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::rename(from, to).is_ok() {
            return Vec::new();
        }
        if copy_tree(from, to).is_ok() && fs::remove_dir_all(from).is_ok() {
            return Vec::new();
        }
    }
    let mut kept = Vec::new();
    let Ok(entries) = fs::read_dir(from) else {
        return vec![from.to_path_buf()];
    };
    for entry in entries.flatten() {
        let source = entry.path();
        let target = to.join(entry.file_name());
        if source.is_dir() && target.is_dir() {
            kept.extend(merge_into(&source, &target));
        } else if target.exists() {
            kept.push(source);
        } else if source.is_dir() {
            kept.extend(merge_into(&source, &target));
        } else if fs::rename(&source, &target).is_err()
            && !(fs::copy(&source, &target).is_ok() && fs::remove_file(&source).is_ok())
        {
            kept.push(source);
        }
    }
    kept
}

fn remove_empty_dirs(path: &Path) {
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                remove_empty_dirs(&entry.path());
            }
        }
    }
    let _ = fs::remove_dir(path);
}

/// Webview storage (localStorage, IndexedDB) lives outside the data folder.
fn webview_folders(identifier: &str) -> Vec<(PathBuf, PathBuf)> {
    let mut folders = Vec::new();
    if cfg!(windows) {
        if let Some(local) = dirs::data_local_dir() {
            folders.push((local.join(LEGACY_IDENTIFIER), local.join(identifier)));
        }
    }
    if cfg!(target_os = "macos") {
        if let Some(home) = dirs::home_dir() {
            let webkit = home.join("Library").join("WebKit");
            folders.push((webkit.join(LEGACY_IDENTIFIER), webkit.join(identifier)));
        }
    }
    folders
}

/// Moves `from` to `to`. Returns whether anything moved. With `keep_database`,
/// a `to` that already holds a database wins and `from` stays as it is.
fn move_folder(from: &Path, to: &Path, keep_database: bool, report: &mut Report) -> Result<bool, String> {
    if !from.is_dir() {
        return Ok(false);
    }
    if to.exists() {
        if is_empty_dir(to) {
            fs::remove_dir(to).map_err(|error| format!("cannot remove empty {}: {error}", to.display()))?;
        } else if keep_database && to.join(DATABASE_FILE).exists() {
            report.notes.push(format!(
                "Both {} and {} hold data; keeping the new one, the old one is left for the user",
                from.display(),
                to.display()
            ));
            return Ok(false);
        } else {
            let aside = with_suffix(to, "before-migration");
            fs::rename(to, &aside).map_err(|error| format!("cannot move {} aside: {error}", to.display()))?;
            report.notes.push(format!("Moved the previous {} to {}", to.display(), aside.display()));
        }
    }

    let started = Instant::now();
    if rename_with_retries(from, to) {
        report.notes.push(format!(
            "Renamed {} to {} in {:?}",
            from.display(),
            to.display(),
            started.elapsed()
        ));
        return Ok(true);
    }

    let partial = with_suffix(to, "partial");
    if partial.exists() {
        fs::remove_dir_all(&partial).map_err(|error| format!("cannot remove {}: {error}", partial.display()))?;
    }
    if let Err(error) = copy_tree(from, &partial) {
        let _ = fs::remove_dir_all(&partial);
        return Err(error);
    }
    fs::rename(&partial, to).map_err(|error| format!("cannot rename {}: {error}", partial.display()))?;
    report.notes.push(format!(
        "Copied {} to {} in {:?}",
        from.display(),
        to.display(),
        started.elapsed()
    ));
    if let Err(error) = fs::remove_dir_all(from) {
        report.notes.push(format!("Could not remove {} after copying: {error}", from.display()));
    }
    Ok(true)
}

fn rename_with_retries(from: &Path, to: &Path) -> bool {
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(500));
        }
        if fs::rename(from, to).is_ok() {
            return true;
        }
    }
    false
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| format!("cannot create {}: {error}", to.display()))?;
    let entries = fs::read_dir(from).map_err(|error| format!("cannot read {}: {error}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("cannot read {}: {error}", from.display()))?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        let kind = entry.file_type().map_err(|error| format!("cannot stat {}: {error}", source.display()))?;
        if kind.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            let copied = fs::copy(&source, &target)
                .map_err(|error| format!("cannot copy {}: {error}", source.display()))?;
            let expected = entry
                .metadata()
                .map_err(|error| format!("cannot stat {}: {error}", source.display()))?
                .len();
            if copied != expected {
                return Err(format!("{} copied {copied} of {expected} bytes", source.display()));
            }
        }
    }
    Ok(())
}

fn is_empty_dir(path: &Path) -> bool {
    fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none())
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{suffix}"));
    path.with_file_name(name)
}

fn read_marker(root: &Path) -> Option<Marker> {
    serde_json::from_slice(&fs::read(root.join(MARKER_FILE)).ok()?).ok()
}

fn write_marker(root: &Path, marker: &Marker) -> std::io::Result<()> {
    fs::write(root.join(MARKER_FILE), serde_json::to_vec_pretty(marker)?)
}

/// Rewrites paths under `from` in the JSON stores at the top of `root`.
/// Returns how many files changed.
fn rewrite_stores(root: &Path, from: &str, to: &str) -> usize {
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut changed = 0;
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.extension().is_none_or(|extension| extension != "json") || path.ends_with(MARKER_FILE) {
            continue;
        }
        let Some(mut value) = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        else {
            continue;
        };
        if relocate_strings(&mut value, from, to) {
            if let Ok(bytes) = serde_json::to_vec_pretty(&value) {
                if fs::write(&path, bytes).is_ok() {
                    changed += 1;
                }
            }
        }
    }
    changed
}

fn relocate_strings(value: &mut serde_json::Value, from: &str, to: &str) -> bool {
    match value {
        serde_json::Value::String(text) => match relocated(text, from, to) {
            Some(moved) => {
                *text = moved;
                true
            }
            None => false,
        },
        serde_json::Value::Array(items) => items
            .iter_mut()
            .fold(false, |changed, item| relocate_strings(item, from, to) | changed),
        serde_json::Value::Object(map) => map
            .values_mut()
            .fold(false, |changed, item| relocate_strings(item, from, to) | changed),
        _ => false,
    }
}

/// macOS ties microphone and audio capture permissions to the bundle id, so
/// a finished onboarding is reopened at its permissions step.
fn reopen_permissions_step(root: &Path) -> bool {
    let path = root.join(ONBOARDING_FILE);
    let Some(mut value) = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    else {
        return false;
    };
    let Some(status) = value.get_mut("status").and_then(|status| status.as_object_mut()) else {
        return false;
    };
    if status.get("completed").and_then(|completed| completed.as_bool()) != Some(true) {
        return false;
    }
    status.insert("completed".into(), false.into());
    status.insert("current_step".into(), PERMISSIONS_STEP.into());
    serde_json::to_vec_pretty(&value)
        .ok()
        .is_some_and(|bytes| fs::write(&path, bytes).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ru-meet-identifier-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn folder_moves_whole_and_only_once() {
        let base = scratch("move");
        let from = base.join("old");
        let to = base.join("new");
        fs::create_dir_all(from.join("models").join("gigaam")).unwrap();
        fs::write(from.join("models").join("gigaam").join("model.onnx"), b"weights").unwrap();
        fs::write(from.join(DATABASE_FILE), b"db").unwrap();
        fs::create_dir_all(&to).unwrap();

        let mut report = Report::default();
        assert_eq!(move_folder(&from, &to, true, &mut report), Ok(true));
        assert!(!from.exists());
        assert_eq!(fs::read(to.join("models").join("gigaam").join("model.onnx")).unwrap(), b"weights");
        assert_eq!(move_folder(&from, &to, true, &mut report), Ok(false));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn existing_database_in_new_folder_is_kept() {
        let base = scratch("conflict");
        let from = base.join("old");
        let to = base.join("new");
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&to).unwrap();
        fs::write(from.join(DATABASE_FILE), b"old").unwrap();
        fs::write(to.join(DATABASE_FILE), b"new").unwrap();

        let mut report = Report::default();
        assert_eq!(move_folder(&from, &to, true, &mut report), Ok(false));
        assert_eq!(fs::read(to.join(DATABASE_FILE)).unwrap(), b"new");
        assert!(from.join(DATABASE_FILE).exists());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn leftovers_in_new_folder_are_set_aside() {
        let base = scratch("aside");
        let from = base.join("old");
        let to = base.join("new");
        fs::create_dir_all(from.join("EBWebView")).unwrap();
        fs::create_dir_all(to.join("logs")).unwrap();

        let mut report = Report::default();
        assert_eq!(move_folder(&from, &to, false, &mut report), Ok(true));
        assert!(to.join("EBWebView").is_dir());
        assert!(base.join("new.before-migration").join("logs").is_dir());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn legacy_product_folder_merges_into_data_folder() {
        let base = scratch("product");
        let legacy = base.join("Meetily");
        let root = base.join("data");
        fs::create_dir_all(legacy.join("models").join("diarization").join("speakrs")).unwrap();
        fs::write(legacy.join("models").join("diarization").join("resnet34_int8.onnx"), b"old").unwrap();
        fs::write(legacy.join("models").join("diarization").join("speakrs").join("seg.onnx"), b"seg").unwrap();
        fs::create_dir_all(legacy.join("templates")).unwrap();
        fs::write(legacy.join("templates").join("mine.json"), b"{}").unwrap();
        fs::create_dir_all(root.join("models").join("gigaam")).unwrap();
        fs::create_dir_all(root.join("models").join("diarization")).unwrap();
        fs::write(root.join("models").join("diarization").join("resnet34_int8.onnx"), b"new").unwrap();

        let mut report = Report::default();
        merge_product_dir(&legacy, &root, &mut report);

        let diarization = root.join("models").join("diarization");
        assert_eq!(fs::read(diarization.join("resnet34_int8.onnx")).unwrap(), b"new");
        assert_eq!(fs::read(diarization.join("speakrs").join("seg.onnx")).unwrap(), b"seg");
        assert!(root.join("models").join("gigaam").is_dir());
        assert!(root.join("templates").join("mine.json").is_file());
        assert!(legacy.join("models").join("diarization").join("resnet34_int8.onnx").is_file());
        assert!(!legacy.join("templates").exists());

        fs::remove_file(legacy.join("models").join("diarization").join("resnet34_int8.onnx")).unwrap();
        merge_product_dir(&legacy, &root, &mut report);
        assert!(!legacy.exists());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn copy_keeps_every_file() {
        let base = scratch("copy");
        fs::create_dir_all(base.join("a").join("b")).unwrap();
        fs::write(base.join("a").join("b").join("c.bin"), vec![7u8; 4096]).unwrap();
        copy_tree(&base.join("a"), &base.join("z")).unwrap();
        assert_eq!(fs::read(base.join("z").join("b").join("c.bin")).unwrap().len(), 4096);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn stores_and_onboarding_are_rewritten() {
        let root = scratch("stores");
        let from = "/old/root";
        let to = "/new/root";
        fs::write(
            root.join("recording_preferences.json"),
            serde_json::to_vec(&serde_json::json!({"preferences": {"save_folder": "/old/root/recordings", "other": "/music"}})).unwrap(),
        )
        .unwrap();
        fs::write(
            root.join(ONBOARDING_FILE),
            serde_json::to_vec(&serde_json::json!({"status": {"completed": true, "current_step": 3}})).unwrap(),
        )
        .unwrap();

        assert_eq!(rewrite_stores(&root, from, to), 1);
        let preferences: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join("recording_preferences.json")).unwrap()).unwrap();
        assert_eq!(preferences["preferences"]["save_folder"], "/new/root/recordings");
        assert_eq!(preferences["preferences"]["other"], "/music");

        assert!(reopen_permissions_step(&root));
        let onboarding: serde_json::Value = serde_json::from_slice(&fs::read(root.join(ONBOARDING_FILE)).unwrap()).unwrap();
        assert_eq!(onboarding["status"]["completed"], false);
        assert_eq!(onboarding["status"]["current_step"], 4);
        assert!(!reopen_permissions_step(&root));
        fs::remove_dir_all(&root).unwrap();
    }
}
