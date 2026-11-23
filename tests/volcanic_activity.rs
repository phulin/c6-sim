use std::{collections::BTreeSet, sync::Arc};

use c6_sim::{
    Simulator,
    environment::{self, DisasterKind, Event, VolcanoActivity, VolcanoSite},
    geography::{self, NaturalWonder},
    hex::Board,
    ids::PlotId,
    model::{Game, Plot, Terrain},
    rng::Rng,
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
    game.systems.environment.volcano_sites = None;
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
fn a_site_can_erupt_on_its_activation_turn_then_deactivate() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules);
    let actor = game.active_player;
    game.systems
        .environment
        .hazards
        .entry(SITE)
        .or_default()
        .volcano = true;
    game.systems.environment.volcano_sites = Some(vec![VolcanoSite {
        plot: SITE,
        discoverer: Some(actor),
        name_ordinal: Some(0),
        active_since: None,
    }]);
    // One expected round forces the activity gate to use its zero bound.
    game.world.turn_limit = game.turn + 1;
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
    for state in [&mut game, &mut hot] {
        state.rng.gameplay = Rng::stock_gameplay(0);
        state.turn += 1;
        environment::on_round(&rules, state);
        let site = state.systems.environment.volcano_sites.as_ref().unwrap()[0];
        assert_eq!(site.active_since, Some(state.turn));
        assert_eq!(
            environment::volcano_activity(state, SITE),
            Some(VolcanoActivity::Erupting)
        );
        assert!(!environment::disaster_eligible(
            state,
            DisasterKind::Volcano,
            SITE
        ));
    }
    assert_eq!(current_eruptions(&game), current_eruptions(&hot));
    assert_eq!(current_eruptions(&game)[0].1, 3);
    let mut expected = Rng::stock_gameplay(0);
    for _ in 0..3 {
        expected.next_u64();
    }
    assert_eq!(game.rng.gameplay, expected);
    assert_eq!(game.rng.map, hot.rng.map);
    assert_eq!(game.rng.policy, hot.rng.policy);

    game.turn += 1;
    assert_eq!(
        environment::volcano_activity(&game, SITE),
        Some(VolcanoActivity::Erupting)
    );
    assert!(environment::disaster_eligible(
        &game,
        DisasterKind::Volcano,
        SITE
    ));
    environment::on_round(&rules, &mut game);
    assert_eq!(
        game.systems.environment.volcano_sites.as_ref().unwrap()[0].active_since,
        None
    );
    assert!(current_eruptions(&game).is_empty());
    for _ in 0..2 {
        assert_eq!(
            environment::volcano_activity(&game, SITE),
            Some(VolcanoActivity::Erupting)
        );
        game.turn += 1;
    }
    assert_eq!(
        environment::volcano_activity(&game, SITE),
        Some(VolcanoActivity::Dormant)
    );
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
    older["game"]["systems"]["environment"]
        .as_object_mut()
        .unwrap()
        .remove("volcano_sites");
    let mut legacy = Simulator::from_snapshot_json(Arc::clone(&rules), &older.to_string()).unwrap();
    assert!(legacy.game.systems.environment.hazards[&site].volcano);
    assert_eq!(
        environment::volcano_activity(&legacy.game, site),
        Some(VolcanoActivity::Dormant)
    );

    legacy.game.turn += 1;
    environment::on_round(&rules, &mut legacy.game);
    assert!(
        legacy
            .game
            .systems
            .environment
            .volcano_sites
            .as_ref()
            .unwrap()
            .iter()
            .any(|candidate| candidate.plot == site && candidate.discoverer.is_none())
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
fn both_eyjafjallajokull_tiles_share_one_authored_eruption() {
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
    environment::resolve_disaster(&sim.rules, &mut sim.game, DisasterKind::Volcano, SITE, 2);
    let eruptions = current_eruptions(&sim.game);
    assert_eq!(eruptions, [(SITE, 2, affected.as_slice())]);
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
}

#[test]
fn authored_vesuvius_eruption_can_reach_the_wrapped_outer_ring_at_minimal_intensity() {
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
    for _ in 0..50 {
        game.turn += 1;
        environment::resolve_disaster(&rules, &mut game, DisasterKind::Volcano, site, 3);
        let affected = current_eruptions(&game)[0].2;
        assert!(affected.windows(2).all(|ids| ids[0] < ids[1]));
        assert!(
            affected
                .iter()
                .all(|&plot| matches!(game.board.distance(site, plot), Some(1 | 2)))
        );
        assert_eq!(rng, game.rng);
        if affected.contains(&wrapped_outer) {
            return;
        }
    }
    panic!("expected a wrapped second-ring impact");
}

#[test]
fn scheduled_vesuvius_eruption_uses_adjacent_effects_and_can_add_culture() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules);
    game.systems.environment.disaster_intensity = DisasterIntensity::Heavy;
    let site = PlotId(6 * WIDTH);
    geography::place_wonder(
        &mut game,
        NaturalWonder::MountVesuvius,
        BTreeSet::from([site]),
    )
    .unwrap();
    let (near, far) = (PlotId(site.0 + WIDTH - 1), PlotId(site.0 + WIDTH - 2));
    for plot in [near, far] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.resource = Some("wheat".into());
    }

    game.rng.gameplay = Rng::stock_gameplay(0);
    let mut expected = game.rng.clone();
    for _ in 0..14 {
        expected.gameplay.next_u64();
    }
    game.turn += 1;
    environment::on_round(&rules, &mut game);

    // One world draw, nine adjacent damage rolls and four fertility rolls.
    assert_eq!(game.rng, expected);
    assert_eq!(current_eruptions(&game), [(site, 3, &[near][..])]);
    assert_eq!(
        DisasterKind::Volcano.eruption_name(3),
        Some("Megacolossal Eruption")
    );
    assert_eq!(game.board.get(near).unwrap().resource, None);
    assert_eq!(
        game.board.get(far).unwrap().resource.as_deref(),
        Some("wheat")
    );
    let hazard = &game.systems.environment.hazards[&near];
    assert!(hazard.volcanic_soil);
    assert_eq!(hazard.fertility.culture, 100);
    assert_eq!(
        hazard.fertility.food + hazard.fertility.production + hazard.fertility.science,
        0
    );

    let mut loaded: Game = serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
    loaded.turn += 2;
    assert_eq!(
        environment::volcano_activity(&loaded, site),
        Some(VolcanoActivity::Erupting)
    );
    assert!(current_eruptions(&loaded).is_empty());
    loaded.turn += 1;
    assert_eq!(
        environment::volcano_activity(&loaded, site),
        Some(VolcanoActivity::Active)
    );
}
