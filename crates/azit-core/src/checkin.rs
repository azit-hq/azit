use chrono::{DateTime, FixedOffset, NaiveDate, NaiveTime, Utc};

use crate::game::BPS_SCALE;
use crate::ledger::{LedgerEntry, LedgerReason};
use crate::user::UserId;

/// 출석 보상 규칙
///
/// 보상은 `min..=max`에서 뽑은 수에 `multiple`을 곱한 값입니다.
/// `bonus_bps` 확률로 당첨되면 대신 `bonus`를 그대로 줍니다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckinReward {
    pub min: i64,
    pub max: i64,
    pub multiple: i64,
    pub bonus: i64,
    /// 보너스 당첨 확률 (bps)
    pub bonus_bps: u32,
}

impl CheckinReward {
    pub fn is_valid(&self) -> bool {
        self.min <= self.max
            && self.multiple >= 1
            && i64::from(self.bonus_bps) <= BPS_SCALE
            && self.min.checked_mul(self.multiple).is_some()
            && self.max.checked_mul(self.multiple).is_some()
    }
}

/// 출석 보상에 쓰는 난수
pub trait CheckinRng {
    /// `bps / 10000` 확률로 `true`를 냅니다.
    fn chance(&mut self, bps: u32) -> bool;
    /// `min..=max` 범위의 정수를 균등하게 뽑습니다.
    fn roll(&mut self, min: i64, max: i64) -> i64;
}

/// 출석 체크 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checkin {
    /// 출석한 시간
    pub date: NaiveDate,
    /// 보너스에 당첨됐는지
    pub bonus: bool,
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
    /// 보상 규칙 설정이 잘못된 경우
    InvalidRewardRules,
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
    rules: &CheckinReward,
    rng: &mut impl CheckinRng,
) -> Result<Checkin, CheckinError> {
    let date = checkin_day(now, day_offset);
    if last_checkin_at.is_some_and(|last| checkin_day(last, day_offset) >= date) {
        return Err(CheckinError::AlreadyCheckedIn);
    }
    if !rules.is_valid() {
        return Err(CheckinError::InvalidRewardRules);
    }
    let (reward, bonus) = roll_reward(rules, rng);
    if reward <= 0 {
        return Err(CheckinError::InvalidReward);
    }
    let balance_after = balance
        .checked_add(reward)
        .ok_or(CheckinError::BalanceOverflow)?;

    Ok(Checkin {
        date,
        bonus,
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

/// `offset` 기준으로 다음 날이 시작되는 시각(UTC)을 구합니다.
pub fn next_day_start(now: DateTime<Utc>, offset: FixedOffset) -> DateTime<Utc> {
    let tomorrow = checkin_day(now, offset)
        .succ_opt()
        .unwrap_or(NaiveDate::MAX)
        .and_time(NaiveTime::MIN);
    tomorrow
        .and_local_timezone(offset)
        .single()
        .map_or(now, |start| start.with_timezone(&Utc))
}

/// 보상액과 보너스 당첨 여부를 뽑습니다. `rules`는 검증된 상태여야 합니다.
fn roll_reward(rules: &CheckinReward, rng: &mut impl CheckinRng) -> (i64, bool) {
    if rng.chance(rules.bonus_bps) {
        return (rules.bonus, true);
    }
    let roll = rng.roll(rules.min, rules.max).clamp(rules.min, rules.max);
    (roll * rules.multiple, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{CHECKIN_REWARD, DAY_OFFSET};

    const USER: UserId = UserId(1);
    const KST: FixedOffset = DAY_OFFSET;

    #[test]
    fn next_day_starts_at_local_midnight() {
        let now = DateTime::parse_from_rfc3339("2026-12-12T23:30:00+09:00")
            .unwrap()
            .with_timezone(&Utc);
        let expected = DateTime::parse_from_rfc3339("2026-12-13T00:00:00+09:00").unwrap();
        assert_eq!(next_day_start(now, KST), expected);
        let just_after = DateTime::parse_from_rfc3339("2026-12-13T00:00:00+09:00")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(
            next_day_start(just_after, KST),
            DateTime::parse_from_rfc3339("2026-12-14T00:00:00+09:00").unwrap()
        );
    }

    /// 보너스 없이 항상 `amount`를 주는 규칙
    fn fixed(amount: i64) -> CheckinReward {
        CheckinReward {
            min: amount,
            max: amount,
            multiple: 1,
            bonus: 1,
            bonus_bps: 0,
        }
    }

    struct NoBonus;

    impl CheckinRng for NoBonus {
        fn chance(&mut self, _bps: u32) -> bool {
            false
        }

        fn roll(&mut self, min: i64, _max: i64) -> i64 {
            min
        }
    }

    struct FixedRng {
        bonus: bool,
        roll: i64,
        last_bps: Option<u32>,
        last_range: Option<(i64, i64)>,
    }

    impl FixedRng {
        fn new(bonus: bool, roll: i64) -> Self {
            Self {
                bonus,
                roll,
                last_bps: None,
                last_range: None,
            }
        }
    }

    impl CheckinRng for FixedRng {
        fn chance(&mut self, bps: u32) -> bool {
            self.last_bps = Some(bps);
            self.bonus
        }

        fn roll(&mut self, min: i64, max: i64) -> i64 {
            self.last_range = Some((min, max));
            self.roll
        }
    }

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn same_instant_is_different_day_per_offset() {
        let now = utc("2026-12-06T16:00:00Z");
        let utc0 = FixedOffset::east_opt(0).unwrap();
        assert!(
            checkin(
                USER,
                now,
                KST,
                Some(utc("2026-12-06T10:00:00Z")),
                0,
                &fixed(100),
                &mut NoBonus
            )
            .is_ok()
        );
        assert_eq!(
            checkin(
                USER,
                now,
                utc0,
                Some(utc("2026-12-06T10:00:00Z")),
                0,
                &fixed(100),
                &mut NoBonus
            ),
            Err(CheckinError::AlreadyCheckedIn)
        );
    }

    #[test]
    fn first_checkin_pays_reward() {
        let c = checkin(
            USER,
            utc("2026-12-06T03:00:00Z"),
            KST,
            None,
            0,
            &fixed(100),
            &mut NoBonus,
        )
        .unwrap();
        assert_eq!(c.date, date(2026, 12, 6));
        assert_eq!(c.entry.amount, 100);
        assert_eq!(c.entry.balance_after, 100);
        assert_eq!(c.entry.reason, LedgerReason::Checkin);
    }

    #[test]
    fn rejects_second_checkin_same_kst_day() {
        let now = utc("2026-12-06T14:59:59Z");
        assert_eq!(
            checkin(
                USER,
                now,
                KST,
                Some(utc("2026-12-06T10:00:00Z")),
                100,
                &fixed(100),
                &mut NoBonus
            ),
            Err(CheckinError::AlreadyCheckedIn)
        );
    }

    #[test]
    fn allows_checkin_after_kst_midnight() {
        let now = utc("2026-12-06T15:00:00Z");
        let c = checkin(
            USER,
            now,
            KST,
            Some(utc("2026-12-06T10:00:00Z")),
            100,
            &fixed(100),
            &mut NoBonus,
        )
        .unwrap();
        assert_eq!(c.date, date(2026, 12, 7));
        assert_eq!(c.entry.balance_after, 200);
    }

    #[test]
    fn rejects_non_positive_reward() {
        let now = utc("2026-12-06T03:00:00Z");
        assert_eq!(
            checkin(USER, now, KST, None, 0, &fixed(0), &mut NoBonus),
            Err(CheckinError::InvalidReward)
        );
    }

    #[test]
    fn rejects_balance_overflow() {
        let now = utc("2026-12-06T03:00:00Z");
        assert_eq!(
            checkin(USER, now, KST, None, i64::MAX, &fixed(1), &mut NoBonus),
            Err(CheckinError::BalanceOverflow)
        );
    }

    #[test]
    fn reward_is_roll_times_multiple() {
        let now = utc("2026-12-06T03:00:00Z");
        let mut rng = FixedRng::new(false, 3);
        let c = checkin(USER, now, KST, None, 10, &CHECKIN_REWARD, &mut rng).unwrap();
        assert_eq!(c.entry.amount, 3 * CHECKIN_REWARD.multiple);
        assert_eq!(c.entry.balance_after, 10 + c.entry.amount);
        assert!(!c.bonus);
        assert_eq!(rng.last_bps, Some(CHECKIN_REWARD.bonus_bps));
        assert_eq!(
            rng.last_range,
            Some((CHECKIN_REWARD.min, CHECKIN_REWARD.max))
        );
    }

    #[test]
    fn bonus_pays_fixed_amount_without_roll() {
        let now = utc("2026-12-06T03:00:00Z");
        let mut rng = FixedRng::new(true, 3);
        let c = checkin(USER, now, KST, None, 0, &CHECKIN_REWARD, &mut rng).unwrap();
        assert!(c.bonus);
        assert_eq!(c.entry.amount, CHECKIN_REWARD.bonus);
        assert_eq!(rng.last_range, None);
    }

    #[test]
    fn clamps_out_of_range_roll() {
        let now = utc("2026-12-06T03:00:00Z");
        let rules = CHECKIN_REWARD;
        let high = checkin(
            USER,
            now,
            KST,
            None,
            0,
            &rules,
            &mut FixedRng::new(false, 1_000),
        );
        assert_eq!(high.unwrap().entry.amount, rules.max * rules.multiple);
        let low = checkin(
            USER,
            now,
            KST,
            None,
            0,
            &rules,
            &mut FixedRng::new(false, -5),
        );
        assert_eq!(low.unwrap().entry.amount, rules.min * rules.multiple);
    }

    #[test]
    fn already_checked_in_does_not_roll() {
        let now = utc("2026-12-06T03:00:00Z");
        let mut rng = FixedRng::new(true, 1);
        assert_eq!(
            checkin(USER, now, KST, Some(now), 0, &CHECKIN_REWARD, &mut rng),
            Err(CheckinError::AlreadyCheckedIn)
        );
        assert_eq!(rng.last_bps, None);
    }

    #[test]
    fn rejects_invalid_rules() {
        let now = utc("2026-12-06T03:00:00Z");
        let base = CHECKIN_REWARD;
        let invalid = [
            CheckinReward {
                min: 9,
                max: 8,
                ..base
            },
            CheckinReward {
                multiple: 0,
                ..base
            },
            CheckinReward {
                bonus_bps: 10_001,
                ..base
            },
            CheckinReward {
                max: i64::MAX,
                multiple: 2,
                ..base
            },
        ];
        for rules in invalid {
            assert_eq!(
                checkin(USER, now, KST, None, 0, &rules, &mut NoBonus),
                Err(CheckinError::InvalidRewardRules),
                "{rules:?}"
            );
        }
    }

    #[test]
    fn rejects_non_positive_bonus() {
        let now = utc("2026-12-06T03:00:00Z");
        let rules = CheckinReward {
            bonus: 0,
            ..CHECKIN_REWARD
        };
        assert_eq!(
            checkin(USER, now, KST, None, 0, &rules, &mut FixedRng::new(true, 1)),
            Err(CheckinError::InvalidReward)
        );
    }

    #[test]
    fn default_rules_are_valid_and_average_near_100() {
        let r = CHECKIN_REWARD;
        assert!(r.is_valid());
        // 기댓값을 bps 단위 정수로 계산합니다.
        let p = i64::from(r.bonus_bps);
        let mean_roll_x2 = (r.min + r.max) * r.multiple;
        let mean_x2_bps = (BPS_SCALE - p) * mean_roll_x2 + p * 2 * r.bonus;
        let mean = mean_x2_bps / (2 * BPS_SCALE);
        assert!((90..=110).contains(&mean), "mean = {mean}");
    }
}
