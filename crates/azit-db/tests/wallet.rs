mod common;

use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;

use azit_core::checkin::CheckinError;
use azit_core::fixtures::TRANSFER_LIMITS;
use azit_core::user::UserId;
use azit_core::wallet::{AdjustError, TransferError};
use azit_db::wallet::{self, WalletError};

use common::CHECKIN_REWARD;

const ALICE: UserId = UserId(1);
const BOB: UserId = UserId(2);
const BOT: UserId = UserId(3);

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// 하루씩 날짜를 바꿔 가며 `days`번 출석해 잔액을 채웁니다.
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

async fn transfer(
    pool: &PgPool,
    from: UserId,
    to: UserId,
    amount: i64,
    to_is_bot: bool,
) -> Result<(), WalletError<TransferError>> {
    let mut tx = pool.begin().await?;
    wallet::transfer(&mut tx, from, to, amount, to_is_bot, &TRANSFER_LIMITS).await?;
    tx.commit().await?;
    Ok(())
}

fn rule<E: std::fmt::Debug>(result: Result<(), WalletError<E>>) -> E {
    match result {
        Err(WalletError::Rule(err)) => err,
        other => panic!("expected rule error, got {other:?}"),
    }
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

async fn assert_invariants(pool: &PgPool) {
    let mismatched = count(
        pool,
        "SELECT count(*) FROM wallets w
         WHERE w.balance <> (SELECT coalesce(sum(amount), 0) FROM ledger l WHERE l.user_id = w.user_id)",
    )
    .await;
    assert_eq!(mismatched, 0, "wallet balance differs from ledger sum");

    let unbalanced = count(
        pool,
        "SELECT count(*) FROM (
             SELECT ref_id FROM ledger WHERE reason = 'transfer'
             GROUP BY ref_id HAVING sum(amount) <> 0
         ) t",
    )
    .await;
    assert_eq!(unbalanced, 0, "transfer entries do not sum to zero");

    let negative = count(pool, "SELECT count(*) FROM wallets WHERE balance < 0").await;
    assert_eq!(negative, 0);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn checkin_pays_reward_once_per_kst_day(pool: PgPool) {
    let mut tx = pool.begin().await.unwrap();
    let first = common::checkin(&mut tx, ALICE, utc("2026-12-06T03:00:00Z"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(first.entry.balance_after, CHECKIN_REWARD);

    let mut tx = pool.begin().await.unwrap();
    let again = common::checkin(&mut tx, ALICE, utc("2026-12-06T14:59:59Z")).await;
    assert!(matches!(
        again,
        Err(WalletError::Rule(CheckinError::AlreadyCheckedIn))
    ));
    tx.rollback().await.unwrap();

    let mut tx = pool.begin().await.unwrap();
    common::checkin(&mut tx, ALICE, utc("2026-12-06T15:00:00Z"))
        .await
        .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(
        wallet::balance(&pool, ALICE).await.unwrap(),
        2 * CHECKIN_REWARD
    );
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn concurrent_checkins_pay_once(pool: PgPool) {
    let now = utc("2026-12-06T03:00:00Z");
    let tasks: Vec<_> = (0..10)
        .map(|_| {
            let pool = pool.clone();
            tokio::spawn(async move {
                let mut tx = pool.begin().await?;
                common::checkin(&mut tx, ALICE, now).await?;
                tx.commit().await?;
                Ok::<_, WalletError<CheckinError>>(())
            })
        })
        .collect();

    let mut succeeded = 0;
    for task in tasks {
        match task.await.unwrap() {
            Ok(()) => succeeded += 1,
            Err(WalletError::Rule(CheckinError::AlreadyCheckedIn)) => {}
            Err(err) => panic!("unexpected error: {err:?}"),
        }
    }

    assert_eq!(succeeded, 1);
    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), CHECKIN_REWARD);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn transfer_moves_balance_and_creates_recipient_wallet(pool: PgPool) {
    fund(&pool, ALICE, 1).await;
    transfer(&pool, ALICE, BOB, 30, false).await.unwrap();

    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), 70);
    assert_eq!(wallet::balance(&pool, BOB).await.unwrap(), 30);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn bot_stays_unable_to_receive(pool: PgPool) {
    fund(&pool, ALICE, 1).await;
    assert_eq!(
        rule(transfer(&pool, ALICE, BOT, 10, true).await),
        TransferError::RecipientCannotReceive
    );

    // 실패한 송금과 함께 봇 기록도 롤백되므로, 봇으로 기록된 상태를 따로 만듭니다.
    sqlx::query("INSERT INTO users (id, is_bot) VALUES ($1, TRUE)")
        .bind(BOT.0)
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(
        rule(transfer(&pool, ALICE, BOT, 10, false).await),
        TransferError::RecipientCannotReceive
    );
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn concurrent_transfers_never_go_negative(pool: PgPool) {
    fund(&pool, ALICE, 3).await;
    fund(&pool, BOB, 3).await;

    let tasks: Vec<_> = (0..60)
        .map(|i| {
            let pool = pool.clone();
            let (from, to) = if i % 2 == 0 {
                (ALICE, BOB)
            } else {
                (BOB, ALICE)
            };
            tokio::spawn(async move { transfer(&pool, from, to, 7 + i % 5, false).await })
        })
        .collect();

    let mut succeeded = 0;
    for task in tasks {
        match task.await.unwrap() {
            Ok(()) => succeeded += 1,
            Err(WalletError::Rule(TransferError::InsufficientFunds)) => {}
            Err(err) => panic!("unexpected error: {err:?}"),
        }
    }

    assert!(succeeded > 0);
    let total =
        wallet::balance(&pool, ALICE).await.unwrap() + wallet::balance(&pool, BOB).await.unwrap();
    assert_eq!(total, 6 * CHECKIN_REWARD);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn admin_adjust_keeps_balance_equal_to_ledger_sum(pool: PgPool) {
    let mut tx = pool.begin().await.unwrap();
    let grant = wallet::adjust(&mut tx, ALICE, 500).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(grant.balance_after, 500);

    let mut tx = pool.begin().await.unwrap();
    let revoke = wallet::adjust(&mut tx, ALICE, -200).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(revoke.balance_after, 300);
    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), 300);

    let mut tx = pool.begin().await.unwrap();
    let overdraw = wallet::adjust(&mut tx, ALICE, -301).await;
    assert!(matches!(
        overdraw,
        Err(WalletError::Rule(AdjustError::InsufficientFunds))
    ));
    tx.rollback().await.unwrap();

    let reasons = count(
        &pool,
        "SELECT count(*) FROM ledger WHERE reason = 'admin_adjust' AND user_id = 1",
    )
    .await;
    assert_eq!(reasons, 2);
    assert_invariants(&pool).await;
}
