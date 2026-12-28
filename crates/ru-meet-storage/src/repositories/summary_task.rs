use chrono::Utc;
use sqlx::{Error as SqlxError, SqlitePool};

pub struct SummaryTasksRepository;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct SummaryTaskMark {
    pub task: String,
    pub done: bool,
}

impl SummaryTasksRepository {
    pub async fn marks(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<SummaryTaskMark>, SqlxError> {
        sqlx::query_as(
            "SELECT task, done FROM summary_task_marks WHERE meeting_id = ? ORDER BY updated_at, task",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await
    }

    pub async fn set(
        pool: &SqlitePool,
        meeting_id: &str,
        task: &str,
        done: bool,
        replaces: Option<&str>,
    ) -> Result<(), SqlxError> {
        let mut transaction = pool.begin_with(crate::WRITE_TRANSACTION).await?;
        if let Some(previous) = replaces.filter(|previous| *previous != task) {
            sqlx::query("DELETE FROM summary_task_marks WHERE meeting_id = ? AND task = ?")
                .bind(meeting_id)
                .bind(previous)
                .execute(&mut *transaction)
                .await?;
        }
        sqlx::query(
            "INSERT INTO summary_task_marks (meeting_id, task, done, updated_at) VALUES (?, ?, ?, ?)
             ON CONFLICT(meeting_id, task) DO UPDATE SET done = excluded.done, updated_at = excluded.updated_at",
        )
        .bind(meeting_id)
        .bind(task)
        .bind(done)
        .bind(Utc::now())
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await
    }

    pub async fn remove(pool: &SqlitePool, meeting_id: &str, task: &str) -> Result<(), SqlxError> {
        sqlx::query("DELETE FROM summary_task_marks WHERE meeting_id = ? AND task = ?")
            .bind(meeting_id)
            .bind(task)
            .execute(pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repositories::meeting::MeetingsRepository;

    async fn pool_with_meeting() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        crate::MIGRATOR.run(&pool).await.unwrap();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m', 'Встреча', '2026-12-24', '2026-12-24')")
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    fn mark(task: &str, done: bool) -> SummaryTaskMark {
        SummaryTaskMark { task: task.into(), done }
    }

    #[tokio::test]
    async fn a_mark_is_updated_and_moves_to_the_new_wording() {
        let pool = pool_with_meeting().await;
        SummaryTasksRepository::set(&pool, "m", "Прислать смету", true, None).await.unwrap();
        SummaryTasksRepository::set(&pool, "m", "Прислать смету", false, Some("Прислать смету")).await.unwrap();
        assert_eq!(SummaryTasksRepository::marks(&pool, "m").await.unwrap(), vec![mark("Прислать смету", false)]);

        SummaryTasksRepository::set(&pool, "m", "Прислать новую смету", true, Some("Прислать смету")).await.unwrap();
        assert_eq!(SummaryTasksRepository::marks(&pool, "m").await.unwrap(), vec![mark("Прислать новую смету", true)]);

        SummaryTasksRepository::remove(&pool, "m", "Прислать новую смету").await.unwrap();
        assert!(SummaryTasksRepository::marks(&pool, "m").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn marks_leave_with_the_meeting() {
        let pool = pool_with_meeting().await;
        SummaryTasksRepository::set(&pool, "m", "Прислать смету", true, None).await.unwrap();
        assert!(MeetingsRepository::delete_meeting(&pool, "m").await.unwrap());
        assert!(SummaryTasksRepository::marks(&pool, "m").await.unwrap().is_empty());
    }
}
