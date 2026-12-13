use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

use azit_api::internal_router;
use azit_api::state::AppState;
use azit_core::fishing_settings::{
    FISHING_BOTTLE_CATCH_BPS, FISHING_TODAYS_FISH_BONUS, FISHING_WAIT_MAX_MS, FISHING_WAIT_MIN_MS,
    FISHING_WINDOW_MS,
};
use azit_core::fixtures;
use azit_core::settings::{
    CHECKIN_BONUS, CHECKIN_BONUS_BPS, CHECKIN_REWARD_MAX, CHECKIN_REWARD_MIN,
    CHECKIN_REWARD_MULTIPLE,
};
use azit_db::settings;

const KEY: &str = "0123456789abcdef0123456789abcdef";
const ALICE: &str = "1001";
const BOB: &str = "1002";

/// 입질을 바로 주고, 챔질 시간을 넉넉히 줘서 실제 시계로도 항상 잡히게 합니다.
const TEST_SETTINGS: [(&str, &str); 10] = [
    (FISHING_WAIT_MIN_MS, "0"),
    (FISHING_WAIT_MAX_MS, "0"),
    (FISHING_WINDOW_MS, "60000"),
    (FISHING_BOTTLE_CATCH_BPS, "0"),
    (FISHING_TODAYS_FISH_BONUS, "0"),
    (CHECKIN_REWARD_MIN, "10000"),
    (CHECKIN_REWARD_MAX, "10000"),
    (CHECKIN_REWARD_MULTIPLE, "1"),
    (CHECKIN_BONUS, "10000"),
    (CHECKIN_BONUS_BPS, "0"),
];

struct Reply {
    status: StatusCode,
    body: Value,
}

async fn app(pool: PgPool) -> Router {
    let mut conn = pool.acquire().await.unwrap();
    for (key, value) in fixtures::SETTINGS.iter().chain(&TEST_SETTINGS) {
        settings::upsert(&mut conn, key, value).await.unwrap();
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO items (key, name) VALUES ('test_carp', '잉어') RETURNING id",
    )
    .fetch_one(&mut *conn)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO fish_species (item_id, spot_id, grade, min_length, max_length,
                                   price_per_cm_milli)
         SELECT $1, id, 'common', 100, 100, 10000 FROM fishing_spots WHERE key = 'river'",
    )
    .bind(id)
    .execute(&mut *conn)
    .await
    .unwrap();
    drop(conn);
    internal_router(AppState {
        pool,
        service_key: KEY.into(),
    })
}

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    user: &str,
    key: Option<&str>,
    body: Value,
) -> Reply {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {KEY}"))
        .header("x-azit-act-as", user)
        .header("content-type", "application/json");
    if let Some(key) = key {
        req = req.header("idempotency-key", key);
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        Body::from(body.to_string())
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    Reply { status, body }
}

async fn checkin(app: &Router, user: &str) {
    let reply = send(
        app,
        "POST",
        "/v1/me/checkin",
        user,
        Some(&format!("checkin-{user}")),
        Value::Null,
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

/// 던지고, 입질을 띄우고, 챔질까지 합니다.
async fn catch_one(app: &Router, user: &str, n: u32) -> Reply {
    let cast = send(
        app,
        "POST",
        "/v1/fishing/casts",
        user,
        Some(&format!("cast-{user}-{n}")),
        json!({}),
    )
    .await;
    assert_eq!(cast.status, StatusCode::OK, "{}", cast.body);
    let id = cast.body["cast_id"].as_str().unwrap().to_owned();
    let shown = send(
        app,
        "POST",
        &format!("/v1/fishing/casts/{id}/shown"),
        user,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    send(
        app,
        "POST",
        &format!("/v1/fishing/casts/{id}/reel"),
        user,
        Some(&format!("reel-{user}-{n}")),
        Value::Null,
    )
    .await
}

fn code(reply: &Reply) -> &str {
    reply.body["error"]["code"].as_str().unwrap()
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn catch_sell_and_dex_flow(pool: PgPool) {
    let app = app(pool).await;

    let reel = catch_one(&app, ALICE, 1).await;
    assert_eq!(reel.status, StatusCode::OK, "{}", reel.body);
    assert_eq!(reel.body["outcome"], "caught");
    assert_eq!(reel.body["fish"]["species"]["name"], "잉어");
    assert_eq!(reel.body["fish"]["length"], 100);
    assert_eq!(reel.body["fish"]["first_catch"], true);

    let storage = send(&app, "GET", "/v1/fishing/storage", ALICE, None, Value::Null).await;
    assert_eq!(storage.status, StatusCode::OK);
    assert_eq!(storage.body["held"], 1);
    assert_eq!(storage.body["rod_level"], 0);
    assert_eq!(storage.body["stacks"][0]["quantity"], 1);

    let dex = send(&app, "GET", "/v1/fishing/dex", ALICE, None, Value::Null).await;
    assert_eq!(dex.body["discovered"], 1);
    assert_eq!(dex.body["entries"][0]["first_discoverer"], ALICE);

    let species = dex.body["entries"][0]["species"]["id"].as_i64().unwrap();
    let ranking = send(
        &app,
        "GET",
        &format!("/v1/fishing/species/{species}/ranking"),
        BOB,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(ranking.status, StatusCode::OK);
    assert_eq!(ranking.body["entries"][0]["user_id"], ALICE);

    let info = send(
        &app,
        "GET",
        &format!("/v1/fishing/species/{species}"),
        BOB,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(info.status, StatusCode::OK, "{}", info.body);
    assert_eq!(info.body["server_count"], 1);
    assert_eq!(info.body["my_count"], 0);
    assert_eq!(info.body["first_discoverer"], ALICE);
    assert_eq!(info.body["most_caught"]["user_id"], ALICE);
    assert_eq!(info.body["most_caught"]["value"], 1);
    assert_eq!(info.body["longest"]["value"], 100);
    assert_eq!(info.body["shortest"]["user_id"], ALICE);
    assert_eq!(info.body["min_value"], info.body["max_value"]);

    let sell = send(
        &app,
        "POST",
        "/v1/fishing/sell",
        ALICE,
        Some("sell-1"),
        json!({ "kind": "all" }),
    )
    .await;
    assert_eq!(sell.status, StatusCode::OK, "{}", sell.body);
    assert_eq!(sell.body["sold"], 1);
    assert!(sell.body["payout"].as_i64().unwrap() > 0);

    let replay = send(
        &app,
        "POST",
        "/v1/fishing/sell",
        ALICE,
        Some("sell-1"),
        json!({ "kind": "all" }),
    )
    .await;
    assert_eq!(replay.body, sell.body);

    let empty = send(
        &app,
        "POST",
        "/v1/fishing/sell",
        ALICE,
        Some("sell-2"),
        json!({ "kind": "all" }),
    )
    .await;
    assert_eq!(code(&empty), "FISH_NOT_FOUND");
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn rule_sale_sells_what_the_plan_showed(pool: PgPool) {
    let app = app(pool).await;
    for n in 1..=3 {
        let reel = catch_one(&app, ALICE, n).await;
        assert_eq!(reel.body["outcome"], "caught", "{}", reel.body);
    }
    let rule = json!({ "grades": ["common"], "keep_best": true });

    let plan = send(
        &app,
        "POST",
        "/v1/fishing/sell/plan",
        ALICE,
        None,
        rule.clone(),
    )
    .await;
    assert_eq!(plan.status, StatusCode::OK, "{}", plan.body);
    assert_eq!(plan.body["count"], 2);
    assert_eq!(plan.body["protected"], 1);
    assert_eq!(plan.body["grades"][0]["grade"], "common");
    assert_eq!(plan.body["grades"][0]["included"], true);
    let token = plan.body["token"].as_str().unwrap().to_owned();

    let stale = send(
        &app,
        "POST",
        "/v1/fishing/sell",
        ALICE,
        Some("rule-0"),
        json!({ "kind": "rule", "rule": rule, "token": "0000000000000000" }),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    assert_eq!(code(&stale), "STALE_SALE");

    let sell = send(
        &app,
        "POST",
        "/v1/fishing/sell",
        ALICE,
        Some("rule-1"),
        json!({ "kind": "rule", "rule": rule, "token": token }),
    )
    .await;
    assert_eq!(sell.status, StatusCode::OK, "{}", sell.body);
    assert_eq!(sell.body["sold"], 2);
    assert_eq!(sell.body["payout"], plan.body["payout"]);

    let storage = send(&app, "GET", "/v1/fishing/storage", ALICE, None, Value::Null).await;
    assert_eq!(storage.body["held"], 1);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn reel_rejects_someone_elses_cast(pool: PgPool) {
    let app = app(pool).await;
    let cast = send(
        &app,
        "POST",
        "/v1/fishing/casts",
        ALICE,
        Some("cast-a"),
        json!({}),
    )
    .await;
    let id = cast.body["cast_id"].as_str().unwrap();

    let reel = send(
        &app,
        "POST",
        &format!("/v1/fishing/casts/{id}/reel"),
        BOB,
        Some("reel-b"),
        Value::Null,
    )
    .await;
    assert_eq!(reel.status, StatusCode::NOT_FOUND);
    assert_eq!(code(&reel), "CAST_NOT_FOUND");
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn money_routes_require_idempotency_key(pool: PgPool) {
    let app = app(pool).await;
    let reply = send(&app, "POST", "/v1/fishing/casts", ALICE, None, json!({})).await;
    assert_eq!(code(&reply), "IDEMPOTENCY_KEY_REQUIRED");
    let reply = send(
        &app,
        "POST",
        "/v1/fishing/rod/enhance",
        ALICE,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(code(&reply), "IDEMPOTENCY_KEY_REQUIRED");
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn spots_today_and_aquarium(pool: PgPool) {
    let app = app(pool).await;
    let spots = send(&app, "GET", "/v1/fishing/spots", ALICE, None, Value::Null).await;
    assert_eq!(spots.body["spots"][0]["key"], "river");
    assert_eq!(spots.body["spots"][0]["unlocked"], true);

    let today = send(&app, "GET", "/v1/fishing/today", ALICE, None, Value::Null).await;
    assert_eq!(today.body["species"]["name"], "잉어");
    assert_eq!(today.body["caught"], false);

    catch_one(&app, ALICE, 1).await;
    let species = send(&app, "GET", "/v1/fishing/dex", ALICE, None, Value::Null)
        .await
        .body["entries"][0]["species"]["id"]
        .as_i64()
        .unwrap();
    let put = send(
        &app,
        "POST",
        "/v1/fishing/aquarium",
        ALICE,
        Some("aq-1"),
        json!({ "species_id": species, "length": 100 }),
    )
    .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.body);
    let aquarium = send(
        &app,
        "GET",
        "/v1/fishing/aquarium",
        ALICE,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(aquarium.body["fish"][0]["length"], 100);
    assert_eq!(aquarium.body["slots"], 3);

    let id = put.body["id"].as_i64().unwrap();
    let take = send(
        &app,
        "POST",
        &format!("/v1/fishing/aquarium/{id}/take"),
        ALICE,
        Some("aq-2"),
        Value::Null,
    )
    .await;
    assert_eq!(take.status, StatusCode::OK, "{}", take.body);
    let storage = send(&app, "GET", "/v1/fishing/storage", ALICE, None, Value::Null).await;
    assert_eq!(storage.body["held"], 1);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn bottle_and_duel_flow(pool: PgPool) {
    let app = app(pool).await;
    checkin(&app, ALICE).await;
    checkin(&app, BOB).await;

    let bad = send(
        &app,
        "POST",
        "/v1/fishing/bottles",
        ALICE,
        Some("b-0"),
        json!({ "message": "@everyone 안녕" }),
    )
    .await;
    assert_eq!(code(&bad), "BOTTLE_HAS_MENTION");
    let bottle = send(
        &app,
        "POST",
        "/v1/fishing/bottles",
        ALICE,
        Some("b-1"),
        json!({ "message": "안녕하세요" }),
    )
    .await;
    assert_eq!(bottle.status, StatusCode::OK, "{}", bottle.body);
    let id = bottle.body["id"].as_i64().unwrap();
    let mine = send(&app, "GET", "/v1/fishing/bottles", ALICE, None, Value::Null).await;
    assert_eq!(mine.status, StatusCode::OK, "{}", mine.body);
    assert_eq!(mine.body["bottles"][0]["id"], id);
    assert_eq!(mine.body["bottles"][0]["message"], "안녕하세요");
    assert!(mine.body["bottles"][0]["found_by"].is_null());
    let theirs = send(&app, "GET", "/v1/fishing/bottles", BOB, None, Value::Null).await;
    assert_eq!(theirs.body["bottles"], json!([]));
    let deleted = send(
        &app,
        "DELETE",
        &format!("/v1/fishing/bottles/{id}"),
        BOB,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);

    let duel = send(
        &app,
        "POST",
        "/v1/fishing/duels",
        ALICE,
        Some("d-1"),
        json!({ "opponent_id": BOB, "stake": 100 }),
    )
    .await;
    assert_eq!(duel.status, StatusCode::OK, "{}", duel.body);
    assert_eq!(duel.body["status"], "pending");
    let duel_id = duel.body["id"].as_str().unwrap().to_owned();

    let self_duel = send(
        &app,
        "POST",
        "/v1/fishing/duels",
        ALICE,
        Some("d-2"),
        json!({ "opponent_id": ALICE, "stake": 0 }),
    )
    .await;
    assert_eq!(code(&self_duel), "INVALID_OPPONENT");

    let accepted = send(
        &app,
        "POST",
        &format!("/v1/fishing/duels/{duel_id}/accept"),
        BOB,
        Some("d-3"),
        Value::Null,
    )
    .await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.body);
    assert_eq!(accepted.body["status"], "active");

    let casts = accepted.body["casts"].as_i64().unwrap();
    for n in 0..casts {
        let n = u32::try_from(n).unwrap();
        assert_eq!(catch_one(&app, ALICE, n).await.status, StatusCode::OK);
        assert_eq!(catch_one(&app, BOB, n).await.status, StatusCode::OK);
    }

    let latest = send(
        &app,
        "GET",
        "/v1/fishing/duels/latest",
        ALICE,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(latest.body["duel"]["status"], "settled", "{}", latest.body);
    assert!(
        latest.body["duel"]["winner_id"].is_null(),
        "같은 길이라 무승부여야 합니다"
    );
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn sale_value_follows_daily_tiers(pool: PgPool) {
    let app = app(pool).await;

    let reel = catch_one(&app, ALICE, 1).await;
    assert_eq!(reel.body["fish"]["value"], 100);
    assert_eq!(reel.body["fish"]["sale_value"], 100);
    for n in 2..=5 {
        catch_one(&app, ALICE, n).await;
    }

    // 가치 100짜리 5마리: 400까지 1배, 나머지 100은 0.5배
    let storage = send(&app, "GET", "/v1/fishing/storage", ALICE, None, Value::Null).await;
    assert_eq!(storage.body["sale"]["sold_today"], 0);
    assert_eq!(storage.body["sale"]["current_bps"], 10_000);
    assert!(storage.body["sale"]["resets_at"].is_string());
    assert_eq!(storage.body["sell_all_value"], 450);
    assert_eq!(
        storage.body["sell_all_parts"],
        json!([{ "raw": 400, "bps": 10_000 }, { "raw": 100, "bps": 5_000 }])
    );
    assert_eq!(storage.body["stacks"][0]["sale_value"], 100);

    let sell = send(
        &app,
        "POST",
        "/v1/fishing/sell",
        ALICE,
        Some("sell-tiers"),
        json!({ "kind": "stack", "species_id": reel.body["fish"]["species"]["id"],
                "length": 100, "quantity": 4 }),
    )
    .await;
    assert_eq!(sell.status, StatusCode::OK, "{}", sell.body);
    assert_eq!(sell.body["parts"], json!([{ "raw": 400, "bps": 10_000 }]));
    assert_eq!(sell.body["sale"]["sold_today"], 400);
    assert_eq!(sell.body["sale"]["current_bps"], 5_000);

    let storage = send(&app, "GET", "/v1/fishing/storage", ALICE, None, Value::Null).await;
    assert_eq!(storage.body["sale"]["sold_today"], 400);
    assert_eq!(storage.body["sell_all_value"], 50);
    assert_eq!(storage.body["stacks"][0]["sale_value"], 50);

    let reel = catch_one(&app, ALICE, 6).await;
    assert_eq!(reel.body["fish"]["sale_value"], 50);
    assert_eq!(
        reel.body["fish"]["sale_parts"],
        json!([{ "raw": 100, "bps": 5_000 }])
    );
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn odds_come_from_settings(pool: PgPool) {
    let app = app(pool).await;

    let odds = send(&app, "GET", "/v1/fishing/odds", ALICE, None, Value::Null).await;
    assert_eq!(odds.status, StatusCode::OK, "{}", odds.body);
    assert_eq!(odds.body["rod_level"], 0);
    let grades = odds.body["grades"].as_array().unwrap();
    let total: u64 = grades.iter().map(|g| g["ppm"].as_u64().unwrap()).sum();
    assert!(total > 999_990 && total <= 1_000_000, "{total}");
    assert_eq!(odds.body["next_enhance"]["success_bps"], 9000);
    assert_eq!(odds.body["sale_tiers"][0]["up_to"], 400);
    assert_eq!(odds.body["sale_tiers"][2]["up_to"], Value::Null);

    let missing = send(
        &app,
        "GET",
        "/v1/fishing/odds?spot=nowhere",
        ALICE,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(code(&missing), "SPOT_NOT_FOUND");

    let game = send(&app, "GET", "/v1/settings/odds", ALICE, None, Value::Null).await;
    assert_eq!(game.status, StatusCode::OK, "{}", game.body);
    assert_eq!(game.body["checkin"]["reward_min"], 10000);
    assert_eq!(game.body["checkin"]["bonus_bps"], 0);
    assert_eq!(game.body["coinflip"]["win_bonus_bps"], 5000);
}
