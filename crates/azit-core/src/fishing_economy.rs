use crate::fishing::FishingRng;
use crate::game::BPS_SCALE;
use crate::ledger::{LedgerEntry, LedgerReason};
use crate::user::UserId;

/// 하루 판매 체감 구간
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaleTier {
    /// 오늘 판 금액(체감 전)이 이 값까지인 구간 (없으면 끝까지)
    pub up_to: Option<i64>,
    /// 이 구간에 붙는 배수 (bps)
    pub bps: u32,
}

/// 한 번의 판매에서 체감 구간 하나에 걸친 몫
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SalePart {
    /// 이 구간에 들어간 가치 (체감 전)
    pub raw: i64,
    pub bps: u32,
}

/// 판매 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sale {
    /// 체감 전 가치 합계
    pub raw: i64,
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
    /// 판매 체감 구간 설정이 잘못된 경우
    InvalidTiers,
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

/// 물고기를 팔고 지급 항목을 만듭니다. 오늘 판 금액에 따라 체감이 붙습니다.
///
/// # Arguments
/// - `raw_value`: 이번에 파는 물고기의 가치 합계
/// - `sold_today`: 오늘 이미 판 가치 합계 (체감 전)
pub fn sell(
    user_id: UserId,
    raw_value: i64,
    sold_today: i64,
    balance: i64,
    tiers: &[SaleTier],
) -> Result<Sale, SaleError> {
    if !tiers_are_valid(tiers) {
        return Err(SaleError::InvalidTiers);
    }
    if raw_value < 0 {
        return Err(SaleError::NegativeValue);
    }
    let payout = diminished_payout(raw_value, sold_today.max(0), tiers);
    let entry = if payout == 0 {
        None
    } else {
        Some(LedgerEntry {
            user_id,
            amount: payout,
            balance_after: balance
                .checked_add(payout)
                .ok_or(SaleError::BalanceOverflow)?,
            reason: LedgerReason::FishSale,
        })
    };
    Ok(Sale {
        raw: raw_value,
        payout,
        entry,
    })
}

/// 오늘 판매 체감을 적용해 지금 팔면 받을 금액을 미리 구합니다. 거래 내역은 만들지 않습니다.
///
/// 구간 설정이 잘못됐거나 가치가 음수면 `None`입니다.
pub fn sale_preview(raw_value: i64, sold_today: i64, tiers: &[SaleTier]) -> Option<i64> {
    if !tiers_are_valid(tiers) || raw_value < 0 {
        return None;
    }
    Some(diminished_payout(raw_value, sold_today.max(0), tiers))
}

/// 판매 가치가 체감 구간에 어떻게 나뉘는지 구합니다. 실제 지급액은 [`sell`]이 정합니다.
///
/// 구간 설정이 잘못됐거나 가치가 음수면 비어 있습니다.
pub fn sale_parts(raw_value: i64, sold_today: i64, tiers: &[SaleTier]) -> Vec<SalePart> {
    if !tiers_are_valid(tiers) || raw_value < 0 {
        return Vec::new();
    }
    let start = sold_today.max(0);
    let end = start.saturating_add(raw_value);
    let mut lower = 0_i64;
    let mut parts = Vec::new();
    for tier in tiers {
        let upper = tier.up_to.unwrap_or(i64::MAX);
        let overlap = end.min(upper) - start.max(lower);
        if overlap > 0 {
            parts.push(SalePart {
                raw: overlap,
                bps: tier.bps,
            });
        }
        lower = upper;
    }
    parts
}

/// 오늘 판 가치가 지금 어느 체감 구간에 있는지 구합니다. 다음에 파는 물고기가 받는 비율입니다.
pub fn current_tier(sold_today: i64, tiers: &[SaleTier]) -> Option<SaleTier> {
    let sold = sold_today.max(0);
    tiers
        .iter()
        .find(|tier| tier.up_to.is_none_or(|limit| sold < limit))
        .copied()
}

/// 체감 구간이 올바른지 확인합니다. 끝 구간만 상한이 없고, 상한은 오름차순이어야 합니다.
pub fn tiers_are_valid(tiers: &[SaleTier]) -> bool {
    let Some((last, rest)) = tiers.split_last() else {
        return false;
    };
    let mut previous = 0;
    for tier in rest {
        match tier.up_to {
            Some(limit) if limit > previous => previous = limit,
            _ => return false,
        }
    }
    last.up_to.is_none() && tiers.iter().all(|t| i64::from(t.bps) <= BPS_SCALE)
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

fn diminished_payout(raw_value: i64, sold_today: i64, tiers: &[SaleTier]) -> i64 {
    let start = i128::from(sold_today);
    let end = start + i128::from(raw_value);
    let mut lower = 0_i128;
    let mut scaled = 0_i128;
    for tier in tiers {
        let upper = tier.up_to.map_or(i128::MAX, i128::from);
        let overlap = end.min(upper) - start.max(lower);
        if overlap > 0 {
            scaled += overlap * i128::from(tier.bps);
        }
        lower = upper;
    }
    i64::try_from(scaled / i128::from(BPS_SCALE)).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{ENHANCE_RULES, sale_tiers};

    const ALICE: UserId = UserId(1);

    struct FixedRng(u64);

    impl FishingRng for FixedRng {
        fn below(&mut self, n: u64) -> u64 {
            self.0.min(n - 1)
        }
    }

    #[test]
    fn sale_pays_full_price_below_first_tier() {
        let sale = sell(ALICE, 100, 0, 10, &sale_tiers()).unwrap();
        assert_eq!(sale.payout, 100);
        let entry = sale.entry.unwrap();
        assert_eq!(entry.balance_after, 110);
        assert_eq!(entry.reason, LedgerReason::FishSale);
    }

    #[test]
    fn sale_diminishes_across_tiers() {
        let tiers = sale_tiers();
        // 300~400은 1배(100), 400~800은 0.5배(200), 800~900은 0.2배(20)
        assert_eq!(sell(ALICE, 600, 300, 0, &tiers).unwrap().payout, 320);
        assert_eq!(sell(ALICE, 50, 1_000, 0, &tiers).unwrap().payout, 10);
    }

    #[test]
    fn preview_matches_sale_payout() {
        let tiers = sale_tiers();
        for (raw, sold_today) in [(100, 0), (600, 300), (50, 2_000), (0, 0)] {
            let sale = sell(ALICE, raw, sold_today, 0, &tiers).unwrap();
            assert_eq!(sale_preview(raw, sold_today, &tiers), Some(sale.payout));
        }
        assert_eq!(sale_preview(-1, 0, &tiers), None);
        assert_eq!(sale_preview(100, 0, &[]), None);
    }

    #[test]
    fn sale_parts_split_across_tiers() {
        let tiers = sale_tiers();
        let part = |raw, bps| SalePart { raw, bps };
        assert_eq!(
            sale_parts(600, 300, &tiers),
            vec![part(100, 10_000), part(400, 5_000), part(100, 2_000)]
        );
        assert_eq!(sale_parts(50, 2_000, &tiers), vec![part(50, 2_000)]);
        assert!(sale_parts(0, 0, &tiers).is_empty());
        assert!(sale_parts(10, 0, &[]).is_empty());
    }

    #[test]
    fn current_tier_follows_sold_today() {
        let tiers = sale_tiers();
        assert_eq!(current_tier(0, &tiers).map(|t| t.bps), Some(10_000));
        assert_eq!(current_tier(400, &tiers).map(|t| t.bps), Some(5_000));
        assert_eq!(current_tier(10_000, &tiers).map(|t| t.bps), Some(2_000));
    }

    #[test]
    fn zero_payout_has_no_entry() {
        let sale = sell(ALICE, 0, 0, 0, &sale_tiers()).unwrap();
        assert_eq!(sale.entry, None);
    }

    #[test]
    fn rejects_bad_sale_input() {
        assert_eq!(
            sell(ALICE, -1, 0, 0, &sale_tiers()),
            Err(SaleError::NegativeValue)
        );
        assert_eq!(
            sell(ALICE, 1, 0, i64::MAX, &sale_tiers()),
            Err(SaleError::BalanceOverflow)
        );
        let open_middle = [
            SaleTier {
                up_to: None,
                bps: 10_000,
            },
            SaleTier {
                up_to: None,
                bps: 5_000,
            },
        ];
        assert_eq!(
            sell(ALICE, 1, 0, 0, &open_middle),
            Err(SaleError::InvalidTiers)
        );
        assert_eq!(sell(ALICE, 1, 0, 0, &[]), Err(SaleError::InvalidTiers));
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
