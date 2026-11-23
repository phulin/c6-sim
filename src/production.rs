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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProductionBank {
    pub investments: Vec<ProductionInvestment>,
    pub overflow: i32,
    /// Lost Wonder work waiting for this city's next Production settlement.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pending_wonder_salvage: i32,
    /// Future directives in execution order; the city's active order is separate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<Production>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProductionInvestment {
    pub item: Production,
    /// Hundredths of a Production point. Unit rollover can leave signed work.
    pub invested: i32,
    /// Overflow earned by the credit that made this investment ready. A unit
    /// awaiting deployment releases it only when it actually completes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_overflow: Option<i32>,
    /// Historical payment from an authored investment using the previous lifecycle.
    pub upfront_resources: BTreeMap<Key, i32>,
    /// The payer of historical unit fuel awaiting its first positive work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_unit_carbon_payer: Option<PlayerId>,
    pub started_turn: u32,
}

impl ProductionInvestment {
    fn earned_overflow(&self, cost: i32) -> i32 {
        self.completion_overflow.unwrap_or(self.invested - cost)
    }
}

fn is_zero(amount: &i32) -> bool {
    *amount == 0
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
        self.investment(item).map_or(0, |entry| entry.invested)
    }

    /// Credit an existing selected commitment, or unassigned overflow.
    /// Negative grants are rejected rather than destroying unrelated investment.
    pub fn credit(&mut self, selected: Option<&Production>, amount: i32) -> Result<(), String> {
        if amount < 0 {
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
        cost: i32,
        base: i32,
        overflow_eligible: i32,
        percent: i64,
        credit_ready_order: bool,
    ) -> Result<i32, String> {
        let entry = self
            .investment(item)
            .ok_or("selected production has no investment")?;
        if entry.invested >= cost && !credit_ready_order {
            return Ok(0);
        }
        let remaining = cost.saturating_sub(entry.invested).max(0);
        let total = base.saturating_add(std::mem::take(&mut self.overflow));
        let amount = crate::production_rules::production_amount(total, percent).max(0);
        let entry = self.investment_mut(item).unwrap();
        entry.invested = entry.invested.saturating_add(amount);
        entry.completion_overflow = (entry.invested >= cost)
            .then(|| base.min(overflow_eligible).saturating_sub(remaining).max(0));
        Ok(amount)
    }

    pub(super) fn record_wonder_salvage(&mut self, invested: i32, owner_active: bool) {
        // First keep whole invested Production, then return half in hundredths.
        let amount = wonder_salvage(invested);
        let bank = if owner_active {
            &mut self.overflow
        } else {
            &mut self.pending_wonder_salvage
        };
        *bank = bank.saturating_add(amount);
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
        let entry = self.take_completed(item, cost)?;
        self.overflow = self.overflow.saturating_add(entry.earned_overflow(cost));
        Ok(entry)
    }

    fn take_completed(
        &mut self,
        item: &Production,
        cost: i32,
    ) -> Result<ProductionInvestment, String> {
        if cost < 0 {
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
        if self.overflow < 0 {
            return Err("negative production overflow".into());
        }
        if self.pending_wonder_salvage < 0 {
            return Err("invalid pending Wonder salvage".into());
        }
        for (index, entry) in self.investments.iter().enumerate() {
            if entry
                .completion_overflow
                .is_some_and(|amount| amount < 0 || entry.invested < 0)
                || (entry.invested < 0 && !matches!(entry.item, Production::Unit(_)))
                || entry.upfront_resources.values().any(|amount| *amount <= 0)
                || (entry.pending_unit_carbon_payer.is_some()
                    && (entry.invested > 0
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
                invested: 123,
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
        assert_eq!(imported.remove(&foreign_army).unwrap().invested, 130);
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
                    invested,
                    completion_overflow: None,
                    upfront_resources: BTreeMap::new(),
                    pending_unit_carbon_payer: None,
                    started_turn: 0,
                }],
                overflow: prior,
                ..Default::default()
            };
            assert_eq!(
                bank.credit_work(&warrior, cost, base, eligible, 50, false),
                Ok(effective)
            );
            assert_eq!(bank.invested(&warrior), invested + effective);
            assert_eq!(bank.overflow, 0);

            // Waiting for deployment can span saves and later Production pulses.
            let saved = serde_json::to_string(&bank).unwrap();
            let mut bank: ProductionBank = serde_json::from_str(&saved).unwrap();
            assert_eq!(
                bank.credit_work(&warrior, cost, base, eligible, 50, false),
                Ok(0)
            );
            bank.complete(&warrior, cost).unwrap();
            assert_eq!(bank.overflow, carry);
        }
    }
}
