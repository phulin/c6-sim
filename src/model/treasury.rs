use serde::{Deserialize, Deserializer, Serialize, Serializer};

const TICKS_PER_CENT: i64 = 64;
const TICKS_PER_Q8: i64 = 25;
const TICKS_PER_GOLD: i64 = 6_400;
const MIN_STOCK_TICKS: i64 = i32::MIN as i64 * TICKS_PER_Q8;
const MAX_STOCK_TICKS: i64 = i32::MAX as i64 * TICKS_PER_Q8;
pub(crate) const GOLD_Q8_SCALE: i32 = 256;

/// The treasury's authoritative signed balance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Treasury(Balance);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Balance {
    Cents(i32),
    // A common denominator keeps the balance exact when a legacy stock save
    // starts on a cent between two native Q8 values.
    Stock(i64),
}

impl Default for Treasury {
    fn default() -> Self {
        Self::from_cents(0)
    }
}

impl Treasury {
    pub const fn from_cents(cents: i32) -> Self {
        Self(Balance::Cents(cents))
    }

    pub const fn from_stock_q8(raw: i32) -> Self {
        Self(Balance::Stock(raw as i64 * TICKS_PER_Q8))
    }

    /// Balance floored to the simulator's hundredth-Gold interface.
    /// Comparing this to a whole price is equivalent to flooring in whole Gold.
    pub fn cents(self) -> i32 {
        match self.0 {
            Balance::Cents(cents) => cents,
            Balance::Stock(ticks) => ticks.div_euclid(TICKS_PER_CENT) as i32,
        }
    }

    pub fn floor_whole(self) -> i32 {
        self.ticks().div_euclid(TICKS_PER_GOLD) as i32
    }

    pub(crate) fn raw_stock_q8(self) -> i64 {
        self.ticks().div_euclid(TICKS_PER_Q8)
    }

    pub(crate) fn spendable_cents(self) -> i32 {
        match self.0 {
            Balance::Cents(cents) => cents,
            Balance::Stock(_) => self.floor_whole() * 100,
        }
    }

    pub(crate) fn use_stock_precision(&mut self) {
        self.0 = Balance::Stock(self.ticks().clamp(MIN_STOCK_TICKS, MAX_STOCK_TICKS));
    }

    /// Set an exact hundredth-Gold amount at an authored input boundary.
    pub fn set_cents(&mut self, cents: i32) {
        self.set_ticks(i64::from(cents) * TICKS_PER_CENT);
    }

    pub fn add_cents(&mut self, cents: i64) {
        self.set_ticks(
            self.ticks()
                .saturating_add(cents.saturating_mul(TICKS_PER_CENT)),
        );
    }

    pub(crate) fn spend_cents(&mut self, cents: i32) {
        self.add_cents(-i64::from(cents));
    }

    pub(crate) fn can_add_cents(self, cents: i32) -> bool {
        let ticks = self.ticks() + i64::from(cents) * TICKS_PER_CENT;
        match self.0 {
            Balance::Cents(_) => i32::try_from(ticks / TICKS_PER_CENT).is_ok(),
            Balance::Stock(_) => (MIN_STOCK_TICKS..=MAX_STOCK_TICKS).contains(&ticks),
        }
    }

    pub(crate) fn exceeds_cents(self, cents: i32) -> bool {
        self.ticks() > i64::from(cents) * TICKS_PER_CENT
    }

    pub(crate) fn add_yield_cents(&mut self, cents: i64) {
        match self.0 {
            Balance::Cents(_) => self.add_cents(cents),
            Balance::Stock(_) => self.add_stock_q8(stock_q8_from_cents(cents)),
        }
    }

    pub(crate) fn credit_balance_percent(&mut self, percent: i32) {
        match self.0 {
            Balance::Cents(cents) => {
                let credit = i64::from(cents) * i64::from(percent) / 100;
                self.add_cents(credit);
            }
            Balance::Stock(ticks) => {
                let credit =
                    i128::from(ticks) * i128::from(percent) / i128::from(TICKS_PER_Q8 * 100);
                self.add_stock_q8(credit as i64);
            }
        }
    }

    pub(crate) fn add_stock_q8(&mut self, raw: i64) {
        self.0 = Balance::Stock(
            self.ticks()
                .saturating_add(raw.saturating_mul(TICKS_PER_Q8))
                .clamp(MIN_STOCK_TICKS, MAX_STOCK_TICKS),
        );
    }

    pub(crate) fn shortfall_cents(self) -> u32 {
        self.ticks()
            .min(0)
            .unsigned_abs()
            .div_ceil(TICKS_PER_CENT as u64) as u32
    }

    fn set_ticks(&mut self, ticks: i64) {
        self.0 = match self.0 {
            Balance::Cents(_) => Balance::Cents(
                (ticks / TICKS_PER_CENT).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            ),
            Balance::Stock(_) => Balance::Stock(ticks.clamp(MIN_STOCK_TICKS, MAX_STOCK_TICKS)),
        };
    }

    fn ticks(self) -> i64 {
        match self.0 {
            Balance::Cents(cents) => i64::from(cents) * TICKS_PER_CENT,
            Balance::Stock(ticks) => ticks,
        }
    }
}

pub(crate) fn stock_q8_from_cents(cents: i64) -> i64 {
    cents.saturating_mul(i64::from(GOLD_Q8_SCALE)) / 100
}

pub(crate) fn stock_q8_to_cents(raw: i32) -> i32 {
    (i64::from(raw) * 100 / i64::from(GOLD_Q8_SCALE)) as i32
}

#[derive(Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
enum SavedTreasury {
    Cents(i32),
    Exact { stock_ticks: i64 },
}

impl Serialize for Treasury {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let ticks = self.ticks();
        if ticks % TICKS_PER_CENT == 0 {
            SavedTreasury::Cents(self.cents())
        } else {
            SavedTreasury::Exact { stock_ticks: ticks }
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Treasury {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match SavedTreasury::deserialize(deserializer)? {
            SavedTreasury::Cents(cents) => Ok(Self::from_cents(cents)),
            SavedTreasury::Exact { stock_ticks }
                if (MIN_STOCK_TICKS..=MAX_STOCK_TICKS).contains(&stock_ticks) =>
            {
                Ok(Self(Balance::Stock(stock_ticks)))
            }
            SavedTreasury::Exact { .. } => Err(serde::de::Error::custom(
                "stock treasury exceeds signed Q8 range",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_sub_cent_credits_survive_round_trip_and_whole_transfers() {
        let mut treasury: Treasury = serde_json::from_str("101").unwrap();
        treasury.use_stock_precision();
        assert_eq!(serde_json::to_string(&treasury).unwrap(), "101");

        for _ in 0..3 {
            treasury.add_stock_q8(1);
        }
        assert_eq!(treasury.cents(), 102);
        treasury.add_cents(-100);
        assert_eq!(treasury.floor_whole(), 0);
        assert_eq!(treasury.ticks(), TICKS_PER_CENT + 3 * TICKS_PER_Q8);
        let snapshot = serde_json::to_string(&treasury).unwrap();
        treasury = serde_json::from_str(&snapshot).unwrap();
        treasury.add_cents(100);
        assert!(treasury.exceeds_cents(100));
        treasury.add_cents(-100);
        assert_eq!(serde_json::to_string(&treasury).unwrap(), snapshot);
    }

    #[test]
    fn stock_treasury_saturates_at_signed_q8_bounds() {
        let mut treasury = Treasury::from_stock_q8(i32::MAX - 1);
        treasury.add_stock_q8(i64::MAX);
        assert_eq!(treasury, Treasury::from_stock_q8(i32::MAX));
        treasury.add_stock_q8(i64::MIN);
        assert_eq!(treasury, Treasury::from_stock_q8(i32::MIN));

        let mut legacy = Treasury::from_cents(i32::MAX);
        legacy.use_stock_precision();
        assert_eq!(legacy, Treasury::from_stock_q8(i32::MAX));
    }
}
