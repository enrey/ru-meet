//! Helpers for tests of code that uses the storage.

use sqlx::SqlitePool;

/// A fresh in-memory database with every migration applied.
pub async fn memory_pool() -> SqlitePool {
    let pool = SqlitePool::connect("sqlite::memory:")
        .await
        .expect("open an in-memory database");
    crate::MIGRATOR
        .run(&pool)
        .await
        .expect("apply the migrations");
    pool
}
