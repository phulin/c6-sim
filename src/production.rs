//! Canonical city production investment and construction lifecycle.
//!
//! A selected target is an external policy decision; changing it never moves
//! another target's investment. Placed districts own their historical cost.
//! A unit type shares its work across formation ranks. The selected order
//! determines the resource quote, Production cost and deployed formation.
use crate::{
    ids::PlayerId,
    model::{Key, Production},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) mod district_projects;
mod lifecycle;
mod queue;
mod sites;
pub use lifecycle::*;
pub use queue::*;
pub use sites::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConstructionStatus {
    #[default]
    Complete,
    Placed,
}

/// Exact city work. Each lattice unit is 1/6400 Production, so both native
/// Q8 and authored hundredths can be stored without changing their value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProductionWork(i64);

impl ProductionWork {
    pub const ZERO: Self = Self(0);
    const MIN: i64 = i32::MIN as i64 * 64;
    const MAX: i64 = i32::MAX as i64 * 64;

    pub const fn from_hundredths(amount: i32) -> Self {
        Self(amount as i64 * 64)
    }

    pub fn from_raw_q8(raw_q8: i64) -> Self {
        Self(raw_q8.saturating_mul(25).clamp(Self::MIN, Self::MAX))
    }

    pub const fn hundredths(self) -> i32 {
        (self.0 / 64) as i32
    }

    pub const fn raw_q8(self) -> i64 {
        self.0 / 25
    }

    /// Quantize a decimal amount supplied by the city yield model to Q8.
    pub(crate) fn from_stock_source(amount: i32) -> Self {
        Self::from_raw_q8(Self::from_hundredths(amount).raw_q8())
    }

    /// Compatibility conversion for stored legacy work and display-based rate quotes.
    /// A hundredths amount may have originated in either precision.
    pub(crate) fn nearest_q8(self) -> i64 {
        (self.0 + 12 * self.0.signum()) / 25
    }

    fn saturating_add(self, other: Self) -> Self {
        Self((self.0 + other.0).clamp(Self::MIN, Self::MAX))
    }

    fn saturating_sub(self, other: Self) -> Self {
        Self((self.0 - other.0).clamp(Self::MIN, Self::MAX))
    }

    fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }
}

impl From<i32> for ProductionWork {
    fn from(amount: i32) -> Self {
        Self::from_hundredths(amount)
    }
}

impl PartialEq<i32> for ProductionWork {
    fn eq(&self, amount: &i32) -> bool {
        *self == Self::from_hundredths(*amount)
    }
}

impl Serialize for ProductionWork {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0 % 64 == 0 {
            return serializer.serialize_i32(self.hundredths());
        }
        #[derive(Serialize)]
        struct SavedWork {
            units: i64,
        }
        SavedWork { units: self.0 }.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ProductionWork {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum SavedWork {
            Exact { units: i64 },
            LegacyHundredths(i32),
        }
        match SavedWork::deserialize(deserializer)? {
            SavedWork::LegacyHundredths(amount) => Ok(Self::from_hundredths(amount)),
            SavedWork::Exact { units } if (Self::MIN..=Self::MAX).contains(&units) => {
                Ok(Self(units))
            }
            SavedWork::Exact { .. } => {
                Err(serde::de::Error::custom("Production work out of range"))
            }
        }
    }
}

/// The selected category earns work, while generic work caps new carry.
#[derive(Clone, Copy, Default)]
pub(crate) struct BuildProduction {
    pub(crate) category: ProductionWork,
    pub(crate) generic: ProductionWork,
}

impl BuildProduction {
    pub(crate) fn authored(amount: i32) -> Self {
        let amount = ProductionWork::from_hundredths(amount);
        Self {
            category: amount,
            generic: amount,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum WorkRate {
    Authored(i64),
    Stock(i64),
}

impl WorkRate {
    pub(crate) fn quote(self, hundredths: i32) -> i32 {
        match self {
            Self::Stock(256) => hundredths,
            _ => self.apply(hundredths.into()).hundredths(),
        }
    }

    pub(crate) fn apply(self, work: ProductionWork) -> ProductionWork {
        match self {
            Self::Authored(percent) => {
                crate::production_rules::production_amount(work.hundredths(), percent).into()
            }
            Self::Stock(factor) => ProductionWork::from_raw_q8(mul_q8(work.nearest_q8(), factor)),
        }
    }
}

pub(crate) fn mul_q8(left: i64, right: i64) -> i64 {
    (i128::from(left) * i128::from(right) / 256).clamp(i128::from(i64::MIN), i128::from(i64::MAX))
        as i64
}

pub(crate) fn percent_q8(percent: i64) -> i64 {
    (percent as f32 * 0.01 * 256.0) as i64
}

pub(crate) fn government_factor_q8(percent: i64) -> i64 {
    ((1.0 + percent as f32 * 0.01) * 256.0) as i64
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProductionBank {
    pub investments: Vec<ProductionInvestment>,
    pub overflow: ProductionWork,
    /// Lost Wonder work waiting for this city's next Production settlement.
    #[serde(default, skip_serializing_if = "ProductionWork::is_zero")]
    pub pending_wonder_salvage: ProductionWork,
    /// Future directives in execution order; the city's active order is separate.
    #[serde(default, skip_serializing_if = "ProductionQueue::is_empty")]
    pub queue: ProductionQueue,
    /// The original plot request of an explicitly placed native queue head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) explicit_wonder_front: Option<Production>,
    /// Native yields from the credits issued since the last owner build step.
    #[serde(
        default,
        skip_serializing_if = "district_projects::ConversionBank::is_empty"
    )]
    project_conversion: district_projects::ConversionBank,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProductionInvestment {
    pub item: Production,
    /// Unit rollover can leave signed work.
    pub invested: ProductionWork,
    /// Overflow earned by the credit that made this investment ready. A unit
    /// awaiting deployment releases it only when it actually completes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_overflow: Option<ProductionWork>,
    /// Historical payment from an authored investment using the previous lifecycle.
    pub upfront_resources: BTreeMap<Key, i32>,
    /// The payer of historical unit fuel awaiting its first positive work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_unit_carbon_payer: Option<PlayerId>,
    pub started_turn: u32,
}

impl ProductionInvestment {
    fn earned_overflow(&self, cost: ProductionWork) -> ProductionWork {
        self.completion_overflow
            .unwrap_or(self.invested.saturating_sub(cost))
    }
}

fn same_work_account(left: &Production, right: &Production) -> bool {
    match (left, right) {
        (Production::Unit(a), Production::Unit(b)) => a.kind == b.kind,
        _ => left == right,
    }
}

impl ProductionBank {
    pub fn investment(&self, item: &Production) -> Option<&ProductionInvestment> {
        self.investments
            .iter()
            .find(|entry| same_work_account(&entry.item, item))
    }

    pub(super) fn investment_mut(
        &mut self,
        item: &Production,
    ) -> Option<&mut ProductionInvestment> {
        self.investments
            .iter_mut()
            .find(|entry| same_work_account(&entry.item, item))
    }

    pub(crate) fn has_historical_payment(&self, item: &Production) -> bool {
        self.investment(item)
            .is_some_and(|entry| !entry.upfront_resources.is_empty())
    }

    pub fn invested(&self, item: &Production) -> i32 {
        self.exact_investment(item).hundredths()
    }

    pub fn exact_investment(&self, item: &Production) -> ProductionWork {
        self.investment(item)
            .map_or(ProductionWork::ZERO, |entry| entry.invested)
    }

    /// Credit an existing selected commitment, or unassigned overflow.
    /// Negative grants are rejected rather than destroying unrelated investment.
    pub fn credit(&mut self, selected: Option<&Production>, amount: i32) -> Result<(), String> {
        self.credit_exact(selected, amount.into())
    }

    pub(super) fn credit_exact(
        &mut self,
        selected: Option<&Production>,
        amount: ProductionWork,
    ) -> Result<(), String> {
        if amount < ProductionWork::ZERO {
            return Err("negative production credit".into());
        }
        if let Some(item) = selected {
            let entry = self
                .investment_mut(item)
                .ok_or("selected production has no investment")?;
            entry.invested = entry.invested.saturating_add(amount);
        } else {
            self.overflow = self.overflow.saturating_add(amount);
        }
        Ok(())
    }

    /// Apply a stock AddProgress credit. Only this credit's eligible base can
    /// carry over, even when previously banked work helped finish the item.
    pub(super) fn credit_work(
        &mut self,
        item: &Production,
        cost: ProductionWork,
        base: ProductionWork,
        overflow_eligible: ProductionWork,
        rate: WorkRate,
        credit_ready_order: bool,
    ) -> Result<(ProductionWork, ProductionWork), String> {
        let entry = self
            .investment(item)
            .ok_or("selected production has no investment")?;
        if entry.invested >= cost && !credit_ready_order {
            return Ok((ProductionWork::ZERO, ProductionWork::ZERO));
        }
        let remaining = cost
            .saturating_sub(entry.invested)
            .max(ProductionWork::ZERO);
        let carry = std::mem::take(&mut self.overflow);
        let total = match rate {
            WorkRate::Authored(_) => base.saturating_add(carry),
            WorkRate::Stock(_) => {
                ProductionWork::from_raw_q8(base.raw_q8().saturating_add(carry.nearest_q8()))
            }
        };
        let amount = rate.apply(total).max(ProductionWork::ZERO);
        let entry = self.investment_mut(item).unwrap();
        entry.invested = entry.invested.saturating_add(amount);
        entry.completion_overflow = (entry.invested >= cost).then(|| {
            base.min(overflow_eligible)
                .saturating_sub(remaining)
                .max(ProductionWork::ZERO)
        });
        Ok((amount, total))
    }

    pub(super) fn record_wonder_salvage(&mut self, invested: ProductionWork, owner_active: bool) {
        // First keep whole invested Production, then return half in hundredths.
        let amount = wonder_salvage(invested.hundredths());
        let bank = if owner_active {
            &mut self.overflow
        } else {
            &mut self.pending_wonder_salvage
        };
        *bank = bank.saturating_add(amount.into());
    }

    pub(super) fn release_wonder_salvage(&mut self) {
        self.overflow = self
            .overflow
            .saturating_add(std::mem::take(&mut self.pending_wonder_salvage));
    }

    /// Consume one completed copy and release its earned city overflow.
    pub fn complete(
        &mut self,
        item: &Production,
        cost: i32,
    ) -> Result<ProductionInvestment, String> {
        let entry = self.take_completed(item, cost.into())?;
        self.overflow = self
            .overflow
            .saturating_add(entry.earned_overflow(cost.into()));
        Ok(entry)
    }

    fn take_completed(
        &mut self,
        item: &Production,
        cost: ProductionWork,
    ) -> Result<ProductionInvestment, String> {
        if cost < ProductionWork::ZERO {
            return Err("negative production cost".into());
        }
        let index = self
            .investments
            .iter()
            .position(|entry| same_work_account(&entry.item, item))
            .ok_or("production investment missing")?;
        if self.investments[index].invested < cost {
            return Err("production investment insufficient".into());
        }
        Ok(self.investments.remove(index))
    }

    /// Discard only this target, for purchase/grant replacement or invalidation.
    pub fn remove(&mut self, item: &Production) -> Option<ProductionInvestment> {
        let index = self
            .investments
            .iter()
            .position(|entry| same_work_account(&entry.item, item))?;
        Some(self.investments.remove(index))
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.overflow < ProductionWork::ZERO {
            return Err("negative production overflow".into());
        }
        if self.pending_wonder_salvage < ProductionWork::ZERO {
            return Err("invalid pending Wonder salvage".into());
        }
        if !self.project_conversion.valid() {
            return Err("negative project conversion yield".into());
        }
        for (index, entry) in self.investments.iter().enumerate() {
            if entry.completion_overflow.is_some_and(|amount| {
                amount < ProductionWork::ZERO || entry.invested < ProductionWork::ZERO
            }) || (entry.invested < ProductionWork::ZERO
                && !matches!(entry.item, Production::Unit(_)))
                || entry.upfront_resources.values().any(|amount| *amount <= 0)
                || (entry.pending_unit_carbon_payer.is_some()
                    && (entry.invested > ProductionWork::ZERO
                        || !matches!(entry.item, Production::Unit(_))
                        || !entry
                            .upfront_resources
                            .keys()
                            .any(|key| crate::environment::is_carbon_fuel(key))))
            {
                return Err("invalid production investment amount".into());
            }
            if self.investments[..index]
                .iter()
                .any(|other| same_work_account(&other.item, &entry.item))
            {
                return Err("duplicate production investment".into());
            }
            if !matches!(entry.item, Production::Unit(_) | Production::Project(_))
                && !entry.upfront_resources.is_empty()
            {
                return Err("unexpected strategic acquisition payment".into());
            }
        }
        Ok(())
    }
}

fn wonder_salvage(invested: i32) -> i32 {
    invested.max(0) / 100 * 50
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{UnitFormation, UnitOrder},
        rules::{Ruleset, UnitDef, compiled_units::UnitTypeNames},
    };

    #[test]
    fn unit_work_account_matches_managed_and_imported_kinds_across_formations() {
        let names = |keys: &[&str]| {
            UnitTypeNames::new(&Ruleset {
                units: keys
                    .iter()
                    .map(|&key| (key.into(), UnitDef::default()))
                    .collect(),
                ..Ruleset::default()
            })
        };
        let local = names(&["scout", "warrior"]);
        let foreign = names(&["warrior", "warrior_replacement"]);
        let single = Production::Unit(UnitOrder::new(local.kind("warrior"), UnitFormation::Single));
        let corps = Production::Unit(UnitOrder::new(
            local.kind("warrior"),
            UnitFormation::CorpsOrFleet,
        ));
        let foreign_army = Production::Unit(UnitOrder::new(
            foreign.kind("warrior"),
            UnitFormation::ArmyOrArmada,
        ));
        let same_ordinal = Production::Unit(UnitOrder::new(
            foreign.kind("warrior_replacement"),
            UnitFormation::Single,
        ));
        assert_ne!(single, corps);

        let bank = ProductionBank {
            investments: vec![ProductionInvestment {
                item: single,
                invested: 123.into(),
                completion_overflow: None,
                upfront_resources: BTreeMap::new(),
                pending_unit_carbon_payer: None,
                started_turn: 0,
            }],
            ..Default::default()
        };
        assert_eq!(bank.invested(&corps), 123);
        assert_eq!(bank.invested(&foreign_army), 123);
        assert!(bank.investment(&same_ordinal).is_none());

        let saved = serde_json::to_string(&bank).unwrap();
        let mut imported: ProductionBank = serde_json::from_str(&saved).unwrap();
        imported.credit(Some(&corps), 7).unwrap();
        assert_eq!(
            imported
                .remove(&foreign_army)
                .unwrap()
                .invested
                .hundredths(),
            130
        );
    }

    #[test]
    fn carry_uses_precredit_work_and_both_unmodified_inputs() {
        let warrior = Production::Unit("warrior".into());
        let cost = 4_000;
        for (invested, base, eligible, prior, effective, carry) in [
            (3_200, 1_000, 1_000, 0, 1_500, 200),
            (3_700, 800, 800, 400, 1_800, 500),
            (3_200, 1_000, 900, 0, 1_500, 100),
            (3_200, 1_000, 1_200, 0, 1_500, 200),
            (2_800, 1_000, 1_000, 0, 1_500, 0),
            (3_200, 1_000, 0, 0, 1_500, 0),
            (3_900, 9_000, 9_000, 0, 13_500, 8_900),
        ] {
            let mut bank = ProductionBank {
                investments: vec![ProductionInvestment {
                    item: warrior.clone(),
                    invested: invested.into(),
                    completion_overflow: None,
                    upfront_resources: BTreeMap::new(),
                    pending_unit_carbon_payer: None,
                    started_turn: 0,
                }],
                overflow: prior.into(),
                ..Default::default()
            };
            assert_eq!(
                bank.credit_work(
                    &warrior,
                    cost.into(),
                    base.into(),
                    eligible.into(),
                    WorkRate::Authored(50),
                    false
                ),
                Ok((effective.into(), (base + prior).into()))
            );
            assert_eq!(bank.invested(&warrior), invested + effective);
            assert_eq!(bank.overflow, ProductionWork::ZERO);

            // Waiting for deployment can span saves and later Production pulses.
            let saved = serde_json::to_string(&bank).unwrap();
            let mut bank: ProductionBank = serde_json::from_str(&saved).unwrap();
            assert_eq!(
                bank.credit_work(
                    &warrior,
                    cost.into(),
                    base.into(),
                    eligible.into(),
                    WorkRate::Authored(50),
                    false
                ),
                Ok((ProductionWork::ZERO, ProductionWork::ZERO))
            );
            bank.complete(&warrior, cost).unwrap();
            assert_eq!(bank.overflow.hundredths(), carry);
        }
    }
}
