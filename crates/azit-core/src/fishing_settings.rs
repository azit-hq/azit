use std::str::FromStr;

use crate::fishing::{
    CastTimingRules, CatchRules, DEFAULT_CAST_TIMING, DEFAULT_CATCH_RULES, DEFAULT_GRADE_VALUES,
    GRADE_COUNT, Grade,
};
use crate::fishing_economy::{
    DEFAULT_ENHANCE_RULES, EnhanceRules, SaleTier, default_sale_tiers, tiers_are_valid,
};
use crate::fishing_social::{BottleRules, DEFAULT_BOTTLE_RULES, DEFAULT_DUEL_RULES, DuelRules};
use crate::settings::{SettingsError, fold_entries, parse};

/// 등급별 기본 가중치 (쉼표로 구분, 일반부터 신화까지)
pub const FISHING_GRADE_WEIGHTS: &str = "fishing.grade_weights";
/// 낚싯대 레벨 1당 희귀 이상 가중치에 더하는 비율 (bps)
pub const FISHING_ROD_RARE_BONUS_BPS: &str = "fishing.rod_rare_bonus_bps";
/// 원본이 잡혔을 때 변종으로 바뀔 확률 (bps)
pub const FISHING_VARIANT_BPS: &str = "fishing.variant_bps";
pub const FISHING_LENGTH_EXPONENT: &str = "fishing.length_exponent";
/// 모든 물고기 가치에 곱하는 배율 (bps, 10000 = 1배)
pub const FISHING_PRICE_SCALE_BPS: &str = "fishing.price_scale_bps";
pub const FISHING_WAIT_MIN_MS: &str = "fishing.wait_min_ms";
pub const FISHING_WAIT_MAX_MS: &str = "fishing.wait_max_ms";
pub const FISHING_WINDOW_MS: &str = "fishing.window_ms";
pub const FISHING_WINDOW_MS_PER_LEVEL: &str = "fishing.window_ms_per_level";
/// 입질 화면이 늦게 바뀌는 것을 감안해 판을 더 살려 두는 시간 (밀리초)
pub const FISHING_GRACE_MS: &str = "fishing.grace_ms";
/// 등급별 평균 가치 (쉼표로 구분)
pub const FISHING_GRADE_VALUES: &str = "fishing.grade_values";
/// 첫 발견 보너스 = 등급 평균 가치 × 이 값
pub const FISHING_FIRST_CATCH_MULTIPLIER: &str = "fishing.first_catch_multiplier";
pub const FISHING_TODAYS_FISH_BONUS: &str = "fishing.todays_fish_bonus";
/// 하루 판매 체감 구간 경계 (쉼표로 구분, 오름차순)
pub const FISHING_SALE_TIER_LIMITS: &str = "fishing.sale_tier_limits";
/// 하루 판매 체감 구간 배수 (bps, 경계 수 + 1개)
pub const FISHING_SALE_TIER_BPS: &str = "fishing.sale_tier_bps";
pub const FISHING_ENHANCE_BASE_COST: &str = "fishing.enhance_base_cost";
pub const FISHING_ENHANCE_COST_GROWTH_BPS: &str = "fishing.enhance_cost_growth_bps";
pub const FISHING_ENHANCE_SUCCESS_START_BPS: &str = "fishing.enhance_success_start_bps";
pub const FISHING_ENHANCE_SUCCESS_STEP_BPS: &str = "fishing.enhance_success_step_bps";
pub const FISHING_ENHANCE_SUCCESS_MIN_BPS: &str = "fishing.enhance_success_min_bps";
pub const FISHING_ENHANCE_DROP_FROM_LEVEL: &str = "fishing.enhance_drop_from_level";
pub const FISHING_ENHANCE_MAX_LEVEL: &str = "fishing.enhance_max_level";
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
pub const FISHING_DUEL_CASTS: &str = "fishing.duel_casts";
pub const FISHING_DUEL_ACCEPT_SECONDS: &str = "fishing.duel_accept_seconds";
pub const FISHING_DUEL_DURATION_SECONDS: &str = "fishing.duel_duration_seconds";
/// 채널에 알림을 보낼 최소 등급 (예: `rare`)
pub const FISHING_ANNOUNCE_MIN_GRADE: &str = "fishing.announce_min_grade";

pub const DEFAULT_FIRST_CATCH_MULTIPLIER: i64 = 5;
pub const DEFAULT_TODAYS_FISH_BONUS: i64 = 100;
pub const DEFAULT_STORAGE_CAPACITIES: [i64; 4] = [50, 80, 120, 200];
pub const DEFAULT_STORAGE_COSTS: [i64; 3] = [300, 800, 2_000];
pub const DEFAULT_STORAGE_NAMES: [&str; 4] = ["양동이", "아이스박스", "수조", "대형 수조"];
pub const DEFAULT_AQUARIUM_BASE_SLOTS: i64 = 3;
pub const DEFAULT_AQUARIUM_SLOT_COSTS: [i64; 5] = [500, 1_000, 2_000, 4_000, 8_000];
pub const DEFAULT_ANNOUNCE_MIN_GRADE: Grade = Grade::Rare;

/// 낚시 운영 설정
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FishingSettings {
    pub catch: CatchRules,
    pub timing: CastTimingRules,
    pub grade_values: [i64; GRADE_COUNT],
    pub first_catch_multiplier: i64,
    pub todays_fish_bonus: i64,
    pub sale_tiers: Vec<SaleTier>,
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

impl Default for FishingSettings {
    fn default() -> Self {
        Self {
            catch: DEFAULT_CATCH_RULES,
            timing: DEFAULT_CAST_TIMING,
            grade_values: DEFAULT_GRADE_VALUES,
            first_catch_multiplier: DEFAULT_FIRST_CATCH_MULTIPLIER,
            todays_fish_bonus: DEFAULT_TODAYS_FISH_BONUS,
            sale_tiers: default_sale_tiers(),
            enhance: DEFAULT_ENHANCE_RULES,
            storage_capacities: DEFAULT_STORAGE_CAPACITIES.to_vec(),
            storage_costs: DEFAULT_STORAGE_COSTS.to_vec(),
            storage_names: DEFAULT_STORAGE_NAMES.map(str::to_owned).to_vec(),
            aquarium_base_slots: DEFAULT_AQUARIUM_BASE_SLOTS,
            aquarium_slot_costs: DEFAULT_AQUARIUM_SLOT_COSTS.to_vec(),
            bottle: DEFAULT_BOTTLE_RULES,
            duel: DEFAULT_DUEL_RULES,
            announce_min_grade: DEFAULT_ANNOUNCE_MIN_GRADE,
        }
    }
}

impl FishingSettings {
    /// 저장된 `(키, 값)`으로 기본값을 덮어씁니다. 낚시와 상관없는 키는 무시합니다.
    ///
    /// 형식과 목록 길이가 서로 맞는지 확인합니다. 규칙의 범위는 쓸 때 각 규칙의 `is_valid`로
    /// 확인합니다.
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, SettingsError> {
        let mut limits = None;
        let mut bps = None;
        let mut settings = fold_entries(Self::default(), entries, |s, key, value| match key {
            FISHING_SALE_TIER_LIMITS => {
                limits = Some(list::<i64>(FISHING_SALE_TIER_LIMITS, value)?);
                Ok(())
            }
            FISHING_SALE_TIER_BPS => {
                bps = Some(list::<u32>(FISHING_SALE_TIER_BPS, value)?);
                Ok(())
            }
            _ => s.apply(key, value),
        })?;
        if limits.is_some() || bps.is_some() {
            settings.sale_tiers = sale_tiers(&settings.sale_tiers, limits, bps)?;
        }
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

    fn apply(&mut self, key: &str, value: &str) -> Result<(), SettingsError> {
        let catch = &mut self.catch;
        let timing = &mut self.timing;
        let enhance = &mut self.enhance;
        let bottle = &mut self.bottle;
        let duel = &mut self.duel;
        match key {
            FISHING_GRADE_WEIGHTS => catch.grade_weights = array(FISHING_GRADE_WEIGHTS, value)?,
            FISHING_ROD_RARE_BONUS_BPS => {
                catch.rod_rare_bonus_bps = parse(FISHING_ROD_RARE_BONUS_BPS, value)?;
            }
            FISHING_VARIANT_BPS => catch.variant_bps = parse(FISHING_VARIANT_BPS, value)?,
            FISHING_LENGTH_EXPONENT => {
                catch.length_exponent = parse(FISHING_LENGTH_EXPONENT, value)?;
            }
            FISHING_PRICE_SCALE_BPS => {
                catch.price_scale_bps = parse(FISHING_PRICE_SCALE_BPS, value)?;
            }
            FISHING_WAIT_MIN_MS => timing.wait_min_ms = parse(FISHING_WAIT_MIN_MS, value)?,
            FISHING_WAIT_MAX_MS => timing.wait_max_ms = parse(FISHING_WAIT_MAX_MS, value)?,
            FISHING_WINDOW_MS => timing.window_ms = parse(FISHING_WINDOW_MS, value)?,
            FISHING_WINDOW_MS_PER_LEVEL => {
                timing.window_ms_per_level = parse(FISHING_WINDOW_MS_PER_LEVEL, value)?;
            }
            FISHING_GRACE_MS => timing.grace_ms = parse(FISHING_GRACE_MS, value)?,
            FISHING_GRADE_VALUES => self.grade_values = array(FISHING_GRADE_VALUES, value)?,
            FISHING_FIRST_CATCH_MULTIPLIER => {
                self.first_catch_multiplier = parse(FISHING_FIRST_CATCH_MULTIPLIER, value)?;
            }
            FISHING_TODAYS_FISH_BONUS => {
                self.todays_fish_bonus = parse(FISHING_TODAYS_FISH_BONUS, value)?;
            }
            FISHING_ENHANCE_BASE_COST => {
                enhance.base_cost = parse(FISHING_ENHANCE_BASE_COST, value)?;
            }
            FISHING_ENHANCE_COST_GROWTH_BPS => {
                enhance.cost_growth_bps = parse(FISHING_ENHANCE_COST_GROWTH_BPS, value)?;
            }
            FISHING_ENHANCE_SUCCESS_START_BPS => {
                enhance.success_start_bps = parse(FISHING_ENHANCE_SUCCESS_START_BPS, value)?;
            }
            FISHING_ENHANCE_SUCCESS_STEP_BPS => {
                enhance.success_step_bps = parse(FISHING_ENHANCE_SUCCESS_STEP_BPS, value)?;
            }
            FISHING_ENHANCE_SUCCESS_MIN_BPS => {
                enhance.success_min_bps = parse(FISHING_ENHANCE_SUCCESS_MIN_BPS, value)?;
            }
            FISHING_ENHANCE_DROP_FROM_LEVEL => {
                enhance.drop_from_level = parse(FISHING_ENHANCE_DROP_FROM_LEVEL, value)?;
            }
            FISHING_ENHANCE_MAX_LEVEL => {
                enhance.max_level = parse(FISHING_ENHANCE_MAX_LEVEL, value)?;
            }
            FISHING_STORAGE_CAPACITIES => {
                self.storage_capacities = list(FISHING_STORAGE_CAPACITIES, value)?;
            }
            FISHING_STORAGE_COSTS => self.storage_costs = list(FISHING_STORAGE_COSTS, value)?,
            FISHING_STORAGE_NAMES => self.storage_names = names(FISHING_STORAGE_NAMES, value)?,
            FISHING_AQUARIUM_BASE_SLOTS => {
                self.aquarium_base_slots = parse(FISHING_AQUARIUM_BASE_SLOTS, value)?;
            }
            FISHING_AQUARIUM_SLOT_COSTS => {
                self.aquarium_slot_costs = list(FISHING_AQUARIUM_SLOT_COSTS, value)?;
            }
            FISHING_BOTTLE_COST => bottle.cost = parse(FISHING_BOTTLE_COST, value)?,
            FISHING_BOTTLE_MAX_CHARS => bottle.max_chars = parse(FISHING_BOTTLE_MAX_CHARS, value)?,
            FISHING_BOTTLE_CATCH_BPS => bottle.catch_bps = parse(FISHING_BOTTLE_CATCH_BPS, value)?,
            FISHING_BOTTLE_GIFT_BPS => bottle.gift_bps = parse(FISHING_BOTTLE_GIFT_BPS, value)?,
            FISHING_BOTTLE_GIFT_AMOUNT => {
                bottle.gift_amount = parse(FISHING_BOTTLE_GIFT_AMOUNT, value)?;
            }
            FISHING_DUEL_CASTS => duel.casts = parse(FISHING_DUEL_CASTS, value)?,
            FISHING_DUEL_ACCEPT_SECONDS => {
                duel.accept_seconds = parse(FISHING_DUEL_ACCEPT_SECONDS, value)?;
            }
            FISHING_DUEL_DURATION_SECONDS => {
                duel.duration_seconds = parse(FISHING_DUEL_DURATION_SECONDS, value)?;
            }
            FISHING_ANNOUNCE_MIN_GRADE => {
                self.announce_min_grade = Grade::from_key(value).ok_or(SettingsError::Invalid {
                    key: FISHING_ANNOUNCE_MIN_GRADE,
                })?;
            }
            _ => {}
        }
        Ok(())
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

fn sale_tiers(
    current: &[SaleTier],
    limits: Option<Vec<i64>>,
    bps: Option<Vec<u32>>,
) -> Result<Vec<SaleTier>, SettingsError> {
    let limits = limits.unwrap_or_else(|| current.iter().filter_map(|t| t.up_to).collect());
    let bps = bps.unwrap_or_else(|| current.iter().map(|t| t.bps).collect());
    if bps.len() != limits.len() + 1 {
        return Err(SettingsError::Invalid {
            key: FISHING_SALE_TIER_BPS,
        });
    }
    let tiers: Vec<SaleTier> = bps
        .into_iter()
        .enumerate()
        .map(|(i, bps)| SaleTier {
            up_to: limits.get(i).copied(),
            bps,
        })
        .collect();
    if !tiers_are_valid(&tiers) {
        return Err(SettingsError::Invalid {
            key: FISHING_SALE_TIER_LIMITS,
        });
    }
    Ok(tiers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_entries_use_defaults() {
        assert_eq!(
            FishingSettings::from_entries([]),
            Ok(FishingSettings::default())
        );
    }

    #[test]
    fn overrides_scalars_and_lists() {
        let settings = FishingSettings::from_entries([
            (FISHING_GRADE_WEIGHTS, "1, 2, 3, 4, 5, 6"),
            (FISHING_WINDOW_MS, "1500"),
            (FISHING_PRICE_SCALE_BPS, "500"),
            (FISHING_STORAGE_CAPACITIES, "10,20"),
            (FISHING_STORAGE_COSTS, "100"),
            (FISHING_STORAGE_NAMES, "통, 큰 통"),
            (FISHING_ANNOUNCE_MIN_GRADE, "epic"),
            (FISHING_BOTTLE_MAX_CHARS, "200"),
        ])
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
    fn sale_tiers_combine_limits_and_rates() {
        let settings = FishingSettings::from_entries([
            (FISHING_SALE_TIER_LIMITS, "100"),
            (FISHING_SALE_TIER_BPS, "10000,1000"),
        ])
        .unwrap();
        assert_eq!(
            settings.sale_tiers,
            vec![
                SaleTier {
                    up_to: Some(100),
                    bps: 10_000
                },
                SaleTier {
                    up_to: None,
                    bps: 1_000
                },
            ]
        );
        assert_eq!(
            FishingSettings::from_entries([(FISHING_SALE_TIER_BPS, "10000")]),
            Err(SettingsError::Invalid {
                key: FISHING_SALE_TIER_BPS
            })
        );
        assert_eq!(
            FishingSettings::from_entries([
                (FISHING_SALE_TIER_LIMITS, "800,400"),
                (FISHING_SALE_TIER_BPS, "1,1,1"),
            ]),
            Err(SettingsError::Invalid {
                key: FISHING_SALE_TIER_LIMITS
            })
        );
    }

    #[test]
    fn rejects_mismatched_storage_lists() {
        assert_eq!(
            FishingSettings::from_entries([(FISHING_STORAGE_COSTS, "1,2")]),
            Err(SettingsError::Invalid {
                key: FISHING_STORAGE_COSTS
            })
        );
        assert_eq!(
            FishingSettings::from_entries([(FISHING_STORAGE_NAMES, "a,b")]),
            Err(SettingsError::Invalid {
                key: FISHING_STORAGE_NAMES
            })
        );
        assert_eq!(
            FishingSettings::from_entries([
                (FISHING_STORAGE_CAPACITIES, "50,50"),
                (FISHING_STORAGE_COSTS, "1"),
                (FISHING_STORAGE_NAMES, "a,b"),
            ]),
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
                FishingSettings::from_entries([(key, value)]),
                Err(SettingsError::Invalid { key }),
                "{key} = {value:?}"
            );
        }
    }

    #[test]
    fn aquarium_slots_grow_with_level() {
        let settings = FishingSettings::default();
        assert_eq!(settings.aquarium_slots(0), 3);
        assert_eq!(settings.aquarium_slots(2), 5);
    }
}
