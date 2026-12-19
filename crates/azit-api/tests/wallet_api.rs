use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

use azit_api::internal_router;
use azit_api::state::AppState;
use azit_core::fixtures;
use azit_core::settings::{
    ADMIN_USER_IDS, CHECKIN_BONUS, CHECKIN_BONUS_BPS, CHECKIN_REWARD_MAX, CHECKIN_REWARD_MIN,
    CHECKIN_REWARD_MULTIPLE, COINFLIP_BET_MAX, COINFLIP_LOSS_DIVISOR_MIN, CURRENCY_NAME,
    CURRENCY_UNIT, LEDGER_DEFAULT_LIMIT, LEDGER_MAX_LIMIT, TRANSFER_MAX, TRANSFER_MIN,
};
use azit_db::settings;

const KEY: &str = "0123456789abcdef0123456789abcdef";
const ALICE: &str = "1001";
const BOB: &str = "1002";
const CHECKIN_REWARD: i64 = 100;
/// 테스트에서는 출석 보상을 항상 `CHECKIN_REWARD`로 고정합니다.
const FIXED_CHECKIN_SETTINGS: [(&str, &str); 5] = [
    (CHECKIN_REWARD_MIN, "100"),
    (CHECKIN_REWARD_MAX, "100"),
    (CHECKIN_REWARD_MULTIPLE, "1"),
    (CHECKIN_BONUS, "100"),
    (CHECKIN_BONUS_BPS, "0"),
];

struct Reply {
    status: StatusCode,
    replayed: bool,
    body: Value,
}

async fn app(pool: PgPool) -> Router {
    set_settings(&pool, fixtures::SETTINGS).await;
    set_settings(&pool, &FIXED_CHECKIN_SETTINGS).await;
    internal_router(AppState {
        pool,
        service_key: KEY.into(),
    })
}

async fn set_settings(pool: &PgPool, entries: &[(&str, &str)]) {
    let mut conn = pool.acquire().await.unwrap();
    for (key, value) in entries {
        settings::upsert(&mut conn, key, value).await.unwrap();
    }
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
    let app = app(pool).await;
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
    let app = app(pool).await;
    let req = request("POST", "/v1/me/checkin", ALICE)
        .body(Body::empty())
        .unwrap();
    let reply = send(&app, req).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(error_code(&reply), "IDEMPOTENCY_KEY_REQUIRED");
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn new_user_has_zero_balance(pool: PgPool) {
    let app = app(pool).await;
    let reply = get(&app, "/v1/me/wallet", ALICE).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, json!({ "user_id": ALICE, "balance": 0 }));
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn checkin_pays_once_per_day(pool: PgPool) {
    let app = app(pool).await;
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
    let app = app(pool).await;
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
    let app = app(pool).await;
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
    let app = app(pool).await;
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
    let app = app(pool).await;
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
    let app = app(pool).await;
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
    let app = app(pool).await;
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

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn checkin_uses_settings_changed_at_runtime(pool: PgPool) {
    let app = app(pool.clone()).await;
    set_settings(
        &pool,
        &[(CHECKIN_BONUS, "777"), (CHECKIN_BONUS_BPS, "10000")],
    )
    .await;

    let reply = post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["reward"], 777);
    assert_eq!(reply.body["bonus"], true);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn checkin_rejects_malformed_setting(pool: PgPool) {
    let app = app(pool.clone()).await;
    set_settings(&pool, &[(CHECKIN_REWARD_MIN, "abc")]).await;

    let reply = post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(error_code(&reply), "INTERNAL");
    assert_eq!(balance(&app, ALICE).await, 0);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn checkin_rejects_invalid_reward_rules(pool: PgPool) {
    let app = app(pool.clone()).await;
    set_settings(&pool, &[(CHECKIN_REWARD_MULTIPLE, "0")]).await;

    let reply = post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(balance(&app, ALICE).await, 0);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn coinflip_uses_settings_changed_at_runtime(pool: PgPool) {
    let app = app(pool.clone()).await;
    post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;
    set_settings(&pool, &[(COINFLIP_BET_MAX, "10")]).await;

    let bet = coinflip_body(json!({ "kind": "exact", "amount": 11 }));
    let reply = post(&app, "/v1/games/coinflip", ALICE, "g1", bet).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(&reply), "BET_TOO_LARGE");
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn coinflip_rejects_invalid_rules(pool: PgPool) {
    let app = app(pool.clone()).await;
    post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;
    set_settings(&pool, &[(COINFLIP_LOSS_DIVISOR_MIN, "0")]).await;

    let bet = coinflip_body(json!({ "kind": "exact", "amount": 10 }));
    let reply = post(&app, "/v1/games/coinflip", ALICE, "g1", bet).await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(balance(&app, ALICE).await, CHECKIN_REWARD);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn currency_follows_settings(pool: PgPool) {
    let app = app(pool.clone()).await;
    let reply = get(&app, "/v1/settings/currency", ALICE).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, json!({ "name": "쌀", "unit": "톨" }));

    set_settings(&pool, &[(CURRENCY_NAME, "보리"), (CURRENCY_UNIT, "알")]).await;
    let reply = get(&app, "/v1/settings/currency", ALICE).await;
    assert_eq!(reply.body, json!({ "name": "보리", "unit": "알" }));

    set_settings(&pool, &[(CURRENCY_UNIT, "")]).await;
    let reply = get(&app, "/v1/settings/currency", ALICE).await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn transfer_follows_limit_settings(pool: PgPool) {
    let app = app(pool.clone()).await;
    post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;
    set_settings(&pool, &[(TRANSFER_MIN, "10"), (TRANSFER_MAX, "20")]).await;

    let small = post(&app, "/v1/transfers", ALICE, "t1", transfer_body(BOB, 9)).await;
    assert_eq!(error_code(&small), "TRANSFER_TOO_SMALL");
    let large = post(&app, "/v1/transfers", ALICE, "t2", transfer_body(BOB, 21)).await;
    assert_eq!(error_code(&large), "TRANSFER_TOO_LARGE");
    let ok = post(&app, "/v1/transfers", ALICE, "t3", transfer_body(BOB, 20)).await;
    assert_eq!(ok.status, StatusCode::OK);

    set_settings(&pool, &[(TRANSFER_MIN, "0")]).await;
    let broken = post(&app, "/v1/transfers", ALICE, "t4", transfer_body(BOB, 10)).await;
    assert_eq!(broken.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(balance(&app, BOB).await, 20);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn ledger_page_size_follows_settings(pool: PgPool) {
    let app = app(pool.clone()).await;
    post(&app, "/v1/me/checkin", ALICE, "c1", json!({})).await;
    for i in 0..3 {
        post(
            &app,
            "/v1/transfers",
            ALICE,
            &format!("t{i}"),
            transfer_body(BOB, 1),
        )
        .await;
    }
    set_settings(
        &pool,
        &[(LEDGER_DEFAULT_LIMIT, "2"), (LEDGER_MAX_LIMIT, "3")],
    )
    .await;

    let default = get(&app, "/v1/me/ledger", ALICE).await;
    assert_eq!(default.body["entries"].as_array().unwrap().len(), 2);
    let capped = get(&app, "/v1/me/ledger?limit=50", ALICE).await;
    assert_eq!(capped.body["entries"].as_array().unwrap().len(), 3);
}

async fn app_with_admin(pool: PgPool, admins: &str) -> Router {
    let router = app(pool.clone()).await;
    set_settings(&pool, &[(ADMIN_USER_IDS, admins)]).await;
    router
}

fn adjust_body(user: &str, amount: i64) -> Value {
    json!({ "user_id": user, "amount": amount })
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn admin_can_grant_and_revoke_with_ledger_entries(pool: PgPool) {
    let app = app_with_admin(pool.clone(), ALICE).await;

    let grant = post(
        &app,
        "/v1/admin/wallet/adjust",
        ALICE,
        "a1",
        adjust_body(BOB, 500),
    )
    .await;
    assert_eq!(grant.status, StatusCode::OK);
    assert_eq!(grant.body["balance"], 500);

    let revoke = post(
        &app,
        "/v1/admin/wallet/adjust",
        ALICE,
        "a2",
        adjust_body(BOB, -120),
    )
    .await;
    assert_eq!(revoke.body["balance"], 380);
    assert_eq!(balance(&app, BOB).await, 380);

    let ledger = get(&app, "/v1/me/ledger", BOB).await;
    let entries = ledger.body["entries"].as_array().unwrap();
    assert_eq!(entries[0]["reason"], "admin_adjust");
    assert_eq!(entries[0]["amount"], -120);
    assert_eq!(entries[1]["amount"], 500);

    let mismatched: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM wallets w
         WHERE w.balance <> (SELECT coalesce(sum(amount), 0) FROM ledger l WHERE l.user_id = w.user_id)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(mismatched, 0);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn non_admin_is_forbidden_and_nothing_changes(pool: PgPool) {
    let app = app_with_admin(pool, ALICE).await;

    let reply = post(
        &app,
        "/v1/admin/wallet/adjust",
        BOB,
        "a1",
        adjust_body(BOB, 500),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(error_code(&reply), "FORBIDDEN");
    assert_eq!(balance(&app, BOB).await, 0);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn empty_admin_list_forbids_everyone(pool: PgPool) {
    let app = app_with_admin(pool, "").await;
    let reply = post(
        &app,
        "/v1/admin/wallet/adjust",
        ALICE,
        "a1",
        adjust_body(ALICE, 5),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn revoke_more_than_balance_is_rejected_and_replay_is_idempotent(pool: PgPool) {
    let app = app_with_admin(pool, ALICE).await;
    post(
        &app,
        "/v1/admin/wallet/adjust",
        ALICE,
        "a1",
        adjust_body(BOB, 100),
    )
    .await;

    let over = post(
        &app,
        "/v1/admin/wallet/adjust",
        ALICE,
        "a2",
        adjust_body(BOB, -101),
    )
    .await;
    assert_eq!(over.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(&over), "INSUFFICIENT_FUNDS");

    let zero = post(
        &app,
        "/v1/admin/wallet/adjust",
        ALICE,
        "a3",
        adjust_body(BOB, 0),
    )
    .await;
    assert_eq!(error_code(&zero), "INVALID_AMOUNT");

    let again = post(
        &app,
        "/v1/admin/wallet/adjust",
        ALICE,
        "a1",
        adjust_body(BOB, 100),
    )
    .await;
    assert!(again.replayed);
    assert_eq!(balance(&app, BOB).await, 100);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn admin_lists_settings_and_others_are_forbidden(pool: PgPool) {
    let app = app_with_admin(pool, ALICE).await;

    let ok = send(
        &app,
        request("GET", "/v1/admin/settings", ALICE)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(ok.status, StatusCode::OK);
    let items = ok.body["settings"].as_array().unwrap();
    let bonus = items.iter().find(|s| s["key"] == CHECKIN_BONUS).unwrap();
    assert!(bonus["value"].is_string() && bonus["updated_at"].is_string());

    let denied = send(
        &app,
        request("GET", "/v1/admin/settings", BOB)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
}
