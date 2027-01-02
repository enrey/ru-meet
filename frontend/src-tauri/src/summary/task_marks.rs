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

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryTaskDto {
    pub text: String,
    pub owner: Option<String>,
    pub due: Option<String>,
    pub done: bool,
    pub mark: Option<String>,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MeetingTasksDto {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub tasks: Vec<LibraryTaskDto>,
}

#[tauri::command]
pub async fn summary_tasks_library(state: tauri::State<'_, AppState>) -> Result<Vec<MeetingTasksDto>, String> {
    let library = SummaryTasksRepository::library(state.db_manager.pool())
        .await
        .map_err(|error| error.to_string())?;
    Ok(library
        .into_iter()
        .map(|meeting| MeetingTasksDto {
            id: meeting.id,
            title: meeting.title,
            created_at: meeting.created_at.to_rfc3339(),
            tasks: meeting
                .tasks
                .into_iter()
                .map(|task| LibraryTaskDto {
                    text: task.text,
                    owner: task.owner,
                    due: task.due,
                    done: task.done,
                    mark: task.mark,
                })
                .collect(),
        })
        .collect())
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
