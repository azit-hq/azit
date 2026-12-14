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
    FishSale,
    /// 첫 발견·오늘의 물고기·병 속 쌀 등 낚시 보상
    FishingReward,
    RodEnhance,
    /// 보관함·수족관·낚시터 업그레이드
    FishingUpgrade,
    BottleThrow,
    /// 낚시 대결 판돈 보관
    DuelStake,
    /// 낚시 대결 판돈 지급·환불
    DuelPayout,
    /// 쌀을 뺏어 가는 물고기에게 뺏긴 쌀
    FishTheft,
    /// 관리자가 직접 지급·회수한 쌀
    AdminAdjust,
}

/// 거래 내역 한 줄
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerEntry {
    pub user_id: UserId,
    pub amount: i64,
    pub balance_after: i64,
    pub reason: LedgerReason,
}
