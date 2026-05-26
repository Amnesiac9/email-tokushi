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
