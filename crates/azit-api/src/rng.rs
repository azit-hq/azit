use rand::rngs::StdRng;
use rand::{RngExt, make_rng};

use azit_core::checkin::CheckinRng;
use azit_core::coinflip::{CoinSide, CoinflipRng};
use azit_core::fishing::FishingRng;
use azit_core::game::BPS_SCALE;

/// OS 엔트로피로 시드한 CSPRNG
pub struct OsSeededRng(StdRng);

impl OsSeededRng {
    pub fn new() -> Self {
        Self(make_rng())
    }
}

impl CoinflipRng for OsSeededRng {
    fn flip(&mut self) -> CoinSide {
        if self.0.random::<bool>() {
            CoinSide::Heads
        } else {
            CoinSide::Tails
        }
    }

    fn loss_divisor(&mut self, max: u32) -> u32 {
        self.0.random_range(1..=max.max(1))
    }
}

impl CheckinRng for OsSeededRng {
    fn chance(&mut self, bps: u32) -> bool {
        self.0.random_range(0..BPS_SCALE) < i64::from(bps)
    }

    fn roll(&mut self, min: i64, max: i64) -> i64 {
        self.0.random_range(min..=max.max(min))
    }
}

impl FishingRng for OsSeededRng {
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.0.random_range(0..n) }
    }

    fn chance(&mut self, bps: u32) -> bool {
        self.0.random_range(0..BPS_SCALE) < i64::from(bps)
    }
}
