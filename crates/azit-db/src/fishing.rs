use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use azit_core::fishing::{self, CastTiming, FishingRng, Grade, ReelOutcome, Species, SpeciesId};
use azit_core::fishing_economy::has_room;
use azit_core::fishing_settings::FishingSettings;
use azit_core::fishing_social::BottleError;
use azit_core::inventory::{InventoryError, ItemId, ItemLedgerReason};
use azit_core::user::UserId;

use crate::fishing_social::{find_bottle, record_duel_cast, settle_duel_if_done};
use crate::inventory::{self, ItemError};
use crate::wallet::{apply_entry, ensure_user, lock_wallet};

/// 낚싯대 아이템의 고정 key
pub const ROD_ITEM_KEY: &str = "fishing_rod";

/// 낚시 작업이 실패한 이유
#[derive(Debug)]
pub enum FishError {
    /// 낚시터가 없거나 꺼진 경우
    SpotNotFound,
    SpotLocked,
    SpotAlreadyUnlocked,
    /// 낚시터에 잡을 어종이 없는 경우
    NoSpecies,
    StorageFull,
    /// 낚시가 없거나 이 유저의 낚시가 아닌 경우
    CastNotFound,
    CastFinished,
    /// 팔거나 옮길 물고기가 없는 경우
    FishNotFound,
    /// 미리 본 판매 뒤에 보관함이나 오늘 판매액이 바뀐 경우
    StaleSale,
    AquariumFull,
    /// 더 올릴 단계가 없는 경우
    MaxLevel,
    InsufficientFunds,
    /// 운영 설정이나 카탈로그 값이 규칙에 맞지 않는 경우
    InvalidSettings,
    InvalidMessage(BottleError),
    BottleNotFound,
    /// 건져지지 않은 병이 이미 한도만큼 떠 있는 경우
    TooManyBottles,
    /// 대결이 없거나 이 유저가 처리할 수 없는 경우
    DuelNotFound,
    /// 이미 신청했거나 진행 중인 대결이 있는 경우
    DuelBusy,
    /// 자기 자신이나 봇에게 대결을 신청한 경우
    InvalidOpponent,
    InvalidStake,
    /// 수락 시간이 지난 경우
    DuelExpired,
    /// 금액·수량이 i64 범위를 넘어가는 경우
    Overflow,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for FishError {
    fn from(err: sqlx::Error) -> Self {
        FishError::Db(err)
    }
}

impl From<ItemError> for FishError {
    fn from(err: ItemError) -> Self {
        match err {
            ItemError::Db(err) => FishError::Db(err),
            ItemError::Rule(InventoryError::InsufficientQuantity) => FishError::FishNotFound,
            ItemError::Rule(InventoryError::QuantityOverflow) => FishError::Overflow,
            ItemError::Rule(_) | ItemError::ItemUnavailable => FishError::InvalidSettings,
        }
    }
}

/// 카탈로그의 어종
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeciesInfo {
    pub species: Species,
    pub name: String,
    pub description: String,
    pub spot_key: String,
}

/// 낚시터
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub id: i64,
    pub key: String,
    pub name: String,
    pub unlock_cost: i64,
    /// 이 유저가 쓸 수 있는지
    pub unlocked: bool,
}

/// 낚시꾼의 보관함·수족관 단계와 낚싯대 강화 연속 실패 횟수
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fisher {
    pub storage_level: u32,
    pub aquarium_level: u32,
    pub rod_fail_streak: u32,
}

/// 던진 낚싯대
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastStarted {
    pub cast_id: Uuid,
    pub spot_name: String,
    pub rod_level: u32,
    /// 처음 낚시해서 +0 낚싯대를 받았는지
    pub rod_granted: bool,
    pub bite_at: DateTime<Utc>,
    /// 던진 뒤 입질까지 걸리는 시간 (밀리초)
    pub wait_ms: i64,
    /// 입질 화면이 뜬 뒤 챔질할 수 있는 시간 (밀리초)
    pub window_ms: i64,
    /// 대결에 기록되는 낚시면 그 대결
    pub duel_id: Option<Uuid>,
}

/// 낚아 올린 물고기
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaughtFish {
    pub species: SpeciesInfo,
    pub length: i32,
    pub value: i64,
    /// 처음 잡은 어종인지
    pub first_catch: bool,
    /// 내 최대 길이 기록을 넘었는지
    pub personal_record: bool,
    /// 서버 최대 길이 기록을 넘었는지
    pub server_record: bool,
    pub first_catch_bonus: i64,
    pub todays_fish_bonus: i64,
    /// 쌀을 뺏어 가는 물고기에게 뺏긴 금액 (가치에서 잔액만큼으로 줄인 값)
    pub stolen: i64,
    /// 채널에 알릴 만한지 (등급이 높거나 서버 기록)
    pub announce: bool,
}

/// 함께 건진 병 편지
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundBottle {
    pub id: i64,
    pub thrower_id: UserId,
    pub message: String,
    pub gift: i64,
}

/// 챔질 결과
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reel {
    pub outcome: ReelOutcome,
    pub fish: Option<CaughtFish>,
    pub bottle: Option<FoundBottle>,
    pub duel_id: Option<Uuid>,
    /// 보상을 받은 뒤 잔액 (보상이 없으면 None)
    pub balance: Option<i64>,
}

/// 보관함의 물고기 한 묶음 (같은 어종·같은 길이)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FishStack {
    pub species: SpeciesInfo,
    pub length: i32,
    pub quantity: i64,
    /// 한 마리 가치
    pub value: i64,
}

/// 보관함 상태
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Storage {
    pub level: u32,
    pub name: String,
    pub capacity: i64,
    pub held: i64,
    pub stacks: Vec<FishStack>,
    /// 낚싯대 강화 단계 (낚싯대가 없으면 None)
    pub rod_level: Option<u32>,
    /// 낚싯대 강화 연속 실패 횟수
    pub rod_fail_streak: u32,
}

/// 낚시터에서 나올 수 있는 어종과 낚싯대 단계
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotPool {
    pub spot_name: String,
    /// 변종 포함
    pub species: Vec<Species>,
    /// 낚싯대가 없으면 None
    pub rod_level: Option<u32>,
    pub rod_fail_streak: u32,
}

/// 도감 한 줄
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DexEntry {
    pub species: SpeciesInfo,
    /// 내 기록 (못 잡았으면 None)
    pub mine: Option<DexRecord>,
    /// 서버 전체에서 잡힌 수
    pub server_count: i64,
    pub first_discoverer: Option<UserId>,
}

/// 내 도감 기록
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DexRecord {
    pub caught_count: i64,
    pub max_length: i32,
    pub first_caught_at: DateTime<Utc>,
}

/// 어종별 최대 길이 랭킹 한 줄
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RankingEntry {
    pub user_id: UserId,
    pub max_length: i32,
    pub caught_at: DateTime<Utc>,
}

/// 어종 정보 카드에 쓰는 서버 기록
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpeciesRecords {
    /// 서버 전체에서 잡힌 수
    pub server_count: i64,
    pub my_count: i64,
    pub first_discoverer: Option<UserId>,
    /// 가장 많이 잡은 사람과 그 수
    pub most_caught: Option<(UserId, i64)>,
    /// 가장 긴 기록 (0.1cm)
    pub longest: Option<(UserId, i32)>,
    /// 가장 짧은 기록 (0.1cm)
    pub shortest: Option<(UserId, i32)>,
}

/// 낚싯대를 던집니다. 호출하는 쪽이 연 트랜잭션 안에서 불러야 합니다.
///
/// 결과(어종·길이)와 입질 시각을 지금 정해 저장합니다. 진행 중인 낚시가 있으면 포기한 것으로
/// 처리합니다.
///
/// # Arguments
/// - `spot_key`: 낚시터 (없으면 기본 낚시터)
pub async fn start_cast(
    conn: &mut PgConnection,
    user: UserId,
    spot_key: Option<&str>,
    now: DateTime<Utc>,
    settings: &FishingSettings,
    rng: &mut (impl FishingRng + Send),
) -> Result<CastStarted, FishError> {
    if !settings.timing.is_valid() {
        return Err(FishError::InvalidSettings);
    }
    let fisher = lock_fisher(conn, user).await?;
    let spot = resolve_spot(conn, user, spot_key).await?;
    if !spot.unlocked {
        return Err(FishError::SpotLocked);
    }

    let abandoned = sqlx::query_scalar!(
        "UPDATE fishing_casts SET status = 'abandoned', resolved_at = $2
         WHERE user_id = $1 AND status = 'active'
         RETURNING duel_id",
        user.0,
        now
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(Some(duel_id)) = abandoned {
        settle_duel_if_done(conn, duel_id, now).await?;
    }

    let cast_id = Uuid::new_v4();
    let (rod_level, rod_granted) = ensure_rod(conn, user, cast_id).await?;
    let (capacity, _) = settings.storage(fisher.storage_level);
    if !has_room(fish_held(conn, user).await?, capacity, 1) {
        return Err(FishError::StorageFull);
    }

    let pool = spot_species(conn, spot.id).await?;
    let catch =
        fishing::draw_catch(&pool, rod_level, &settings.catch, rng).map_err(|err| match err {
            fishing::FishingError::NoSpecies => FishError::NoSpecies,
            _ => FishError::InvalidSettings,
        })?;
    let wait_ms = fishing::draw_wait_ms(&settings.timing, rod_level, rng);
    let timing = fishing::cast_timing(now, wait_ms, rod_level, &settings.timing);

    let bottle = if rng.chance(settings.bottle.catch_bps) {
        find_bottle(conn, user).await?
    } else {
        None
    };
    let bottle_gift = if bottle.is_some() && rng.chance(settings.bottle.gift_bps) {
        settings.bottle.gift_amount.max(0)
    } else {
        0
    };
    let duel_id = record_duel_cast(conn, user, now).await?;

    sqlx::query!(
        "INSERT INTO fishing_casts
             (id, user_id, spot_id, species_id, length, value, rod_level, started_at,
              bite_at, window_ms, expires_at, status, bottle_id, bottle_gift, duel_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, 'active', $12, $13, $14)",
        cast_id,
        user.0,
        spot.id,
        catch.species.0,
        catch.length,
        catch.value,
        i32::try_from(rod_level).unwrap_or(i32::MAX),
        now,
        timing.bite_at,
        timing.window_ms,
        timing.expires_at,
        bottle,
        bottle_gift,
        duel_id
    )
    .execute(&mut *conn)
    .await?;

    Ok(CastStarted {
        cast_id,
        spot_name: spot.name,
        rod_level,
        rod_granted,
        bite_at: timing.bite_at,
        wait_ms,
        window_ms: timing.window_ms,
        duel_id,
    })
}

/// 입질 화면을 띄웠다고 기록합니다. 이 시각부터 챔질 시간이 흐릅니다.
///
/// 이미 기록했으면 처음 기록을 유지합니다.
pub async fn mark_shown(
    conn: &mut PgConnection,
    user: UserId,
    cast_id: Uuid,
    now: DateTime<Utc>,
) -> Result<DateTime<Utc>, FishError> {
    let cast = lock_cast(conn, user, cast_id).await?;
    if cast.status != "active" {
        return Err(FishError::CastFinished);
    }
    if let Some(shown) = cast.timing.shown_at {
        return Ok(shown);
    }
    let shown = fishing::shown_at(&cast.timing, now);
    sqlx::query!(
        "UPDATE fishing_casts SET shown_at = $2 WHERE id = $1",
        cast_id,
        shown
    )
    .execute(&mut *conn)
    .await?;
    Ok(shown)
}

/// 챔질합니다. 호출하는 쪽이 연 트랜잭션 안에서 불러야 합니다.
///
/// # Arguments
/// - `day`: 오늘의 물고기를 정하는 날짜 (출석 기준 시간대)
pub async fn reel(
    conn: &mut PgConnection,
    user: UserId,
    cast_id: Uuid,
    now: DateTime<Utc>,
    day: NaiveDate,
    settings: &FishingSettings,
) -> Result<Reel, FishError> {
    // 낚시를 시작할 때와 같은 순서(낚시꾼 → 낚시)로 잠가 교착을 막습니다.
    let fisher = lock_fisher(conn, user).await?;
    let cast = lock_cast(conn, user, cast_id).await?;
    if cast.status != "active" {
        return Err(FishError::CastFinished);
    }
    let outcome = fishing::judge_reel(&cast.timing, now);
    if outcome != ReelOutcome::Caught {
        let status = if outcome == ReelOutcome::TooEarly {
            "early"
        } else {
            "missed"
        };
        finish_cast(conn, cast_id, status, now).await?;
        if let Some(duel_id) = cast.duel_id {
            settle_duel_if_done(conn, duel_id, now).await?;
        }
        return Ok(Reel {
            outcome,
            fish: None,
            bottle: None,
            duel_id: cast.duel_id,
            balance: None,
        });
    }

    let species = species_info(conn, SpeciesId(cast.species_id)).await?;
    // 쌀을 뺏어 가는 물고기는 보관함에 들어가지 않으므로 보관함이 가득 차도 잡힙니다.
    if !species.species.steals {
        let (capacity, _) = settings.storage(fisher.storage_level);
        if !has_room(fish_held(conn, user).await?, capacity, 1) {
            return Err(FishError::StorageFull);
        }
        inventory::grant_variant(
            conn,
            user,
            ItemId(cast.species_id),
            i64::from(cast.length),
            1,
            ItemLedgerReason::Catch,
            cast_id,
        )
        .await?;
    }

    let record = record_dex(conn, user, &species.species, cast.length, now).await?;
    let first_catch_bonus = if record.first_catch {
        fishing::first_catch_bonus(
            &species.species,
            &settings.grade_values,
            settings.first_catch_multiplier,
        )
    } else {
        0
    };
    let todays_fish_bonus =
        claim_todays_fish(conn, user, day, species.species.id, settings).await?;
    let bottle = match cast.bottle_id {
        Some(id) => open_bottle(conn, user, id, cast.bottle_gift, now).await?,
        None => None,
    };

    finish_cast(conn, cast_id, "caught", now).await?;
    if let Some(duel_id) = cast.duel_id {
        if !species.species.steals {
            add_duel_score(conn, duel_id, user, cast.value).await?;
        }
        settle_duel_if_done(conn, duel_id, now).await?;
    }

    let gift = bottle.as_ref().map_or(0, |b| b.gift);
    let rewarded = pay_rewards(
        conn,
        user,
        &[first_catch_bonus, todays_fish_bonus, gift],
        cast_id,
    )
    .await?;
    let (stolen, balance) = if species.species.steals {
        match take_rice(conn, user, cast.value, cast_id).await? {
            Some((stolen, balance)) => (stolen, Some(balance)),
            None => (0, rewarded),
        }
    } else {
        (0, rewarded)
    };

    let announce = species.species.grade >= settings.announce_min_grade || record.server_record;
    Ok(Reel {
        outcome,
        fish: Some(CaughtFish {
            species,
            length: cast.length,
            value: cast.value,
            first_catch: record.first_catch,
            personal_record: record.personal_record,
            server_record: record.server_record,
            first_catch_bonus,
            todays_fish_bonus,
            stolen,
            announce,
        }),
        bottle,
        duel_id: cast.duel_id,
        balance,
    })
}

/// 보관함 상태를 조회합니다.
pub async fn storage(
    pool: &PgPool,
    user: UserId,
    settings: &FishingSettings,
) -> Result<Storage, sqlx::Error> {
    let mut conn = pool.acquire().await?;
    let level = sqlx::query_scalar!(
        "SELECT storage_level FROM fishers WHERE user_id = $1",
        user.0
    )
    .fetch_optional(&mut *conn)
    .await?
    .unwrap_or(0);
    let level = u32::try_from(level).unwrap_or(0);
    let (capacity, name) = settings.storage(level);
    let stacks = fish_stacks(&mut conn, user, false, settings.catch.price_scale_bps).await?;
    let held = stacks.iter().map(|s| s.quantity).sum();
    let rod_level = rod_level(&mut conn, user).await?;
    let rod_fail_streak = rod_fail_streak(&mut conn, user).await?;
    Ok(Storage {
        level,
        name: name.to_owned(),
        capacity,
        held,
        stacks,
        rod_level,
        rod_fail_streak,
    })
}

/// 확률 안내용으로 낚시터의 어종과 내 낚싯대 단계를 조회합니다. 잠긴 낚시터도 조회합니다.
///
/// # Arguments
/// - `spot_key`: 낚시터 (없으면 기본 낚시터)
pub async fn spot_pool(
    pool: &PgPool,
    user: UserId,
    spot_key: Option<&str>,
) -> Result<SpotPool, FishError> {
    let mut conn = pool.acquire().await?;
    let spot = resolve_spot(&mut conn, user, spot_key).await?;
    let species = spot_species(&mut conn, spot.id).await?;
    let rod_level = rod_level(&mut conn, user).await?;
    let rod_fail_streak = rod_fail_streak(&mut conn, user).await?;
    Ok(SpotPool {
        spot_name: spot.name,
        species,
        rod_level,
        rod_fail_streak,
    })
}

/// 지급 중인 어종을 낚시터·ID 순으로 조회합니다.
pub async fn catalog(pool: &PgPool) -> Result<Vec<SpeciesInfo>, sqlx::Error> {
    let mut conn = pool.acquire().await?;
    all_species(&mut conn).await
}

/// 낚시터 목록을 조회합니다.
pub async fn spots(pool: &PgPool, user: UserId) -> Result<Vec<Spot>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"SELECT s.id, s.key, s.name, s.unlock_cost,
                  (s.unlock_cost = 0 OR u.user_id IS NOT NULL) AS "unlocked!"
           FROM fishing_spots s
           LEFT JOIN fisher_spots u ON u.spot_id = s.id AND u.user_id = $1
           WHERE s.is_active
           ORDER BY s.sort_order, s.id"#,
        user.0
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Spot {
            id: row.id,
            key: row.key,
            name: row.name,
            unlock_cost: row.unlock_cost,
            unlocked: row.unlocked,
        })
        .collect())
}

/// 도감을 조회합니다. 아직 아무도 못 잡은 어종도 포함합니다.
pub async fn dex(pool: &PgPool, user: UserId) -> Result<Vec<DexEntry>, sqlx::Error> {
    let species = catalog(pool).await?;
    let rows = sqlx::query!(
        r#"SELECT f.item_id AS species_id,
                  mine.caught_count AS "caught_count?",
                  mine.max_length AS "max_length?",
                  mine.first_caught_at AS "first_caught_at?",
                  coalesce((SELECT sum(d.caught_count) FROM fish_dex d
                            WHERE d.species_id = f.item_id), 0)::BIGINT AS "server_count!",
                  (SELECT d.user_id FROM fish_dex d WHERE d.species_id = f.item_id
                   ORDER BY d.first_caught_at, d.user_id LIMIT 1) AS first_discoverer
           FROM fish_species f
           LEFT JOIN fish_dex mine ON mine.species_id = f.item_id AND mine.user_id = $1"#,
        user.0
    )
    .fetch_all(pool)
    .await?;

    Ok(species
        .into_iter()
        .map(|info| {
            let row = rows.iter().find(|row| row.species_id == info.species.id.0);
            let mine = row.and_then(|row| {
                Some(DexRecord {
                    caught_count: row.caught_count?,
                    max_length: row.max_length?,
                    first_caught_at: row.first_caught_at?,
                })
            });
            DexEntry {
                mine,
                server_count: row.map_or(0, |row| row.server_count),
                first_discoverer: row.and_then(|row| row.first_discoverer).map(UserId),
                species: info,
            }
        })
        .collect())
}

/// 어종별 최대 길이 랭킹을 조회합니다. 같은 길이면 먼저 잡은 사람이 앞입니다.
pub async fn ranking(
    pool: &PgPool,
    species: SpeciesId,
    limit: i64,
) -> Result<Vec<RankingEntry>, sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT user_id, max_length, max_length_at FROM fish_dex
         WHERE species_id = $1
         ORDER BY max_length DESC, max_length_at, user_id
         LIMIT $2",
        species.0,
        limit
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| RankingEntry {
            user_id: UserId(row.user_id),
            max_length: row.max_length,
            caught_at: row.max_length_at,
        })
        .collect())
}

/// 어종 한 종의 서버 기록을 조회합니다. 같은 기록이면 먼저 세운 사람이 앞입니다.
pub async fn species_records(
    pool: &PgPool,
    user: UserId,
    species: SpeciesId,
) -> Result<SpeciesRecords, sqlx::Error> {
    let dex = sqlx::query!(
        r#"SELECT coalesce(sum(caught_count), 0)::BIGINT AS "server_count!",
                  coalesce(sum(caught_count) FILTER (WHERE user_id = $2), 0)::BIGINT
                      AS "my_count!",
                  (SELECT d.user_id FROM fish_dex d WHERE d.species_id = $1
                   ORDER BY d.first_caught_at, d.user_id LIMIT 1) AS first_discoverer,
                  (SELECT d.user_id FROM fish_dex d WHERE d.species_id = $1
                   ORDER BY d.caught_count DESC, d.first_caught_at, d.user_id LIMIT 1)
                      AS most_caught_by,
                  (SELECT max(d.caught_count)::BIGINT FROM fish_dex d WHERE d.species_id = $1)
                      AS most_caught,
                  (SELECT d.user_id FROM fish_dex d WHERE d.species_id = $1
                   ORDER BY d.max_length DESC, d.max_length_at, d.user_id LIMIT 1) AS longest_by,
                  (SELECT max(d.max_length) FROM fish_dex d WHERE d.species_id = $1) AS longest
           FROM fish_dex WHERE species_id = $1"#,
        species.0,
        user.0
    )
    .fetch_one(pool)
    .await?;
    let shortest = sqlx::query!(
        "SELECT user_id, length FROM fishing_casts
         WHERE species_id = $1 AND status = 'caught'
         ORDER BY length, resolved_at, user_id
         LIMIT 1",
        species.0
    )
    .fetch_optional(pool)
    .await?;
    Ok(SpeciesRecords {
        server_count: dex.server_count,
        my_count: dex.my_count,
        first_discoverer: dex.first_discoverer.map(UserId),
        most_caught: dex
            .most_caught_by
            .zip(dex.most_caught)
            .map(|(id, n)| (UserId(id), n)),
        longest: dex
            .longest_by
            .zip(dex.longest)
            .map(|(id, n)| (UserId(id), n)),
        shortest: shortest.map(|row| (UserId(row.user_id), row.length)),
    })
}

/// 그날의 오늘의 물고기를 구합니다.
pub async fn todays_fish(
    pool: &PgPool,
    day: NaiveDate,
) -> Result<Option<SpeciesInfo>, sqlx::Error> {
    let species = catalog(pool).await?;
    Ok(todays_fish_of(&species, day).cloned())
}

/// 그날 오늘의 물고기를 이미 잡아 보너스를 받았는지 봅니다.
pub async fn todays_fish_claimed(
    pool: &PgPool,
    user: UserId,
    day: NaiveDate,
) -> Result<bool, sqlx::Error> {
    let claimed = sqlx::query_scalar!(
        "SELECT todays_fish_claimed FROM fishing_daily WHERE user_id = $1 AND day = $2",
        user.0,
        day
    )
    .fetch_optional(pool)
    .await?;
    Ok(claimed.unwrap_or(false))
}

/// 오늘의 물고기를 카탈로그에서 고릅니다.
pub fn todays_fish_of(species: &[SpeciesInfo], day: NaiveDate) -> Option<&SpeciesInfo> {
    let pool: Vec<Species> = species.iter().map(|info| info.species).collect();
    let candidates = fishing::todays_fish_candidates(&pool);
    let id = fishing::todays_fish(day, &candidates)?;
    species.iter().find(|info| info.species.id == id)
}

/// 낚시꾼 행을 만들고 잠급니다.
pub(crate) async fn lock_fisher(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Fisher, sqlx::Error> {
    ensure_user(conn, user, false).await?;
    sqlx::query!(
        "INSERT INTO fishers (user_id) VALUES ($1) ON CONFLICT DO NOTHING",
        user.0
    )
    .execute(&mut *conn)
    .await?;
    let row = sqlx::query!(
        "SELECT storage_level, aquarium_level, rod_fail_streak FROM fishers
         WHERE user_id = $1 FOR UPDATE",
        user.0
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(Fisher {
        storage_level: u32::try_from(row.storage_level).unwrap_or(0),
        aquarium_level: u32::try_from(row.aquarium_level).unwrap_or(0),
        rod_fail_streak: u32::try_from(row.rod_fail_streak).unwrap_or(0),
    })
}

/// 보관함에 든 물고기 수를 셉니다.
pub(crate) async fn fish_held(conn: &mut PgConnection, user: UserId) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT coalesce(sum(v.quantity), 0)::BIGINT AS "held!"
           FROM inventories v
           JOIN fish_species f ON f.item_id = v.item_id
           WHERE v.user_id = $1"#,
        user.0
    )
    .fetch_one(&mut *conn)
    .await
}

/// 보관함의 물고기 묶음을 어종·길이 순으로 조회합니다.
///
/// # Arguments
/// - `lock`: 팔거나 옮기기 전에 보유 행을 잠글지
/// - `price_scale_bps`: 가치에 곱하는 배율
pub(crate) async fn fish_stacks(
    conn: &mut PgConnection,
    user: UserId,
    lock: bool,
    price_scale_bps: u32,
) -> Result<Vec<FishStack>, sqlx::Error> {
    if lock {
        sqlx::query!(
            "SELECT v.item_id FROM inventories v
             JOIN fish_species f ON f.item_id = v.item_id
             WHERE v.user_id = $1
             ORDER BY v.item_id, v.variant
             FOR UPDATE OF v",
            user.0
        )
        .fetch_all(&mut *conn)
        .await?;
    }
    let rows = sqlx::query!(
        r#"SELECT f.item_id, f.grade, f.min_length, f.max_length, f.price_per_cm_milli,
                  f.weight, f.length_exponent, f.variant_of, f.is_junk, f.steals,
                  i.name, i.description, s.key AS spot_key, v.variant, v.quantity
           FROM inventories v
           JOIN fish_species f ON f.item_id = v.item_id
           JOIN items i ON i.id = f.item_id
           JOIN fishing_spots s ON s.id = f.spot_id
           WHERE v.user_id = $1 AND v.quantity > 0
           ORDER BY f.item_id, v.variant"#,
        user.0
    )
    .fetch_all(&mut *conn)
    .await?;

    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let info = SpeciesRow {
                item_id: row.item_id,
                grade: row.grade,
                min_length: row.min_length,
                max_length: row.max_length,
                price_per_cm_milli: row.price_per_cm_milli,
                weight: row.weight,
                length_exponent: row.length_exponent,
                variant_of: row.variant_of,
                is_junk: row.is_junk,
                steals: row.steals,
                name: row.name,
                description: row.description,
                spot_key: row.spot_key,
            }
            .into_info()?;
            let length = i32::try_from(row.variant).ok()?;
            let value = fishing::fish_value(&info.species, length, price_scale_bps).unwrap_or(0);
            Some(FishStack {
                species: info,
                length,
                quantity: row.quantity,
                value,
            })
        })
        .collect())
}

/// 낚싯대 강화 단계를 조회합니다. 낚싯대가 없으면 None입니다.
pub(crate) async fn rod_level(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Option<u32>, sqlx::Error> {
    let level = sqlx::query_scalar!(
        "SELECT v.variant FROM inventories v
         JOIN items i ON i.id = v.item_id
         WHERE v.user_id = $1 AND i.key = $2 AND v.quantity > 0
         ORDER BY v.variant DESC
         LIMIT 1",
        user.0,
        ROD_ITEM_KEY
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(level.map(|level| u32::try_from(level).unwrap_or(0)))
}

/// 낚싯대 강화 연속 실패 횟수를 조회합니다.
async fn rod_fail_streak(conn: &mut PgConnection, user: UserId) -> Result<u32, sqlx::Error> {
    let streak = sqlx::query_scalar!(
        "SELECT rod_fail_streak FROM fishers WHERE user_id = $1",
        user.0
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(streak.map_or(0, |n| u32::try_from(n).unwrap_or(0)))
}

pub(crate) async fn rod_item(conn: &mut PgConnection) -> Result<ItemId, FishError> {
    sqlx::query_scalar!("SELECT id FROM items WHERE key = $1", ROD_ITEM_KEY)
        .fetch_optional(&mut *conn)
        .await?
        .map(ItemId)
        .ok_or(FishError::InvalidSettings)
}

/// 낚싯대가 없으면 +0 낚싯대를 줍니다. (강화 단계, 새로 줬는지)를 돌려줍니다.
pub(crate) async fn ensure_rod(
    conn: &mut PgConnection,
    user: UserId,
    ref_id: Uuid,
) -> Result<(u32, bool), FishError> {
    if let Some(level) = rod_level(conn, user).await? {
        return Ok((level, false));
    }
    let rod = rod_item(conn).await?;
    inventory::grant_variant(conn, user, rod, 0, 1, ItemLedgerReason::Starter, ref_id).await?;
    Ok((0, true))
}

/// 보상 금액들을 차례로 지급하고, 지급했으면 마지막 잔액을 돌려줍니다.
pub(crate) async fn pay_rewards(
    conn: &mut PgConnection,
    user: UserId,
    amounts: &[i64],
    ref_id: Uuid,
) -> Result<Option<i64>, FishError> {
    if amounts.iter().all(|amount| *amount <= 0) {
        return Ok(None);
    }
    let mut balance = lock_wallet(conn, user).await?;
    for amount in amounts {
        let entry = fishing::reward(user, *amount, balance).map_err(|_| FishError::Overflow)?;
        if let Some(entry) = entry {
            apply_entry(conn, &entry, ref_id).await?;
            balance = entry.balance_after;
        }
    }
    Ok(Some(balance))
}

/// 쌀을 뺏어 가는 물고기가 가치만큼 쌀을 가져갑니다. 가져갔으면 금액과 남은 잔액을 돌려줍니다.
async fn take_rice(
    conn: &mut PgConnection,
    user: UserId,
    amount: i64,
    ref_id: Uuid,
) -> Result<Option<(i64, i64)>, FishError> {
    if amount <= 0 {
        return Ok(None);
    }
    let balance = lock_wallet(conn, user).await?;
    let Some(entry) = fishing::steal(user, amount, balance) else {
        return Ok(None);
    };
    apply_entry(conn, &entry, ref_id).await?;
    Ok(Some((-entry.amount, entry.balance_after)))
}

pub(crate) async fn species_info(
    conn: &mut PgConnection,
    id: SpeciesId,
) -> Result<SpeciesInfo, FishError> {
    let row = sqlx::query_as!(
        SpeciesRow,
        r#"SELECT f.item_id, f.grade, f.min_length, f.max_length, f.price_per_cm_milli,
                  f.weight, f.length_exponent, f.variant_of, f.is_junk, f.steals,
                  i.name, i.description, s.key AS spot_key
           FROM fish_species f
           JOIN items i ON i.id = f.item_id
           JOIN fishing_spots s ON s.id = f.spot_id
           WHERE f.item_id = $1"#,
        id.0
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.and_then(SpeciesRow::into_info)
        .ok_or(FishError::FishNotFound)
}

struct SpeciesRow {
    item_id: i64,
    grade: String,
    min_length: i32,
    max_length: i32,
    price_per_cm_milli: i64,
    weight: i32,
    length_exponent: Option<i32>,
    variant_of: Option<i64>,
    is_junk: bool,
    steals: bool,
    name: String,
    description: String,
    spot_key: String,
}

impl SpeciesRow {
    fn into_info(self) -> Option<SpeciesInfo> {
        let species = Species {
            id: SpeciesId(self.item_id),
            grade: Grade::from_key(&self.grade)?,
            min_length: self.min_length,
            max_length: self.max_length,
            price_per_cm_milli: self.price_per_cm_milli,
            weight: u32::try_from(self.weight).ok()?,
            length_exponent: self.length_exponent.map(u32::try_from).transpose().ok()?,
            variant_of: self.variant_of.map(SpeciesId),
            is_junk: self.is_junk,
            steals: self.steals,
        };
        Some(SpeciesInfo {
            species,
            name: self.name,
            description: self.description,
            spot_key: self.spot_key,
        })
    }
}

struct CastRow {
    status: String,
    species_id: i64,
    length: i32,
    value: i64,
    timing: CastTiming,
    bottle_id: Option<i64>,
    bottle_gift: i64,
    duel_id: Option<Uuid>,
}

struct DexUpdate {
    first_catch: bool,
    personal_record: bool,
    server_record: bool,
}

async fn lock_cast(
    conn: &mut PgConnection,
    user: UserId,
    cast_id: Uuid,
) -> Result<CastRow, FishError> {
    let row = sqlx::query!(
        "SELECT status, species_id, length, value, bite_at, shown_at, window_ms, expires_at,
                bottle_id, bottle_gift, duel_id
         FROM fishing_casts WHERE id = $1 AND user_id = $2
         FOR UPDATE",
        cast_id,
        user.0
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(FishError::CastNotFound)?;
    Ok(CastRow {
        status: row.status,
        species_id: row.species_id,
        length: row.length,
        value: row.value,
        timing: CastTiming {
            bite_at: row.bite_at,
            shown_at: row.shown_at,
            window_ms: row.window_ms,
            expires_at: row.expires_at,
        },
        bottle_id: row.bottle_id,
        bottle_gift: row.bottle_gift,
        duel_id: row.duel_id,
    })
}

async fn finish_cast(
    conn: &mut PgConnection,
    cast_id: Uuid,
    status: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE fishing_casts SET status = $2, resolved_at = $3 WHERE id = $1",
        cast_id,
        status,
        now
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn resolve_spot(
    conn: &mut PgConnection,
    user: UserId,
    key: Option<&str>,
) -> Result<Spot, FishError> {
    let row = sqlx::query!(
        r#"SELECT s.id, s.key, s.name, s.unlock_cost,
                  (s.unlock_cost = 0 OR u.user_id IS NOT NULL) AS "unlocked!"
           FROM fishing_spots s
           LEFT JOIN fisher_spots u ON u.spot_id = s.id AND u.user_id = $1
           WHERE s.is_active AND ($2::TEXT IS NULL OR s.key = $2)
           ORDER BY s.unlock_cost, s.sort_order, s.id
           LIMIT 1"#,
        user.0,
        key
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(FishError::SpotNotFound)?;
    Ok(Spot {
        id: row.id,
        key: row.key,
        name: row.name,
        unlock_cost: row.unlock_cost,
        unlocked: row.unlocked,
    })
}

async fn spot_species(conn: &mut PgConnection, spot_id: i64) -> Result<Vec<Species>, FishError> {
    let rows = sqlx::query_as!(
        SpeciesRow,
        r#"SELECT f.item_id, f.grade, f.min_length, f.max_length, f.price_per_cm_milli,
                  f.weight, f.length_exponent, f.variant_of, f.is_junk, f.steals,
                  i.name, i.description, s.key AS spot_key
           FROM fish_species f
           JOIN items i ON i.id = f.item_id
           JOIN fishing_spots s ON s.id = f.spot_id
           WHERE f.spot_id = $1 AND i.is_active"#,
        spot_id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(SpeciesRow::into_info)
        .map(|info| info.species)
        .collect())
}

async fn all_species(conn: &mut PgConnection) -> Result<Vec<SpeciesInfo>, sqlx::Error> {
    let rows = sqlx::query_as!(
        SpeciesRow,
        r#"SELECT f.item_id, f.grade, f.min_length, f.max_length, f.price_per_cm_milli,
                  f.weight, f.length_exponent, f.variant_of, f.is_junk, f.steals,
                  i.name, i.description, s.key AS spot_key
           FROM fish_species f
           JOIN items i ON i.id = f.item_id
           JOIN fishing_spots s ON s.id = f.spot_id
           WHERE i.is_active AND s.is_active
           ORDER BY s.sort_order, s.id, f.item_id"#
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().filter_map(SpeciesRow::into_info).collect())
}

async fn record_dex(
    conn: &mut PgConnection,
    user: UserId,
    species: &Species,
    length: i32,
    now: DateTime<Utc>,
) -> Result<DexUpdate, sqlx::Error> {
    let server_max = sqlx::query_scalar!(
        "SELECT max(max_length) FROM fish_dex WHERE species_id = $1",
        species.id.0
    )
    .fetch_one(&mut *conn)
    .await?;
    let previous = sqlx::query_scalar!(
        "SELECT max_length FROM fish_dex WHERE user_id = $1 AND species_id = $2 FOR UPDATE",
        user.0,
        species.id.0
    )
    .fetch_optional(&mut *conn)
    .await?;

    sqlx::query!(
        "INSERT INTO fish_dex
             (user_id, species_id, caught_count, max_length, max_length_at, first_caught_at)
         VALUES ($1, $2, 1, $3, $4, $4)
         ON CONFLICT (user_id, species_id) DO UPDATE SET
             caught_count = fish_dex.caught_count + 1,
             max_length_at = CASE WHEN EXCLUDED.max_length > fish_dex.max_length
                                  THEN EXCLUDED.max_length_at ELSE fish_dex.max_length_at END,
             max_length = greatest(fish_dex.max_length, EXCLUDED.max_length)",
        user.0,
        species.id.0,
        length,
        now
    )
    .execute(&mut *conn)
    .await?;

    Ok(DexUpdate {
        first_catch: previous.is_none(),
        personal_record: previous.is_some_and(|max| length > max),
        server_record: server_max.is_none_or(|max| length > max),
    })
}

async fn claim_todays_fish(
    conn: &mut PgConnection,
    user: UserId,
    day: NaiveDate,
    caught: SpeciesId,
    settings: &FishingSettings,
) -> Result<i64, FishError> {
    if settings.todays_fish_bonus <= 0 {
        return Ok(0);
    }
    let catalog = all_species(conn).await?;
    if todays_fish_of(&catalog, day).is_none_or(|info| info.species.id != caught) {
        return Ok(0);
    }
    let claimed = sqlx::query_scalar!(
        "INSERT INTO fishing_daily (user_id, day, todays_fish_claimed) VALUES ($1, $2, TRUE)
         ON CONFLICT (user_id, day) DO UPDATE SET todays_fish_claimed = TRUE
         WHERE NOT fishing_daily.todays_fish_claimed
         RETURNING todays_fish_claimed",
        user.0,
        day
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(if claimed.is_some() {
        settings.todays_fish_bonus
    } else {
        0
    })
}

async fn open_bottle(
    conn: &mut PgConnection,
    user: UserId,
    id: i64,
    gift: i64,
    now: DateTime<Utc>,
) -> Result<Option<FoundBottle>, sqlx::Error> {
    let row = sqlx::query!(
        "UPDATE bottles SET found_by = $2, found_at = $3
         WHERE id = $1 AND found_by IS NULL AND NOT is_deleted
         RETURNING thrower_id, message",
        id,
        user.0,
        now
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|row| FoundBottle {
        id,
        thrower_id: UserId(row.thrower_id),
        message: row.message,
        gift,
    }))
}

async fn add_duel_score(
    conn: &mut PgConnection,
    duel_id: Uuid,
    user: UserId,
    value: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE fishing_duels SET
             challenger_score = challenger_score
                 + CASE WHEN challenger_id = $2 THEN $3::BIGINT ELSE 0 END,
             opponent_score = opponent_score
                 + CASE WHEN opponent_id = $2 THEN $3::BIGINT ELSE 0 END
         WHERE id = $1 AND status = 'active'",
        duel_id,
        user.0,
        value
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
