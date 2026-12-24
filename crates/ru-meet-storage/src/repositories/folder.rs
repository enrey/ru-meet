//! Folders of the recordings library and which folder each recording is in.
//!
//! An assignment row says who put the recording there: the user (`manual`,
//! the classifier never moves it again, a `NULL` folder keeps it unfiled),
//! the classifier (`ai`) or the classifier that could not decide from what the
//! recording holds yet (`unclear`, folder `NULL`). A recording without a row
//! has not been classified. Deleting a folder deletes its rows, so its
//! recordings become unfiled and can be classified again.

use sqlx::{Error as SqlxError, SqlitePool};

pub struct FoldersRepository;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct RecordingFolder {
    pub id: String,
    pub name: String,
    /// What belongs in the folder, in the user's words: the classifier reads it.
    pub description: String,
    /// `trash` marks the folder for junk and test recordings.
    pub icon: Option<String>,
    pub position: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignmentSource {
    Manual,
    Ai,
    Unclear,
}

impl AssignmentSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Ai => "ai",
            Self::Unclear => "unclear",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "manual" => Self::Manual,
            "unclear" => Self::Unclear,
            _ => Self::Ai,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FolderAssignment {
    pub meeting_id: String,
    pub folder_id: Option<String>,
    pub source: AssignmentSource,
    /// Filed by the classifier in the background and not opened since.
    pub is_new: bool,
}

impl FoldersRepository {
    pub async fn list(pool: &SqlitePool) -> Result<Vec<RecordingFolder>, SqlxError> {
        sqlx::query_as::<_, RecordingFolder>(
            "SELECT id, name, description, icon, position FROM recording_folders ORDER BY position, created_at",
        )
        .fetch_all(pool)
        .await
    }

    /// Creates the folder, or updates its name, description and icon; a new
    /// folder goes after the others.
    pub async fn save(
        pool: &SqlitePool,
        id: &str,
        name: &str,
        description: &str,
        icon: Option<&str>,
    ) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT INTO recording_folders (id, name, description, icon, position, created_at)
             VALUES (?, ?, ?, ?, (SELECT COALESCE(MAX(position), -1) + 1 FROM recording_folders), ?)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, description = excluded.description, icon = excluded.icon",
        )
        .bind(id)
        .bind(name)
        .bind(description)
        .bind(icon)
        .bind(chrono::Utc::now())
        .execute(pool)
        .await?;
        Ok(())
    }

    pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), SqlxError> {
        let mut transaction = pool.begin_with(crate::WRITE_TRANSACTION).await?;
        sqlx::query("DELETE FROM recording_folder_assignments WHERE folder_id = ?")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM recording_folders WHERE id = ?")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await
    }

    pub async fn assignments(pool: &SqlitePool) -> Result<Vec<FolderAssignment>, SqlxError> {
        let rows = sqlx::query_as::<_, (String, Option<String>, String, bool)>(
            "SELECT meeting_id, folder_id, source, is_new FROM recording_folder_assignments",
        )
        .fetch_all(pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(meeting_id, folder_id, source, is_new)| FolderAssignment {
                meeting_id,
                folder_id,
                source: AssignmentSource::parse(&source),
                is_new,
            })
            .collect())
    }

    /// Writes the assignments in one transaction. Unless `source` is manual,
    /// a recording the user filed by hand keeps its folder.
    pub async fn assign(
        pool: &SqlitePool,
        assignments: &[(String, Option<String>)],
        source: AssignmentSource,
        is_new: bool,
    ) -> Result<usize, SqlxError> {
        let mut transaction = pool.begin_with(crate::WRITE_TRANSACTION).await?;
        let mut written = 0;
        for (meeting_id, folder_id) in assignments {
            let result = sqlx::query(
                "INSERT INTO recording_folder_assignments (meeting_id, folder_id, source, is_new, updated_at)
                 SELECT ?, ?, ?, ?, ? WHERE EXISTS (SELECT 1 FROM meetings WHERE id = ?)
                 ON CONFLICT(meeting_id) DO UPDATE SET folder_id = excluded.folder_id,
                    source = excluded.source, is_new = excluded.is_new, updated_at = excluded.updated_at
                 WHERE ? = 'manual' OR recording_folder_assignments.source <> 'manual'",
            )
            .bind(meeting_id)
            .bind(folder_id)
            .bind(source.as_str())
            .bind(is_new)
            .bind(chrono::Utc::now())
            .bind(meeting_id)
            .bind(source.as_str())
            .execute(&mut *transaction)
            .await?;
            written += result.rows_affected() as usize;
        }
        transaction.commit().await?;
        Ok(written)
    }

    pub async fn mark_seen(pool: &SqlitePool, meeting_id: &str) -> Result<bool, SqlxError> {
        let result = sqlx::query(
            "UPDATE recording_folder_assignments SET is_new = 0 WHERE meeting_id = ? AND is_new = 1",
        )
        .bind(meeting_id)
        .execute(pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn auto_classify(pool: &SqlitePool) -> Result<bool, SqlxError> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT auto_classify FROM recording_folder_settings WHERE id = 1",
        )
        .fetch_optional(pool)
        .await?
        .unwrap_or(false))
    }

    pub async fn set_auto_classify(pool: &SqlitePool, enabled: bool) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT INTO recording_folder_settings (id, auto_classify) VALUES (1, ?)
             ON CONFLICT(id) DO UPDATE SET auto_classify = excluded.auto_classify",
        )
        .bind(enabled)
        .execute(pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::MIGRATOR.run(&pool).await.unwrap();
        for id in ["a", "b"] {
            sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, 'Встреча', '2026-12-18', '2026-12-18')")
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
        pool
    }

    fn folder_of(assignments: &[FolderAssignment], id: &str) -> Option<FolderAssignment> {
        assignments.iter().find(|a| a.meeting_id == id).cloned()
    }

    #[tokio::test]
    async fn classifier_never_moves_a_recording_filed_by_hand() {
        let pool = pool().await;
        FoldersRepository::save(&pool, "work", "Рабочее/Общее", "", None).await.unwrap();
        FoldersRepository::save(&pool, "trash", "Мусор", "", Some("trash")).await.unwrap();
        FoldersRepository::assign(&pool, &[("a".into(), Some("work".into()))], AssignmentSource::Manual, false)
            .await
            .unwrap();
        let written = FoldersRepository::assign(
            &pool,
            &[("a".into(), Some("trash".into())), ("b".into(), Some("trash".into())), ("gone".into(), None)],
            AssignmentSource::Ai,
            true,
        )
        .await
        .unwrap();
        assert_eq!(written, 1);
        let rows = FoldersRepository::assignments(&pool).await.unwrap();
        assert_eq!(folder_of(&rows, "a").unwrap().folder_id.as_deref(), Some("work"));
        let b = folder_of(&rows, "b").unwrap();
        assert_eq!((b.folder_id.as_deref(), b.source, b.is_new), (Some("trash"), AssignmentSource::Ai, true));
        assert!(FoldersRepository::mark_seen(&pool, "b").await.unwrap());
        assert!(!folder_of(&FoldersRepository::assignments(&pool).await.unwrap(), "b").unwrap().is_new);
    }

    #[tokio::test]
    async fn deleting_a_folder_unfiles_its_recordings_and_keeps_order() {
        let pool = pool().await;
        FoldersRepository::save(&pool, "x", "X", "", None).await.unwrap();
        FoldersRepository::save(&pool, "y", "Y", "что-то", None).await.unwrap();
        FoldersRepository::save(&pool, "x", "X2", "описание", None).await.unwrap();
        let names: Vec<_> = FoldersRepository::list(&pool).await.unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["X2", "Y"]);
        FoldersRepository::assign(&pool, &[("a".into(), Some("x".into()))], AssignmentSource::Ai, false)
            .await
            .unwrap();
        FoldersRepository::delete(&pool, "x").await.unwrap();
        assert!(FoldersRepository::assignments(&pool).await.unwrap().is_empty());
        assert!(!FoldersRepository::auto_classify(&pool).await.unwrap());
        FoldersRepository::set_auto_classify(&pool, true).await.unwrap();
        assert!(FoldersRepository::auto_classify(&pool).await.unwrap());
    }
}
