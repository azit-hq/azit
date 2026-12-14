use crate::ledger::{LedgerEntry, LedgerReason};
use crate::user::UserId;

/// 송금 요청
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transfer {
    pub from: UserId,
    pub to: UserId,
    pub amount: i64,
    pub to_can_receive: bool,
}

/// 한 번에 보낼 수 있는 금액 범위
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferLimits {
    pub min: i64,
    pub max: i64,
}

impl TransferLimits {
    pub fn is_valid(&self) -> bool {
        self.min > 0 && self.min <= self.max
    }
}

/// 송금이 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferError {
    /// 자기 자신에게 보내는 경우
    SelfTransfer,
    /// 받을 수 없는 계정에 보내는 경우
    RecipientCannotReceive,
    /// 금액이 잘못된 경우 (0 이하)
    InvalidAmount,
    /// 금액이 최소 한도보다 적은 경우
    BelowMinimum,
    /// 금액이 최대 한도보다 많은 경우
    AboveMaximum,
    /// 송금 한도 설정이 잘못된 경우
    InvalidLimits,
    /// 보내는 쪽 잔액이 부족한 경우
    InsufficientFunds,
    /// 받는 쪽 잔액이 최대 한도를 넘어가는 경우
    BalanceOverflow,
}

/// 송금으로 생기는 양쪽의 거래 내역 항목
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferEntries {
    pub from: LedgerEntry,
    pub to: LedgerEntry,
}

/// 관리자 조정이 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdjustError {
    /// 조정액이 0인 경우
    ZeroAmount,
    /// 회수액이 잔액보다 많은 경우
    InsufficientFunds,
    /// 조정 후 잔액이 최대 한도를 넘는 경우
    BalanceOverflow,
}

pub fn transfer(
    req: &Transfer,
    from_balance: i64,
    to_balance: i64,
    limits: &TransferLimits,
) -> Result<TransferEntries, TransferError> {
    if req.from == req.to {
        return Err(TransferError::SelfTransfer);
    }
    if !req.to_can_receive {
        return Err(TransferError::RecipientCannotReceive);
    }
    if req.amount <= 0 {
        return Err(TransferError::InvalidAmount);
    }
    if !limits.is_valid() {
        return Err(TransferError::InvalidLimits);
    }
    if req.amount < limits.min {
        return Err(TransferError::BelowMinimum);
    }
    if req.amount > limits.max {
        return Err(TransferError::AboveMaximum);
    }
    if from_balance < req.amount {
        return Err(TransferError::InsufficientFunds);
    }
    let to_after = to_balance
        .checked_add(req.amount)
        .ok_or(TransferError::BalanceOverflow)?;

    Ok(TransferEntries {
        from: LedgerEntry {
            user_id: req.from,
            amount: -req.amount,
            balance_after: from_balance - req.amount,
            reason: LedgerReason::Transfer,
        },
        to: LedgerEntry {
            user_id: req.to,
            amount: req.amount,
            balance_after: to_after,
            reason: LedgerReason::Transfer,
        },
    })
}

/// 관리자가 잔액을 늘리거나(양수) 줄이는(음수) 거래 내역 항목을 만듭니다.
pub fn adjust(user: UserId, amount: i64, balance: i64) -> Result<LedgerEntry, AdjustError> {
    if amount == 0 {
        return Err(AdjustError::ZeroAmount);
    }
    let balance_after = balance
        .checked_add(amount)
        .ok_or(AdjustError::BalanceOverflow)?;
    if balance_after < 0 {
        return Err(AdjustError::InsufficientFunds);
    }
    Ok(LedgerEntry {
        user_id: user,
        amount,
        balance_after,
        reason: LedgerReason::AdminAdjust,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::TRANSFER_LIMITS;

    const ALICE: UserId = UserId(1);
    const BOB: UserId = UserId(2);

    fn req(amount: i64) -> Transfer {
        Transfer {
            from: ALICE,
            to: BOB,
            amount,
            to_can_receive: true,
        }
    }

    #[test]
    fn rejects_self_transfer() {
        let r = Transfer {
            to: ALICE,
            ..req(10)
        };
        assert_eq!(
            transfer(&r, 100, 100, &TRANSFER_LIMITS),
            Err(TransferError::SelfTransfer)
        );
    }

    #[test]
    fn rejects_recipient_that_cannot_receive() {
        let r = Transfer {
            to_can_receive: false,
            ..req(10)
        };
        assert_eq!(
            transfer(&r, 100, 0, &TRANSFER_LIMITS),
            Err(TransferError::RecipientCannotReceive)
        );
    }

    #[test]
    fn rejects_non_positive_amount() {
        assert_eq!(
            transfer(&req(0), 100, 0, &TRANSFER_LIMITS),
            Err(TransferError::InvalidAmount)
        );
    }

    #[test]
    fn rejects_insufficient_funds() {
        assert_eq!(
            transfer(&req(101), 100, 0, &TRANSFER_LIMITS),
            Err(TransferError::InsufficientFunds)
        );
    }

    #[test]
    fn rejects_recipient_overflow() {
        assert_eq!(
            transfer(&req(1), 100, i64::MAX, &TRANSFER_LIMITS),
            Err(TransferError::BalanceOverflow)
        );
    }

    #[test]
    fn allows_sending_entire_balance() {
        let TransferEntries { from, to } = transfer(&req(100), 100, 5, &TRANSFER_LIMITS).unwrap();
        assert_eq!(from.balance_after, 0);
        assert_eq!(to.balance_after, 105);
    }

    #[test]
    fn entries_sum_to_zero_and_match_balances() {
        let TransferEntries { from, to } = transfer(&req(30), 100, 50, &TRANSFER_LIMITS).unwrap();
        assert_eq!(from.amount + to.amount, 0);
        assert_eq!(from.user_id, ALICE);
        assert_eq!(to.user_id, BOB);
        assert_eq!(from.balance_after, 100 + from.amount);
        assert_eq!(to.balance_after, 50 + to.amount);
        assert!(from.reason == LedgerReason::Transfer && to.reason == LedgerReason::Transfer);
    }

    #[test]
    fn enforces_transfer_limits() {
        let limits = TransferLimits { min: 10, max: 50 };
        assert_eq!(
            transfer(&req(9), 100, 0, &limits),
            Err(TransferError::BelowMinimum)
        );
        assert_eq!(
            transfer(&req(51), 100, 0, &limits),
            Err(TransferError::AboveMaximum)
        );
        assert!(transfer(&req(10), 100, 0, &limits).is_ok());
        assert!(transfer(&req(50), 100, 0, &limits).is_ok());
    }

    #[test]
    fn rejects_invalid_limits() {
        for limits in [
            TransferLimits { min: 0, max: 10 },
            TransferLimits { min: 20, max: 10 },
        ] {
            assert_eq!(
                transfer(&req(10), 100, 0, &limits),
                Err(TransferError::InvalidLimits)
            );
        }
    }

    #[test]
    fn adjust_grants_and_revokes() {
        let grant = adjust(ALICE, 50, 100).unwrap();
        assert_eq!((grant.amount, grant.balance_after), (50, 150));
        assert_eq!(grant.reason, LedgerReason::AdminAdjust);

        let revoke = adjust(ALICE, -100, 100).unwrap();
        assert_eq!((revoke.amount, revoke.balance_after), (-100, 0));
    }

    #[test]
    fn adjust_rejects_zero_overdraw_and_overflow() {
        assert_eq!(adjust(ALICE, 0, 100), Err(AdjustError::ZeroAmount));
        assert_eq!(
            adjust(ALICE, -101, 100),
            Err(AdjustError::InsufficientFunds)
        );
        assert_eq!(
            adjust(ALICE, 1, i64::MAX),
            Err(AdjustError::BalanceOverflow)
        );
        assert_eq!(
            adjust(ALICE, i64::MIN, 0),
            Err(AdjustError::InsufficientFunds)
        );
    }
}
