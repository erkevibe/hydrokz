use sqlx::postgres::{PgPool, PgPoolOptions};

use crate::Result;

/// Connect to PostGIS, failing if the database is unreachable.
pub async fn connect(database_url: &str) -> Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect(database_url)
        .await?;
    Ok(pool)
}

/// Connect without failing the caller when the database is down.
pub async fn try_connect(database_url: &str) -> Option<PgPool> {
    match connect(database_url).await {
        Ok(pool) => Some(pool),
        Err(error) => {
            tracing::warn!(%error, "database is unavailable, starting in degraded mode");
            None
        }
    }
}

/// Apply embedded migrations.
///
/// Migrations are embedded at compile time; adding a new file requires
/// rebuilding this crate (`cargo clean -p hydrokz-common`).
pub async fn migrate(pool: &PgPool) -> Result<()> {
    sqlx::migrate!("../../migrations").run(pool).await?;
    tracing::info!("migrations applied");
    Ok(())
}
