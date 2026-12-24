//! Folders of the recaps list and which folder each recap is in. A recap is
//! a project (`recap-…`) or a meeting's summary (the meeting id), so the
//! assignment keeps the id without a foreign key; a recap without a row is
//! unfiled.

use sqlx::{Error as SqlxError, SqlitePool};

pub struct RecapFoldersRepository;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct RecapFolder {
    pub id: String,
    pub name: String,
    pub position: i64,
}

impl RecapFoldersRepository {
    pub async fn list(pool: &SqlitePool) -> Result<Vec<RecapFolder>, SqlxError> {
        sqlx::query_as::<_, RecapFolder>("SELECT id, name, position FROM recap_folders ORDER BY position, created_at")
            .fetch_all(pool)
            .await
    }

    /// Creates the folder or renames it; a new folder goes after the others.
    pub async fn save(pool: &SqlitePool, id: &str, name: &str) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT INTO recap_folders (id, name, position, created_at)
             VALUES (?, ?, (SELECT COALESCE(MAX(position), -1) + 1 FROM recap_folders), ?)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name",
        )
        .bind(id)
        .bind(name)
        .bind(chrono::Utc::now())
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Deletes the folder; its recaps become unfiled.
    pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), SqlxError> {
        let mut transaction = pool.begin_with(crate::WRITE_TRANSACTION).await?;
        sqlx::query("DELETE FROM recap_folder_assignments WHERE folder_id = ?")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM recap_folders WHERE id = ?")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await
    }

    /// Each filed recap with its folder.
    pub async fn assignments(pool: &SqlitePool) -> Result<Vec<(String, String)>, SqlxError> {
        sqlx::query_as::<_, (String, String)>("SELECT recap_id, folder_id FROM recap_folder_assignments")
            .fetch_all(pool)
            .await
    }

    /// Puts the recap into the folder, or takes it out of any with `None`.
    pub async fn assign(pool: &SqlitePool, recap_id: &str, folder_id: Option<&str>) -> Result<(), SqlxError> {
        match folder_id {
            Some(folder_id) => {
                sqlx::query(
                    "INSERT INTO recap_folder_assignments (recap_id, folder_id, updated_at)
                     SELECT ?, ?, ? WHERE EXISTS (SELECT 1 FROM recap_folders WHERE id = ?)
                     ON CONFLICT(recap_id) DO UPDATE SET folder_id = excluded.folder_id, updated_at = excluded.updated_at",
                )
                .bind(recap_id)
                .bind(folder_id)
                .bind(chrono::Utc::now())
                .bind(folder_id)
                .execute(pool)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM recap_folder_assignments WHERE recap_id = ?")
                    .bind(recap_id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn files_recaps_and_unfiles_them_with_their_folder() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::MIGRATOR.run(&pool).await.unwrap();
        RecapFoldersRepository::save(&pool, "f1", "Лекции").await.unwrap();
        RecapFoldersRepository::save(&pool, "f2", "Книги").await.unwrap();
        RecapFoldersRepository::save(&pool, "f1", "Лекции и курсы").await.unwrap();
        let names: Vec<_> = RecapFoldersRepository::list(&pool).await.unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["Лекции и курсы", "Книги"]);

        RecapFoldersRepository::assign(&pool, "recap-1", Some("f1")).await.unwrap();
        RecapFoldersRepository::assign(&pool, "meeting-1", Some("f2")).await.unwrap();
        RecapFoldersRepository::assign(&pool, "recap-2", Some("missing")).await.unwrap();
        RecapFoldersRepository::assign(&pool, "meeting-1", Some("f1")).await.unwrap();
        let mut rows = RecapFoldersRepository::assignments(&pool).await.unwrap();
        rows.sort();
        assert_eq!(rows, [("meeting-1".into(), "f1".into()), ("recap-1".into(), "f1".into())]);

        RecapFoldersRepository::assign(&pool, "recap-1", None).await.unwrap();
        RecapFoldersRepository::delete(&pool, "f1").await.unwrap();
        assert!(RecapFoldersRepository::assignments(&pool).await.unwrap().is_empty());
        assert_eq!(RecapFoldersRepository::list(&pool).await.unwrap().len(), 1);
    }
}
