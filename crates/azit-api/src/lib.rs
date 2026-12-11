pub mod auth;
pub mod config;
pub mod error;
pub mod idempotency;
pub mod openapi;
mod rng;
pub mod routes;
mod settings;
pub mod state;

use axum::Router;
use axum::routing::{get, post};

use crate::routes::{game, health, inventory, platform, wallet};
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
        .route("/v1/items", get(inventory::get_items))
        .route("/v1/me/inventory", get(inventory::get_inventory))
        .route("/v1/settings/currency", get(platform::get_currency))
        .with_state(state)
}
