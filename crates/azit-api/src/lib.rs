pub mod config;
pub mod routes;
pub mod state;

use axum::Router;
use axum::routing::get;

use crate::routes::health;
use crate::state::AppState;

/// 봇이 쓰는 internal 라우터를 만듭니다.
pub fn internal_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health::health))
        .route("/ready", get(health::ready))
        .with_state(state)
}
