use axum::extract::State;
use axum::http::StatusCode;

use crate::state::AppState;

/// 프로세스가 살아 있으면 200을 돌려줍니다.
pub async fn health() -> StatusCode {
    StatusCode::OK
}

/// 데이터베이스에 연결되면 200, 아니면 503을 돌려줍니다.
pub async fn ready(State(state): State<AppState>) -> StatusCode {
    match azit_db::ping(&state.pool).await {
        Ok(()) => StatusCode::OK,
        Err(err) => {
            tracing::warn!(error = %err, "database readiness check failed");
            StatusCode::SERVICE_UNAVAILABLE
        }
    }
}
