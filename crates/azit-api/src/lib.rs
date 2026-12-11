pub mod auth;
pub mod config;
pub mod error;
pub mod idempotency;
pub mod openapi;
mod rng;
pub mod routes;
pub mod state;

use axum::Router;
use axum::routing::{get, post};

use crate::routes::{game, health, wallet};
use crate::state::AppState;

/// 봇이 쓰는 internal 라우터를 만듭니다.
pub fn internal_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health::health))
        .route("/ready", get(health::ready))
        .route("/v1/me/wallet", get(wallet::get_wallet))
        .route("/v1/me/ledger", get(wallet::get_ledger))
        .route("/v1/me/checkin", post(wallet::checkin))
        .route("/v1/transfers", post(wallet::transfer))
        .route("/v1/games/coinflip", post(game::coinflip))
        .with_state(state)
}
