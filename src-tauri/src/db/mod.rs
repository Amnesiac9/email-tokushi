pub mod queries;

use anyhow::Result;
use sqlx::SqlitePool;
use std::path::Path;

pub async fn create_pool(app_dir: &Path) -> Result<SqlitePool> {
    let db_path = app_dir.join("tokushi.db");
    let db_url = format!("sqlite:{}?mode=rwc", db_path.display());
    let pool = SqlitePool::connect(&db_url).await?;
    sqlx::migrate!("src/db/migrations").run(&pool).await?;
    Ok(pool)
}

/// Fresh in-memory database with all migrations applied.
#[cfg(test)]
pub async fn test_pool() -> SqlitePool {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("open in-memory sqlite");
    sqlx::migrate!("src/db/migrations").run(&pool).await.expect("run migrations");
    pool
}
