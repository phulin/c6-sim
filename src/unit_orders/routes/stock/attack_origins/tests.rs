use super::*;
use crate::model::UnitKind;
use crate::{
    hex::Board,
    ids::PlayerId,
    model::{City, Game, PlayerKind, Plot, Unit},
    setup::{GameConfig, new_game},
    unit_orders::stock_attack_origins,
};

const OWNER: PlayerId = PlayerId(0);
const ENEMY: PlayerId = PlayerId(1);

fn fixture(board: Board, origin: PlotId, kind: UnitKind) -> (Ruleset, Game, UnitId) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = board;
    game.units = Default::default();
    game.cities = Default::default();
    game.districts = Default::default();
    game.systems.geography = Default::default();
    game.systems.entity_knowledge = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.known_plots.clear();
        player.discovered.clear();
        player.visible.clear();
    }
    let player = game.players.get_mut(OWNER).unwrap();
    player.kind = PlayerKind::CityState;
    for (index, tile) in game.board.plots.iter().enumerate() {
        let plot = PlotId(index as u32);
        player.known_plots.insert(plot, tile.clone());
        player.discovered.insert(plot);
    }
    let id = add_unit(&mut game, OWNER, origin, kind);
    (rules, game, id)
}

fn add_unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: UnitKind) -> UnitId {
    crate::lifecycle::insert_unit(
        game,
        Unit {
            owner,
            kind,
            plot,
            hp: 100,
            movement: MovementPoints::ZERO,
            attacks_remaining: 0,
            ..Default::default()
        },
    )
}

fn add_city(game: &mut Game, owner: PlayerId, plot: PlotId) {
    let city = crate::lifecycle::insert_city(
        game,
        City {
            owner,
            plot,
            hp: 200,
            territory: [plot].into_iter().collect(),
            ..Default::default()
        },
    );
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.owner = Some(owner);
}

fn facts(game: &Game) -> Facts<'_> {
    Facts {
        game,
        actor: OWNER,
        player: game.players.get(OWNER).unwrap(),
    }
}

fn origins(rules: &Ruleset, game: &Game, id: UnitId, target: u32) -> Vec<(u32, u32)> {
    let cache = stock_attack_origins(rules, facts(game), id, &[PlotId(target)]).unwrap();
    cache.targets[0]
        .origins
        .iter()
        .map(|origin| (origin.plot.0, origin.turns.get()))
        .collect()
}

#[test]
fn sample_start_then_stock_edge_order_and_visit_a_worse_existing_label() {
    let board = Board::new(7, 7, false, Plot::default());
    let start = PlotId(24);
    let geometry = board.geometry();
    let hex = geometry.hex(start).unwrap();
    let expected_edges =
        [5, 0, 1, 2, 3, 4].map(|direction| geometry.id_at(hex.neighbor(direction)).unwrap());
    let (rules, game, id) = fixture(board, start, UnitKind::Warrior);
    let mut search = RouteSearch::new(
        &rules,
        facts(&game),
        false,
        id,
        Goal::OperationReachability,
        true,
    )
    .unwrap();
    let mut sampled = Vec::new();
    visit_attack_steps(&mut search, id, |parent, arrival| {
        sampled.push((parent, arrival.plot, arrival.travel.remaining));
    });
    assert_eq!(
        &sampled[..1],
        &[(None, start, MovementPoints::from_whole(2))]
    );
    assert_eq!(
        sampled[1..=6]
            .iter()
            .map(|&(_, plot, _)| plot)
            .collect::<Vec<_>>(),
        expected_edges,
    );
    let tied_head = expected_edges[5];
    assert_eq!(sampled[7].0, Some(tied_head));
    assert!(sampled[7..].contains(&(Some(tied_head), expected_edges[4], MovementPoints::ZERO)));
    let equal_child = geometry.id_at(hex.neighbor(0).neighbor(1)).unwrap();
    for from in [expected_edges[1], expected_edges[2]] {
        assert!(sampled.contains(&(Some(from), equal_child, MovementPoints::ZERO)));
    }
}

#[test]
fn melee_adjacent_sample_checks_the_attackers_native_location_layer() {
    let (rules, mut game, id) = fixture(
        Board::new(4, 1, false, Plot::default()),
        PlotId(0),
        UnitKind::Warrior,
    );
    // Entering a neutral City Center is invalid, so only the special
    // adjacent-sample branch can contribute an origin in this fixture.
    add_city(&mut game, ENEMY, PlotId(1));
    let foreign = add_unit(&mut game, ENEMY, PlotId(1), UnitKind::Builder);
    assert!(origins(&rules, &game, id, 1).is_empty());
    game.units.get_mut(foreign).unwrap().kind = UnitKind::Missionary.into();
    assert_eq!(origins(&rules, &game, id, 1), [(0, 1)]);
    game.units.get_mut(foreign).unwrap().kind = UnitKind::Builder.into();
    game.units.get_mut(foreign).unwrap().hp = 0;
    assert_eq!(origins(&rules, &game, id, 1), [(0, 1)]);
}

#[test]
fn melee_exhausted_adjacent_landing_can_attack_an_unoccupied_target_next_turn() {
    let (rules, game, id) = fixture(
        Board::new(6, 1, false, Plot::default()),
        PlotId(0),
        UnitKind::Warrior,
    );
    assert_eq!(origins(&rules, &game, id, 3), [(2, 2), (4, 3)]);
}

#[test]
fn a_friendly_combat_unit_does_not_exclude_a_valid_attack_origin() {
    let (rules, mut game, id) = fixture(
        Board::new(6, 1, false, Plot::default()),
        PlotId(0),
        UnitKind::Archer,
    );
    add_unit(&mut game, OWNER, PlotId(1), UnitKind::Warrior);
    assert!(origins(&rules, &game, id, 3).contains(&(1, 1)));
}
