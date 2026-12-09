use crate::ledger::{LedgerEntry, LedgerReason};
use crate::user::UserId;

/// 배당 비율의 기준값 (10000 bps = 1배)
pub const BPS_SCALE: i64 = 10_000;

/// 배팅액 입력 방식
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BetAmount {
    Exact(i64),
    /// 잔액의 백분율 (1~100, 내림)
    Percent(u8),
    /// 잔액 전부
    All,
}

impl BetAmount {
    /// 잠근 잔액을 기준으로 실제 배팅액을 구합니다.
    pub fn resolve(self, balance: i64) -> Result<i64, BetError> {
        match self {
            Self::Exact(amount) => Ok(amount),
            Self::Percent(pct) if (1..=100).contains(&pct) => {
                let scaled = i128::from(balance) * i128::from(pct) / 100;
                Ok(i64::try_from(scaled).expect("percent of i64 fits in i64"))
            }
            Self::Percent(_) => Err(BetError::InvalidPercent),
            Self::All => Ok(balance),
        }
    }
}

/// 한 판에 걸 수 있는 금액 범위
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BetLimits {
    pub min: i64,
    pub max: i64,
}

impl BetLimits {
    pub fn is_valid(&self) -> bool {
        self.min > 0 && self.min <= self.max
    }
}

/// 배팅이 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BetError {
    /// 백분율이 1~100 밖인 경우
    InvalidPercent,
    /// 최소 배팅액보다 적은 경우 (0 이하 포함)
    BelowMinimum,
    /// 최대 배팅액보다 많은 경우
    AboveMaximum,
    /// 잔액이 부족한 경우
    InsufficientFunds,
}

/// 정산이 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettleError {
    /// 지급액이 음수인 경우
    NegativePayout,
    /// 지급 후 잔액이 최대 한도를 넘어가는 경우
    BalanceOverflow,
}

/// 배팅액을 차감하는 거래 내역 항목을 만듭니다.
///
/// `limits`는 미리 [`BetLimits::is_valid`]로 검사한 값이어야 합니다.
pub fn place_bet(
    user_id: UserId,
    amount: i64,
    balance: i64,
    limits: BetLimits,
) -> Result<LedgerEntry, BetError> {
    if amount < limits.min {
        return Err(BetError::BelowMinimum);
    }
    if amount > limits.max {
        return Err(BetError::AboveMaximum);
    }
    if balance < amount {
        return Err(BetError::InsufficientFunds);
    }

    Ok(LedgerEntry {
        user_id,
        amount: -amount,
        balance_after: balance - amount,
        reason: LedgerReason::GameBet,
    })
}

/// 지급액을 더하는 거래 내역 항목을 만듭니다. 지급액이 0이면 항목이 없습니다.
pub fn settle(
    user_id: UserId,
    payout: i64,
    balance: i64,
) -> Result<Option<LedgerEntry>, SettleError> {
    if payout < 0 {
        return Err(SettleError::NegativePayout);
    }
    if payout == 0 {
        return Ok(None);
    }
    let balance_after = balance
        .checked_add(payout)
        .ok_or(SettleError::BalanceOverflow)?;

    Ok(Some(LedgerEntry {
        user_id,
        amount: payout,
        balance_after,
        reason: LedgerReason::GamePayout,
    }))
}

/// 배팅액에 배당 비율(bps)을 곱합니다. 소수점 아래는 버리고, `i64`를 넘으면 `None`입니다.
pub fn apply_bps(amount: i64, bps: u32) -> Option<i64> {
    let scaled = i128::from(amount) * i128::from(bps) / i128::from(BPS_SCALE);
    i64::try_from(scaled).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALICE: UserId = UserId(1);
    const LIMITS: BetLimits = BetLimits { min: 10, max: 100 };

    #[test]
    fn limits_require_positive_min_not_above_max() {
        assert!(LIMITS.is_valid());
        assert!(BetLimits { min: 5, max: 5 }.is_valid());
        assert!(!BetLimits { min: 0, max: 5 }.is_valid());
        assert!(!BetLimits { min: 6, max: 5 }.is_valid());
    }

    #[test]
    fn bet_amount_resolves_against_balance() {
        assert_eq!(BetAmount::Exact(7).resolve(100), Ok(7));
        assert_eq!(BetAmount::Percent(30).resolve(99), Ok(29));
        assert_eq!(BetAmount::Percent(100).resolve(i64::MAX), Ok(i64::MAX));
        assert_eq!(BetAmount::All.resolve(42), Ok(42));
        assert_eq!(
            BetAmount::Percent(0).resolve(100),
            Err(BetError::InvalidPercent)
        );
        assert_eq!(
            BetAmount::Percent(101).resolve(100),
            Err(BetError::InvalidPercent)
        );
    }

    #[test]
    fn rejects_bet_outside_limits() {
        assert_eq!(
            place_bet(ALICE, 9, 1000, LIMITS),
            Err(BetError::BelowMinimum)
        );
        assert_eq!(
            place_bet(ALICE, -1, 1000, LIMITS),
            Err(BetError::BelowMinimum)
        );
        assert_eq!(
            place_bet(ALICE, 101, 1000, LIMITS),
            Err(BetError::AboveMaximum)
        );
    }

    #[test]
    fn rejects_bet_over_balance() {
        assert_eq!(
            place_bet(ALICE, 50, 49, LIMITS),
            Err(BetError::InsufficientFunds)
        );
    }

    #[test]
    fn bet_deducts_amount() {
        let entry = place_bet(ALICE, 100, 100, LIMITS).unwrap();
        assert_eq!(entry.amount, -100);
        assert_eq!(entry.balance_after, 0);
        assert_eq!(entry.reason, LedgerReason::GameBet);
    }

    #[test]
    fn zero_payout_has_no_entry() {
        assert_eq!(settle(ALICE, 0, 10), Ok(None));
    }

    #[test]
    fn rejects_negative_payout() {
        assert_eq!(settle(ALICE, -1, 10), Err(SettleError::NegativePayout));
    }

    #[test]
    fn rejects_payout_overflow() {
        assert_eq!(
            settle(ALICE, 1, i64::MAX),
            Err(SettleError::BalanceOverflow)
        );
    }

    #[test]
    fn payout_adds_amount() {
        let entry = settle(ALICE, 30, 10).unwrap().unwrap();
        assert_eq!(entry.amount, 30);
        assert_eq!(entry.balance_after, 40);
        assert_eq!(entry.reason, LedgerReason::GamePayout);
    }

    #[test]
    fn apply_bps_floors_and_detects_overflow() {
        assert_eq!(apply_bps(100, 20_000), Some(200));
        assert_eq!(apply_bps(15, 19_000), Some(28));
        assert_eq!(apply_bps(1, 0), Some(0));
        assert_eq!(apply_bps(i64::MAX, 20_000), None);
    }
}
