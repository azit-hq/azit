use axum::Json;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;

use azit_core::user::UserId;
use azit_db::idempotency::{self, Claim, StoredResponse};

use crate::error::ApiError;
use crate::settings;
use crate::state::AppState;

/// 멱등키 헤더
pub const IDEMPOTENCY_KEY_HEADER: &str = "idempotency-key";

/// 저장된 응답을 다시 돌려줄 때 붙이는 헤더
pub const REPLAYED_HEADER: &str = "idempotent-replayed";

/// 멱등키 최대 길이
pub const MAX_KEY_LEN: usize = 255;

/// 돈이 움직이는 요청의 멱등키
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdempotencyKey(pub String);

impl<S: Send + Sync> FromRequestParts<S> for IdempotencyKey {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .headers
            .get(IDEMPOTENCY_KEY_HEADER)
            .and_then(|value| value.to_str().ok())
            .filter(|key| is_valid_key(key))
            .map(|key| IdempotencyKey(key.to_owned()))
            .ok_or(ApiError::IDEMPOTENCY_KEY_REQUIRED)
    }
}

/// 요청을 구분하는 해시를 만듭니다.
pub fn request_hash(route: &str, body: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(route.as_bytes());
    hasher.update([0]);
    hasher.update(body);
    hasher.finalize().to_vec()
}

/// 멱등키를 선점하고 `run`을 같은 트랜잭션에서 실행합니다.
///
/// 이미 처리한 요청이면 저장된 응답을 돌려줍니다. `run`이 실패하면 키도 함께 롤백되어
/// 같은 키로 다시 시도할 수 있습니다.
pub async fn run_once(
    state: &AppState,
    actor: UserId,
    key: &IdempotencyKey,
    request_hash: &[u8],
    run: impl AsyncFnOnce(&mut PgConnection) -> Result<Value, ApiError>,
) -> Result<Response, ApiError> {
    let mut tx = state.pool.begin().await?;
    let retention_hours = settings::idempotency(&mut tx).await?.retention_hours;
    match idempotency::claim(&mut tx, actor, &key.0, request_hash, retention_hours).await? {
        Claim::New => {}
        Claim::Replay(stored) => return Ok(replay(stored)),
        Claim::Mismatch => return Err(ApiError::IDEMPOTENCY_KEY_REUSED),
    }

    let body = run(&mut tx).await?;
    let stored = StoredResponse {
        status: StatusCode::OK.as_u16(),
        body,
    };
    idempotency::save_response(&mut tx, actor, &key.0, &stored).await?;
    tx.commit().await?;
    Ok(Json(stored.body).into_response())
}

fn is_valid_key(key: &str) -> bool {
    (1..=MAX_KEY_LEN).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
}

fn replay(stored: StoredResponse) -> Response {
    let status = StatusCode::from_u16(stored.status).unwrap_or(StatusCode::OK);
    let mut response = (status, Json(stored.body)).into_response();
    response
        .headers_mut()
        .insert(REPLAYED_HEADER, HeaderValue::from_static("true"));
    response
}
