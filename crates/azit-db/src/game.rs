use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use azit_core::coinflip::{
    self, CoinSide, CoinflipError, CoinflipRng, CoinflipRound, DEFAULT_COINFLIP_RULES,
};
use azit_core::game::BetAmount;
use azit_core::user::UserId;

use crate::wallet::{WalletError, apply_entry, ensure_user, lock_wallet};

/// 저장된 동전 뒤집기 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoinflipRecord {
    /// `game_rounds.id`이자 이 판의 거래 내역 `ref_id`
    pub round_id: Uuid,
    pub round: CoinflipRound,
}

/// 동전 뒤집기 한 판을 처리합니다. 호출하는 쪽이 연 트랜잭션 안에서 불러야 합니다.
///
/// 규칙은 아직 운영 설정이 없어 Core 기본값을 씁니다.
pub async fn coinflip(
    conn: &mut PgConnection,
    user: UserId,
    amount: BetAmount,
    choice: CoinSide,
    rng: &mut (impl CoinflipRng + Send),
) -> Result<CoinflipRecord, WalletError<CoinflipError>> {
    ensure_user(conn, user, false).await?;
    let balance = lock_wallet(conn, user).await?;
    let round = coinflip::play(user, amount, choice, balance, &DEFAULT_COINFLIP_RULES, rng)
        .map_err(WalletError::Rule)?;

    let round_id = Uuid::new_v4();
    let detail = json!({
        "choice": side_str(choice),
        "outcome": side_str(round.outcome),
        "loss_divisor": round.loss_divisor,
    });
    sqlx::query!(
        "INSERT INTO game_rounds (id, user_id, game, bet, payout, detail)
         VALUES ($1, $2, 'coinflip', $3, $4, $5)",
        round_id,
        user.0,
        round.bet,
        round.bet + round.net,
        detail
    )
    .execute(&mut *conn)
    .await?;

    apply_entry(conn, &round.bet_entry, round_id).await?;
    if let Some(payout) = &round.payout_entry {
        apply_entry(conn, payout, round_id).await?;
    }
    Ok(CoinflipRecord { round_id, round })
}

fn side_str(side: CoinSide) -> &'static str {
    match side {
        CoinSide::Heads => "heads",
        CoinSide::Tails => "tails",
    }
}
