//! A copy of the database made before its schema changes (ADR 0030).

use crate::MIGRATOR;
use sqlx::{Result, SqlitePool};
use std::path::{Path, PathBuf};

/// How many copies stay beside the database, the newest ones.
const KEPT: usize = 2;

/// Copy the database at `db_path` when this build has migrations to run on
/// it. An error stops the migration: the original is then still untouched.
pub(crate) async fn before_migrations(pool: &SqlitePool, db_path: &Path) -> Result<()> {
    let Some(version) = first_pending(pool).await? else {
        return Ok(());
    };
    let target = backup_path(db_path, version);
    let partial = target.with_extension("partial");
    if partial.exists() {
        std::fs::remove_file(&partial)?;
    }
    sqlx::query("VACUUM INTO ?")
        .bind(partial.to_string_lossy().into_owned())
        .execute(pool)
        .await?;
    std::fs::rename(&partial, &target)?;
    log::info!("Copied the database to {} before migrating it", target.display());
    if let Err(error) = remove_old(db_path) {
        log::warn!("Could not remove old database copies: {error}");
    }
    Ok(())
}

async fn first_pending(pool: &SqlitePool) -> Result<Option<i64>> {
    let has_history: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(pool)
    .await?;
    let applied: Vec<i64> = if has_history {
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations")
            .fetch_all(pool)
            .await?
    } else {
        Vec::new()
    };
    Ok(MIGRATOR
        .iter()
        .map(|migration| migration.version)
        .filter(|version| !applied.contains(version))
        .min())
}

fn prefix(db_path: &Path) -> String {
    let name = db_path.file_stem().unwrap_or_default().to_string_lossy();
    format!("{name}.before-")
}

fn backup_path(db_path: &Path, version: i64) -> PathBuf {
    db_path.with_file_name(format!("{}{version}.sqlite", prefix(db_path)))
}

/// Versions are timestamps of one length, so names sort by age.
fn copies(db_path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let prefix = prefix(db_path);
    let folder = db_path.parent().unwrap_or(Path::new("."));
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix(&prefix)?.strip_suffix(".sqlite"))
                .is_some_and(|version| version.parse::<i64>().is_ok())
        })
        .collect();
    found.sort();
    Ok(found)
}

fn remove_old(db_path: &Path) -> std::io::Result<()> {
    let found = copies(db_path)?;
    for path in &found[..found.len().saturating_sub(KEPT)] {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Storage;

    /// A database one migration behind this build, with a row to look for.
    async fn outdated(path: &Path) -> i64 {
        let last = MIGRATOR.iter().map(|migration| migration.version).max().unwrap();
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        let older = sqlx::migrate::Migrator {
            migrations: MIGRATOR
                .iter()
                .filter(|migration| migration.version != last)
                .cloned()
                .collect::<Vec<_>>()
                .into(),
            ..sqlx::migrate::Migrator::DEFAULT
        };
        older.run(&pool).await.unwrap();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m', 'Kept', '2026-01-01', '2026-01-01')")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        last
    }

    #[tokio::test]
    async fn an_outdated_database_is_copied_once_before_it_is_migrated() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("db.sqlite");
        let pending = outdated(&path).await;

        Storage::open(&path, None).await.unwrap().cleanup().await.unwrap();

        let copy = backup_path(&path, pending);
        assert_eq!(copies(&path).unwrap(), [copy.clone()]);
        let options = sqlx::sqlite::SqliteConnectOptions::new().filename(&copy).read_only(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        let title: String = sqlx::query_scalar("SELECT title FROM meetings")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(title, "Kept");
        assert_eq!(first_pending(&pool).await.unwrap(), Some(pending));
        pool.close().await;

        std::fs::remove_file(&copy).unwrap();
        Storage::open(&path, None).await.unwrap().cleanup().await.unwrap();
        assert!(copies(&path).unwrap().is_empty(), "nothing was pending");
    }

    #[tokio::test]
    async fn a_failed_copy_leaves_the_database_unmigrated() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("db.sqlite");
        let pending = outdated(&path).await;
        let blocker = backup_path(&path, pending);
        std::fs::create_dir(&blocker).unwrap();
        std::fs::write(blocker.join("file"), "").unwrap();

        assert!(Storage::open(&path, None).await.is_err());

        let options = sqlx::sqlite::SqliteConnectOptions::new().filename(&path);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        assert_eq!(first_pending(&pool).await.unwrap(), Some(pending));
    }

    #[test]
    fn only_the_newest_copies_are_kept() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("db.sqlite");
        for name in ["db.sqlite", "db.before-1.sqlite", "db.before-2.sqlite", "db.before-3.sqlite", "db.before-mine.sqlite"] {
            std::fs::write(directory.path().join(name), "").unwrap();
        }
        remove_old(&path).unwrap();
        assert_eq!(copies(&path).unwrap(), [backup_path(&path, 2), backup_path(&path, 3)]);
        assert!(path.exists());
        assert!(directory.path().join("db.before-mine.sqlite").exists());
    }
}
