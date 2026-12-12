use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::Actor;
use crate::error::{ApiError, ErrorBody};
use crate::routes::wallet::ActAsHeader;
use crate::settings;
use crate::state::AppState;

/// 화폐 표시 설정
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CurrencyResponse {
    #[schema(example = "쌀")]
    pub name: String,
    /// 금액 뒤에 붙는 단위
    #[schema(example = "톨")]
    pub unit: String,
}

/// 화폐 이름과 단위를 조회합니다. 운영 설정에서 바꿀 수 있습니다.
#[utoipa::path(
    get,
    path = "/v1/settings/currency",
    tag = "platform",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = CurrencyResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_currency(
    State(state): State<AppState>,
    Actor(_): Actor,
) -> Result<Json<CurrencyResponse>, ApiError> {
    let mut conn = state.pool.acquire().await?;
    let currency = settings::currency(&mut conn).await?;
    Ok(Json(CurrencyResponse {
        name: currency.name,
        unit: currency.unit,
    }))
}

/// 출석 보상 안내
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CheckinOdds {
    /// 보상 최솟값 (배수 적용)
    pub reward_min: i64,
    /// 보상 최댓값 (배수 적용)
    pub reward_max: i64,
    /// 보상이 이 값 단위로 나옵니다.
    pub reward_step: i64,
    /// 당첨되면 보상 대신 받는 금액
    pub bonus: i64,
    /// 보너스 당첨 확률 (bps)
    pub bonus_bps: u32,
}

/// 동전 뒤집기 안내
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CoinflipOdds {
    /// 이겼을 때 배팅액에 더해 주는 비율 (bps)
    pub win_bonus_bps: u32,
    /// 졌을 때 잃는 몫 1/k의 k 상한 (배팅 비율 0일 때)
    pub loss_divisor_min: u32,
    /// 졌을 때 잃는 몫 1/k의 k 상한 (올인일 때)
    pub loss_divisor_max: u32,
}

/// 출석·동전 확률 안내 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct GameOddsResponse {
    pub checkin: CheckinOdds,
    pub coinflip: CoinflipOdds,
}

/// 출석 보상 범위와 동전 뒤집기 배당을 조회합니다. 운영 설정에서 바로 읽습니다.
#[utoipa::path(
    get,
    path = "/v1/settings/odds",
    tag = "platform",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = GameOddsResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_odds(
    State(state): State<AppState>,
    Actor(_): Actor,
) -> Result<Json<GameOddsResponse>, ApiError> {
    let mut conn = state.pool.acquire().await?;
    let reward = settings::checkin(&mut conn).await?.reward;
    let coinflip = settings::coinflip(&mut conn).await?.rules;
    Ok(Json(GameOddsResponse {
        checkin: CheckinOdds {
            reward_min: reward.min.saturating_mul(reward.multiple),
            reward_max: reward.max.saturating_mul(reward.multiple),
            reward_step: reward.multiple,
            bonus: reward.bonus,
            bonus_bps: reward.bonus_bps,
        },
        coinflip: CoinflipOdds {
            win_bonus_bps: coinflip.win_bonus_bps,
            loss_divisor_min: coinflip.loss_divisor_min,
            loss_divisor_max: coinflip.loss_divisor_max,
        },
    }))
}
