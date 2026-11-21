use std::{process::Command, sync::Arc};

use c6_sim::{
    Simulator,
    environment::{self, DisasterKind, Event},
    ids::PlotId,
    model::{Game, Improvement, Terrain},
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
    let seed = (0..)
        .find(|&seed| Rng::new(seed).below(100).unwrap() < 2)
        .unwrap();

    for (level, intensity) in LEVELS.into_iter().enumerate() {
        assert_eq!(level.to_string().parse(), Ok(intensity));
        let mut input = legacy_config.clone();
        input["disaster_intensity"] = json!(level);
        let config = serde_json::from_value(input).unwrap();
        let mut game = new_game(&rules, config).unwrap();
        assert_eq!(game.systems.environment.disaster_intensity, intensity);
        assert_eq!(serde_json::to_value(&game.board).unwrap(), default_board);
        assert_eq!(game.rng, default_game.rng);
        game.rng.gameplay = Rng::new(seed);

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
        assert!(disaster(&sim.game).is_some());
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
fn higher_levels_start_more_and_stronger_disasters() {
    let rules = Ruleset::stock();
    let original = new_game(&rules, config()).unwrap();
    let candidates = environment::disaster_candidates(&original);
    let mut outcomes = Vec::new();
    for intensity in LEVELS {
        let mut count = 0;
        let mut severity_total = 0;
        for seed in 0..2000 {
            let mut game = original.clone();
            game.systems.environment.disaster_intensity = intensity;
            game.rng.gameplay = Rng::new(seed);
            environment::on_round(&rules, &mut game);
            let result = disaster(&game);
            if let Some((_, _, severity)) = result {
                count += 1;
                severity_total += severity;
            }
            assert_eq!(game.rng.map, original.rng.map);
            assert_eq!(game.rng.policy, original.rng.policy);

            if intensity == DisasterIntensity::Moderate {
                let mut legacy = Rng::new(seed);
                let expected = (legacy.below(100).unwrap() < 8).then(|| {
                    let index = legacy.below(candidates.len() as u32).unwrap();
                    let (kind, epicenter) = candidates[index as usize];
                    (kind, epicenter, legacy.below(3).unwrap() + 1)
                });
                assert_eq!(result, expected);
                assert_eq!(game.rng.gameplay, legacy);
            }
        }
        assert!(count > 0);
        outcomes.push((count, severity_total));
    }

    for ((low_count, low_severity), (high_count, high_severity)) in
        outcomes.iter().zip(outcomes.iter().skip(1))
    {
        assert!(low_count < high_count, "{outcomes:?}");
        assert!(
            low_severity * high_count < high_severity * low_count,
            "{outcomes:?}"
        );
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
    let mut minimal = new_game(&rules, config()).unwrap();
    minimal.systems.environment.disaster_intensity = DisasterIntensity::Minimal;
    minimal.world.co2 = 20_000_000;
    // A roll between the cold and warm thresholds at level 0.
    let seed = (0..)
        .find(|&seed| Rng::new(seed).below(100) == Some(10))
        .unwrap();
    minimal.rng.gameplay = Rng::new(seed);
    let mut cold = minimal.clone();
    cold.world.co2 = 0;
    environment::on_round(&rules, &mut cold);
    assert!(disaster(&cold).is_none());

    let mut hyperreal = minimal.clone();
    hyperreal.systems.environment.disaster_intensity = DisasterIntensity::Hyperreal;
    environment::on_round(&rules, &mut minimal);
    environment::on_round(&rules, &mut hyperreal);
    assert!(disaster(&minimal).is_some());
    assert_eq!(minimal.systems.environment.climate_phase, 7);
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
    assert_eq!(sea_rise(&minimal), sea_rise(&hyperreal));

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
fn scheduled_drought_uses_the_selected_severity_and_keeps_weather_draws_stable() {
    let rules = Ruleset::stock();
    let mut original = new_game(&rules, config()).unwrap();
    for tile in &mut original.board.plots {
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        tile.river = false;
        tile.feature = None;
    }
    let center = PlotId(original.board.width + 3);
    original.board.get_mut(center).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    let candidates = environment::disaster_candidates(&original);
    let selected = candidates
        .iter()
        .position(|&c| c == (DisasterKind::Drought, center))
        .unwrap() as u32;
    for (severity, turns) in [(1, 5), (3, 10)] {
        let (seed, expected_rng) = (0..20_000)
            .find_map(|seed| {
                let mut rng = Rng::new(seed);
                (rng.below(100).unwrap() < 8
                    && rng.below(candidates.len() as u32) == Some(selected)
                    && rng.below(3).unwrap() + 1 == severity)
                    .then_some((seed, rng))
            })
            .unwrap();
        let mut game = original.clone();
        game.rng.gameplay = Rng::new(seed);
        environment::on_round(&rules, &mut game);
        assert_eq!(
            disaster(&game),
            Some((DisasterKind::Drought, center, severity))
        );
        assert_eq!(
            game.systems.environment.hazards[&center].drought_until,
            game.turn + turns
        );
        assert!(
            game.board
                .get(center)
                .unwrap()
                .improvement
                .as_ref()
                .unwrap()
                .pillaged
        );
        assert!(game.systems.environment.weather.is_empty());
        assert_eq!(game.rng.gameplay, expected_rng);
        assert_eq!(game.rng.map, original.rng.map);
        assert_eq!(game.rng.policy, original.rng.policy);
    }
}
