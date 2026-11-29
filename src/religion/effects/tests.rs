use super::*;
use crate::{
    lifecycle::remove_unit_with_delayed_owner_slot,
    setup::{GameConfig, new_game},
};

fn fixture() -> (Ruleset, Game) {
    let rules = Ruleset::stock();
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    (rules, game)
}

fn assert_full_reconciliation_matches(game: &mut Game, expect_follower_changes: bool) {
    let mut full = game.clone();
    assert_eq!(reconcile_full(&mut full), expect_follower_changes);
    assert_eq!(reconcile_session(game), expect_follower_changes);
    assert_eq!(
        serde_json::to_value(&*game).unwrap(),
        serde_json::to_value(&full).unwrap()
    );
}

#[test]
fn population_changes_survive_visibility_and_keep_city_order() {
    let (rules, mut game) = fixture();
    let founder = game.active_player;
    let faith = game.world.religions.insert(Religion {
        founder,
        ..Religion::default()
    });
    let [first, second] = [PlotId(50), PlotId(55)].map(|plot| {
        let id = game.cities.insert(City {
            population: 4,
            owner: founder,
            founder,
            plot,
            religious_pressure: [(faith, 10000)].into(),
            ..City::default()
        });
        game.players.get_mut(founder).unwrap().cities.push(id);
        game.board.get_mut(plot).unwrap().city = Some(id);
        id
    });
    assert_full_reconciliation_matches(&mut game, false);
    crate::visibility::publish_incremental(&rules, &mut game, None, None, &[], None);

    // A reverse traversal and repeated mutable borrows still emit events by CityId.
    for city in [second, first, second] {
        game.cities.get_mut(city).unwrap().population = 5;
    }
    let religion = &mut game.systems.religion;
    religion
        .fractional_pressure
        .insert(first, [(faith, 19)].into());
    religion
        .city_pressure_remainder
        .insert(second, [(faith, 17)].into());
    crate::visibility::publish_incremental(&rules, &mut game, None, None, &[], None);
    assert_full_reconciliation_matches(&mut game, true);
    let converted: Vec<_> = game
        .flow
        .pending_events
        .iter()
        .filter_map(|event| match event {
            crate::engine::GameEvent::ReligionConverted { city, .. } => Some(*city),
            _ => None,
        })
        .collect();
    assert_eq!(converted, [first, second]);
    for id in [first, second] {
        let city = game.cities.get(id).unwrap();
        assert_eq!(majority(city), Some(faith));
        assert_eq!(game.systems.religion.secular_pressure[&id], 250);
    }
    assert_eq!(
        game.systems.religion.fractional_pressure[&first][&faith],
        19
    );
    assert_eq!(
        game.systems.religion.city_pressure_remainder[&second][&faith],
        17
    );
    assert_full_reconciliation_matches(&mut game, false);
}

#[test]
fn fresh_sessions_validate_loaded_and_raw_edits_and_clean_removed_entities() {
    let (rules, mut game) = fixture();
    let owner = game.active_player;
    assert!(!reconcile_session(&mut game));
    let city = game.cities.insert(City {
        owner,
        population: 3,
        ..City::default()
    });
    let faith = game.world.religions.insert(Religion {
        founder: owner,
        holy_city: Some(city),
        ..Religion::default()
    });
    assert_full_reconciliation_matches(&mut game, false);
    assert_eq!(game.systems.religion.population[&city], 3);
    assert_eq!(game.systems.religion.secular_pressure[&city], 150);

    let unit = game.units.insert(Unit {
        owner,
        kind: UnitKind::Apostle,
        ..Unit::default()
    });
    let religion = &mut game.systems.religion;
    religion.initialized_units.insert(unit);
    religion.extra_promotions.insert(unit, 1);
    religion.indulgence_cities.insert((unit, city));
    remove_unit_with_delayed_owner_slot(&rules, &mut game, unit);
    assert!(!game.units.contains(unit));
    assert_full_reconciliation_matches(&mut game, false);
    assert!(!game.systems.religion.initialized_units.contains(&unit));
    assert!(game.systems.religion.indulgence_cities.is_empty());

    // Loading discards the readers. A later exclusive session sees edits made
    // while the caller owned the game, including legacy status and stale sidecars.
    let saved = serde_json::to_vec(&game).unwrap();
    let mut game: Game = serde_json::from_slice(&saved).unwrap();
    game.cities.get_mut(city).unwrap().religion_status = None;
    let religion = &mut game.systems.religion;
    religion.secular_pressure.remove(&city);
    religion.initialized_units.insert(unit);
    assert_full_reconciliation_matches(&mut game, false);
    assert!(game.cities.get(city).unwrap().religion_status.is_some());
    assert_eq!(game.systems.religion.secular_pressure[&city], 150);
    assert!(!game.systems.religion.initialized_units.contains(&unit));

    game.systems
        .religion
        .city_pressure_remainder
        .insert(city, [(faith, 22)].into());
    game.cities.remove(city);
    assert_full_reconciliation_matches(&mut game, false);
    assert_eq!(game.world.religions.get(faith).unwrap().holy_city, None);
    assert!(game.systems.religion.city_pressure_remainder.is_empty());
    assert!(game.systems.religion.population.is_empty());
}
