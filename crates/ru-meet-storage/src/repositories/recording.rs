//! Recordings that are not meetings yet (ADR 0031). The row appears when a
//! recording starts and leaves in the transaction that saves its meeting,
//! under the same id. A row left behind is an interrupted recording.

use crate::repositories::transcript::TranscriptsRepository;
use crate::types::TranscriptSegment;
use chrono::{DateTime, Utc};
use sqlx::{Error as SqlxError, SqlitePool};
use uuid::Uuid;

pub struct RecordingsRepository;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct InterruptedRecording {
    pub id: String,
    pub title: String,
    pub folder_path: Option<String>,
    pub started_at: DateTime<Utc>,
}

impl RecordingsRepository {
    /// The id of a new recording and of the meeting it becomes.
    pub fn new_id() -> String {
        format!("meeting-{}", Uuid::new_v4())
    }

    pub async fn start(
        pool: &SqlitePool,
        id: &str,
        title: &str,
        folder_path: Option<&str>,
    ) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT INTO recordings (id, title, folder_path, status, started_at)
             VALUES (?, ?, ?, 'recording', ?)",
        )
        .bind(id)
        .bind(title)
        .bind(folder_path)
        .bind(Utc::now())
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Saves the meeting and removes the recording in one transaction, so a
    /// recording is never both, nor neither. A recording whose row could not
    /// be written at the start is saved all the same.
    pub async fn finish(
        pool: &SqlitePool,
        id: &str,
        title: &str,
        created_at: DateTime<Utc>,
        segments: &[TranscriptSegment],
        folder_path: Option<&str>,
    ) -> Result<(), SqlxError> {
        let mut transaction = pool.begin_with(crate::WRITE_TRANSACTION).await?;
        TranscriptsRepository::insert_meeting(
            &mut transaction,
            id,
            title,
            created_at,
            segments,
            folder_path,
        )
        .await?;
        sqlx::query("DELETE FROM recordings WHERE id = ?")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await
    }

    /// The recording stopped without becoming a meeting.
    pub async fn interrupt(pool: &SqlitePool, id: &str) -> Result<(), SqlxError> {
        sqlx::query("UPDATE recordings SET status = 'interrupted' WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await?;
        Ok(())
    }

    /// At startup nothing is being recorded, so every row left as running was
    /// cut off. Returns how many there were.
    pub async fn interrupt_all(pool: &SqlitePool) -> Result<u64, SqlxError> {
        let result = sqlx::query(
            "UPDATE recordings SET status = 'interrupted' WHERE status = 'recording'",
        )
        .execute(pool)
        .await?;
        Ok(result.rows_affected())
    }

    /// Interrupted recordings, newest first.
    pub async fn interrupted(pool: &SqlitePool) -> Result<Vec<InterruptedRecording>, SqlxError> {
        sqlx::query_as(
            "SELECT id, title, folder_path, started_at FROM recordings
             WHERE status = 'interrupted' ORDER BY started_at DESC, id",
        )
        .fetch_all(pool)
        .await
    }

    pub async fn interrupted_by_id(
        pool: &SqlitePool,
        id: &str,
    ) -> Result<Option<InterruptedRecording>, SqlxError> {
        sqlx::query_as(
            "SELECT id, title, folder_path, started_at FROM recordings
             WHERE status = 'interrupted' AND id = ?",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
    }

    pub async fn remove(pool: &SqlitePool, id: &str) -> Result<(), SqlxError> {
        sqlx::query("DELETE FROM recordings WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repositories::meeting::MeetingsRepository;
    use crate::testing::memory_pool;

    #[tokio::test]
    async fn a_saved_recording_becomes_a_meeting_with_the_same_id() {
        let pool = memory_pool().await;
        let id = RecordingsRepository::new_id();
        RecordingsRepository::start(&pool, &id, "Встреча", Some("folder")).await.unwrap();
        assert!(!MeetingsRepository::exists(&pool, &id).await.unwrap());

        RecordingsRepository::finish(&pool, &id, "Встреча", Utc::now(), &[], Some("folder"))
            .await
            .unwrap();

        assert!(MeetingsRepository::exists(&pool, &id).await.unwrap());
        assert_eq!(RecordingsRepository::interrupt_all(&pool).await.unwrap(), 0);
        assert!(RecordingsRepository::interrupted(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn only_a_recording_cut_off_is_interrupted() {
        let pool = memory_pool().await;
        RecordingsRepository::start(&pool, "cut-off", "Встреча", Some("folder")).await.unwrap();
        assert!(RecordingsRepository::interrupted(&pool).await.unwrap().is_empty());
        assert!(RecordingsRepository::interrupted_by_id(&pool, "cut-off").await.unwrap().is_none());

        assert_eq!(RecordingsRepository::interrupt_all(&pool).await.unwrap(), 1);

        let found = RecordingsRepository::interrupted(&pool).await.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].folder_path.as_deref(), Some("folder"));
        RecordingsRepository::remove(&pool, "cut-off").await.unwrap();
        assert!(RecordingsRepository::interrupted(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_failed_save_keeps_the_recording() {
        let pool = memory_pool().await;
        RecordingsRepository::finish(&pool, "taken", "Другая", Utc::now(), &[], None).await.unwrap();
        RecordingsRepository::start(&pool, "taken", "Встреча", None).await.unwrap();

        assert!(RecordingsRepository::finish(&pool, "taken", "Встреча", Utc::now(), &[], None)
            .await
            .is_err());

        RecordingsRepository::interrupt(&pool, "taken").await.unwrap();
        assert_eq!(RecordingsRepository::interrupted(&pool).await.unwrap().len(), 1);
    }
}
