//! Where the database lives. The storage itself is `ru_meet_storage::Storage`;
//! this module only resolves its paths through `portable.rs` (ADR 0011).

use ru_meet_storage::Storage;
type Result<T> = std::result::Result<T, ru_meet_storage::Error>;
use std::fs;
use std::path::PathBuf;

const DATABASE_FILE: &str = "meeting_minutes.sqlite";
/// The database of the removed Python backend, imported on first open.
const LEGACY_DATABASE_FILE: &str = "meeting_minutes.db";

fn data_dir(app_handle: &tauri::AppHandle) -> Result<PathBuf> {
    let app_data_dir =
        crate::portable::app_data_dir(app_handle).expect("failed to get app data dir");
    if !app_data_dir.exists() {
        fs::create_dir_all(&app_data_dir).map_err(ru_meet_storage::Error::Io)?;
    }
    Ok(app_data_dir)
}

// NOTE: So for the first time users they needs to start the application
// after they can just delete the existing .sqlite file and then copy the existing .db file to
// the current app dir, So the system detects legacy db and copy it and starts with that data
// (Newly created .sqlite with the copied content from .db)
pub async fn open(app_handle: &tauri::AppHandle) -> Result<Storage> {
    let app_data_dir = data_dir(app_handle)?;

    let tauri_db_path = app_data_dir.join(DATABASE_FILE);
    // Legacy backend DB path (for auto-migration if exists)
    let backend_db_path = app_data_dir.join(LEGACY_DATABASE_FILE);

    // WAL file paths for defensive cleanup
    let wal_path = app_data_dir.join(format!("{DATABASE_FILE}-wal"));
    let shm_path = app_data_dir.join(format!("{DATABASE_FILE}-shm"));

    log::info!("Tauri DB path: {}", tauri_db_path.display());
    log::info!("Legacy backend DB path: {}", backend_db_path.display());

    // Try to open database with defensive WAL handling
    match Storage::open(&tauri_db_path, Some(&backend_db_path)).await {
        Ok(storage) => {
            log::info!("Database opened successfully");
            Ok(storage)
        }
        Err(e) => {
            // Check if error is due to corrupted WAL file
            let error_msg = e.to_string();
            if error_msg.contains("malformed") || error_msg.contains("corrupt") {
                log::warn!("Database appears corrupted, likely due to orphaned WAL file. Attempting recovery...");
                log::warn!("Error details: {}", error_msg);

                // Set the WAL/SHM files aside rather than delete them: the
                // WAL may hold committed transactions not yet in the main
                // file, which can still be recovered by hand.
                for path in [&wal_path, &shm_path] {
                    if path.exists() {
                        let aside = path.with_extension(format!(
                            "{}.bak",
                            path.extension().and_then(|e| e.to_str()).unwrap_or("")
                        ));
                        match fs::rename(path, &aside) {
                            Ok(_) => log::info!("Moved {:?} aside to {:?}", path, aside),
                            Err(e) => log::warn!("Failed to move {:?} aside: {}", path, e),
                        }
                    }
                }

                // Retry connection without WAL files
                log::info!("Retrying database connection after WAL cleanup...");
                match Storage::open(&tauri_db_path, Some(&backend_db_path)).await {
                    Ok(storage) => {
                        log::info!("Database opened successfully after WAL recovery");
                        Ok(storage)
                    }
                    Err(retry_err) => {
                        log::error!(
                            "Database connection failed even after WAL cleanup: {}",
                            retry_err
                        );
                        Err(retry_err)
                    }
                }
            } else {
                // Not a WAL-related error, propagate original error
                log::error!("Database connection failed: {}", error_msg);
                Err(e)
            }
        }
    }
}

/// Create an empty database without importing the legacy `.db` file.
/// Used only after the user explicitly chose database recovery.
pub async fn open_empty(app_handle: &tauri::AppHandle) -> Result<Storage> {
    Storage::create_empty(&data_dir(app_handle)?.join(DATABASE_FILE)).await
}

/// Check if this is the first launch (sqlite database doesn't exist yet)
pub async fn is_first_launch(app_handle: &tauri::AppHandle) -> Result<bool> {
    let app_data_dir =
        crate::portable::app_data_dir(app_handle).expect("failed to get app data dir");

    Ok(!app_data_dir.join(DATABASE_FILE).exists())
}

/// Import a legacy database from the specified path and initialize
pub async fn import_legacy_database(
    app_handle: &tauri::AppHandle,
    legacy_db_path: &str,
) -> Result<Storage> {
    // Copy legacy database to app data directory as meeting_minutes.db
    let target_legacy_path = data_dir(app_handle)?.join(LEGACY_DATABASE_FILE);
    log::info!(
        "Copying legacy database from {} to {}",
        legacy_db_path,
        target_legacy_path.display()
    );

    fs::copy(legacy_db_path, &target_legacy_path).map_err(ru_meet_storage::Error::Io)?;

    // Now use the standard initialization which will detect and migrate the legacy db
    open(app_handle).await
}
