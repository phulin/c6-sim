use super::{OwnerUnitRoster, OwnerUnitSlot, UnitId};
use serde::{Deserialize, Serialize};

/// The complete 32-bit stock unit ID word, local to an owner's allocator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StockOwnerUnitId(u32);

impl StockOwnerUnitId {
    pub(crate) fn raw(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct StockOwnerUnitIds {
    counter: u16,
    epochs: Vec<Option<u16>>,
}

impl StockOwnerUnitIds {
    pub(super) fn register(&mut self, slot: usize) {
        self.counter = self.counter.wrapping_add(1);
        let epoch = Some(self.counter);
        if slot == self.epochs.len() {
            self.epochs.push(epoch);
        } else {
            self.epochs[slot] = epoch;
        }
    }

    pub(super) fn release(&mut self, slot: usize) {
        self.epochs[slot] = None;
    }

    fn id(&self, slot: usize) -> Option<StockOwnerUnitId> {
        // A roster index outside the stock slot field cannot produce an ID word.
        let index = u16::try_from(slot).ok()?;
        let epoch = self.epochs.get(slot).copied().flatten()?;
        Some(StockOwnerUnitId(
            (u32::from(epoch) << 16) | u32::from(index),
        ))
    }
}

impl OwnerUnitRoster {
    pub(super) fn stock_id(&self, id: UnitId) -> Option<StockOwnerUnitId> {
        let ids = self.stock_ids.as_ref()?;
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, Some(OwnerUnitSlot::Live(unit)) if *unit == id))?;
        ids.id(slot)
    }

    pub(super) fn stock_ids_valid(&self, tracks_stock_ids: bool) -> bool {
        let Some(ids) = &self.stock_ids else {
            return !tracks_stock_ids;
        };
        tracks_stock_ids
            && ids.epochs.len() == self.slots.len()
            && ids
                .epochs
                .iter()
                .zip(&self.slots)
                .all(|(epoch, unit)| epoch.is_some() == unit.is_some())
    }
}

#[cfg(test)]
mod tests {

    use crate::model::{PlayerId, Unit, UnitStore};

    const FIRST: PlayerId = PlayerId(0);
    const SECOND: PlayerId = PlayerId(1);

    fn resident(owner: PlayerId) -> Unit {
        Unit {
            owner,
            ..Unit::default()
        }
    }

    #[test]
    fn owner_unit_ids_keep_legacy_history_unknown_across_new_registrations_and_resaves() {
        let mut units = UnitStore::new();
        let first = units.insert(resident(FIRST));
        let other = units.insert(resident(SECOND));
        let snapshot = serde_json::to_value(&units).unwrap();
        assert!(snapshot.get("stock_owner_unit_ids").is_none());
        assert!(snapshot["owner_rosters"]["0"].get("stock_ids").is_none());
        let mut units: UnitStore = serde_json::from_value(snapshot).unwrap();
        units.remove(first).unwrap();
        let next_first = units.insert(resident(FIRST));
        let next_other = units.insert(resident(SECOND));
        let snapshot = serde_json::to_value(&units).unwrap();
        assert!(snapshot.get("stock_owner_unit_ids").is_none());
        assert!(snapshot["owner_rosters"]["0"].get("stock_ids").is_none());
        assert!(snapshot["owner_rosters"]["1"].get("stock_ids").is_none());
        let units: UnitStore = serde_json::from_value(snapshot).unwrap();
        for id in [other, next_first, next_other] {
            assert_eq!(units.stock_owner_unit_id(id), None);
        }
    }
}
