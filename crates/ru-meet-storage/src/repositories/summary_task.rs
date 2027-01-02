use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::{Error as SqlxError, SqlitePool};

use crate::models::DateTimeUtc;
use crate::summary_tasks::{apply_marks, summary_tasks, MarkedTask};

pub struct SummaryTasksRepository;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct SummaryTaskMark {
    pub task: String,
    pub done: bool,
}

pub struct MeetingTasks {
    pub id: String,
    pub title: String,
    pub created_at: DateTime<Utc>,
    pub tasks: Vec<MarkedTask>,
}

impl SummaryTasksRepository {
    pub async fn library(pool: &SqlitePool) -> Result<Vec<MeetingTasks>, SqlxError> {
        let meetings: Vec<(String, String, DateTimeUtc, String)> = sqlx::query_as(
            "SELECT m.id, m.title, m.created_at, json_extract(s.result, '$.markdown')
             FROM meetings m JOIN summary_processes s ON s.meeting_id = m.id
             WHERE json_valid(s.result) AND json_type(s.result, '$.markdown') = 'text'
             ORDER BY m.created_at DESC",
        )
        .fetch_all(pool)
        .await?;
        let rows: Vec<(String, String, bool)> =
            sqlx::query_as("SELECT meeting_id, task, done FROM summary_task_marks ORDER BY updated_at, task")
                .fetch_all(pool)
                .await?;
        let mut marks: HashMap<String, Vec<SummaryTaskMark>> = HashMap::new();
        for (meeting, task, done) in rows {
            marks.entry(meeting).or_default().push(SummaryTaskMark { task, done });
        }
        Ok(meetings
            .into_iter()
            .map(|(id, title, created_at, markdown)| MeetingTasks {
                tasks: apply_marks(summary_tasks(&markdown), marks.get(&id).map_or(&[], Vec::as_slice)),
                id,
                title,
                created_at: created_at.0,
            })
            .filter(|meeting| !meeting.tasks.is_empty())
            .collect())
    }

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
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m', 'Встреча', '2026-12-24 10:00:00', '2026-12-24 10:00:00')")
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
    async fn the_library_lists_meetings_with_tasks_and_their_marks() {
        let pool = pool_with_meeting().await;
        for statement in [
            "INSERT INTO meetings (id, title, created_at, updated_at) VALUES
             ('new', 'Планёрка', '2026-12-25 10:00:00', '2026-12-25 10:00:00'), ('empty', 'Созвон', '2026-12-26 10:00:00', '2026-12-26 10:00:00'),
             ('running', 'Разбор', '2026-12-27 10:00:00', '2026-12-27 10:00:00')",
            r#"INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES
             ('m', 'completed', '', '', '{"markdown":"**Задачи**\n\n- Прислать смету (Мария)\n- Купить торт"}'),
             ('new', 'completed', '', '', '{"markdown":"**Задачи**\n\n- Проверить стенд"}'),
             ('empty', 'completed', '', '', '{"markdown":"**Задачи**\n\nНет"}'),
             ('running', 'PENDING', '', '', NULL)"#,
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        SummaryTasksRepository::set(&pool, "m", "Прислать смету", true, None).await.unwrap();
        let library = SummaryTasksRepository::library(&pool).await.unwrap();
        assert_eq!(library.iter().map(|meeting| meeting.id.as_str()).collect::<Vec<_>>(), ["new", "m"]);
        assert_eq!(library[1].tasks.iter().map(|task| task.done).collect::<Vec<_>>(), [true, false]);
        assert_eq!(library[1].tasks[0].owner.as_deref(), Some("Мария"));
    }

    #[tokio::test]
    async fn marks_leave_with_the_meeting() {
        let pool = pool_with_meeting().await;
        SummaryTasksRepository::set(&pool, "m", "Прислать смету", true, None).await.unwrap();
        assert!(MeetingsRepository::delete_meeting(&pool, "m").await.unwrap());
        assert!(SummaryTasksRepository::marks(&pool, "m").await.unwrap().is_empty());
    }
}
