//! Canonical city production investment and construction lifecycle.
//!
//! A selected target is an external policy decision; changing it never moves
//! another target's investment. Construction reservations and payment receipts
//! live with their investment rather than in a parallel active-item cache.
use crate::model::{Key, Production};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod lifecycle;
pub use lifecycle::*;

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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProductionInvestment {
    pub item: Production,
    pub invested: i32,
    /// Placement-time district quote; other targets retain live costs.
    pub locked_cost: Option<i32>,
    /// Historical acquisition payment. Resuming never charges it again.
    pub upfront_resources: BTreeMap<Key, i32>,
    pub started_turn: u32,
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
        for (index, entry) in self.investments.iter().enumerate() {
            if entry.invested < 0
                || entry.locked_cost.is_some_and(|cost| cost < 0)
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
            if matches!(entry.item, Production::District { .. }) != entry.locked_cost.is_some() {
                return Err(
                    "district production quote missing or attached to another target".into(),
                );
            }
            if !matches!(entry.item, Production::Unit(_)) && !entry.upfront_resources.is_empty() {
                return Err("non-unit production has strategic acquisition payment".into());
            }
        }
        Ok(())
    }
}
