use crate::founding::found_first_city;
use c6_sim::{
    Simulator,
    ids::{CityId, PlayerId, PlotId},
    model::{DistrictKind, Plot, Terrain},
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

/// Relocate a real founded city to a flat board for tests that shape their own coastline.
pub fn flat_owned_city() -> (Simulator, PlayerId, CityId) {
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
    let game = &mut sim.game;
    let city = game.players.get(actor).unwrap().cities[0];
    let center = PlotId(6 * game.board.width + 8);
    game.board.clear_rivers();
    game.systems.geography.river_names.clear();
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    game.board.plots.fill(Plot {
        terrain: Terrain::Grassland,
        ..Default::default()
    });

    let owned_city = game.cities.get_mut(city).unwrap();
    owned_city.plot = center;
    let center_district = owned_city
        .districts
        .iter()
        .copied()
        .find(|id| game.districts.get(*id).unwrap().kind == DistrictKind::CityCenter)
        .unwrap();
    game.districts.get_mut(center_district).unwrap().plot = center;
    let center_plot = game.board.get_mut(center).unwrap();
    center_plot.city = Some(city);
    center_plot.district = Some(center_district);

    owned_city.territory.clear();
    for index in 0..game.board.plots.len() {
        let plot = PlotId(index as u32);
        if game
            .board
            .distance(center, plot)
            .is_some_and(|distance| distance <= 3)
        {
            owned_city.territory.insert(plot);
            game.board.get_mut(plot).unwrap().owner = Some(actor);
        }
    }
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.extend(
        sim.rules
            .technologies
            .keys()
            .filter_map(|key| key.technology()),
    );
    player
        .civics
        .extend(sim.rules.civics.keys().filter_map(|key| key.civic()));
    player.research = Default::default();
    player.civic_research = Default::default();
    (sim, actor, city)
}
