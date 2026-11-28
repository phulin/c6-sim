use c6_sim::model::WonderKind;
use c6_sim::{
    RouteTier, bridges, engine,
    hex::Board,
    ids::{CityId, PlotId},
    model::{City, Game, Plot, Production, Terrain, WonderLayout},
    production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};

fn fixture() -> (Ruleset, Game, CityId, PlotId) {
    let rules = Ruleset::stock();
    let config = GameConfig {
        width: 20,
        height: 14,
        major_players: 2,
        city_states: 0,
        barbarians: false,
        tribal_villages: false,
        ..Default::default()
    };
    let board = Board::new(
        config.width,
        config.height,
        false,
        Plot {
            terrain: Terrain::Coast,
            ..Default::default()
        },
    );
    let mut game = new_game(&rules, config).unwrap();
    game.board = board;
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
    }
    let actor = game.active_player;
    let center = PlotId(6 * game.board.width + 6);
    let bridge = at(&game, center, 0, 2);
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: center,
        population: 1,
        loyalty: 100,
        territory: [center, bridge].into(),
        ..Default::default()
    });
    let player = game.players.get_mut(actor).unwrap();
    player.cities.push(city);
    player.technologies.insert("combustion".into());
    *game.board.get_mut(center).unwrap() = Plot {
        city: Some(city),
        owner: Some(actor),
        ..Default::default()
    };
    game.board.get_mut(bridge).unwrap().owner = Some(actor);
    for bank in bridges::endpoints(game.board.geometry(), bridge, 0).unwrap() {
        let tile = game.board.get_mut(bank).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.hills = true;
        assert!(game.board.set_cliff(bank, bridge, true));
    }
    (rules, game, city, bridge)
}

fn at(game: &Game, plot: PlotId, direction: usize, distance: usize) -> PlotId {
    let mut hex = game.board.hex(plot).unwrap();
    for _ in 0..distance {
        hex = hex.neighbor(direction);
    }
    game.board.id_at(hex).unwrap()
}

fn complete(rules: &Ruleset, game: &mut Game, city: CityId, bridge: PlotId, kind: WonderKind) {
    let order = Production::Wonder {
        kind: kind,
        plot: bridge,
        layout: WonderLayout::Bridge { axis: 0 },
    };
    let cost = query::production_cost_in_city(rules, game, city, &order).unwrap();
    production::select(rules, game, city, order).unwrap();
    production::add(rules, game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        rules,
        game,
        city,
        &mut Vec::new()
    ));
}

#[test]
fn golden_gate_completion_grants_local_roads_and_clears_opposite_cliffs() {
    let (rules, mut game, city, bridge) = fixture();
    let [railroad, ancient] = bridges::endpoints(game.board.geometry(), bridge, 0).unwrap();
    for (plot, tier) in [
        (railroad, RouteTier::Railroad),
        (ancient, RouteTier::Ancient),
    ] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.road = tier;
        tile.route_pillaged = true;
    }
    let foreign = game
        .players
        .ids()
        .find(|&id| id != game.active_player)
        .unwrap();
    let third_bank = at(&game, bridge, 1, 1);
    let tile = game.board.get_mut(third_bank).unwrap();
    tile.terrain = Terrain::Plains;
    tile.hills = true;
    tile.owner = Some(foreign);
    let mountain = at(&game, bridge, 4, 1);
    game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
    let distant = at(&game, bridge, 1, 2);
    game.board.get_mut(distant).unwrap().terrain = Terrain::Grassland;
    let coast = at(&game, bridge, 2, 1);
    let ocean = at(&game, bridge, 5, 2);
    game.board.get_mut(ocean).unwrap().terrain = Terrain::Ocean;
    assert!(game.board.set_cliff(third_bank, bridge, true));
    assert!(game.board.set_cliff(third_bank, coast, true));

    complete(
        &rules,
        &mut game,
        city,
        bridge,
        WonderKind::GoldenGateBridge,
    );

    let route = |plot| {
        let tile = game.board.get(plot).unwrap();
        (tile.road, tile.route_pillaged)
    };
    assert_eq!(game.board.get(bridge).unwrap().terrain, Terrain::Coast);
    for plot in [bridge, ancient, third_bank] {
        assert_eq!(route(plot), (RouteTier::Modern, false));
    }
    assert_eq!(route(railroad), (RouteTier::Railroad, true));
    for bank in [railroad, ancient, third_bank] {
        assert!(!game.board.has_cliff(bank, bridge));
    }
    for plot in [mountain, distant, coast, ocean] {
        assert_eq!(route(plot), (RouteTier::None, false));
    }
    assert!(game.board.has_cliff(third_bank, coast));
}

#[test]
fn golden_gate_completion_preserves_an_equal_route_and_an_unpaired_cliff() {
    let (rules, mut game, city, bridge) = fixture();
    let lone_bank = at(&game, bridge, 1, 1);
    let tile = game.board.get_mut(lone_bank).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.hills = true;
    tile.road = RouteTier::Modern;
    tile.route_pillaged = true;
    assert!(game.board.set_cliff(lone_bank, bridge, true));

    complete(
        &rules,
        &mut game,
        city,
        bridge,
        WonderKind::GoldenGateBridge,
    );

    assert!(game.board.has_cliff(lone_bank, bridge));
    let tile = game.board.get(lone_bank).unwrap();
    assert_eq!(tile.road, RouteTier::Modern);
    assert!(tile.route_pillaged);
}

#[test]
fn directional_bridge_completion_upgrades_the_selected_endpoints() {
    let (mut rules, mut game, city, bridge) = fixture();
    let definition = rules.wonders.remove(WonderKind::GoldenGateBridge).unwrap();
    rules.wonders.insert(WonderKind::Oracle, definition);
    let third_bank = at(&game, bridge, 1, 1);
    game.board.get_mut(third_bank).unwrap().terrain = Terrain::Grassland;

    complete(&rules, &mut game, city, bridge, WonderKind::Oracle);

    for bank in bridges::endpoints(game.board.geometry(), bridge, 0).unwrap() {
        assert_eq!(game.board.get(bank).unwrap().road, RouteTier::Modern);
        assert!(game.board.has_cliff(bank, bridge));
    }
    for plot in [bridge, third_bank] {
        assert_eq!(game.board.get(plot).unwrap().road, RouteTier::None);
    }
}
