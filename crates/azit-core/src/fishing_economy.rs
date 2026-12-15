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
/// `start - step × n`(최저 `min`)입니다. `drop_from_level` 이상에서 실패하면 1단계 내려갑니다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnhanceRules {
    pub base_cost: i64,
    /// 단계마다 비용에 곱하는 비율 (bps)
    pub cost_growth_bps: u32,
    pub success_start_bps: u32,
    pub success_step_bps: u32,
    pub success_min_bps: u32,
    pub drop_from_level: u32,
    pub max_level: u32,
}

impl EnhanceRules {
    pub fn is_valid(&self) -> bool {
        self.base_cost > 0
            && i64::from(self.cost_growth_bps) >= BPS_SCALE
            && i64::from(self.success_start_bps) <= BPS_SCALE
            && self.success_min_bps <= self.success_start_bps
    }
}

/// 낚싯대 강화 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enhancement {
    pub from_level: u32,
    pub to_level: u32,
    pub success: bool,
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
    MaxLevel,
    /// 비용 계산이 `i64`를 넘는 경우
    CostOverflow,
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
pub fn enhance_success_bps(level: u32, rules: &EnhanceRules) -> u32 {
    let drop = rules.success_step_bps.saturating_mul(level);
    rules
        .success_start_bps
        .saturating_sub(drop)
        .max(rules.success_min_bps)
}

/// 낚싯대를 강화합니다. 비용은 성공 여부와 상관없이 차감합니다.
pub fn enhance(
    user_id: UserId,
    level: u32,
    balance: i64,
    rules: &EnhanceRules,
    rng: &mut impl FishingRng,
) -> Result<Enhancement, EnhanceError> {
    if !rules.is_valid() {
        return Err(EnhanceError::InvalidRules);
    }
    if level >= rules.max_level {
        return Err(EnhanceError::MaxLevel);
    }
    let cost = enhance_cost(level, rules).ok_or(EnhanceError::CostOverflow)?;
    let purchase =
        spend(user_id, cost, balance, LedgerReason::RodEnhance).map_err(|err| match err {
            PurchaseError::InsufficientFunds => EnhanceError::InsufficientFunds,
            PurchaseError::MaxLevel | PurchaseError::InvalidCost => EnhanceError::InvalidRules,
        })?;

    let success = rng.chance(enhance_success_bps(level, rules));
    let to_level = if success {
        level + 1
    } else if level >= rules.drop_from_level {
        level - 1
    } else {
        level
    };
    Ok(Enhancement {
        from_level: level,
        to_level,
        success,
        cost,
        entry: purchase.entry,
    })
}

/// 보관함에 물고기를 더 넣을 수 있는지 확인합니다.
pub fn has_room(held: i64, capacity: i64, incoming: i64) -> bool {
    held.checked_add(incoming)
        .is_some_and(|total| total <= capacity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::ENHANCE_RULES;

    const ALICE: UserId = UserId(1);

    struct FixedRng(u64);

    impl FishingRng for FixedRng {
        fn below(&mut self, n: u64) -> u64 {
            self.0.min(n - 1)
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
        assert_eq!(enhance_success_bps(0, &rules), 9_000);
        assert_eq!(enhance_success_bps(4, &rules), 5_000);
        assert_eq!(enhance_success_bps(20, &rules), 3_000);
        assert_eq!(enhance_cost(200, &rules), None);
    }

    #[test]
    fn enhance_success_raises_level() {
        let result = enhance(ALICE, 0, 1_000, &ENHANCE_RULES, &mut FixedRng(0)).unwrap();
        assert!(result.success);
        assert_eq!(result.to_level, 1);
        assert_eq!(result.entry.amount, -200);
        assert_eq!(result.entry.reason, LedgerReason::RodEnhance);
    }

    #[test]
    fn enhance_failure_keeps_or_drops_level() {
        let rules = ENHANCE_RULES;
        let low = enhance(ALICE, 4, 10_000, &rules, &mut FixedRng(9_999)).unwrap();
        assert!(!low.success);
        assert_eq!(low.to_level, 4);
        let high = enhance(ALICE, 5, 10_000, &rules, &mut FixedRng(9_999)).unwrap();
        assert_eq!(high.to_level, 4);
    }

    #[test]
    fn enhance_rejects_max_level_and_poor_users() {
        let rules = ENHANCE_RULES;
        assert_eq!(
            enhance(ALICE, rules.max_level, i64::MAX, &rules, &mut FixedRng(0)),
            Err(EnhanceError::MaxLevel)
        );
        assert_eq!(
            enhance(ALICE, 0, 199, &rules, &mut FixedRng(0)),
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
