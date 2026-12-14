use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::response::Response;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use azit_core::ledger::LedgerReason;
use azit_db::wallet::{self, LedgerRecord};

use crate::auth::{Actor, parse_user_id};
use crate::error::{ApiError, ErrorBody};
use crate::idempotency::{self, IdempotencyKey};
use crate::rng::OsSeededRng;
use crate::settings;
use crate::state::AppState;

/// 잔액 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct WalletResponse {
    /// Discord ID (문자열)
    pub user_id: String,
    pub balance: i64,
}

/// 거래 내역 조회 조건
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LedgerQuery {
    /// 없으면 운영 설정의 기본 개수, 최대 개수를 넘으면 최대 개수로 맞춥니다
    pub limit: Option<i64>,
    /// 이 ID보다 오래된 항목만 조회
    pub before: Option<i64>,
}

/// 거래 내역 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct LedgerResponse {
    pub entries: Vec<LedgerItem>,
    /// 다음 페이지를 조회할 때 `before`에 넣을 값 (없으면 마지막 페이지)
    pub next_before: Option<i64>,
}

/// 거래 내역 한 줄
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct LedgerItem {
    pub id: i64,
    pub amount: i64,
    pub balance_after: i64,
    pub reason: Reason,
    /// 같은 작업으로 생긴 항목끼리 공유하는 ID
    pub ref_id: Uuid,
    pub created_at: DateTime<Utc>,
}

/// 잔액이 바뀐 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Checkin,
    Transfer,
    GameBet,
    GamePayout,
    FishSale,
    FishingReward,
    RodEnhance,
    FishingUpgrade,
    BottleThrow,
    DuelStake,
    DuelPayout,
    FishTheft,
    AdminAdjust,
}

/// 출석 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CheckinResponse {
    /// 출석으로 인정된 날짜 (KST)
    pub date: NaiveDate,
    pub reward: i64,
    /// 보너스에 당첨됐는지
    pub bonus: bool,
    pub balance: i64,
}

/// 송금 요청
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct TransferRequest {
    /// 받는 쪽 Discord ID (문자열)
    pub to_user_id: String,
    pub amount: i64,
    /// 받는 쪽이 봇인지
    #[serde(default)]
    pub to_is_bot: bool,
}

/// 송금 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct TransferResponse {
    pub ref_id: Uuid,
    pub amount: i64,
    /// 송금 후 보낸 쪽 잔액
    pub balance: i64,
}

/// 행위 유저 헤더 (OpenAPI 문서용)
#[derive(IntoParams)]
#[into_params(parameter_in = Header)]
pub struct ActAsHeader {
    /// 봇이 대신 행동하는 유저의 Discord ID
    #[param(rename = "X-Azit-Act-As")]
    pub act_as: String,
}

/// 멱등키 헤더 (OpenAPI 문서용)
#[derive(IntoParams)]
#[into_params(parameter_in = Header)]
pub struct IdempotencyKeyHeader {
    /// 요청마다 고유한 키 (봇은 interaction ID)
    #[param(rename = "Idempotency-Key")]
    pub idempotency_key: String,
}

/// 내 잔액을 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/me/wallet",
    tag = "wallet",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = WalletResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_wallet(
    State(state): State<AppState>,
    Actor(user): Actor,
) -> Result<Json<WalletResponse>, ApiError> {
    let balance = wallet::balance(&state.pool, user).await?;
    Ok(Json(WalletResponse {
        user_id: user.0.to_string(),
        balance,
    }))
}

/// 내 거래 내역을 최신순으로 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/me/ledger",
    tag = "wallet",
    params(ActAsHeader, LedgerQuery),
    responses(
        (status = 200, description = "성공", body = LedgerResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_ledger(
    State(state): State<AppState>,
    Actor(user): Actor,
    query: Result<Query<LedgerQuery>, QueryRejection>,
) -> Result<Json<LedgerResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::INVALID_REQUEST)?;
    let mut conn = state.pool.acquire().await?;
    let limit = settings::ledger(&mut conn).await?.page_size(query.limit);
    drop(conn);

    let records = wallet::ledger_page(&state.pool, user, query.before, limit).await?;
    let next_before = match records.last() {
        Some(last) if records.len() as i64 == limit => Some(last.id),
        _ => None,
    };
    Ok(Json(LedgerResponse {
        entries: records.iter().map(ledger_item).collect(),
        next_before,
    }))
}

/// 오늘 출석하고 보상을 받습니다.
#[utoipa::path(
    post,
    path = "/v1/me/checkin",
    tag = "wallet",
    params(ActAsHeader, IdempotencyKeyHeader),
    responses(
        (status = 200, description = "성공", body = CheckinResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn checkin(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    body: Bytes,
) -> Result<Response, ApiError> {
    let hash = idempotency::request_hash(CHECKIN_ROUTE, &body);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let mut rng = OsSeededRng::new();
            let settings = settings::checkin(conn).await?;
            let result = wallet::checkin(conn, user, Utc::now(), &settings, &mut rng).await?;
            to_value(CheckinResponse {
                date: result.date,
                reward: result.entry.amount,
                bonus: result.bonus,
                balance: result.entry.balance_after,
            })
        },
    )
    .await
}

/// 다른 유저에게 송금합니다.
#[utoipa::path(
    post,
    path = "/v1/transfers",
    tag = "wallet",
    params(ActAsHeader, IdempotencyKeyHeader),
    request_body = TransferRequest,
    responses(
        (status = 200, description = "성공", body = TransferResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn transfer(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    body: Bytes,
) -> Result<Response, ApiError> {
    let req: TransferRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::INVALID_REQUEST)?;
    let to = parse_user_id(&req.to_user_id).ok_or(ApiError::INVALID_REQUEST)?;

    let hash = idempotency::request_hash(TRANSFER_ROUTE, &body);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let limits = settings::transfer(conn).await?.limits;
            let record =
                wallet::transfer(conn, user, to, req.amount, req.to_is_bot, &limits).await?;
            to_value(TransferResponse {
                ref_id: record.ref_id,
                amount: req.amount,
                balance: record.entries.from.balance_after,
            })
        },
    )
    .await
}

const CHECKIN_ROUTE: &str = "POST /v1/me/checkin";
const TRANSFER_ROUTE: &str = "POST /v1/transfers";

fn ledger_item(record: &LedgerRecord) -> LedgerItem {
    LedgerItem {
        id: record.id,
        amount: record.entry.amount,
        balance_after: record.entry.balance_after,
        reason: match record.entry.reason {
            LedgerReason::Checkin => Reason::Checkin,
            LedgerReason::Transfer => Reason::Transfer,
            LedgerReason::GameBet => Reason::GameBet,
            LedgerReason::GamePayout => Reason::GamePayout,
            LedgerReason::FishSale => Reason::FishSale,
            LedgerReason::FishingReward => Reason::FishingReward,
            LedgerReason::RodEnhance => Reason::RodEnhance,
            LedgerReason::FishingUpgrade => Reason::FishingUpgrade,
            LedgerReason::BottleThrow => Reason::BottleThrow,
            LedgerReason::DuelStake => Reason::DuelStake,
            LedgerReason::DuelPayout => Reason::DuelPayout,
            LedgerReason::FishTheft => Reason::FishTheft,
            LedgerReason::AdminAdjust => Reason::AdminAdjust,
        },
        ref_id: record.ref_id,
        created_at: record.created_at,
    }
}

pub(crate) fn to_value(response: impl Serialize) -> Result<Value, ApiError> {
    serde_json::to_value(response).map_err(|err| {
        tracing::error!(error = %err, "failed to serialize response");
        ApiError::INTERNAL
    })
}
