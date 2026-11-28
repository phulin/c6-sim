use c6_sim::model::WonderKind;
use c6_sim::{
    Simulator,
    action_space::Availability,
    geography::{self, NaturalWonder},
    hex::Board,
    ids::{CityId, PlotId},
    model::{City, Feature, Plot, Production, Terrain, WonderLayout},
    player_view::{ConstructionCategory, ConstructionMethod},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

const GOLDEN_GATE: WonderKind = WonderKind::GoldenGateBridge;
const LAND: Terrain = Terrain::Grassland;
const COAST: Terrain = Terrain::Coast;
const OCEAN: Terrain = Terrain::Ocean;

fn fixture(width: u32, wrap: bool, plot: PlotId) -> (Simulator, CityId) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = Board::new(
        width,
        14,
        wrap,
        Plot {
            terrain: COAST,
            ..Default::default()
        },
    );
    game.systems.geography = Default::default();
    game.systems.environment = Default::default();
    game.units = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
    }
    let actor = game.active_player;
    let city_plot = PlotId(width);
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: city_plot,
        population: 1,
        loyalty: 100,
        territory: [city_plot, plot].into(),
        ..Default::default()
    });
    let player = game.players.get_mut(actor).unwrap();
    player.cities.push(city);
    player.technologies.insert("combustion".into());
    *game.board.get_mut(city_plot).unwrap() = Plot {
        city: Some(city),
        owner: Some(actor),
        ..Default::default()
    };
    game.board.get_mut(plot).unwrap().owner = Some(actor);
    (
        Simulator {
            rules: Arc::new(rules),
            game,
        },
        city,
    )
}

fn at(sim: &Simulator, plot: PlotId, direction: usize) -> Option<PlotId> {
    let board = &sim.game.board;
    board.id_at(board.hex(plot).unwrap().neighbor(direction))
}

fn set_neighbors(sim: &mut Simulator, plot: PlotId, terrain: [Terrain; 6]) {
    for (direction, terrain) in terrain.into_iter().enumerate() {
        if let Some(id) = at(sim, plot, direction) {
            sim.game.board.get_mut(id).unwrap().terrain = terrain;
        }
    }
}

fn disclose(sim: &mut Simulator) {
    let player = sim.game.players.get_mut(sim.game.active_player).unwrap();
    player.discovered = sim.game.board.ids().collect();
    player.visible = sim.game.board.ids().collect();
    player.known_plots = sim
        .game
        .board
        .ids()
        .map(|id| (id, sim.game.board.get(id).unwrap().clone()))
        .collect();
}

fn order(kind: WonderKind, plot: PlotId, axis: u8) -> Production {
    Production::Wonder {
        kind: kind,
        plot,
        layout: WonderLayout::Bridge { axis },
    }
}

fn candidates(
    sim: &Simulator,
    city: CityId,
    kind: WonderKind,
    plot: PlotId,
) -> Vec<(u8, Availability)> {
    sim.player_view()
        .unwrap()
        .construction_candidates(
            city,
            ConstructionCategory::Wonders,
            ConstructionMethod::Select,
        )
        .unwrap()
        .into_iter()
        .filter_map(|(item, choice)| match item {
            Production::Wonder {
                kind: candidate,
                plot: site,
                layout: WonderLayout::Bridge { axis },
            } if candidate == kind && site == plot => Some((axis, choice.availability)),
            _ => None,
        })
        .collect()
}

#[test]
fn coast_transitions_follow_native_order_and_ignore_ice() {
    let plot = PlotId(20 * 6 + 6);
    let (mut sim, city) = fixture(20, false, plot);
    let item = order(GOLDEN_GATE, plot, 0);
    // In native direction order this is Ocean, Land, Coast, Coast, Land, Coast.
    set_neighbors(&mut sim, plot, [LAND, COAST, COAST, LAND, COAST, OCEAN]);
    let shore = at(&sim, plot, 1).unwrap();
    sim.game.board.get_mut(shore).unwrap().feature = Some(Feature::Ice);
    assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_ok());

    // Both arcs still have water, but a single shallow arc yields two transitions.
    set_neighbors(&mut sim, plot, [LAND, COAST, COAST, LAND, OCEAN, OCEAN]);
    assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_err());
}

#[test]
fn the_center_must_be_coast_outside_a_lake() {
    let plot = PlotId(20 * 6 + 6);
    let (mut sim, city) = fixture(20, false, plot);
    set_neighbors(&mut sim, plot, [LAND, COAST, COAST, LAND, COAST, COAST]);
    let item = order(GOLDEN_GATE, plot, 0);
    assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_ok());
    sim.game.board.get_mut(plot).unwrap().terrain = OCEAN;
    assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_err());

    for tile in &mut sim.game.board.plots {
        tile.terrain = LAND;
    }
    sim.game.board.get_mut(plot).unwrap().terrain = COAST;
    set_neighbors(&mut sim, plot, [LAND, COAST, COAST, LAND, COAST, COAST]);
    assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_err());
}

#[test]
fn an_opposite_pair_needs_passable_raw_land() {
    let plot = PlotId(20 * 6 + 6);
    let (mut sim, city) = fixture(20, false, plot);
    set_neighbors(&mut sim, plot, [LAND, COAST, COAST, LAND, COAST, COAST]);
    let item = order(GOLDEN_GATE, plot, 0);
    let bank = at(&sim, plot, 0).unwrap();
    assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_ok());
    for terrain in [Terrain::Mountain, OCEAN] {
        sim.game.board.get_mut(bank).unwrap().terrain = terrain;
        assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_err());
    }
    sim.game.board.get_mut(bank).unwrap().terrain = LAND;
    geography::place_wonder(&mut sim.game, NaturalWonder::MountVesuvius, [bank].into()).unwrap();
    disclose(&mut sim);
    assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_err());
    assert!(candidates(&sim, city, GOLDEN_GATE, plot).is_empty());
}

#[test]
fn golden_gate_collapses_directional_bridge_choices() {
    let plot = PlotId(20 * 6 + 6);
    let (mut sim, city) = fixture(20, false, plot);
    let rules = Arc::get_mut(&mut sim.rules).unwrap();
    let definition = rules.wonders.get(GOLDEN_GATE).unwrap().clone();
    rules.wonders.insert(WonderKind::Oracle, definition);
    set_neighbors(&mut sim, plot, [LAND, LAND, COAST, LAND, LAND, COAST]);
    disclose(&mut sim);
    assert_eq!(
        candidates(&sim, city, GOLDEN_GATE, plot),
        vec![(0, Availability::Known)]
    );
    assert_eq!(
        candidates(&sim, city, WonderKind::Oracle, plot),
        vec![(0, Availability::Known), (1, Availability::Known)]
    );
    assert!(query::can_produce(&sim.rules, &sim.game, city, &order(GOLDEN_GATE, plot, 1)).is_ok());

    set_neighbors(&mut sim, plot, [LAND, COAST, COAST, LAND, OCEAN, OCEAN]);
    disclose(&mut sim);
    assert!(candidates(&sim, city, GOLDEN_GATE, plot).is_empty());
    assert_eq!(
        candidates(&sim, city, WonderKind::Oracle, plot),
        vec![(0, Availability::Known)]
    );
}

#[test]
fn observed_availability_uses_only_disclosed_neighbors() {
    let plot = PlotId(20 * 6 + 6);
    let (mut sim, city) = fixture(20, false, plot);
    set_neighbors(&mut sim, plot, [LAND, LAND, COAST, LAND, LAND, COAST]);
    disclose(&mut sim);
    let fogged = at(&sim, plot, 2).unwrap();
    let actor = sim.game.active_player;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&fogged);
    let before = candidates(&sim, city, GOLDEN_GATE, plot);
    assert!(matches!(
        &before[..],
        [(0, Availability::Unconfirmed { .. })]
    ));
    sim.game.board.get_mut(fogged).unwrap().terrain = OCEAN;
    assert_eq!(candidates(&sim, city, GOLDEN_GATE, plot), before);
    let item = order(GOLDEN_GATE, plot, 0);
    assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_err());
    disclose(&mut sim);
    assert!(candidates(&sim, city, GOLDEN_GATE, plot).is_empty());

    set_neighbors(&mut sim, plot, [COAST, LAND, LAND, COAST, LAND, LAND]);
    disclose(&mut sim);
    let lower_axis_bank = at(&sim, plot, 1).unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&lower_axis_bank);
    assert_eq!(
        candidates(&sim, city, GOLDEN_GATE, plot),
        vec![(2, Availability::Known)]
    );
}

#[test]
fn missing_and_wrapped_neighbors_keep_their_directional_meaning() {
    let plot = PlotId(20 * 3);
    let (mut sim, city) = fixture(20, false, plot);
    // The absent west neighbor is skipped between the east arc and the southwest bank.
    set_neighbors(&mut sim, plot, [COAST, LAND, COAST, COAST, LAND, LAND]);
    disclose(&mut sim);
    assert_eq!(
        candidates(&sim, city, GOLDEN_GATE, plot),
        vec![(1, Availability::Known)]
    );

    let plot = PlotId(2 * 6);
    let (mut sim, city) = fixture(2, true, plot);
    // East and west wrap to the same bank. Both positions matter in the scan.
    set_neighbors(&mut sim, plot, [LAND, COAST, COAST, LAND, COAST, COAST]);
    disclose(&mut sim);
    assert_eq!(
        candidates(&sim, city, GOLDEN_GATE, plot),
        vec![(0, Availability::Known)]
    );
}
