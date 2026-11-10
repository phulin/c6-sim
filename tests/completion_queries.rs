//! Derived values respond to current authoritative state without consuming RNG.
use c6_sim::{
    diplomacy::{Alliance, AllianceKind},
    hex::Board,
    ids::*,
    model::*,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    store::Store,
    yields::Yields,
};

fn fixture() -> (Ruleset, Game, PlayerId, PlayerId) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = Board::new(12, 12, false, Plot::default());
    game.cities = Store::default();
    game.units = Store::default();
    game.districts = Store::default();
    game.trade_routes = Store::default();
    game.systems.geography = Default::default();
    game.systems.culture.people.clear();
    game.systems.culture.people_effects = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.civilization.clear();
        player.leader.clear();
        player.cities.clear();
        player.units.clear();
        player.capital = None;
        player.modifiers.clear();
        player.policies.clear();
    }
    let owners: Vec<_> = game.players.ids().collect();
    (rules, game, owners[0], owners[1])
}

fn city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let id = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 1,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(id);
    let p = game.board.get_mut(plot).unwrap();
    p.owner = Some(owner);
    p.city = Some(id);
    id
}

#[test]
fn unit_retirement_movement_and_wound_immunity_are_local_and_live() {
    let (rules, mut game, a, b) = fixture();
    let make = |owner, plot| Unit {
        owner,
        plot,
        kind: "warrior".into(),
        hp: 50,
        movement: 2,
        ..Default::default()
    };
    let first = game.units.insert(make(a, PlotId(20)));
    let other = game.units.insert(make(b, PlotId(21)));
    let baseline = query::unit_stats(&rules, &game, first).unwrap();
    game.systems
        .culture
        .people_effects
        .unit_movement
        .insert(first, 2);
    game.units
        .get_mut(first)
        .unwrap()
        .promotions
        .insert("sanjo".into());
    let before = serde_json::to_string(&game).unwrap();
    let actual = query::unit_stats(&rules, &game, first).unwrap();
    assert_eq!(actual.movement, baseline.movement + 2);
    assert_eq!(actual.melee, baseline.melee + 5);
    assert_eq!(
        query::unit_stats(&rules, &game, other).unwrap().movement,
        baseline.movement
    );
    assert_eq!(serde_json::to_string(&game).unwrap(), before);
    game.units.get_mut(first).unwrap().promotions.clear();
    assert_eq!(
        query::unit_stats(&rules, &game, first).unwrap().melee,
        baseline.melee
    );
}

#[test]
fn current_alliance_changes_both_route_endpoints_and_expires() {
    let (rules, mut game, a, b) = fixture();
    let origin = city(&mut game, a, PlotId(20));
    let destination = city(&mut game, b, PlotId(90));
    let route = TradeRoute {
        owner: a,
        origin,
        destination,
        remaining_turns: 10,
        yields: Yields {
            gold: 300,
            ..Yields::ZERO
        },
    };
    game.trade_routes.insert(route.clone());
    let before_a = query::city_yields(&rules, &game, origin);
    let before_b = query::city_yields(&rules, &game, destination);
    game.systems.diplomacy.alliances.insert(
        Diplomacy::key(a, b),
        Alliance {
            a,
            b,
            kind: AllianceKind::Research,
            experience: 0,
            until: game.turn + 3,
            boost_elapsed: 0,
        },
    );
    assert_eq!(
        query::trade_route_yields(&rules, &game, &route).science,
        200
    );
    assert_eq!(
        query::city_yields(&rules, &game, origin).science,
        before_a.science + 200
    );
    assert_eq!(
        query::city_yields(&rules, &game, destination).science,
        before_b.science + 100
    );
    game.turn += 3;
    assert_eq!(query::city_yields(&rules, &game, origin), before_a);
    assert_eq!(query::city_yields(&rules, &game, destination), before_b);
}

#[test]
fn improvement_amenities_and_housing_stop_when_pillaged() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let plot = PlotId(21);
    game.cities.get_mut(city_id).unwrap().territory.insert(plot);
    game.board.get_mut(plot).unwrap().owner = Some(a);
    game.players
        .get_mut(a)
        .unwrap()
        .civics
        .insert("cultural_heritage".into());
    let housing = query::housing(&rules, &game, city_id);
    let amenities = query::amenities(&rules, &game, city_id);
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "cahokia_mounds".into(),
        pillaged: false,
    });
    assert!(query::housing(&rules, &game, city_id) > housing);
    assert_eq!(query::amenities(&rules, &game, city_id), amenities + 1);
    game.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(query::housing(&rules, &game, city_id), housing);
    assert_eq!(query::amenities(&rules, &game, city_id), amenities);
}

#[test]
fn nazca_lines_are_not_citizen_assignments_and_foreign_tiles_have_no_city_context() {
    let (rules, mut game, a, b) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let plot = PlotId(21);
    game.cities.get_mut(city_id).unwrap().territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(a);
    tile.improvement = Some(Improvement {
        kind: "nazca_line".into(),
        pillaged: false,
    });
    assert!(!query::workable_plots_with_rules(&rules, &game, city_id).contains(&plot));
    game.board.get_mut(plot).unwrap().owner = Some(b);
    assert_eq!(
        query::worked_plot_yields(&rules, &game, city_id, plot),
        Yields::ZERO
    );
}
