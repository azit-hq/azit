use crate::fishing::FishingRng;
use crate::game::BPS_SCALE;
use crate::ledger::{LedgerEntry, LedgerReason};
use crate::user::UserId;

/// 판매 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sale {
    /// 실제 지급액
    pub payout: i64,
    /// 지급 항목. 지급액이 0이면 없습니다.
    pub entry: Option<LedgerEntry>,
}

/// 쌀을 내고 사는 업그레이드의 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Purchase {
    pub cost: i64,
    pub entry: LedgerEntry,
}

/// 낚싯대 강화 규칙
///
/// `n`단계에서 `n+1`단계로 가는 비용은 `base_cost × growth^n`, 성공률은
/// `start - step × n`(최저 `min`)입니다. 실패할 때마다 다음 성공률에 `pity_step`이 더해지고,
/// `pity_limit`번 연속 실패하면 다음 강화는 반드시 성공합니다.
/// `drop_from_level` 이상에서 실패하면 확률로 1단계 내려갑니다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnhanceRules {
    pub base_cost: i64,
    /// 단계마다 비용에 곱하는 비율 (bps)
    pub cost_growth_bps: u32,
    pub success_start_bps: u32,
    pub success_step_bps: u32,
    pub success_min_bps: u32,
    pub pity_step_bps: u32,
    pub pity_limit: u32,
    pub drop_from_level: u32,
    /// `drop_from_level`에서 실패했을 때 내려갈 확률 (bps)
    pub drop_start_bps: u32,
    /// 단계마다 늘어나는 하락 확률 (bps)
    pub drop_step_bps: u32,
    pub drop_max_bps: u32,
}

impl EnhanceRules {
    pub fn is_valid(&self) -> bool {
        self.base_cost > 0
            && i64::from(self.cost_growth_bps) >= BPS_SCALE
            && i64::from(self.success_start_bps) <= BPS_SCALE
            && self.success_min_bps <= self.success_start_bps
            && self.pity_limit > 0
            && self.drop_start_bps <= self.drop_max_bps
            && i64::from(self.drop_max_bps) <= BPS_SCALE
    }
}

/// 낚싯대 강화 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enhancement {
    pub from_level: u32,
    pub to_level: u32,
    pub success: bool,
    /// 천장으로 확정 성공했는지
    pub pity: bool,
    /// 이번 강화 뒤의 연속 실패 횟수
    pub fail_streak: u32,
    pub cost: i64,
    pub entry: LedgerEntry,
}

/// 판매가 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaleError {
    /// 가치가 음수인 경우
    NegativeValue,
    /// 지급 후 잔액이 최대 한도를 넘어가는 경우
    BalanceOverflow,
}

/// 구매가 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurchaseError {
    /// 더 살 수 있는 단계가 없는 경우
    MaxLevel,
    /// 비용이 잘못된 경우 (0 이하)
    InvalidCost,
    InsufficientFunds,
}

/// 강화가 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnhanceError {
    InvalidRules,
    /// 다음 비용이 `i64`를 넘어 더 강화할 수 없는 경우
    MaxLevel,
    InsufficientFunds,
}

/// 물고기를 팔고 지급 항목을 만듭니다.
///
/// # Arguments
/// - `value`: 이번에 파는 물고기의 가치 합계
pub fn sell(user_id: UserId, value: i64, balance: i64) -> Result<Sale, SaleError> {
    if value < 0 {
        return Err(SaleError::NegativeValue);
    }
    let entry = if value == 0 {
        None
    } else {
        Some(LedgerEntry {
            user_id,
            amount: value,
            balance_after: balance
                .checked_add(value)
                .ok_or(SaleError::BalanceOverflow)?,
            reason: LedgerReason::FishSale,
        })
    };
    Ok(Sale {
        payout: value,
        entry,
    })
}

/// 단계별 비용 목록에서 다음 단계 비용을 냅니다.
///
/// # Arguments
/// - `level`: 지금 단계 (0부터)
/// - `costs`: `costs[n]`은 `n`단계에서 `n+1`단계로 가는 비용
/// - `reason`: 거래 내역에 남길 이유
pub fn buy_next_level(
    user_id: UserId,
    level: u32,
    costs: &[i64],
    balance: i64,
    reason: LedgerReason,
) -> Result<Purchase, PurchaseError> {
    let cost = usize::try_from(level)
        .ok()
        .and_then(|i| costs.get(i))
        .copied()
        .ok_or(PurchaseError::MaxLevel)?;
    spend(user_id, cost, balance, reason)
}

/// 정해진 비용을 차감하는 항목을 만듭니다.
pub fn spend(
    user_id: UserId,
    cost: i64,
    balance: i64,
    reason: LedgerReason,
) -> Result<Purchase, PurchaseError> {
    if cost <= 0 {
        return Err(PurchaseError::InvalidCost);
    }
    if balance < cost {
        return Err(PurchaseError::InsufficientFunds);
    }
    Ok(Purchase {
        cost,
        entry: LedgerEntry {
            user_id,
            amount: -cost,
            balance_after: balance - cost,
            reason,
        },
    })
}

/// `level`에서 다음 단계로 강화하는 비용을 구합니다. (단계마다 소수점 아래를 버립니다)
pub fn enhance_cost(level: u32, rules: &EnhanceRules) -> Option<i64> {
    let mut cost = i128::from(rules.base_cost);
    for _ in 0..level {
        cost = cost * i128::from(rules.cost_growth_bps) / i128::from(BPS_SCALE);
        i64::try_from(cost).ok()?;
    }
    i64::try_from(cost).ok()
}

/// `level`에서 다음 단계로 강화할 때의 성공률(bps)을 구합니다.
///
/// # Arguments
/// - `fail_streak`: 지금까지의 연속 실패 횟수
pub fn enhance_success_bps(level: u32, fail_streak: u32, rules: &EnhanceRules) -> u32 {
    if fail_streak >= rules.pity_limit {
        return BPS_SCALE_U32;
    }
    let drop = rules.success_step_bps.saturating_mul(level);
    let base = rules
        .success_start_bps
        .saturating_sub(drop)
        .max(rules.success_min_bps);
    base.saturating_add(rules.pity_step_bps.saturating_mul(fail_streak))
        .min(BPS_SCALE_U32)
}

/// `level`에서 강화에 실패했을 때 1단계 내려갈 확률(bps)을 구합니다.
pub fn enhance_drop_bps(level: u32, rules: &EnhanceRules) -> u32 {
    if level < rules.drop_from_level {
        return 0;
    }
    let grown = rules
        .drop_step_bps
        .saturating_mul(level - rules.drop_from_level);
    rules
        .drop_start_bps
        .saturating_add(grown)
        .min(rules.drop_max_bps)
}

/// 낚싯대를 강화합니다. 비용은 성공 여부와 상관없이 차감합니다.
///
/// 연속 실패 횟수는 내려가도 유지되고, 성공해야 0이 됩니다.
///
/// # Arguments
/// - `fail_streak`: 지금까지의 연속 실패 횟수
pub fn enhance(
    user_id: UserId,
    level: u32,
    fail_streak: u32,
    balance: i64,
    rules: &EnhanceRules,
    rng: &mut impl FishingRng,
) -> Result<Enhancement, EnhanceError> {
    if !rules.is_valid() {
        return Err(EnhanceError::InvalidRules);
    }
    let cost = enhance_cost(level, rules).ok_or(EnhanceError::MaxLevel)?;
    let purchase =
        spend(user_id, cost, balance, LedgerReason::RodEnhance).map_err(|err| match err {
            PurchaseError::InsufficientFunds => EnhanceError::InsufficientFunds,
            PurchaseError::MaxLevel | PurchaseError::InvalidCost => EnhanceError::InvalidRules,
        })?;

    let pity = fail_streak >= rules.pity_limit;
    let success = pity || rng.chance(enhance_success_bps(level, fail_streak, rules));
    let (to_level, fail_streak) = if success {
        (level + 1, 0)
    } else {
        let drop = enhance_drop_bps(level, rules);
        let to_level = if drop > 0 && rng.chance(drop) {
            level - 1
        } else {
            level
        };
        (to_level, fail_streak.saturating_add(1))
    };
    Ok(Enhancement {
        from_level: level,
        to_level,
        success,
        pity,
        fail_streak,
        cost,
        entry: purchase.entry,
    })
}

/// 보관함에 물고기를 더 넣을 수 있는지 확인합니다.
pub fn has_room(held: i64, capacity: i64, incoming: i64) -> bool {
    held.checked_add(incoming)
        .is_some_and(|total| total <= capacity)
}

const BPS_SCALE_U32: u32 = 10_000;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::ENHANCE_RULES;

    const ALICE: UserId = UserId(1);

    struct SeqRng(Vec<u64>);

    impl FishingRng for SeqRng {
        fn below(&mut self, n: u64) -> u64 {
            assert!(!self.0.is_empty(), "rng exhausted");
            self.0.remove(0).min(n - 1)
        }
    }

    #[test]
    fn sale_pays_the_full_value() {
        let sale = sell(ALICE, 100, 10).unwrap();
        assert_eq!(sale.payout, 100);
        let entry = sale.entry.unwrap();
        assert_eq!(entry.balance_after, 110);
        assert_eq!(entry.reason, LedgerReason::FishSale);
    }

    #[test]
    fn zero_payout_has_no_entry() {
        let sale = sell(ALICE, 0, 0).unwrap();
        assert_eq!(sale.entry, None);
    }

    #[test]
    fn rejects_bad_sale_input() {
        assert_eq!(sell(ALICE, -1, 0), Err(SaleError::NegativeValue));
        assert_eq!(sell(ALICE, 1, i64::MAX), Err(SaleError::BalanceOverflow));
    }

    #[test]
    fn buys_next_level_until_max() {
        let costs = [300, 800];
        let purchase =
            buy_next_level(ALICE, 1, &costs, 1_000, LedgerReason::FishingUpgrade).unwrap();
        assert_eq!(purchase.cost, 800);
        assert_eq!(purchase.entry.amount, -800);
        assert_eq!(purchase.entry.balance_after, 200);
        assert_eq!(
            buy_next_level(ALICE, 2, &costs, 1_000, LedgerReason::FishingUpgrade),
            Err(PurchaseError::MaxLevel)
        );
        assert_eq!(
            buy_next_level(ALICE, 0, &costs, 299, LedgerReason::FishingUpgrade),
            Err(PurchaseError::InsufficientFunds)
        );
    }

    #[test]
    fn enhance_cost_and_rate_follow_rules() {
        let rules = ENHANCE_RULES;
        assert_eq!(enhance_cost(0, &rules), Some(200));
        assert_eq!(enhance_cost(1, &rules), Some(320));
        assert_eq!(enhance_cost(2, &rules), Some(512));
        assert_eq!(enhance_success_bps(0, 0, &rules), 9_000);
        assert_eq!(enhance_success_bps(4, 0, &rules), 5_000);
        assert_eq!(enhance_success_bps(20, 0, &rules), 3_000);
        assert_eq!(enhance_cost(200, &rules), None);
    }

    #[test]
    fn pity_raises_rate_then_guarantees_success() {
        let rules = ENHANCE_RULES;
        assert_eq!(enhance_success_bps(20, 1, &rules), 3_500);
        assert_eq!(enhance_success_bps(20, 9, &rules), 7_500);
        assert_eq!(enhance_success_bps(20, 10, &rules), 10_000);
        assert_eq!(enhance_success_bps(0, 9, &rules), 10_000);
    }

    #[test]
    fn drop_chance_grows_by_level_up_to_max() {
        let rules = ENHANCE_RULES;
        assert_eq!(enhance_drop_bps(4, &rules), 0);
        assert_eq!(enhance_drop_bps(5, &rules), 5_000);
        assert_eq!(enhance_drop_bps(10, &rules), 6_000);
        assert_eq!(enhance_drop_bps(1_000, &rules), 8_000);
    }

    #[test]
    fn enhance_success_raises_level_and_resets_streak() {
        let result = enhance(ALICE, 0, 3, 1_000, &ENHANCE_RULES, &mut SeqRng(vec![0])).unwrap();
        assert!(result.success);
        assert!(!result.pity);
        assert_eq!(result.to_level, 1);
        assert_eq!(result.fail_streak, 0);
        assert_eq!(result.entry.amount, -200);
        assert_eq!(result.entry.reason, LedgerReason::RodEnhance);
    }

    #[test]
    fn enhance_failure_below_drop_level_keeps_level() {
        let result = enhance(
            ALICE,
            4,
            2,
            10_000,
            &ENHANCE_RULES,
            &mut SeqRng(vec![9_999]),
        )
        .unwrap();
        assert!(!result.success);
        assert_eq!(result.to_level, 4);
        assert_eq!(result.fail_streak, 3);
    }

    #[test]
    fn enhance_failure_drops_by_chance_and_keeps_streak() {
        let rules = ENHANCE_RULES;
        let dropped =
            enhance(ALICE, 5, 4, 10_000, &rules, &mut SeqRng(vec![9_999, 4_999])).unwrap();
        assert_eq!(dropped.to_level, 4);
        assert_eq!(dropped.fail_streak, 5);
        let kept = enhance(ALICE, 5, 4, 10_000, &rules, &mut SeqRng(vec![9_999, 5_000])).unwrap();
        assert_eq!(kept.to_level, 5);
        assert_eq!(kept.fail_streak, 5);
    }

    #[test]
    fn enhance_guarantees_success_at_pity_limit() {
        let result = enhance(
            ALICE,
            30,
            10,
            100_000_000_000,
            &ENHANCE_RULES,
            &mut SeqRng(vec![]),
        )
        .unwrap();
        assert!(result.success);
        assert!(result.pity);
        assert_eq!(result.to_level, 31);
        assert_eq!(result.fail_streak, 0);
    }

    #[test]
    fn enhance_stops_before_cost_overflow_and_rejects_poor_users() {
        let rules = ENHANCE_RULES;
        assert_eq!(
            enhance(ALICE, 200, 0, i64::MAX, &rules, &mut SeqRng(vec![])),
            Err(EnhanceError::MaxLevel)
        );
        assert_eq!(
            enhance(ALICE, 0, 0, 199, &rules, &mut SeqRng(vec![0])),
            Err(EnhanceError::InsufficientFunds)
        );
    }

    #[test]
    fn storage_room() {
        assert!(has_room(49, 50, 1));
        assert!(!has_room(50, 50, 1));
        assert!(!has_room(i64::MAX, i64::MAX, 1));
    }
}
