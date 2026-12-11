use std::str::FromStr;

use chrono::FixedOffset;

use crate::checkin::{CheckinReward, DEFAULT_CHECKIN_REWARD, DEFAULT_DAY_OFFSET};
use crate::coinflip::{CoinflipRules, DEFAULT_COINFLIP_RULES};

/// 출석 보상 최솟값 (`multiple`을 곱하기 전)
pub const CHECKIN_REWARD_MIN: &str = "checkin.reward_min";
/// 출석 보상 최댓값 (`multiple`을 곱하기 전)
pub const CHECKIN_REWARD_MAX: &str = "checkin.reward_max";
pub const CHECKIN_REWARD_MULTIPLE: &str = "checkin.reward_multiple";
pub const CHECKIN_BONUS: &str = "checkin.bonus";
/// 출석 보너스 당첨 확률 (bps)
pub const CHECKIN_BONUS_BPS: &str = "checkin.bonus_bps";
/// 출석 하루 경계 (예: `+09:00`)
pub const CHECKIN_DAY_OFFSET: &str = "checkin.day_offset";

pub const COINFLIP_BET_MIN: &str = "coinflip.bet_min";
pub const COINFLIP_BET_MAX: &str = "coinflip.bet_max";
/// 이겼을 때 배팅액에 더해 주는 비율 (bps)
pub const COINFLIP_WIN_BONUS_BPS: &str = "coinflip.win_bonus_bps";
pub const COINFLIP_LOSS_DIVISOR_MIN: &str = "coinflip.loss_divisor_min";
pub const COINFLIP_LOSS_DIVISOR_MAX: &str = "coinflip.loss_divisor_max";

/// 화폐 표시 이름 (예: 쌀)
pub const CURRENCY_NAME: &str = "currency.name";
/// 금액 뒤에 붙는 단위 (예: 톨)
pub const CURRENCY_UNIT: &str = "currency.unit";

pub const DEFAULT_CURRENCY_NAME: &str = "쌀";
pub const DEFAULT_CURRENCY_UNIT: &str = "톨";
/// 화폐 이름·단위의 최대 길이 (글자 수)
pub const MAX_CURRENCY_LABEL_CHARS: usize = 16;

/// 출석 운영 설정
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckinSettings {
    pub reward: CheckinReward,
    pub day_offset: FixedOffset,
}

/// 동전 뒤집기 운영 설정
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoinflipSettings {
    pub rules: CoinflipRules,
}

/// 화폐 표시 설정
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrencySettings {
    pub name: String,
    pub unit: String,
}

/// 저장된 설정 값을 읽지 못한 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    /// 값의 형식이 잘못된 경우
    Invalid { key: &'static str },
}

impl Default for CheckinSettings {
    fn default() -> Self {
        Self {
            reward: DEFAULT_CHECKIN_REWARD,
            day_offset: DEFAULT_DAY_OFFSET,
        }
    }
}

impl CheckinSettings {
    /// 저장된 `(키, 값)`으로 기본값을 덮어씁니다. 출석과 상관없는 키는 무시합니다.
    ///
    /// 값의 형식만 확인합니다. 보상 규칙의 범위는 출석할 때 [`CheckinReward::is_valid`]로 확인합니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        fold_entries(Self::default(), entries, Self::apply)
    }

    fn apply(&mut self, key: &str, value: &str) -> Result<(), SettingsError> {
        let reward = &mut self.reward;
        match key {
            CHECKIN_REWARD_MIN => reward.min = parse(CHECKIN_REWARD_MIN, value)?,
            CHECKIN_REWARD_MAX => reward.max = parse(CHECKIN_REWARD_MAX, value)?,
            CHECKIN_REWARD_MULTIPLE => reward.multiple = parse(CHECKIN_REWARD_MULTIPLE, value)?,
            CHECKIN_BONUS => reward.bonus = parse(CHECKIN_BONUS, value)?,
            CHECKIN_BONUS_BPS => reward.bonus_bps = parse(CHECKIN_BONUS_BPS, value)?,
            CHECKIN_DAY_OFFSET => self.day_offset = parse(CHECKIN_DAY_OFFSET, value)?,
            _ => {}
        }
        Ok(())
    }
}

impl Default for CoinflipSettings {
    fn default() -> Self {
        Self {
            rules: DEFAULT_COINFLIP_RULES,
        }
    }
}

impl CoinflipSettings {
    /// 저장된 `(키, 값)`으로 기본값을 덮어씁니다. 동전 뒤집기와 상관없는 키는 무시합니다.
    ///
    /// 값의 형식만 확인합니다. 규칙의 범위는 판을 처리할 때 [`CoinflipRules::is_valid`]로 확인합니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        fold_entries(Self::default(), entries, Self::apply)
    }

    fn apply(&mut self, key: &str, value: &str) -> Result<(), SettingsError> {
        let rules = &mut self.rules;
        match key {
            COINFLIP_BET_MIN => rules.limits.min = parse(COINFLIP_BET_MIN, value)?,
            COINFLIP_BET_MAX => rules.limits.max = parse(COINFLIP_BET_MAX, value)?,
            COINFLIP_WIN_BONUS_BPS => rules.win_bonus_bps = parse(COINFLIP_WIN_BONUS_BPS, value)?,
            COINFLIP_LOSS_DIVISOR_MIN => {
                rules.loss_divisor_min = parse(COINFLIP_LOSS_DIVISOR_MIN, value)?;
            }
            COINFLIP_LOSS_DIVISOR_MAX => {
                rules.loss_divisor_max = parse(COINFLIP_LOSS_DIVISOR_MAX, value)?;
            }
            _ => {}
        }
        Ok(())
    }
}

impl Default for CurrencySettings {
    fn default() -> Self {
        Self {
            name: DEFAULT_CURRENCY_NAME.to_owned(),
            unit: DEFAULT_CURRENCY_UNIT.to_owned(),
        }
    }
}

impl CurrencySettings {
    /// 저장된 `(키, 값)`으로 기본값을 덮어씁니다. 화폐와 상관없는 키는 무시합니다.
    ///
    /// 비어 있거나 [`MAX_CURRENCY_LABEL_CHARS`]보다 긴 값은 거부합니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        fold_entries(Self::default(), entries, Self::apply)
    }

    fn apply(&mut self, key: &str, value: &str) -> Result<(), SettingsError> {
        match key {
            CURRENCY_NAME => self.name = label(CURRENCY_NAME, value)?,
            CURRENCY_UNIT => self.unit = label(CURRENCY_UNIT, value)?,
            _ => {}
        }
        Ok(())
    }
}

fn fold_entries<'a, T>(
    mut settings: T,
    entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    apply: impl Fn(&mut T, &str, &str) -> Result<(), SettingsError>,
) -> Result<T, SettingsError> {
    for (key, value) in entries {
        apply(&mut settings, key, value.trim())?;
    }
    Ok(settings)
}

fn parse<T: FromStr>(key: &'static str, value: &str) -> Result<T, SettingsError> {
    value.parse().map_err(|_| SettingsError::Invalid { key })
}

fn label(key: &'static str, value: &str) -> Result<String, SettingsError> {
    let chars = value.chars().count();
    if chars == 0 || chars > MAX_CURRENCY_LABEL_CHARS {
        return Err(SettingsError::Invalid { key });
    }
    Ok(value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_entries_use_defaults() {
        assert_eq!(
            CheckinSettings::from_entries([]),
            Ok(CheckinSettings::default())
        );
    }

    #[test]
    fn entries_override_defaults() {
        let settings = CheckinSettings::from_entries([
            (CHECKIN_REWARD_MIN, "2"),
            (CHECKIN_REWARD_MAX, " 10 "),
            (CHECKIN_REWARD_MULTIPLE, "5"),
            (CHECKIN_BONUS, "500"),
            (CHECKIN_BONUS_BPS, "0"),
            (CHECKIN_DAY_OFFSET, "+00:00"),
        ])
        .unwrap();

        assert_eq!(
            settings,
            CheckinSettings {
                reward: CheckinReward {
                    min: 2,
                    max: 10,
                    multiple: 5,
                    bonus: 500,
                    bonus_bps: 0,
                },
                day_offset: FixedOffset::east_opt(0).unwrap(),
            }
        );
    }

    #[test]
    fn missing_keys_keep_defaults() {
        let settings = CheckinSettings::from_entries([(CHECKIN_BONUS, "7")]).unwrap();
        assert_eq!(settings.reward.bonus, 7);
        assert_eq!(settings.reward.min, DEFAULT_CHECKIN_REWARD.min);
        assert_eq!(settings.day_offset, DEFAULT_DAY_OFFSET);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        assert_eq!(
            CheckinSettings::from_entries([(CURRENCY_NAME, "쌀"), (COINFLIP_BET_MIN, "x")]),
            Ok(CheckinSettings::default())
        );
    }

    #[test]
    fn parses_day_offset() {
        let settings = CheckinSettings::from_entries([(CHECKIN_DAY_OFFSET, "-05:30")]).unwrap();
        assert_eq!(
            settings.day_offset,
            FixedOffset::west_opt(5 * 3600 + 30 * 60).unwrap()
        );
    }

    #[test]
    fn rejects_malformed_values() {
        let cases = [
            (CHECKIN_REWARD_MIN, "abc"),
            (CHECKIN_REWARD_MAX, ""),
            (CHECKIN_REWARD_MULTIPLE, "1.5"),
            (CHECKIN_BONUS, "99999999999999999999"),
            (CHECKIN_BONUS_BPS, "-1"),
            (CHECKIN_DAY_OFFSET, "KST"),
        ];
        for (key, value) in cases {
            assert_eq!(
                CheckinSettings::from_entries([(key, value)]),
                Err(SettingsError::Invalid { key }),
                "{key} = {value:?}"
            );
        }
    }

    #[test]
    fn range_errors_are_left_to_reward_rules() {
        let settings =
            CheckinSettings::from_entries([(CHECKIN_REWARD_MIN, "9"), (CHECKIN_REWARD_MAX, "1")])
                .unwrap();
        assert!(!settings.reward.is_valid());
    }

    #[test]
    fn coinflip_entries_override_defaults() {
        let settings = CoinflipSettings::from_entries([
            (COINFLIP_BET_MIN, "10"),
            (COINFLIP_BET_MAX, "5000"),
            (COINFLIP_WIN_BONUS_BPS, "2500"),
            (COINFLIP_LOSS_DIVISOR_MIN, "2"),
            (COINFLIP_LOSS_DIVISOR_MAX, "4"),
            (CHECKIN_BONUS, "x"),
        ])
        .unwrap();

        let rules = settings.rules;
        assert_eq!((rules.limits.min, rules.limits.max), (10, 5000));
        assert_eq!(rules.win_bonus_bps, 2500);
        assert_eq!((rules.loss_divisor_min, rules.loss_divisor_max), (2, 4));
        assert!(rules.is_valid());
    }

    #[test]
    fn coinflip_rejects_malformed_values() {
        assert_eq!(
            CoinflipSettings::from_entries([(COINFLIP_LOSS_DIVISOR_MAX, "-3")]),
            Err(SettingsError::Invalid {
                key: COINFLIP_LOSS_DIVISOR_MAX
            })
        );
        let reversed = CoinflipSettings::from_entries([(COINFLIP_LOSS_DIVISOR_MIN, "20")]).unwrap();
        assert!(!reversed.rules.is_valid());
    }

    #[test]
    fn currency_defaults_and_overrides() {
        assert_eq!(
            CurrencySettings::from_entries([]).unwrap(),
            CurrencySettings {
                name: "쌀".into(),
                unit: "톨".into(),
            }
        );
        let settings =
            CurrencySettings::from_entries([(CURRENCY_NAME, " 보리 "), (CURRENCY_UNIT, "알")])
                .unwrap();
        assert_eq!(
            (settings.name.as_str(), settings.unit.as_str()),
            ("보리", "알")
        );
    }

    #[test]
    fn currency_rejects_empty_or_long_labels() {
        let long = "가".repeat(MAX_CURRENCY_LABEL_CHARS + 1);
        let limit = "가".repeat(MAX_CURRENCY_LABEL_CHARS);
        assert_eq!(
            CurrencySettings::from_entries([(CURRENCY_NAME, "  ")]),
            Err(SettingsError::Invalid { key: CURRENCY_NAME })
        );
        assert_eq!(
            CurrencySettings::from_entries([(CURRENCY_UNIT, long.as_str())]),
            Err(SettingsError::Invalid { key: CURRENCY_UNIT })
        );
        assert!(CurrencySettings::from_entries([(CURRENCY_UNIT, limit.as_str())]).is_ok());
    }
}
