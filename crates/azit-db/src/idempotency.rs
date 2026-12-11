use serde_json::Value;
use sqlx::{PgConnection, PgPool};

use azit_core::user::UserId;

/// 같은 키로 처음 저장한 응답
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredResponse {
    pub status: u16,
    pub body: Value,
}

/// 멱등키 선점 결과
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    /// 처음 보는 키라서 이 트랜잭션이 선점함
    New,
    /// 같은 요청이 이미 처리됨
    Replay(StoredResponse),
    /// 같은 키로 다른 요청이 처리됨
    Mismatch,
}

/// 멱등키를 선점합니다. 돈을 움직이는 트랜잭션의 첫 단계로 불러야 합니다.
///
/// 같은 키를 쓰는 요청이 진행 중이면 그 트랜잭션이 끝날 때까지 기다립니다.
///
/// # Arguments
/// - `request_hash`: 요청을 구분하는 해시 (메서드·경로·본문)
/// - `retention_hours`: 이보다 오래된 같은 키는 지우고 새 요청으로 봅니다
pub async fn claim(
    conn: &mut PgConnection,
    user: UserId,
    key: &str,
    request_hash: &[u8],
    retention_hours: i32,
) -> Result<Claim, sqlx::Error> {
    sqlx::query!(
        "DELETE FROM idempotency_keys
         WHERE user_id = $1 AND key = $2 AND created_at < now() - make_interval(hours => $3)",
        user.0,
        key,
        retention_hours
    )
    .execute(&mut *conn)
    .await?;

    let inserted = sqlx::query!(
        "INSERT INTO idempotency_keys (user_id, key, request_hash)
         VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
        user.0,
        key,
        request_hash
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if inserted == 1 {
        return Ok(Claim::New);
    }

    let row = sqlx::query!(
        "SELECT request_hash, response_status, response_body
         FROM idempotency_keys
         WHERE user_id = $1 AND key = $2
         FOR UPDATE",
        user.0,
        key
    )
    .fetch_one(&mut *conn)
    .await?;
    if row.request_hash != request_hash {
        return Ok(Claim::Mismatch);
    }
    match (row.response_status, row.response_body) {
        (Some(status), Some(body)) => Ok(Claim::Replay(StoredResponse {
            status: u16::try_from(status).map_err(|err| sqlx::Error::Decode(err.into()))?,
            body,
        })),
        _ => Err(sqlx::Error::Protocol(
            "idempotency key has no stored response".to_owned(),
        )),
    }
}

/// 선점한 멱등키에 응답을 저장합니다. [`claim`]과 같은 트랜잭션에서 불러야 합니다.
pub async fn save_response(
    conn: &mut PgConnection,
    user: UserId,
    key: &str,
    response: &StoredResponse,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE idempotency_keys SET response_status = $3, response_body = $4
         WHERE user_id = $1 AND key = $2",
        user.0,
        key,
        i16::try_from(response.status).map_err(|err| sqlx::Error::Encode(err.into()))?,
        response.body
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// 보존 기간이 지난 멱등키를 지우고, 지운 개수를 돌려줍니다.
pub async fn purge_expired(pool: &PgPool, retention_hours: i32) -> Result<u64, sqlx::Error> {
    let result = sqlx::query!(
        "DELETE FROM idempotency_keys WHERE created_at < now() - make_interval(hours => $1)",
        retention_hours
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}
