use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use azit_db::fishing_social::{self, Duel, DuelStatus};

use crate::auth::{Actor, parse_user_id};
use crate::error::{ApiError, ErrorBody};
use crate::idempotency::{self, IdempotencyKey};
use crate::routes::wallet::{ActAsHeader, IdempotencyKeyHeader, to_value};
use crate::settings;
use crate::state::AppState;

/// 병 편지 던지기 요청
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct BottleRequest {
    pub message: String,
}

/// 던진 병 편지
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct BottleResponse {
    pub id: i64,
    pub cost: i64,
    pub balance: i64,
}

/// 대결 신청 요청
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChallengeRequest {
    /// 상대 Discord ID (문자열)
    pub opponent_id: String,
    /// 각자 거는 판돈 (0이면 판돈 없는 대결)
    pub stake: i64,
}

/// 대결 상태
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DuelState {
    Pending,
    Active,
    Settled,
    Declined,
    Expired,
}

/// 낚시 대결
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DuelResponse {
    pub id: Uuid,
    pub challenger_id: String,
    pub opponent_id: String,
    pub stake: i64,
    /// 한 사람이 던질 수 있는 횟수
    pub casts: i32,
    pub status: DuelState,
    pub challenger_score: i64,
    pub opponent_score: i64,
    pub challenger_casts: i32,
    pub opponent_casts: i32,
    /// 무승부면 None
    pub winner_id: Option<String>,
    pub accept_by: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
}

/// 내 최근 대결 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct LatestDuelResponse {
    pub duel: Option<DuelResponse>,
}

/// 병 편지 목록 조회 조건
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct BottleListQuery {
    /// 1~50, 기본 20
    pub limit: Option<i64>,
}

/// 내가 띄웠거나 건진 병 편지
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct BottleView {
    pub id: i64,
    pub thrower_id: String,
    pub message: String,
    pub thrown_at: DateTime<Utc>,
    pub found_by: Option<String>,
    pub found_at: Option<DateTime<Utc>>,
}

/// 병 편지 목록 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct BottleListResponse {
    pub bottles: Vec<BottleView>,
}

/// 내가 띄운 편지와 건진 편지를 최근 순으로 조회합니다. 내용은 봇이 본인에게만 보여 줍니다.
#[utoipa::path(
    get,
    path = "/v1/fishing/bottles",
    tag = "fishing",
    params(ActAsHeader, BottleListQuery),
    responses(
        (status = 200, description = "성공", body = BottleListResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn list_bottles(
    State(state): State<AppState>,
    Actor(user): Actor,
    query: Result<Query<BottleListQuery>, QueryRejection>,
) -> Result<Json<BottleListResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::INVALID_REQUEST)?;
    let limit = query
        .limit
        .unwrap_or(DEFAULT_BOTTLE_LIMIT)
        .clamp(1, MAX_BOTTLE_LIMIT);
    let mut conn = state.pool.acquire().await?;
    let bottles = fishing_social::my_bottles(&mut conn, user, limit).await?;
    Ok(Json(BottleListResponse {
        bottles: bottles
            .into_iter()
            .map(|bottle| BottleView {
                id: bottle.id,
                thrower_id: bottle.thrower_id.0.to_string(),
                message: bottle.message,
                thrown_at: bottle.thrown_at,
                found_by: bottle.found_by.map(|user| user.0.to_string()),
                found_at: bottle.found_at,
            })
            .collect(),
    }))
}

/// 병 편지를 바다에 던집니다. 다른 사람이 낚시하다 건질 수 있습니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/bottles",
    tag = "fishing",
    params(ActAsHeader, IdempotencyKeyHeader),
    request_body = BottleRequest,
    responses(
        (status = 200, description = "성공", body = BottleResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn throw_bottle(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    body: Bytes,
) -> Result<Response, ApiError> {
    let req: BottleRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::INVALID_REQUEST)?;
    let hash = idempotency::request_hash("POST /v1/fishing/bottles", &body);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let settings = settings::fishing(conn).await?;
            let bottle = fishing_social::throw_bottle(conn, user, &req.message, &settings).await?;
            to_value(BottleResponse {
                id: bottle.id,
                cost: bottle.cost,
                balance: bottle.balance,
            })
        },
    )
    .await
}

/// 병 편지를 지웁니다. 봇이 관리 권한을 확인한 뒤에만 부릅니다.
#[utoipa::path(
    delete,
    path = "/v1/fishing/bottles/{id}",
    tag = "fishing",
    params(ActAsHeader, ("id" = i64, Path, description = "병 편지 ID")),
    responses(
        (status = 204, description = "지움"),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn delete_bottle(
    State(state): State<AppState>,
    Actor(_): Actor,
    id: Result<Path<i64>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::INVALID_REQUEST)?;
    let mut tx = state.pool.begin().await?;
    fishing_social::delete_bottle(&mut tx, id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// 낚시 대결을 신청합니다. 판돈은 상대가 수락할 때 양쪽에서 떼어 둡니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/duels",
    tag = "fishing",
    params(ActAsHeader, IdempotencyKeyHeader),
    request_body = ChallengeRequest,
    responses(
        (status = 200, description = "성공", body = DuelResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn challenge(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    body: Bytes,
) -> Result<Response, ApiError> {
    let req: ChallengeRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::INVALID_REQUEST)?;
    let opponent = parse_user_id(&req.opponent_id).ok_or(ApiError::INVALID_REQUEST)?;
    let hash = idempotency::request_hash("POST /v1/fishing/duels", &body);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let settings = settings::fishing(conn).await?;
            let duel =
                fishing_social::challenge(conn, user, opponent, req.stake, Utc::now(), &settings)
                    .await?;
            to_value(duel_response(duel))
        },
    )
    .await
}

/// 받은 대결을 수락합니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/duels/{duel_id}/accept",
    tag = "fishing",
    params(
        ActAsHeader,
        IdempotencyKeyHeader,
        ("duel_id" = Uuid, Path, description = "대결 ID")
    ),
    responses(
        (status = 200, description = "성공", body = DuelResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn accept(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    duel_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Response, ApiError> {
    let Path(duel_id) = duel_id.map_err(|_| ApiError::INVALID_REQUEST)?;
    let route = format!("POST /v1/fishing/duels/{duel_id}/accept");
    let hash = idempotency::request_hash(&route, &[]);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let settings = settings::fishing(conn).await?;
            let duel = fishing_social::accept(conn, user, duel_id, Utc::now(), &settings).await?;
            to_value(duel_response(duel))
        },
    )
    .await
}

/// 대결을 거절하거나 신청을 취소합니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/duels/{duel_id}/decline",
    tag = "fishing",
    params(ActAsHeader, ("duel_id" = Uuid, Path, description = "대결 ID")),
    responses(
        (status = 200, description = "성공", body = DuelResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn decline(
    State(state): State<AppState>,
    Actor(user): Actor,
    duel_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<DuelResponse>, ApiError> {
    let Path(duel_id) = duel_id.map_err(|_| ApiError::INVALID_REQUEST)?;
    let mut tx = state.pool.begin().await?;
    let duel = fishing_social::decline(&mut tx, user, duel_id).await?;
    tx.commit().await?;
    Ok(Json(duel_response(duel)))
}

/// 내 최근 대결을 조회합니다. 끝날 때가 된 대결은 이때 정산합니다.
#[utoipa::path(
    get,
    path = "/v1/fishing/duels/latest",
    tag = "fishing",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = LatestDuelResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn latest_duel(
    State(state): State<AppState>,
    Actor(user): Actor,
) -> Result<Json<LatestDuelResponse>, ApiError> {
    let mut tx = state.pool.begin().await?;
    let duel = fishing_social::latest_duel(&mut tx, user, Utc::now()).await?;
    tx.commit().await?;
    Ok(Json(LatestDuelResponse {
        duel: duel.map(duel_response),
    }))
}

fn duel_response(duel: Duel) -> DuelResponse {
    DuelResponse {
        id: duel.id,
        challenger_id: duel.challenger_id.0.to_string(),
        opponent_id: duel.opponent_id.0.to_string(),
        stake: duel.stake,
        casts: duel.casts,
        status: match duel.status {
            DuelStatus::Pending => DuelState::Pending,
            DuelStatus::Active => DuelState::Active,
            DuelStatus::Settled => DuelState::Settled,
            DuelStatus::Declined => DuelState::Declined,
            DuelStatus::Expired => DuelState::Expired,
        },
        challenger_score: duel.challenger_score,
        opponent_score: duel.opponent_score,
        challenger_casts: duel.challenger_casts,
        opponent_casts: duel.opponent_casts,
        winner_id: duel.winner_id.map(|id| id.0.to_string()),
        accept_by: duel.accept_by,
        ends_at: duel.ends_at,
    }
}

const DEFAULT_BOTTLE_LIMIT: i64 = 20;
const MAX_BOTTLE_LIMIT: i64 = 50;
