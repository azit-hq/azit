use chrono::{DateTime, TimeDelta, Utc};
use sqlx::PgConnection;
use uuid::Uuid;

use azit_core::fishing_economy::{PurchaseError, spend};
use azit_core::fishing_settings::FishingSettings;
use azit_core::fishing_social::{self, DuelError, DuelOutcome, DuelSide};
use azit_core::ledger::LedgerReason;
use azit_core::user::UserId;

use crate::fishing::{FishError, lock_fisher};
use crate::wallet::{apply_entry, ensure_user, lock_wallet};

/// 던진 병 편지
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThrownBottle {
    pub id: i64,
    pub cost: i64,
    pub balance: i64,
}

/// 건져진 병 편지 한 통
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundBottleRecord {
    pub id: i64,
    pub thrower_id: UserId,
    pub message: String,
    pub found_by: UserId,
    pub found_at: DateTime<Utc>,
}

/// 낚시 대결 상태
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuelStatus {
    /// 상대의 수락을 기다리는 중
    Pending,
    Active,
    Settled,
    Declined,
    /// 수락 시간이 지난 경우
    Expired,
}

/// 낚시 대결
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Duel {
    pub id: Uuid,
    pub challenger_id: UserId,
    pub opponent_id: UserId,
    pub stake: i64,
    /// 각자 던질 수 있는 횟수
    pub casts: i32,
    pub status: DuelStatus,
    pub challenger_score: i64,
    pub opponent_score: i64,
    pub challenger_casts: i32,
    pub opponent_casts: i32,
    /// 이긴 사람 (비겼거나 아직이면 None)
    pub winner_id: Option<UserId>,
    pub accept_by: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
}

/// 건져진 병 편지를 번호로 조회합니다. 아직 떠다니거나 지운 편지는 없는 것으로 칩니다.
pub async fn found_bottle(
    conn: &mut PgConnection,
    id: i64,
) -> Result<FoundBottleRecord, FishError> {
    let row = sqlx::query!(
        "SELECT thrower_id, message, found_by, found_at FROM bottles
         WHERE id = $1 AND found_by IS NOT NULL AND NOT is_deleted",
        id
    )
    .fetch_optional(conn)
    .await?
    .ok_or(FishError::BottleNotFound)?;
    match (row.found_by, row.found_at) {
        (Some(found_by), Some(found_at)) => Ok(FoundBottleRecord {
            id,
            thrower_id: UserId(row.thrower_id),
            message: row.message,
            found_by: UserId(found_by),
            found_at,
        }),
        _ => Err(FishError::BottleNotFound),
    }
}

/// 병 편지를 던집니다. 호출하는 쪽이 연 트랜잭션 안에서 불러야 합니다.
pub async fn throw_bottle(
    conn: &mut PgConnection,
    user: UserId,
    text: &str,
    settings: &FishingSettings,
) -> Result<ThrownBottle, FishError> {
    let message = fishing_social::validate_message(text, settings.bottle.max_chars)
        .map_err(FishError::InvalidMessage)?;
    ensure_user(conn, user, false).await?;
    // 지갑을 잠근 뒤에 세어야 같은 사람이 동시에 띄워도 한도를 넘지 않습니다.
    let mut balance = lock_wallet(conn, user).await?;
    let pending = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM bottles
           WHERE thrower_id = $1 AND found_by IS NULL AND NOT is_deleted"#,
        user.0
    )
    .fetch_one(&mut *conn)
    .await?;
    if pending >= settings.bottle.max_pending {
        return Err(FishError::TooManyBottles);
    }
    let id = sqlx::query_scalar!(
        "INSERT INTO bottles (thrower_id, message) VALUES ($1, $2) RETURNING id",
        user.0,
        message
    )
    .fetch_one(&mut *conn)
    .await?;
    let cost = settings.bottle.cost.max(0);
    if cost > 0 {
        let purchase =
            spend(user, cost, balance, LedgerReason::BottleThrow).map_err(purchase_err)?;
        apply_entry(conn, &purchase.entry, Uuid::new_v4()).await?;
        balance = purchase.entry.balance_after;
    }
    Ok(ThrownBottle { id, cost, balance })
}

/// 병 편지를 지웁니다. 아직 아무도 건지지 않은 편지면 더는 낚이지 않습니다.
pub async fn delete_bottle(conn: &mut PgConnection, id: i64) -> Result<(), FishError> {
    let deleted = sqlx::query!(
        "UPDATE bottles SET is_deleted = TRUE WHERE id = $1 AND NOT is_deleted",
        id
    )
    .execute(&mut *conn)
    .await?;
    if deleted.rows_affected() == 0 {
        return Err(FishError::BottleNotFound);
    }
    Ok(())
}

/// 대결을 신청합니다. 판돈은 상대가 수락할 때 떼어 둡니다.
pub async fn challenge(
    conn: &mut PgConnection,
    challenger: UserId,
    opponent: UserId,
    stake: i64,
    now: DateTime<Utc>,
    settings: &FishingSettings,
) -> Result<Duel, FishError> {
    if challenger == opponent {
        return Err(FishError::InvalidOpponent);
    }
    if stake < 0 {
        return Err(FishError::InvalidStake);
    }
    if !settings.duel.is_valid() {
        return Err(FishError::InvalidSettings);
    }
    if ensure_user(conn, opponent, false).await? {
        return Err(FishError::InvalidOpponent);
    }
    // 같은 사람이 낀 대결 신청이 동시에 들어와도 하나만 만들어지도록 ID 순으로 잠급니다.
    for user in ordered(challenger, opponent) {
        lock_fisher(conn, user).await?;
    }
    for user in [challenger, opponent] {
        if open_duel(conn, user, now).await?.is_some() {
            return Err(FishError::DuelBusy);
        }
    }
    if lock_wallet(conn, challenger).await? < stake {
        return Err(FishError::InsufficientFunds);
    }

    let id = Uuid::new_v4();
    let accept_by = now + TimeDelta::seconds(settings.duel.accept_seconds);
    sqlx::query!(
        "INSERT INTO fishing_duels
             (id, challenger_id, opponent_id, stake, casts, status, created_at, accept_by)
         VALUES ($1, $2, $3, $4, $5, 'pending', $6, $7)",
        id,
        challenger.0,
        opponent.0,
        stake,
        i32::try_from(settings.duel.casts).unwrap_or(i32::MAX),
        now,
        accept_by
    )
    .execute(&mut *conn)
    .await?;
    load_duel(conn, id).await
}

/// 받은 대결을 수락하고 양쪽 판돈을 떼어 둡니다.
pub async fn accept(
    conn: &mut PgConnection,
    user: UserId,
    duel_id: Uuid,
    now: DateTime<Utc>,
    settings: &FishingSettings,
) -> Result<Duel, FishError> {
    let duel = lock_duel(conn, duel_id).await?;
    if duel.opponent_id != user || duel.status != DuelStatus::Pending {
        return Err(FishError::DuelNotFound);
    }
    if now > duel.accept_by {
        return Err(FishError::DuelExpired);
    }

    let mut balances = Vec::with_capacity(2);
    for side in ordered(duel.challenger_id, duel.opponent_id) {
        balances.push((side, lock_wallet(conn, side).await?));
    }
    for (side, balance) in balances {
        let entry = fishing_social::stake(side, duel.stake, balance).map_err(duel_err)?;
        if let Some(entry) = entry {
            apply_entry(conn, &entry, duel_id).await?;
        }
    }

    let ends_at = now + TimeDelta::seconds(settings.duel.duration_seconds);
    sqlx::query!(
        "UPDATE fishing_duels SET status = 'active', ends_at = $2 WHERE id = $1",
        duel_id,
        ends_at
    )
    .execute(&mut *conn)
    .await?;
    load_duel(conn, duel_id).await
}

/// 대기 중인 대결을 거절하거나 취소합니다.
pub async fn decline(
    conn: &mut PgConnection,
    user: UserId,
    duel_id: Uuid,
) -> Result<Duel, FishError> {
    let duel = lock_duel(conn, duel_id).await?;
    let involved = duel.opponent_id == user || duel.challenger_id == user;
    if !involved || duel.status != DuelStatus::Pending {
        return Err(FishError::DuelNotFound);
    }
    sqlx::query!(
        "UPDATE fishing_duels SET status = 'declined' WHERE id = $1",
        duel_id
    )
    .execute(&mut *conn)
    .await?;
    load_duel(conn, duel_id).await
}

/// 이 유저의 가장 최근 대결을 조회합니다. 시간이 지난 대결은 이때 정리합니다.
pub async fn latest_duel(
    conn: &mut PgConnection,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<Option<Duel>, FishError> {
    open_duel(conn, user, now).await?;
    let id = sqlx::query_scalar!(
        "SELECT id FROM fishing_duels
         WHERE challenger_id = $1 OR opponent_id = $1
         ORDER BY created_at DESC, id
         LIMIT 1",
        user.0
    )
    .fetch_optional(&mut *conn)
    .await?;
    match id {
        Some(id) => Ok(Some(load_duel(conn, id).await?)),
        None => Ok(None),
    }
}

/// 다른 사람이 던진 병 편지 중 아직 아무도 건지지 않은 것을 하나 고릅니다.
pub(crate) async fn find_bottle(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT b.id FROM bottles b
         WHERE b.found_by IS NULL AND NOT b.is_deleted AND b.thrower_id <> $1
           AND NOT EXISTS (
               SELECT 1 FROM fishing_casts c WHERE c.bottle_id = b.id AND c.status = 'active'
           )
         ORDER BY b.id
         LIMIT 1
         FOR UPDATE SKIP LOCKED",
        user.0
    )
    .fetch_optional(&mut *conn)
    .await
}

/// 진행 중인 대결이 있으면 던진 횟수를 하나 올리고 그 대결을 돌려줍니다.
pub(crate) async fn record_duel_cast(
    conn: &mut PgConnection,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<Option<Uuid>, FishError> {
    let Some(duel) = open_duel(conn, user, now).await? else {
        return Ok(None);
    };
    if duel.status != DuelStatus::Active {
        return Ok(None);
    }
    let used = if duel.challenger_id == user {
        duel.challenger_casts
    } else {
        duel.opponent_casts
    };
    if used >= duel.casts {
        return Ok(None);
    }
    sqlx::query!(
        "UPDATE fishing_duels SET
             challenger_casts = challenger_casts + CASE WHEN challenger_id = $2 THEN 1 ELSE 0 END,
             opponent_casts = opponent_casts + CASE WHEN opponent_id = $2 THEN 1 ELSE 0 END
         WHERE id = $1",
        duel.id,
        user.0
    )
    .execute(&mut *conn)
    .await?;
    Ok(Some(duel.id))
}

/// 양쪽이 모두 던지고 끝났거나 제한 시간이 지났으면 대결을 정산합니다.
pub(crate) async fn settle_duel_if_done(
    conn: &mut PgConnection,
    duel_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), FishError> {
    let duel = lock_duel(conn, duel_id).await?;
    if duel.status != DuelStatus::Active {
        return Ok(());
    }
    let timed_out = duel.ends_at.is_some_and(|ends_at| now >= ends_at);
    if !timed_out {
        let all_cast = duel.challenger_casts >= duel.casts && duel.opponent_casts >= duel.casts;
        if !all_cast || has_active_casts(conn, duel_id).await? {
            return Ok(());
        }
    }

    let mut sides = Vec::with_capacity(2);
    for user in ordered(duel.challenger_id, duel.opponent_id) {
        let score = if user == duel.challenger_id {
            duel.challenger_score
        } else {
            duel.opponent_score
        };
        sides.push(DuelSide {
            user_id: user,
            score,
            balance: lock_wallet(conn, user).await?,
        });
    }
    let settlement = fishing_social::settle(sides[0], sides[1], duel.stake).map_err(duel_err)?;
    for entry in &settlement.entries {
        apply_entry(conn, entry, duel_id).await?;
    }
    let winner = match settlement.outcome {
        DuelOutcome::Winner(user) => Some(user.0),
        DuelOutcome::Draw => None,
    };
    sqlx::query!(
        "UPDATE fishing_duels SET status = 'settled', winner_id = $2, settled_at = $3
         WHERE id = $1",
        duel_id,
        winner,
        now
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// 대기 중이거나 진행 중인 대결을 찾습니다. 수락 시간이 지난 대결은 만료로, 제한 시간이 지난
/// 대결은 정산으로 먼저 정리합니다.
async fn open_duel(
    conn: &mut PgConnection,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<Option<Duel>, FishError> {
    sqlx::query!(
        "UPDATE fishing_duels SET status = 'expired'
         WHERE status = 'pending' AND accept_by < $2
           AND (challenger_id = $1 OR opponent_id = $1)",
        user.0,
        now
    )
    .execute(&mut *conn)
    .await?;
    let timed_out = sqlx::query_scalar!(
        "SELECT id FROM fishing_duels
         WHERE status = 'active' AND ends_at <= $2
           AND (challenger_id = $1 OR opponent_id = $1)",
        user.0,
        now
    )
    .fetch_all(&mut *conn)
    .await?;
    for id in timed_out {
        settle_duel_if_done(conn, id, now).await?;
    }

    let id = sqlx::query_scalar!(
        "SELECT id FROM fishing_duels
         WHERE status IN ('pending', 'active') AND (challenger_id = $1 OR opponent_id = $1)
         ORDER BY created_at, id
         LIMIT 1",
        user.0
    )
    .fetch_optional(&mut *conn)
    .await?;
    match id {
        Some(id) => Ok(Some(lock_duel(conn, id).await?)),
        None => Ok(None),
    }
}

async fn has_active_casts(conn: &mut PgConnection, duel_id: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM fishing_casts WHERE duel_id = $1 AND status = 'active'
           ) AS "active!""#,
        duel_id
    )
    .fetch_one(&mut *conn)
    .await
}

async fn lock_duel(conn: &mut PgConnection, id: Uuid) -> Result<Duel, FishError> {
    sqlx::query!("SELECT id FROM fishing_duels WHERE id = $1 FOR UPDATE", id)
        .fetch_optional(&mut *conn)
        .await?;
    load_duel(conn, id).await
}

async fn load_duel(conn: &mut PgConnection, id: Uuid) -> Result<Duel, FishError> {
    let row = sqlx::query!(
        "SELECT id, challenger_id, opponent_id, stake, casts, status, challenger_score,
                opponent_score, challenger_casts, opponent_casts, winner_id, accept_by, ends_at
         FROM fishing_duels WHERE id = $1",
        id
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(FishError::DuelNotFound)?;
    let status = match row.status.as_str() {
        "pending" => DuelStatus::Pending,
        "active" => DuelStatus::Active,
        "settled" => DuelStatus::Settled,
        "declined" => DuelStatus::Declined,
        "expired" => DuelStatus::Expired,
        other => {
            return Err(FishError::Db(sqlx::Error::Decode(
                format!("unknown duel status: {other}").into(),
            )));
        }
    };
    Ok(Duel {
        id: row.id,
        challenger_id: UserId(row.challenger_id),
        opponent_id: UserId(row.opponent_id),
        stake: row.stake,
        casts: row.casts,
        status,
        challenger_score: row.challenger_score,
        opponent_score: row.opponent_score,
        challenger_casts: row.challenger_casts,
        opponent_casts: row.opponent_casts,
        winner_id: row.winner_id.map(UserId),
        accept_by: row.accept_by,
        ends_at: row.ends_at,
    })
}

fn ordered(a: UserId, b: UserId) -> [UserId; 2] {
    if a.0 <= b.0 { [a, b] } else { [b, a] }
}

pub(crate) fn purchase_err(err: PurchaseError) -> FishError {
    match err {
        PurchaseError::InsufficientFunds => FishError::InsufficientFunds,
        PurchaseError::MaxLevel => FishError::MaxLevel,
        PurchaseError::InvalidCost => FishError::InvalidSettings,
    }
}

fn duel_err(err: DuelError) -> FishError {
    match err {
        DuelError::InsufficientFunds => FishError::InsufficientFunds,
        DuelError::InvalidStake => FishError::InvalidStake,
        DuelError::BalanceOverflow => FishError::Overflow,
        DuelError::InvalidRules => FishError::InvalidSettings,
    }
}
