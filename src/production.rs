//! Canonical city production investment and construction lifecycle.
//!
//! A selected target is an external policy decision; changing it never moves
//! another target's investment. Placed districts own their historical cost.
//! Each investment owns its work and any strategic acquisition payments.
use crate::model::{Key, Production};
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
    /// Lost Wonder work stays with the city until its owner's next activation.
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
    /// Historical acquisition payment. Resuming never charges it again.
    pub upfront_resources: BTreeMap<Key, i32>,
    pub started_turn: u32,
}

fn is_zero(amount: &i32) -> bool {
    *amount == 0
}

/// Convert only the raw work spent on the selected item to its effective rate.
fn work_with_modifier(base: i32, remaining: i32, percent: i64) -> i32 {
    if remaining == 0 {
        return base;
    }
    let scaled = crate::production_rules::production_amount(base, percent).max(0);
    if scaled < remaining {
        return scaled;
    }
    // Work is measured in hundredths. Round the raw cost up to the
    // smallest credit that would cover the remaining effective cost.
    let multiplier = 100 + i128::from(percent);
    let needed = (i128::from(remaining) * 100 + multiplier - 1) / multiplier;
    remaining.saturating_add(base - needed as i32)
}

impl ProductionBank {
    pub fn investment(&self, item: &Production) -> Option<&ProductionInvestment> {
        self.investments.iter().find(|entry| &entry.item == item)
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
                .investments
                .iter_mut()
                .find(|entry| &entry.item == item)
                .ok_or("selected production has no investment")?;
            entry.invested = entry.invested.saturating_add(amount);
        } else {
            self.overflow = self.overflow.saturating_add(amount);
        }
        Ok(())
    }

    /// Apply the selected item's modifier to the work it consumes.
    pub(super) fn credit_modified(
        &mut self,
        item: &Production,
        cost: i32,
        base: i32,
        percent: i64,
    ) -> Result<i32, String> {
        let remaining = cost.saturating_sub(self.invested(item)).max(0);
        let amount = work_with_modifier(base, remaining, percent);
        self.credit(Some(item), amount)?;
        Ok(amount)
    }

    pub(super) fn record_wonder_salvage(&mut self, invested: i32, owner_active: bool) {
        // First keep whole invested Production, then return half in hundredths.
        let amount = invested / 100 * 50;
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

    /// Overflow is consumed by the next selected finite commitment, once.
    pub fn apply_overflow(&mut self, item: &Production) -> Result<(), String> {
        let entry = self
            .investments
            .iter_mut()
            .find(|entry| &entry.item == item)
            .ok_or("selected production has no investment")?;
        entry.invested = entry.invested.saturating_add(self.overflow);
        self.overflow = 0;
        Ok(())
    }

    /// Consume one completed copy. Its excess becomes explicit city overflow.
    pub fn complete(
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
            .position(|entry| &entry.item == item)
            .ok_or("production investment missing")?;
        if self.investments[index].invested < cost {
            return Err("production investment insufficient".into());
        }
        let entry = self.investments.remove(index);
        self.overflow = self.overflow.saturating_add(entry.invested - cost);
        Ok(entry)
    }

    /// Discard only this target, for purchase/grant replacement or invalidation.
    pub fn remove(&mut self, item: &Production) -> Option<ProductionInvestment> {
        let index = self
            .investments
            .iter()
            .position(|entry| &entry.item == item)?;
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
            if (entry.invested < 0 && !matches!(entry.item, Production::Unit(_)))
                || entry.upfront_resources.values().any(|amount| *amount <= 0)
            {
                return Err("invalid production investment amount".into());
            }
            if self.investments[..index]
                .iter()
                .any(|other| other.item == entry.item)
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
