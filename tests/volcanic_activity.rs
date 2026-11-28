use c6_sim::model::ResourceKind;
use std::{collections::BTreeSet, sync::Arc};

use c6_sim::{
    Simulator,
    environment::{self, DisasterKind, Event, VolcanoActivity},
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
        tile.resource = Some(ResourceKind::Wheat);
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
        game.board.get(far).unwrap().resource,
        Some(ResourceKind::Wheat)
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
