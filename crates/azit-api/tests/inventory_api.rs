use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

use azit_api::internal_router;
use azit_api::state::AppState;
use azit_core::inventory::{ItemId, ItemLedgerReason};
use azit_core::user::UserId;
use azit_db::inventory::{self, NewItem};

const KEY: &str = "0123456789abcdef0123456789abcdef";
const ALICE: &str = "1001";

fn app(pool: PgPool) -> Router {
    internal_router(AppState {
        pool,
        service_key: KEY.into(),
    })
}

async fn get(app: &Router, uri: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .uri(uri)
        .header("authorization", format!("Bearer {KEY}"))
        .header("x-azit-act-as", ALICE)
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn create(pool: &PgPool, key: &str, max_stack: Option<i64>) -> ItemId {
    let new = NewItem {
        key,
        name: key,
        description: "설명",
        max_stack,
    };
    inventory::create_item(pool, &new).await.unwrap().id
}

async fn grant(pool: &PgPool, item: ItemId, quantity: i64) {
    let mut tx = pool.begin().await.unwrap();
    inventory::grant(
        &mut tx,
        UserId(1001),
        item,
        quantity,
        ItemLedgerReason::Grant,
        Uuid::nil(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn items_lists_active_catalog(pool: PgPool) {
    // 마이그레이션이 넣은 아이템은 빼고 확인합니다.
    sqlx::query("UPDATE items SET is_active = FALSE")
        .execute(&pool)
        .await
        .unwrap();
    let rod = create(&pool, "test_rod", Some(1)).await;
    let hidden = create(&pool, "hidden", None).await;
    sqlx::query("UPDATE items SET is_active = FALSE WHERE id = $1")
        .bind(hidden.0)
        .execute(&pool)
        .await
        .unwrap();

    let (status, body) = get(&app(pool), "/v1/items").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({ "items": [{
            "id": rod.0,
            "key": "test_rod",
            "name": "test_rod",
            "description": "설명",
            "max_stack": 1,
            "is_active": true,
        }] })
    );
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn inventory_lists_held_items(pool: PgPool) {
    let app = app(pool.clone());
    let (status, body) = get(&app, "/v1/me/inventory").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "entries": [] }));

    let bait = create(&pool, "bait", None).await;
    grant(&pool, bait, 3).await;

    let (_, body) = get(&app, "/v1/me/inventory").await;
    assert_eq!(body["entries"][0]["item"]["key"], "bait");
    assert_eq!(body["entries"][0]["item"]["max_stack"], Value::Null);
    assert_eq!(body["entries"][0]["quantity"], 3);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn inventory_requires_service_key(pool: PgPool) {
    let req = Request::builder()
        .uri("/v1/me/inventory")
        .header("x-azit-act-as", ALICE)
        .body(Body::empty())
        .unwrap();
    let res = app(pool).oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}
