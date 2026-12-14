use chrono::FixedOffset;

use crate::checkin::CheckinReward;
use crate::coinflip::CoinflipRules;
use crate::fishing::{CastTimingRules, CatchRules, GRADE_COUNT};
use crate::fishing_economy::{EnhanceRules, SaleTier};
use crate::fishing_social::{BottleRules, DuelRules};
use crate::game::BetLimits;
use crate::wallet::TransferLimits;

/// 테스트용 운영 설정 전체. 운영 기본값(`defaults.toml`)이 바뀌어도 테스트가 깨지지 않도록 따로 둡니다.
pub const SETTINGS: &[(&str, &str)] = &[
    ("checkin.reward_min", "1"),
    ("checkin.reward_max", "8"),
    ("checkin.reward_multiple", "20"),
    ("checkin.bonus", "1000"),
    ("checkin.bonus_bps", "100"),
    ("checkin.day_offset", "+09:00"),
    ("coinflip.bet_min", "1"),
    ("coinflip.bet_max", "9223372036854775807"),
    ("coinflip.win_bonus_bps", "5000"),
    ("coinflip.loss_divisor_min", "1"),
    ("coinflip.loss_divisor_max", "10"),
    ("currency.name", "쌀"),
    ("currency.unit", "톨"),
    ("transfer.min", "1"),
    ("transfer.max", "9223372036854775807"),
    ("ledger.default_limit", "20"),
    ("ledger.max_limit", "100"),
    ("idempotency.retention_hours", "24"),
    ("admin.user_ids", ""),
    ("fishing.grade_weights", "62825,30000,5000,2000,100,25"),
    ("fishing.rod_rare_bonus_bps", "500"),
    ("fishing.variant_bps", "100"),
    ("fishing.length_exponent", "2"),
    ("fishing.price_scale_bps", "10000"),
    ("fishing.wait_min_ms", "3000"),
    ("fishing.wait_max_ms", "10000"),
    ("fishing.window_ms", "2000"),
    ("fishing.window_ms_per_level", "100"),
    ("fishing.grace_ms", "5000"),
    ("fishing.grade_values", "5,12,40,120,1500,5000"),
    ("fishing.first_catch_multiplier", "5"),
    ("fishing.todays_fish_bonus", "100"),
    ("fishing.sale_tier_limits", "400,800"),
    ("fishing.sale_tier_bps", "10000,5000,2000"),
    ("fishing.enhance_base_cost", "200"),
    ("fishing.enhance_cost_growth_bps", "16000"),
    ("fishing.enhance_success_start_bps", "9000"),
    ("fishing.enhance_success_step_bps", "1000"),
    ("fishing.enhance_success_min_bps", "3000"),
    ("fishing.enhance_drop_from_level", "5"),
    ("fishing.enhance_max_level", "30"),
    ("fishing.storage_capacities", "50,80,120,200"),
    ("fishing.storage_costs", "300,800,2000"),
    ("fishing.storage_names", "양동이,아이스박스,수조,대형 수조"),
    ("fishing.aquarium_base_slots", "3"),
    ("fishing.aquarium_slot_costs", "500,1000,2000,4000,8000"),
    ("fishing.bottle_cost", "10"),
    ("fishing.bottle_max_chars", "300"),
    ("fishing.bottle_catch_bps", "300"),
    ("fishing.bottle_gift_bps", "1000"),
    ("fishing.bottle_gift_amount", "50"),
    ("fishing.duel_casts", "3"),
    ("fishing.duel_accept_seconds", "300"),
    ("fishing.duel_duration_seconds", "1800"),
    ("fishing.announce_min_grade", "rare"),
];

pub const CHECKIN_REWARD: CheckinReward = CheckinReward {
    min: 1,
    max: 8,
    multiple: 20,
    bonus: 1_000,
    bonus_bps: 100,
};

pub const DAY_OFFSET: FixedOffset =
    FixedOffset::east_opt(9 * 3600).expect("KST offset is always valid");

pub const COINFLIP_RULES: CoinflipRules = CoinflipRules {
    limits: BetLimits {
        min: 1,
        max: i64::MAX,
    },
    win_bonus_bps: 5_000,
    loss_divisor_min: 1,
    loss_divisor_max: 10,
};

pub const TRANSFER_LIMITS: TransferLimits = TransferLimits {
    min: 1,
    max: i64::MAX,
};

pub const CATCH_RULES: CatchRules = CatchRules {
    grade_weights: [62_825, 30_000, 5_000, 2_000, 100, 25],
    rod_rare_bonus_bps: 500,
    variant_bps: 100,
    length_exponent: 2,
    price_scale_bps: 10_000,
};

pub const CAST_TIMING: CastTimingRules = CastTimingRules {
    wait_min_ms: 3_000,
    wait_max_ms: 10_000,
    window_ms: 2_000,
    window_ms_per_level: 100,
    grace_ms: 5_000,
};

pub const GRADE_VALUES: [i64; GRADE_COUNT] = [5, 12, 40, 120, 1_500, 5_000];

pub const ENHANCE_RULES: EnhanceRules = EnhanceRules {
    base_cost: 200,
    cost_growth_bps: 16_000,
    success_start_bps: 9_000,
    success_step_bps: 1_000,
    success_min_bps: 3_000,
    drop_from_level: 5,
    max_level: 30,
};

pub const BOTTLE_RULES: BottleRules = BottleRules {
    cost: 10,
    max_chars: 300,
    catch_bps: 300,
    gift_bps: 1_000,
    gift_amount: 50,
};

pub const DUEL_RULES: DuelRules = DuelRules {
    casts: 3,
    accept_seconds: 300,
    duration_seconds: 1_800,
};

/// 하루 판매 체감: 0~400 1배, 400~800 0.5배, 800 초과 0.2배
pub fn sale_tiers() -> Vec<SaleTier> {
    vec![
        SaleTier {
            up_to: Some(400),
            bps: 10_000,
        },
        SaleTier {
            up_to: Some(800),
            bps: 5_000,
        },
        SaleTier {
            up_to: None,
            bps: 2_000,
        },
    ]
}

/// [`SETTINGS`] 뒤에 `overrides`를 이어 붙입니다. 같은 키는 뒤의 값이 이깁니다.
pub fn with<'a>(
    overrides: &'a [(&'a str, &'a str)],
) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
    SETTINGS.iter().chain(overrides).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fishing_settings::FishingSettings;
    use crate::settings::{CheckinSettings, CoinflipSettings, TransferSettings, known_keys};

    #[test]
    fn settings_cover_every_known_key_once() {
        let mut fixture: Vec<&str> = SETTINGS.iter().map(|(key, _)| *key).collect();
        let mut known: Vec<&str> = known_keys().collect();
        fixture.sort_unstable();
        known.sort_unstable();
        assert_eq!(fixture, known);
    }

    #[test]
    fn typed_fixtures_match_entries() {
        let checkin = CheckinSettings::from_entries(SETTINGS.iter().copied()).unwrap();
        assert_eq!(checkin.reward, CHECKIN_REWARD);
        assert_eq!(checkin.day_offset, DAY_OFFSET);
        let coinflip = CoinflipSettings::from_entries(SETTINGS.iter().copied()).unwrap();
        assert_eq!(coinflip.rules, COINFLIP_RULES);
        let transfer = TransferSettings::from_entries(SETTINGS.iter().copied()).unwrap();
        assert_eq!(transfer.limits, TRANSFER_LIMITS);

        let fishing = FishingSettings::from_entries(SETTINGS.iter().copied()).unwrap();
        assert_eq!(fishing.catch, CATCH_RULES);
        assert_eq!(fishing.timing, CAST_TIMING);
        assert_eq!(fishing.grade_values, GRADE_VALUES);
        assert_eq!(fishing.enhance, ENHANCE_RULES);
        assert_eq!(fishing.sale_tiers, sale_tiers());
        assert_eq!(fishing.bottle, BOTTLE_RULES);
        assert_eq!(fishing.duel, DUEL_RULES);
    }
}
