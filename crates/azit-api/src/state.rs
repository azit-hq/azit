use std::sync::Arc;

use sqlx::PgPool;

/// 핸들러가 공유하는 상태
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub service_key: Arc<str>,
}
