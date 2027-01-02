//! SQLite storage of Ru-Meet: the migrations, table rows and repositories.
//!
//! The crate knows nothing of Tauri, OS paths, recordings or the network: the
//! app resolves the database path (`paths.rs`) and passes it in, and it
//! performs the side effects of a write itself (ADR 0011).

mod backup;
mod migrate;
pub mod models;
mod records;
pub mod repositories;
mod search;
pub mod summary_links;
pub mod summary_tasks;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod types;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode};
use sqlx::{migrate::MigrateDatabase, Result, Sqlite};
use std::fs;
use std::path::Path;
use std::time::Duration;

pub use migrate::MIGRATOR;
pub use sqlx::migrate::MigrateError;
/// The pool the app passes to repositories. The app has no `sqlx` of its own,
/// so it cannot run a query except through a repository method (ADR 0011).
pub use sqlx::{Error, SqlitePool};

/// How every transaction that writes is opened. A DEFERRED transaction that
/// reads first and writes later cannot wait for another writer: SQLite fails
/// its lock upgrade with "database is locked" at once, bypassing the busy
/// timeout. IMMEDIATE takes the write lock up front and waits for it.
pub(crate) const WRITE_TRANSACTION: &str = "BEGIN IMMEDIATE";

/// Connection settings of the app database: WAL lets the UI read while a
/// background job writes, and a writer waits up to the busy timeout for the
/// lock instead of failing.
fn connect_options(db_path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(db_path)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(15))
}

#[derive(Clone)]
pub struct Storage {
    pool: SqlitePool,
}

impl Storage {
    /// Open the database at `db_path`, creating it first if it does not exist:
    /// as a copy of `legacy` when that file exists, otherwise empty. Brings the
    /// schema up to date and fails summaries interrupted by the last shutdown.
    /// An existing database is copied beside itself before it is migrated.
    pub async fn open(db_path: &Path, legacy: Option<&Path>) -> Result<Self> {
        if let Some(parent_dir) = db_path.parent() {
            if !parent_dir.exists() {
                fs::create_dir_all(parent_dir).map_err(sqlx::Error::Io)?;
            }
        }

        let url = db_path.to_string_lossy();
        let existing = db_path.try_exists()?;
        if existing {
            migrate::check_compatibility(db_path).await?;
        } else {
            match legacy.filter(|legacy| legacy.exists()) {
                Some(legacy) => {
                    log::info!(
                        "Copying database from {} to {}",
                        legacy.display(),
                        db_path.display()
                    );
                    fs::copy(legacy, db_path).map_err(sqlx::Error::Io)?;
                }
                None => {
                    log::info!("Creating database at {}", db_path.display());
                    Sqlite::create_database(&url).await?;
                }
            }
        }

        let pool = SqlitePool::connect_with(connect_options(db_path)).await?;

        migrate::repair_line_ending_checksums(&pool).await?;
        if existing {
            backup::before_migrations(&pool, db_path).await?;
        }
        MIGRATOR.run(&pool).await?;
        Self::recover_interrupted_summary_processes(&pool).await?;

        Ok(Storage { pool })
    }

    pub async fn open_read_only(db_path: &Path) -> Result<SqlitePool> {
        migrate::check_compatibility(db_path).await?;
        let options = SqliteConnectOptions::new()
            .filename(db_path)
            .read_only(true)
            .busy_timeout(Duration::from_secs(15));
        SqlitePool::connect_with(options).await
    }

    /// Create a new database at `db_path`; refuses to touch an existing file.
    pub async fn create_empty(db_path: &Path) -> Result<Self> {
        if db_path.exists() {
            return Err(sqlx::Error::Protocol(
                "refusing to overwrite an existing database".to_string(),
            ));
        }

        let url = db_path.to_string_lossy();
        log::info!("Creating fresh database at {}", db_path.display());
        Sqlite::create_database(&url).await?;
        let pool = SqlitePool::connect_with(connect_options(db_path)).await?;
        MIGRATOR.run(&pool).await?;
        Self::recover_interrupted_summary_processes(&pool).await?;

        Ok(Storage { pool })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    async fn recover_interrupted_summary_processes(pool: &SqlitePool) -> Result<()> {
        let recovered =
            repositories::summary::SummaryProcessesRepository::fail_pending_processes_after_restart(
                pool,
            )
            .await?;
        if recovered > 0 {
            log::warn!(
                "Marked {} orphaned summary process(es) as failed after application restart",
                recovered
            );
        }
        Ok(())
    }

    /// Cleanup database connection and checkpoint WAL
    /// This should be called on application shutdown to ensure:
    /// - All WAL changes are written to the main database file
    /// - The .wal and .shm files are deleted
    /// - Connection pool is gracefully closed
    pub async fn cleanup(&self) -> Result<()> {
        log::info!("Starting database cleanup...");

        match sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.pool)
            .await
        {
            Ok(_) => log::info!("WAL checkpoint completed successfully"),
            Err(e) => log::warn!("WAL checkpoint failed (non-fatal): {}", e),
        }

        self.pool.close().await;
        log::info!("Database connection pool closed");

        Ok(())
    }
}

#[cfg(test)]
mod connection_tests {
    use super::{Error, MigrateError, Storage, MIGRATOR, WRITE_TRANSACTION};

    #[tokio::test]
    async fn an_unknown_migration_in_wal_blocks_an_older_build_without_writing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("db.sqlite");
        let wal_path = directory.path().join("db.sqlite-wal");
        let storage = Storage::create_empty(&path).await.unwrap();
        let newer = MIGRATOR.iter().map(|migration| migration.version).max().unwrap() + 1;
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
             VALUES (?, 'newer build', TRUE, x'0011', 0)",
        )
        .bind(newer)
        .execute(storage.pool())
        .await
        .unwrap();
        let original_db = std::fs::read(&path).unwrap();
        let original_wal = std::fs::read(&wal_path).unwrap();

        let result = Storage::open(&path, None).await;

        assert!(matches!(
            result,
            Err(Error::Migrate(error)) if matches!(*error, MigrateError::VersionMissing(version) if version == newer)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), original_db);
        assert_eq!(std::fs::read(&wal_path).unwrap(), original_wal);
    }

    #[tokio::test]
    async fn the_database_runs_in_wal_mode() {
        let directory = tempfile::tempdir().unwrap();
        let storage = Storage::create_empty(&directory.path().join("db.sqlite"))
            .await
            .unwrap();
        let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(storage.pool())
            .await
            .unwrap();
        assert_eq!(mode, "wal");
    }

    /// Two transactions that read and then write at the same time: as
    /// DEFERRED one of them fails with "database is locked" without waiting;
    /// as write transactions the second waits for the first.
    #[tokio::test]
    async fn concurrent_read_then_write_transactions_wait_for_each_other() {
        let directory = tempfile::tempdir().unwrap();
        let storage = Storage::create_empty(&directory.path().join("db.sqlite"))
            .await
            .unwrap();
        let pool = storage.pool().clone();
        sqlx::query("CREATE TABLE counter (value INTEGER NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO counter VALUES (0)")
            .execute(&pool)
            .await
            .unwrap();

        let increment = |pool: sqlx::SqlitePool| async move {
            let mut transaction = pool.begin_with(WRITE_TRANSACTION).await?;
            let value: i64 = sqlx::query_scalar("SELECT value FROM counter")
                .fetch_one(&mut *transaction)
                .await?;
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            sqlx::query("UPDATE counter SET value = ?")
                .bind(value + 1)
                .execute(&mut *transaction)
                .await?;
            transaction.commit().await
        };
        let (first, second) = tokio::join!(increment(pool.clone()), increment(pool.clone()));
        first.unwrap();
        second.unwrap();

        let value: i64 = sqlx::query_scalar("SELECT value FROM counter")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(value, 2, "no increment is lost");
    }
}
