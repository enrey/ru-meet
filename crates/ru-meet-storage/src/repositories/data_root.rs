//! Paths kept in the database that point into the app data folder (ADR 0026).

use crate::records::{decode_recap_sources, encode_recap_sources};
use sqlx::{Error as SqlxError, SqlitePool};

pub struct DataRootRepository;

impl DataRootRepository {
    /// Rewrites every stored path under `from` to the same path under `to`:
    /// meeting folders and media files of recap sources. Returns how many
    /// rows changed.
    pub async fn relocate(pool: &SqlitePool, from: &str, to: &str) -> Result<u64, SqlxError> {
        let mut transaction = pool.begin_with(crate::WRITE_TRANSACTION).await?;
        let mut changed = 0;

        let folders = sqlx::query_as::<_, (String, String)>(
            "SELECT id, folder_path FROM meetings WHERE folder_path IS NOT NULL",
        )
        .fetch_all(&mut *transaction)
        .await?;
        for (id, folder) in folders {
            if let Some(moved) = relocated(&folder, from, to) {
                sqlx::query("UPDATE meetings SET folder_path = ? WHERE id = ?")
                    .bind(moved)
                    .bind(id)
                    .execute(&mut *transaction)
                    .await?;
                changed += 1;
            }
        }

        let sources = sqlx::query_as::<_, (String, String)>(
            "SELECT recap_id, sources_json FROM recap_sources",
        )
        .fetch_all(&mut *transaction)
        .await?;
        for (recap_id, json) in sources {
            let mut list = decode_recap_sources(&json)?;
            let mut touched = false;
            for source in &mut list {
                if let Some(moved) = source.media_path.as_deref().and_then(|path| relocated(path, from, to)) {
                    source.media_path = Some(moved);
                    touched = true;
                }
            }
            if touched {
                sqlx::query("UPDATE recap_sources SET sources_json = ? WHERE recap_id = ?")
                    .bind(encode_recap_sources(&list)?)
                    .bind(recap_id)
                    .execute(&mut *transaction)
                    .await?;
                changed += 1;
            }
        }

        transaction.commit().await?;
        Ok(changed)
    }
}

/// `path` moved from under `from` to under `to`, if it lies under `from`.
pub fn relocated(path: &str, from: &str, to: &str) -> Option<String> {
    let from = from.trim_end_matches(['/', '\\']);
    let rest = path.strip_prefix(from)?;
    if rest.is_empty() || rest.starts_with(['/', '\\']) {
        Some(format!("{}{rest}", to.trim_end_matches(['/', '\\'])))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repositories::recap::{RecapSource, SourceKind};

    #[test]
    fn only_paths_inside_the_old_root_move() {
        let from = r"C:\Users\u\AppData\Roaming\com.meetily.ai";
        let to = r"C:\Users\u\AppData\Roaming\io.github.enrey.rumeet";
        assert_eq!(
            relocated(r"C:\Users\u\AppData\Roaming\com.meetily.ai\recap-media\a.mp4", from, to).as_deref(),
            Some(r"C:\Users\u\AppData\Roaming\io.github.enrey.rumeet\recap-media\a.mp4")
        );
        assert_eq!(relocated(from, from, to).as_deref(), Some(to));
        assert_eq!(relocated(r"C:\Users\u\AppData\Roaming\com.meetily.ai2\x", from, to), None);
        assert_eq!(relocated(r"C:\Users\u\Music\ru-meet-recordings\m", from, to), None);
    }

    #[tokio::test]
    async fn folders_and_recap_media_are_rewritten() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::MIGRATOR.run(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES
             ('in', 'In', '2026-12-01T10:00:00Z', '2026-12-01T10:00:00Z', '/old/root/meetings/a'),
             ('out', 'Out', '2026-12-01T10:00:00Z', '2026-12-01T10:00:00Z', '/music/ru-meet-recordings/b')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let sources = [
            RecapSource { media_path: Some("/old/root/recap-media/x.mp4".into()), ..RecapSource::new(SourceKind::MediaFile, None, String::new()) },
            RecapSource { media_path: Some("/videos/y.mp4".into()), ..RecapSource::new(SourceKind::MediaFile, None, String::new()) },
        ];
        sqlx::query("INSERT INTO recap_sources (recap_id, project_id, meeting_id, sources_json) VALUES ('in', NULL, 'in', ?)")
            .bind(encode_recap_sources(&sources).unwrap())
            .execute(&pool)
            .await
            .unwrap();

        assert_eq!(DataRootRepository::relocate(&pool, "/old/root", "/new/root").await.unwrap(), 2);

        let folders = sqlx::query_as::<_, (String, String)>("SELECT id, folder_path FROM meetings ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(folders[0], ("in".into(), "/new/root/meetings/a".into()));
        assert_eq!(folders[1], ("out".into(), "/music/ru-meet-recordings/b".into()));
        let json = sqlx::query_scalar::<_, String>("SELECT sources_json FROM recap_sources")
            .fetch_one(&pool)
            .await
            .unwrap();
        let paths: Vec<_> = decode_recap_sources(&json).unwrap().into_iter().map(|source| source.media_path).collect();
        assert_eq!(paths, [Some("/new/root/recap-media/x.mp4".into()), Some("/videos/y.mp4".into())]);
        assert_eq!(DataRootRepository::relocate(&pool, "/old/root", "/new/root").await.unwrap(), 0);
    }
}
