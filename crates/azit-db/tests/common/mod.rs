use chrono::{DateTime, Utc};
use sqlx::PgConnection;

use azit_core::checkin::{Checkin, CheckinError, CheckinReward, CheckinRng};
use azit_core::fixtures::DAY_OFFSET;
use azit_core::settings::CheckinSettings;
use azit_core::user::UserId;
use azit_db::wallet::{self, WalletError};

/// 테스트에서 출석 한 번에 받는 보상
pub const CHECKIN_REWARD: i64 = 100;

/// 항상 `CHECKIN_REWARD`를 주는 출석 규칙으로 출석합니다.
pub async fn checkin(
    conn: &mut PgConnection,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<Checkin, WalletError<CheckinError>> {
    let settings = CheckinSettings {
        reward: CheckinReward {
            min: CHECKIN_REWARD,
            max: CHECKIN_REWARD,
            multiple: 1,
            bonus: CHECKIN_REWARD,
            bonus_bps: 0,
        },
        day_offset: DAY_OFFSET,
    };
    wallet::checkin(conn, user, now, &settings, &mut NoBonus).await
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
