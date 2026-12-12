use std::collections::BTreeMap;

use sqlx::PgPool;

use azit_api::defaults::sync;
use azit_core::fixtures;
use azit_core::settings::{CHECKIN_BONUS, CURRENCY_NAME};
use azit_db::settings;

fn defaults() -> BTreeMap<String, String> {
    fixtures::SETTINGS
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

async fn stored(pool: &PgPool) -> BTreeMap<String, String> {
    let mut conn = pool.acquire().await.unwrap();
    settings::load_all(&mut conn)
        .await
        .unwrap()
        .into_iter()
        .map(|s| (s.key, s.value))
        .collect()
}

async fn clear(pool: &PgPool) {
    sqlx::query("DELETE FROM platform_settings")
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn fills_empty_db_with_defaults(pool: PgPool) {
    clear(&pool).await;
    sync(&pool, &defaults()).await.unwrap();
    assert_eq!(stored(&pool).await, defaults());
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn keeps_values_changed_in_db(pool: PgPool) {
    clear(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    settings::upsert(&mut conn, CHECKIN_BONUS, "7")
        .await
        .unwrap();
    drop(conn);

    sync(&pool, &defaults()).await.unwrap();
    assert_eq!(stored(&pool).await[CHECKIN_BONUS], "7");
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn fails_when_key_has_no_value_anywhere(pool: PgPool) {
    clear(&pool).await;
    let mut defaults = defaults();
    defaults.remove(CURRENCY_NAME);

    let err = sync(&pool, &defaults).await.unwrap_err();
    assert!(err.to_string().contains(CURRENCY_NAME), "{err}");
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn fails_on_unknown_default_key(pool: PgPool) {
    let mut defaults = defaults();
    defaults.insert("checkin.bonnus".to_owned(), "1".to_owned());

    let err = sync(&pool, &defaults).await.unwrap_err();
    assert!(err.to_string().contains("checkin.bonnus"), "{err}");
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn tolerates_unknown_stored_key(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    settings::upsert(&mut conn, "old.key", "1").await.unwrap();
    drop(conn);

    sync(&pool, &defaults()).await.unwrap();
    assert_eq!(stored(&pool).await["old.key"], "1");
}
