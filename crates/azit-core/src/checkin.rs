use chrono::{DateTime, FixedOffset, NaiveDate, Utc};

use crate::ledger::{LedgerEntry, LedgerReason};
use crate::user::UserId;

/// 출석 보상 기본값
pub const DEFAULT_CHECKIN_REWARD: i64 = 100;

/// 출석 하루 경계 기본값 (KST 00:00)
pub const DEFAULT_DAY_OFFSET: FixedOffset =
    FixedOffset::east_opt(9 * 3600).expect("KST offset is always valid");

/// 출석 체크 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checkin {
    /// 출석한 시간
    pub date: NaiveDate,
    /// 지급한 리워드에 대한 거래 내역
    pub entry: LedgerEntry,
}

/// 출석이 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckinError {
    /// 오늘 이미 출석함
    AlreadyCheckedIn,
    /// 리워드가 잘못된 경우 (0 이하)
    InvalidReward,
    /// 리워드 지급 후 잔액이 최대 한도를 넘어가는 경우
    BalanceOverflow,
}

/// 출석을 처리합니다.
///
/// # Arguments
/// - `now`: 현재 시각 (UTC)
/// - `day_offset`: 하루 경계 기준 (예: KST는 +09:00)
/// - `last_checkin_at`: 마지막 출석 시각 (UTC, 없으면 None)
pub fn checkin(
    user_id: UserId,
    now: DateTime<Utc>,
    day_offset: FixedOffset,
    last_checkin_at: Option<DateTime<Utc>>,
    balance: i64,
    reward: i64,
) -> Result<Checkin, CheckinError> {
    let date = checkin_day(now, day_offset);
    if last_checkin_at.is_some_and(|last| checkin_day(last, day_offset) >= date) {
        return Err(CheckinError::AlreadyCheckedIn);
    }
    if reward <= 0 {
        return Err(CheckinError::InvalidReward);
    }
    let balance_after = balance
        .checked_add(reward)
        .ok_or(CheckinError::BalanceOverflow)?;

    Ok(Checkin {
        date,
        entry: LedgerEntry {
            user_id,
            amount: reward,
            balance_after,
            reason: LedgerReason::Checkin,
        },
    })
}

/// UTC 시간을 `offset` 기준 날짜로 변환합니다.
pub fn checkin_day(now: DateTime<Utc>, offset: FixedOffset) -> NaiveDate {
    now.with_timezone(&offset).date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: UserId = UserId(1);
    const KST: FixedOffset = DEFAULT_DAY_OFFSET;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn kst_day_changes_at_utc_15() {
        assert_eq!(
            checkin_day(utc("2026-12-06T14:59:59Z"), KST),
            date(2026, 12, 6)
        );
        assert_eq!(
            checkin_day(utc("2026-12-06T15:00:00Z"), KST),
            date(2026, 12, 7)
        );
    }

    #[test]
    fn utc_offset_day_changes_at_utc_midnight() {
        let utc0 = FixedOffset::east_opt(0).unwrap();
        assert_eq!(
            checkin_day(utc("2026-12-06T23:59:59Z"), utc0),
            date(2026, 12, 6)
        );
        assert_eq!(
            checkin_day(utc("2026-12-07T00:00:00Z"), utc0),
            date(2026, 12, 7)
        );
    }

    #[test]
    fn same_instant_is_different_day_per_offset() {
        let now = utc("2026-12-06T16:00:00Z");
        let utc0 = FixedOffset::east_opt(0).unwrap();
        assert!(checkin(USER, now, KST, Some(utc("2026-12-06T10:00:00Z")), 0, 100).is_ok());
        assert_eq!(
            checkin(USER, now, utc0, Some(utc("2026-12-06T10:00:00Z")), 0, 100),
            Err(CheckinError::AlreadyCheckedIn)
        );
    }

    #[test]
    fn first_checkin_pays_reward() {
        let c = checkin(USER, utc("2026-12-06T03:00:00Z"), KST, None, 0, 100).unwrap();
        assert_eq!(c.date, date(2026, 12, 6));
        assert_eq!(c.entry.amount, 100);
        assert_eq!(c.entry.balance_after, 100);
        assert_eq!(c.entry.reason, LedgerReason::Checkin);
    }

    #[test]
    fn rejects_second_checkin_same_kst_day() {
        let now = utc("2026-12-06T14:59:59Z");
        assert_eq!(
            checkin(USER, now, KST, Some(utc("2026-12-06T10:00:00Z")), 100, 100),
            Err(CheckinError::AlreadyCheckedIn)
        );
    }

    #[test]
    fn allows_checkin_after_kst_midnight() {
        let now = utc("2026-12-06T15:00:00Z");
        let c = checkin(USER, now, KST, Some(utc("2026-12-06T10:00:00Z")), 100, 100).unwrap();
        assert_eq!(c.date, date(2026, 12, 7));
        assert_eq!(c.entry.balance_after, 200);
    }

    #[test]
    fn rejects_non_positive_reward() {
        let now = utc("2026-12-06T03:00:00Z");
        assert_eq!(
            checkin(USER, now, KST, None, 0, 0),
            Err(CheckinError::InvalidReward)
        );
    }

    #[test]
    fn rejects_balance_overflow() {
        let now = utc("2026-12-06T03:00:00Z");
        assert_eq!(
            checkin(USER, now, KST, None, i64::MAX, 1),
            Err(CheckinError::BalanceOverflow)
        );
    }
}
