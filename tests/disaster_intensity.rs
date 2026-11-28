#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use std::{process::Command, sync::Arc};

use c6_sim::{
    Simulator,
    environment::{self, DisasterKind, Event, StormEndpoint, StormTrack},
    geography::{self, NaturalWonder},
    hex::Board,
    ids::PlotId,
    model::{City, Feature, Game, Governor, Improvement, Plot, Terrain},
    rng::Rng,
    rules::Ruleset,
    setup::{DisasterIntensity, GameConfig, GameSpeed, new_game},
    yields::Yields,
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
    let mut hyperreal = warm.clone();
    hyperreal.systems.environment.disaster_intensity = DisasterIntensity::Hyperreal;
    vegetation_fixture::advance_climate_to(&rules, &mut warm, 7);
    vegetation_fixture::advance_climate_to(&rules, &mut hyperreal, 7);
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

// The center followed by its six neighbors clockwise, starting southeast.
const DROUGHT_FOOTPRINT: [PlotId; 7] = [
    PlotId(53),
    PlotId(65),
    PlotId(64),
    PlotId(52),
    PlotId(40),
    PlotId(41),
    PlotId(54),
];
const OUTSIDE_DROUGHT: PlotId = PlotId(55);

fn drought_fixture(rules: &Ruleset) -> Game {
    let mut game = new_game(rules, config()).unwrap();
    game.turn += 1;
    game.world.turn_limit = 21;
    game.board = Board::new(
        12,
        8,
        false,
        Plot {
            terrain: Terrain::Desert,
            ..Default::default()
        },
    );
    game.systems.geography.river_names.clear();
    game.systems.geography.wonders.clear();
    game.systems.environment.hazards.clear();
    game.systems.environment.volcano_sites = Some(Vec::new());
    for plot in DROUGHT_FOOTPRINT.into_iter().chain([OUTSIDE_DROUGHT]) {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    }
    game
}

#[test]
fn scheduled_droughts_process_all_seven_plots_and_roll_every_damage_row() {
    let rules = Ruleset::stock();
    let original = drought_fixture(&rules);
    let [
        center,
        mine,
        outback_station,
        mekewap,
        protected_farm,
        _,
        hacienda,
    ] = DROUGHT_FOOTPRINT;
    let candidates: Vec<_> = environment::disaster_candidates(&original)
        .into_iter()
        .filter_map(|(kind, plot)| (kind == DisasterKind::Drought).then_some(plot))
        .collect();
    assert_eq!(candidates, [center]);

    for (severity, speed, turns, seed, rng_state) in [
        (1, GameSpeed::Standard, 5, 8, 791356889),
        (3, GameSpeed::Standard, 10, 117, 89321701),
        (1, GameSpeed::Online, 2, 8, 791356889),
    ] {
        let mut game = original.clone();
        game.systems.environment.speed_percent = speed.percent();
        game.rng.gameplay = Rng::stock_gameplay(seed);
        let actor = game.active_player;
        for (plot, kind, pillaged) in [
            (center, "farm", false),
            (mine, "mine", false),
            (outback_station, "outback_station", true),
            (mekewap, "mekewap", false),
            (protected_farm, "farm", false),
            (hacienda, "hacienda", false),
        ] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.owner = (plot != center).then_some(actor);
            tile.improvement = Some(Improvement {
                kind: kind.into(),
                pillaged,
            });
        }
        game.cities.insert(City {
            owner: actor,
            plot: OUTSIDE_DROUGHT,
            territory: [mine, outback_station, mekewap, hacienda].into(),
            ..Default::default()
        });
        let protected_city = game.cities.insert(City {
            owner: actor,
            plot: PlotId(56),
            territory: [protected_farm].into(),
            ..Default::default()
        });
        game.players
            .get_mut(actor)
            .unwrap()
            .governors
            .push(Governor {
                kind: "liang".into(),
                city: Some(protected_city),
                promotions: ["reinforced_materials".into()].into(),
                established_turn: 0,
                ..Governor::default()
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
        assert_eq!(affected, &DROUGHT_FOOTPRINT);
        assert!(affected.iter().all(|plot| {
            game.systems.environment.hazards[plot].drought_until == game.turn + turns
        }));
        assert!(
            !game
                .systems
                .environment
                .hazards
                .contains_key(&OUTSIDE_DROUGHT)
        );
        let pillaged = |plot| {
            game.board
                .get(plot)
                .unwrap()
                .improvement
                .as_ref()
                .map(|i| i.pillaged)
        };
        assert_eq!(pillaged(center), Some(false));
        assert_eq!(pillaged(mine), Some(false));
        assert_eq!(pillaged(mekewap), Some(true));
        assert_eq!(pillaged(protected_farm), Some(false));
        let damaged_or_destroyed = (severity == 1).then_some(true);
        assert_eq!(pillaged(outback_station), damaged_or_destroyed);
        assert_eq!(pillaged(hacienda), damaged_or_destroyed);
        assert!(game.systems.environment.weather.is_empty());
        assert_eq!(game.rng.gameplay, Rng::stock_gameplay(rng_state));
        assert_eq!(game.rng.map, original.rng.map);
        assert_eq!(game.rng.policy, original.rng.policy);
        game.turn += turns - 1;
        assert_eq!(environment::plot_yield_adjustment(&game, center).food, -100);
        game.turn += 1;
        assert_eq!(environment::plot_yield_adjustment(&game, center).food, 0);
    }
}

#[test]
fn scheduled_drought_origin_draw_is_uniform_even_after_a_prior_drought() {
    let rules = Ruleset::stock();
    let mut game = drought_fixture(&rules);
    let prior = PlotId(57);
    for plot in std::iter::once(prior).chain(game.board.neighbors(prior)) {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Plains;
    }
    game.systems.environment.events.push(Event::Disaster {
        turn: 1,
        kind: DisasterKind::Drought,
        epicenter: prior,
        severity: 1,
        affected: std::iter::once(prior)
            .chain(game.board.neighbors(prior))
            .collect(),
        river: None,
    });
    // The world ticket selects Withering Drought and the 2-entry roll selects index 1.
    game.rng.gameplay = Rng::stock_gameplay(117);
    environment::on_round(&rules, &mut game);
    let Event::Disaster {
        kind,
        epicenter,
        severity,
        ..
    } = game.systems.environment.events.last().unwrap()
    else {
        panic!("missing a second drought");
    };
    assert_eq!(
        (*kind, *epicenter, *severity),
        (DisasterKind::Drought, prior, 3)
    );
    assert_eq!(game.rng.gameplay, Rng::stock_gameplay(89321701));
}

#[test]
fn scheduled_drought_removes_extra_yields_after_each_plots_damage_rows() {
    let rules = Ruleset::stock();
    let mut game = drought_fixture(&rules);
    let [center, _, culture, ..] = DROUGHT_FOOTPRINT;
    game.systems.environment.climate_phase = 5;
    let center_hazard = game.systems.environment.hazards.entry(center).or_default();
    center_hazard.fertility.food = 800;
    center_hazard.fertility.production = 500;
    center_hazard.desertifiable_fertility.food = 100;
    game.systems
        .environment
        .hazards
        .entry(culture)
        .or_default()
        .fertility
        .culture = 200;
    game.systems
        .environment
        .hazards
        .entry(OUTSIDE_DROUGHT)
        .or_default()
        .fertility
        .food = 100;
    game.rng.gameplay = Rng::stock_gameplay(117);

    environment::on_round(&rules, &mut game);

    let hazards = &game.systems.environment.hazards;
    assert_eq!(hazards[&center].fertility.food, 700);
    assert_eq!(hazards[&center].fertility.production, 400);
    assert_eq!(hazards[&center].desertifiable_fertility, Yields::ZERO);
    assert_eq!(hazards[&culture].fertility.culture, 100);
    assert_eq!(hazards[&OUTSIDE_DROUGHT].fertility.food, 100);
    assert_eq!(game.rng.gameplay, Rng::stock_gameplay(1935779272));
}

#[test]
fn stock_drought_coastal_admission_counts_ice_in_connected_water() {
    let rules = Ruleset::stock();
    let mut game = drought_fixture(&rules);
    game.board = Board::new(18, 8, false, Plot::default());
    let center = PlotId(4 * 18 + 4);
    let eligible =
        |game: &Game| environment::disaster_eligible(game, DisasterKind::Drought, center);

    let first_water = PlotId(4 * 18 + 6);
    game.board.get_mut(first_water).unwrap().terrain = Terrain::Coast;
    for plot in (first_water.0 + 1..first_water.0 + 9).map(PlotId) {
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Coast;
        tile.feature = Some(Feature::Ice);
    }
    assert!(eligible(&game));
    let last_water = game.board.get_mut(PlotId(first_water.0 + 9)).unwrap();
    last_water.terrain = Terrain::Coast;
    last_water.feature = Some(Feature::Ice);
    assert!(!eligible(&game));
    game.board.get_mut(first_water).unwrap().feature = Some(Feature::Ice);
    assert!(eligible(&game));
}

#[test]
fn scheduled_drought_rejects_a_ring_tile_only_when_the_storm_track_records_it() {
    let rules = Ruleset::stock();
    let mut game = drought_fixture(&rules);
    let [center, hit, ..] = DROUGHT_FOOTPRINT;
    let state = &mut game.systems.environment;
    state.events.push(Event::Disaster {
        turn: 1,
        kind: DisasterKind::Blizzard,
        epicenter: hit,
        severity: 1,
        affected: vec![hit],
        river: None,
    });
    state.storm_tracks.push(StormTrack {
        kind: DisasterKind::Blizzard,
        severity: 1,
        end_turn: 4,
        endpoints: vec![StormEndpoint { turn: 1, plot: hit }],
        preview_direction: 0,
        name: None,
        affected: Vec::new(),
    });
    assert!(environment::disaster_eligible(
        &game,
        DisasterKind::Drought,
        center
    ));
    game.systems.environment.storm_tracks[0].affected.push(hit);
    assert!(!environment::disaster_eligible(
        &game,
        DisasterKind::Drought,
        center
    ));
}

#[test]
fn stock_drought_treats_natural_wonders_as_features() {
    let rules = Ruleset::stock();
    let mut game = drought_fixture(&rules);
    game.units = Default::default();
    game.systems.npc.villages.clear();
    let [center, wonder, ..] = DROUGHT_FOOTPRINT;
    assert!(environment::disaster_eligible(
        &game,
        DisasterKind::Drought,
        center
    ));
    geography::place_wonder(&mut game, NaturalWonder::IkKil, [wonder].into()).unwrap();
    assert!(game.board.get(wonder).unwrap().feature.is_none());
    assert!(!environment::disaster_eligible(
        &game,
        DisasterKind::Drought,
        center
    ));
}

#[test]
fn scheduled_drought_keeps_wrapped_aliases_in_the_six_neighbor_slots() {
    let rules = Ruleset::stock();
    let mut game = drought_fixture(&rules);
    game.board = Board::new(
        1,
        96,
        true,
        Plot {
            terrain: Terrain::Desert,
            ..Default::default()
        },
    );
    let [north, center, south] = [47, 48, 49].map(PlotId);
    for plot in [north, center, south] {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    }
    game.rng.gameplay = Rng::stock_gameplay(117);

    environment::on_round(&rules, &mut game);

    let Event::Disaster { affected, .. } = game.systems.environment.events.last().unwrap() else {
        panic!("missing scheduled drought");
    };
    assert_eq!(disaster(&game), Some((DisasterKind::Drought, center, 3)));
    assert_eq!(
        affected,
        &[center, south, south, center, north, north, center]
    );
    assert_eq!(game.rng.gameplay, Rng::stock_gameplay(89321701));
}
