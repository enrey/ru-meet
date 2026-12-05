//! SQLite storage of Ru-Meet: the migrations, table rows and repositories.
//!
//! The crate knows nothing of Tauri, OS paths, recordings or the network: the
//! app resolves the database path (`portable.rs`) and passes it in, and it
//! performs the side effects of a write itself (ADR 0011).

mod migrate;
pub mod models;
pub mod repositories;
#[cfg(feature = "testing")]
pub mod testing;
pub mod types;

use sqlx::{migrate::MigrateDatabase, Result, Sqlite, SqlitePool, Transaction};
use std::fs;
use std::path::Path;

pub use migrate::MIGRATOR;

#[derive(Clone)]
pub struct Storage {
    pool: SqlitePool,
}

impl Storage {
    /// Open the database at `db_path`, creating it first if it does not exist:
    /// as a copy of `legacy` when that file exists, otherwise empty. Brings the
    /// schema up to date and fails summaries interrupted by the last shutdown.
    pub async fn open(db_path: &Path, legacy: Option<&Path>) -> Result<Self> {
        if let Some(parent_dir) = db_path.parent() {
            if !parent_dir.exists() {
                fs::create_dir_all(parent_dir).map_err(sqlx::Error::Io)?;
            }
        }

        let url = db_path.to_string_lossy();
        if !db_path.exists() {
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

        let pool = SqlitePool::connect(&url).await?;

        migrate::repair_line_ending_checksums(&pool).await?;
        MIGRATOR.run(&pool).await?;
        Self::recover_interrupted_summary_processes(&pool).await?;

        Ok(Storage { pool })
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
        let pool = SqlitePool::connect(&url).await?;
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

    pub async fn with_transaction<T, F, Fut>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&mut Transaction<'_, Sqlite>) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let mut tx = self.pool.begin().await?;
        let result = f(&mut tx).await;

        match result {
            Ok(val) => {
                tx.commit().await?;
                Ok(val)
            }
            Err(err) => {
                tx.rollback().await?;
                Err(err)
            }
        }
    }

    /// Cleanup database connection and checkpoint WAL
    /// This should be called on application shutdown to ensure:
    /// - All WAL changes are written to the main database file
    /// - The .wal and .shm files are deleted
    /// - Connection pool is gracefully closed
    pub async fn cleanup(&self) -> Result<()> {
        log::info!("Starting database cleanup...");

        // Force checkpoint of WAL to main database file and remove WAL file
        // TRUNCATE mode: checkpoints all pages AND deletes the WAL file
        match sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.pool)
            .await
        {
            Ok(_) => log::info!("WAL checkpoint completed successfully"),
            Err(e) => log::warn!("WAL checkpoint failed (non-fatal): {}", e),
        }

        // Close the connection pool gracefully
        self.pool.close().await;
        log::info!("Database connection pool closed");

        Ok(())
    }
}
