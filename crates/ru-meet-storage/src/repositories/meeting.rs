use crate::types::{MeetingDetails, MeetingTranscript};
use crate::models::{MeetingListRow, MeetingModel, Transcript};
use chrono::Utc;
use sqlx::{Connection, Error as SqlxError, SqliteConnection, SqlitePool};
use tracing::{error, info};

pub struct MeetingsRepository;

pub struct RecordingRecoveryCandidate {
    pub draft_id: String,
    pub folder_path: Option<String>,
}

pub struct RecordingRecoveryMatch {
    pub draft_id: String,
    pub meeting_id: String,
}

fn recording_folder_key(path: &str) -> Option<String> {
    if path.trim().is_empty() { return None; }
    #[cfg(target_os = "windows")]
    let path = {
        let path = path.replace('\\', "/");
        let path = if let Some(unc) = path.strip_prefix("//?/UNC/") {
            format!("//{unc}")
        } else { path.strip_prefix("//?/").unwrap_or(&path).to_string() };
        path.trim_end_matches('/').to_lowercase()
    };
    #[cfg(not(target_os = "windows"))]
    let path = path.trim_end_matches('/').to_string();
    Some(path)
}


/// Longest preview line shown under a meeting title in the library.
const PREVIEW_MAX_CHARS: usize = 220;

impl MeetingsRepository {
    /// Reconcile browser crash copies with durable native recordings. Draft IDs
    /// differ from SQLite IDs; the recording folder is the shared identity.
    /// Only metadata is read: no audio, transcript bodies or models.
    pub async fn match_saved_recordings(
        pool: &SqlitePool, candidates: &[RecordingRecoveryCandidate],
    ) -> Result<Vec<RecordingRecoveryMatch>, SqlxError> {
        if candidates.is_empty() { return Ok(Vec::new()); }
        let saved = sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT id, folder_path FROM meetings ORDER BY created_at, id"
        ).fetch_all(pool).await?;
        Ok(candidates.iter().filter_map(|candidate| {
            let folder = candidate.folder_path.as_deref().and_then(recording_folder_key);
            let found = saved.iter().find(|(id, _)| id == &candidate.draft_id)
                .or_else(|| saved.iter().find(|(_, saved_folder)| {
                    folder.is_some() && folder == saved_folder.as_deref().and_then(recording_folder_key)
                }));
            found.map(|(id, _)| RecordingRecoveryMatch { draft_id: candidate.draft_id.clone(), meeting_id: id.clone() })
        }).collect())
    }

    /// Meetings newest first, with the aggregates the library list shows.
    /// Each child table is scanned once via GROUP BY rather than per meeting.
    pub async fn get_meeting_list(pool: &SqlitePool) -> Result<Vec<MeetingListRow>, SqlxError> {
        sqlx::query_as::<_, MeetingListRow>(
            r#"
            SELECT
                m.id,
                m.title,
                m.created_at,
                m.folder_path,
                m.is_favorite,
                durations.duration_seconds,
                COALESCE(durations.transcript_count, 0) AS transcript_count,
                COALESCE(speakers.speaker_count, 0) AS speaker_count,
                named.named_speakers,
                suggested.suggested_speakers,
                LOWER(s.status) AS summary_status,
                s.error AS summary_error,
                CASE WHEN json_valid(s.result) THEN json_extract(s.result, '$.markdown') END
                    AS summary_markdown,
                firsts.transcript AS first_transcript
            FROM meetings m
            LEFT JOIN (
                SELECT meeting_id, MAX(audio_end_time) AS duration_seconds,
                    COUNT(*) AS transcript_count
                FROM transcripts GROUP BY meeting_id
            ) durations ON durations.meeting_id = m.id
            LEFT JOIN (
                -- SQLite returns the bare column from the row that holds MIN().
                SELECT meeting_id, transcript, MIN(COALESCE(audio_start_time, 0))
                FROM transcripts GROUP BY meeting_id
            ) firsts ON firsts.meeting_id = m.id
            LEFT JOIN (
                SELECT meeting_id, COUNT(DISTINCT speaker) AS speaker_count
                FROM diarization_turns GROUP BY meeting_id
            ) speakers ON speakers.meeting_id = m.id
            LEFT JOIN (
                -- Speakers given a name: renamed by hand or after a confirmed
                -- voice match. Diarization itself only labels "Speaker N" and
                -- "Others". Most talkative first, separated by U+001F.
                SELECT meeting_id, GROUP_CONCAT(speaker, char(31)) AS named_speakers
                FROM (
                    SELECT meeting_id, speaker, SUM(end_time - start_time) AS talk
                    FROM diarization_turns
                    WHERE original_speaker IS NOT NULL
                        OR (speaker NOT GLOB 'Speaker [0-9]*' AND speaker <> 'Others')
                    GROUP BY meeting_id, speaker
                    ORDER BY meeting_id, talk DESC
                )
                GROUP BY meeting_id
            ) named ON named.meeting_id = m.id
            LEFT JOIN (
                -- Voice library matches waiting for the user's confirmation.
                SELECT l.meeting_id, GROUP_CONCAT(p.name, char(31)) AS suggested_speakers
                FROM meeting_speaker_profiles l
                JOIN voice_profiles p ON p.id = l.profile_id
                WHERE l.status = 'suggested'
                GROUP BY l.meeting_id
            ) suggested ON suggested.meeting_id = m.id
            LEFT JOIN summary_processes s ON s.meeting_id = m.id
            ORDER BY m.created_at DESC
            "#,
        )
        .fetch_all(pool)
        .await
    }

    /// Stores the marks set while recording, in seconds of the recording timeline.
    pub async fn add_recording_marks(
        pool: &SqlitePool,
        meeting_id: &str,
        times: &[f64],
    ) -> Result<(), SqlxError> {
        let mut transaction = pool.begin().await?;
        for time in times {
            sqlx::query("INSERT INTO recording_marks (meeting_id, time) VALUES (?, ?)")
                .bind(meeting_id)
                .bind(time)
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await
    }

    pub async fn get_recording_marks(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Vec<f64>, SqlxError> {
        sqlx::query_scalar::<_, f64>(
            "SELECT time FROM recording_marks WHERE meeting_id = ? ORDER BY time",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await
    }

    pub async fn delete_meeting(pool: &SqlitePool, meeting_id: &str) -> Result<bool, SqlxError> {
        if meeting_id.trim().is_empty() {
            return Err(SqlxError::Protocol(
                "meeting_id cannot be empty".to_string(),
            ));
        }

        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin_with(crate::WRITE_TRANSACTION).await?;

        match delete_meeting_with_transaction(&mut transaction, meeting_id).await {
            Ok(success) => {
                if success {
                    transaction.commit().await?;
                    info!(
                        "Successfully deleted meeting {} and all associated data",
                        meeting_id
                    );
                    Ok(true)
                } else {
                    transaction.rollback().await?;
                    Ok(false)
                }
            }
            Err(e) => {
                let _ = transaction.rollback().await;
                error!("Failed to delete meeting {}: {}", meeting_id, e);
                Err(e)
            }
        }
    }

    pub async fn get_meeting(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Option<MeetingDetails>, SqlxError> {
        if meeting_id.trim().is_empty() {
            return Err(SqlxError::Protocol(
                "meeting_id cannot be empty".to_string(),
            ));
        }

        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin_with(crate::WRITE_TRANSACTION).await?;

        let meeting: Option<MeetingModel> = sqlx::query_as(
            "SELECT id, title, created_at, updated_at, folder_path FROM meetings WHERE id = ?",
        )
        .bind(meeting_id)
        .fetch_optional(&mut *transaction)
        .await?;

        if meeting.is_none() {
            transaction.rollback().await?;
            return Err(SqlxError::RowNotFound);
        }

        if let Some(meeting) = meeting {
            let transcripts =
                sqlx::query_as::<_, Transcript>("SELECT * FROM transcripts WHERE meeting_id = ?")
                    .bind(meeting_id)
                    .fetch_all(&mut *transaction)
                    .await?;

            transaction.commit().await?;

            let meeting_transcripts = transcripts
                .into_iter()
                .map(|t| MeetingTranscript {
                    id: t.id,
                    text: t.transcript,
                    timestamp: t.timestamp,
                    audio_start_time: t.audio_start_time,
                    audio_end_time: t.audio_end_time,
                    duration: t.duration,
                    speaker: t.speaker,
                    word_starts: None,
                })
                .collect::<Vec<_>>();

            Ok(Some(MeetingDetails {
                id: meeting.id,
                title: meeting.title,
                created_at: meeting.created_at.0.to_rfc3339(),
                updated_at: meeting.updated_at.0.to_rfc3339(),
                transcripts: meeting_transcripts,
            }))
        } else {
            transaction.rollback().await?;
            Ok(None)
        }
    }

    /// Get meeting metadata without transcripts (for pagination)
    pub async fn get_meeting_metadata(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Option<MeetingModel>, SqlxError> {
        if meeting_id.trim().is_empty() {
            return Err(SqlxError::Protocol(
                "meeting_id cannot be empty".to_string(),
            ));
        }

        let meeting: Option<MeetingModel> = sqlx::query_as(
            "SELECT id, title, created_at, updated_at, folder_path FROM meetings WHERE id = ?",
        )
        .bind(meeting_id)
        .fetch_optional(pool)
        .await?;

        Ok(meeting)
    }

    /// Get meeting transcripts with pagination support
    pub async fn get_meeting_transcripts_paginated(
        pool: &SqlitePool,
        meeting_id: &str,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<Transcript>, i64), SqlxError> {
        if meeting_id.trim().is_empty() {
            return Err(SqlxError::Protocol(
                "meeting_id cannot be empty".to_string(),
            ));
        }

        let total: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?")
            .bind(meeting_id)
            .fetch_one(pool)
            .await?;

        let transcripts = sqlx::query_as::<_, Transcript>(
            "SELECT * FROM transcripts
             WHERE meeting_id = ?
             ORDER BY audio_start_time ASC, id ASC
             LIMIT ? OFFSET ?",
        )
        .bind(meeting_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?;

        Ok((transcripts, total.0))
    }

    /// Mark or unmark a meeting as a favorite. `false` when no such meeting.
    pub async fn set_favorite(
        pool: &SqlitePool,
        meeting_id: &str,
        favorite: bool,
    ) -> Result<bool, SqlxError> {
        let result = sqlx::query("UPDATE meetings SET is_favorite = ? WHERE id = ?")
            .bind(favorite)
            .bind(meeting_id)
            .execute(pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn update_meeting_title(
        pool: &SqlitePool,
        meeting_id: &str,
        new_title: &str,
    ) -> Result<bool, SqlxError> {
        if meeting_id.trim().is_empty() {
            return Err(SqlxError::Protocol(
                "meeting_id cannot be empty".to_string(),
            ));
        }

        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin_with(crate::WRITE_TRANSACTION).await?;

        let now = Utc::now().naive_utc();

        let rows_affected =
            sqlx::query("UPDATE meetings SET title = ?, updated_at = ? WHERE id = ?")
                .bind(new_title)
                .bind(now)
                .bind(meeting_id)
                .execute(&mut *transaction)
                .await?;
        if rows_affected.rows_affected() == 0 {
            transaction.rollback().await?;
            return Ok(false);
        }
        transaction.commit().await?;
        Ok(true)
    }

    pub async fn update_meeting_name(
        pool: &SqlitePool,
        meeting_id: &str,
        new_title: &str,
    ) -> Result<bool, SqlxError> {
        let mut transaction = pool.begin_with(crate::WRITE_TRANSACTION).await?;
        let now = Utc::now();

        let meeting_update =
            sqlx::query("UPDATE meetings SET title = ?, updated_at = ? WHERE id = ?")
                .bind(new_title)
                .bind(now)
                .bind(meeting_id)
                .execute(&mut *transaction)
                .await?;

        if meeting_update.rows_affected() == 0 {
            transaction.rollback().await?;
            return Ok(false);
        }

        sqlx::query("UPDATE transcript_chunks SET meeting_name = ? WHERE meeting_id = ?")
            .bind(new_title)
            .bind(meeting_id)
            .execute(&mut *transaction)
            .await?;

        transaction.commit().await?;
        Ok(true)
    }
}

async fn delete_meeting_with_transaction(
    transaction: &mut SqliteConnection,
    meeting_id: &str,
) -> Result<bool, SqlxError> {
    let meeting_exists: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(&mut *transaction)
        .await?;

    if meeting_exists.is_none() {
        error!("Meeting {} not found for deletion", meeting_id);
        return Ok(false);
    }

    sqlx::query("DELETE FROM transcript_chunks WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    sqlx::query("DELETE FROM summary_processes WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    sqlx::query("DELETE FROM transcripts WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    let result = sqlx::query("DELETE FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    Ok(result.rows_affected() > 0)
}

/// One plain-text line for the library list: the first prose of the summary
/// (headings and markdown markup dropped), else the opening of the transcript.
pub fn meeting_preview(summary_markdown: Option<&str>, first_transcript: Option<&str>) -> Option<String> {
    summary_markdown
        .and_then(summary_prose)
        .or_else(|| first_transcript.map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned))
        .map(|text| truncate_chars(&text, PREVIEW_MAX_CHARS))
}

fn summary_prose(markdown: &str) -> Option<String> {
    let mut parts = Vec::new();
    let mut len = 0;
    for line in markdown.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('|') || line.starts_with("---") {
            continue;
        }
        let line = strip_list_marker(line).replace("**", "").replace('`', "");
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        len += line.chars().count();
        parts.push(line.to_owned());
        if len >= PREVIEW_MAX_CHARS {
            break;
        }
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// Drops a leading `- `, `* `, `> `, `1. `, `2) ` and `[ ]`/`[x]` checkbox.
fn strip_list_marker(line: &str) -> &str {
    let mut rest = line;
    for marker in ["- ", "* ", "+ ", "> "] {
        if let Some(stripped) = rest.strip_prefix(marker) {
            rest = stripped.trim_start();
            break;
        }
    }
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0 {
        let after = &rest[digits..];
        if let Some(stripped) = after.strip_prefix(". ").or_else(|| after.strip_prefix(") ")) {
            rest = stripped.trim_start();
        }
    }
    for checkbox in ["[ ] ", "[x] ", "[X] "] {
        if let Some(stripped) = rest.strip_prefix(checkbox) {
            return stripped.trim_start();
        }
    }
    rest
}

fn truncate_chars(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", text[..cut].trim_end()),
        None => text.to_owned(),
    }
}

impl MeetingsRepository {
    pub async fn exists(pool: &SqlitePool, meeting_id: &str) -> Result<bool, SqlxError> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM meetings WHERE id = ?)")
            .bind(meeting_id)
            .fetch_one(pool)
            .await
    }

    /// The recording folder of the meeting; `None` when it has none or is gone.
    pub async fn folder_path(pool: &SqlitePool, meeting_id: &str) -> Result<Option<String>, SqlxError> {
        Ok(sqlx::query_scalar::<_, Option<String>>("SELECT folder_path FROM meetings WHERE id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await?
            .flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn recording_marks_are_sorted_and_removed_with_the_meeting() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::MIGRATOR.run(&pool).await.unwrap();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m', 'Встреча', '2026-12-16', '2026-12-16')")
            .execute(&pool).await.unwrap();
        MeetingsRepository::add_recording_marks(&pool, "m", &[42.5, 3.0]).await.unwrap();
        assert_eq!(MeetingsRepository::get_recording_marks(&pool, "m").await.unwrap(), vec![3.0, 42.5]);
        assert!(MeetingsRepository::delete_meeting(&pool, "m").await.unwrap());
        assert!(MeetingsRepository::get_recording_marks(&pool, "m").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn recovery_matches_saved_recording_folder_without_matching_unrelated_drafts() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE meetings (id TEXT PRIMARY KEY, title TEXT, folder_path TEXT, created_at TEXT)")
            .execute(&pool).await.unwrap();
        let folder = if cfg!(target_os = "windows") { r"C:\recordings\Auto Meeting 691bee90" } else { "/recordings/Auto Meeting 691bee90" };
        sqlx::query("INSERT INTO meetings VALUES ('saved-native-id', 'Repeated title', ?, '2026-10-20')")
            .bind(folder).execute(&pool).await.unwrap();
        let alias = if cfg!(target_os = "windows") {
            format!("//?/{}/", folder.to_uppercase().replace(char::from(92), "/"))
        } else { format!("{folder}/") };
        let matches = MeetingsRepository::match_saved_recordings(&pool, &[
            RecordingRecoveryCandidate { draft_id: "browser-draft-id".into(), folder_path: Some(alias) },
            RecordingRecoveryCandidate { draft_id: "saved-native-id".into(), folder_path: None },
            RecordingRecoveryCandidate { draft_id: "genuinely-interrupted".into(), folder_path: Some("/other-recording".into()) },
            RecordingRecoveryCandidate { draft_id: "Repeated title".into(), folder_path: None },
            RecordingRecoveryCandidate { draft_id: "empty-folder".into(), folder_path: Some("".into()) },
        ]).await.unwrap();
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].draft_id, "browser-draft-id");
        assert_eq!(matches[0].meeting_id, "saved-native-id");
        assert_eq!(matches[1].meeting_id, "saved-native-id");
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM meetings").fetch_one(&pool).await.unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn preview_skips_headings_and_markup() {
        let markdown = "# Сводка\n\n## Решения\n- **Релиз** переносится\n1. Диаризация `polyvoice`\n";
        assert_eq!(
            meeting_preview(Some(markdown), Some("ignored")).as_deref(),
            Some("Релиз переносится; Диаризация polyvoice")
        );
        assert_eq!(
            meeting_preview(Some("- [x] xml экспорт\n2026 год"), None).as_deref(),
            Some("xml экспорт; 2026 год")
        );
    }

    #[test]
    fn preview_falls_back_to_transcript() {
        assert_eq!(meeting_preview(Some("# Only heading"), Some("  привет  ")).as_deref(), Some("привет"));
        assert_eq!(meeting_preview(None, Some("   ")), None);
    }

    #[test]
    fn preview_truncates_on_char_boundary() {
        let long = "я".repeat(PREVIEW_MAX_CHARS + 10);
        let preview = meeting_preview(None, Some(&long)).unwrap();
        assert_eq!(preview.chars().count(), PREVIEW_MAX_CHARS + 1);
        assert!(preview.ends_with('…'));
    }

    #[tokio::test]
    async fn meeting_list_aggregates_child_tables() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        for ddl in [
            "CREATE TABLE meetings (id TEXT PRIMARY KEY, title TEXT, created_at TEXT, updated_at TEXT, folder_path TEXT, is_favorite INTEGER NOT NULL DEFAULT 0)",
            "CREATE TABLE transcripts (id TEXT, meeting_id TEXT, transcript TEXT, audio_start_time REAL, audio_end_time REAL)",
            "CREATE TABLE diarization_turns (meeting_id TEXT, start_time REAL, end_time REAL, speaker TEXT, original_speaker TEXT)",
            "CREATE TABLE summary_processes (meeting_id TEXT PRIMARY KEY, status TEXT, result TEXT, error TEXT)",
            "CREATE TABLE voice_profiles (id TEXT PRIMARY KEY, name TEXT)",
            "CREATE TABLE meeting_speaker_profiles (meeting_id TEXT, speaker TEXT, profile_id TEXT, status TEXT)",
            "INSERT INTO voice_profiles VALUES ('p1', 'Вера'), ('p2', 'Глеб')",
            "INSERT INTO meeting_speaker_profiles VALUES ('b', 'Speaker 1', 'p1', 'suggested'), ('b', 'Speaker 3', 'p2', 'rejected')",
            "INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES ('a', 'Old', '2026-10-01T10:00:00Z', '2026-10-01T10:00:00Z', NULL)",
            "INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES ('b', 'New', '2026-10-02T10:00:00Z', '2026-10-02T10:00:00Z', NULL)",
            "INSERT INTO transcripts VALUES ('1', 'b', 'second', 5.0, 61.5), ('2', 'b', 'first', 0.0, 4.0)",
            "INSERT INTO diarization_turns VALUES ('b', 0, 1, 'Speaker 1', NULL), ('b', 1, 2, 'Анна', 'Speaker 2'), ('b', 2, 3, 'Speaker 1', NULL), ('b', 3, 3.5, 'Others', NULL), ('b', 4, 9, 'Борис', NULL)",
            "INSERT INTO summary_processes VALUES ('b', 'COMPLETED', '{\"markdown\":\"Итог\"}', NULL), ('a', 'FAILED', NULL, 'boom')",
        ] {
            sqlx::query(ddl).execute(&pool).await.unwrap();
        }

        let rows = MeetingsRepository::get_meeting_list(&pool).await.unwrap();
        assert_eq!(rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
        let new = &rows[0];
        assert_eq!(new.duration_seconds, Some(61.5));
        assert_eq!(new.speaker_count, 4);
        assert_eq!(new.named_speakers.as_deref(), Some("Борис\u{1f}Анна"));
        assert_eq!(new.summary_status.as_deref(), Some("completed"));
        assert_eq!(new.summary_markdown.as_deref(), Some("Итог"));
        assert_eq!(new.first_transcript.as_deref(), Some("first"));
        assert_eq!(new.transcript_count, 2);
        let old = &rows[1];
        assert_eq!((old.duration_seconds, old.speaker_count), (None, 0));
        assert_eq!(old.transcript_count, 0);
        assert_eq!(old.named_speakers, None);
        assert_eq!(new.suggested_speakers.as_deref(), Some("Вера"));
        assert_eq!(old.suggested_speakers, None);
        assert!(!old.is_favorite && !new.is_favorite);

        assert!(MeetingsRepository::set_favorite(&pool, "a", true).await.unwrap());
        assert!(!MeetingsRepository::set_favorite(&pool, "missing", true).await.unwrap());
        let rows = MeetingsRepository::get_meeting_list(&pool).await.unwrap();
        assert_eq!(rows.iter().map(|r| (r.id.as_str(), r.is_favorite)).collect::<Vec<_>>(), [("b", false), ("a", true)]);
        MeetingsRepository::set_favorite(&pool, "a", false).await.unwrap();
        let rows = MeetingsRepository::get_meeting_list(&pool).await.unwrap();
        assert!(!rows[1].is_favorite);
        assert_eq!(old.summary_status.as_deref(), Some("failed"));
        assert_eq!(old.summary_error.as_deref(), Some("boom"));
        assert_eq!(old.summary_markdown, None);
    }
}
