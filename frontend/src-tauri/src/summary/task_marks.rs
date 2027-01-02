use serde::Serialize;
use ts_rs::TS;

use crate::database::repositories::summary_task::SummaryTasksRepository;
use crate::state::AppState;

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SummaryTaskMarkDto {
    pub task: String,
    pub done: bool,
}

#[tauri::command]
pub async fn summary_task_marks_get(
    state: tauri::State<'_, AppState>,
    meeting_id: String,
) -> Result<Vec<SummaryTaskMarkDto>, String> {
    let marks = SummaryTasksRepository::marks(state.db_manager.pool(), &meeting_id)
        .await
        .map_err(|error| error.to_string())?;
    Ok(marks
        .into_iter()
        .map(|mark| SummaryTaskMarkDto { task: mark.task, done: mark.done })
        .collect())
}

#[tauri::command]
pub async fn summary_task_mark_set(
    state: tauri::State<'_, AppState>,
    meeting_id: String,
    task: String,
    done: bool,
    replaces: Option<String>,
) -> Result<(), String> {
    SummaryTasksRepository::set(state.db_manager.pool(), &meeting_id, &task, done, replaces.as_deref())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn summary_task_mark_remove(
    state: tauri::State<'_, AppState>,
    meeting_id: String,
    task: String,
) -> Result<(), String> {
    SummaryTasksRepository::remove(state.db_manager.pool(), &meeting_id, &task)
        .await
        .map_err(|error| error.to_string())
}
