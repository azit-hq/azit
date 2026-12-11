pub mod fishing;
pub mod fishing_shop;
pub mod fishing_social;
pub mod game;
pub mod idempotency;
pub mod inventory;
pub mod settings;
pub mod wallet;

use std::time::Duration;

use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;

/// 커넥션 풀 최대 크기
pub const MAX_CONNECTIONS: u32 = 10;

/// `migrations/`의 마이그레이션
pub static MIGRATOR: Migrator = sqlx::migrate!();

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

#[cfg(test)]
mod tests {
    use super::*;

    #[sqlx::test]
    async fn wallet_balance_cannot_be_negative(pool: PgPool) {
        sqlx::query("INSERT INTO users (id) VALUES (1)")
            .execute(&pool)
            .await
            .unwrap();
        let result = sqlx::query("INSERT INTO wallets (user_id, balance) VALUES (1, -1)")
            .execute(&pool)
            .await;
        assert!(result.is_err());
    }
}
