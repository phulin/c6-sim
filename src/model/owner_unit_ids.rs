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
    use super::{StockOwnerUnitId, StockOwnerUnitIds};
    use crate::{
        engine::Simulator,
        model::{HeldUnitFacts, PlayerId, Unit, UnitStore, UnplacedUnit},
        rules::Ruleset,
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

    const FIRST: PlayerId = PlayerId(0);
    const SECOND: PlayerId = PlayerId(1);

    fn resident(owner: PlayerId) -> Unit {
        Unit {
            owner,
            ..Unit::default()
        }
    }

    #[test]
    fn owner_unit_ids_increment_on_registration_and_preserve_empty_allocators() {
        let mut units = UnitStore::new_stock();
        let first = units.insert(resident(FIRST));
        let second = units.insert_unplaced(UnplacedUnit {
            owner: FIRST,
            kind: "warrior".into(),
            formation: Default::default(),
            religion: None,
        });
        let other = units.insert(resident(SECOND));
        assert_ne!(first, other);
        assert_eq!(
            units.stock_owner_unit_id(first),
            Some(StockOwnerUnitId(0x0001_0000))
        );
        assert_eq!(
            units.stock_owner_unit_id(first),
            units.stock_owner_unit_id(other)
        );
        assert_eq!(
            units.stock_owner_unit_id(second),
            Some(StockOwnerUnitId(0x0002_0001))
        );

        units.remove(first).unwrap();
        units.remove_unplaced(second, false).unwrap();
        assert_eq!(units.owner_roster_count(FIRST), 0);
        let snapshot = serde_json::to_string(&units).unwrap();
        let mut units: UnitStore = serde_json::from_str(&snapshot).unwrap();
        let replacement = units.insert(resident(FIRST));
        assert_eq!(
            units.stock_owner_unit_id(replacement),
            Some(StockOwnerUnitId(0x0003_0001))
        );
        assert_eq!(units.stock_owner_unit_id(first), None);
        let different_registration = units.insert(resident(FIRST));
        assert_eq!(
            units.stock_owner_unit_id(different_registration),
            Some(StockOwnerUnitId(0x0004_0000))
        );
        assert_ne!(
            units.stock_owner_unit_id(different_registration),
            units.stock_owner_unit_id(other)
        );
    }

    #[test]
    fn owner_unit_ids_preserve_held_registrations_and_allocate_at_transfer_and_reattachment() {
        let mut units = UnitStore::new_stock();
        let transferred = units.insert(resident(FIRST));
        let killed = units.insert_unplaced(UnplacedUnit {
            owner: FIRST,
            kind: "warrior".into(),
            formation: Default::default(),
            religion: None,
        });
        units.remove_unplaced(killed, true).unwrap();
        units
            .transfer_owner(transferred, SECOND, Some(HeldUnitFacts::default()))
            .unwrap();
        let spy = units.insert(Unit {
            kind: "spy".into(),
            ..resident(FIRST)
        });
        units.detach_owner_slot(spy, Some(HeldUnitFacts::default()));
        assert_eq!(units.stock_owner_unit_id(spy), None);
        let snapshot = serde_json::to_string(&units).unwrap();
        let mut units: UnitStore = serde_json::from_str(&snapshot).unwrap();
        let roster = units.owner_rosters[&FIRST].stock_ids.as_ref().unwrap();
        assert_eq!(roster.id(0), Some(StockOwnerUnitId(0x0001_0000)));
        assert_eq!(roster.id(1), Some(StockOwnerUnitId(0x0002_0001)));
        assert_eq!(roster.id(2), Some(StockOwnerUnitId(0x0003_0002)));
        assert_eq!(units.stock_owner_unit_id(transferred), roster.id(0));
        assert_eq!(units.stock_owner_unit_id(killed), None);

        units.reattach_owner_slot(spy);
        assert_eq!(
            units.stock_owner_unit_id(spy),
            Some(StockOwnerUnitId(0x0004_0003))
        );
        let mut close = units.begin_owner_unit_close(FIRST);
        assert_eq!(close.next_live(&units), Some(spy));
        assert_eq!(close.next_live(&units), None);
        close.finish(&mut units);
        let roster = units.owner_rosters[&FIRST].stock_ids.as_ref().unwrap();
        assert_eq!(roster.epochs, [None, None, None, Some(4)]);
        let replacement = units.insert(resident(FIRST));
        assert_eq!(
            units.stock_owner_unit_id(replacement),
            Some(StockOwnerUnitId(0x0005_0002))
        );
    }

    #[test]
    fn owner_unit_ids_wrap_the_counter_without_aliasing_an_oversized_slot() {
        let mut ids = StockOwnerUnitIds {
            counter: u16::MAX - 1,
            ..StockOwnerUnitIds::default()
        };
        ids.register(0);
        assert_eq!(ids.id(0), Some(StockOwnerUnitId(0xffff_0000)));
        ids.register(1);
        assert_eq!(ids.id(1), Some(StockOwnerUnitId(1)));
        let oversized = usize::from(u16::MAX) + 1;
        ids.epochs.resize(oversized, None);
        ids.register(oversized);
        assert_eq!(ids.id(oversized), None);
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

    #[test]
    fn owner_unit_ids_are_initialized_by_stock_setup_and_preserved_on_snapshot_load() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let first = game
            .units
            .ids_for_owner_in_slot_order(FIRST)
            .next()
            .unwrap();
        let other = game
            .units
            .ids_for_owner_in_slot_order(SECOND)
            .next()
            .unwrap();
        let initial_id = Some(StockOwnerUnitId(0x0001_0000));
        assert_eq!(game.units.stock_owner_unit_id(first), initial_id);
        assert_eq!(game.units.stock_owner_unit_id(other), initial_id);

        let sim = Simulator::new(rules.clone(), game).unwrap();
        let saved = sim.snapshot_json().unwrap();
        let resumed = Simulator::from_snapshot_json(rules.clone(), &saved).unwrap();
        assert_eq!(resumed.game.units.stock_owner_unit_id(first), initial_id);

        let mut legacy: serde_json::Value = serde_json::from_str(&saved).unwrap();
        let units = legacy["game"]["units"].as_object_mut().unwrap();
        units.remove("stock_owner_unit_ids");
        for roster in units["owner_rosters"].as_object_mut().unwrap().values_mut() {
            roster.as_object_mut().unwrap().remove("stock_ids");
        }
        let legacy_game = Simulator::from_snapshot_json(rules, &legacy.to_string()).unwrap();
        assert_eq!(legacy_game.game.units.stock_owner_unit_id(first), None);
        assert_eq!(legacy_game.game.units.stock_owner_unit_id(other), None);
        assert_eq!(
            serde_json::to_value(&legacy_game.game.units).unwrap(),
            legacy["game"]["units"]
        );
    }

    #[test]
    fn owner_unit_ids_reject_inconsistent_snapshot_metadata() {
        let mut units = UnitStore::new_stock();
        let first = units.insert(resident(FIRST));
        units.insert(resident(FIRST));
        units.remove(first).unwrap();
        let snapshot = serde_json::to_value(&units).unwrap();
        for invalid in [
            serde_json::json!([1, 2]),
            serde_json::json!([null, null]),
            serde_json::json!([null]),
        ] {
            let mut malformed = snapshot.clone();
            malformed["owner_rosters"]["0"]["stock_ids"]["epochs"] = invalid;
            assert!(serde_json::from_value::<UnitStore>(malformed).is_err());
        }
        let mut malformed = snapshot;
        malformed
            .as_object_mut()
            .unwrap()
            .remove("stock_owner_unit_ids");
        assert!(serde_json::from_value::<UnitStore>(malformed).is_err());
    }
}
