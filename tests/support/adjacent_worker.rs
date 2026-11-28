use crate::founding::found_first_city;
use c6_sim::model::UnitKind;
use c6_sim::{
    MovementPoints, Simulator,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Plot, Unit},
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

pub fn adjacent_worker(
    kind: UnitKind,
    charges: u32,
    mut worksite: Plot,
) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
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
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    found_first_city(&mut sim, actor);
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .board
        .neighbors(center)
        .into_iter()
        .find(|p| {
            sim.game
                .board
                .get(*p)
                .is_some_and(|tile| tile.city.is_none() && tile.district.is_none())
        })
        .unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(plot);
    let tile = sim.game.board.get_mut(plot).unwrap();
    worksite.owner = Some(actor);
    worksite.river = tile.river;
    *tile = worksite;

    let worker = sim.game.units.insert(Unit {
        owner: actor,
        kind,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges,
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(worker);
    (sim, actor, city, worker, plot)
}
