use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, Utc};

use crate::game::BPS_SCALE;
use crate::ledger::{LedgerEntry, LedgerReason};
use crate::user::UserId;

/// 등급 수
pub const GRADE_COUNT: usize = 6;

/// 길이 분포 지수의 최댓값. 더 크면 정수 계산이 넘칠 수 있습니다.
pub const MAX_LENGTH_EXPONENT: u32 = 5;

/// 확률을 나타내는 ppm의 100%
pub const PPM_SCALE: u64 = 1_000_000;

/// 물고기 등급
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Grade {
    Common,
    Uncommon,
    Rare,
    Epic,
    Legendary,
    Mythic,
}

impl Grade {
    pub const ALL: [Grade; GRADE_COUNT] = [
        Grade::Common,
        Grade::Uncommon,
        Grade::Rare,
        Grade::Epic,
        Grade::Legendary,
        Grade::Mythic,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// 설정·DB에 저장하는 이름 (예: `rare`)
    pub fn key(self) -> &'static str {
        match self {
            Grade::Common => "common",
            Grade::Uncommon => "uncommon",
            Grade::Rare => "rare",
            Grade::Epic => "epic",
            Grade::Legendary => "legendary",
            Grade::Mythic => "mythic",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|grade| grade.key() == key)
    }
}

/// 어종 ID
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpeciesId(pub i64);

/// 낚을 수 있는 어종
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Species {
    pub id: SpeciesId,
    pub grade: Grade,
    /// 최소 길이 (0.1cm 단위)
    pub min_length: i32,
    /// 최대 길이 (0.1cm 단위)
    pub max_length: i32,
    /// cm당 가격 (1/1000 단위)
    pub price_per_cm_milli: i64,
    /// 같은 등급 안에서의 출현 가중치
    pub weight: u32,
    /// 길이 분포 지수 (없으면 공통 값)
    pub length_exponent: Option<u32>,
    /// 변종이면 원본 어종
    pub variant_of: Option<SpeciesId>,
    /// 쓰레기(꽝)인지
    pub is_junk: bool,
    /// 잡으면 보관함에 들어가지 않고 가치만큼 쌀을 뺏어 가는지
    pub steals: bool,
}

impl Species {
    pub fn is_valid(&self) -> bool {
        self.min_length > 0
            && self.min_length <= self.max_length
            && self.price_per_cm_milli >= 0
            && self
                .length_exponent
                .is_none_or(|k| (1..=MAX_LENGTH_EXPONENT).contains(&k))
    }
}

/// 어종·길이를 뽑는 규칙
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatchRules {
    /// 등급별 기본 가중치 (일반부터 신화까지)
    pub grade_weights: [u32; GRADE_COUNT],
    /// 낚싯대 효과가 최대치의 절반에 이르는 단계
    pub rod_half_level: u32,
    /// 희귀 이상 등급 가중치에 더하는 비율의 최대치 (bps)
    pub rod_rare_max_bps: u32,
    /// 길이를 한 번 더 뽑아 큰 쪽을 쓸 확률의 최대치 (bps)
    pub rod_length_max_bps: u32,
    /// 원본이 잡혔을 때 변종으로 바뀔 확률 (bps)
    pub variant_bps: u32,
    /// 공통 길이 분포 지수. 클수록 큰 개체가 드뭅니다.
    pub length_exponent: u32,
    /// 모든 물고기 가치에 곱하는 배율 (bps, 10000 = 1배)
    pub price_scale_bps: u32,
}

impl CatchRules {
    pub fn is_valid(&self) -> bool {
        self.grade_weights.iter().any(|w| *w > 0)
            && i64::from(self.variant_bps) <= BPS_SCALE
            && (1..=MAX_LENGTH_EXPONENT).contains(&self.length_exponent)
            && i64::from(self.rod_length_max_bps) <= BPS_SCALE
    }

    /// 낚싯대 단계에 따라 희귀 이상 등급 가중치에 더하는 비율(bps)입니다.
    pub fn rare_bonus_bps(&self, rod_level: u32) -> u64 {
        rod_effect(
            rod_level,
            self.rod_half_level,
            u64::from(self.rod_rare_max_bps),
        )
    }

    /// 낚싯대 단계에 따라 길이를 한 번 더 뽑을 확률(bps)입니다.
    pub fn length_reroll_bps(&self, rod_level: u32) -> u32 {
        let bps = rod_effect(
            rod_level,
            self.rod_half_level,
            u64::from(self.rod_length_max_bps),
        );
        u32::try_from(bps).unwrap_or(u32::MAX)
    }
}

/// 입질 대기·판정 시간 규칙 (밀리초)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CastTimingRules {
    pub wait_min_ms: i64,
    pub wait_max_ms: i64,
    /// 버튼을 누를 수 있는 시간
    pub window_ms: i64,
    /// 낚싯대 레벨 1당 늘어나는 판정 시간
    pub window_ms_per_level: i64,
    /// 낚싯대로 늘릴 수 있는 판정 시간의 상한
    pub window_max_ms: i64,
    /// 낚싯대 효과가 최대치의 절반에 이르는 단계
    pub rod_half_level: u32,
    /// 낚싯대로 줄일 수 있는 입질 대기 시간의 최대치
    pub rod_wait_cut_max_ms: i64,
    /// 낚싯대로 줄여도 이보다 짧아지지 않는 입질 대기 시간
    pub wait_floor_ms: i64,
    /// 입질 화면이 늦게 바뀌는 것을 감안해 판을 더 살려 두는 시간
    pub grace_ms: i64,
}

impl CastTimingRules {
    pub fn is_valid(&self) -> bool {
        self.wait_min_ms >= 0
            && self.wait_min_ms <= self.wait_max_ms
            && self.window_ms > 0
            && self.window_ms_per_level >= 0
            && self.window_max_ms >= self.window_ms
            && self.rod_wait_cut_max_ms >= 0
            && self.wait_floor_ms >= 0
            && self.grace_ms >= 0
    }

    /// 낚싯대 레벨에 맞춘 판정 시간을 구합니다. 상한까지만 늘어납니다.
    pub fn window_for(&self, rod_level: u32) -> i64 {
        self.window_ms
            .saturating_add(
                self.window_ms_per_level
                    .saturating_mul(i64::from(rod_level)),
            )
            .min(self.window_max_ms)
    }

    /// 낚싯대 레벨에 맞춘 입질 대기 시간 범위 `(최소, 최대)`를 구합니다.
    pub fn wait_range_for(&self, rod_level: u32) -> (i64, i64) {
        let cut_max = u64::try_from(self.rod_wait_cut_max_ms).unwrap_or(0);
        let cut = i64::try_from(rod_effect(rod_level, self.rod_half_level, cut_max)).unwrap_or(0);
        let lowest = self.wait_floor_ms.min(self.wait_min_ms);
        (
            (self.wait_min_ms - cut).max(lowest),
            (self.wait_max_ms - cut).max(lowest),
        )
    }
}

/// 낚시에 쓰는 난수
pub trait FishingRng {
    /// `0..n` 범위의 정수를 균등하게 뽑습니다. `n`은 1 이상입니다.
    fn below(&mut self, n: u64) -> u64;

    /// `bps / 10000` 확률로 `true`를 냅니다.
    fn chance(&mut self, bps: u32) -> bool {
        self.below(BPS_SCALE.unsigned_abs()) < u64::from(bps)
    }
}

/// 서버가 미리 정한 한 판의 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Catch {
    pub species: SpeciesId,
    pub grade: Grade,
    /// 길이 (0.1cm 단위)
    pub length: i32,
    /// 판매 가치 (하루 판매 체감 적용 전)
    pub value: i64,
}

/// 입질 시각과 판정 시간
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CastTiming {
    pub bite_at: DateTime<Utc>,
    /// 클라이언트가 입질 화면을 띄운 시각 (서버 기준)
    pub shown_at: Option<DateTime<Utc>>,
    pub window_ms: i64,
    /// 이 시각이 지나면 판이 끝납니다
    pub expires_at: DateTime<Utc>,
}

/// 챔질 판정 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReelOutcome {
    /// 입질 화면이 뜨기 전에 누름
    TooEarly,
    Caught,
    /// 판정 시간이 지난 뒤 누름
    Missed,
}

/// 낚시가 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishingError {
    /// 낚시 규칙 설정이 잘못된 경우
    InvalidRules,
    /// 뽑을 수 있는 어종이 없는 경우
    NoSpecies,
    /// 어종 데이터가 잘못된 경우 (길이 범위 등)
    InvalidSpecies,
    /// 가격 계산이 `i64`를 넘는 경우
    ValueOverflow,
}

/// 보상 지급이 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewardError {
    /// 지급 후 잔액이 최대 한도를 넘어가는 경우
    BalanceOverflow,
}

/// 어종 목록에서 이번 판의 어종과 길이를 뽑습니다.
///
/// 변종은 등급 뽑기에 들어가지 않고, 원본이 뽑혔을 때 `variant_bps` 확률로 바뀝니다.
///
/// # Arguments
/// - `pool`: 이번 낚시터에서 나올 수 있는 어종 (변종 포함)
pub fn draw_catch(
    pool: &[Species],
    rod_level: u32,
    rules: &CatchRules,
    rng: &mut impl FishingRng,
) -> Result<Catch, FishingError> {
    if !rules.is_valid() {
        return Err(FishingError::InvalidRules);
    }
    let base: Vec<&Species> = pool.iter().filter(|s| s.variant_of.is_none()).collect();
    let grade = draw_grade(&base, rod_level, rules, rng)?;
    let in_grade: Vec<&Species> = base.into_iter().filter(|s| s.grade == grade).collect();
    let mut species = *pick_weighted(&in_grade, rng).ok_or(FishingError::NoSpecies)?;

    let variants: Vec<&Species> = pool
        .iter()
        .filter(|s| s.variant_of == Some(species.id))
        .collect();
    if !variants.is_empty()
        && rules.variant_bps > 0
        && rng.chance(rules.variant_bps)
        && let Some(variant) = pick_weighted(&variants, rng)
    {
        species = *variant;
    }

    if !species.is_valid() {
        return Err(FishingError::InvalidSpecies);
    }
    let exponent = species.length_exponent.unwrap_or(rules.length_exponent);
    let mut length = draw_length(species.min_length, species.max_length, exponent, rng);
    let reroll_bps = rules.length_reroll_bps(rod_level);
    if reroll_bps > 0 && rng.chance(reroll_bps) {
        length = length.max(draw_length(
            species.min_length,
            species.max_length,
            exponent,
            rng,
        ));
    }
    let value =
        fish_value(&species, length, rules.price_scale_bps).ok_or(FishingError::ValueOverflow)?;
    Ok(Catch {
        species: species.id,
        grade: species.grade,
        length,
        value,
    })
}

/// 입질까지 기다리는 시간(밀리초)을 뽑습니다.
pub fn draw_wait_ms(rules: &CastTimingRules, rod_level: u32, rng: &mut impl FishingRng) -> i64 {
    let (min, max) = rules.wait_range_for(rod_level);
    let span = u64::try_from(max - min).unwrap_or(0);
    let offset = rng.below(span.saturating_add(1));
    min + i64::try_from(offset).unwrap_or(0)
}

/// 판을 시작한 시각으로 입질 시각과 끝나는 시각을 정합니다.
pub fn cast_timing(
    started_at: DateTime<Utc>,
    wait_ms: i64,
    rod_level: u32,
    rules: &CastTimingRules,
) -> CastTiming {
    let bite_at = started_at + TimeDelta::milliseconds(wait_ms);
    let window_ms = rules.window_for(rod_level);
    CastTiming {
        bite_at,
        shown_at: None,
        window_ms,
        expires_at: bite_at + TimeDelta::milliseconds(window_ms.saturating_add(rules.grace_ms)),
    }
}

/// 입질 화면을 띄운 시각을 정합니다. 입질 시각보다 이를 수 없습니다.
pub fn shown_at(timing: &CastTiming, now: DateTime<Utc>) -> DateTime<Utc> {
    now.max(timing.bite_at)
}

/// 버튼을 누른 시각으로 챔질을 판정합니다.
pub fn judge_reel(timing: &CastTiming, now: DateTime<Utc>) -> ReelOutcome {
    if now > timing.expires_at {
        return ReelOutcome::Missed;
    }
    match timing.shown_at {
        None => ReelOutcome::TooEarly,
        Some(shown) if now < shown => ReelOutcome::TooEarly,
        Some(shown) if now <= shown + TimeDelta::milliseconds(timing.window_ms) => {
            ReelOutcome::Caught
        }
        Some(_) => ReelOutcome::Missed,
    }
}

/// 어종과 길이로 판매 가치를 구합니다. (소수점 아래는 버립니다)
///
/// 가치 = cm당 가격 × 길이(cm) × (1 + t) × 배율, t는 길이 범위 안의 위치(0~1)입니다.
pub fn fish_value(species: &Species, length: i32, price_scale_bps: u32) -> Option<i64> {
    let span = i128::from(species.max_length) - i128::from(species.min_length);
    let length = i128::from(length);
    let price = i128::from(species.price_per_cm_milli) * i128::from(price_scale_bps);
    let unit = 10_000 * i128::from(BPS_SCALE);
    let value = if span <= 0 {
        price * length / unit
    } else {
        let offset = (length - i128::from(species.min_length)).clamp(0, span);
        price * length * (span + offset) / (unit * span)
    };
    i64::try_from(value).ok()
}

/// 처음 잡은 어종의 보너스를 구합니다. 쓰레기와 쌀을 뺏어 가는 물고기는 보너스가 없습니다.
pub fn first_catch_bonus(
    species: &Species,
    grade_values: &[i64; GRADE_COUNT],
    multiplier: i64,
) -> i64 {
    if species.is_junk || species.steals {
        return 0;
    }
    grade_values[species.grade.index()]
        .saturating_mul(multiplier)
        .max(0)
}

/// 오늘의 물고기가 될 수 있는 어종을 고릅니다. (일반~희귀, 변종·쓰레기·뺏어 가는 물고기 제외)
pub fn todays_fish_candidates(species: &[Species]) -> Vec<SpeciesId> {
    let mut ids: Vec<SpeciesId> = species
        .iter()
        .filter(|s| s.variant_of.is_none() && !s.is_junk && !s.steals && s.grade <= Grade::Rare)
        .map(|s| s.id)
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// 날짜로 오늘의 물고기를 정합니다. 따로 저장하지 않아도 같은 날에는 같은 어종이고,
/// 후보가 2개 이상이면 전날과 겹치지 않습니다.
///
/// 짝수 날은 날짜 해시로 고르고, 홀수 날은 앞뒤 짝수 날과 다른 어종을 고릅니다.
///
/// # Arguments
/// - `candidates`: [`todays_fish_candidates`]로 고른 정렬된 후보
pub fn todays_fish(day: NaiveDate, candidates: &[SpeciesId]) -> Option<SpeciesId> {
    let n = u64::try_from(candidates.len()).ok()?;
    if n == 0 {
        return None;
    }
    let day_number = i64::from(day.num_days_from_ce());
    let index = match n {
        1 => 0,
        2 => day_number.rem_euclid(2).unsigned_abs(),
        _ if day_number.rem_euclid(2) == 0 => day_hash(day_number) % n,
        _ => {
            let mut taken = vec![day_hash(day_number - 1) % n, day_hash(day_number + 1) % n];
            taken.sort_unstable();
            taken.dedup();
            let free = n - taken.len() as u64;
            let mut index = day_hash(day_number) % free;
            for t in taken {
                if index >= t {
                    index += 1;
                }
            }
            index
        }
    };
    candidates.get(usize::try_from(index).ok()?).copied()
}

/// 낚시 보상을 더하는 거래 내역 항목을 만듭니다. 금액이 0 이하면 항목이 없습니다.
pub fn reward(
    user_id: UserId,
    amount: i64,
    balance: i64,
) -> Result<Option<LedgerEntry>, RewardError> {
    if amount <= 0 {
        return Ok(None);
    }
    let balance_after = balance
        .checked_add(amount)
        .ok_or(RewardError::BalanceOverflow)?;
    Ok(Some(LedgerEntry {
        user_id,
        amount,
        balance_after,
        reason: LedgerReason::FishingReward,
    }))
}

/// 쌀을 뺏어 가는 물고기가 가져갈 거래 내역 항목을 만듭니다.
///
/// 잔액보다 많이 뺏지 않으므로 잔액이 0 아래로 내려가지 않습니다. 뺏을 금액이 없으면 항목이
/// 없습니다.
pub fn steal(user_id: UserId, amount: i64, balance: i64) -> Option<LedgerEntry> {
    let taken = amount.min(balance);
    if taken <= 0 {
        return None;
    }
    Some(LedgerEntry {
        user_id,
        amount: -taken,
        balance_after: balance - taken,
        reason: LedgerReason::FishTheft,
    })
}

/// 낚시터와 낚싯대 단계에서 각 등급이 나올 확률(ppm, 1,000,000 = 100%)을 구합니다.
///
/// 낚시터에 없는 등급은 빠집니다. 변종은 원본 등급에 포함됩니다.
///
/// # Arguments
/// - `pool`: 낚시터에서 나올 수 있는 어종 (변종 포함)
pub fn grade_odds_ppm(pool: &[Species], rod_level: u32, rules: &CatchRules) -> Vec<(Grade, u64)> {
    let base: Vec<&Species> = pool.iter().filter(|s| s.variant_of.is_none()).collect();
    let weights = grade_weights(&base, rod_level, rules);
    let total = u128::from(weights.iter().map(|(_, w)| *w).sum::<u64>());
    if total == 0 {
        return Vec::new();
    }
    weights
        .into_iter()
        .map(|(grade, weight)| {
            let ppm = u128::from(weight) * u128::from(PPM_SCALE) / total;
            (grade, u64::try_from(ppm).unwrap_or(PPM_SCALE))
        })
        .collect()
}

/// 낚싯대 단계에 따른 효과를 구합니다. 단계가 오를수록 덜 늘며 `max`에 가까워집니다.
fn rod_effect(rod_level: u32, half_level: u32, max: u64) -> u64 {
    let level = u128::from(rod_level);
    let denom = level + u128::from(half_level);
    if denom == 0 {
        return 0;
    }
    u64::try_from(u128::from(max) * level / denom).unwrap_or(max)
}

/// 길이 분포 계산에 쓰는 난수 단계 수
const LENGTH_STEPS: u64 = 10_000;

fn draw_grade(
    base: &[&Species],
    rod_level: u32,
    rules: &CatchRules,
    rng: &mut impl FishingRng,
) -> Result<Grade, FishingError> {
    let weights = grade_weights(base, rod_level, rules);
    let total: u64 = weights.iter().map(|(_, w)| *w).sum();
    if total == 0 {
        return Err(FishingError::NoSpecies);
    }
    let mut roll = rng.below(total);
    for (grade, weight) in weights {
        if roll < weight {
            return Ok(grade);
        }
        roll -= weight;
    }
    Err(FishingError::NoSpecies)
}

/// 낚시터에 있는 등급마다 낚싯대 보정을 더한 가중치를 구합니다.
fn grade_weights(base: &[&Species], rod_level: u32, rules: &CatchRules) -> Vec<(Grade, u64)> {
    let scale = i128::from(BPS_SCALE);
    let bonus = scale + i128::from(rules.rare_bonus_bps(rod_level));
    Grade::ALL
        .into_iter()
        .filter(|grade| base.iter().any(|s| s.grade == *grade && s.weight > 0))
        .map(|grade| {
            let weight = i128::from(rules.grade_weights[grade.index()]);
            let weight = if grade >= Grade::Rare {
                weight * bonus / scale
            } else {
                weight
            };
            (grade, u64::try_from(weight).unwrap_or(u64::from(u32::MAX)))
        })
        .filter(|(_, weight)| *weight > 0)
        .collect()
}

fn pick_weighted<'a>(species: &[&'a Species], rng: &mut impl FishingRng) -> Option<&'a Species> {
    let total: u64 = species.iter().map(|s| u64::from(s.weight)).sum();
    if total == 0 {
        return None;
    }
    let mut roll = rng.below(total);
    for s in species {
        let weight = u64::from(s.weight);
        if roll < weight {
            return Some(s);
        }
        roll -= weight;
    }
    None
}

/// 길이 = 최소 + (최대 - 최소) × u^k (u는 0~1 균등)
fn draw_length(min: i32, max: i32, exponent: u32, rng: &mut impl FishingRng) -> i32 {
    let span = i128::from(max) - i128::from(min);
    let u = i128::from(rng.below(LENGTH_STEPS + 1));
    let exponent = exponent.clamp(1, MAX_LENGTH_EXPONENT);
    let offset = span * u.pow(exponent) / i128::from(LENGTH_STEPS).pow(exponent);
    i32::try_from(i128::from(min) + offset).unwrap_or(max)
}

/// splitmix64
fn day_hash(day_number: i64) -> u64 {
    let mut z = day_number
        .cast_unsigned()
        .wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{CAST_TIMING, CATCH_RULES, GRADE_VALUES};

    const ALICE: UserId = UserId(1);

    /// 정해 둔 값을 차례로 돌려주고, 다 쓰면 0을 돌려줍니다.
    struct SeqRng(Vec<u64>);

    impl FishingRng for SeqRng {
        fn below(&mut self, n: u64) -> u64 {
            if self.0.is_empty() {
                0
            } else {
                self.0.remove(0).min(n - 1)
            }
        }
    }

    /// 간단한 선형 합동 난수
    struct Lcg(u64);

    impl FishingRng for Lcg {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 11) % n
        }
    }

    fn species(id: i64, grade: Grade) -> Species {
        Species {
            id: SpeciesId(id),
            grade,
            min_length: 100,
            max_length: 500,
            price_per_cm_milli: 1_000,
            weight: 1,
            length_exponent: None,
            variant_of: None,
            is_junk: false,
            steals: false,
        }
    }

    fn at(ms: i64) -> DateTime<Utc> {
        DateTime::from_timestamp_millis(1_800_000_000_000 + ms).unwrap()
    }

    #[test]
    fn grade_keys_round_trip() {
        for grade in Grade::ALL {
            assert_eq!(Grade::from_key(grade.key()), Some(grade));
            assert_eq!(Grade::from_index(grade.index()), Some(grade));
        }
        assert_eq!(Grade::from_key("legend"), None);
    }

    #[test]
    fn rejects_invalid_rules_and_empty_pool() {
        let rules = CatchRules {
            length_exponent: 0,
            ..CATCH_RULES
        };
        let pool = [species(1, Grade::Common)];
        assert_eq!(
            draw_catch(&pool, 0, &rules, &mut SeqRng(vec![])),
            Err(FishingError::InvalidRules)
        );
        assert_eq!(
            draw_catch(&[], 0, &CATCH_RULES, &mut SeqRng(vec![])),
            Err(FishingError::NoSpecies)
        );
    }

    #[test]
    fn draws_only_grades_present_in_pool() {
        let pool = [species(1, Grade::Epic)];
        let mut rng = Lcg(7);
        for _ in 0..100 {
            let catch = draw_catch(&pool, 0, &CATCH_RULES, &mut rng).unwrap();
            assert_eq!(catch.grade, Grade::Epic);
        }
    }

    #[test]
    fn grade_roll_follows_weights() {
        let pool = [species(1, Grade::Common), species(2, Grade::Uncommon)];
        let common = u64::from(CATCH_RULES.grade_weights[0]);
        let first = draw_catch(&pool, 0, &CATCH_RULES, &mut SeqRng(vec![common - 1]));
        assert_eq!(first.unwrap().species, SpeciesId(1));
        let second = draw_catch(&pool, 0, &CATCH_RULES, &mut SeqRng(vec![common]));
        assert_eq!(second.unwrap().species, SpeciesId(2));
    }

    #[test]
    fn rod_level_raises_rare_share() {
        let pool = [species(1, Grade::Common), species(2, Grade::Rare)];
        let count_rare = |level| {
            let mut rng = Lcg(42);
            (0..20_000)
                .filter(|_| {
                    draw_catch(&pool, level, &CATCH_RULES, &mut rng)
                        .unwrap()
                        .grade
                        == Grade::Rare
                })
                .count()
        };
        assert!(count_rare(10) > count_rare(0));
    }

    #[test]
    fn grade_odds_follow_weights_and_pool() {
        let pool: Vec<Species> = Grade::ALL
            .into_iter()
            .enumerate()
            .map(|(i, grade)| species(i as i64 + 1, grade))
            .collect();
        let odds = grade_odds_ppm(&pool, 0, &CATCH_RULES);
        assert_eq!(odds.len(), GRADE_COUNT);
        assert_eq!(odds[0], (Grade::Common, 628_564));
        assert_eq!(odds[5], (Grade::Mythic, 250));
        let total: u64 = odds.iter().map(|(_, ppm)| *ppm).sum();
        assert!(total <= PPM_SCALE && total > PPM_SCALE - 10);

        let boosted = grade_odds_ppm(&pool, 10, &CATCH_RULES);
        assert!(boosted[2].1 > odds[2].1);
        assert!(boosted[0].1 < odds[0].1);

        let partial = [species(1, Grade::Common), species(2, Grade::Rare)];
        let odds = grade_odds_ppm(&partial, 0, &CATCH_RULES);
        assert_eq!(odds, vec![(Grade::Common, 926_280), (Grade::Rare, 73_719)]);
        assert!(grade_odds_ppm(&[], 0, &CATCH_RULES).is_empty());
    }

    #[test]
    fn variant_replaces_original_on_roll() {
        let original = species(1, Grade::Common);
        let variant = Species {
            id: SpeciesId(9),
            grade: Grade::Uncommon,
            variant_of: Some(SpeciesId(1)),
            ..original
        };
        let pool = [original, variant];
        // 순서: 등급, 어종, 변종 확률, 변종 선택, 길이
        let caught = draw_catch(&pool, 0, &CATCH_RULES, &mut SeqRng(vec![0, 0, 0]));
        assert_eq!(caught.unwrap().species, SpeciesId(9));
        let missed = draw_catch(&pool, 0, &CATCH_RULES, &mut SeqRng(vec![0, 0, 9_999]));
        assert_eq!(missed.unwrap().species, SpeciesId(1));
    }

    #[test]
    fn variants_alone_are_not_drawn() {
        let variant = Species {
            variant_of: Some(SpeciesId(1)),
            ..species(9, Grade::Rare)
        };
        assert_eq!(
            draw_catch(&[variant], 0, &CATCH_RULES, &mut SeqRng(vec![])),
            Err(FishingError::NoSpecies)
        );
    }

    #[test]
    fn length_stays_in_range_and_skews_small() {
        let pool = [species(1, Grade::Common)];
        let mut rng = Lcg(3);
        let lengths: Vec<i32> = (0..10_000)
            .map(|_| draw_catch(&pool, 0, &CATCH_RULES, &mut rng).unwrap().length)
            .collect();
        assert!(lengths.iter().all(|l| (100..=500).contains(l)));
        let small = lengths.iter().filter(|l| **l < 180).count();
        let large = lengths.iter().filter(|l| **l >= 420).count();
        // 지수 2에서 아래 20%는 약 44.7%, 위 20%는 약 10.6%입니다.
        assert!((4_200..4_750).contains(&small), "small = {small}");
        assert!((900..1_250).contains(&large), "large = {large}");
    }

    #[test]
    fn length_extremes() {
        let pool = [species(1, Grade::Common)];
        let min = draw_catch(&pool, 0, &CATCH_RULES, &mut SeqRng(vec![0, 0, 0]));
        assert_eq!(min.unwrap().length, 100);
        let max = draw_catch(&pool, 0, &CATCH_RULES, &mut SeqRng(vec![0, 0, 10_000]));
        assert_eq!(max.unwrap().length, 500);
    }

    #[test]
    fn value_doubles_per_cm_at_max_length() {
        let fish = species(1, Grade::Common);
        // 1톨/cm: 10cm(최소) = 10톨, 50cm(최대) = 50 × 2 = 100톨
        assert_eq!(fish_value(&fish, 100, 10_000), Some(10));
        assert_eq!(fish_value(&fish, 500, 10_000), Some(100));
        assert_eq!(fish_value(&fish, 300, 10_000), Some(45));
        let fixed = Species {
            max_length: 100,
            ..fish
        };
        assert_eq!(fish_value(&fixed, 100, 10_000), Some(10));
    }

    #[test]
    fn price_scale_multiplies_value() {
        let fish = species(1, Grade::Common);
        assert_eq!(fish_value(&fish, 500, 5_000), Some(50));
        assert_eq!(fish_value(&fish, 300, 5_000), Some(22));
        assert_eq!(fish_value(&fish, 500, 20_000), Some(200));
        assert_eq!(fish_value(&fish, 500, 0), Some(0));
    }

    #[test]
    fn first_catch_bonus_skips_junk() {
        let fish = species(1, Grade::Rare);
        assert_eq!(first_catch_bonus(&fish, &GRADE_VALUES, 5), 200);
        let junk = Species {
            is_junk: true,
            ..fish
        };
        assert_eq!(first_catch_bonus(&junk, &GRADE_VALUES, 5), 0);
        let thief = Species {
            steals: true,
            ..fish
        };
        assert_eq!(first_catch_bonus(&thief, &GRADE_VALUES, 5), 0);
    }

    #[test]
    fn reel_judgment() {
        let timing = CastTiming {
            bite_at: at(5_000),
            shown_at: None,
            window_ms: 2_000,
            expires_at: at(12_000),
        };
        assert_eq!(judge_reel(&timing, at(6_000)), ReelOutcome::TooEarly);
        assert_eq!(judge_reel(&timing, at(12_001)), ReelOutcome::Missed);

        let shown = CastTiming {
            shown_at: Some(at(5_500)),
            ..timing
        };
        assert_eq!(judge_reel(&shown, at(5_400)), ReelOutcome::TooEarly);
        assert_eq!(judge_reel(&shown, at(5_500)), ReelOutcome::Caught);
        assert_eq!(judge_reel(&shown, at(7_500)), ReelOutcome::Caught);
        assert_eq!(judge_reel(&shown, at(7_501)), ReelOutcome::Missed);
    }

    #[test]
    fn timing_uses_rod_level_and_grace() {
        let timing = cast_timing(at(0), 4_000, 3, &CAST_TIMING);
        assert_eq!(timing.bite_at, at(4_000));
        assert_eq!(timing.window_ms, 2_300);
        assert_eq!(timing.expires_at, at(4_000 + 2_300 + 5_000));
        assert_eq!(shown_at(&timing, at(1_000)), at(4_000));
        assert_eq!(shown_at(&timing, at(4_200)), at(4_200));
    }

    #[test]
    fn wait_is_within_range() {
        let mut rng = Lcg(1);
        for _ in 0..1_000 {
            let wait = draw_wait_ms(&CAST_TIMING, 0, &mut rng);
            assert!((3_000..=10_000).contains(&wait));
        }
    }

    #[test]
    fn rod_effects_slow_down_and_stay_below_max() {
        let bonus = |level| CATCH_RULES.rare_bonus_bps(level);
        assert_eq!(bonus(0), 0);
        assert_eq!(bonus(10), 5_000);
        assert_eq!(bonus(30), 10_000);
        assert!(bonus(31) - bonus(30) < bonus(11) - bonus(10));
        assert!(bonus(1_000_000) < u64::from(CATCH_RULES.rod_rare_max_bps));
        assert_eq!(CATCH_RULES.length_reroll_bps(0), 0);
        assert_eq!(CATCH_RULES.length_reroll_bps(30), 1_500);
    }

    #[test]
    fn rod_shortens_wait_down_to_floor_and_caps_window() {
        assert_eq!(CAST_TIMING.wait_range_for(0), (3_000, 10_000));
        assert_eq!(CAST_TIMING.wait_range_for(30), (2_000, 9_000));
        let (min, max) = CAST_TIMING.wait_range_for(u32::MAX);
        assert!((1_000..2_000).contains(&min) && max > min);
        let rules = CastTimingRules {
            wait_max_ms: 3_000,
            ..CAST_TIMING
        };
        assert_eq!(rules.wait_range_for(u32::MAX).0, 1_001);
        assert_eq!(CAST_TIMING.window_for(10), 3_000);
        assert_eq!(CAST_TIMING.window_for(1_000), 8_000);
    }

    #[test]
    fn rod_level_rerolls_length_to_keep_the_longer() {
        let pool = [species(1, Grade::Common)];
        let rules = CatchRules {
            rod_length_max_bps: 10_000,
            rod_half_level: 1,
            ..CATCH_RULES
        };
        let mut rng = SeqRng(vec![0, 0, 0, 0, 10_000]);
        let catch = draw_catch(&pool, 1_000_000, &rules, &mut rng).unwrap();
        assert_eq!(catch.length, 500);
    }

    #[test]
    fn todays_fish_never_repeats_consecutive_days() {
        let start = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        for n in 2..6 {
            let candidates: Vec<SpeciesId> = (1..=n).map(SpeciesId).collect();
            let picks: Vec<SpeciesId> = (0..400)
                .map(|d| todays_fish(start + TimeDelta::days(d), &candidates).unwrap())
                .collect();
            assert!(picks.windows(2).all(|w| w[0] != w[1]), "n = {n}");
            assert!(picks.iter().all(|p| candidates.contains(p)));
        }
    }

    #[test]
    fn todays_fish_is_stable_and_handles_small_lists() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let candidates = [SpeciesId(3), SpeciesId(5), SpeciesId(8)];
        assert_eq!(todays_fish(day, &candidates), todays_fish(day, &candidates));
        assert_eq!(todays_fish(day, &[]), None);
        assert_eq!(todays_fish(day, &[SpeciesId(4)]), Some(SpeciesId(4)));
    }

    #[test]
    fn candidates_exclude_variants_junk_and_high_grades() {
        let pool = [
            species(1, Grade::Common),
            species(2, Grade::Epic),
            Species {
                is_junk: true,
                ..species(3, Grade::Common)
            },
            Species {
                variant_of: Some(SpeciesId(1)),
                ..species(4, Grade::Uncommon)
            },
            species(5, Grade::Rare),
            Species {
                steals: true,
                ..species(6, Grade::Common)
            },
        ];
        assert_eq!(
            todays_fish_candidates(&pool),
            vec![SpeciesId(1), SpeciesId(5)]
        );
    }

    #[test]
    fn reward_adds_amount() {
        let entry = reward(ALICE, 100, 5).unwrap().unwrap();
        assert_eq!(entry.amount, 100);
        assert_eq!(entry.balance_after, 105);
        assert_eq!(entry.reason, LedgerReason::FishingReward);
        assert_eq!(reward(ALICE, 0, 5), Ok(None));
        assert_eq!(
            reward(ALICE, 1, i64::MAX),
            Err(RewardError::BalanceOverflow)
        );
    }

    #[test]
    fn steal_takes_at_most_the_balance() {
        let entry = steal(ALICE, 300, 1_000).unwrap();
        assert_eq!(entry.amount, -300);
        assert_eq!(entry.balance_after, 700);
        assert_eq!(entry.reason, LedgerReason::FishTheft);

        let entry = steal(ALICE, 300, 120).unwrap();
        assert_eq!(entry.amount, -120);
        assert_eq!(entry.balance_after, 0);

        assert_eq!(steal(ALICE, 300, 0), None);
        assert_eq!(steal(ALICE, 0, 500), None);
    }
}
