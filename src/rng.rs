use serde::{Deserialize, Serialize};

pub(crate) fn mix_u64(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

/// SplitMix64: explicit portable, reproducible state, unrelated to the original game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rng {
    pub state: u64,
}
impl Rng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
        mix_u64(self.state)
    }
    /// Unbiased bounded draw; zero has no outcomes and consumes no state.
    pub fn below(&mut self, upper: u32) -> Option<u32> {
        if upper == 0 {
            return None;
        }
        let bound = u64::from(upper);
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let x = self.next_u64();
            if x >= threshold {
                return Some((x % bound) as u32);
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RngStreams {
    pub gameplay: Rng,
    pub map: Rng,
    pub policy: Rng,
}
impl RngStreams {
    pub fn new(seed: u64) -> Self {
        let mut root = Rng::new(seed);
        Self {
            gameplay: Rng::new(root.next_u64()),
            map: Rng::new(root.next_u64()),
            policy: Rng::new(root.next_u64()),
        }
    }

    /// Use the same map stream an otherwise identical game would derive from `map_seed`.
    pub fn with_map_seed(seed: u64, map_seed: Option<u64>) -> Self {
        let mut streams = Self::new(seed);
        if let Some(map_seed) = map_seed {
            streams.map = Self::new(map_seed).map;
        }
        streams
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reproducible_independent_streams() {
        let mut a = RngStreams::new(42);
        let mut b = a.clone();
        a.map.next_u64();
        assert_eq!(a.gameplay.next_u64(), b.gameplay.next_u64());
        assert_eq!(Rng::new(0).next_u64(), 0xe220a8397b1dcdaf);
        assert_eq!(a.policy.below(0), None);
    }
}
