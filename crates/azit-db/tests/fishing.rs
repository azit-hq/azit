mod common;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use sqlx::PgPool;

use azit_core::fishing::{FishingRng, ReelOutcome, SpeciesId};
use azit_core::fishing_settings::FishingSettings;
use azit_core::fixtures;
use azit_core::user::UserId;
use azit_db::fishing::{self, FishError};
use azit_db::fishing_shop::{self, SellTarget};
use azit_db::fishing_social::{self, DuelStatus};
use azit_db::wallet;

const ALICE: UserId = UserId(1);
const BOB: UserId = UserId(2);

/// 항상 가장 앞의 후보를 고르고, 확률 판정은 정해 둔 값을 돌려주는 난수
struct FixedRng {
    chance: bool,
}

impl FishingRng for FixedRng {
    fn below(&mut self, _n: u64) -> u64 {
        0
    }

    fn chance(&mut self, _bps: u32) -> bool {
        self.chance
    }
}

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()
}

fn settings() -> FishingSettings {
    let mut settings = FishingSettings::from_entries(fixtures::SETTINGS.iter().copied()).unwrap();
    settings.bottle.catch_bps = 0;
    settings.todays_fish_bonus = 0;
    settings
}

/// 기본 낚시터에 1cm당 10짜리 어종을 등록하고 ID를 돌려줍니다.
async fn add_species(pool: &PgPool, key: &str, min: i32, max: i32) -> SpeciesId {
    let id: i64 = sqlx::query_scalar("INSERT INTO items (key, name) VALUES ($1, $1) RETURNING id")
        .bind(key)
        .fetch_one(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO fish_species (item_id, spot_id, grade, min_length, max_length,
                                   price_per_cm_milli)
         SELECT $1, id, 'common', $2, $3, 10000 FROM fishing_spots WHERE key = 'river'",
    )
    .bind(id)
    .bind(min)
    .bind(max)
    .execute(pool)
    .await
    .unwrap();
    SpeciesId(id)
}

async fn fund(pool: &PgPool, user: UserId, days: i64) {
    let start = utc("2026-12-01T03:00:00Z");
    for day in 0..days {
        let mut tx = pool.begin().await.unwrap();
        common::checkin(&mut tx, user, start + Duration::days(day))
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
}

async fn cast(
    pool: &PgPool,
    user: UserId,
    now: DateTime<Utc>,
    settings: &FishingSettings,
    chance: bool,
) -> Result<fishing::CastStarted, FishError> {
    let mut tx = pool.begin().await?;
    let cast =
        fishing::start_cast(&mut tx, user, None, now, settings, &mut FixedRng { chance }).await?;
    tx.commit().await?;
    Ok(cast)
}

/// 던지고 입질 화면을 띄운 뒤 0.5초 만에 챔질합니다.
async fn catch_one(
    pool: &PgPool,
    user: UserId,
    now: DateTime<Utc>,
    settings: &FishingSettings,
) -> Result<fishing::Reel, FishError> {
    let cast = cast(pool, user, now, settings, false).await?;
    let mut tx = pool.begin().await?;
    fishing::mark_shown(&mut tx, user, cast.cast_id, cast.bite_at).await?;
    let reel_at = cast.bite_at + Duration::milliseconds(500);
    let reel = fishing::reel(&mut tx, user, cast.cast_id, reel_at, day(), settings).await?;
    tx.commit().await?;
    Ok(reel)
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

async fn assert_invariants(pool: &PgPool) {
    let wallets = count(
        pool,
        "SELECT count(*) FROM wallets w
         WHERE w.balance <> (SELECT coalesce(sum(amount), 0) FROM ledger l
                             WHERE l.user_id = w.user_id)",
    )
    .await;
    assert_eq!(wallets, 0, "wallet balance differs from ledger sum");
    let items = count(
        pool,
        "SELECT count(*) FROM inventories v
         WHERE v.quantity <> (
             SELECT coalesce(sum(delta), 0) FROM item_ledger l
             WHERE l.user_id = v.user_id AND l.item_id = v.item_id AND l.variant = v.variant
         )",
    )
    .await;
    assert_eq!(items, 0, "inventory differs from item ledger sum");
    let duels = count(
        pool,
        "SELECT count(*) FROM fishing_duels d
         WHERE d.status = 'settled'
           AND (SELECT coalesce(sum(amount), 0) FROM ledger l WHERE l.ref_id = d.id) <> 0",
    )
    .await;
    assert_eq!(duels, 0, "settled duel money does not net to zero");
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn first_cast_grants_rod_and_catch_fills_dex(pool: PgPool) {
    let carp = add_species(&pool, "carp", 300, 600).await;
    let settings = settings();

    let reel = catch_one(&pool, ALICE, utc("2026-12-11T03:00:00Z"), &settings)
        .await
        .unwrap();
    assert_eq!(reel.outcome, ReelOutcome::Caught);
    let fish = reel.fish.unwrap();
    assert_eq!(fish.species.species.id, carp);
    assert_eq!(fish.length, 300);
    assert!(fish.first_catch && fish.server_record);
    assert_eq!(fish.first_catch_bonus, 5 * 5);
    assert_eq!(reel.balance, Some(25));

    let storage = fishing::storage(&pool, ALICE, &settings).await.unwrap();
    assert_eq!(storage.rod_level, Some(0));
    assert_eq!(storage.held, 1);
    assert_eq!(storage.stacks[0].length, 300);

    let again = catch_one(&pool, ALICE, utc("2026-12-11T04:00:00Z"), &settings)
        .await
        .unwrap()
        .fish
        .unwrap();
    assert!(!again.first_catch && !again.server_record);
    assert_eq!(again.first_catch_bonus, 0);

    let dex = fishing::dex(&pool, ALICE).await.unwrap();
    let entry = dex.iter().find(|d| d.species.species.id == carp).unwrap();
    assert_eq!(entry.mine.unwrap().caught_count, 2);
    assert_eq!(entry.server_count, 2);
    assert_eq!(entry.first_discoverer, Some(ALICE));
    let ranking = fishing::ranking(&pool, carp, 10).await.unwrap();
    assert_eq!(ranking[0].user_id, ALICE);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn thief_fish_takes_rice_instead_of_storage(pool: PgPool) {
    // 1cm당 10, 6cm라 한 마리 가치는 60입니다.
    let thief = add_species(&pool, "thief", 60, 60).await;
    sqlx::query("UPDATE fish_species SET steals = TRUE WHERE item_id = $1")
        .bind(thief.0)
        .execute(&pool)
        .await
        .unwrap();
    fund(&pool, ALICE, 1).await;
    let settings = settings();

    let reel = catch_one(&pool, ALICE, utc("2026-12-11T03:00:00Z"), &settings)
        .await
        .unwrap();
    let fish = reel.fish.unwrap();
    assert_eq!(fish.species.species.id, thief);
    assert_eq!(fish.stolen, 60);
    assert_eq!(fish.first_catch_bonus, 0);
    assert_eq!(reel.balance, Some(40));

    let again = catch_one(&pool, ALICE, utc("2026-12-11T04:00:00Z"), &settings)
        .await
        .unwrap();
    assert_eq!(again.fish.unwrap().stolen, 40);
    assert_eq!(again.balance, Some(0));

    let broke = catch_one(&pool, ALICE, utc("2026-12-11T05:00:00Z"), &settings)
        .await
        .unwrap();
    assert_eq!(broke.fish.unwrap().stolen, 0);
    assert_eq!(broke.balance, None);

    let storage = fishing::storage(&pool, ALICE, &settings).await.unwrap();
    assert_eq!(storage.held, 0);
    let dex = fishing::dex(&pool, ALICE).await.unwrap();
    let entry = dex.iter().find(|d| d.species.species.id == thief).unwrap();
    assert_eq!(entry.mine.unwrap().caught_count, 3);
    let thefts = count(
        &pool,
        "SELECT count(*) FROM ledger WHERE reason = 'fish_theft' AND amount < 0",
    )
    .await;
    assert_eq!(thefts, 2);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn reel_before_bite_or_after_window_fails(pool: PgPool) {
    add_species(&pool, "carp", 300, 600).await;
    let settings = settings();
    let now = utc("2026-12-11T03:00:00Z");

    let first = cast(&pool, ALICE, now, &settings, false).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    let early = fishing::reel(&mut tx, ALICE, first.cast_id, now, day(), &settings)
        .await
        .unwrap();
    assert_eq!(early.outcome, ReelOutcome::TooEarly);
    assert!(matches!(
        fishing::reel(&mut tx, ALICE, first.cast_id, now, day(), &settings).await,
        Err(FishError::CastFinished)
    ));
    tx.commit().await.unwrap();

    let second = cast(&pool, ALICE, now, &settings, false).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    fishing::mark_shown(&mut tx, ALICE, second.cast_id, second.bite_at)
        .await
        .unwrap();
    let late_at = second.bite_at + Duration::seconds(60);
    let late = fishing::reel(&mut tx, ALICE, second.cast_id, late_at, day(), &settings)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(late.outcome, ReelOutcome::Missed);
    let storage = fishing::storage(&pool, ALICE, &settings).await.unwrap();
    assert_eq!(storage.held, 0);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn other_users_cannot_reel_my_cast(pool: PgPool) {
    add_species(&pool, "carp", 300, 600).await;
    let settings = settings();
    let now = utc("2026-12-11T03:00:00Z");
    let mine = cast(&pool, ALICE, now, &settings, false).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(matches!(
        fishing::reel(&mut tx, BOB, mine.cast_id, now, day(), &settings).await,
        Err(FishError::CastNotFound)
    ));
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn full_storage_blocks_casting(pool: PgPool) {
    add_species(&pool, "carp", 300, 600).await;
    let mut settings = settings();
    settings.storage_capacities = vec![1, 2];
    settings.storage_costs = vec![1];
    settings.storage_names = vec!["a".into(), "b".into()];

    catch_one(&pool, ALICE, utc("2026-12-11T03:00:00Z"), &settings)
        .await
        .unwrap();
    assert!(matches!(
        catch_one(&pool, ALICE, utc("2026-12-11T04:00:00Z"), &settings).await,
        Err(FishError::StorageFull)
    ));

    let mut tx = pool.begin().await.unwrap();
    let upgrade = fishing_shop::upgrade_storage(&mut tx, ALICE, &settings)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(upgrade.level, 1);
    catch_one(&pool, ALICE, utc("2026-12-11T05:00:00Z"), &settings)
        .await
        .unwrap();
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn selling_pays_the_full_value(pool: PgPool) {
    add_species(&pool, "carp", 300, 300).await;
    let mut settings = settings();
    settings.first_catch_multiplier = 0;
    for hour in 0..3 {
        let now = utc("2026-12-11T03:00:00Z") + Duration::hours(hour);
        catch_one(&pool, ALICE, now, &settings).await.unwrap();
    }
    // 30cm × 1cm당 10 = 한 마리 300
    let storage = fishing::storage(&pool, ALICE, &settings).await.unwrap();
    assert_eq!(storage.stacks[0].value, 300);

    let mut tx = pool.begin().await.unwrap();
    let sale = fishing_shop::sell(&mut tx, ALICE, SellTarget::All, &settings)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!((sale.sold, sale.payout), (3, 900));
    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), 900);

    let mut tx = pool.begin().await.unwrap();
    assert!(matches!(
        fishing_shop::sell(&mut tx, ALICE, SellTarget::All, &settings).await,
        Err(FishError::FishNotFound)
    ));
    drop(tx);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn enhancing_moves_rod_variant(pool: PgPool) {
    fund(&pool, ALICE, 5).await;
    let settings = settings();

    let mut tx = pool.begin().await.unwrap();
    let result =
        fishing_shop::enhance_rod(&mut tx, ALICE, &settings, &mut FixedRng { chance: true })
            .await
            .unwrap();
    tx.commit().await.unwrap();
    assert!(result.success);
    assert_eq!(
        (result.from_level, result.to_level, result.cost),
        (0, 1, 200)
    );
    let storage = fishing::storage(&pool, ALICE, &settings).await.unwrap();
    assert_eq!(storage.rod_level, Some(1));
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn failed_enhancements_build_pity_until_guaranteed_success(pool: PgPool) {
    fund(&pool, ALICE, 40).await;
    let settings = settings();
    let limit = settings.enhance.pity_limit;

    for expected in 1..=limit {
        let mut tx = pool.begin().await.unwrap();
        let result =
            fishing_shop::enhance_rod(&mut tx, ALICE, &settings, &mut FixedRng { chance: false })
                .await
                .unwrap();
        tx.commit().await.unwrap();
        assert!(!result.success);
        assert_eq!(result.fail_streak, expected);
    }
    let storage = fishing::storage(&pool, ALICE, &settings).await.unwrap();
    assert_eq!(
        (storage.rod_level, storage.rod_fail_streak),
        (Some(0), limit)
    );

    let mut tx = pool.begin().await.unwrap();
    let result =
        fishing_shop::enhance_rod(&mut tx, ALICE, &settings, &mut FixedRng { chance: false })
            .await
            .unwrap();
    tx.commit().await.unwrap();
    assert!(result.success && result.pity);
    assert_eq!(result.to_level, 1);
    let storage = fishing::storage(&pool, ALICE, &settings).await.unwrap();
    assert_eq!((storage.rod_level, storage.rod_fail_streak), (Some(1), 0));
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn aquarium_moves_fish_out_of_storage(pool: PgPool) {
    let carp = add_species(&pool, "carp", 300, 300).await;
    let settings = settings();
    catch_one(&pool, ALICE, utc("2026-12-11T03:00:00Z"), &settings)
        .await
        .unwrap();

    let mut tx = pool.begin().await.unwrap();
    let id = fishing_shop::put_in_aquarium(&mut tx, ALICE, carp, 300, &settings)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let storage = fishing::storage(&pool, ALICE, &settings).await.unwrap();
    assert_eq!(storage.held, 0);
    let aquarium = fishing_shop::aquarium(&pool, ALICE, &settings)
        .await
        .unwrap();
    assert_eq!((aquarium.slots, aquarium.fish.len()), (3, 1));

    let mut tx = pool.begin().await.unwrap();
    fishing_shop::take_from_aquarium(&mut tx, ALICE, id, &settings)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let storage = fishing::storage(&pool, ALICE, &settings).await.unwrap();
    assert_eq!(storage.held, 1);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn bottle_is_found_by_someone_else(pool: PgPool) {
    add_species(&pool, "carp", 300, 300).await;
    fund(&pool, BOB, 1).await;
    let mut settings = settings();
    settings.bottle.catch_bps = 10_000;

    let mut tx = pool.begin().await.unwrap();
    let thrown = fishing_social::throw_bottle(&mut tx, BOB, "  안녕하세요  ", &settings)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(thrown.balance, common::CHECKIN_REWARD - 10);

    let now = utc("2026-12-11T03:00:00Z");
    let started = cast(&pool, ALICE, now, &settings, true).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    fishing::mark_shown(&mut tx, ALICE, started.cast_id, started.bite_at)
        .await
        .unwrap();
    let reel = fishing::reel(
        &mut tx,
        ALICE,
        started.cast_id,
        started.bite_at,
        day(),
        &settings,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let bottle = reel.bottle.unwrap();
    assert_eq!(bottle.thrower_id, BOB);
    assert_eq!(bottle.message, "안녕하세요");
    assert_eq!(bottle.gift, 50);

    let mut conn = pool.acquire().await.unwrap();
    let letter = fishing_social::found_bottle(&mut conn, bottle.id)
        .await
        .unwrap();
    assert_eq!(letter.message, "안녕하세요");
    assert_eq!(letter.found_by, ALICE);
    drop(conn);

    let mut tx = pool.begin().await.unwrap();
    assert!(matches!(
        fishing_social::throw_bottle(&mut tx, BOB, "@everyone", &settings).await,
        Err(FishError::InvalidMessage(_))
    ));
    drop(tx);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn unfound_bottles_are_limited_per_thrower(pool: PgPool) {
    fund(&pool, BOB, 1).await;
    let mut settings = settings();
    settings.bottle.max_pending = 2;

    for text in ["하나", "둘"] {
        let mut tx = pool.begin().await.unwrap();
        fishing_social::throw_bottle(&mut tx, BOB, text, &settings)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
    let mut tx = pool.begin().await.unwrap();
    assert!(matches!(
        fishing_social::throw_bottle(&mut tx, BOB, "셋", &settings).await,
        Err(FishError::TooManyBottles)
    ));
    drop(tx);

    let mut conn = pool.acquire().await.unwrap();
    assert!(matches!(
        fishing_social::found_bottle(&mut conn, 1).await,
        Err(FishError::BottleNotFound)
    ));
    drop(conn);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn duel_escrows_stakes_and_pays_winner(pool: PgPool) {
    add_species(&pool, "carp", 300, 300).await;
    fund(&pool, ALICE, 1).await;
    fund(&pool, BOB, 1).await;
    let mut settings = settings();
    settings.duel.casts = 1;
    settings.first_catch_multiplier = 0;
    let now = utc("2026-12-11T03:00:00Z");

    let mut tx = pool.begin().await.unwrap();
    let duel = fishing_social::challenge(&mut tx, ALICE, BOB, 60, now, &settings)
        .await
        .unwrap();
    assert!(matches!(
        fishing_social::challenge(&mut tx, BOB, ALICE, 10, now, &settings).await,
        Err(FishError::DuelBusy)
    ));
    let duel = fishing_social::accept(&mut tx, BOB, duel.id, now, &settings)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(duel.status, DuelStatus::Active);
    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), 40);

    // 앨리스는 잡고, 밥은 너무 일찍 당겨 0점입니다.
    catch_one(&pool, ALICE, now, &settings).await.unwrap();
    let bobs = cast(&pool, BOB, now, &settings, false).await.unwrap();
    assert_eq!(bobs.duel_id, Some(duel.id));
    let mut tx = pool.begin().await.unwrap();
    fishing::reel(&mut tx, BOB, bobs.cast_id, now, day(), &settings)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let mut conn = pool.acquire().await.unwrap();
    let settled = fishing_social::latest_duel(&mut conn, ALICE, now)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(settled.status, DuelStatus::Settled);
    assert_eq!(settled.winner_id, Some(ALICE));
    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), 160);
    assert_eq!(wallet::balance(&pool, BOB).await.unwrap(), 40);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn duel_settles_as_draw_after_time_limit(pool: PgPool) {
    fund(&pool, ALICE, 1).await;
    fund(&pool, BOB, 1).await;
    let settings = settings();
    let now = utc("2026-12-11T03:00:00Z");

    let mut tx = pool.begin().await.unwrap();
    let duel = fishing_social::challenge(&mut tx, ALICE, BOB, 30, now, &settings)
        .await
        .unwrap();
    fishing_social::accept(&mut tx, BOB, duel.id, now, &settings)
        .await
        .unwrap();
    let later = now + Duration::hours(2);
    let settled = fishing_social::latest_duel(&mut tx, BOB, later)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(settled.status, DuelStatus::Settled);
    assert_eq!(settled.winner_id, None);
    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), 100);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn pending_duel_expires(pool: PgPool) {
    let settings = settings();
    let now = utc("2026-12-11T03:00:00Z");
    let mut tx = pool.begin().await.unwrap();
    let duel = fishing_social::challenge(&mut tx, ALICE, BOB, 0, now, &settings)
        .await
        .unwrap();
    let later = now + Duration::hours(1);
    assert!(matches!(
        fishing_social::accept(&mut tx, BOB, duel.id, later, &settings).await,
        Err(FishError::DuelExpired)
    ));
    let latest = fishing_social::latest_duel(&mut tx, ALICE, later)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(latest.status, DuelStatus::Expired);
}
