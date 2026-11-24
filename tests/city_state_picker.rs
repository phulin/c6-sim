use super::city_state_opening::found_city_state_capital;
use c6_sim::{
    Simulator,
    diplomacy::{city_state_definition, has_suzerain_ability},
    ids::PlayerId,
    model::{Game, PlayerKind},
    research::layout,
    rng::Rng,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::{collections::BTreeSet, process::Command, sync::Arc};

#[path = "support/opening_name_draws.rs"]
mod opening_name_draws;
use opening_name_draws::{assert_opening_gameplay_matches, name_draw_count};

fn keys(keys: &[&str]) -> Option<Vec<String>> {
    Some(keys.iter().map(|key| (*key).into()).collect())
}

fn identities(game: &Game) -> Vec<&str> {
    game.systems
        .diplomacy
        .city_states
        .values()
        .map(|state| state.identity.key())
        .collect()
}

fn advance_opening_draws(
    expected: &mut Rng,
    game: &Game,
    city_states: usize,
    agenda_tickets: [u32; 4],
) {
    for _ in 0..(4 + city_states + 2) * 128 {
        expected.below(100).unwrap();
    }
    for ticket in agenda_tickets {
        assert_eq!(expected.below(20), Some(ticket));
    }
    for size in [3, 3, 3, 3, 6, 3, 4, 4, 5] {
        expected.below(size).unwrap();
    }
    for _ in 0..name_draw_count(game) {
        expected.next_u64();
    }
}

#[test]
fn picker_creates_named_cities_with_their_catalog_abilities_and_saves_the_roster() {
    let rules = Arc::new(Ruleset::stock());
    let selected = ["geneva", "valletta", "vatican_city"];
    let game = new_game(
        &rules,
        GameConfig {
            city_state_pool: keys(&selected),
            ..GameConfig::default()
        },
    )
    .unwrap();
    assert_eq!(
        identities(&game).into_iter().collect::<BTreeSet<_>>(),
        BTreeSet::from(selected)
    );
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let mut starts = Vec::new();
    let roster: Vec<_> = sim
        .game
        .systems
        .diplomacy
        .city_states
        .keys()
        .copied()
        .collect();
    for &id in &roster {
        let state = &sim.game.systems.diplomacy.city_states[&id];
        let def = city_state_definition(state.identity.key()).unwrap();
        let player = sim.game.players.get(id).unwrap();
        assert_eq!(player.kind, PlayerKind::CityState);
        assert_eq!(player.civilization, def.key);
        assert_eq!(player.name, def.name);
        assert_eq!(state.category, def.category);
        assert_eq!(player.capital, None);
        assert!(player.cities.is_empty());
        let start = player
            .units
            .iter()
            .filter_map(|&id| sim.game.units.get(id))
            .find(|unit| unit.kind == "settler")
            .unwrap()
            .plot;
        assert!(
            starts
                .iter()
                .all(|&other| sim.game.board.distance(start, other).unwrap() >= 4)
        );
        starts.push(start);

        let city_id = found_city_state_capital(&mut sim, id);
        assert_eq!(sim.game.players.get(id).unwrap().cities, [city_id]);
        let city = sim.game.cities.get(city_id).unwrap();
        assert_eq!(city.owner, id);
        assert_eq!(city.name, def.name);
        assert_eq!(city.plot, start);
        assert_eq!(sim.game.board.get(start).unwrap().city, Some(city_id));
        assert!(
            sim.game.units.iter().any(|(_, unit)| {
                unit.owner == id && unit.kind == "warrior" && unit.plot == start
            })
        );
    }
    for id in roster {
        let state = &sim.game.systems.diplomacy.city_states[&id];
        let def = city_state_definition(state.identity.key()).unwrap();
        sim.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .envoys
            .insert(id, 3);
        assert!(has_suzerain_ability(&sim.game, PlayerId(0), def.ability));
    }
    let snapshot = sim.snapshot_json().unwrap();
    assert!(!snapshot.contains("\"city_state_pool\""));
    let loaded = Simulator::from_snapshot_json(rules, &snapshot).unwrap();
    assert_eq!(loaded.snapshot_json().unwrap(), snapshot);
}

#[test]
fn stock_picker_uses_the_dependent_count_permutation() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            seed: 591_941,
            city_states: 5,
            ..GameConfig::default()
        },
    )
    .unwrap();
    assert_eq!(
        identities(&game),
        ["preslav", "geneva", "brussels", "rapa_nui", "buenos_aires"]
    );
    for (&id, state) in &game.systems.diplomacy.city_states {
        let def = city_state_definition(state.identity.key()).unwrap();
        let player = game.players.get(id).unwrap();
        assert_eq!((&*player.name, &*player.civilization), (def.name, def.key));
        assert_eq!(player.capital, None);
    }
    let mut expected = Rng::stock_gameplay(1_201_474_121);
    assert_eq!(
        game.research_layout,
        layout::generate(&rules, &mut expected).unwrap()
    );
    advance_opening_draws(&mut expected, &game, 5, [15, 17, 11, 15]);
    assert_eq!(game.rng.gameplay, expected);

    game.rng.gameplay.next_u64();
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let loaded = Simulator::from_snapshot_json(rules, &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(identities(&loaded.game), identities(&sim.game));
    assert_eq!(loaded.game.rng, sim.game.rng);
    assert_eq!(loaded.game.research_layout, sim.game.research_layout);
}

#[test]
fn picker_uses_gameplay_seed_and_is_independent_of_key_order_and_map_seed() {
    let rules = Ruleset::stock();
    let pool = ["zanzibar", "valletta", "geneva", "yerevan", "vatican_city"];
    let config = GameConfig {
        seed: 17,
        map_seed: Some(21),
        city_state_pool: keys(&pool),
        ..GameConfig::default()
    };
    let game = new_game(&rules, config.clone()).unwrap();
    assert_eq!(identities(&game), ["vatican_city", "zanzibar", "valletta"]);
    let mut expected = Rng::stock_gameplay(29_146_735);
    assert_eq!(
        game.research_layout,
        layout::generate(&rules, &mut expected).unwrap()
    );
    advance_opening_draws(&mut expected, &game, 3, [9, 7, 19, 9]);
    assert_eq!(game.rng.gameplay, expected);
    let mut reordered = config.clone();
    reordered.city_state_pool.as_mut().unwrap().reverse();
    let same = new_game(&rules, reordered).unwrap();
    assert_eq!(identities(&same), identities(&game));
    assert_eq!(same.rng, game.rng);

    let other_game_seed = new_game(
        &rules,
        GameConfig {
            seed: 18,
            ..config.clone()
        },
    )
    .unwrap();
    assert_eq!(
        identities(&other_game_seed),
        ["zanzibar", "valletta", "geneva"]
    );
    let different_map_seed = new_game(
        &rules,
        GameConfig {
            map_seed: Some(22),
            ..config
        },
    )
    .unwrap();
    assert_eq!(identities(&different_map_seed), identities(&game));
    assert_opening_gameplay_matches(&different_map_seed, &game);
    assert_eq!(different_map_seed.rng.policy, game.rng.policy);
    assert_ne!(different_map_seed.rng.map, game.rng.map);
}

#[test]
fn picker_caps_the_physical_roster_and_validates_keys_even_at_zero_count() {
    let mut rules = Ruleset::stock();
    rules.future_layout = Default::default();
    for (count, pool, expected, state, agenda_tickets) in [
        (
            u32::MAX,
            keys(&["geneva"]),
            vec!["geneva"],
            3_425_959_115,
            [16, 7, 3, 18],
        ),
        (3, keys(&[]), vec![], 591_941, [14, 18, 17, 6]),
        (0, keys(&["geneva"]), vec![], 2_931_538_842, [18, 17, 6, 1]),
        (0, None, vec![], 899_892_879, [1, 1, 19, 15]),
    ] {
        let game = new_game(
            &rules,
            GameConfig {
                city_states: count,
                city_state_pool: pool,
                seed: 591_941,
                ..GameConfig::default()
            },
        )
        .unwrap();
        assert_eq!(identities(&game), expected);
        let mut expected_rng = Rng::stock_gameplay(state);
        advance_opening_draws(&mut expected_rng, &game, expected.len(), agenda_tickets);
        assert_eq!(game.rng.gameplay, expected_rng);
        assert!(game.cities.is_empty());
        assert_eq!(
            game.players
                .iter()
                .filter(|(_, p)| p.kind == PlayerKind::CityState)
                .count(),
            expected.len()
        );
    }
    for (pool, expected) in [
        (
            keys(&["geneva", "city_state"]),
            "unknown city-state key \"city_state\"",
        ),
        (
            keys(&["geneva", "geneva"]),
            "duplicate city-state key \"geneva\"",
        ),
    ] {
        let error = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                city_state_pool: pool,
                ..GameConfig::default()
            },
        )
        .unwrap_err();
        assert_eq!(error, expected);
    }
}

#[test]
fn game_config_distinguishes_the_stock_roster_from_an_empty_pool() {
    let config = GameConfig::default();
    let stock = serde_json::to_value(&config).unwrap();
    assert!(stock.get("city_state_pool").is_none());
    assert_eq!(serde_json::from_value::<GameConfig>(stock).unwrap(), config);
    let config = GameConfig {
        city_state_pool: keys(&[]),
        ..config
    };
    let custom = serde_json::to_value(&config).unwrap();
    assert_eq!(custom["city_state_pool"], serde_json::json!([]));
    assert_eq!(
        serde_json::from_value::<GameConfig>(custom).unwrap(),
        config
    );
}

#[test]
fn cli_accepts_key_lists_and_rejects_invalid_keys_and_load_overrides() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_c6-sim"))
            .args(["--action-budget", "0", "--json"])
            .args(args)
            .output()
            .unwrap()
    };
    for (args, expected_city_states) in [
        (&["--city-state-picker", "geneva, valletta"][..], 2),
        (&["--city-state-picker", "none"][..], 0),
        (
            &["--city-state-picker", "geneva", "--city-states", "0"][..],
            0,
        ),
    ] {
        let output = run(args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let summary: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let opening = &summary["games"][0];
        assert_eq!(opening["players"], 6 + expected_city_states);
        assert_eq!(opening["cities"], 0);
    }
    for (args, error) in [
        (
            &["--city-state-picker", "missing"][..],
            "unknown city-state key \"missing\"",
        ),
        (
            &["--city-state-picker", "geneva,geneva"][..],
            "duplicate city-state key \"geneva\"",
        ),
        (
            &["--city-state-picker", "geneva,"][..],
            "requires comma-separated nonempty keys",
        ),
        (
            &["--load", "unused.json", "--city-state-picker", "none"][..],
            "--city-state-picker only applies to new games",
        ),
        (
            &["--load", "unused.json", "--city-states", "0"][..],
            "--city-states only applies to new games",
        ),
    ] {
        let output = run(args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(error));
    }
}
