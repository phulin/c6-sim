use crate::configuration_fixture;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::membership::CivicId;
use c6_sim::model::UnitKind;
use c6_sim::{
    MovementPoints,
    content::stock_ruleset,
    hex::Board,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, District, DistrictKind, Game, PlayerKind, Plot, Unit},
    rules::Ruleset,
    setup::{GameConfig, new_game},
};

/// Set up a Trader and two cities on a revealed board with clean trade state.
pub fn two_city_trade(
    width: u32,
    height: u32,
    city_states: u32,
    naval_access: Option<bool>,
) -> (Ruleset, Game, CityId, CityId, UnitId) {
    let mut rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    game.board = Board::new(width, height, false, Plot::default());
    game.units = Default::default();
    game.cities = Default::default();
    game.districts = Default::default();
    game.trade_routes = Default::default();
    game.systems.trade = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment = Default::default();
    game.systems.civilization = Default::default();
    for (id, player) in game.players.iter_mut() {
        player.units.clear();
        player.known_plots.clear();
        player.cities.clear();
        player.capital = None;
        player.visible = game.board.ids().collect();
        player.discovered = (*player.visible).clone();
        if player.kind == PlayerKind::Major {
            player.civilization = Some(PlayerCivilization::Major(CivilizationKind::America));
            player.leader = Some(LeaderKind::TeddyRoosevelt);
            player.civics.insert(CivicId::ForeignTrade);
            player.met.insert(PlayerId(1 - id.0));
        }
    }
    let origin = insert_city(&mut game, PlayerId(0), PlotId(0), naval_access);
    let destination_owner = if city_states > 0 {
        game.players
            .iter()
            .find_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
            .unwrap()
    } else {
        PlayerId(0)
    };
    let destination = insert_city(
        &mut game,
        destination_owner,
        PlotId(width - 1),
        naval_access,
    );
    let trader = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: UnitKind::Trader,
        plot: PlotId(0),
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .push(trader);
    configuration_fixture::repair_state(&mut rules, &mut game, PlayerId(0));
    configuration_fixture::repair_state(&mut rules, &mut game, PlayerId(1));
    for (_, player) in game.players.iter_mut() {
        player.visible = game.board.ids().collect();
        player.discovered = (*player.visible).clone();
    }
    (rules, game, origin, destination, trader)
}

pub fn insert_city(
    game: &mut Game,
    owner: PlayerId,
    plot: PlotId,
    naval_access: Option<bool>,
) -> CityId {
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 1,
        hp: 200,
        loyalty: 100,
        naval_access,
        territory: [plot].into(),
        ..Default::default()
    });
    let center = game.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.district = Some(center);
    tile.owner = Some(owner);
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(city);
    if player.capital.is_none() {
        player.capital = Some(city);
    }
    city
}

/// Set the destination under the other major player while keeping its founder.
pub fn make_destination_foreign(game: &mut Game, city: CityId) {
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .cities
        .retain(|id| *id != city);
    game.players.get_mut(PlayerId(1)).unwrap().cities.push(city);
    game.cities.get_mut(city).unwrap().owner = PlayerId(1);
    let plot = game.cities.get(city).unwrap().plot;
    game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
}
