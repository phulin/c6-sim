use std::{process::Command, sync::Arc};

use c6_sim::{
    Simulator,
    environment::{self, DisasterKind, Event},
    ids::PlotId,
    model::{City, Game, Improvement, Terrain},
    rng::Rng,
    rules::Ruleset,
    setup::{DisasterIntensity, GameConfig, new_game},
};
use serde_json::{Value, json};

const LEVELS: [DisasterIntensity; 5] = [
    DisasterIntensity::Minimal,
    DisasterIntensity::Light,
    DisasterIntensity::Moderate,
    DisasterIntensity::Heavy,
    DisasterIntensity::Hyperreal,
];

fn config() -> GameConfig {
    GameConfig {
        width: 12,
        height: 8,
        major_players: 1,
        city_states: 0,
        barbarians: false,
        ..GameConfig::default()
    }
}

fn disaster(game: &Game) -> Option<(DisasterKind, PlotId, u32)> {
    game.systems
        .environment
        .events
        .iter()
        .find_map(|e| match e {
            Event::Disaster {
                kind,
                epicenter,
                severity,
                ..
            } => Some((*kind, *epicenter, *severity)),
            _ => None,
        })
}

#[test]
fn setup_and_snapshots_preserve_intensity_and_replay() {
    let rules = Arc::new(Ruleset::stock());
    let legacy_config = serde_json::to_value(config()).unwrap();
    assert!(legacy_config.get("disaster_intensity").is_none());
    let default_config = serde_json::from_value::<GameConfig>(legacy_config.clone()).unwrap();
    assert_eq!(
        default_config.disaster_intensity,
        DisasterIntensity::Moderate
    );
    let default_game = new_game(&rules, default_config).unwrap();
    let default_board = serde_json::to_value(&default_game.board).unwrap();

    for (level, intensity) in LEVELS.into_iter().enumerate() {
        assert_eq!(level.to_string().parse(), Ok(intensity));
        let mut input = legacy_config.clone();
        input["disaster_intensity"] = json!(level);
        let config = serde_json::from_value(input).unwrap();
        let mut game = new_game(&rules, config).unwrap();
        assert_eq!(game.systems.environment.disaster_intensity, intensity);
        assert_eq!(serde_json::to_value(&game.board).unwrap(), default_board);
        assert_eq!(game.rng, default_game.rng);
        game.turn += 1;
        game.rng.gameplay = Rng::new(7);

        let mut sim = Simulator::new(rules.clone(), game).unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        let wire: Value = serde_json::from_str(&snapshot).unwrap();
        let saved_environment = &wire["game"]["systems"]["environment"];
        if intensity == DisasterIntensity::Moderate {
            assert!(saved_environment.get("disaster_intensity").is_none());
        } else {
            assert_eq!(saved_environment["disaster_intensity"], json!(level));
        }
        let mut restored = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
        assert_eq!(
            restored.game.systems.environment.disaster_intensity,
            intensity
        );
        assert_eq!(restored.snapshot_json().unwrap(), snapshot);
        environment::on_round(&rules, &mut sim.game);
        environment::on_round(&rules, &mut restored.game);
        assert_eq!(
            restored.snapshot_json().unwrap(),
            sim.snapshot_json().unwrap()
        );
    }

    for invalid in [json!(-1), json!(5), json!(1.5), json!("2")] {
        let mut input = legacy_config.clone();
        input["disaster_intensity"] = invalid.clone();
        assert!(serde_json::from_value::<GameConfig>(input).is_err());
        let sim = Simulator::new(rules.clone(), default_game.clone()).unwrap();
        let mut wire: Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
        wire["game"]["systems"]["environment"]["disaster_intensity"] = invalid;
        assert!(Simulator::from_snapshot_json(rules.clone(), &wire.to_string()).is_err());
    }
}

#[test]
fn cli_selects_intensity_only_for_new_games() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_c6-sim"))
            .args(args)
            .output()
            .unwrap()
    };
    let help = run(&["--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--disaster-intensity 0|1|2|3|4"));

    for level in ["0", "4"] {
        let output = run(&["--disaster-intensity", level, "--turns", "1", "--json"]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    for (args, message) in [
        (
            &["--disaster-intensity", "5"][..],
            "Disaster Intensity must be an integer from 0 to 4",
        ),
        (
            &["--load", "unused.json", "--disaster-intensity", "2"][..],
            "--disaster-intensity only applies to new games",
        ),
    ] {
        let output = run(args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(message));
    }
}

#[test]
fn climate_progress_and_direct_resolution_use_their_own_inputs() {
    let rules = Ruleset::stock();
    let mut cold = new_game(&rules, config()).unwrap();
    cold.turn += 1;
    cold.systems.environment.disaster_intensity = DisasterIntensity::Minimal;
    let mut warm = cold.clone();
    warm.world.co2 = 20_000_000;
    let mut hyperreal = warm.clone();
    hyperreal.systems.environment.disaster_intensity = DisasterIntensity::Hyperreal;
    environment::on_round(&rules, &mut warm);
    environment::on_round(&rules, &mut hyperreal);
    assert_eq!(warm.systems.environment.climate_phase, 7);
    assert_eq!(hyperreal.systems.environment.climate_phase, 7);
    let sea_rise = |game: &Game| {
        game.systems
            .environment
            .events
            .iter()
            .filter(|event| matches!(event, Event::SeaRise { .. }))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(sea_rise(&warm), sea_rise(&hyperreal));

    let mut scripted = cold.clone();
    scripted.systems.environment.disaster_intensity = DisasterIntensity::Hyperreal;
    let epicenter = environment::disaster_candidates(&cold)[0].1;
    let streams = cold.rng.clone();
    environment::resolve_disaster(
        &rules,
        &mut cold,
        DisasterKind::NuclearAccident,
        epicenter,
        2,
    );
    environment::resolve_disaster(
        &rules,
        &mut scripted,
        DisasterKind::NuclearAccident,
        epicenter,
        2,
    );
    assert_eq!(
        disaster(&cold),
        Some((DisasterKind::NuclearAccident, epicenter, 2))
    );
    assert_eq!(cold.rng, streams);
    scripted.systems.environment.disaster_intensity = DisasterIntensity::Minimal;
    assert_eq!(
        serde_json::to_value(&cold).unwrap(),
        serde_json::to_value(&scripted).unwrap()
    );
}

#[test]
fn scheduled_drought_applies_seven_tile_footprints_and_ordered_damage_rolls() {
    let rules = Ruleset::stock();
    let mut original = new_game(&rules, config()).unwrap();
    original.turn += 1;
    original.world.turn_limit = 21;
    original.board.clear_rivers();
    original.systems.geography.river_names.clear();
    original.systems.geography.wonders.clear();
    for tile in &mut original.board.plots {
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        tile.river = false;
        tile.feature = None;
    }
    let eligible_count = environment::disaster_candidates(&original)
        .into_iter()
        .filter(|(kind, _)| *kind == DisasterKind::Drought)
        .count() as u32;
    for (severity, turns, remove) in [(1, 5, false), (3, 10, false), (3, 10, true)] {
        let (seed, center, mut expected_rng) = (0..20_000)
            .find_map(|seed| {
                let mut game = original.clone();
                game.rng.gameplay = Rng::new(seed);
                environment::on_round(&rules, &mut game);
                let (_, center, _) = disaster(&game).filter(|&(kind, _, actual)| {
                    kind == DisasterKind::Drought && actual == severity
                })?;
                let mut rng = Rng::new(seed);
                rng.below(200);
                rng.below(16 * eligible_count);
                assert_eq!(game.rng.gameplay, rng);
                let would_remove = severity == 3 && rng.below(100).unwrap() < 30;
                (would_remove == remove).then_some((seed, center, rng))
            })
            .unwrap();
        if !remove {
            expected_rng.below(100);
        }
        let mut game = original.clone();
        game.rng.gameplay = Rng::new(seed);
        let actor = game.active_player;
        let center_tile = game.board.get_mut(center).unwrap();
        center_tile.owner = Some(actor);
        center_tile.improvement = Some(Improvement {
            kind: "farm".into(),
            pillaged: false,
        });
        game.cities.insert(City {
            owner: actor,
            territory: [center].into(),
            ..Default::default()
        });
        environment::on_round(&rules, &mut game);
        let affected = game
            .systems
            .environment
            .events
            .iter()
            .find_map(|event| match event {
                Event::Disaster {
                    kind: DisasterKind::Drought,
                    affected,
                    ..
                } => Some(affected),
                _ => None,
            })
            .expect("missing scheduled drought");
        assert_eq!(
            disaster(&game),
            Some((DisasterKind::Drought, center, severity))
        );
        assert_eq!(affected.len(), 7);
        assert!(affected.iter().all(|plot| {
            game.systems.environment.hazards[plot].drought_until == game.turn + turns
        }));
        let improvement = game.board.get(center).unwrap().improvement.as_ref();
        if remove {
            assert!(improvement.is_none());
        } else {
            assert!(improvement.unwrap().pillaged);
        }
        assert!(game.systems.environment.weather.is_empty());
        assert_eq!(game.rng.gameplay, expected_rng);
        assert_eq!(game.rng.map, original.rng.map);
        assert_eq!(game.rng.policy, original.rng.policy);
    }
}
