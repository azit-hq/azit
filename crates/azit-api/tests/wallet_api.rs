use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

use azit_api::internal_router;
use azit_api::state::AppState;
use azit_core::checkin::CheckinReward;

const KEY: &str = "0123456789abcdef0123456789abcdef";
const ALICE: &str = "1001";
const BOB: &str = "1002";
const CHECKIN_REWARD: i64 = 100;
/// 테스트에서는 출석 보상을 항상 `CHECKIN_REWARD`로 고정합니다.
const FIXED_CHECKIN_REWARD: CheckinReward = CheckinReward {
    min: CHECKIN_REWARD,
    max: CHECKIN_REWARD,
    multiple: 1,
    bonus: CHECKIN_REWARD,
    bonus_bps: 0,
};

struct Reply {
    status: StatusCode,
    replayed: bool,
    body: Value,
}

fn app(pool: PgPool) -> Router {
    internal_router(AppState {
        pool,
        service_key: KEY.into(),
        checkin_reward: FIXED_CHECKIN_REWARD,
    })
}

fn request(method: &str, uri: &str, act_as: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {KEY}"))
        .header("x-azit-act-as", act_as)
        .header("content-type", "application/json")
}

async fn send(app: &Router, req: Request<Body>) -> Reply {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let replayed = res.headers().contains_key("idempotent-replayed");
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    Reply {
        status,
        replayed,
        body,
    }
}

async fn get(app: &Router, uri: &str, act_as: &str) -> Reply {
    send(
        app,
        request("GET", uri, act_as).body(Body::empty()).unwrap(),
    )
    .await
}

async fn post(app: &Router, uri: &str, act_as: &str, key: &str, body: Value) -> Reply {
    let req = request("POST", uri, act_as)
        .header("idempotency-key", key)
        .body(Body::from(body.to_string()))
        .unwrap();
    send(app, req).await
}

async fn balance(app: &Router, act_as: &str) -> i64 {
    get(app, "/v1/me/wallet", act_as).await.body["balance"]
        .as_i64()
        .unwrap()
}

fn transfer_body(to: &str, amount: i64) -> Value {
    json!({ "to_user_id": to, "amount": amount })
}

fn error_code(reply: &Reply) -> &str {
    reply.body["error"]["code"].as_str().unwrap()
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn rejects_missing_or_wrong_service_key(pool: PgPool) {
    let app = app(pool);
    let no_key = Request::get("/v1/me/wallet")
        .header("x-azit-act-as", ALICE)
        .body(Body::empty())
        .unwrap();
    let reply = send(&app, no_key).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(error_code(&reply), "UNAUTHORIZED");

    let wrong_key = Request::get("/v1/me/wallet")
        .header("authorization", "Bearer wrong")
        .header("x-azit-act-as", ALICE)
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&app, wrong_key).await.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn money_requests_require_idempotency_key(pool: PgPool) {
    let app = app(pool);
    let req = request("POST", "/v1/me/checkin", ALICE)
        .body(Body::empty())
        .unwrap();
    let reply = send(&app, req).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(error_code(&reply), "IDEMPOTENCY_KEY_REQUIRED");
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn new_user_has_zero_balance(pool: PgPool) {
    let app = app(pool);
    let reply = get(&app, "/v1/me/wallet", ALICE).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, json!({ "user_id": ALICE, "balance": 0 }));
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn checkin_pays_once_per_day(pool: PgPool) {
    let app = app(pool);
    let first = post(&app, "/v1/me/checkin", ALICE, "k1", json!({})).await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.body["reward"], CHECKIN_REWARD);
    assert_eq!(first.body["bonus"], false);
    assert_eq!(first.body["balance"], CHECKIN_REWARD);

    let second = post(&app, "/v1/me/checkin", ALICE, "k2", json!({})).await;
    assert_eq!(second.status, StatusCode::CONFLICT);
    assert_eq!(error_code(&second), "ALREADY_CHECKED_IN");
    assert_eq!(balance(&app, ALICE).await, 100);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn transfer_moves_balance_and_shows_in_ledger(pool: PgPool) {
    let app = app(pool);
    post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;

    let reply = post(&app, "/v1/transfers", ALICE, "t1", transfer_body(BOB, 30)).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["balance"], 70);
    assert_eq!(balance(&app, BOB).await, 30);

    let ledger = get(&app, "/v1/me/ledger?limit=10", ALICE).await;
    let entries = ledger.body["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["amount"], -30);
    assert_eq!(entries[0]["reason"], "transfer");
    assert_eq!(entries[1]["reason"], "checkin");
    assert_eq!(entries[0]["ref_id"], reply.body["ref_id"]);
    assert_eq!(ledger.body["next_before"], Value::Null);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn same_key_and_body_replays_without_charging_twice(pool: PgPool) {
    let app = app(pool);
    post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;

    let first = post(&app, "/v1/transfers", ALICE, "t1", transfer_body(BOB, 30)).await;
    let again = post(&app, "/v1/transfers", ALICE, "t1", transfer_body(BOB, 30)).await;

    assert_eq!(again.status, StatusCode::OK);
    assert!(again.replayed);
    assert!(!first.replayed);
    assert_eq!(again.body, first.body);
    assert_eq!(balance(&app, ALICE).await, 70);
    assert_eq!(balance(&app, BOB).await, 30);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn same_key_with_different_body_is_rejected(pool: PgPool) {
    let app = app(pool);
    post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;
    post(&app, "/v1/transfers", ALICE, "t1", transfer_body(BOB, 30)).await;

    let reply = post(&app, "/v1/transfers", ALICE, "t1", transfer_body(BOB, 40)).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(&reply), "IDEMPOTENCY_KEY_REUSED");
    assert_eq!(balance(&app, ALICE).await, 70);
}

fn coinflip_body(bet: Value) -> Value {
    json!({ "choice": "heads", "bet": bet })
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn coinflip_settles_and_shows_in_ledger(pool: PgPool) {
    let app = app(pool);
    post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;

    let reply = post(
        &app,
        "/v1/games/coinflip",
        ALICE,
        "g1",
        coinflip_body(json!({ "kind": "percent", "percent": 50 })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let body = &reply.body;
    assert_eq!(body["bet"], 50);
    let net = body["net"].as_i64().unwrap();
    let won = body["won"].as_bool().unwrap();
    assert_eq!(won, body["outcome"] == "heads");
    assert_eq!(won, net == 25);
    assert_eq!(won, body["loss_divisor"].is_null());
    assert_eq!(body["balance"], 100 + net);
    assert_eq!(balance(&app, ALICE).await, 100 + net);

    let ledger = get(&app, "/v1/me/ledger", ALICE).await;
    let game_entries: Vec<_> = ledger.body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["ref_id"] == body["round_id"])
        .collect();
    let sum: i64 = game_entries
        .iter()
        .map(|e| e["amount"].as_i64().unwrap())
        .sum();
    assert_eq!(sum, net);
    assert!(game_entries.iter().any(|e| e["reason"] == "game_bet"));
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn coinflip_replays_same_key(pool: PgPool) {
    let app = app(pool);
    post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;

    let body = coinflip_body(json!({ "kind": "all" }));
    let first = post(&app, "/v1/games/coinflip", ALICE, "g1", body.clone()).await;
    let again = post(&app, "/v1/games/coinflip", ALICE, "g1", body).await;

    assert!(again.replayed);
    assert_eq!(first.body, again.body);
    assert_eq!(balance(&app, ALICE).await, first.body["balance"]);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn coinflip_rejects_bad_bets(pool: PgPool) {
    let app = app(pool);
    post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;

    let cases = [
        (
            json!({ "kind": "exact", "amount": 101 }),
            "INSUFFICIENT_FUNDS",
        ),
        (json!({ "kind": "exact", "amount": 0 }), "BET_TOO_SMALL"),
        (
            json!({ "kind": "percent", "percent": 0 }),
            "INVALID_PERCENT",
        ),
    ];
    for (i, (bet, code)) in cases.into_iter().enumerate() {
        let reply = post(
            &app,
            "/v1/games/coinflip",
            ALICE,
            &format!("g{i}"),
            coinflip_body(bet),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(error_code(&reply), code);
    }

    let all_in_broke = post(
        &app,
        "/v1/games/coinflip",
        BOB,
        "g9",
        coinflip_body(json!({ "kind": "all" })),
    )
    .await;
    assert_eq!(error_code(&all_in_broke), "BET_TOO_SMALL");
    let bad_side = post(
        &app,
        "/v1/games/coinflip",
        ALICE,
        "g10",
        json!({ "choice": "edge", "bet": { "kind": "all" } }),
    )
    .await;
    assert_eq!(error_code(&bad_side), "INVALID_REQUEST");
    assert_eq!(balance(&app, ALICE).await, 100);
}
