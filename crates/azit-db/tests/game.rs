mod common;

use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;

use azit_core::coinflip::{CoinSide, CoinflipError, CoinflipRng};
use azit_core::fixtures::COINFLIP_RULES;
use azit_core::game::{BetAmount, BetError};
use azit_core::settings::CoinflipSettings;
use azit_core::user::UserId;
use azit_db::game::{self, CoinflipRecord};
use azit_db::wallet::{self, WalletError};

const ALICE: UserId = UserId(1);

struct FixedRng {
    side: CoinSide,
    divisor: u32,
}

impl CoinflipRng for FixedRng {
    fn flip(&mut self) -> CoinSide {
        self.side
    }

    fn loss_divisor(&mut self, max: u32) -> u32 {
        self.divisor.min(max)
    }
}

/// 하루씩 날짜를 바꿔 가며 `days`번 출석해 잔액을 채웁니다.
async fn fund(pool: &PgPool, user: UserId, days: i64) {
    let start = DateTime::parse_from_rfc3339("2026-12-01T03:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    for day in 0..days {
        let mut tx = pool.begin().await.unwrap();
        common::checkin(&mut tx, user, start + Duration::days(day))
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
}

async fn flip(
    pool: &PgPool,
    amount: BetAmount,
    choice: CoinSide,
    mut rng: FixedRng,
) -> Result<CoinflipRecord, WalletError<CoinflipError>> {
    let mut tx = pool.begin().await?;
    let record = game::coinflip(
        &mut tx,
        ALICE,
        amount,
        choice,
        &CoinflipSettings {
            rules: COINFLIP_RULES,
        },
        &mut rng,
    )
    .await?;
    tx.commit().await?;
    Ok(record)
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

    let unsettled = count(
        pool,
        "SELECT count(*) FROM game_rounds g
         WHERE g.payout - g.bet <> (SELECT coalesce(sum(amount), 0) FROM ledger l WHERE l.ref_id = g.id)",
    )
    .await;
    assert_eq!(unsettled, 0, "game round differs from its ledger entries");

    let orphaned = count(
        pool,
        "SELECT count(*) FROM ledger l
         WHERE l.reason IN ('game_bet', 'game_payout')
           AND NOT EXISTS (SELECT 1 FROM game_rounds g WHERE g.id = l.ref_id)",
    )
    .await;
    assert_eq!(orphaned, 0, "game ledger entry without a round");

    let negative = count(pool, "SELECT count(*) FROM wallets WHERE balance < 0").await;
    assert_eq!(negative, 0);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn win_records_round_bet_and_payout(pool: PgPool) {
    fund(&pool, ALICE, 3).await;
    let rng = FixedRng {
        side: CoinSide::Heads,
        divisor: 1,
    };
    let record = flip(&pool, BetAmount::Exact(100), CoinSide::Heads, rng)
        .await
        .unwrap();

    assert_eq!(record.round.net, 50);
    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), 350);
    let (payout, outcome): (i64, String) =
        sqlx::query_as("SELECT payout, detail->>'outcome' FROM game_rounds WHERE id = $1")
            .bind(record.round_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((payout, outcome.as_str()), (150, "heads"));
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM ledger WHERE reason LIKE 'game_%'"
        )
        .await,
        2
    );
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn partial_loss_refunds_rest(pool: PgPool) {
    fund(&pool, ALICE, 1).await;
    let rng = FixedRng {
        side: CoinSide::Tails,
        divisor: 4,
    };
    let record = flip(&pool, BetAmount::All, CoinSide::Heads, rng)
        .await
        .unwrap();

    assert_eq!(record.round.net, -25);
    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), 75);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn total_loss_has_no_payout_entry(pool: PgPool) {
    fund(&pool, ALICE, 1).await;
    let rng = FixedRng {
        side: CoinSide::Tails,
        divisor: 1,
    };
    flip(&pool, BetAmount::Percent(50), CoinSide::Heads, rng)
        .await
        .unwrap();

    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), 50);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM ledger WHERE reason = 'game_payout'"
        )
        .await,
        0
    );
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn rejected_bet_writes_nothing(pool: PgPool) {
    fund(&pool, ALICE, 1).await;
    let rng = FixedRng {
        side: CoinSide::Heads,
        divisor: 1,
    };
    let result = flip(&pool, BetAmount::Exact(101), CoinSide::Heads, rng).await;

    assert!(matches!(
        result,
        Err(WalletError::Rule(CoinflipError::Bet(
            BetError::InsufficientFunds
        )))
    ));
    assert_eq!(count(&pool, "SELECT count(*) FROM game_rounds").await, 0);
    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), 100);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn concurrent_all_in_flips_never_go_negative(pool: PgPool) {
    fund(&pool, ALICE, 1).await;
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let pool = pool.clone();
            tokio::spawn(async move {
                let rng = FixedRng {
                    side: CoinSide::Tails,
                    divisor: 1,
                };
                flip(&pool, BetAmount::All, CoinSide::Heads, rng).await
            })
        })
        .collect();
    let mut succeeded = 0;
    for handle in handles {
        if handle.await.unwrap().is_ok() {
            succeeded += 1;
        }
    }

    assert_eq!(succeeded, 1, "only the first all-in can lose the balance");
    assert_eq!(wallet::balance(&pool, ALICE).await.unwrap(), 0);
    assert_invariants(&pool).await;
}
