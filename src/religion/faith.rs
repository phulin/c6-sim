use serde::{Deserialize, Serialize};

/// Faith balance in increments of 1/6400 Faith. This represents both stock's
/// increments of 1/256 Faith and authored or legacy hundredths exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaithBalance(i64);

impl FaithBalance {
    const MIN: i64 = i32::MIN as i64 * 64;
    const MAX: i64 = i32::MAX as i64 * 64;
    const STOCK_MIN: i64 = i32::MIN as i64 * 25;
    const STOCK_MAX: i64 = i32::MAX as i64 * 25;

    pub const fn from_hundredths(amount: i32) -> Self {
        Self(amount as i64 * 64)
    }

    pub const fn from_raw_q8(amount: i32) -> Self {
        Self(amount as i64 * 25)
    }

    pub const fn hundredths(self) -> i32 {
        (self.0 / 64) as i32
    }

    pub const fn raw_q8(self) -> i64 {
        self.0 / 25
    }

    pub(crate) fn set_projected_hundredths(&mut self, amount: i32) {
        self.0 = (Self::from_hundredths(amount).0 + self.0 % 64).clamp(Self::MIN, Self::MAX);
    }

    pub(crate) const fn can_afford(self, cost: i32) -> bool {
        self.0 >= Self::from_hundredths(cost).0
    }

    pub(crate) fn add_hundredths(&mut self, amount: i32) {
        self.0 = (self.0 + Self::from_hundredths(amount).0).clamp(Self::MIN, Self::MAX);
    }

    pub(crate) fn credit(&mut self, ruleset_id: &str, amount: i32) {
        if ruleset_id == crate::content::STOCK_RULESET_ID {
            self.add_stock_q8(crate::model::stock_q8_from_cents(i64::from(amount)));
        } else {
            self.add_hundredths(amount);
        }
    }

    pub(crate) fn add_stock_q8(&mut self, amount: i64) {
        let amount = amount.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
        self.0 += amount * 25;
        self.normalize_stock();
    }

    pub(crate) fn normalize_stock(&mut self) {
        self.0 = self.0.clamp(Self::STOCK_MIN, Self::STOCK_MAX);
    }

    pub(crate) fn spend(&mut self, cost: i32) {
        self.0 = (self.0 - Self::from_hundredths(cost).0).clamp(Self::MIN, Self::MAX);
    }

    pub(crate) fn floor_at_zero(&mut self) {
        self.0 = self.0.max(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_hundredths_and_native_balances_round_trip() {
        let authored = FaithBalance::from_hundredths(3701);
        let stock = FaithBalance::from_raw_q8(37 * 256 + 1);
        assert_eq!(serde_json::to_string(&authored).unwrap(), "3701");
        let encoded = serde_json::to_string(&stock).unwrap();
        assert_eq!(
            serde_json::from_str::<FaithBalance>(&encoded).unwrap(),
            stock
        );
        assert_eq!(
            serde_json::from_str::<FaithBalance>("3701").unwrap(),
            authored
        );
        assert_eq!(stock.hundredths(), 3700);
    }

    #[test]
    fn stock_credit_saturates_and_whole_cost_preserves_fraction() {
        let price = 3700;
        let mut balance = FaithBalance::from_raw_q8(37 * 256 - 1);
        assert!(!balance.can_afford(price));
        balance.add_stock_q8(1);
        assert!(balance.can_afford(price));
        balance.add_stock_q8(1);
        balance.spend(price);
        assert_eq!(balance.raw_q8(), 1);

        balance.add_stock_q8(i64::from(i32::MAX));
        balance.add_stock_q8(1);
        assert_eq!(balance.raw_q8(), i64::from(i32::MAX));
        balance.add_stock_q8(-i64::from(i32::MAX));
        balance.add_stock_q8(-1);
        assert_eq!(balance.raw_q8(), -1);
        balance.add_stock_q8(i64::from(i32::MIN));
        assert_eq!(balance.raw_q8(), i64::from(i32::MIN));
    }
}

impl From<i32> for FaithBalance {
    fn from(amount: i32) -> Self {
        Self::from_hundredths(amount)
    }
}

impl Serialize for FaithBalance {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0 % 64 == 0 {
            return serializer.serialize_i32(self.hundredths());
        }
        #[derive(Serialize)]
        struct SavedFaith {
            units: i64,
        }
        SavedFaith { units: self.0 }.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for FaithBalance {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum SavedFaith {
            Exact { units: i64 },
            Hundredths(i32),
        }
        match SavedFaith::deserialize(deserializer)? {
            SavedFaith::Hundredths(amount) => Ok(Self::from_hundredths(amount)),
            SavedFaith::Exact { units } if (Self::MIN..=Self::MAX).contains(&units) => {
                Ok(Self(units))
            }
            SavedFaith::Exact { .. } => Err(serde::de::Error::custom("Faith balance out of range")),
        }
    }
}
