use super::*;
use crate::{
    hex::Board,
    ids::PlayerId,
    model::{City, Game, PlayerKind, Plot, Terrain, Unit},
    setup::{GameConfig, new_game},
    unit_orders::stock_attack_origins,
};

const OWNER: PlayerId = PlayerId(0);
const ENEMY: PlayerId = PlayerId(1);

fn fixture(board: Board, origin: PlotId, kind: &str) -> (Ruleset, Game, UnitId) {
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

fn add_unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: &str) -> UnitId {
    crate::lifecycle::insert_unit(
        game,
        Unit {
            owner,
            kind: kind.into(),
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
    let (rules, game, id) = fixture(board, start, "warrior");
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
fn melee_entry_samples_the_parent_with_the_childs_projected_turn() {
    let (rules, mut game, id) = fixture(
        Board::new(6, 1, false, Plot::default()),
        PlotId(0),
        "warrior",
    );
    game.diplomacy.relation_mut(OWNER, ENEMY).at_war = true;
    game.players
        .get_mut(OWNER)
        .unwrap()
        .visible
        .extend([PlotId(2), PlotId(3)]);
    let victim = add_unit(&mut game, ENEMY, PlotId(2), "warrior");
    assert_eq!(origins(&rules, &game, id, 2), [(1, 1)]);

    game.units.get_mut(victim).unwrap().plot = PlotId(3);
    assert_eq!(origins(&rules, &game, id, 3), [(2, 2)]);
}

#[test]
fn melee_adjacent_sample_checks_the_attackers_native_location_layer() {
    let (rules, mut game, id) = fixture(
        Board::new(4, 1, false, Plot::default()),
        PlotId(0),
        "warrior",
    );
    // Entering a neutral City Center is invalid, so only the special
    // adjacent-sample branch can contribute an origin in this fixture.
    add_city(&mut game, ENEMY, PlotId(1));
    let foreign = add_unit(&mut game, ENEMY, PlotId(1), "builder");
    assert!(origins(&rules, &game, id, 1).is_empty());
    game.units.get_mut(foreign).unwrap().kind = "missionary".into();
    assert_eq!(origins(&rules, &game, id, 1), [(0, 1)]);
    game.units.get_mut(foreign).unwrap().kind = "builder".into();
    game.units.get_mut(foreign).unwrap().hp = 0;
    assert_eq!(origins(&rules, &game, id, 1), [(0, 1)]);
}

#[test]
fn melee_exhausted_adjacent_landing_can_attack_an_unoccupied_target_next_turn() {
    let (rules, game, id) = fixture(
        Board::new(6, 1, false, Plot::default()),
        PlotId(0),
        "warrior",
    );
    assert_eq!(origins(&rules, &game, id, 3), [(2, 2), (4, 3)]);
}

#[test]
fn filters_published_targets_by_wrapped_unescorted_radius_and_supported_terrain() {
    let mut board = Board::new(12, 1, true, Plot::default());
    board.get_mut(PlotId(4)).unwrap().terrain = Terrain::Coast;
    let (rules, mut game, id) = fixture(board, PlotId(0), "warrior");
    game.players
        .get_mut(OWNER)
        .unwrap()
        .discovered
        .remove(&PlotId(3));
    let cache = stock_attack_origins(
        &rules,
        facts(&game),
        id,
        &[
            PlotId(11),
            PlotId(6),
            PlotId(2),
            PlotId(3),
            PlotId(4),
            PlotId(98),
        ],
    )
    .unwrap();
    assert_eq!(cache.range, 0);
    assert!(cache.strengths.melee > 0);
    assert_eq!(
        cache
            .targets
            .iter()
            .map(|entry| entry.target.0)
            .collect::<Vec<_>>(),
        [11, 2]
    );
    assert_eq!(cache.targets[0].origins[0].plot, PlotId(0));
}

#[test]
fn ranged_arrival_can_record_turn_three_with_no_live_movement_or_attacks() {
    let (rules, game, id) = fixture(
        Board::new(8, 1, false, Plot::default()),
        PlotId(0),
        "archer",
    );
    assert_eq!(origins(&rules, &game, id, 6), [(4, 3)]);
}

#[test]
fn a_friendly_combat_unit_does_not_exclude_a_valid_attack_origin() {
    let (rules, mut game, id) = fixture(
        Board::new(6, 1, false, Plot::default()),
        PlotId(0),
        "archer",
    );
    add_unit(&mut game, OWNER, PlotId(1), "warrior");
    assert!(origins(&rules, &game, id, 3).contains(&(1, 1)));
}

#[test]
fn attack_origin_placement_uses_raw_strength_for_hostile_city_centers() {
    let (rules, mut game, id) = fixture(
        Board::new(6, 1, false, Plot::default()),
        PlotId(0),
        "archer",
    );
    game.diplomacy.relation_mut(OWNER, ENEMY).at_war = true;
    let center = PlotId(1);
    add_city(&mut game, ENEMY, center);
    assert!(
        origins(&rules, &game, id, center.0)
            .iter()
            .all(|&(plot, _)| plot != center.0)
    );
    assert!(
        !origins(&rules, &game, id, 2)
            .iter()
            .any(|&(plot, _)| plot == center.0)
    );
    game.units.get_mut(id).unwrap().kind = "giant_death_robot".into();
    assert!(origins(&rules, &game, id, center.0).contains(&(center.0, 2)));
    assert!(
        origins(&rules, &game, id, 2)
            .iter()
            .any(|&(plot, _)| plot == center.0)
    );
}

#[test]
fn skips_delayed_death_absent_air_embarked_and_missing_formations() {
    let (rules, mut game, id) = fixture(
        Board::new(6, 1, false, Plot::default()),
        PlotId(0),
        "warrior",
    );
    let cache = |game: &Game, id| stock_attack_origins(&rules, facts(game), id, &[PlotId(1)]);
    assert!(cache(&game, UnitId(100)).is_none());
    game.units.get_mut(id).unwrap().hp = 0;
    assert!(cache(&game, id).is_none());
    game.units.get_mut(id).unwrap().hp = 100;
    game.units.get_mut(id).unwrap().kind = "fighter".into();
    assert!(cache(&game, id).is_none());
    game.units.get_mut(id).unwrap().kind = "warrior".into();
    game.units.get_mut(id).unwrap().embarked = true;
    assert!(cache(&game, id).is_none());
    game.units.get_mut(id).unwrap().embarked = false;
    game.systems.tactics.units.entry(id).or_default().formation = 0;
    assert!(cache(&game, id).is_none());
}

#[test]
fn siege_start_delay_uses_expert_crew_or_maximum_movement_above_base() {
    let (rules, mut game, id) = fixture(
        Board::new(4, 1, false, Plot::default()),
        PlotId(0),
        "catapult",
    );
    assert_eq!(origins(&rules, &game, id, 1)[0], (0, 2));
    game.units
        .get_mut(id)
        .unwrap()
        .promotions
        .insert("expert_crew".into());
    assert_eq!(origins(&rules, &game, id, 1)[0], (0, 1));
    game.units.get_mut(id).unwrap().promotions = Default::default();
    game.systems
        .civilization
        .players
        .entry(OWNER)
        .or_default()
        .movement_until = game.turn + 1;
    assert_eq!(origins(&rules, &game, id, 1)[0], (0, 1));
}

#[test]
fn projected_ranged_sight_uses_its_own_origin_and_bypasses_los_only_when_adjacent() {
    let mut board = Board::new(7, 1, false, Plot::default());
    board.get_mut(PlotId(2)).unwrap().terrain = Terrain::Mountain;
    let (rules, mut game, id) = fixture(board, PlotId(0), "archer");
    assert!(origins(&rules, &game, id, 3).is_empty());
    assert!(origins(&rules, &game, id, 2).contains(&(1, 1)));
    game.board.get_mut(PlotId(2)).unwrap().terrain = Terrain::Grassland;
    assert!(origins(&rules, &game, id, 3).contains(&(1, 1)));
}

#[test]
fn keeps_the_first_six_distinct_origins_in_callback_order() {
    let start = PlotId(24);
    let (rules, game, id) = fixture(Board::new(7, 7, false, Plot::default()), start, "archer");
    let geometry = game.board.geometry();
    let hex = geometry.hex(start).unwrap();
    let expected =
        [5, 0, 1, 2, 3].map(|direction| (geometry.id_at(hex.neighbor(direction)).unwrap().0, 1));
    let entries = origins(&rules, &game, id, 25);
    assert_eq!(entries.len(), 6);
    assert_eq!(entries[0], (start.0, 1));
    assert_eq!(entries[1..], expected);
}

#[test]
fn later_cheaper_arrival_does_not_improve_the_first_attack_turn() {
    let mut board = Board::new(7, 7, false, Plot::default());
    let (start, rough, target) = (PlotId(24), PlotId(25), PlotId(26));
    let geometry = board.geometry();
    let around = geometry
        .id_at(geometry.hex(start).unwrap().neighbor(1))
        .unwrap();
    board.get_mut(rough).unwrap().hills = true;
    for plot in [rough, around] {
        board.get_mut(plot).unwrap().road = crate::RouteTier::Industrial;
    }
    let (rules, game, id) = fixture(board, start, "archer");
    let mut search = RouteSearch::new(
        &rules,
        facts(&game),
        false,
        id,
        Goal::OperationReachability,
        true,
    )
    .unwrap();
    let mut arrivals = Vec::new();
    visit_attack_steps(&mut search, id, |parent, arrival| {
        if arrival.plot == rough && arrival.travel.turn == 1 {
            arrivals.push((parent, arrival.travel.remaining));
        }
    });
    assert_eq!(arrivals[0], (Some(start), MovementPoints::ZERO));
    assert!(arrivals.contains(&(Some(around), MovementPoints::from_quarters(1))));
    assert_eq!(
        origins(&rules, &game, id, target.0)
            .into_iter()
            .filter(|&(plot, _)| plot == rough.0)
            .collect::<Vec<_>>(),
        [(rough.0, 2)],
    );
}

#[test]
fn actual_source_extends_hypothetical_sight_to_the_attack_distance() {
    let (mut rules, game, id) = fixture(
        Board::new(7, 1, false, Plot::default()),
        PlotId(0),
        "archer",
    );
    rules.units.get_mut("archer").unwrap().range = 3;
    assert!(
        !crate::visibility::unit_sight(&rules, &game, id)
            .unwrap()
            .sees_plot(PlotId(3))
    );
    assert_eq!(origins(&rules, &game, id, 3)[0].0, 0);
}

#[test]
fn effective_range_selects_the_search_even_when_melee_strength_is_higher() {
    let (rules, game, id) = fixture(
        Board::new(7, 1, false, Plot::default()),
        PlotId(0),
        "giant_death_robot",
    );
    let cache = stock_attack_origins(&rules, facts(&game), id, &[PlotId(3)]).unwrap();
    assert!(cache.strengths.melee > cache.strengths.ranged);
    assert_eq!(cache.range, 3);
    assert_eq!(cache.targets[0].origins[0].plot, PlotId(0));
}
