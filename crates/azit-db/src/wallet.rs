use chrono::{DateTime, Utc};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use azit_core::checkin::{self, Checkin, CheckinError, CheckinRng};
use azit_core::ledger::{LedgerEntry, LedgerReason};
use azit_core::settings::CheckinSettings;
use azit_core::user::UserId;
use azit_core::wallet::{
    self, AdjustError, Transfer, TransferEntries, TransferError, TransferLimits,
};

/// DB에 저장된 거래 내역 한 줄
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerRecord {
    pub id: i64,
    pub entry: LedgerEntry,
    /// 같은 작업으로 생긴 항목끼리 공유하는 ID
    pub ref_id: Uuid,
    pub created_at: DateTime<Utc>,
}

/// 저장된 송금 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferRecord {
    pub ref_id: Uuid,
    pub entries: TransferEntries,
}

/// 지갑 작업이 실패한 이유
#[derive(Debug)]
pub enum WalletError<E> {
    /// Core 규칙이 거부한 경우
    Rule(E),
    Db(sqlx::Error),
}

impl<E> From<sqlx::Error> for WalletError<E> {
    fn from(err: sqlx::Error) -> Self {
        WalletError::Db(err)
    }
}

/// 송금을 처리합니다. 호출하는 쪽이 연 트랜잭션 안에서 불러야 합니다.
///
/// # Arguments
/// - `to_is_bot`: 받는 쪽이 봇인지 (한 번 봇으로 기록되면 계속 봇으로 봅니다)
pub async fn transfer(
    conn: &mut PgConnection,
    from: UserId,
    to: UserId,
    amount: i64,
    to_is_bot: bool,
    limits: &TransferLimits,
) -> Result<TransferRecord, WalletError<TransferError>> {
    // 교착을 막기 위해 행 생성과 잠금 모두 user_id 오름차순으로 합니다.
    let mut users = [(from, false), (to, to_is_bot)];
    users.sort_by_key(|(id, _)| *id);
    let mut stored_to_is_bot = false;
    for (id, is_bot) in users {
        let stored = ensure_user(conn, id, is_bot).await?;
        if id == to {
            stored_to_is_bot = stored;
        }
    }

    let (low, high) = (from.min(to), from.max(to));
    let low_balance = lock_wallet(conn, low).await?;
    let high_balance = if low == high {
        low_balance
    } else {
        lock_wallet(conn, high).await?
    };
    let (from_balance, to_balance) = if from <= to {
        (low_balance, high_balance)
    } else {
        (high_balance, low_balance)
    };

    let req = Transfer {
        from,
        to,
        amount,
        to_can_receive: !stored_to_is_bot,
    };
    let entries =
        wallet::transfer(&req, from_balance, to_balance, limits).map_err(WalletError::Rule)?;

    let ref_id = Uuid::new_v4();
    for entry in [entries.from, entries.to] {
        apply_entry(conn, &entry, ref_id).await?;
    }
    Ok(TransferRecord { ref_id, entries })
}

/// 출석을 처리합니다. 호출하는 쪽이 연 트랜잭션 안에서 불러야 합니다.
pub async fn checkin(
    conn: &mut PgConnection,
    user: UserId,
    now: DateTime<Utc>,
    settings: &CheckinSettings,
    rng: &mut (impl CheckinRng + Send),
) -> Result<Checkin, WalletError<CheckinError>> {
    ensure_user(conn, user, false).await?;
    let balance = lock_wallet(conn, user).await?;
    let last_checkin_at = sqlx::query_scalar!(
        "SELECT max(created_at) FROM daily_checkins WHERE user_id = $1",
        user.0
    )
    .fetch_one(&mut *conn)
    .await?;

    let result = checkin::checkin(
        user,
        now,
        settings.day_offset,
        last_checkin_at,
        balance,
        &settings.reward,
        rng,
    )
    .map_err(WalletError::Rule)?;

    let ledger_id = apply_entry(conn, &result.entry, Uuid::new_v4()).await?;
    sqlx::query!(
        "INSERT INTO daily_checkins (user_id, checkin_date, ledger_id, created_at)
         VALUES ($1, $2, $3, $4)",
        user.0,
        result.date,
        ledger_id,
        now
    )
    .execute(&mut *conn)
    .await?;
    Ok(result)
}

/// 관리자가 잔액을 늘리거나(양수) 줄입니다(음수). 호출하는 쪽이 연 트랜잭션 안에서 불러야 합니다.
///
/// 지갑이 없는 유저는 새로 만듭니다.
pub async fn adjust(
    conn: &mut PgConnection,
    user: UserId,
    amount: i64,
) -> Result<LedgerEntry, WalletError<AdjustError>> {
    ensure_user(conn, user, false).await?;
    let balance = lock_wallet(conn, user).await?;
    let entry = wallet::adjust(user, amount, balance).map_err(WalletError::Rule)?;
    apply_entry(conn, &entry, Uuid::new_v4()).await?;
    Ok(entry)
}

/// 잔액을 조회합니다. 지갑이 없으면 0입니다.
pub async fn balance(pool: &PgPool, user: UserId) -> Result<i64, sqlx::Error> {
    let balance = sqlx::query_scalar!("SELECT balance FROM wallets WHERE user_id = $1", user.0)
        .fetch_optional(pool)
        .await?;
    Ok(balance.unwrap_or(0))
}

/// 최근 거래 내역을 최신순으로 조회합니다.
///
/// # Arguments
/// - `before`: 이 ID보다 오래된 항목만 (없으면 가장 최근부터)
/// - `limit`: 1보다 작으면 1로 봅니다
pub async fn ledger_page(
    pool: &PgPool,
    user: UserId,
    before: Option<i64>,
    limit: i64,
) -> Result<Vec<LedgerRecord>, sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT id, amount, balance_after, reason, ref_id, created_at
         FROM ledger
         WHERE user_id = $1 AND ($2::BIGINT IS NULL OR id < $2)
         ORDER BY id DESC
         LIMIT $3",
        user.0,
        before,
        limit.max(1)
    )
    .fetch_all(pool)
    .await?;

    rows.into_iter()
        .map(|row| {
            Ok(LedgerRecord {
                id: row.id,
                entry: LedgerEntry {
                    user_id: user,
                    amount: row.amount,
                    balance_after: row.balance_after,
                    reason: parse_reason(&row.reason)?,
                },
                ref_id: row.ref_id,
                created_at: row.created_at,
            })
        })
        .collect()
}

/// 유저·지갑 행이 없으면 만들고, 저장된 봇 여부를 돌려줍니다.
pub(crate) async fn ensure_user(
    conn: &mut PgConnection,
    user: UserId,
    is_bot: bool,
) -> Result<bool, sqlx::Error> {
    let stored_is_bot = sqlx::query_scalar!(
        "INSERT INTO users (id, is_bot) VALUES ($1, $2)
         ON CONFLICT (id) DO UPDATE SET is_bot = users.is_bot OR EXCLUDED.is_bot
         RETURNING is_bot",
        user.0,
        is_bot
    )
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO wallets (user_id) VALUES ($1) ON CONFLICT DO NOTHING",
        user.0
    )
    .execute(&mut *conn)
    .await?;
    Ok(stored_is_bot)
}

pub(crate) async fn lock_wallet(conn: &mut PgConnection, user: UserId) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT balance FROM wallets WHERE user_id = $1 FOR UPDATE",
        user.0
    )
    .fetch_one(&mut *conn)
    .await
}

/// 거래 내역을 추가하고 잔액을 갱신한 뒤, 추가한 거래 내역 ID를 돌려줍니다.
pub(crate) async fn apply_entry(
    conn: &mut PgConnection,
    entry: &LedgerEntry,
    ref_id: Uuid,
) -> Result<i64, sqlx::Error> {
    let ledger_id = sqlx::query_scalar!(
        "INSERT INTO ledger (user_id, amount, balance_after, reason, ref_id)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id",
        entry.user_id.0,
        entry.amount,
        entry.balance_after,
        reason_str(entry.reason),
        ref_id
    )
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE wallets SET balance = $2, updated_at = now() WHERE user_id = $1",
        entry.user_id.0,
        entry.balance_after
    )
    .execute(&mut *conn)
    .await?;
    Ok(ledger_id)
}

fn reason_str(reason: LedgerReason) -> &'static str {
    match reason {
        LedgerReason::Checkin => "checkin",
        LedgerReason::Transfer => "transfer",
        LedgerReason::GameBet => "game_bet",
        LedgerReason::GamePayout => "game_payout",
        LedgerReason::FishSale => "fish_sale",
        LedgerReason::FishingReward => "fishing_reward",
        LedgerReason::RodEnhance => "rod_enhance",
        LedgerReason::FishingUpgrade => "fishing_upgrade",
        LedgerReason::BottleThrow => "bottle_throw",
        LedgerReason::DuelStake => "duel_stake",
        LedgerReason::DuelPayout => "duel_payout",
        LedgerReason::FishTheft => "fish_theft",
        LedgerReason::AdminAdjust => "admin_adjust",
    }
}

fn parse_reason(s: &str) -> Result<LedgerReason, sqlx::Error> {
    match s {
        "checkin" => Ok(LedgerReason::Checkin),
        "transfer" => Ok(LedgerReason::Transfer),
        "game_bet" => Ok(LedgerReason::GameBet),
        "game_payout" => Ok(LedgerReason::GamePayout),
        "fish_sale" => Ok(LedgerReason::FishSale),
        "fishing_reward" => Ok(LedgerReason::FishingReward),
        "rod_enhance" => Ok(LedgerReason::RodEnhance),
        "fishing_upgrade" => Ok(LedgerReason::FishingUpgrade),
        "bottle_throw" => Ok(LedgerReason::BottleThrow),
        "duel_stake" => Ok(LedgerReason::DuelStake),
        "duel_payout" => Ok(LedgerReason::DuelPayout),
        "fish_theft" => Ok(LedgerReason::FishTheft),
        "admin_adjust" => Ok(LedgerReason::AdminAdjust),
        other => Err(sqlx::Error::Decode(
            format!("unknown ledger reason: {other}").into(),
        )),
    }
}
