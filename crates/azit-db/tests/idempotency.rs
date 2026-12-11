use serde_json::json;
use sqlx::PgPool;

use azit_core::settings::DEFAULT_IDEMPOTENCY_RETENTION_HOURS;
use azit_core::user::UserId;
use azit_db::idempotency::{self, Claim, StoredResponse};

const USER: UserId = UserId(1);
const KEY: &str = "interaction-1";
const RETENTION: i32 = DEFAULT_IDEMPOTENCY_RETENTION_HOURS;

fn response() -> StoredResponse {
    StoredResponse {
        status: 200,
        body: json!({"balance": 100}),
    }
}

async fn claim_and_save(pool: &PgPool, hash: &[u8]) -> Claim {
    let mut tx = pool.begin().await.unwrap();
    let claim = idempotency::claim(&mut tx, USER, KEY, hash, RETENTION)
        .await
        .unwrap();
    if claim == Claim::New {
        idempotency::save_response(&mut tx, USER, KEY, &response())
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    claim
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn concurrent_claim_waits_for_first_request(pool: PgPool) {
    let mut first = pool.begin().await.unwrap();
    assert_eq!(
        idempotency::claim(&mut first, USER, KEY, b"a", RETENTION)
            .await
            .unwrap(),
        Claim::New
    );

    let second = tokio::spawn({
        let pool = pool.clone();
        async move { claim_and_save(&pool, b"a").await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!second.is_finished());

    idempotency::save_response(&mut first, USER, KEY, &response())
        .await
        .unwrap();
    first.commit().await.unwrap();

    assert_eq!(second.await.unwrap(), Claim::Replay(response()));
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn expired_key_can_be_reused(pool: PgPool) {
    claim_and_save(&pool, b"a").await;
    expire_all(&pool).await;

    assert_eq!(claim_and_save(&pool, b"b").await, Claim::New);
}

async fn expire_all(pool: &PgPool) {
    sqlx::query("UPDATE idempotency_keys SET created_at = now() - interval '25 hours'")
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn purge_follows_retention_hours(pool: PgPool) {
    claim_and_save(&pool, b"a").await;
    sqlx::query("UPDATE idempotency_keys SET created_at = now() - interval '2 hours'")
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(idempotency::purge_expired(&pool, 3).await.unwrap(), 0);
    assert_eq!(idempotency::purge_expired(&pool, 1).await.unwrap(), 1);
}
