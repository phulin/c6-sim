use c6_sim::model::ImprovementKind;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use std::sync::Arc;

use c6_sim::{
    Simulator,
    environment::{self, DisasterKind, Event},
    hex::Board,
    ids::PlotId,
    model::{Game, Plot, Terrain},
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
