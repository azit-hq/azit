use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

use azit_api::internal_router;
use azit_api::state::AppState;
use azit_core::checkin::DEFAULT_CHECKIN_REWARD;

fn app_without_database() -> axum::Router {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(1))
        .connect_lazy("postgres://azit:azit@127.0.0.1:1/azit")
        .unwrap();
    internal_router(AppState {
        pool,
        service_key: "0123456789abcdef0123456789abcdef".into(),
        checkin_reward: DEFAULT_CHECKIN_REWARD,
    })
}

async fn get(app: axum::Router, uri: &str) -> StatusCode {
    let req = Request::get(uri).body(Body::empty()).unwrap();
    app.oneshot(req).await.unwrap().status()
}

#[tokio::test]
async fn ready_fails_without_database() {
    assert_eq!(
        get(app_without_database(), "/ready").await,
        StatusCode::SERVICE_UNAVAILABLE
    );
}
