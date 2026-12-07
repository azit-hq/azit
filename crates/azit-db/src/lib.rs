use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

/// 커넥션 풀 최대 크기
pub const MAX_CONNECTIONS: u32 = 10;

/// 데이터베이스에 연결합니다.
pub async fn connect(url: &str) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(MAX_CONNECTIONS)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect(url)
        .await
}

/// 데이터베이스 연결을 확인합니다.
pub async fn ping(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT 1").execute(pool).await?;
    Ok(())
}

const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);
