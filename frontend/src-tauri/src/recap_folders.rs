//! Folders of the recaps list: the user files recaps by hand, like recordings.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};
use ts_rs::TS;

use crate::database::repositories::recap_folder::{RecapFolder, RecapFoldersRepository};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecapFolderDto {
    pub id: String,
    pub name: String,
}

impl From<RecapFolder> for RecapFolderDto {
    fn from(folder: RecapFolder) -> Self {
        Self { id: folder.id, name: folder.name }
    }
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecapFolderAssignmentDto {
    pub recap_id: String,
    pub folder_id: String,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecapLibraryDto {
    pub folders: Vec<RecapFolderDto>,
    pub assignments: Vec<RecapFolderAssignmentDto>,
}

fn pool<R: Runtime>(app: &AppHandle<R>) -> Result<ru_meet_storage::SqlitePool, String> {
    Ok(app
        .try_state::<AppState>()
        .ok_or("The database is unavailable")?
        .db_manager
        .pool()
        .clone())
}

#[tauri::command]
pub async fn recap_folders_get<R: Runtime>(app: AppHandle<R>) -> Result<RecapLibraryDto, String> {
    let pool = pool(&app)?;
    let folders = RecapFoldersRepository::list(&pool).await.map_err(|e| e.to_string())?;
    let assignments = RecapFoldersRepository::assignments(&pool).await.map_err(|e| e.to_string())?;
    Ok(RecapLibraryDto {
        folders: folders.into_iter().map(Into::into).collect(),
        assignments: assignments
            .into_iter()
            .map(|(recap_id, folder_id)| RecapFolderAssignmentDto { recap_id, folder_id })
            .collect(),
    })
}

#[tauri::command]
pub async fn recap_folder_save<R: Runtime>(app: AppHandle<R>, folder: RecapFolderDto) -> Result<(), String> {
    let pool = pool(&app)?;
    let name = folder.name.trim();
    if name.is_empty() {
        return Err("Enter a folder name".into());
    }
    let existing = RecapFoldersRepository::list(&pool).await.map_err(|e| e.to_string())?;
    if existing.iter().any(|f| f.id != folder.id && f.name.to_lowercase() == name.to_lowercase()) {
        return Err("Folder already exists".into());
    }
    RecapFoldersRepository::save(&pool, &folder.id, name).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn recap_folder_delete<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
    RecapFoldersRepository::delete(&pool(&app)?, &id).await.map_err(|e| e.to_string())
}

/// Puts the recap into the folder, or makes it unfiled with no folder.
#[tauri::command]
pub async fn recap_folders_move<R: Runtime>(
    app: AppHandle<R>,
    recap_id: String,
    folder_id: Option<String>,
) -> Result<(), String> {
    RecapFoldersRepository::assign(&pool(&app)?, &recap_id, folder_id.as_deref())
        .await
        .map_err(|e| e.to_string())
}
