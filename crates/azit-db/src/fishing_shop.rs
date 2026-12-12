use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use azit_core::fishing::{FishingRng, SpeciesId};
use azit_core::fishing_economy::{self, EnhanceError, SaleError, buy_next_level, has_room, spend};
use azit_core::fishing_sale::{SaleCandidate, SalePlan, SaleRule, plan_sale, sale_token};
use azit_core::fishing_settings::FishingSettings;
use azit_core::inventory::{ItemId, ItemLedgerReason};
use azit_core::ledger::LedgerReason;
use azit_core::user::UserId;

use crate::fishing::{
    FishError, FishStack, SpeciesInfo, ensure_rod, fish_held, fish_stacks, lock_fisher, rod_item,
    species_info,
};
use crate::fishing_social::purchase_err;
use crate::inventory;
use crate::wallet::{apply_entry, lock_wallet};

/// 팔 물고기
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SellTarget {
    /// 기준에 맞는 물고기 전부. `token`이 미리 본 판매와 다르면 팔지 않습니다.
    Rule { rule: SaleRule, token: u64 },
    /// 보관함의 물고기 전부
    All,
    /// 한 묶음에서 정한 수만큼
    Stack {
        species: SpeciesId,
        length: i32,
        quantity: i64,
    },
}

/// 판매 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaleResult {
    pub sold: i64,
    /// 체감 전 가치 합계
    pub raw: i64,
    pub payout: i64,
    pub balance: i64,
    /// 이번 판매까지 더한 오늘 판매 가치 합계
    pub sold_today: i64,
}

/// 단계 업그레이드·구매 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Upgrade {
    pub level: u32,
    pub cost: i64,
    pub balance: i64,
}

/// 낚싯대 강화 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RodEnhancement {
    pub from_level: u32,
    pub to_level: u32,
    pub success: bool,
    pub cost: i64,
    pub balance: i64,
}

/// 수족관에 넣은 물고기
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AquariumFish {
    pub id: i64,
    pub species: SpeciesInfo,
    pub length: i32,
    pub placed_at: DateTime<Utc>,
}

/// 수족관 상태
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aquarium {
    pub level: u32,
    pub slots: i64,
    pub fish: Vec<AquariumFish>,
}

/// 물고기를 팝니다. 호출하는 쪽이 연 트랜잭션 안에서 불러야 합니다.
///
/// # Arguments
/// - `day`: 하루 판매액을 묶는 날짜 (출석 기준 시간대)
pub async fn sell(
    conn: &mut PgConnection,
    user: UserId,
    target: SellTarget,
    day: NaiveDate,
    settings: &FishingSettings,
) -> Result<SaleResult, FishError> {
    lock_fisher(conn, user).await?;
    let stacks = fish_stacks(conn, user, true, settings.catch.price_scale_bps).await?;
    sqlx::query!(
        "INSERT INTO fishing_daily (user_id, day) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        user.0,
        day
    )
    .execute(&mut *conn)
    .await?;
    let sold_before = sqlx::query_scalar!(
        "SELECT sold_raw FROM fishing_daily WHERE user_id = $1 AND day = $2 FOR UPDATE",
        user.0,
        day
    )
    .fetch_one(&mut *conn)
    .await?;
    let picked: Vec<(&FishStack, i64)> = match target {
        SellTarget::All => stacks.iter().map(|s| (s, s.quantity)).collect(),
        SellTarget::Rule { rule, token } => {
            let candidates = sale_candidates(&stacks);
            let plan = plan_sale(&candidates, &rule);
            if sale_token(&candidates, &plan, sold_before) != token {
                return Err(FishError::StaleSale);
            }
            plan.picks
                .iter()
                .map(|pick| (&stacks[pick.index], pick.quantity))
                .collect()
        }
        SellTarget::Stack {
            species,
            length,
            quantity,
        } => {
            let stack = stacks
                .iter()
                .find(|s| s.species.species.id == species && s.length == length)
                .ok_or(FishError::FishNotFound)?;
            if quantity <= 0 || quantity > stack.quantity {
                return Err(FishError::FishNotFound);
            }
            vec![(stack, quantity)]
        }
    };
    if picked.is_empty() {
        return Err(FishError::FishNotFound);
    }

    let ref_id = Uuid::new_v4();
    let mut raw: i64 = 0;
    let mut sold: i64 = 0;
    for (stack, quantity) in &picked {
        inventory::take_variant(
            conn,
            user,
            ItemId(stack.species.species.id.0),
            i64::from(stack.length),
            *quantity,
            ItemLedgerReason::Sell,
            ref_id,
        )
        .await?;
        raw = stack
            .value
            .checked_mul(*quantity)
            .and_then(|value| raw.checked_add(value))
            .ok_or(FishError::Overflow)?;
        sold += quantity;
    }

    let balance = lock_wallet(conn, user).await?;
    let sale = fishing_economy::sell(user, raw, sold_before, balance, &settings.sale_tiers)
        .map_err(|err| match err {
            SaleError::InvalidTiers => FishError::InvalidSettings,
            SaleError::NegativeValue | SaleError::BalanceOverflow => FishError::Overflow,
        })?;
    let balance = match &sale.entry {
        Some(entry) => {
            apply_entry(conn, entry, ref_id).await?;
            entry.balance_after
        }
        None => balance,
    };
    let sold_today = sold_before.saturating_add(raw);
    sqlx::query!(
        "UPDATE fishing_daily SET sold_raw = $3 WHERE user_id = $1 AND day = $2",
        user.0,
        day,
        sold_today
    )
    .execute(&mut *conn)
    .await?;

    Ok(SaleResult {
        sold,
        raw,
        payout: sale.payout,
        balance,
        sold_today,
    })
}

/// 판매 규칙을 지금 보관함에 적용해 봅니다. 돈과 물고기는 움직이지 않습니다.
///
/// 돌려주는 표식을 [`SellTarget::Rule`]에 넣으면 그사이 보관함이나 오늘 판매액이 바뀌었을 때
/// 팔지 않습니다.
pub async fn plan_rule_sale(
    pool: &PgPool,
    user: UserId,
    rule: &SaleRule,
    day: NaiveDate,
    settings: &FishingSettings,
) -> Result<RulePlan, FishError> {
    let mut conn = pool.acquire().await?;
    let stacks = fish_stacks(&mut conn, user, false, settings.catch.price_scale_bps).await?;
    let sold_before = sold_today(&mut conn, user, day).await?;
    let candidates = sale_candidates(&stacks);
    let plan = plan_sale(&candidates, rule);
    let token = sale_token(&candidates, &plan, sold_before);
    Ok(RulePlan {
        stacks,
        candidates,
        plan,
        sold_before,
        token,
    })
}

/// 규칙을 적용한 판매 계획
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulePlan {
    pub stacks: Vec<FishStack>,
    pub candidates: Vec<SaleCandidate>,
    pub plan: SalePlan,
    pub sold_before: i64,
    pub token: u64,
}

/// 오늘 이미 판 가치 합계(체감 전)를 조회합니다.
pub async fn sold_today(
    conn: &mut PgConnection,
    user: UserId,
    day: NaiveDate,
) -> Result<i64, sqlx::Error> {
    let sold = sqlx::query_scalar!(
        "SELECT sold_raw FROM fishing_daily WHERE user_id = $1 AND day = $2",
        user.0,
        day
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(sold.unwrap_or(0))
}

/// 보관함을 다음 단계로 올립니다.
pub async fn upgrade_storage(
    conn: &mut PgConnection,
    user: UserId,
    settings: &FishingSettings,
) -> Result<Upgrade, FishError> {
    let fisher = lock_fisher(conn, user).await?;
    let balance = lock_wallet(conn, user).await?;
    let purchase = buy_next_level(
        user,
        fisher.storage_level,
        &settings.storage_costs,
        balance,
        LedgerReason::FishingUpgrade,
    )
    .map_err(purchase_err)?;
    apply_entry(conn, &purchase.entry, Uuid::new_v4()).await?;
    let level = fisher.storage_level + 1;
    sqlx::query!(
        "UPDATE fishers SET storage_level = $2 WHERE user_id = $1",
        user.0,
        i32::try_from(level).unwrap_or(i32::MAX)
    )
    .execute(&mut *conn)
    .await?;
    Ok(Upgrade {
        level,
        cost: purchase.cost,
        balance: purchase.entry.balance_after,
    })
}

/// 수족관 칸을 하나 늘립니다.
pub async fn expand_aquarium(
    conn: &mut PgConnection,
    user: UserId,
    settings: &FishingSettings,
) -> Result<Upgrade, FishError> {
    let fisher = lock_fisher(conn, user).await?;
    let balance = lock_wallet(conn, user).await?;
    let purchase = buy_next_level(
        user,
        fisher.aquarium_level,
        &settings.aquarium_slot_costs,
        balance,
        LedgerReason::FishingUpgrade,
    )
    .map_err(purchase_err)?;
    apply_entry(conn, &purchase.entry, Uuid::new_v4()).await?;
    let level = fisher.aquarium_level + 1;
    sqlx::query!(
        "UPDATE fishers SET aquarium_level = $2 WHERE user_id = $1",
        user.0,
        i32::try_from(level).unwrap_or(i32::MAX)
    )
    .execute(&mut *conn)
    .await?;
    Ok(Upgrade {
        level,
        cost: purchase.cost,
        balance: purchase.entry.balance_after,
    })
}

/// 낚시터를 엽니다. 돌려주는 `level`은 낚시터의 정렬 순서입니다.
pub async fn unlock_spot(
    conn: &mut PgConnection,
    user: UserId,
    spot_key: &str,
) -> Result<Upgrade, FishError> {
    lock_fisher(conn, user).await?;
    let spot = sqlx::query!(
        r#"SELECT s.id, s.unlock_cost, s.sort_order,
                  (s.unlock_cost = 0 OR u.user_id IS NOT NULL) AS "unlocked!"
           FROM fishing_spots s
           LEFT JOIN fisher_spots u ON u.spot_id = s.id AND u.user_id = $1
           WHERE s.key = $2 AND s.is_active"#,
        user.0,
        spot_key
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(FishError::SpotNotFound)?;
    if spot.unlocked {
        return Err(FishError::SpotAlreadyUnlocked);
    }

    let balance = lock_wallet(conn, user).await?;
    let purchase = spend(
        user,
        spot.unlock_cost,
        balance,
        LedgerReason::FishingUpgrade,
    )
    .map_err(purchase_err)?;
    apply_entry(conn, &purchase.entry, Uuid::new_v4()).await?;
    sqlx::query!(
        "INSERT INTO fisher_spots (user_id, spot_id) VALUES ($1, $2)",
        user.0,
        spot.id
    )
    .execute(&mut *conn)
    .await?;
    Ok(Upgrade {
        level: u32::try_from(spot.sort_order).unwrap_or(0),
        cost: purchase.cost,
        balance: purchase.entry.balance_after,
    })
}

/// 낚싯대를 강화합니다. 낚싯대가 없으면 +0 낚싯대를 먼저 줍니다.
pub async fn enhance_rod(
    conn: &mut PgConnection,
    user: UserId,
    settings: &FishingSettings,
    rng: &mut (impl FishingRng + Send),
) -> Result<RodEnhancement, FishError> {
    lock_fisher(conn, user).await?;
    let ref_id = Uuid::new_v4();
    let (level, _) = ensure_rod(conn, user, ref_id).await?;
    let balance = lock_wallet(conn, user).await?;
    let result =
        fishing_economy::enhance(user, level, balance, &settings.enhance, rng).map_err(|err| {
            match err {
                EnhanceError::MaxLevel => FishError::MaxLevel,
                EnhanceError::InsufficientFunds => FishError::InsufficientFunds,
                EnhanceError::CostOverflow => FishError::Overflow,
                EnhanceError::InvalidRules => FishError::InvalidSettings,
            }
        })?;
    apply_entry(conn, &result.entry, ref_id).await?;

    if result.to_level != result.from_level {
        let rod = rod_item(conn).await?;
        let reason = ItemLedgerReason::Enhance;
        let from = i64::from(result.from_level);
        let to = i64::from(result.to_level);
        inventory::take_variant(conn, user, rod, from, 1, reason, ref_id).await?;
        inventory::grant_variant(conn, user, rod, to, 1, reason, ref_id).await?;
    }
    Ok(RodEnhancement {
        from_level: result.from_level,
        to_level: result.to_level,
        success: result.success,
        cost: result.cost,
        balance: result.entry.balance_after,
    })
}

/// 수족관을 조회합니다.
pub async fn aquarium(
    pool: &PgPool,
    user: UserId,
    settings: &FishingSettings,
) -> Result<Aquarium, FishError> {
    let mut conn = pool.acquire().await?;
    let level = sqlx::query_scalar!(
        "SELECT aquarium_level FROM fishers WHERE user_id = $1",
        user.0
    )
    .fetch_optional(&mut *conn)
    .await?
    .unwrap_or(0);
    let level = u32::try_from(level).unwrap_or(0);
    let rows = sqlx::query!(
        "SELECT id, species_id, length, placed_at FROM aquarium_fish
         WHERE user_id = $1 ORDER BY placed_at, id",
        user.0
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut fish = Vec::with_capacity(rows.len());
    for row in rows {
        fish.push(AquariumFish {
            id: row.id,
            species: species_info(&mut conn, SpeciesId(row.species_id)).await?,
            length: row.length,
            placed_at: row.placed_at,
        });
    }
    Ok(Aquarium {
        level,
        slots: settings.aquarium_slots(level),
        fish,
    })
}

/// 보관함의 물고기 한 마리를 수족관에 넣고, 수족관 칸 ID를 돌려줍니다.
pub async fn put_in_aquarium(
    conn: &mut PgConnection,
    user: UserId,
    species: SpeciesId,
    length: i32,
    settings: &FishingSettings,
) -> Result<i64, FishError> {
    let fisher = lock_fisher(conn, user).await?;
    let placed = aquarium_count(conn, user).await?;
    if !has_room(placed, settings.aquarium_slots(fisher.aquarium_level), 1) {
        return Err(FishError::AquariumFull);
    }
    species_info(conn, species).await?;
    inventory::take_variant(
        conn,
        user,
        ItemId(species.0),
        i64::from(length),
        1,
        ItemLedgerReason::AquariumIn,
        Uuid::new_v4(),
    )
    .await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO aquarium_fish (user_id, species_id, length) VALUES ($1, $2, $3)
         RETURNING id",
        user.0,
        species.0,
        length
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

/// 수족관의 물고기를 보관함으로 꺼냅니다.
pub async fn take_from_aquarium(
    conn: &mut PgConnection,
    user: UserId,
    id: i64,
    settings: &FishingSettings,
) -> Result<(), FishError> {
    let fisher = lock_fisher(conn, user).await?;
    let row = sqlx::query!(
        "DELETE FROM aquarium_fish WHERE id = $1 AND user_id = $2
         RETURNING species_id, length",
        id,
        user.0
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(FishError::FishNotFound)?;
    let (capacity, _) = settings.storage(fisher.storage_level);
    if !has_room(fish_held(conn, user).await?, capacity, 1) {
        return Err(FishError::StorageFull);
    }
    inventory::grant_variant(
        conn,
        user,
        ItemId(row.species_id),
        i64::from(row.length),
        1,
        ItemLedgerReason::AquariumOut,
        Uuid::new_v4(),
    )
    .await?;
    Ok(())
}

async fn aquarium_count(conn: &mut PgConnection, user: UserId) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM aquarium_fish WHERE user_id = $1"#,
        user.0
    )
    .fetch_one(&mut *conn)
    .await
}

fn sale_candidates(stacks: &[FishStack]) -> Vec<SaleCandidate> {
    stacks
        .iter()
        .map(|s| SaleCandidate {
            species: s.species.species.id,
            grade: s.species.species.grade,
            is_junk: s.species.species.is_junk,
            length: s.length,
            quantity: s.quantity,
            value: s.value,
        })
        .collect()
}
