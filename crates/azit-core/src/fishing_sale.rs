use crate::fishing::{GRADE_COUNT, Grade, SpeciesId};

/// 기준으로 한 번에 파는 규칙
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaleRule {
    /// 팔 등급 (일반부터 신화까지)
    pub grades: [bool; GRADE_COUNT],
    /// 한 마리 가치가 이 값 이하인 것만
    pub max_value: Option<i64>,
    /// 어종마다 제일 긴 1마리는 남기는지
    pub keep_best: bool,
}

/// 보관함의 판매 후보 한 묶음
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaleCandidate {
    pub species: SpeciesId,
    pub grade: Grade,
    pub is_junk: bool,
    pub length: i32,
    pub quantity: i64,
    /// 한 마리 가치
    pub value: i64,
}

/// 후보 하나에서 팔 수
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SalePick {
    /// 후보 목록에서의 위치
    pub index: usize,
    pub quantity: i64,
}

/// 규칙을 보관함에 적용한 결과
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SalePlan {
    pub picks: Vec<SalePick>,
    /// 규칙에는 맞지만 제일 긴 1마리라서 남긴 수
    pub protected: i64,
}

/// 규칙에 맞는 물고기를 고릅니다. 쓰레기는 남기지 않습니다.
pub fn plan_sale(candidates: &[SaleCandidate], rule: &SaleRule) -> SalePlan {
    let mut picks = Vec::new();
    let mut protected = 0;
    for (index, candidate) in candidates.iter().enumerate() {
        if !matches(candidate, rule) {
            continue;
        }
        let mut quantity = candidate.quantity;
        if rule.keep_best && !candidate.is_junk && is_longest(candidates, index) {
            quantity -= 1;
            protected += 1;
        }
        if quantity > 0 {
            picks.push(SalePick { index, quantity });
        }
    }
    SalePlan { picks, protected }
}

/// 미리 본 판매와 지금 팔 판매가 같은지 확인하는 표식입니다.
///
/// 고른 물고기와 오늘 이미 판 금액이 같으면 같은 값이 나옵니다. 보관함이 바뀌었거나 하루 판매
/// 구간이 초기화되면 달라집니다.
pub fn sale_token(candidates: &[SaleCandidate], plan: &SalePlan, sold_before: i64) -> u64 {
    let mut hash = FNV_OFFSET;
    for pick in &plan.picks {
        let candidate = &candidates[pick.index];
        for value in [
            candidate.species.0,
            i64::from(candidate.length),
            pick.quantity,
        ] {
            hash = fnv(hash, value);
        }
    }
    fnv(hash, sold_before)
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn matches(candidate: &SaleCandidate, rule: &SaleRule) -> bool {
    rule.grades[candidate.grade.index()] && rule.max_value.is_none_or(|max| candidate.value <= max)
}

/// 같은 어종에서 제일 긴 묶음인지 봅니다. 길이가 같으면 앞의 것을 고릅니다.
fn is_longest(candidates: &[SaleCandidate], index: usize) -> bool {
    let me = &candidates[index];
    candidates.iter().enumerate().all(|(other, c)| {
        c.species != me.species || c.length < me.length || (c.length == me.length && other >= index)
    })
}

fn fnv(mut hash: u64, value: i64) -> u64 {
    for byte in value.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fish(species: i64, grade: Grade, length: i32, quantity: i64, value: i64) -> SaleCandidate {
        SaleCandidate {
            species: SpeciesId(species),
            grade,
            is_junk: false,
            length,
            quantity,
            value,
        }
    }

    fn rule(grades: &[Grade], max_value: Option<i64>, keep_best: bool) -> SaleRule {
        let mut mask = [false; GRADE_COUNT];
        for grade in grades {
            mask[grade.index()] = true;
        }
        SaleRule {
            grades: mask,
            max_value,
            keep_best,
        }
    }

    #[test]
    fn sells_only_chosen_grades() {
        let stock = [
            fish(1, Grade::Common, 100, 3, 10),
            fish(2, Grade::Rare, 200, 1, 500),
        ];

        let plan = plan_sale(&stock, &rule(&[Grade::Common], None, false));

        assert_eq!(
            plan.picks,
            vec![SalePick {
                index: 0,
                quantity: 3
            }]
        );
        assert_eq!(plan.protected, 0);
    }

    #[test]
    fn max_value_limits_by_unit_value() {
        let stock = [
            fish(1, Grade::Common, 100, 2, 10),
            fish(1, Grade::Common, 300, 1, 40),
        ];

        let plan = plan_sale(&stock, &rule(&[Grade::Common], Some(20), false));

        assert_eq!(
            plan.picks,
            vec![SalePick {
                index: 0,
                quantity: 2
            }]
        );
    }

    #[test]
    fn keeps_one_longest_fish_per_species() {
        let stock = [
            fish(1, Grade::Common, 100, 2, 10),
            fish(1, Grade::Common, 300, 2, 40),
            fish(2, Grade::Common, 150, 1, 20),
        ];

        let plan = plan_sale(&stock, &rule(&[Grade::Common], None, true));

        assert_eq!(
            plan.picks,
            vec![
                SalePick {
                    index: 0,
                    quantity: 2
                },
                SalePick {
                    index: 1,
                    quantity: 1
                },
            ]
        );
        assert_eq!(plan.protected, 2);
    }

    #[test]
    fn junk_is_not_protected() {
        let mut boot = fish(9, Grade::Common, 100, 1, 0);
        boot.is_junk = true;

        let plan = plan_sale(&[boot], &rule(&[Grade::Common], None, true));

        assert_eq!(
            plan.picks,
            vec![SalePick {
                index: 0,
                quantity: 1
            }]
        );
        assert_eq!(plan.protected, 0);
    }

    #[test]
    fn equal_lengths_keep_only_one() {
        let stock = [
            fish(1, Grade::Common, 100, 1, 10),
            fish(1, Grade::Common, 100, 1, 10),
        ];

        let plan = plan_sale(&stock, &rule(&[Grade::Common], None, true));

        assert_eq!(
            plan.picks,
            vec![SalePick {
                index: 1,
                quantity: 1
            }]
        );
        assert_eq!(plan.protected, 1);
    }

    #[test]
    fn token_changes_with_stock_and_sold_today() {
        let stock = [fish(1, Grade::Common, 100, 2, 10)];
        let more = [fish(1, Grade::Common, 100, 3, 10)];
        let all = rule(&[Grade::Common], None, false);
        let plan = plan_sale(&stock, &all);

        let token = sale_token(&stock, &plan, 0);

        assert_eq!(token, sale_token(&stock, &plan, 0));
        assert_ne!(token, sale_token(&stock, &plan, 10));
        assert_ne!(token, sale_token(&more, &plan_sale(&more, &all), 0));
    }
}
