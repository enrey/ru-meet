use ru_meet_storage::summary_links::link_summary;
use serde::Serialize;
use ts_rs::TS;

use crate::database::repositories::transcript::TranscriptsRepository;
use crate::state::AppState;

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SummaryLinkDto {
    pub time: f64,
    pub quote: String,
    pub speaker: Option<String>,
}

#[tauri::command]
pub async fn summary_links(
    state: tauri::State<'_, AppState>,
    meeting_id: String,
    items: Vec<String>,
) -> Result<Vec<Option<SummaryLinkDto>>, String> {
    let spoken = TranscriptsRepository::spoken_lines(state.db_manager.pool(), &meeting_id)
        .await
        .map_err(|error| error.to_string())?;
    let links = tokio::task::spawn_blocking(move || link_summary(&items, &spoken))
        .await
        .map_err(|error| error.to_string())?;
    Ok(links
        .into_iter()
        .map(|link| {
            link.map(|link| SummaryLinkDto {
                time: link.time,
                quote: link.quote,
                speaker: link.speaker,
            })
        })
        .collect())
}
