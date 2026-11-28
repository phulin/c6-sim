use crate::legacy_fortifications;
use c6_sim::model::UnitKind;
use c6_sim::{
    MovementPoints,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, Game, Plot, Unit},
    rules::Ruleset,
    setup::{GameConfig, new_game},
};

pub fn empty_board(rules: &Ruleset, major_players: u32) -> Game {
    let mut game = new_game(
        rules,
        GameConfig {
            major_players,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.cities = Default::default();
    game.districts = Default::default();
    game.systems.air = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.known_cliff_edges.clear();
    }
    game.board.cliff_edges.clear();
    game.board.plots.fill(Plot::default());
    game
}

pub fn insert_city(game: &mut Game, owner: u32, plot: u32, population: u32) -> CityId {
    let owner = PlayerId(owner);
    let plot = PlotId(plot);
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population,
        hp: 200,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(city);
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.owner = Some(owner);
    city
}

pub fn city_with_walls(game: &mut Game, owner: u32, plot: u32) -> CityId {
    let city = insert_city(game, owner, plot, 8);
    legacy_fortifications::perimeter(game, city);
    city
}

pub fn insert_unit(game: &mut Game, owner: u32, kind: UnitKind, plot: u32, charges: u32) -> UnitId {
    let owner = PlayerId(owner);
    let unit = game.units.insert(Unit {
        owner,
        kind,
        plot: PlotId(plot),
        hp: 100,
        movement: MovementPoints::from_whole(10),
        attacks_remaining: 1,
        charges,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}

pub fn unit_with_charges(game: &mut Game, owner: u32, kind: UnitKind, plot: u32) -> UnitId {
    insert_unit(game, owner, kind, plot, 3)
}
