use c6_sim::{
    Simulator,
    diplomacy::{CITY_STATE_ROSTER, city_state_definition, has_suzerain_ability},
    ids::PlayerId,
    model::{Game, PlayerKind},
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::{collections::BTreeSet, process::Command, sync::Arc};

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

#[test]
fn picker_creates_named_cities_with_their_catalog_abilities_and_saves_the_roster() {
    let rules = Arc::new(Ruleset::stock());
    let selected = ["geneva", "valletta", "vatican_city"];
    let mut game = new_game(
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
    let mut starts = Vec::new();
    for (&id, state) in &game.systems.diplomacy.city_states {
        let def = city_state_definition(state.identity.key()).unwrap();
        let player = game.players.get(id).unwrap();
        assert_eq!(player.kind, PlayerKind::CityState);
        assert_eq!(player.civilization, def.key);
        assert_eq!(player.name, def.name);
        assert_eq!(state.category, def.category);
        let city_id = player.capital.unwrap();
        assert_eq!(player.cities, [city_id]);
        let city = game.cities.get(city_id).unwrap();
        assert_eq!(city.owner, id);
        assert_eq!(city.name, def.name);
        assert_eq!(game.board.get(city.plot).unwrap().city, Some(city_id));
        assert_eq!(game.units.get(player.units[0]).unwrap().plot, city.plot);
        assert!(
            starts
                .iter()
                .all(|&other| game.board.distance(city.plot, other).unwrap() >= 4)
        );
        starts.push(city.plot);
        game.players
            .get_mut(PlayerId(0))
            .unwrap()
            .envoys
            .insert(id, 3);
        assert!(has_suzerain_ability(&game, PlayerId(0), def.ability));
    }
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    assert!(!snapshot.contains("\"city_state_pool\""));
    let loaded = Simulator::from_snapshot_json(rules, &snapshot).unwrap();
    assert_eq!(loaded.snapshot_json().unwrap(), snapshot);
}

#[test]
fn picker_uses_map_seed_and_is_independent_of_key_order_and_map_generation() {
    let rules = Ruleset::stock();
    let pool = ["zanzibar", "valletta", "geneva", "yerevan", "vatican_city"];
    let config = GameConfig {
        seed: 17,
        map_seed: Some(21),
        city_state_pool: keys(&pool),
        ..GameConfig::default()
    };
    let game = new_game(&rules, config.clone()).unwrap();
    assert_eq!(identities(&game).len(), 3);
    assert!(identities(&game).iter().all(|key| pool.contains(key)));
    let mut reordered = config.clone();
    reordered.city_state_pool.as_mut().unwrap().reverse();
    let same = new_game(&rules, reordered).unwrap();
    assert_eq!(identities(&same), identities(&game));

    let other_game_seed = new_game(
        &rules,
        GameConfig {
            seed: 18,
            ..config.clone()
        },
    )
    .unwrap();
    assert_eq!(identities(&other_game_seed), identities(&game));
    let different_map_seed = new_game(
        &rules,
        GameConfig {
            map_seed: Some(22),
            ..config.clone()
        },
    )
    .unwrap();
    assert_ne!(
        identities(&different_map_seed)
            .into_iter()
            .collect::<BTreeSet<_>>(),
        identities(&game).into_iter().collect::<BTreeSet<_>>()
    );

    let legacy = new_game(
        &rules,
        GameConfig {
            city_state_pool: None,
            ..config
        },
    )
    .unwrap();
    let legacy_keys: Vec<_> = CITY_STATE_ROSTER
        .iter()
        .take(3)
        .map(|def| def.key)
        .collect();
    assert_eq!(identities(&legacy), legacy_keys);
    assert_eq!(game.rng, legacy.rng);
    assert_eq!(
        serde_json::to_value(&game.board).unwrap(),
        serde_json::to_value(&legacy.board).unwrap()
    );
}

#[test]
fn picker_caps_the_physical_roster_and_validates_keys_even_at_zero_count() {
    let rules = Ruleset::stock();
    for (count, pool, expected) in [
        (u32::MAX, keys(&["geneva"]), vec!["geneva"]),
        (3, keys(&[]), vec![]),
        (0, keys(&["geneva"]), vec![]),
    ] {
        let game = new_game(
            &rules,
            GameConfig {
                city_states: count,
                city_state_pool: pool,
                ..GameConfig::default()
            },
        )
        .unwrap();
        assert_eq!(identities(&game), expected);
        assert_eq!(game.cities.len(), expected.len());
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
fn game_config_distinguishes_an_omitted_picker_from_an_empty_pool() {
    let config = GameConfig::default();
    let legacy = serde_json::to_value(&config).unwrap();
    assert!(legacy.get("city_state_pool").is_none());
    assert_eq!(
        serde_json::from_value::<GameConfig>(legacy).unwrap(),
        config
    );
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
    for (args, expected_cities) in [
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
        assert_eq!(summary["games"][0]["cities"], expected_cities);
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
