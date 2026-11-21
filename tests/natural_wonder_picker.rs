use c6_sim::{
    geography::{NaturalWonder, definition, natural_wonder_defs},
    ids::PlotId,
    model::{Game, Terrain},
    rules::Ruleset,
    setup::{GameConfig, Temperature, new_game},
};
use std::{collections::BTreeSet, path::Path, process::Command};

fn keys(keys: &[&str]) -> Option<Vec<String>> {
    Some(keys.iter().map(|key| (*key).into()).collect())
}

fn placements(game: &Game) -> Vec<(NaturalWonder, BTreeSet<PlotId>)> {
    game.systems
        .geography
        .wonders
        .values()
        .map(|wonder| (wonder.kind, wonder.tiles.clone()))
        .collect()
}

#[test]
fn picker_samples_only_selected_wonders_and_ignores_input_order() {
    let rules = Ruleset::stock();
    let pool = [
        "matterhorn",
        "mato_tipila",
        "fountain_of_youth",
        "ik_kil",
        "mount_vesuvius",
    ];
    let config = GameConfig {
        seed: 17,
        map_seed: Some(21),
        natural_wonder_pool: keys(&pool),
        ..GameConfig::default()
    };
    let game = new_game(&rules, config.clone()).unwrap();
    let placed = placements(&game);
    assert_eq!(placed.len(), 4);
    assert!(
        placed
            .iter()
            .all(|(kind, _)| pool.contains(&definition(*kind).key))
    );

    let mut reordered = config.clone();
    reordered.natural_wonder_pool.as_mut().unwrap().reverse();
    let same = new_game(&rules, reordered).unwrap();
    assert_eq!(
        serde_json::to_value(&game).unwrap(),
        serde_json::to_value(&same).unwrap()
    );

    let other_game_seed = new_game(&rules, GameConfig { seed: 18, ..config }).unwrap();
    assert_eq!(placements(&other_game_seed), placed);
    assert_eq!(other_game_seed.rng.map, game.rng.map);
}

#[test]
fn omitted_picker_and_explicit_full_catalog_produce_the_same_game() {
    let rules = Ruleset::stock();
    let config = GameConfig::default();
    let from_omission = serde_json::to_value(&config).unwrap();
    assert!(from_omission.get("natural_wonder_pool").is_none());
    let default = new_game(&rules, serde_json::from_value(from_omission).unwrap()).unwrap();
    let full = new_game(
        &rules,
        GameConfig {
            natural_wonder_pool: Some(
                natural_wonder_defs()
                    .iter()
                    .rev()
                    .map(|definition| definition.key.into())
                    .collect(),
            ),
            ..config
        },
    )
    .unwrap();
    assert!(!placements(&default).is_empty());
    assert_eq!(
        serde_json::to_value(&default).unwrap(),
        serde_json::to_value(&full).unwrap()
    );
}

#[test]
fn small_or_ineligible_pools_do_not_fall_back_to_other_wonders() {
    let rules = Ruleset::stock();
    let singleton = new_game(
        &rules,
        GameConfig {
            natural_wonder_pool: keys(&["matterhorn"]),
            ..GameConfig::default()
        },
    )
    .unwrap();
    assert_eq!(placements(&singleton).len(), 1);
    assert_eq!(placements(&singleton)[0].0, NaturalWonder::Matterhorn);

    let config = GameConfig {
        width: 8,
        height: 8,
        major_players: 1,
        city_states: 0,
        temperature: Temperature::Cold,
        natural_wonder_pool: Some(Vec::new()),
        ..GameConfig::default()
    };
    let config_json = serde_json::to_value(&config).unwrap();
    assert_eq!(config_json["natural_wonder_pool"], serde_json::json!([]));
    let empty = new_game(&rules, serde_json::from_value(config_json).unwrap()).unwrap();
    assert!(placements(&empty).is_empty());
    assert!(empty.systems.geography.initialized);
    assert!(!empty.systems.geography.continents.is_empty());
    assert!(
        empty
            .board
            .plots
            .iter()
            .filter(|p| p.terrain == Terrain::Desert)
            .count()
            < 4
    );

    let ineligible = new_game(
        &rules,
        GameConfig {
            natural_wonder_pool: keys(&["sahara_el_beyda"]),
            ..config
        },
    )
    .unwrap();
    assert!(placements(&ineligible).is_empty());
    assert_eq!(
        ineligible.systems.geography.continents,
        empty.systems.geography.continents
    );
}

#[test]
fn picker_rejects_unknown_and_duplicate_keys_before_map_generation() {
    let rules = Ruleset::stock();
    for (pool, expected) in [
        (
            &["matterhorn", "kakadu"],
            "unknown natural wonder key \"kakadu\"",
        ),
        (
            &["matterhorn", "matterhorn"],
            "duplicate natural wonder key \"matterhorn\"",
        ),
    ] {
        let error = new_game(
            &rules,
            GameConfig {
                width: 0,
                natural_wonder_pool: keys(pool),
                ..GameConfig::default()
            },
        )
        .unwrap_err();
        assert_eq!(error, expected);
    }
}

#[test]
fn cli_accepts_key_lists_and_none_and_saves_only_the_placed_wonders() {
    let save = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("natural-wonder-picker-{}.json", std::process::id()));
    for (value, expected) in [
        (
            "matterhorn, fountain_of_youth",
            &["FountainOfYouth", "Matterhorn"][..],
        ),
        ("none", &[][..]),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_c6-sim"))
            .args([
                "--action-budget",
                "0",
                "--natural-wonder-picker",
                value,
                "--save",
            ])
            .arg(&save)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let snapshot = std::fs::read(&save).unwrap();
        std::fs::remove_file(&save).unwrap();
        let snapshot: serde_json::Value = serde_json::from_slice(&snapshot).unwrap();
        let game = &snapshot["game"];
        assert!(game.get("natural_wonder_pool").is_none());
        let placed: BTreeSet<_> = game["systems"]["geography"]["wonders"]
            .as_object()
            .unwrap()
            .values()
            .map(|wonder| wonder["kind"].as_str().unwrap())
            .collect();
        assert_eq!(placed, expected.iter().copied().collect());
    }
}

#[test]
fn cli_rejects_malformed_keys_and_load_overrides() {
    for (args, expected) in [
        (
            &["--natural-wonder-picker"][..],
            "missing value for --natural-wonder-picker",
        ),
        (
            &["--natural-wonder-picker", "matterhorn,"][..],
            "requires comma-separated nonempty keys",
        ),
        (
            &["--natural-wonder-picker", "missing"][..],
            "unknown natural wonder key \"missing\"",
        ),
        (
            &["--natural-wonder-picker", "uluru, uluru"][..],
            "duplicate natural wonder key \"uluru\"",
        ),
        (
            &["--load", "unused.json", "--natural-wonder-picker", "none"][..],
            "--natural-wonder-picker only applies to new games",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_c6-sim"))
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(expected), "{error}");
    }
}
