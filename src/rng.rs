use serde::{Deserialize, Serialize};

pub(crate) fn mix_u64(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Algorithm {
    SplitMix64,
    StockGameplay,
}

/// A portable, reproducible stream. The algorithm is fixed at construction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedRng", into = "SavedRng")]
pub struct Rng {
    pub state: u64,
    algorithm: Algorithm,
}

// Keep existing snapshots readable and prevent old readers from treating a
// stock gameplay state as SplitMix64.
#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum SavedRng {
    StockGameplay { native_state: u32 },
    SplitMix64 { state: u64 },
}

impl From<SavedRng> for Rng {
    fn from(saved: SavedRng) -> Self {
        match saved {
            SavedRng::SplitMix64 { state } => Self::new(state),
            SavedRng::StockGameplay { native_state } => {
                Self::stock_gameplay(u64::from(native_state))
            }
        }
    }
}

impl From<Rng> for SavedRng {
    fn from(rng: Rng) -> Self {
        match rng.algorithm {
            Algorithm::SplitMix64 => Self::SplitMix64 { state: rng.state },
            Algorithm::StockGameplay => Self::StockGameplay {
                native_state: rng.state as u32,
            },
        }
    }
}

impl Rng {
    /// Simulator SplitMix64 stream used for maps and policies.
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed,
            algorithm: Algorithm::SplitMix64,
        }
    }

    /// Stock synchronous gameplay stream seeded with the low 32 bits of the
    /// effective Game Random Seed, including when that seed is zero.
    pub fn stock_gameplay(seed: u64) -> Self {
        Self {
            state: u64::from(seed as u32),
            algorithm: Algorithm::StockGameplay,
        }
    }

    fn next_stock_state(&mut self) -> u32 {
        let next = (self.state as u32)
            .wrapping_mul(0x41c64e6d)
            .wrapping_add(0x3039);
        self.state = u64::from(next);
        next
    }

    /// Native bounded draw. Every bound, including zero and one, advances the state.
    fn stock_below(&mut self, upper: u16) -> u32 {
        ((self.next_stock_state() >> 16) * u32::from(upper)) >> 16
    }

    /// Use a native 16-bit bound, consuming a draw even when narrowed to zero.
    pub(crate) fn native_below(&mut self, upper: u16) -> u32 {
        match self.algorithm {
            Algorithm::StockGameplay => self.stock_below(upper),
            Algorithm::SplitMix64 if upper == 0 => {
                self.next_u64();
                0
            }
            Algorithm::SplitMix64 => self.below(u32::from(upper)).unwrap(),
        }
    }

    /// Advance once. A stock stream yields its new 32-bit state widened to u64.
    pub fn next_u64(&mut self) -> u64 {
        match self.algorithm {
            Algorithm::SplitMix64 => {
                self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
                mix_u64(self.state)
            }
            Algorithm::StockGameplay => u64::from(self.next_stock_state()),
        }
    }

    /// Draw an index or ticket. An empty range consumes no state.
    pub fn below(&mut self, upper: u32) -> Option<u32> {
        self.below_u64(u64::from(upper)).map(|draw| draw as u32)
    }

    pub(crate) fn below_u64(&mut self, upper: u64) -> Option<u64> {
        if upper == 0 {
            return None;
        }
        if self.algorithm == Algorithm::StockGameplay {
            if let Ok(upper) = u16::try_from(upper) {
                return Some(u64::from(self.stock_below(upper)));
            }
            // Simulator extension for custom maps and weighted pools beyond
            // the native bound. Scale the full state without narrowing the bound.
            let high = u64::from(self.next_stock_state());
            if upper <= u64::from(u32::MAX) {
                return Some((high * upper) >> 32);
            }
            let draw = (high << 32) | u64::from(self.next_stock_state());
            return Some(((u128::from(draw) * u128::from(upper)) >> 64) as u64);
        }
        let threshold = upper.wrapping_neg() % upper;
        loop {
            let x = self.next_u64();
            if x >= threshold {
                return Some(x % upper);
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
        // Retain the original SplitMix64 offsets for map and policy streams.
        root.next_u64();
        Self {
            gameplay: Rng::stock_gameplay(seed),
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
        let mut original = Rng::new(42);
        original.next_u64();
        assert_eq!(b.map.state, original.next_u64());
        assert_eq!(b.policy.state, original.next_u64());
    }

    #[test]
    fn stock_gameplay_matches_native_states_and_bounds() {
        let mut rng = Rng::stock_gameplay(591941);
        for _ in 0..601 {
            rng.below(1).unwrap();
        }
        assert_eq!(rng.state, 3017048674);
        for (bound, expected, state) in [
            (29, 1, 184651763),
            (27, 5, 846759088),
            (10, 5, 2245938985),
            (5000, 1845, 1585210030),
            (1, 0, 2711304271),
        ] {
            assert_eq!(rng.below(bound), Some(expected));
            assert_eq!(rng.state, state);
        }
    }

    #[test]
    fn stock_gameplay_distinguishes_empty_selection_and_native_zero() {
        let mut rng = Rng::stock_gameplay(0);
        assert_eq!(rng.below(0), None);
        assert_eq!(rng.state, 0);
        assert_eq!(rng.stock_below(0), 0);
        assert_eq!(rng.state, 0x3039);
        assert_eq!(rng.below(1), Some(0));
        assert_eq!(rng.state, 0xd3dc167e);
        assert_eq!(Rng::stock_gameplay(u64::MAX).state, u64::from(u32::MAX));
        assert_eq!(Rng::stock_gameplay(1 << 32).state, 0);
    }

    #[test]
    fn stock_gameplay_expands_custom_bounds_without_truncation() {
        let mut rng = Rng::stock_gameplay(0);
        assert_eq!(rng.below(1 << 16), Some(0));
        assert_eq!(rng.below(100_000), Some(82_757));
        assert_eq!(rng.state, 0xd3dc167e);
        assert_eq!(rng.below_u64(5_000_000_000), Some(3_262_035_809));
        assert_eq!(rng.state, 0xd6651c2c);
    }

    #[test]
    fn saved_algorithm_and_state_determine_continuation() {
        let mut original = Rng::stock_gameplay(42);
        original.below(12);
        let saved = serde_json::to_value(&original).unwrap();
        assert_eq!(saved, serde_json::json!({ "native_state": original.state }));
        let mut restored: Rng = serde_json::from_value(saved).unwrap();
        for bound in [1, 5000, 0, 29] {
            assert_eq!(original.below(bound), restored.below(bound));
        }
        assert_eq!(original, restored);
        let legacy = serde_json::json!({ "state": 42 });
        let mut restored: Rng = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(serde_json::to_value(&restored).unwrap(), legacy);
        assert_eq!(restored.below(12), Some(1));
        assert!(
            serde_json::from_value::<Rng>(serde_json::json!({ "native_state": 1u64 << 32 }))
                .is_err()
        );
    }
}
