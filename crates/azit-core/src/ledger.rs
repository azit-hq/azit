use crate::user::UserId;

/// 잔액이 바뀐 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LedgerReason {
    Checkin,
    Transfer,
    /// 게임 배팅액 차감
    GameBet,
    /// 게임 결과 지급
    GamePayout,
}

/// 거래 내역 한 줄
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerEntry {
    pub user_id: UserId,
    pub amount: i64,
    pub balance_after: i64,
    pub reason: LedgerReason,
}
