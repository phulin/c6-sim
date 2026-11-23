use std::{collections::BTreeSet, sync::Arc};

use c6_sim::{
    Simulator,
    environment::{self, DisasterKind, Event, VolcanoActivity},
    geography::{self, NaturalWonder},
    hex::Board,
    ids::PlotId,
    model::{Game, Plot, Terrain},
    rules::Ruleset,
    setup::{DisasterIntensity, GameConfig, new_game},
};
use serde_json::{Value, json};

const WIDTH: u32 = 16;
const HEIGHT: u32 = 12;
const SITE: PlotId = PlotId(6 * WIDTH + 7);
const NEXT_SITE: PlotId = PlotId(SITE.0 + 1);

fn config() -> GameConfig {
    GameConfig {
        width: WIDTH,
        height: HEIGHT,
        major_players: 1,
        city_states: 0,
        barbarians: false,
        ..GameConfig::default()
    }
}

fn fixture(rules: &Ruleset) -> Game {
    let mut game = new_game(rules, config()).unwrap();
    game.board = Board::new(
        WIDTH,
        HEIGHT,
        true,
        Plot {
            terrain: Terrain::Mountain,
            ..Plot::default()
        },
    );
    game.units = Default::default();
    game.world.camps.clear();
    game.systems.npc.villages.clear();
    game.systems.geography.wonders.clear();
    game.systems.environment.hazards.clear();
    game.systems.environment.events.clear();
    game.systems.environment.disaster_intensity = DisasterIntensity::Hyperreal;
    game
}

fn current_eruptions(game: &Game) -> Vec<(PlotId, u32, &[PlotId])> {
    game.systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Disaster {
                turn,
                kind: DisasterKind::Volcano,
                epicenter,
                severity,
                affected,
                ..
            } if *turn == game.turn => Some((*epicenter, *severity, affected.as_slice())),
            _ => None,
        })
        .collect()
}

#[test]
fn ordinary_site_warns_before_erupting_and_returns_to_dormant() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules);
    game.systems
        .environment
        .hazards
        .entry(SITE)
        .or_default()
        .volcano = true;
    assert_eq!(
        environment::volcano_activity(&game, SITE),
        Some(VolcanoActivity::Dormant)
    );
    assert!(!environment::disaster_eligible(
        &game,
        DisasterKind::Volcano,
        SITE
    ));

    let mut hot = game.clone();
    hot.systems.environment.climate_phase = 7;
    let mut activation = None;
    let mut eruption = false;
    let mut expiration = false;
    for _ in 0..1200 {
        let previous = environment::volcano_activity(&game, SITE).unwrap();
        let expected_expiry = game
            .systems
            .environment
            .volcano_active_until
            .get(&SITE)
            .copied();
        let prior_rng = game.rng.clone();
        let mut gameplay = prior_rng.gameplay.clone();
        gameplay.below(4_990).unwrap();
        for state in [&mut game, &mut hot] {
            state.turn += 1;
            environment::on_round(&rules, state);
        }
        assert_eq!(game.rng.gameplay, gameplay);
        assert_eq!(game.rng.map, prior_rng.map);
        assert_eq!(game.rng.policy, prior_rng.policy);
        assert_eq!(current_eruptions(&game), current_eruptions(&hot));
        let current = environment::volcano_activity(&game, SITE).unwrap();
        assert_eq!(environment::volcano_activity(&hot, SITE), Some(current));
        if expected_expiry == Some(game.turn) {
            assert_eq!(current, VolcanoActivity::Dormant);
            assert!(
                !game
                    .systems
                    .environment
                    .volcano_active_until
                    .contains_key(&SITE)
            );
            expiration = true;
        }
        if previous == VolcanoActivity::Dormant && current == VolcanoActivity::Active {
            activation = Some(game.turn);
            assert!(current_eruptions(&game).is_empty());
            assert!(environment::disaster_eligible(
                &game,
                DisasterKind::Volcano,
                SITE
            ));
        }
        if current == VolcanoActivity::Erupting {
            assert!(game.turn > activation.unwrap());
            assert!(previous != VolcanoActivity::Dormant);
            assert_eq!(current_eruptions(&game).len(), 1);
            assert!(!environment::disaster_eligible(
                &game,
                DisasterKind::Volcano,
                SITE
            ));
            eruption = true;
        }
        if eruption && expiration {
            return;
        }
    }
    panic!("expected warning, eruption and expiration within 1200 rounds");
}

#[test]
fn activity_round_trips_and_missing_metadata_keeps_old_sites_dormant() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(&rules, config()).unwrap();
    let (&site, _) = game
        .systems
        .environment
        .hazards
        .iter()
        .find(|&(id, h)| h.volcano && geography::volcano_profile(&game, *id).is_none())
        .unwrap();
    let invalid = game
        .board
        .ids()
        .find(|&id| {
            game.board.get(id).unwrap().terrain == Terrain::Grassland
                && !game.systems.environment.hazards[&id].volcano
                && geography::natural_wonder_at(&game, id).is_none()
        })
        .unwrap();
    game.systems
        .environment
        .volcano_active_until
        .insert(site, game.turn + 25);
    let mut simulator = Simulator::new(Arc::clone(&rules), game).unwrap();
    let snapshot = simulator.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
    assert_eq!(
        environment::volcano_activity(&replay.game, site),
        Some(VolcanoActivity::Active)
    );
    for game in [&mut simulator.game, &mut replay.game] {
        game.turn += 1;
        environment::on_round(&rules, game);
    }
    assert_eq!(
        simulator.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );

    let mut older: Value = serde_json::from_str(&snapshot).unwrap();
    let environment = &mut older["game"]["systems"]["environment"];
    let active = environment
        .as_object_mut()
        .unwrap()
        .remove("volcano_active_until")
        .unwrap();
    let legacy = Simulator::from_snapshot_json(Arc::clone(&rules), &older.to_string()).unwrap();
    assert!(legacy.game.systems.environment.hazards[&site].volcano);
    assert_eq!(
        environment::volcano_activity(&legacy.game, site),
        Some(VolcanoActivity::Dormant)
    );

    for invalid in [invalid, PlotId(WIDTH * HEIGHT + 1)] {
        let mut wire = older.clone();
        let mut active = active.clone();
        active[invalid.0.to_string()] = json!(99);
        wire["game"]["systems"]["environment"]["volcano_active_until"] = active;
        assert!(Simulator::from_snapshot_json(Arc::clone(&rules), &wire.to_string()).is_err());
    }

    let mut false_site = older;
    let mut active = active;
    active[invalid.0.to_string()] = json!(99);
    let environment = &mut false_site["game"]["systems"]["environment"];
    environment["volcano_active_until"] = active;
    environment["hazards"][invalid.0.to_string()]["volcano"] = json!(true);
    assert!(Simulator::from_snapshot_json(Arc::clone(&rules), &false_site.to_string()).is_err());
}

#[test]
fn both_eyjafjallajokull_tiles_share_one_natural_eruption() {
    let rules = Arc::new(Ruleset::stock());
    let mut sim = Simulator {
        game: fixture(&rules),
        rules,
    };

    sim.game.systems.environment.disaster_intensity = DisasterIntensity::Minimal;
    for plot in [SITE, NEXT_SITE] {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Tundra;
    }
    let footprint = BTreeSet::from([SITE, NEXT_SITE]);
    geography::place_wonder(
        &mut sim.game,
        NaturalWonder::Eyjafjallajokull,
        footprint.clone(),
    )
    .unwrap();
    let actor = sim.game.active_player;
    let remembered = sim.game.board.get(SITE).unwrap().clone();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.known_plots.insert(SITE, remembered);
    player.visible = [NEXT_SITE].into();
    let view = sim.player_view().unwrap();
    assert!(view.known_plot(SITE).is_some());
    assert_eq!(
        view.visible_volcano_activity_at(NEXT_SITE),
        Some(VolcanoActivity::Active)
    );
    assert_eq!(view.visible_volcano_activity_at(SITE), None);
    assert_eq!(
        environment::volcano_activity(&sim.game, SITE),
        Some(VolcanoActivity::Active)
    );
    assert!(environment::disaster_eligible(
        &sim.game,
        DisasterKind::Volcano,
        SITE
    ));
    assert!(!environment::disaster_eligible(
        &sim.game,
        DisasterKind::Volcano,
        NEXT_SITE
    ));

    let mut affected: Vec<_> = footprint
        .iter()
        .flat_map(|&plot| sim.game.board.neighbors(plot))
        .filter(|plot| !footprint.contains(plot))
        .collect();
    affected.sort_unstable();
    affected.dedup();
    assert_eq!(affected.len(), 8);
    let fertile_plot = affected[0];
    sim.game.board.get_mut(fertile_plot).unwrap().terrain = Terrain::Grassland;
    sim.game.systems.environment.climate_phase = 4;
    sim.game.players.get_mut(actor).unwrap().visible = footprint.clone().into();
    for _ in 0..2500 {
        sim.game.turn += 1;
        environment::on_round(&sim.rules, &mut sim.game);
        let eruptions = current_eruptions(&sim.game);
        if let [(source, severity, plots)] = eruptions.as_slice() {
            assert_eq!(*source, SITE);
            assert!((2..=3).contains(severity));
            assert_eq!(*plots, affected);
            let view = sim.player_view().unwrap();
            for plot in footprint {
                assert_eq!(
                    view.visible_volcano_activity_at(plot),
                    Some(VolcanoActivity::Erupting)
                );
                assert!(!environment::disaster_eligible(
                    &sim.game,
                    DisasterKind::Volcano,
                    plot
                ));
            }
            let hazard = &sim.game.systems.environment.hazards[&fertile_plot];
            assert!(hazard.volcanic_soil);
            assert_eq!(hazard.fertility, hazard.desertifiable_fertility);
            assert_eq!(
                (hazard.fertility.food, hazard.fertility.production),
                (100, 100)
            );
            assert!(sim.game.systems.environment.volcano_active_until.is_empty());
            sim.game.turn += 1;
            assert_eq!(
                environment::volcano_activity(&sim.game, SITE),
                Some(VolcanoActivity::Active)
            );
            return;
        }
        assert!(eruptions.is_empty());
    }
    panic!("expected a natural eruption at Eyjafjallajökull");
}

#[test]
fn major_eruption_can_reach_the_wrapped_outer_ring_at_minimal_intensity() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules);
    game.systems.environment.disaster_intensity = DisasterIntensity::Minimal;
    let site = PlotId(6 * WIDTH);
    geography::place_wonder(
        &mut game,
        NaturalWonder::MountVesuvius,
        BTreeSet::from([site]),
    )
    .unwrap();
    let wrapped_outer = PlotId(site.0 + WIDTH - 2);
    assert_eq!(game.board.distance(site, wrapped_outer), Some(2));
    environment::resolve_disaster(&rules, &mut game, DisasterKind::Volcano, site, 2);
    let rings = current_eruptions(&game)[0].2;
    assert_eq!(rings.len(), 6);
    assert!(
        rings
            .iter()
            .all(|&plot| game.board.distance(site, plot) == Some(1))
    );

    let rng = game.rng.clone();
    for _ in 0..2200 {
        game.turn += 1;
        environment::on_round(&rules, &mut game);
        let eruptions = current_eruptions(&game);
        if eruptions.is_empty() {
            continue;
        }
        let [(source, severity, affected)] = eruptions[..] else {
            panic!("expected one natural eruption");
        };
        assert_eq!(
            DisasterKind::Volcano.eruption_name(severity),
            Some("Megacolossal Eruption")
        );
        assert_eq!(source, site);
        assert!(affected.windows(2).all(|ids| ids[0] < ids[1]));
        assert!(
            affected
                .iter()
                .all(|&plot| matches!(game.board.distance(site, plot), Some(1 | 2)))
        );
        assert_eq!(rng.map, game.rng.map);
        assert_eq!(rng.policy, game.rng.policy);
        if affected.contains(&wrapped_outer) {
            return;
        }
    }
    panic!("expected a wrapped second-ring impact");
}
