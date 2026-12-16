use log::info;
use tauri::{AppHandle, Emitter, Manager};

use super::manager;
use crate::state::AppState;

/// Initialize database on app startup
/// Handles first launch detection and conditional initialization
pub async fn initialize_database_on_startup(app: &AppHandle) -> Result<(), ru_meet_storage::Error> {
    let is_first_launch = manager::is_first_launch(app).await?;

    if is_first_launch {
        info!("First launch detected - will notify window when ready");

        let app_handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
            app_handle
                .emit("first-launch-detected", ())
                .expect("Failed to emit first-launch-detected event");
            info!("Emitted first-launch-detected after delay");
        });
    } else {
        let db_manager = manager::open(app).await?;

        app.manage(AppState { db_manager });
        info!("Database initialized successfully");
    }

    Ok(())
}
