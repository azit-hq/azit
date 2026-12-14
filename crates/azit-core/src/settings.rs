use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use chrono::FixedOffset;

use crate::checkin::CheckinReward;
use crate::coinflip::CoinflipRules;
use crate::fishing_settings;
use crate::game::BetLimits;
use crate::user::UserId;
use crate::wallet::TransferLimits;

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

pub const TRANSFER_MIN: &str = "transfer.min";
pub const TRANSFER_MAX: &str = "transfer.max";

/// 거래 내역 조회 개수를 정하지 않았을 때 쓰는 값
pub const LEDGER_DEFAULT_LIMIT: &str = "ledger.default_limit";
/// 거래 내역을 한 번에 조회할 수 있는 최대 개수
pub const LEDGER_MAX_LIMIT: &str = "ledger.max_limit";

/// 관리자 명령을 쓸 수 있는 Discord ID 목록 (쉼표로 구분, 비어 있으면 아무도 못 씁니다)
pub const ADMIN_USER_IDS: &str = "admin.user_ids";

/// 멱등키 보존 기간 (시간). 이 시간 안에는 같은 키로 보낸 요청이 한 번만 처리됩니다.
pub const IDEMPOTENCY_RETENTION_HOURS: &str = "idempotency.retention_hours";

/// 낚시를 뺀 운영 설정 키 전체
pub const KEYS: &[&str] = &[
    CHECKIN_REWARD_MIN,
    CHECKIN_REWARD_MAX,
    CHECKIN_REWARD_MULTIPLE,
    CHECKIN_BONUS,
    CHECKIN_BONUS_BPS,
    CHECKIN_DAY_OFFSET,
    COINFLIP_BET_MIN,
    COINFLIP_BET_MAX,
    COINFLIP_WIN_BONUS_BPS,
    COINFLIP_LOSS_DIVISOR_MIN,
    COINFLIP_LOSS_DIVISOR_MAX,
    CURRENCY_NAME,
    CURRENCY_UNIT,
    TRANSFER_MIN,
    TRANSFER_MAX,
    LEDGER_DEFAULT_LIMIT,
    LEDGER_MAX_LIMIT,
    IDEMPOTENCY_RETENTION_HOURS,
    ADMIN_USER_IDS,
];

/// 화폐 이름·단위의 최대 길이 (글자 수)
pub const MAX_CURRENCY_LABEL_CHARS: usize = 100;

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

/// 송금 운영 설정
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferSettings {
    pub limits: TransferLimits,
}

/// 거래 내역 조회 설정
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerSettings {
    pub default_limit: i64,
    pub max_limit: i64,
}

/// 멱등키 설정
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdempotencySettings {
    pub retention_hours: i32,
}

/// 관리자 설정
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminSettings {
    pub user_ids: Vec<UserId>,
}

/// 저장된 설정 값을 읽지 못한 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    /// 키가 저장되어 있지 않은 경우
    Missing { key: &'static str },
    /// 값의 형식이 잘못된 경우
    Invalid { key: &'static str },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SettingsError::Missing { key } => write!(f, "platform setting {key} is missing"),
            SettingsError::Invalid { key } => write!(f, "platform setting {key} is invalid"),
        }
    }
}

impl std::error::Error for SettingsError {}

impl CheckinSettings {
    /// 저장된 `(키, 값)`에서 출석 설정을 읽습니다. 출석과 상관없는 키는 무시합니다.
    ///
    /// 값의 형식만 확인합니다. 보상 규칙의 범위는 출석할 때 [`CheckinReward::is_valid`]로 확인합니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        let entries = Entries::new(entries);
        Ok(Self {
            reward: CheckinReward {
                min: entries.parse(CHECKIN_REWARD_MIN)?,
                max: entries.parse(CHECKIN_REWARD_MAX)?,
                multiple: entries.parse(CHECKIN_REWARD_MULTIPLE)?,
                bonus: entries.parse(CHECKIN_BONUS)?,
                bonus_bps: entries.parse(CHECKIN_BONUS_BPS)?,
            },
            day_offset: entries.parse(CHECKIN_DAY_OFFSET)?,
        })
    }
}

impl CoinflipSettings {
    /// 저장된 `(키, 값)`에서 동전 뒤집기 설정을 읽습니다. 상관없는 키는 무시합니다.
    ///
    /// 값의 형식만 확인합니다. 규칙의 범위는 판을 처리할 때 [`CoinflipRules::is_valid`]로 확인합니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        let entries = Entries::new(entries);
        Ok(Self {
            rules: CoinflipRules {
                limits: BetLimits {
                    min: entries.parse(COINFLIP_BET_MIN)?,
                    max: entries.parse(COINFLIP_BET_MAX)?,
                },
                win_bonus_bps: entries.parse(COINFLIP_WIN_BONUS_BPS)?,
                loss_divisor_min: entries.parse(COINFLIP_LOSS_DIVISOR_MIN)?,
                loss_divisor_max: entries.parse(COINFLIP_LOSS_DIVISOR_MAX)?,
            },
        })
    }
}

impl CurrencySettings {
    /// 저장된 `(키, 값)`에서 화폐 설정을 읽습니다. 화폐와 상관없는 키는 무시합니다.
    ///
    /// 비어 있거나 [`MAX_CURRENCY_LABEL_CHARS`]보다 긴 값은 거부합니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        let entries = Entries::new(entries);
        Ok(Self {
            name: label(CURRENCY_NAME, entries.get(CURRENCY_NAME)?)?,
            unit: label(CURRENCY_UNIT, entries.get(CURRENCY_UNIT)?)?,
        })
    }
}

impl TransferSettings {
    /// 저장된 `(키, 값)`에서 송금 설정을 읽습니다. 송금과 상관없는 키는 무시합니다.
    ///
    /// 값의 형식만 확인합니다. 한도의 범위는 송금할 때 [`TransferLimits::is_valid`]로 확인합니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        let entries = Entries::new(entries);
        Ok(Self {
            limits: TransferLimits {
                min: entries.parse(TRANSFER_MIN)?,
                max: entries.parse(TRANSFER_MAX)?,
            },
        })
    }
}

impl LedgerSettings {
    /// 저장된 `(키, 값)`에서 거래 내역 조회 설정을 읽습니다. 상관없는 키는 무시합니다.
    ///
    /// 개수는 1 이상이어야 하고, 기본값은 최대 개수를 넘을 수 없습니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        let entries = Entries::new(entries);
        let settings = Self {
            default_limit: entries.parse(LEDGER_DEFAULT_LIMIT)?,
            max_limit: entries.parse(LEDGER_MAX_LIMIT)?,
        };
        if settings.max_limit < 1 {
            return Err(SettingsError::Invalid {
                key: LEDGER_MAX_LIMIT,
            });
        }
        if settings.default_limit < 1 || settings.default_limit > settings.max_limit {
            return Err(SettingsError::Invalid {
                key: LEDGER_DEFAULT_LIMIT,
            });
        }
        Ok(settings)
    }

    /// 요청한 개수를 `1..=max_limit`로 맞춥니다. 없으면 기본값을 씁니다.
    pub fn page_size(&self, requested: Option<i64>) -> i64 {
        requested
            .unwrap_or(self.default_limit)
            .clamp(1, self.max_limit)
    }
}

impl IdempotencySettings {
    /// 저장된 `(키, 값)`에서 멱등키 설정을 읽습니다. 상관없는 키는 무시합니다.
    ///
    /// 보존 기간이 0 이하면 재시도한 요청이 두 번 처리될 수 있어 거부합니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        let entries = Entries::new(entries);
        let retention_hours = entries.parse(IDEMPOTENCY_RETENTION_HOURS)?;
        if retention_hours < 1 {
            return Err(SettingsError::Invalid {
                key: IDEMPOTENCY_RETENTION_HOURS,
            });
        }
        Ok(Self { retention_hours })
    }
}

impl AdminSettings {
    /// 저장된 `(키, 값)`에서 관리자 설정을 읽습니다. 상관없는 키는 무시합니다.
    ///
    /// 양수가 아닌 ID가 있으면 거부합니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        let value = Entries::new(entries).get(ADMIN_USER_IDS)?;
        let user_ids = if value.is_empty() {
            Vec::new()
        } else {
            value
                .split(',')
                .map(|item| match item.trim().parse::<i64>() {
                    Ok(id) if id > 0 => Ok(UserId(id)),
                    _ => Err(SettingsError::Invalid {
                        key: ADMIN_USER_IDS,
                    }),
                })
                .collect::<Result<_, _>>()?
        };
        Ok(Self { user_ids })
    }

    pub fn is_admin(&self, user: UserId) -> bool {
        self.user_ids.contains(&user)
    }
}

/// 코드가 읽는 운영 설정 키 전체
pub fn known_keys() -> impl Iterator<Item = &'static str> {
    KEYS.iter().chain(fishing_settings::KEYS).copied()
}

/// 운영 설정 전체를 읽어 보고 실패한 이유를 모읍니다. 시작할 때 저장된 값을 확인하는 데 씁니다.
pub fn validate_all(entries: &[(&str, &str)]) -> Vec<SettingsError> {
    let entries = || entries.iter().copied();
    [
        CheckinSettings::from_entries(entries()).err(),
        CoinflipSettings::from_entries(entries()).err(),
        CurrencySettings::from_entries(entries()).err(),
        TransferSettings::from_entries(entries()).err(),
        LedgerSettings::from_entries(entries()).err(),
        IdempotencySettings::from_entries(entries()).err(),
        AdminSettings::from_entries(entries()).err(),
        fishing_settings::FishingSettings::from_entries(entries()).err(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// 저장된 `(키, 값)`을 키로 찾는 표. 같은 키가 여러 번 오면 마지막 값을 씁니다.
pub(crate) struct Entries<'a>(HashMap<&'a str, &'a str>);

impl<'a> Entries<'a> {
    pub(crate) fn new(entries: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        Self(
            entries
                .into_iter()
                .map(|(key, value)| (key, value.trim()))
                .collect(),
        )
    }

    pub(crate) fn get(&self, key: &'static str) -> Result<&'a str, SettingsError> {
        self.0
            .get(key)
            .copied()
            .ok_or(SettingsError::Missing { key })
    }

    pub(crate) fn parse<T: FromStr>(&self, key: &'static str) -> Result<T, SettingsError> {
        parse(key, self.get(key)?)
    }
}

pub(crate) fn parse<T: FromStr>(key: &'static str, value: &str) -> Result<T, SettingsError> {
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
    use crate::fixtures::{CHECKIN_REWARD, DAY_OFFSET, SETTINGS, with};

    #[test]
    fn missing_key_is_an_error() {
        let without_bonus = SETTINGS
            .iter()
            .copied()
            .filter(|(k, _)| *k != CHECKIN_BONUS);
        assert_eq!(
            CheckinSettings::from_entries(without_bonus),
            Err(SettingsError::Missing { key: CHECKIN_BONUS })
        );
        assert_eq!(
            CurrencySettings::from_entries([]),
            Err(SettingsError::Missing { key: CURRENCY_NAME })
        );
    }

    #[test]
    fn every_known_key_is_required() {
        for key in known_keys() {
            let entries: Vec<_> = SETTINGS
                .iter()
                .copied()
                .filter(|(k, _)| *k != key)
                .collect();
            assert!(
                validate_all(&entries).contains(&SettingsError::Missing { key }),
                "{key} is listed but never read"
            );
        }
    }

    #[test]
    fn fixture_settings_are_all_valid() {
        assert_eq!(validate_all(SETTINGS), vec![]);
    }

    #[test]
    fn later_entries_win() {
        let settings =
            CheckinSettings::from_entries(with(&[(CHECKIN_BONUS, "7"), (CHECKIN_BONUS, "9")]))
                .unwrap();
        assert_eq!(settings.reward.bonus, 9);
        assert_eq!(settings.reward.min, CHECKIN_REWARD.min);
        assert_eq!(settings.day_offset, DAY_OFFSET);
    }

    #[test]
    fn reads_checkin_entries() {
        let settings = CheckinSettings::from_entries(with(&[
            (CHECKIN_REWARD_MIN, "2"),
            (CHECKIN_REWARD_MAX, " 10 "),
            (CHECKIN_REWARD_MULTIPLE, "5"),
            (CHECKIN_BONUS, "500"),
            (CHECKIN_BONUS_BPS, "0"),
            (CHECKIN_DAY_OFFSET, "+00:00"),
        ]))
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
    fn unrelated_keys_are_ignored() {
        assert!(CheckinSettings::from_entries(with(&[(COINFLIP_BET_MIN, "x")])).is_ok());
    }

    #[test]
    fn parses_day_offset() {
        let settings =
            CheckinSettings::from_entries(with(&[(CHECKIN_DAY_OFFSET, "-05:30")])).unwrap();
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
                CheckinSettings::from_entries(with(&[(key, value)])),
                Err(SettingsError::Invalid { key }),
                "{key} = {value:?}"
            );
        }
    }

    #[test]
    fn range_errors_are_left_to_reward_rules() {
        let settings = CheckinSettings::from_entries(with(&[
            (CHECKIN_REWARD_MIN, "9"),
            (CHECKIN_REWARD_MAX, "1"),
        ]))
        .unwrap();
        assert!(!settings.reward.is_valid());
    }

    #[test]
    fn reads_coinflip_entries() {
        let settings = CoinflipSettings::from_entries(with(&[
            (COINFLIP_BET_MIN, "10"),
            (COINFLIP_BET_MAX, "5000"),
            (COINFLIP_WIN_BONUS_BPS, "2500"),
            (COINFLIP_LOSS_DIVISOR_MIN, "2"),
            (COINFLIP_LOSS_DIVISOR_MAX, "4"),
            (CHECKIN_BONUS, "x"),
        ]))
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
            CoinflipSettings::from_entries(with(&[(COINFLIP_LOSS_DIVISOR_MAX, "-3")])),
            Err(SettingsError::Invalid {
                key: COINFLIP_LOSS_DIVISOR_MAX
            })
        );
        let reversed =
            CoinflipSettings::from_entries(with(&[(COINFLIP_LOSS_DIVISOR_MIN, "20")])).unwrap();
        assert!(!reversed.rules.is_valid());
    }

    #[test]
    fn reads_currency_labels() {
        let settings = CurrencySettings::from_entries(with(&[
            (CURRENCY_NAME, " 보리 "),
            (CURRENCY_UNIT, "알"),
        ]))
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
            CurrencySettings::from_entries(with(&[(CURRENCY_NAME, "  ")])),
            Err(SettingsError::Invalid { key: CURRENCY_NAME })
        );
        assert_eq!(
            CurrencySettings::from_entries(with(&[(CURRENCY_UNIT, long.as_str())])),
            Err(SettingsError::Invalid { key: CURRENCY_UNIT })
        );
        assert!(CurrencySettings::from_entries(with(&[(CURRENCY_UNIT, limit.as_str())])).is_ok());
    }

    #[test]
    fn reads_transfer_limits() {
        let settings =
            TransferSettings::from_entries(with(&[(TRANSFER_MIN, "10"), (TRANSFER_MAX, "500")]))
                .unwrap();
        assert_eq!(settings.limits, TransferLimits { min: 10, max: 500 });
        assert_eq!(
            TransferSettings::from_entries(with(&[(TRANSFER_MAX, "many")])),
            Err(SettingsError::Invalid { key: TRANSFER_MAX })
        );
    }

    #[test]
    fn ledger_page_size_follows_settings() {
        let settings = LedgerSettings::from_entries(with(&[
            (LEDGER_DEFAULT_LIMIT, "5"),
            (LEDGER_MAX_LIMIT, "8"),
        ]))
        .unwrap();
        assert_eq!(settings.page_size(None), 5);
        assert_eq!(settings.page_size(Some(3)), 3);
        assert_eq!(settings.page_size(Some(50)), 8);
        assert_eq!(settings.page_size(Some(0)), 1);
    }

    #[test]
    fn ledger_rejects_unusable_limits() {
        assert_eq!(
            LedgerSettings::from_entries(with(&[(LEDGER_MAX_LIMIT, "0")])),
            Err(SettingsError::Invalid {
                key: LEDGER_MAX_LIMIT
            })
        );
        assert_eq!(
            LedgerSettings::from_entries(with(&[(LEDGER_DEFAULT_LIMIT, "200")])),
            Err(SettingsError::Invalid {
                key: LEDGER_DEFAULT_LIMIT
            })
        );
    }

    #[test]
    fn idempotency_retention_must_be_positive() {
        let settings =
            IdempotencySettings::from_entries(with(&[(IDEMPOTENCY_RETENTION_HOURS, "72")]))
                .unwrap();
        assert_eq!(settings.retention_hours, 72);
        assert_eq!(
            IdempotencySettings::from_entries(with(&[(IDEMPOTENCY_RETENTION_HOURS, "0")])),
            Err(SettingsError::Invalid {
                key: IDEMPOTENCY_RETENTION_HOURS
            })
        );
    }

    #[test]
    fn reads_admin_ids() {
        let admins = AdminSettings::from_entries(with(&[(ADMIN_USER_IDS, "1, 22")])).unwrap();
        assert!(admins.is_admin(UserId(22)));
        assert!(!admins.is_admin(UserId(3)));

        let none = AdminSettings::from_entries(with(&[(ADMIN_USER_IDS, "")])).unwrap();
        assert!(none.user_ids.is_empty());
    }

    #[test]
    fn rejects_malformed_admin_ids() {
        for value in ["abc", "1,,2", "0", "-5"] {
            assert_eq!(
                AdminSettings::from_entries(with(&[(ADMIN_USER_IDS, value)])),
                Err(SettingsError::Invalid {
                    key: ADMIN_USER_IDS
                }),
                "{value}"
            );
        }
    }
}
