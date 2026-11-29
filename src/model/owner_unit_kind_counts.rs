use super::*;

const FIRST: PlayerId = PlayerId(0);
const SECOND: PlayerId = PlayerId(1);

fn assert_counts(units: &UnitStore, owner: PlayerId) {
    for &kind in UnitKind::ALL {
        let registered = units
            .owner_roster(owner)
            .filter(|(_, unit)| *unit.kind() == kind)
            .count();
        assert_eq!(units.owner_unit_kind_count(owner, kind), registered as u32);
    }
}

#[test]
fn counts_follow_registration_until_delayed_slot_reclamation() {
    let mut units = UnitStore::new_stock();
    let scout = units.insert(Unit {
        owner: FIRST,
        kind: UnitKind::Scout,
        ..Unit::default()
    });
    let fighter = units.insert_unplaced(UnplacedUnit {
        owner: FIRST,
        kind: UnitKind::Fighter,
        ..UnplacedUnit::default()
    });
    let bomber = units.insert_unplaced(UnplacedUnit {
        owner: FIRST,
        kind: UnitKind::Bomber,
        ..UnplacedUnit::default()
    });
    units.place_unplaced_aircraft(
        fighter,
        PlotId(1),
        UnplacedUnitReadiness {
            movement: crate::MovementPoints::ZERO,
            attacks_remaining: 0,
        },
    );
    units
        .transfer_owner(scout, SECOND, Some(HeldUnitFacts::default()))
        .unwrap();
    units.remove_unplaced(bomber, true).unwrap();
    units.remove_with_delayed_owner_slot(fighter, HeldUnitFacts::default());
    units.detach_owner_slot(scout, None);
    assert_counts(&units, FIRST);
    assert_counts(&units, SECOND);
    assert_eq!(units.owner_unit_kind_count(FIRST, UnitKind::Scout), 1);
    assert_eq!(units.owner_unit_kind_count(SECOND, UnitKind::Scout), 0);
    units.reattach_owner_slot(scout);
    let scout_present = |kind| kind == UnitKind::Scout;
    let fighter_present = |kind| kind == UnitKind::Fighter;
    let bomber_present = |kind| kind == UnitKind::Bomber;
    assert!(units.might_have_placed_kind(scout_present));
    assert!(units.might_have_placed_kind(fighter_present));
    assert!(units.might_have_placed_kind(bomber_present));
    let json = serde_json::to_string(&units).unwrap();
    let mut loaded: UnitStore = serde_json::from_str(&json).unwrap();
    assert_eq!(serde_json::to_string(&loaded).unwrap(), json);
    assert_counts(&loaded, FIRST);
    assert_counts(&loaded, SECOND);
    assert!(loaded.might_have_placed_kind(scout_present));
    assert!(loaded.might_have_placed_kind(fighter_present));
    assert!(loaded.might_have_placed_kind(bomber_present));
    let mut close = loaded.begin_owner_unit_close(FIRST);
    assert_eq!(close.next_live(&loaded), None);
    close.finish(&mut loaded);
    assert_eq!(loaded.owner_roster_count(FIRST), 0);
    assert_counts(&loaded, FIRST);
    assert_counts(&loaded, SECOND);
    assert!(loaded.might_have_placed_kind(scout_present));
    assert!(!loaded.might_have_placed_kind(fighter_present));
    assert!(!loaded.might_have_placed_kind(bomber_present));
    loaded.remove(scout).unwrap();
    assert!(!loaded.might_have_placed_kind(scout_present));
}

#[test]
fn presence_keeps_the_kind_until_all_owners_release_it() {
    let mut units = UnitStore::new();
    let fighter = |kind| kind == UnitKind::Fighter;
    let first_fighter = Unit {
        owner: FIRST,
        kind: UnitKind::Fighter,
        ..Unit::default()
    };
    let first = units.insert(first_fighter.clone());
    let second = units.insert(first_fighter);
    let unplaced = units.insert_unplaced(UnplacedUnit {
        owner: SECOND,
        kind: UnitKind::Fighter,
        ..UnplacedUnit::default()
    });
    let mut branch = units.clone();
    branch.remove(first).unwrap();
    assert!(branch.might_have_placed_kind(fighter));
    branch.remove(second).unwrap();
    assert_eq!(branch.owner_unit_kind_count(FIRST, UnitKind::Fighter), 0);
    assert!(branch.might_have_placed_kind(fighter));
    branch.remove_unplaced(unplaced, false).unwrap();
    assert!(!branch.might_have_placed_kind(fighter));
    assert!(units.might_have_placed_kind(fighter));
    assert_eq!(units.owner_unit_kind_count(FIRST, UnitKind::Fighter), 2);
    assert_eq!(units.owner_unit_kind_count(SECOND, UnitKind::Fighter), 1);

    let mut branch = units.clone();
    branch.remove(first).unwrap();
    branch.relocate(second, PlotId(1)).unwrap();
    branch.transfer_owner(second, SECOND, None).unwrap();
    assert_eq!(branch.owner_unit_kind_count(SECOND, UnitKind::Fighter), 2);
    branch.remove(second).unwrap();
    assert!(branch.might_have_placed_kind(fighter));
    branch.remove_unplaced(unplaced, false).unwrap();
    assert!(!branch.might_have_placed_kind(fighter));
}

#[test]
fn counts_follow_raw_edits_even_when_plot_lookups_refresh_the_journal() {
    let mut units = UnitStore::new();
    let unit = units.insert(Unit {
        owner: FIRST,
        kind: UnitKind::Scout,
        ..Unit::default()
    });
    let mut branch = units.clone();
    let edited = branch.get_mut(unit).unwrap();
    edited.kind = UnitKind::Warrior;
    edited.owner = SECOND;
    edited.plot = PlotId(2);
    assert_eq!(branch.ids_at_plot(PlotId(2)), [unit]);
    branch.get_mut(unit).unwrap().hp = 99;
    assert_eq!(branch.owner_unit_kind_count(FIRST, UnitKind::Warrior), 1);
    assert_counts(&branch, SECOND);
    assert_counts(&branch, FIRST);
    assert_eq!(units.owner_unit_kind_count(FIRST, UnitKind::Scout), 1);

    branch.relocate(unit, PlotId(1)).unwrap();
    assert_counts(&branch, FIRST);
    assert!(!branch.might_have_placed_kind(|kind| kind == UnitKind::Scout));
    assert!(branch.might_have_placed_kind(|kind| kind == UnitKind::Warrior));
    branch.remove(unit).unwrap();
    assert_counts(&branch, FIRST);
    assert!(!branch.might_have_placed_kind(|_| true));

    for (_, placed) in units.iter_mut() {
        placed.kind = UnitKind::Galley;
    }
    units.remove_with_delayed_owner_slot(unit, HeldUnitFacts::default());
    assert_eq!(units.owner_unit_kind_count(FIRST, UnitKind::Galley), 1);
    assert_counts(&units, FIRST);
}

#[test]
fn counts_rebuild_from_legacy_live_units_and_authored_kinds() {
    let mut units = UnitStore::new();
    let id = units.insert(Unit {
        owner: FIRST,
        kind: UnitKind::Warrior,
        ..Unit::default()
    });
    units.get_mut(id).unwrap().kind = UnitKind::Galley;
    let mut legacy = serde_json::to_value(&units).unwrap();
    legacy.as_object_mut().unwrap().remove("owner_rosters");
    let mut loaded: UnitStore = serde_json::from_value(legacy).unwrap();
    assert_eq!(loaded.owner_unit_kind_count(FIRST, UnitKind::Galley), 1);
    assert_counts(&loaded, FIRST);
    assert!(!loaded.might_have_placed_kind(|kind| kind == UnitKind::Warrior));
    assert!(loaded.might_have_placed_kind(|kind| kind == UnitKind::Galley));
    loaded.remove(id).unwrap();
    assert_counts(&loaded, FIRST);
    assert!(!loaded.might_have_placed_kind(|_| true));
}

#[test]
fn placed_kind_proof_covers_detached_units_and_adopted_kind_edits() {
    let mut units = UnitStore::new();
    let detached = units.insert(Unit {
        owner: FIRST,
        kind: UnitKind::Spy,
        ..Unit::default()
    });
    units.detach_owner_slot(detached, None);
    let spy = |kind| kind == UnitKind::Spy;
    assert!(units.might_have_placed_kind(spy));
    let saved = serde_json::to_vec(&units).unwrap();
    units = serde_json::from_slice(&saved).unwrap();
    assert!(units.might_have_placed_kind(spy));
    units.remove(detached).unwrap();
    assert!(!units.might_have_placed_kind(spy));

    let edited = units.insert(Unit {
        owner: SECOND,
        kind: UnitKind::Warrior,
        ..Unit::default()
    });
    assert!(!units.might_have_placed_kind(spy));
    units.get_mut(edited).unwrap().kind = UnitKind::Spy;
    assert!(units.might_have_placed_kind(spy));
    assert_eq!(units.ids_at_plot(PlotId(0)), [edited]);
    units.get_mut(edited).unwrap().hp = 99;
    assert!(units.might_have_placed_kind(spy));

    units.insert(Unit::default());
    assert!(units.might_have_placed_kind(spy));
    units.remove(edited).unwrap();
    assert!(!units.might_have_placed_kind(spy));
}
