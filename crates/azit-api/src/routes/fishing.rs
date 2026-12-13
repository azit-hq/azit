use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::response::Response;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use azit_core::fishing::{GRADE_COUNT, Grade, ReelOutcome, SpeciesId, fish_value, grade_odds_ppm};
use azit_core::fishing_economy::{
    current_tier, enhance_cost, enhance_success_bps, sale_parts, sale_preview,
};
use azit_core::fishing_sale::{self, SaleRule};
use azit_core::fishing_settings::FishingSettings;
use azit_core::user::UserId;
use azit_db::fishing::{self, CaughtFish, FishError, FishStack, FoundBottle, SpeciesInfo};
use azit_db::fishing_shop::{self, SellTarget, Upgrade};

use crate::auth::Actor;
use crate::error::{ApiError, ErrorBody};
use crate::idempotency::{self, IdempotencyKey};
use crate::rng::OsSeededRng;
use crate::routes::wallet::{ActAsHeader, IdempotencyKeyHeader, to_value};
use crate::settings;
use crate::state::AppState;

/// 어종
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SpeciesView {
    pub id: i64,
    pub name: String,
    pub description: String,
    /// `common`, `uncommon`, `rare`, `epic`, `legendary`, `mythic`
    pub grade: String,
    /// 낚시터 key
    pub spot: String,
    /// 최소 길이 (0.1cm)
    pub min_length: i32,
    /// 최대 길이 (0.1cm)
    pub max_length: i32,
    pub is_variant: bool,
    pub is_junk: bool,
    /// 잡으면 보관함에 들어가지 않고 가치만큼 쌀을 뺏어 가는지
    pub steals: bool,
}

/// 낚싯대 던지기 요청
#[derive(Debug, Default, Serialize, Deserialize, ToSchema)]
pub struct CastRequest {
    /// 낚시터 key (없으면 기본 낚시터)
    pub spot: Option<String>,
}

/// 던진 낚싯대
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CastResponse {
    pub cast_id: Uuid,
    pub spot_name: String,
    pub rod_level: u32,
    /// 처음 낚시해서 +0 낚싯대를 받았는지
    pub rod_granted: bool,
    /// 입질까지 기다릴 시간 (밀리초)
    pub wait_ms: i64,
    /// 입질 화면이 뜬 뒤 챔질할 수 있는 시간 (밀리초)
    pub window_ms: i64,
    pub bite_at: DateTime<Utc>,
    /// 대결에 기록되는 낚시면 그 대결 ID
    pub duel_id: Option<Uuid>,
}

/// 입질 표시 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ShownResponse {
    /// 챔질 시간이 흐르기 시작한 시각
    pub shown_at: DateTime<Utc>,
}

/// 챔질 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    TooEarly,
    Caught,
    Missed,
}

/// 낚아 올린 물고기
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CaughtView {
    pub species: SpeciesView,
    /// 길이 (0.1cm)
    pub length: i32,
    pub value: i64,
    pub first_catch: bool,
    pub personal_record: bool,
    pub server_record: bool,
    pub first_catch_bonus: i64,
    pub todays_fish_bonus: i64,
    /// 쌀을 뺏어 가는 물고기에게 뺏긴 금액
    pub stolen: i64,
    /// 지금 이 한 마리만 팔면 받는 금액 (오늘 판매 체감 적용, 보관함에 안 들어가면 0)
    pub sale_value: i64,
    /// 지금 팔면 가치가 체감 구간에 어떻게 나뉘는지 (보관함에 안 들어가면 빈 목록)
    pub sale_parts: Vec<SalePartView>,
    /// 채널에 알릴 만한지
    pub announce: bool,
}

/// 함께 건진 병 편지
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct BottleView {
    pub id: i64,
    /// 던진 사람 Discord ID (문자열)
    pub thrower_id: String,
    pub message: String,
    /// 병에 들어 있던 보상
    pub gift: i64,
}

/// 챔질 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ReelResponse {
    pub outcome: Outcome,
    pub fish: Option<CaughtView>,
    pub bottle: Option<BottleView>,
    pub duel_id: Option<Uuid>,
    /// 보상을 받았으면 받은 뒤 잔액
    pub balance: Option<i64>,
    /// 오늘 판매 체감 상태
    pub sale: SaleStatusView,
}

/// 보관함의 물고기 한 묶음
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct StackView {
    pub species: SpeciesView,
    /// 길이 (0.1cm)
    pub length: i32,
    pub quantity: i64,
    /// 한 마리 가치 (판매 체감 전)
    pub value: i64,
    /// 지금 이 묶음에서 한 마리만 팔면 받는 금액 (오늘 판매 체감 적용)
    pub sale_value: i64,
}

/// 다음 강화 정보
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct EnhanceInfo {
    pub cost: i64,
    /// 성공 확률 (bps)
    pub success_bps: u32,
    /// 실패하면 한 단계 내려가는지
    pub drops_on_failure: bool,
}

/// 보관함 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct StorageResponse {
    pub level: u32,
    pub name: String,
    pub capacity: i64,
    pub held: i64,
    /// 다음 단계 비용 (최고 단계면 None)
    pub next_upgrade_cost: Option<i64>,
    /// 낚싯대 강화 단계 (아직 낚싯대가 없으면 None)
    pub rod_level: Option<u32>,
    /// 최고 단계면 None
    pub next_enhance: Option<EnhanceInfo>,
    /// 오늘 판매 체감 상태
    pub sale: SaleStatusView,
    /// 지금 전부 팔면 받는 금액 (오늘 판매 체감 적용)
    pub sell_all_value: i64,
    /// 지금 전부 팔면 가치가 체감 구간에 어떻게 나뉘는지
    pub sell_all_parts: Vec<SalePartView>,
    pub stacks: Vec<StackView>,
}

/// 오늘 판매 체감 상태
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SaleStatusView {
    /// 오늘 판매한 가치 합계 (체감 전)
    pub sold_today: i64,
    /// 다음에 파는 물고기가 받는 비율 (bps)
    pub current_bps: u32,
    pub tiers: Vec<SaleTierView>,
    /// 판매 합계가 초기화되는 시각
    pub resets_at: DateTime<Utc>,
}

/// 판매 가치 중 한 체감 구간에 들어간 몫
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SalePartView {
    /// 이 구간에 들어간 가치 (체감 전)
    pub raw: i64,
    /// 받는 비율 (bps)
    pub bps: u32,
}

/// 판매 요청
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SellRequest {
    /// 보관함 전부
    All,
    /// 판매 계획에서 본 그대로 기준에 맞는 물고기 전부
    Rule {
        rule: SaleRuleBody,
        /// 판매 계획 응답의 `token`
        token: String,
    },
    /// 한 묶음에서 정한 수만큼
    Stack {
        species_id: i64,
        length: i32,
        quantity: i64,
    },
}

/// 기준으로 한 번에 파는 규칙
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SaleRuleBody {
    /// 팔 등급 (예: `["common", "uncommon"]`)
    pub grades: Vec<String>,
    /// 한 마리 가치가 이 값 이하인 것만
    #[serde(default)]
    pub max_value: Option<i64>,
    /// 어종마다 제일 긴 1마리는 남기는지
    #[serde(default)]
    pub keep_best: bool,
}

/// 판매 계획 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SalePlanResponse {
    /// 보관함에 있는 등급별 묶음 (그 등급을 넣으면 팔릴 수와 가치)
    pub grades: Vec<SaleGradeView>,
    /// 기준에는 맞지만 어종별 제일 긴 1마리라서 남기는 수
    pub protected: i64,
    pub count: i64,
    /// 체감 전 가치 합계
    pub raw: i64,
    /// 지금 팔면 받는 금액
    pub payout: i64,
    pub parts: Vec<SalePartView>,
    pub sale: SaleStatusView,
    /// 판매 요청에 그대로 넣는 표식. 그사이 보관함이 바뀌면 판매가 거절됩니다.
    pub token: String,
}

/// 판매 계획의 등급 한 줄
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SaleGradeView {
    pub grade: String,
    /// 규칙에 들어 있는 등급인지
    pub included: bool,
    pub count: i64,
    /// 체감 전 가치 합계
    pub raw: i64,
}

/// 판매 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SellResponse {
    pub sold: i64,
    /// 체감 전 가치 합계
    pub raw: i64,
    pub payout: i64,
    pub balance: i64,
    /// 이번 판매 가치가 체감 구간에 어떻게 나뉘었는지
    pub parts: Vec<SalePartView>,
    /// 판매 뒤 오늘 판매 체감 상태
    pub sale: SaleStatusView,
}

/// 업그레이드·구매 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct UpgradeResponse {
    pub level: u32,
    pub cost: i64,
    pub balance: i64,
}

/// 낚싯대 강화 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct EnhanceResponse {
    pub from_level: u32,
    pub to_level: u32,
    pub success: bool,
    pub cost: i64,
    pub balance: i64,
}

/// 수족관의 물고기
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AquariumFishView {
    pub id: i64,
    pub species: SpeciesView,
    pub length: i32,
    pub placed_at: DateTime<Utc>,
}

/// 수족관 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AquariumResponse {
    pub level: u32,
    pub slots: i64,
    /// 다음 칸 비용 (더 늘릴 수 없으면 None)
    pub next_expand_cost: Option<i64>,
    pub fish: Vec<AquariumFishView>,
}

/// 수족관에 넣을 물고기
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AquariumPutRequest {
    pub species_id: i64,
    pub length: i32,
}

/// 수족관 칸
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AquariumSlotResponse {
    pub id: i64,
}

/// 낚시터
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SpotView {
    pub key: String,
    pub name: String,
    pub unlock_cost: i64,
    pub unlocked: bool,
}

/// 낚시터 목록 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SpotsResponse {
    pub spots: Vec<SpotView>,
}

/// 도감 한 줄
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DexView {
    pub species: SpeciesView,
    /// 내가 잡은 수 (못 잡았으면 0)
    pub caught_count: i64,
    pub max_length: Option<i32>,
    pub first_caught_at: Option<DateTime<Utc>>,
    pub server_count: i64,
    /// 처음 잡은 사람 Discord ID (문자열)
    pub first_discoverer: Option<String>,
}

/// 도감 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DexResponse {
    /// 내가 잡은 어종 수
    pub discovered: usize,
    pub total: usize,
    pub entries: Vec<DexView>,
}

/// 랭킹 조회 조건
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RankingQuery {
    /// 1~50, 기본 10
    pub limit: Option<i64>,
}

/// 랭킹 한 줄
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct RankingView {
    pub user_id: String,
    pub max_length: i32,
    pub caught_at: DateTime<Utc>,
}

/// 어종별 최대 길이 랭킹 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct RankingResponse {
    pub species: SpeciesView,
    pub entries: Vec<RankingView>,
}

/// 사람과 값 한 쌍 (기록 보유자)
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct RecordHolder {
    pub user_id: String,
    /// 길이(0.1cm) 또는 마리 수
    pub value: i64,
}

/// 어종 정보 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SpeciesStatsResponse {
    pub species: SpeciesView,
    /// 가장 짧을 때 가치
    pub min_value: i64,
    /// 가장 길 때 가치
    pub max_value: i64,
    pub server_count: i64,
    pub my_count: i64,
    pub first_discoverer: Option<String>,
    pub most_caught: Option<RecordHolder>,
    pub longest: Option<RecordHolder>,
    pub shortest: Option<RecordHolder>,
}

/// 확률 안내 조회 조건
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct OddsQuery {
    /// 낚시터 key (없으면 기본 낚시터)
    pub spot: Option<String>,
}

/// 등급 하나가 나올 확률
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct GradeOddsView {
    /// `common`, `uncommon`, `rare`, `epic`, `legendary`, `mythic`
    pub grade: String,
    /// 확률 (ppm, 1,000,000 = 100%)
    pub ppm: u64,
}

/// 낚시 확률 안내 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct FishingOddsResponse {
    pub spot_name: String,
    /// 확률에 반영한 낚싯대 단계 (낚싯대가 없으면 0)
    pub rod_level: u32,
    /// 낚싯대 1단계당 희귀 이상 가중치 증가율 (bps)
    pub rod_rare_bonus_bps: u32,
    /// 이 낚시터에서 나오는 등급만 들어 있습니다.
    pub grades: Vec<GradeOddsView>,
    /// 변종이 있는 어종이 변종으로 바뀔 확률 (bps)
    pub variant_bps: u32,
    /// 병 편지를 함께 건질 확률 (bps)
    pub bottle_catch_bps: u32,
    /// 최고 단계면 None
    pub next_enhance: Option<EnhanceInfo>,
    /// 하루 판매 체감 구간
    pub sale_tiers: Vec<SaleTierView>,
}

/// 하루 판매 체감 구간 하나
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SaleTierView {
    /// 오늘 판 가치(체감 전)가 이 값까지인 구간 (마지막 구간은 None)
    pub up_to: Option<i64>,
    /// 받는 비율 (bps)
    pub bps: u32,
}

/// 오늘의 물고기 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct TodayResponse {
    pub species: Option<SpeciesView>,
    /// 그날 처음 잡으면 받는 보너스
    pub bonus: i64,
    /// 오늘 이미 잡아 보너스를 받았는지
    pub caught: bool,
}

/// 낚싯대를 던집니다. 결과는 서버가 지금 정하고, `wait_ms` 뒤에 입질이 옵니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/casts",
    tag = "fishing",
    params(ActAsHeader, IdempotencyKeyHeader),
    request_body = CastRequest,
    responses(
        (status = 200, description = "성공", body = CastResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn cast(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    body: Bytes,
) -> Result<Response, ApiError> {
    let req: CastRequest = if body.is_empty() {
        CastRequest::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| ApiError::INVALID_REQUEST)?
    };
    let hash = idempotency::request_hash("POST /v1/fishing/casts", &body);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let settings = settings::fishing(conn).await?;
            let mut rng = OsSeededRng::new();
            let spot = req.spot.as_deref();
            let cast =
                fishing::start_cast(conn, user, spot, Utc::now(), &settings, &mut rng).await?;
            to_value(CastResponse {
                cast_id: cast.cast_id,
                spot_name: cast.spot_name,
                rod_level: cast.rod_level,
                rod_granted: cast.rod_granted,
                wait_ms: cast.wait_ms,
                window_ms: cast.window_ms,
                bite_at: cast.bite_at,
                duel_id: cast.duel_id,
            })
        },
    )
    .await
}

/// 입질 화면을 띄웠다고 알립니다. 이 시각부터 챔질 시간이 흐릅니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/casts/{cast_id}/shown",
    tag = "fishing",
    params(ActAsHeader, ("cast_id" = Uuid, Path, description = "낚시 ID")),
    responses(
        (status = 200, description = "성공", body = ShownResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn shown(
    State(state): State<AppState>,
    Actor(user): Actor,
    cast_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<ShownResponse>, ApiError> {
    let Path(cast_id) = cast_id.map_err(|_| ApiError::INVALID_REQUEST)?;
    let mut tx = state.pool.begin().await?;
    let shown_at = fishing::mark_shown(&mut tx, user, cast_id, Utc::now()).await?;
    tx.commit().await?;
    Ok(Json(ShownResponse { shown_at }))
}

/// 챔질합니다. 서버 시각으로 판정합니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/casts/{cast_id}/reel",
    tag = "fishing",
    params(
        ActAsHeader,
        IdempotencyKeyHeader,
        ("cast_id" = Uuid, Path, description = "낚시 ID")
    ),
    responses(
        (status = 200, description = "성공", body = ReelResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn reel(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    cast_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Response, ApiError> {
    let Path(cast_id) = cast_id.map_err(|_| ApiError::INVALID_REQUEST)?;
    let route = format!("POST /v1/fishing/casts/{cast_id}/reel");
    let hash = idempotency::request_hash(&route, &[]);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let now = Utc::now();
            let settings = settings::fishing(conn).await?;
            let (day, resets_at) = settings::day_bounds(conn, now).await?;
            let reel = fishing::reel(conn, user, cast_id, now, day, &settings).await?;
            let sold_today = fishing_shop::sold_today(conn, user, day).await?;
            to_value(ReelResponse {
                outcome: match reel.outcome {
                    ReelOutcome::TooEarly => Outcome::TooEarly,
                    ReelOutcome::Caught => Outcome::Caught,
                    ReelOutcome::Missed => Outcome::Missed,
                },
                fish: reel
                    .fish
                    .map(|fish| caught_view(fish, sold_today, &settings)),
                bottle: reel.bottle.map(bottle_view),
                duel_id: reel.duel_id,
                balance: reel.balance,
                sale: sale_status(sold_today, resets_at, &settings),
            })
        },
    )
    .await
}

/// 내 보관함과 낚싯대를 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/fishing/storage",
    tag = "fishing",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = StorageResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_storage(
    State(state): State<AppState>,
    Actor(user): Actor,
) -> Result<Json<StorageResponse>, ApiError> {
    let mut conn = state.pool.acquire().await?;
    let settings = settings::fishing(&mut conn).await?;
    let (day, resets_at) = settings::day_bounds(&mut conn, Utc::now()).await?;
    let sold_today = fishing_shop::sold_today(&mut conn, user, day).await?;
    drop(conn);
    let storage = fishing::storage(&state.pool, user, &settings).await?;
    let total = storage
        .stacks
        .iter()
        .try_fold(0_i64, |sum, s| {
            s.value.checked_mul(s.quantity)?.checked_add(sum)
        })
        .ok_or(FishError::Overflow)?;
    Ok(Json(StorageResponse {
        level: storage.level,
        name: storage.name,
        capacity: storage.capacity,
        held: storage.held,
        next_upgrade_cost: level_cost(&settings.storage_costs, storage.level),
        rod_level: storage.rod_level,
        next_enhance: next_enhance(storage.rod_level.unwrap_or(0), &settings),
        sale: sale_status(sold_today, resets_at, &settings),
        sell_all_value: sale_value(total, sold_today, &settings),
        sell_all_parts: part_views(total, sold_today, &settings),
        stacks: storage
            .stacks
            .into_iter()
            .map(|stack| stack_view(stack, sold_today, &settings))
            .collect(),
    }))
}

/// 기준을 지금 보관함에 적용해 무엇을 얼마에 파는지 봅니다. 돈은 움직이지 않습니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/sell/plan",
    tag = "fishing",
    params(ActAsHeader),
    request_body = SaleRuleBody,
    responses(
        (status = 200, description = "성공", body = SalePlanResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn plan_sale(
    State(state): State<AppState>,
    Actor(user): Actor,
    body: Bytes,
) -> Result<Json<SalePlanResponse>, ApiError> {
    let req: SaleRuleBody = serde_json::from_slice(&body).map_err(|_| ApiError::INVALID_REQUEST)?;
    let rule = sale_rule(&req)?;
    let mut conn = state.pool.acquire().await?;
    let settings = settings::fishing(&mut conn).await?;
    let (day, resets_at) = settings::day_bounds(&mut conn, Utc::now()).await?;
    drop(conn);
    let found = fishing_shop::plan_rule_sale(&state.pool, user, &rule, day, &settings).await?;
    let every_grade = SaleRule {
        grades: [true; GRADE_COUNT],
        ..rule
    };
    let all = fishing_sale::plan_sale(&found.candidates, &every_grade);
    let mut groups: Vec<SaleGradeView> = Vec::new();
    for grade in Grade::ALL {
        let picks = all
            .picks
            .iter()
            .filter(|pick| found.candidates[pick.index].grade == grade);
        let (mut count, mut raw) = (0_i64, 0_i64);
        for pick in picks {
            count += pick.quantity;
            raw = found.candidates[pick.index]
                .value
                .checked_mul(pick.quantity)
                .and_then(|value| raw.checked_add(value))
                .ok_or(FishError::Overflow)?;
        }
        if count > 0 {
            groups.push(SaleGradeView {
                grade: grade.key().to_owned(),
                included: rule.grades[grade.index()],
                count,
                raw,
            });
        }
    }
    let (count, raw) = found
        .plan
        .picks
        .iter()
        .try_fold((0_i64, 0_i64), |(n, sum), pick| {
            let value = found.candidates[pick.index]
                .value
                .checked_mul(pick.quantity)?;
            Some((n + pick.quantity, sum.checked_add(value)?))
        })
        .ok_or(FishError::Overflow)?;
    Ok(Json(SalePlanResponse {
        grades: groups,
        protected: found.plan.protected,
        count,
        raw,
        payout: sale_value(raw, found.sold_before, &settings),
        parts: part_views(raw, found.sold_before, &settings),
        sale: sale_status(found.sold_before, resets_at, &settings),
        token: format!("{:016x}", found.token),
    }))
}

/// 물고기를 팝니다. 하루 판매액이 많을수록 받는 돈이 줄어듭니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/sell",
    tag = "fishing",
    params(ActAsHeader, IdempotencyKeyHeader),
    request_body = SellRequest,
    responses(
        (status = 200, description = "성공", body = SellResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn sell(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    body: Bytes,
) -> Result<Response, ApiError> {
    let req: SellRequest = serde_json::from_slice(&body).map_err(|_| ApiError::INVALID_REQUEST)?;
    let target = match req {
        SellRequest::All => SellTarget::All,
        SellRequest::Rule { rule, token } => SellTarget::Rule {
            rule: sale_rule(&rule)?,
            token: u64::from_str_radix(&token, 16).map_err(|_| ApiError::INVALID_REQUEST)?,
        },
        SellRequest::Stack {
            species_id,
            length,
            quantity,
        } => SellTarget::Stack {
            species: SpeciesId(species_id),
            length,
            quantity,
        },
    };
    let hash = idempotency::request_hash("POST /v1/fishing/sell", &body);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let settings = settings::fishing(conn).await?;
            let (day, resets_at) = settings::day_bounds(conn, Utc::now()).await?;
            let sale = fishing_shop::sell(conn, user, target, day, &settings).await?;
            to_value(SellResponse {
                sold: sale.sold,
                raw: sale.raw,
                payout: sale.payout,
                balance: sale.balance,
                parts: part_views(sale.raw, sale.sold_today - sale.raw, &settings),
                sale: sale_status(sale.sold_today, resets_at, &settings),
            })
        },
    )
    .await
}

/// 보관함을 다음 단계로 올립니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/storage/upgrade",
    tag = "fishing",
    params(ActAsHeader, IdempotencyKeyHeader),
    responses(
        (status = 200, description = "성공", body = UpgradeResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn upgrade_storage(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
) -> Result<Response, ApiError> {
    let hash = idempotency::request_hash("POST /v1/fishing/storage/upgrade", &[]);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let settings = settings::fishing(conn).await?;
            let upgrade = fishing_shop::upgrade_storage(conn, user, &settings).await?;
            to_value(upgrade_response(upgrade))
        },
    )
    .await
}

/// 낚싯대를 강화합니다. 정해 둔 단계부터는 실패하면 한 단계 내려갑니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/rod/enhance",
    tag = "fishing",
    params(ActAsHeader, IdempotencyKeyHeader),
    responses(
        (status = 200, description = "성공", body = EnhanceResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn enhance_rod(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
) -> Result<Response, ApiError> {
    let hash = idempotency::request_hash("POST /v1/fishing/rod/enhance", &[]);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let settings = settings::fishing(conn).await?;
            let mut rng = OsSeededRng::new();
            let result = fishing_shop::enhance_rod(conn, user, &settings, &mut rng).await?;
            to_value(EnhanceResponse {
                from_level: result.from_level,
                to_level: result.to_level,
                success: result.success,
                cost: result.cost,
                balance: result.balance,
            })
        },
    )
    .await
}

/// 내 수족관을 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/fishing/aquarium",
    tag = "fishing",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = AquariumResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_aquarium(
    State(state): State<AppState>,
    Actor(user): Actor,
) -> Result<Json<AquariumResponse>, ApiError> {
    let settings = load_settings(&state).await?;
    let aquarium = fishing_shop::aquarium(&state.pool, user, &settings).await?;
    Ok(Json(AquariumResponse {
        level: aquarium.level,
        slots: aquarium.slots,
        next_expand_cost: level_cost(&settings.aquarium_slot_costs, aquarium.level),
        fish: aquarium
            .fish
            .into_iter()
            .map(|fish| AquariumFishView {
                id: fish.id,
                species: species_view(fish.species),
                length: fish.length,
                placed_at: fish.placed_at,
            })
            .collect(),
    }))
}

/// 수족관 칸을 하나 늘립니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/aquarium/expand",
    tag = "fishing",
    params(ActAsHeader, IdempotencyKeyHeader),
    responses(
        (status = 200, description = "성공", body = UpgradeResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn expand_aquarium(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
) -> Result<Response, ApiError> {
    let hash = idempotency::request_hash("POST /v1/fishing/aquarium/expand", &[]);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let settings = settings::fishing(conn).await?;
            let upgrade = fishing_shop::expand_aquarium(conn, user, &settings).await?;
            to_value(upgrade_response(upgrade))
        },
    )
    .await
}

/// 보관함의 물고기 한 마리를 수족관에 넣습니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/aquarium",
    tag = "fishing",
    params(ActAsHeader, IdempotencyKeyHeader),
    request_body = AquariumPutRequest,
    responses(
        (status = 200, description = "성공", body = AquariumSlotResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn put_in_aquarium(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    body: Bytes,
) -> Result<Response, ApiError> {
    let req: AquariumPutRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::INVALID_REQUEST)?;
    let hash = idempotency::request_hash("POST /v1/fishing/aquarium", &body);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let settings = settings::fishing(conn).await?;
            let species = SpeciesId(req.species_id);
            let id =
                fishing_shop::put_in_aquarium(conn, user, species, req.length, &settings).await?;
            to_value(AquariumSlotResponse { id })
        },
    )
    .await
}

/// 수족관의 물고기를 보관함으로 꺼냅니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/aquarium/{id}/take",
    tag = "fishing",
    params(
        ActAsHeader,
        IdempotencyKeyHeader,
        ("id" = i64, Path, description = "수족관 칸 ID")
    ),
    responses(
        (status = 200, description = "성공", body = AquariumSlotResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn take_from_aquarium(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    id: Result<Path<i64>, PathRejection>,
) -> Result<Response, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::INVALID_REQUEST)?;
    let route = format!("POST /v1/fishing/aquarium/{id}/take");
    let hash = idempotency::request_hash(&route, &[]);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let settings = settings::fishing(conn).await?;
            fishing_shop::take_from_aquarium(conn, user, id, &settings).await?;
            to_value(AquariumSlotResponse { id })
        },
    )
    .await
}

/// 낚시터 목록을 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/fishing/spots",
    tag = "fishing",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = SpotsResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_spots(
    State(state): State<AppState>,
    Actor(user): Actor,
) -> Result<Json<SpotsResponse>, ApiError> {
    let spots = fishing::spots(&state.pool, user).await?;
    Ok(Json(SpotsResponse {
        spots: spots
            .into_iter()
            .map(|spot| SpotView {
                key: spot.key,
                name: spot.name,
                unlock_cost: spot.unlock_cost,
                unlocked: spot.unlocked,
            })
            .collect(),
    }))
}

/// 낚시터를 엽니다.
#[utoipa::path(
    post,
    path = "/v1/fishing/spots/{key}/unlock",
    tag = "fishing",
    params(
        ActAsHeader,
        IdempotencyKeyHeader,
        ("key" = String, Path, description = "낚시터 key")
    ),
    responses(
        (status = 200, description = "성공", body = UpgradeResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn unlock_spot(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    spot: Result<Path<String>, PathRejection>,
) -> Result<Response, ApiError> {
    let Path(spot) = spot.map_err(|_| ApiError::INVALID_REQUEST)?;
    let hash = idempotency::request_hash("POST /v1/fishing/spots/unlock", spot.as_bytes());
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let upgrade = fishing_shop::unlock_spot(conn, user, &spot).await?;
            to_value(upgrade_response(upgrade))
        },
    )
    .await
}

/// 도감을 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/fishing/dex",
    tag = "fishing",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = DexResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_dex(
    State(state): State<AppState>,
    Actor(user): Actor,
) -> Result<Json<DexResponse>, ApiError> {
    let dex = fishing::dex(&state.pool, user).await?;
    let entries: Vec<DexView> = dex
        .into_iter()
        .map(|entry| DexView {
            caught_count: entry.mine.map_or(0, |mine| mine.caught_count),
            max_length: entry.mine.map(|mine| mine.max_length),
            first_caught_at: entry.mine.map(|mine| mine.first_caught_at),
            server_count: entry.server_count,
            first_discoverer: entry.first_discoverer.map(|user| user.0.to_string()),
            species: species_view(entry.species),
        })
        .collect();
    Ok(Json(DexResponse {
        discovered: entries.iter().filter(|e| e.caught_count > 0).count(),
        total: entries.len(),
        entries,
    }))
}

/// 어종별 최대 길이 랭킹을 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/fishing/species/{species_id}/ranking",
    tag = "fishing",
    params(
        ActAsHeader,
        RankingQuery,
        ("species_id" = i64, Path, description = "어종 ID")
    ),
    responses(
        (status = 200, description = "성공", body = RankingResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_ranking(
    State(state): State<AppState>,
    Actor(_): Actor,
    species_id: Result<Path<i64>, PathRejection>,
    query: Result<Query<RankingQuery>, QueryRejection>,
) -> Result<Json<RankingResponse>, ApiError> {
    let Path(species_id) = species_id.map_err(|_| ApiError::INVALID_REQUEST)?;
    let Query(query) = query.map_err(|_| ApiError::INVALID_REQUEST)?;
    let limit = query
        .limit
        .unwrap_or(DEFAULT_RANKING_LIMIT)
        .clamp(1, MAX_RANKING_LIMIT);
    let species = fishing::catalog(&state.pool)
        .await?
        .into_iter()
        .find(|info| info.species.id.0 == species_id)
        .ok_or(FishError::FishNotFound)?;
    let entries = fishing::ranking(&state.pool, SpeciesId(species_id), limit).await?;
    Ok(Json(RankingResponse {
        species: species_view(species),
        entries: entries
            .into_iter()
            .map(|entry| RankingView {
                user_id: entry.user_id.0.to_string(),
                max_length: entry.max_length,
                caught_at: entry.caught_at,
            })
            .collect(),
    }))
}

/// 어종 정보 카드에 쓰는 길이·가치 범위와 서버 기록을 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/fishing/species/{species_id}",
    tag = "fishing",
    params(ActAsHeader, ("species_id" = i64, Path, description = "어종 ID")),
    responses(
        (status = 200, description = "성공", body = SpeciesStatsResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_species(
    State(state): State<AppState>,
    Actor(user): Actor,
    species_id: Result<Path<i64>, PathRejection>,
) -> Result<Json<SpeciesStatsResponse>, ApiError> {
    let Path(species_id) = species_id.map_err(|_| ApiError::INVALID_REQUEST)?;
    let species = fishing::catalog(&state.pool)
        .await?
        .into_iter()
        .find(|info| info.species.id.0 == species_id)
        .ok_or(FishError::FishNotFound)?;
    let mut conn = state.pool.acquire().await?;
    let scale = settings::fishing(&mut conn).await?.catch.price_scale_bps;
    drop(conn);
    let records = fishing::species_records(&state.pool, user, SpeciesId(species_id)).await?;
    let value_at = |length| fish_value(&species.species, length, scale).unwrap_or(0);
    let holder = |(user, value): (UserId, i64)| RecordHolder {
        user_id: user.0.to_string(),
        value,
    };
    Ok(Json(SpeciesStatsResponse {
        min_value: value_at(species.species.min_length),
        max_value: value_at(species.species.max_length),
        server_count: records.server_count,
        my_count: records.my_count,
        first_discoverer: records.first_discoverer.map(|user| user.0.to_string()),
        most_caught: records.most_caught.map(holder),
        longest: records
            .longest
            .map(|(user, length)| holder((user, i64::from(length)))),
        shortest: records
            .shortest
            .map(|(user, length)| holder((user, i64::from(length)))),
        species: species_view(species),
    }))
}

/// 낚시터와 내 낚싯대 단계에 맞춘 등급 확률, 강화 확률, 판매 체감 구간을 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/fishing/odds",
    tag = "fishing",
    params(ActAsHeader, OddsQuery),
    responses(
        (status = 200, description = "성공", body = FishingOddsResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_odds(
    State(state): State<AppState>,
    Actor(user): Actor,
    query: Result<Query<OddsQuery>, QueryRejection>,
) -> Result<Json<FishingOddsResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::INVALID_REQUEST)?;
    let settings = load_settings(&state).await?;
    let pool = fishing::spot_pool(&state.pool, user, query.spot.as_deref()).await?;
    let rod_level = pool.rod_level.unwrap_or(0);
    let grades = grade_odds_ppm(&pool.species, rod_level, &settings.catch)
        .into_iter()
        .map(|(grade, ppm)| GradeOddsView {
            grade: grade.key().to_owned(),
            ppm,
        })
        .collect();
    Ok(Json(FishingOddsResponse {
        spot_name: pool.spot_name,
        rod_level,
        rod_rare_bonus_bps: settings.catch.rod_rare_bonus_bps,
        grades,
        variant_bps: settings.catch.variant_bps,
        bottle_catch_bps: settings.bottle.catch_bps,
        next_enhance: next_enhance(rod_level, &settings),
        sale_tiers: tier_views(&settings),
    }))
}

/// 오늘의 물고기를 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/fishing/today",
    tag = "fishing",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = TodayResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_today(
    State(state): State<AppState>,
    Actor(user): Actor,
) -> Result<Json<TodayResponse>, ApiError> {
    let mut conn = state.pool.acquire().await?;
    let settings = settings::fishing(&mut conn).await?;
    let day = settings::today(&mut conn, Utc::now()).await?;
    drop(conn);
    let species = fishing::todays_fish(&state.pool, day).await?;
    let caught = fishing::todays_fish_claimed(&state.pool, user, day).await?;
    Ok(Json(TodayResponse {
        species: species.map(species_view),
        bonus: settings.todays_fish_bonus,
        caught,
    }))
}

const DEFAULT_RANKING_LIMIT: i64 = 10;
const MAX_RANKING_LIMIT: i64 = 50;

async fn load_settings(state: &AppState) -> Result<FishingSettings, ApiError> {
    let mut conn = state.pool.acquire().await?;
    settings::fishing(&mut conn).await
}

fn next_enhance(rod: u32, settings: &FishingSettings) -> Option<EnhanceInfo> {
    let rules = &settings.enhance;
    if rod >= rules.max_level {
        return None;
    }
    enhance_cost(rod, rules).map(|cost| EnhanceInfo {
        cost,
        success_bps: enhance_success_bps(rod, rules),
        drops_on_failure: rod >= rules.drop_from_level,
    })
}

/// 설정을 읽을 때 체감 구간을 검사하므로 `None`이 나오지 않지만, 나오면 0으로 둡니다.
fn sale_rule(body: &SaleRuleBody) -> Result<SaleRule, ApiError> {
    let mut grades = [false; GRADE_COUNT];
    for key in &body.grades {
        let grade = Grade::from_key(key).ok_or(ApiError::INVALID_REQUEST)?;
        grades[grade.index()] = true;
    }
    if body.max_value.is_some_and(|max| max < 0) {
        return Err(ApiError::INVALID_REQUEST);
    }
    Ok(SaleRule {
        grades,
        max_value: body.max_value,
        keep_best: body.keep_best,
    })
}

fn sale_value(raw: i64, sold_today: i64, settings: &FishingSettings) -> i64 {
    sale_preview(raw, sold_today, &settings.sale_tiers).unwrap_or(0)
}

fn part_views(raw: i64, sold_today: i64, settings: &FishingSettings) -> Vec<SalePartView> {
    sale_parts(raw, sold_today, &settings.sale_tiers)
        .into_iter()
        .map(|part| SalePartView {
            raw: part.raw,
            bps: part.bps,
        })
        .collect()
}

fn sale_status(
    sold_today: i64,
    resets_at: DateTime<Utc>,
    settings: &FishingSettings,
) -> SaleStatusView {
    SaleStatusView {
        sold_today,
        current_bps: current_tier(sold_today, &settings.sale_tiers).map_or(0, |tier| tier.bps),
        tiers: tier_views(settings),
        resets_at,
    }
}

fn tier_views(settings: &FishingSettings) -> Vec<SaleTierView> {
    settings
        .sale_tiers
        .iter()
        .map(|tier| SaleTierView {
            up_to: tier.up_to,
            bps: tier.bps,
        })
        .collect()
}

fn level_cost(costs: &[i64], level: u32) -> Option<i64> {
    usize::try_from(level)
        .ok()
        .and_then(|i| costs.get(i))
        .copied()
}

fn upgrade_response(upgrade: Upgrade) -> UpgradeResponse {
    UpgradeResponse {
        level: upgrade.level,
        cost: upgrade.cost,
        balance: upgrade.balance,
    }
}

fn species_view(info: SpeciesInfo) -> SpeciesView {
    SpeciesView {
        id: info.species.id.0,
        name: info.name,
        description: info.description,
        grade: info.species.grade.key().to_owned(),
        spot: info.spot_key,
        min_length: info.species.min_length,
        max_length: info.species.max_length,
        is_variant: info.species.variant_of.is_some(),
        is_junk: info.species.is_junk,
        steals: info.species.steals,
    }
}

fn caught_view(fish: CaughtFish, sold_today: i64, settings: &FishingSettings) -> CaughtView {
    let (sale_value, sale_parts) = if fish.species.species.steals {
        (0, Vec::new())
    } else {
        (
            sale_value(fish.value, sold_today, settings),
            part_views(fish.value, sold_today, settings),
        )
    };
    CaughtView {
        species: species_view(fish.species),
        length: fish.length,
        value: fish.value,
        first_catch: fish.first_catch,
        personal_record: fish.personal_record,
        server_record: fish.server_record,
        first_catch_bonus: fish.first_catch_bonus,
        todays_fish_bonus: fish.todays_fish_bonus,
        stolen: fish.stolen,
        sale_value,
        sale_parts,
        announce: fish.announce,
    }
}

fn bottle_view(bottle: FoundBottle) -> BottleView {
    BottleView {
        id: bottle.id,
        thrower_id: bottle.thrower_id.0.to_string(),
        message: bottle.message,
        gift: bottle.gift,
    }
}

fn stack_view(stack: FishStack, sold_today: i64, settings: &FishingSettings) -> StackView {
    StackView {
        sale_value: sale_value(stack.value, sold_today, settings),
        species: species_view(stack.species),
        length: stack.length,
        quantity: stack.quantity,
        value: stack.value,
    }
}
