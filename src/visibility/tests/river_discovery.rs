use super::*;
use crate::model::{CivilizationKind, PlayerCivilization};

fn river_name(
    key: &str,
    civilization: Option<CivilizationKind>,
) -> river_names::RiverNameDefinition {
    river_names::RiverNameDefinition {
        key: key.into(),
        name: key.into(),
        civilizations: civilization.into_iter().collect(),
    }
}

#[test]
fn river_names_follow_seats_unit_placement_and_sight_rings() {
    use crate::hex::{Board, Hex};

    let mut rules = crate::rules::Ruleset::stock();
    let keys = ["Nile", "Po", "Seine", "Volga", "Rhine"];
    rules.river_names = Some(keys.map(|name| river_name(name, None)).to_vec());
    let mut game = sight_scenario(&rules, 0);
    game.board = Board::new(20, 11, false, Plot::default());
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let center = Hex { q: 4, r: 6 };
    let second = Hex { q: 4, r: 2 };
    let at = |hex| game.board.id_at(hex).unwrap();
    let first_unit = at(center);
    let second_unit = at(second);
    let water = at(center.neighbor(5));
    let registrations = [
        (center, center.neighbor(3), RiverId(72)),
        (center, center.neighbor(5), RiverId(19)),
        (center, center.neighbor(4), RiverId(4)),
        (center, center.neighbor(2), RiverId(72)),
        (
            center.neighbor(1),
            center.neighbor(1).neighbor(1),
            RiverId(55),
        ),
        (
            center.neighbor(0),
            center.neighbor(0).neighbor(0),
            RiverId(25),
        ),
        (second, second.neighbor(2), RiverId(1)),
    ]
    .map(|(a, b, river)| (at(a), at(b), river));
    game.board.get_mut(water).unwrap().terrain = Terrain::Coast;
    for (a, b, river) in registrations {
        assert!(game.board.set_river_id(a, b, river));
    }
    // The rival has an earlier unit ID, and the actor's second unit has a lower plot ID.
    add_sight_unit(&mut game, rival, second_unit, UnitKind::Warrior);
    add_sight_unit(&mut game, actor, first_unit, UnitKind::Warrior);
    add_sight_unit(&mut game, actor, second_unit, UnitKind::Warrior);

    game.rng.gameplay = crate::rng::Rng::stock_gameplay(913_775);
    let mut expected_rng = game.rng.gameplay.clone();
    let mut pool = keys.to_vec();
    check_incremental_sight(&rules, &mut game, None, BTreeSet::from([actor, rival]));
    let names = &game.systems.geography.river_names;
    for river in [72, 4, 25, 55, 1] {
        let expected = expected_rng.below(pool.len() as u32).unwrap() as usize;
        assert_eq!(
            names[&RiverId(river)].name_key(),
            Some(pool.remove(expected))
        );
        assert_eq!(names[&RiverId(river)].discoverer, actor);
    }
    assert!(!names.contains_key(&RiverId(19)));
    assert_eq!(game.rng.gameplay, expected_rng);
    let loaded: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
    assert_eq!(loaded.systems.geography.river_names, *names);
    crate::geography::validate_state(&rules, &loaded).unwrap();
}

#[test]
fn incremental_river_discovery_uses_changed_unit_order_and_recovers_edited_visibility() {
    let mut rules = crate::rules::Ruleset::stock();
    let keys = ["Nile", "Po", "Seine"];
    rules.river_names = Some(keys.map(|name| river_name(name, None)).to_vec());
    let mut game = sight_scenario(&rules, 0);
    let actor = PlayerId(0);
    let first = add_sight_unit(&mut game, actor, PlotId(17), UnitKind::Warrior);
    let second = add_sight_unit(&mut game, actor, PlotId(0), UnitKind::Warrior);
    add_sight_unit(&mut game, actor, PlotId(9), UnitKind::Warrior);
    publish_incremental(&rules, &mut game, None, None, &[], None);
    for (bank, river) in [(12, 1), (5, 2), (9, 3)] {
        assert!(
            game.board
                .set_river_id(PlotId(bank), PlotId(bank + 1), RiverId(river))
        );
    }

    let check = |game: &mut Game| {
        let mut full = game.clone();
        refresh_visibility(&rules, &mut full);
        publish_incremental(&rules, game, None, None, &[], None);
        assert_eq!(
            serde_json::to_vec(game).unwrap(),
            serde_json::to_vec(&full).unwrap()
        );
    };
    game.rng.gameplay = crate::rng::Rng::stock_gameplay(58_302);
    let mut expected_rng = game.rng.gameplay.clone();
    let mut pool = keys.to_vec();
    game.units.relocate(first, PlotId(13)).unwrap();
    game.units.relocate(second, PlotId(5)).unwrap();
    check(&mut game);
    for id in [RiverId(1), RiverId(2)] {
        let index = expected_rng.below(pool.len() as u32).unwrap() as usize;
        assert_eq!(
            game.systems.geography.river_names[&id].name_key(),
            Some(pool.remove(index))
        );
    }
    assert!(!game.systems.geography.river_names.contains_key(&RiverId(3)));
    assert_eq!(game.rng.gameplay, expected_rng);

    assert!(
        game.players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&PlotId(9))
    );
    check(&mut game);
    assert_eq!(
        game.systems.geography.river_names[&RiverId(3)].name_key(),
        Some(pool[0])
    );
}

#[test]
fn river_names_follow_ordered_passage_and_a_return_from_fog() {
    let mut rules = crate::rules::Ruleset::stock();
    let keys = ["Nile", "Po", "Seine"];
    rules.river_names = Some(keys.map(|name| river_name(name, None)).to_vec());
    let mut game = sight_scenario(&rules, 0);
    let actor = PlayerId(0);
    let mover = add_sight_unit(&mut game, actor, PlotId(1), UnitKind::Warrior);
    refresh_visibility(&rules, &mut game);
    for (bank, river) in [(1, 3), (7, 2), (13, 1)] {
        assert!(
            game.board
                .set_river_id(PlotId(bank), PlotId(bank + 1), RiverId(river))
        );
    }
    game.rng.gameplay = crate::rng::Rng::stock_gameplay(58_302);
    let mut expected_rng = game.rng.gameplay.clone();
    refresh_visibility(&rules, &mut game);
    assert!(game.systems.geography.river_names.is_empty());
    assert_eq!(game.rng.gameplay, expected_rng);
    let mut stationary = game.clone();
    add_sight_unit(&mut stationary, actor, PlotId(1), UnitKind::Warrior);
    publish_incremental(&rules, &mut stationary, None, None, &[], None);
    publish_incremental(&rules, &mut game, None, None, &[], None);
    stationary.units.get_mut(mover).unwrap().plot = PlotId(14);
    game.units.get_mut(mover).unwrap().plot = PlotId(14);
    let passage = PassageSight {
        actor,
        participants: vec![mover],
        waypoints: [7, 1]
            .into_iter()
            .map(|p| crate::query::movement::TransitWaypoint {
                plot: PlotId(p),
                embarked: 0,
            })
            .collect(),
    };
    check_incremental_sight(&rules, &mut game, Some(&passage), BTreeSet::from([actor]));
    check_incremental_sight(
        &rules,
        &mut stationary,
        Some(&passage),
        BTreeSet::from([actor]),
    );
    let mut pool = keys.to_vec();
    let names = &game.systems.geography.river_names;
    for river in [2, 3, 1] {
        let expected = expected_rng.below(pool.len() as u32).unwrap() as usize;
        assert_eq!(
            names[&RiverId(river)].name_key(),
            Some(pool.remove(expected))
        );
    }
    assert_eq!(game.rng.gameplay, expected_rng);
    assert!(
        !stationary
            .systems
            .geography
            .river_names
            .contains_key(&RiverId(3))
    );
}

#[test]
fn river_names_accept_a_waypoint_without_final_unit_sight_of_the_bank() {
    let mut rules = crate::rules::Ruleset::stock();
    let keys = ["Nile", "Po"];
    rules.river_names = Some(keys.map(|name| river_name(name, None)).to_vec());
    let mut game = sight_scenario(&rules, 0);
    let actor = PlayerId(0);
    let mover = add_sight_unit(&mut game, actor, PlotId(1), UnitKind::Warrior);
    publish_incremental(&rules, &mut game, None, None, &[], None);
    let remote = RiverId(5);
    let crossed = RiverId(8);
    assert!(game.board.set_river_id(PlotId(1), PlotId(2), remote));
    assert!(game.board.set_river_id(PlotId(7), PlotId(8), crossed));
    game.units.relocate(mover, PlotId(14)).unwrap();
    let passage = PassageSight {
        actor,
        participants: vec![mover],
        waypoints: vec![crate::query::movement::TransitWaypoint {
            plot: PlotId(7),
            embarked: 0,
        }],
    };
    let mut oracle = game.clone();
    refresh_visibility_with_passage(&rules, &mut oracle, Some(&passage), &[]);
    let mut expected = game.rng.gameplay.clone();
    let chosen = expected.below(keys.len() as u32).unwrap() as usize;
    publish_incremental(&rules, &mut game, Some(&passage), None, &[], None);
    assert_eq!(
        serde_json::to_vec(&game).unwrap(),
        serde_json::to_vec(&oracle).unwrap()
    );
    let names = &game.systems.geography.river_names;
    assert_eq!(names[&crossed].name_key(), Some(keys[chosen]));
    assert_eq!(names[&crossed].discoverer, actor);
    assert!(!names.contains_key(&remote));
    assert!(
        !game
            .players
            .get(actor)
            .unwrap()
            .visible
            .contains(&PlotId(7))
    );
    assert_eq!(game.rng.gameplay, expected);
}

#[test]
fn river_names_prefer_discoverers_and_reserve_other_major_names() {
    let mut rules = crate::rules::Ruleset::stock();
    rules.river_names = Some(vec![
        river_name("Thames", Some(CivilizationKind::England)),
        river_name("Po", Some(CivilizationKind::Rome)),
        river_name("Danube", None),
        river_name("Yangtze", Some(CivilizationKind::China)),
        river_names::RiverNameDefinition {
            key: "nile".into(),
            name: "Nile".into(),
            civilizations: vec![CivilizationKind::Egypt],
        },
    ]);
    let mut game = sight_scenario(&rules, 1);
    let (observer, explorer, defeated, city_state) =
        (PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3));
    for (id, civ) in [
        (observer, CivilizationKind::England),
        (explorer, CivilizationKind::Egypt),
        (defeated, CivilizationKind::Rome),
        (city_state, CivilizationKind::China),
    ] {
        game.players.get_mut(id).unwrap().civilization = Some(PlayerCivilization::Major(civ));
    }
    game.players.get_mut(defeated).unwrap().alive = false;
    let observer_unit = add_sight_unit(&mut game, observer, PlotId(1), UnitKind::Warrior);
    let explorer_unit = add_sight_unit(&mut game, explorer, PlotId(13), UnitKind::Warrior);
    refresh_visibility(&rules, &mut game);
    game.units.get_mut(observer_unit).unwrap().plot = PlotId(10);
    for bank in 1..=4 {
        assert!(
            game.board
                .set_river_id(PlotId(bank), PlotId(bank + 1), RiverId(bank))
        );
    }
    assert!(game.board.set_river_id(PlotId(15), PlotId(16), RiverId(1)));
    add_sight_unit(&mut game, city_state, PlotId(3), UnitKind::Warrior);
    // Resolve first-contact quest draws before measuring river-name draws.
    for major in [explorer, observer] {
        assert!(game.players.get_mut(major).unwrap().met.insert(city_state));
        crate::diplomacy::on_players_met(&rules, &mut game, major, city_state);
    }
    game.rng.gameplay = crate::rng::Rng::stock_gameplay(940_412);
    let mut expected_rng = game.rng.gameplay.clone();
    refresh_visibility(&rules, &mut game);
    assert!(game.systems.geography.river_names.is_empty());
    // Keep the remote bank uncharted by the observer, and make the explorer
    // approach the shared River from the already charted end.
    game.units.get_mut(explorer_unit).unwrap().plot = PlotId(2);
    refresh_visibility(&rules, &mut game);
    let names = &game.systems.geography.river_names;
    assert_eq!(names[&RiverId(1)].name_key(), Some("nile"));
    assert_eq!(names[&RiverId(1)].discoverer, explorer);
    expected_rng.below(1).unwrap();
    let mut fallback = vec!["Danube", "Yangtze"];
    for id in [RiverId(2), RiverId(3)] {
        let index = expected_rng.below(fallback.len() as u32).unwrap() as usize;
        assert_eq!(names[&id].name_key(), Some(fallback.remove(index)));
    }
    assert!(!names.contains_key(&RiverId(4)));
    assert_eq!(game.rng.gameplay, expected_rng);
    let view = PlayerView::new(&rules, &game).unwrap();
    assert!(!view.is_visible(PlotId(1)));
    assert_eq!(
        view.known_river_names_at(PlotId(1)).collect::<Vec<_>>(),
        vec![(RiverId(1), "Nile")]
    );
    assert_eq!(view.known_river_names_at(PlotId(16)).count(), 0);
    game.board.get_mut(PlotId(2)).unwrap().terrain = Terrain::Coast;
    let view = PlayerView::new(&rules, &game).unwrap();
    assert_eq!(
        view.known_river_names_at(PlotId(1)).next(),
        Some((RiverId(1), "Nile"))
    );

    game.units.get_mut(observer_unit).unwrap().plot = PlotId(3);
    refresh_visibility(&rules, &mut game);
    let named = &game.systems.geography.river_names[&RiverId(4)];
    assert_eq!(
        (named.discoverer, named.name_key()),
        (observer, Some("Thames"))
    );
    expected_rng.below(1).unwrap();
    assert_eq!(game.rng.gameplay, expected_rng);
}

#[test]
fn river_names_publish_after_an_ordinary_move() {
    let mut rules = crate::rules::Ruleset::stock();
    rules.river_names = Some(vec![river_name("Nile", None)]);
    let mut game = sight_scenario(&rules, 0);
    let actor = PlayerId(0);
    assert!(game.board.set_river_id(PlotId(4), PlotId(5), RiverId(1)));
    assert!(game.board.set_river(PlotId(2), PlotId(3), true));
    let unit = add_sight_unit(&mut game, actor, PlotId(1), UnitKind::Warrior);
    game.units
        .get_mut(unit)
        .unwrap()
        .reset_movement(crate::MovementPoints::from_whole(2));
    refresh_visibility(&rules, &mut game);
    assert!(game.systems.geography.river_names.is_empty());
    let mut expected = game.rng.clone();
    expected.gameplay.below(1).unwrap();
    let mut simulator = crate::engine::Simulator {
        rules: rules.into(),
        game,
    };
    simulator
        .execute(
            actor,
            crate::engine::Command::MoveUnit {
                unit,
                to: PlotId(2),
            },
        )
        .unwrap();
    let view = simulator.player_view().unwrap();
    assert_eq!(
        view.known_river_names_at(PlotId(4)).next(),
        Some((RiverId(1), "Nile"))
    );
    assert_eq!(simulator.game.rng.gameplay, expected.gameplay);
    assert_eq!(simulator.game.rng.map, expected.map);
    assert_eq!(simulator.game.rng.policy, expected.policy);
}

#[test]
fn river_names_credit_a_mover_before_its_earlier_seat_military_ally() {
    let mut rules = crate::rules::Ruleset::stock();
    rules.river_names = Some(vec![river_name("Nile", None)]);
    let mut game = sight_scenario(&rules, 0);
    let (ally, actor) = (PlayerId(0), PlayerId(1));
    let unit = add_sight_unit(&mut game, actor, PlotId(4), UnitKind::Warrior);
    game.systems.diplomacy.alliances.insert(
        1,
        crate::diplomacy::Alliance {
            a: ally,
            b: actor,
            kind: crate::diplomacy::AllianceKind::Military,
            experience: 8000,
            until: game.turn + 5,
            boost_elapsed: 0,
        },
    );
    let bank = PlotId(9);
    let river = RiverId(2);
    assert!(game.board.set_river_id(bank, PlotId(10), river));
    publish_incremental(&rules, &mut game, None, None, &[], None);
    assert!(game.systems.geography.river_names.is_empty());
    game.units.get_mut(unit).unwrap().plot = PlotId(10);
    let passage = PassageSight {
        actor,
        participants: vec![unit],
        waypoints: vec![crate::query::movement::TransitWaypoint {
            plot: PlotId(7),
            embarked: 0,
        }],
    };
    check_incremental_sight(&rules, &mut game, Some(&passage), BTreeSet::from([actor]));
    assert!(game.players.get(ally).unwrap().visible.contains(&bank));
    assert_eq!(game.systems.geography.river_names[&river].discoverer, actor);
    assert_eq!(
        PlayerView::new(&rules, &game)
            .unwrap()
            .known_river_names_at(bank)
            .next(),
        Some((river, "Nile"))
    );
}

#[test]
fn river_names_use_shared_recipient_transitions_only_during_unit_additions() {
    let mut rules = crate::rules::Ruleset::stock();
    rules.river_names = Some(vec![river_name("Nile", None)]);
    let mut game = sight_scenario(&rules, 0);
    let (ally, actor) = (PlayerId(0), PlayerId(1));
    let (start, destination, bank, river) = (PlotId(6), PlotId(7), PlotId(9), RiverId(2));
    let mover = add_sight_unit(&mut game, actor, start, UnitKind::Warrior);
    assert!(game.board.set_river_id(bank, PlotId(10), river));
    crate::lifecycle::insert_city(
        &mut game,
        City {
            owner: actor,
            founder: actor,
            plot: bank,
            ..City::default()
        },
    );
    refresh_visibility(&rules, &mut game);
    assert!(game.players.get(actor).unwrap().visible.contains(&bank));
    assert!(!game.players.get(ally).unwrap().visible.contains(&bank));
    assert!(game.systems.geography.river_names.is_empty());
    game.systems.diplomacy.alliances.insert(
        1,
        crate::diplomacy::Alliance {
            a: ally,
            b: actor,
            kind: crate::diplomacy::AllianceKind::Military,
            experience: 8000,
            until: game.turn + 5,
            boost_elapsed: 0,
        },
    );
    let mut only_sharing = game.clone();
    refresh_visibility(&rules, &mut only_sharing);
    assert!(
        only_sharing
            .players
            .get(ally)
            .unwrap()
            .visible
            .contains(&bank)
    );
    assert!(only_sharing.systems.geography.river_names.is_empty());
    assert_eq!(only_sharing.rng.gameplay, game.rng.gameplay);

    let mut sites = intelligence::Sites::new(&game);
    game.units.get_mut(mover).unwrap().plot = destination;
    let mut full = game.clone();
    refresh_visibility_with_passage(&rules, &mut full, None, &[mover]);
    assert!(refresh_visibility_for_changes(
        &rules,
        &mut game,
        None,
        &BTreeSet::from([actor]),
        &BTreeSet::from([start, destination]),
        &[mover],
        &mut sites,
        None,
    ));
    assert_eq!(game.systems.geography.river_names[&river].discoverer, actor);
    assert_eq!(
        serde_json::to_value(game).unwrap(),
        serde_json::to_value(full).unwrap()
    );
}

#[test]
fn river_names_require_a_unit_sight_transition_with_city_sight_present() {
    let mut rules = crate::rules::Ruleset::stock();
    rules.river_names = Some(vec![river_name("Nile", None)]);
    let mut game = sight_scenario(&rules, 0);
    let actor = PlayerId(0);
    let (bank, other_bank, river) = (PlotId(7), PlotId(8), RiverId(2));
    assert!(game.board.set_river_id(bank, other_bank, river));
    let city = crate::lifecycle::insert_city(
        &mut game,
        City {
            owner: actor,
            founder: actor,
            plot: bank,
            territory: BTreeSet::from([bank, other_bank]),
            ..City::default()
        },
    );
    let unit = add_sight_unit(&mut game, actor, PlotId(1), UnitKind::Warrior);
    let mut expected = game.rng.gameplay.clone();
    refresh_visibility(&rules, &mut game);
    assert!(game.players.get(actor).unwrap().visible.contains(&bank));
    game.units.get_mut(unit).unwrap().plot = bank;
    refresh_visibility(&rules, &mut game);
    assert!(game.systems.geography.river_names.is_empty());
    assert_eq!(game.rng.gameplay, expected);
    game.units.get_mut(unit).unwrap().plot = PlotId(1);
    game.players.get_mut(actor).unwrap().cities.clear();
    game.cities.remove(city);
    refresh_visibility(&rules, &mut game);
    assert!(!game.players.get(actor).unwrap().visible.contains(&bank));
    game.units.get_mut(unit).unwrap().plot = bank;
    refresh_visibility(&rules, &mut game);
    assert_eq!(game.systems.geography.river_names[&river].discoverer, actor);
    expected.below(1).unwrap();
    assert_eq!(game.rng.gameplay, expected);
}

#[test]
fn river_names_accept_legacy_saves_without_replaying_already_visible_plots() {
    let rules = std::sync::Arc::new(crate::rules::Ruleset::stock());
    assert!(
        serde_json::to_value(&*rules)
            .unwrap()
            .get("river_names")
            .is_none()
    );
    let mut game = crate::setup::new_game(&rules, crate::setup::GameConfig::default()).unwrap();
    assert!(!game.systems.geography.river_names.is_empty());
    game.systems.geography.river_names.clear();
    let actor = game.active_player;
    let origin = game.players.get(actor).unwrap().units[0];
    let bank = game.units.get(origin).unwrap().plot;
    let other_bank = game
        .board
        .neighbors(bank)
        .into_iter()
        .find(|&plot| {
            game.players.get(actor).unwrap().visible.contains(&plot)
                && !matches!(
                    game.board.get(plot).unwrap().terrain,
                    Terrain::Ocean | Terrain::Coast
                )
        })
        .unwrap();
    assert!(game.board.set_river_id(bank, other_bank, RiverId(u32::MAX)));
    let simulator = crate::engine::Simulator::new(rules.clone(), game).unwrap();
    let snapshot = simulator.snapshot_json().unwrap();
    let mut saved: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    assert!(
        saved["game"]["systems"]["geography"]
            .get("river_names")
            .is_none()
    );
    let mut loaded =
        crate::engine::Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
    let expected = loaded.game.rng.gameplay.clone();
    refresh_visibility(&rules, &mut loaded.game);
    assert!(loaded.game.systems.geography.river_names.is_empty());
    assert_eq!(loaded.game.rng.gameplay, expected);

    let river = RiverId(u32::MAX);
    saved["game"]["systems"]["geography"]["river_names"] = serde_json::json!({
        river.0.to_string(): {"name_key": "nile", "discoverer": actor, "banks": [bank, other_bank]},
    });
    let historical =
        crate::engine::Simulator::from_snapshot_json(rules.clone(), &saved.to_string()).unwrap();
    let name = &historical.game.systems.geography.river_names[&river];
    assert_eq!(name.name_key(), Some("nile"));
    assert_eq!(name.stock_name_ordinal(), None);
    assert_eq!(
        historical
            .player_view()
            .unwrap()
            .known_river_names_at(bank)
            .next(),
        Some((river, "Nile River")),
    );
}
