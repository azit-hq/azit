use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::ToSchema;

use azit_db::settings as settings_db;
use azit_db::wallet;

use crate::auth::{Actor, parse_user_id};
use crate::error::{ApiError, ErrorBody};
use crate::idempotency::{self, IdempotencyKey};
use crate::routes::wallet::{ActAsHeader, IdempotencyKeyHeader, to_value};
use crate::settings;
use crate::state::AppState;

/// 관리자 쌀 조정 요청
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AdjustRequest {
    /// 조정할 유저의 Discord ID (문자열)
    pub user_id: String,
    /// 양수면 지급, 음수면 회수
    pub amount: i64,
}

/// 관리자 쌀 조정 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AdjustResponse {
    pub user_id: String,
    pub amount: i64,
    /// 조정 후 잔액
    pub balance: i64,
}

/// 운영 설정 한 줄
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SettingItem {
    #[schema(example = "checkin.bonus")]
    pub key: String,
    pub value: String,
    pub description: String,
    /// 마지막으로 바뀐 시각 (UTC)
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// 운영 설정 목록
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SettingsResponse {
    pub settings: Vec<SettingItem>,
}

/// 관리자가 운영 설정 전체를 키 순서로 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/admin/settings",
    tag = "admin",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = SettingsResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn list_settings(
    State(state): State<AppState>,
    Actor(admin): Actor,
) -> Result<Json<SettingsResponse>, ApiError> {
    let mut conn = state.pool.acquire().await?;
    if !settings::admin(&mut conn).await?.is_admin(admin) {
        tracing::warn!(user = admin.0, "non-admin tried to list settings");
        return Err(ApiError::FORBIDDEN);
    }
    let rows = settings_db::list_details(&mut conn).await?;
    Ok(Json(SettingsResponse {
        settings: rows
            .into_iter()
            .map(|s| SettingItem {
                key: s.key,
                value: s.value,
                description: s.description,
                updated_at: s.updated_at,
            })
            .collect(),
    }))
}

/// 관리자가 유저의 쌀을 지급하거나 회수합니다. 거래 내역에 관리자 조정으로 남습니다.
#[utoipa::path(
    post,
    path = "/v1/admin/wallet/adjust",
    tag = "admin",
    params(ActAsHeader, IdempotencyKeyHeader),
    request_body = AdjustRequest,
    responses(
        (status = 200, description = "성공", body = AdjustResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn adjust(
    State(state): State<AppState>,
    Actor(admin): Actor,
    key: IdempotencyKey,
    body: Bytes,
) -> Result<Response, ApiError> {
    let mut conn = state.pool.acquire().await?;
    if !settings::admin(&mut conn).await?.is_admin(admin) {
        tracing::warn!(user = admin.0, "non-admin tried an admin adjustment");
        return Err(ApiError::FORBIDDEN);
    }
    drop(conn);

    let req: AdjustRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::INVALID_REQUEST)?;
    let target = parse_user_id(&req.user_id).ok_or(ApiError::INVALID_REQUEST)?;

    let hash = idempotency::request_hash(ADJUST_ROUTE, &body);
    idempotency::run_once(
        &state,
        admin,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let entry = wallet::adjust(conn, target, req.amount).await?;
            tracing::info!(
                admin = admin.0,
                target = target.0,
                amount = req.amount,
                "admin adjusted a balance"
            );
            to_value(AdjustResponse {
                user_id: target.0.to_string(),
                amount: entry.amount,
                balance: entry.balance_after,
            })
        },
    )
    .await
}

const ADJUST_ROUTE: &str = "POST /v1/admin/wallet/adjust";
