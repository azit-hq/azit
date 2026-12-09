use crate::game::{self, BetAmount, BetError, BetLimits, SettleError};
use crate::ledger::LedgerEntry;
use crate::user::UserId;

/// 동전 뒤집기 규칙 기본값 (임시값)
pub const DEFAULT_COINFLIP_RULES: CoinflipRules = CoinflipRules {
    limits: BetLimits {
        min: 1,
        max: i64::MAX,
    },
    win_bonus_bps: 5_000,
    loss_divisor_min: 1,
    loss_divisor_max: 10,
};

/// 동전의 면
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CoinSide {
    Heads,
    Tails,
}

/// 동전 뒤집기 규칙
///
/// 지면 배팅액의 `1/k`를 잃습니다. `k`는 `1..=상한`에서 뽑고, 상한은 잔액 대비 배팅 비율에 따라
/// `loss_divisor_min`(비율 0)부터 `loss_divisor_max`(올인)까지 커집니다. 크게 걸수록 덜 잃습니다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoinflipRules {
    pub limits: BetLimits,
    /// 이겼을 때 배팅액에 더해 주는 비율 (bps)
    pub win_bonus_bps: u32,
    pub loss_divisor_min: u32,
    pub loss_divisor_max: u32,
}

impl CoinflipRules {
    pub fn is_valid(&self) -> bool {
        self.limits.is_valid()
            && self.loss_divisor_min >= 1
            && self.loss_divisor_min <= self.loss_divisor_max
    }
}

/// 동전 뒤집기에 쓰는 난수
pub trait CoinflipRng {
    fn flip(&mut self) -> CoinSide;
    /// `1..=max` 범위의 정수를 균등하게 뽑습니다.
    fn loss_divisor(&mut self, max: u32) -> u32;
}

/// 동전 뒤집기 한 판의 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoinflipRound {
    pub bet: i64,
    pub outcome: CoinSide,
    pub won: bool,
    /// 졌을 때 뽑은 손실 분모 `k`
    pub loss_divisor: Option<u32>,
    /// 잔액 변화량 (배팅 차감과 지급의 합)
    pub net: i64,
    pub bet_entry: LedgerEntry,
    /// 지급 항목. 배팅액을 모두 잃으면 없습니다.
    pub payout_entry: Option<LedgerEntry>,
}

/// 동전 뒤집기가 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoinflipError {
    InvalidRules,
    Bet(BetError),
    Settle(SettleError),
    /// 지급액이 `i64`를 넘는 경우
    PayoutOverflow,
}

/// 동전 뒤집기 한 판을 처리합니다.
pub fn play(
    user_id: UserId,
    amount: BetAmount,
    choice: CoinSide,
    balance: i64,
    rules: &CoinflipRules,
    rng: &mut impl CoinflipRng,
) -> Result<CoinflipRound, CoinflipError> {
    if !rules.is_valid() {
        return Err(CoinflipError::InvalidRules);
    }
    let bet = amount.resolve(balance).map_err(CoinflipError::Bet)?;
    let bet_entry =
        game::place_bet(user_id, bet, balance, rules.limits).map_err(CoinflipError::Bet)?;

    let outcome = rng.flip();
    let won = outcome == choice;
    let (payout, loss_divisor) = if won {
        let bonus = win_bonus(bet, rules)?;
        let payout = bet
            .checked_add(bonus)
            .ok_or(CoinflipError::PayoutOverflow)?;
        (payout, None)
    } else {
        let cap = loss_divisor_cap(bet, balance, rules);
        let divisor = rng.loss_divisor(cap).clamp(1, cap.max(1));
        (bet - loss_amount(bet, divisor), Some(divisor))
    };
    let payout_entry =
        game::settle(user_id, payout, bet_entry.balance_after).map_err(CoinflipError::Settle)?;

    Ok(CoinflipRound {
        bet,
        outcome,
        won,
        loss_divisor,
        net: payout - bet,
        bet_entry,
        payout_entry,
    })
}

/// 잔액 대비 배팅 비율로 손실 분모의 상한을 구합니다. (반올림)
pub fn loss_divisor_cap(bet: i64, balance: i64, rules: &CoinflipRules) -> u32 {
    let min = i128::from(rules.loss_divisor_min);
    let span = i128::from(rules.loss_divisor_max) - min;
    let bet = i128::from(bet.clamp(0, balance.max(0)));
    let balance = i128::from(balance.max(1));
    let cap = min + (2 * span * bet + balance) / (2 * balance);
    u32::try_from(cap).unwrap_or(rules.loss_divisor_max)
}

/// 이겼을 때의 추가 지급액. 최소 1입니다.
fn win_bonus(bet: i64, rules: &CoinflipRules) -> Result<i64, CoinflipError> {
    let bonus = game::apply_bps(bet, rules.win_bonus_bps).ok_or(CoinflipError::PayoutOverflow)?;
    Ok(bonus.max(1))
}

/// 졌을 때 잃는 금액. 최소 1입니다.
fn loss_amount(bet: i64, divisor: u32) -> i64 {
    (bet / i64::from(divisor)).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::LedgerReason;

    const ALICE: UserId = UserId(1);
    const RULES: CoinflipRules = DEFAULT_COINFLIP_RULES;

    struct FixedRng {
        side: CoinSide,
        divisor: u32,
        last_cap: Option<u32>,
    }

    impl FixedRng {
        fn new(side: CoinSide, divisor: u32) -> Self {
            Self {
                side,
                divisor,
                last_cap: None,
            }
        }
    }

    impl CoinflipRng for FixedRng {
        fn flip(&mut self) -> CoinSide {
            self.side
        }

        fn loss_divisor(&mut self, max: u32) -> u32 {
            self.last_cap = Some(max);
            self.divisor.min(max)
        }
    }

    fn exact(amount: i64) -> BetAmount {
        BetAmount::Exact(amount)
    }

    fn assert_balanced(round: &CoinflipRound, balance: i64) {
        let paid = round.payout_entry.map_or(0, |e| e.amount);
        assert_eq!(round.bet_entry.amount, -round.bet);
        assert_eq!(round.bet_entry.amount + paid, round.net);
        let after = round
            .payout_entry
            .map_or(round.bet_entry.balance_after, |e| e.balance_after);
        assert_eq!(after, balance + round.net);
        assert!(after >= 0);
    }

    #[test]
    fn rejects_invalid_rules() {
        let rules = CoinflipRules {
            loss_divisor_min: 0,
            ..RULES
        };
        let mut rng = FixedRng::new(CoinSide::Heads, 1);
        assert_eq!(
            play(ALICE, exact(10), CoinSide::Heads, 100, &rules, &mut rng),
            Err(CoinflipError::InvalidRules)
        );
    }

    #[test]
    fn rejects_bet_errors() {
        let mut rng = FixedRng::new(CoinSide::Heads, 1);
        assert_eq!(
            play(ALICE, exact(0), CoinSide::Heads, 100, &RULES, &mut rng),
            Err(CoinflipError::Bet(BetError::BelowMinimum))
        );
        assert_eq!(
            play(ALICE, exact(101), CoinSide::Heads, 100, &RULES, &mut rng),
            Err(CoinflipError::Bet(BetError::InsufficientFunds))
        );
        assert_eq!(
            play(ALICE, BetAmount::All, CoinSide::Heads, 0, &RULES, &mut rng),
            Err(CoinflipError::Bet(BetError::BelowMinimum))
        );
    }

    #[test]
    fn all_in_and_percent_resolve_against_balance() {
        let mut rng = FixedRng::new(CoinSide::Heads, 1);
        let all = play(ALICE, BetAmount::All, CoinSide::Heads, 80, &RULES, &mut rng).unwrap();
        assert_eq!(all.bet, 80);
        assert_balanced(&all, 80);

        let pct = play(
            ALICE,
            BetAmount::Percent(30),
            CoinSide::Heads,
            80,
            &RULES,
            &mut rng,
        );
        assert_eq!(pct.unwrap().bet, 24);
    }

    #[test]
    fn win_pays_bet_plus_half() {
        let mut rng = FixedRng::new(CoinSide::Heads, 1);
        let round = play(ALICE, exact(100), CoinSide::Heads, 300, &RULES, &mut rng).unwrap();
        assert!(round.won);
        assert_eq!(round.net, 50);
        assert_eq!(round.bet_entry.reason, LedgerReason::GameBet);
        let payout = round.payout_entry.unwrap();
        assert_eq!(payout.amount, 150);
        assert_eq!(payout.reason, LedgerReason::GamePayout);
        assert_balanced(&round, 300);
    }

    #[test]
    fn win_bonus_is_at_least_one() {
        let mut rng = FixedRng::new(CoinSide::Tails, 1);
        let round = play(ALICE, exact(1), CoinSide::Tails, 1, &RULES, &mut rng).unwrap();
        assert_eq!(round.net, 1);
        assert_balanced(&round, 1);
    }

    #[test]
    fn loss_with_divisor_one_loses_everything() {
        let mut rng = FixedRng::new(CoinSide::Tails, 1);
        let round = play(ALICE, exact(100), CoinSide::Heads, 100, &RULES, &mut rng).unwrap();
        assert!(!round.won);
        assert_eq!(round.net, -100);
        assert_eq!(round.payout_entry, None);
        assert_balanced(&round, 100);
    }

    #[test]
    fn loss_refunds_all_but_one_over_divisor() {
        let mut rng = FixedRng::new(CoinSide::Tails, 4);
        let round = play(ALICE, exact(100), CoinSide::Heads, 100, &RULES, &mut rng).unwrap();
        assert_eq!(round.net, -25);
        assert_eq!(round.loss_divisor, Some(4));
        assert_eq!(round.payout_entry.unwrap().amount, 75);
        assert_balanced(&round, 100);
    }

    #[test]
    fn loss_is_at_least_one() {
        let mut rng = FixedRng::new(CoinSide::Tails, 10);
        let round = play(ALICE, exact(3), CoinSide::Heads, 3, &RULES, &mut rng).unwrap();
        assert_eq!(round.net, -1);
        assert_balanced(&round, 3);
    }

    #[test]
    fn bigger_share_of_balance_raises_divisor_cap() {
        assert_eq!(loss_divisor_cap(1, 1_000_000, &RULES), 1);
        assert_eq!(loss_divisor_cap(500, 1_000, &RULES), 6);
        assert_eq!(loss_divisor_cap(1_000, 1_000, &RULES), 10);
    }

    #[test]
    fn small_bet_draws_with_small_cap() {
        let mut rng = FixedRng::new(CoinSide::Tails, 10);
        play(
            ALICE,
            exact(1),
            CoinSide::Heads,
            1_000_000,
            &RULES,
            &mut rng,
        )
        .unwrap();
        assert_eq!(rng.last_cap, Some(1));
    }

    #[test]
    fn rejects_payout_overflow() {
        let mut rng = FixedRng::new(CoinSide::Heads, 1);
        assert_eq!(
            play(
                ALICE,
                BetAmount::All,
                CoinSide::Heads,
                i64::MAX,
                &RULES,
                &mut rng
            ),
            Err(CoinflipError::PayoutOverflow)
        );
    }
}
