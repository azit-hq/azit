use std::str::FromStr;

use crate::fishing::{CastTimingRules, CatchRules, GRADE_COUNT, Grade};
use crate::fishing_economy::EnhanceRules;
use crate::fishing_social::{BottleRules, DuelRules};
use crate::settings::{Entries, SettingsError, parse};

/// 등급별 기본 가중치 (쉼표로 구분, 일반부터 신화까지)
pub const FISHING_GRADE_WEIGHTS: &str = "fishing.grade_weights";
/// 낚싯대 효과가 최대치의 절반에 이르는 단계
pub const FISHING_ROD_HALF_LEVEL: &str = "fishing.rod_half_level";
/// 낚싯대로 늘릴 수 있는 희귀 이상 가중치 비율의 최대치 (bps)
pub const FISHING_ROD_RARE_MAX_BPS: &str = "fishing.rod_rare_max_bps";
/// 낚싯대로 길이를 한 번 더 뽑을 확률의 최대치 (bps)
pub const FISHING_ROD_LENGTH_MAX_BPS: &str = "fishing.rod_length_max_bps";
/// 원본이 잡혔을 때 변종으로 바뀔 확률 (bps)
pub const FISHING_VARIANT_BPS: &str = "fishing.variant_bps";
pub const FISHING_LENGTH_EXPONENT: &str = "fishing.length_exponent";
/// 모든 물고기 가치에 곱하는 배율 (bps, 10000 = 1배)
pub const FISHING_PRICE_SCALE_BPS: &str = "fishing.price_scale_bps";
pub const FISHING_WAIT_MIN_MS: &str = "fishing.wait_min_ms";
pub const FISHING_WAIT_MAX_MS: &str = "fishing.wait_max_ms";
pub const FISHING_WINDOW_MS: &str = "fishing.window_ms";
pub const FISHING_WINDOW_MS_PER_LEVEL: &str = "fishing.window_ms_per_level";
/// 낚싯대로 늘릴 수 있는 판정 시간의 상한 (밀리초)
pub const FISHING_WINDOW_MAX_MS: &str = "fishing.window_max_ms";
/// 낚싯대로 줄일 수 있는 입질 대기 시간의 최대치 (밀리초)
pub const FISHING_ROD_WAIT_CUT_MAX_MS: &str = "fishing.rod_wait_cut_max_ms";
/// 낚싯대로 줄여도 이보다 짧아지지 않는 입질 대기 시간 (밀리초)
pub const FISHING_WAIT_FLOOR_MS: &str = "fishing.wait_floor_ms";
/// 입질 화면이 늦게 바뀌는 것을 감안해 판을 더 살려 두는 시간 (밀리초)
pub const FISHING_GRACE_MS: &str = "fishing.grace_ms";
/// 등급별 평균 가치 (쉼표로 구분)
pub const FISHING_GRADE_VALUES: &str = "fishing.grade_values";
/// 첫 발견 보너스 = 등급 평균 가치 × 이 값
pub const FISHING_FIRST_CATCH_MULTIPLIER: &str = "fishing.first_catch_multiplier";
pub const FISHING_TODAYS_FISH_BONUS: &str = "fishing.todays_fish_bonus";
pub const FISHING_ENHANCE_BASE_COST: &str = "fishing.enhance_base_cost";
pub const FISHING_ENHANCE_COST_GROWTH_BPS: &str = "fishing.enhance_cost_growth_bps";
pub const FISHING_ENHANCE_SUCCESS_START_BPS: &str = "fishing.enhance_success_start_bps";
pub const FISHING_ENHANCE_SUCCESS_STEP_BPS: &str = "fishing.enhance_success_step_bps";
pub const FISHING_ENHANCE_SUCCESS_MIN_BPS: &str = "fishing.enhance_success_min_bps";
/// 실패할 때마다 다음 성공률에 더하는 값 (bps)
pub const FISHING_ENHANCE_PITY_STEP_BPS: &str = "fishing.enhance_pity_step_bps";
/// 이 횟수만큼 연속 실패하면 다음 강화는 확정 성공
pub const FISHING_ENHANCE_PITY_LIMIT: &str = "fishing.enhance_pity_limit";
/// 이 단계부터 실패하면 확률로 1단계 내려감
pub const FISHING_ENHANCE_DROP_FROM_LEVEL: &str = "fishing.enhance_drop_from_level";
pub const FISHING_ENHANCE_DROP_START_BPS: &str = "fishing.enhance_drop_start_bps";
pub const FISHING_ENHANCE_DROP_STEP_BPS: &str = "fishing.enhance_drop_step_bps";
pub const FISHING_ENHANCE_DROP_MAX_BPS: &str = "fishing.enhance_drop_max_bps";
/// 보관함 레벨별 용량 (쉼표로 구분)
pub const FISHING_STORAGE_CAPACITIES: &str = "fishing.storage_capacities";
/// 보관함 업그레이드 비용 (용량 수 - 1개)
pub const FISHING_STORAGE_COSTS: &str = "fishing.storage_costs";
/// 보관함 레벨별 표시 이름 (용량 수만큼)
pub const FISHING_STORAGE_NAMES: &str = "fishing.storage_names";
pub const FISHING_AQUARIUM_BASE_SLOTS: &str = "fishing.aquarium_base_slots";
/// 수족관 칸 확장 비용 (쉼표로 구분, 한 번에 한 칸)
pub const FISHING_AQUARIUM_SLOT_COSTS: &str = "fishing.aquarium_slot_costs";
pub const FISHING_BOTTLE_COST: &str = "fishing.bottle_cost";
pub const FISHING_BOTTLE_MAX_CHARS: &str = "fishing.bottle_max_chars";
pub const FISHING_BOTTLE_CATCH_BPS: &str = "fishing.bottle_catch_bps";
pub const FISHING_BOTTLE_GIFT_BPS: &str = "fishing.bottle_gift_bps";
pub const FISHING_BOTTLE_GIFT_AMOUNT: &str = "fishing.bottle_gift_amount";
pub const FISHING_BOTTLE_MAX_PENDING: &str = "fishing.bottle_max_pending";
pub const FISHING_BOTTLE_PREVIEW_LINES: &str = "fishing.bottle_preview_lines";
pub const FISHING_BOTTLE_PREVIEW_CHARS: &str = "fishing.bottle_preview_chars";
pub const FISHING_DUEL_CASTS: &str = "fishing.duel_casts";
pub const FISHING_DUEL_ACCEPT_SECONDS: &str = "fishing.duel_accept_seconds";
pub const FISHING_DUEL_DURATION_SECONDS: &str = "fishing.duel_duration_seconds";
/// 채널에 알림을 보낼 최소 등급 (예: `rare`)
pub const FISHING_ANNOUNCE_MIN_GRADE: &str = "fishing.announce_min_grade";

/// 낚시 운영 설정 키 전체
pub const KEYS: &[&str] = &[
    FISHING_GRADE_WEIGHTS,
    FISHING_ROD_HALF_LEVEL,
    FISHING_ROD_RARE_MAX_BPS,
    FISHING_ROD_LENGTH_MAX_BPS,
    FISHING_VARIANT_BPS,
    FISHING_LENGTH_EXPONENT,
    FISHING_PRICE_SCALE_BPS,
    FISHING_WAIT_MIN_MS,
    FISHING_WAIT_MAX_MS,
    FISHING_WINDOW_MS,
    FISHING_WINDOW_MS_PER_LEVEL,
    FISHING_WINDOW_MAX_MS,
    FISHING_ROD_WAIT_CUT_MAX_MS,
    FISHING_WAIT_FLOOR_MS,
    FISHING_GRACE_MS,
    FISHING_GRADE_VALUES,
    FISHING_FIRST_CATCH_MULTIPLIER,
    FISHING_TODAYS_FISH_BONUS,
    FISHING_ENHANCE_BASE_COST,
    FISHING_ENHANCE_COST_GROWTH_BPS,
    FISHING_ENHANCE_SUCCESS_START_BPS,
    FISHING_ENHANCE_SUCCESS_STEP_BPS,
    FISHING_ENHANCE_SUCCESS_MIN_BPS,
    FISHING_ENHANCE_PITY_STEP_BPS,
    FISHING_ENHANCE_PITY_LIMIT,
    FISHING_ENHANCE_DROP_FROM_LEVEL,
    FISHING_ENHANCE_DROP_START_BPS,
    FISHING_ENHANCE_DROP_STEP_BPS,
    FISHING_ENHANCE_DROP_MAX_BPS,
    FISHING_STORAGE_CAPACITIES,
    FISHING_STORAGE_COSTS,
    FISHING_STORAGE_NAMES,
    FISHING_AQUARIUM_BASE_SLOTS,
    FISHING_AQUARIUM_SLOT_COSTS,
    FISHING_BOTTLE_COST,
    FISHING_BOTTLE_MAX_CHARS,
    FISHING_BOTTLE_CATCH_BPS,
    FISHING_BOTTLE_GIFT_BPS,
    FISHING_BOTTLE_GIFT_AMOUNT,
    FISHING_BOTTLE_MAX_PENDING,
    FISHING_BOTTLE_PREVIEW_LINES,
    FISHING_BOTTLE_PREVIEW_CHARS,
    FISHING_DUEL_CASTS,
    FISHING_DUEL_ACCEPT_SECONDS,
    FISHING_DUEL_DURATION_SECONDS,
    FISHING_ANNOUNCE_MIN_GRADE,
];

/// 낚시 운영 설정
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FishingSettings {
    pub catch: CatchRules,
    pub timing: CastTimingRules,
    pub grade_values: [i64; GRADE_COUNT],
    pub first_catch_multiplier: i64,
    pub todays_fish_bonus: i64,
    pub enhance: EnhanceRules,
    /// 보관함 레벨별 용량 (0레벨부터)
    pub storage_capacities: Vec<i64>,
    /// `storage_costs[n]`은 `n`레벨에서 `n+1`레벨로 가는 비용
    pub storage_costs: Vec<i64>,
    pub storage_names: Vec<String>,
    pub aquarium_base_slots: i64,
    pub aquarium_slot_costs: Vec<i64>,
    pub bottle: BottleRules,
    pub duel: DuelRules,
    pub announce_min_grade: Grade,
}

impl FishingSettings {
    /// 저장된 `(키, 값)`에서 낚시 설정을 읽습니다. 낚시와 상관없는 키는 무시합니다.
    ///
    /// 형식과 목록 길이가 서로 맞는지 확인합니다. 규칙의 범위는 쓸 때 각 규칙의 `is_valid`로
    /// 확인합니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        let e = Entries::new(entries);
        let settings = Self {
            catch: CatchRules {
                grade_weights: array(FISHING_GRADE_WEIGHTS, e.get(FISHING_GRADE_WEIGHTS)?)?,
                rod_half_level: e.parse(FISHING_ROD_HALF_LEVEL)?,
                rod_rare_max_bps: e.parse(FISHING_ROD_RARE_MAX_BPS)?,
                rod_length_max_bps: e.parse(FISHING_ROD_LENGTH_MAX_BPS)?,
                variant_bps: e.parse(FISHING_VARIANT_BPS)?,
                length_exponent: e.parse(FISHING_LENGTH_EXPONENT)?,
                price_scale_bps: e.parse(FISHING_PRICE_SCALE_BPS)?,
            },
            timing: CastTimingRules {
                wait_min_ms: e.parse(FISHING_WAIT_MIN_MS)?,
                wait_max_ms: e.parse(FISHING_WAIT_MAX_MS)?,
                window_ms: e.parse(FISHING_WINDOW_MS)?,
                window_ms_per_level: e.parse(FISHING_WINDOW_MS_PER_LEVEL)?,
                window_max_ms: e.parse(FISHING_WINDOW_MAX_MS)?,
                rod_half_level: e.parse(FISHING_ROD_HALF_LEVEL)?,
                rod_wait_cut_max_ms: e.parse(FISHING_ROD_WAIT_CUT_MAX_MS)?,
                wait_floor_ms: e.parse(FISHING_WAIT_FLOOR_MS)?,
                grace_ms: e.parse(FISHING_GRACE_MS)?,
            },
            grade_values: array(FISHING_GRADE_VALUES, e.get(FISHING_GRADE_VALUES)?)?,
            first_catch_multiplier: e.parse(FISHING_FIRST_CATCH_MULTIPLIER)?,
            todays_fish_bonus: e.parse(FISHING_TODAYS_FISH_BONUS)?,
            enhance: EnhanceRules {
                base_cost: e.parse(FISHING_ENHANCE_BASE_COST)?,
                cost_growth_bps: e.parse(FISHING_ENHANCE_COST_GROWTH_BPS)?,
                success_start_bps: e.parse(FISHING_ENHANCE_SUCCESS_START_BPS)?,
                success_step_bps: e.parse(FISHING_ENHANCE_SUCCESS_STEP_BPS)?,
                success_min_bps: e.parse(FISHING_ENHANCE_SUCCESS_MIN_BPS)?,
                pity_step_bps: e.parse(FISHING_ENHANCE_PITY_STEP_BPS)?,
                pity_limit: e.parse(FISHING_ENHANCE_PITY_LIMIT)?,
                drop_from_level: e.parse(FISHING_ENHANCE_DROP_FROM_LEVEL)?,
                drop_start_bps: e.parse(FISHING_ENHANCE_DROP_START_BPS)?,
                drop_step_bps: e.parse(FISHING_ENHANCE_DROP_STEP_BPS)?,
                drop_max_bps: e.parse(FISHING_ENHANCE_DROP_MAX_BPS)?,
            },
            storage_capacities: list(
                FISHING_STORAGE_CAPACITIES,
                e.get(FISHING_STORAGE_CAPACITIES)?,
            )?,
            storage_costs: list(FISHING_STORAGE_COSTS, e.get(FISHING_STORAGE_COSTS)?)?,
            storage_names: names(FISHING_STORAGE_NAMES, e.get(FISHING_STORAGE_NAMES)?)?,
            aquarium_base_slots: e.parse(FISHING_AQUARIUM_BASE_SLOTS)?,
            aquarium_slot_costs: list(
                FISHING_AQUARIUM_SLOT_COSTS,
                e.get(FISHING_AQUARIUM_SLOT_COSTS)?,
            )?,
            bottle: BottleRules {
                cost: e.parse(FISHING_BOTTLE_COST)?,
                max_chars: e.parse(FISHING_BOTTLE_MAX_CHARS)?,
                catch_bps: e.parse(FISHING_BOTTLE_CATCH_BPS)?,
                gift_bps: e.parse(FISHING_BOTTLE_GIFT_BPS)?,
                gift_amount: e.parse(FISHING_BOTTLE_GIFT_AMOUNT)?,
                max_pending: e.parse(FISHING_BOTTLE_MAX_PENDING)?,
                preview_lines: e.parse(FISHING_BOTTLE_PREVIEW_LINES)?,
                preview_chars: e.parse(FISHING_BOTTLE_PREVIEW_CHARS)?,
            },
            duel: DuelRules {
                casts: e.parse(FISHING_DUEL_CASTS)?,
                accept_seconds: e.parse(FISHING_DUEL_ACCEPT_SECONDS)?,
                duration_seconds: e.parse(FISHING_DUEL_DURATION_SECONDS)?,
            },
            announce_min_grade: Grade::from_key(e.get(FISHING_ANNOUNCE_MIN_GRADE)?).ok_or(
                SettingsError::Invalid {
                    key: FISHING_ANNOUNCE_MIN_GRADE,
                },
            )?,
        };
        settings.validate()?;
        Ok(settings)
    }

    /// 보관함 레벨의 용량과 이름을 구합니다. 마지막 레벨을 넘으면 마지막 값을 씁니다.
    pub fn storage(&self, level: u32) -> (i64, &str) {
        let index = usize::try_from(level)
            .unwrap_or(usize::MAX)
            .min(self.storage_capacities.len() - 1);
        (
            self.storage_capacities[index],
            self.storage_names[index].as_str(),
        )
    }

    /// 수족관 확장 레벨의 칸 수를 구합니다.
    pub fn aquarium_slots(&self, level: u32) -> i64 {
        self.aquarium_base_slots.saturating_add(i64::from(level))
    }

    fn validate(&self) -> Result<(), SettingsError> {
        let capacities = &self.storage_capacities;
        if capacities.is_empty()
            || capacities.iter().any(|c| *c < 1)
            || capacities.windows(2).any(|w| w[0] >= w[1])
        {
            return Err(SettingsError::Invalid {
                key: FISHING_STORAGE_CAPACITIES,
            });
        }
        if self.storage_costs.len() + 1 != capacities.len()
            || self.storage_costs.iter().any(|c| *c < 1)
        {
            return Err(SettingsError::Invalid {
                key: FISHING_STORAGE_COSTS,
            });
        }
        if self.storage_names.len() != capacities.len() {
            return Err(SettingsError::Invalid {
                key: FISHING_STORAGE_NAMES,
            });
        }
        if self.aquarium_base_slots < 0 {
            return Err(SettingsError::Invalid {
                key: FISHING_AQUARIUM_BASE_SLOTS,
            });
        }
        if self.aquarium_slot_costs.iter().any(|c| *c < 1) {
            return Err(SettingsError::Invalid {
                key: FISHING_AQUARIUM_SLOT_COSTS,
            });
        }
        Ok(())
    }
}

fn list<T: FromStr>(key: &'static str, value: &str) -> Result<Vec<T>, SettingsError> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    value
        .split(',')
        .map(|item| parse(key, item.trim()))
        .collect()
}

fn array<T: FromStr, const N: usize>(
    key: &'static str,
    value: &str,
) -> Result<[T; N], SettingsError> {
    list(key, value)?
        .try_into()
        .map_err(|_| SettingsError::Invalid { key })
}

fn names(key: &'static str, value: &str) -> Result<Vec<String>, SettingsError> {
    value
        .split(',')
        .map(|name| {
            let name = name.trim();
            if name.is_empty() {
                Err(SettingsError::Invalid { key })
            } else {
                Ok(name.to_owned())
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{SETTINGS, with};

    #[test]
    fn missing_key_is_an_error() {
        let entries = SETTINGS
            .iter()
            .copied()
            .filter(|(k, _)| *k != FISHING_BOTTLE_COST);
        assert_eq!(
            FishingSettings::from_entries(entries),
            Err(SettingsError::Missing {
                key: FISHING_BOTTLE_COST
            })
        );
    }

    #[test]
    fn overrides_scalars_and_lists() {
        let settings = FishingSettings::from_entries(with(&[
            (FISHING_GRADE_WEIGHTS, "1, 2, 3, 4, 5, 6"),
            (FISHING_WINDOW_MS, "1500"),
            (FISHING_PRICE_SCALE_BPS, "500"),
            (FISHING_STORAGE_CAPACITIES, "10,20"),
            (FISHING_STORAGE_COSTS, "100"),
            (FISHING_STORAGE_NAMES, "통, 큰 통"),
            (FISHING_ANNOUNCE_MIN_GRADE, "epic"),
            (FISHING_BOTTLE_MAX_CHARS, "200"),
        ]))
        .unwrap();
        assert_eq!(settings.catch.grade_weights, [1, 2, 3, 4, 5, 6]);
        assert_eq!(settings.timing.window_ms, 1_500);
        assert_eq!(settings.catch.price_scale_bps, 500);
        assert_eq!(settings.storage(0), (10, "통"));
        assert_eq!(settings.storage(9), (20, "큰 통"));
        assert_eq!(settings.announce_min_grade, Grade::Epic);
        assert_eq!(settings.bottle.max_chars, 200);
    }

    #[test]
    fn rejects_mismatched_storage_lists() {
        assert_eq!(
            FishingSettings::from_entries(with(&[(FISHING_STORAGE_COSTS, "1,2")])),
            Err(SettingsError::Invalid {
                key: FISHING_STORAGE_COSTS
            })
        );
        assert_eq!(
            FishingSettings::from_entries(with(&[(FISHING_STORAGE_NAMES, "a,b")])),
            Err(SettingsError::Invalid {
                key: FISHING_STORAGE_NAMES
            })
        );
        assert_eq!(
            FishingSettings::from_entries(with(&[
                (FISHING_STORAGE_CAPACITIES, "50,50"),
                (FISHING_STORAGE_COSTS, "1"),
                (FISHING_STORAGE_NAMES, "a,b"),
            ])),
            Err(SettingsError::Invalid {
                key: FISHING_STORAGE_CAPACITIES
            })
        );
    }

    #[test]
    fn rejects_malformed_values() {
        let cases = [
            (FISHING_GRADE_WEIGHTS, "1,2,3"),
            (FISHING_WINDOW_MS, "x"),
            (FISHING_ANNOUNCE_MIN_GRADE, "legend"),
            (FISHING_STORAGE_NAMES, "a,,b,c"),
            (FISHING_AQUARIUM_SLOT_COSTS, "0"),
        ];
        for (key, value) in cases {
            assert_eq!(
                FishingSettings::from_entries(with(&[(key, value)])),
                Err(SettingsError::Invalid { key }),
                "{key} = {value:?}"
            );
        }
    }

    #[test]
    fn aquarium_slots_grow_with_level() {
        let settings = FishingSettings::from_entries(SETTINGS.iter().copied()).unwrap();
        assert_eq!(settings.aquarium_slots(0), 3);
        assert_eq!(settings.aquarium_slots(2), 5);
    }
}
