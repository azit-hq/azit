use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use rand::rngs::StdRng;
use rand::{RngExt, make_rng};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use azit_core::coinflip::{CoinSide, CoinflipRng};
use azit_core::game::BetAmount;
use azit_db::game;

use crate::auth::Actor;
use crate::error::ApiError;
use crate::idempotency::{self, IdempotencyKey};
use crate::routes::wallet::{ActAsHeader, IdempotencyKeyHeader, to_value};
use crate::state::AppState;

/// 동전의 면
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Heads,
    Tails,
}

/// 배팅액 입력 방식
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Bet {
    Exact {
        amount: i64,
    },
    /// 잔액의 백분율 (1~100, 내림)
    Percent {
        percent: u8,
    },
    /// 잔액 전부
    All,
}

/// 동전 뒤집기 요청
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CoinflipRequest {
    pub choice: Side,
    pub bet: Bet,
}

/// 동전 뒤집기 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CoinflipResponse {
    /// 판 ID이자 거래 내역 `ref_id`
    pub round_id: Uuid,
    pub choice: Side,
    pub outcome: Side,
    pub won: bool,
    /// 실제로 건 금액
    pub bet: i64,
    /// 잔액 변화량 (이기면 양수, 지면 음수)
    pub net: i64,
    /// 졌을 때 배팅액의 `1/k`를 잃은 그 `k`
    pub loss_divisor: Option<u32>,
    pub balance: i64,
}

/// 동전을 뒤집습니다. 이기면 배팅액의 절반을 더 받고, 지면 배팅액의 `1/k`를 잃습니다.
#[utoipa::path(
    post,
    path = "/v1/games/coinflip",
    tag = "game",
    params(ActAsHeader, IdempotencyKeyHeader),
    request_body = CoinflipRequest,
    responses(
        (status = 200, description = "성공", body = CoinflipResponse),
        (status = "4XX", description = "요청 오류", body = crate::error::ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn coinflip(
    State(state): State<AppState>,
    Actor(user): Actor,
    key: IdempotencyKey,
    body: Bytes,
) -> Result<Response, ApiError> {
    let req: CoinflipRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::INVALID_REQUEST)?;
    let choice = core_side(req.choice);
    let amount = match req.bet {
        Bet::Exact { amount } => BetAmount::Exact(amount),
        Bet::Percent { percent } => BetAmount::Percent(percent),
        Bet::All => BetAmount::All,
    };

    let hash = idempotency::request_hash(COINFLIP_ROUTE, &body);
    idempotency::run_once(
        &state,
        user,
        &key,
        &hash,
        async |conn: &mut PgConnection| {
            let mut rng = OsSeededRng(make_rng());
            let record = game::coinflip(conn, user, amount, choice, &mut rng).await?;
            let round = record.round;
            let balance = round
                .payout_entry
                .map_or(round.bet_entry.balance_after, |e| e.balance_after);
            to_value(CoinflipResponse {
                round_id: record.round_id,
                choice: req.choice,
                outcome: api_side(round.outcome),
                won: round.won,
                bet: round.bet,
                net: round.net,
                loss_divisor: round.loss_divisor,
                balance,
            })
        },
    )
    .await
}

const COINFLIP_ROUTE: &str = "POST /v1/games/coinflip";

/// OS 엔트로피로 시드한 CSPRNG
struct OsSeededRng(StdRng);

impl CoinflipRng for OsSeededRng {
    fn flip(&mut self) -> CoinSide {
        if self.0.random::<bool>() {
            CoinSide::Heads
        } else {
            CoinSide::Tails
        }
    }

    fn loss_divisor(&mut self, max: u32) -> u32 {
        self.0.random_range(1..=max.max(1))
    }
}

fn core_side(side: Side) -> CoinSide {
    match side {
        Side::Heads => CoinSide::Heads,
        Side::Tails => CoinSide::Tails,
    }
}

fn api_side(side: CoinSide) -> Side {
    match side {
        CoinSide::Heads => Side::Heads,
        CoinSide::Tails => Side::Tails,
    }
}
