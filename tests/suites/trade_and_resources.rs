#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

use c6_sim::{
    Command, Simulator,
    engine::Report,
    ids::PlayerId,
    model::{Game, PlayerKind},
};

#[path = "../support/adjacent_worker.rs"]
mod adjacent_worker;
#[path = "../bankruptcy.rs"]
mod bankruptcy;
#[path = "../bilateral_trade.rs"]
mod bilateral_trade;
#[path = "../support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "../dido_capacity.rs"]
mod dido_capacity;
#[path = "../feitoria.rs"]
mod feitoria;
#[path = "../support/founding.rs"]
mod founding;
#[path = "../luxury_availability.rs"]
mod luxury_availability;
#[path = "../monopolies_and_corporations.rs"]
mod monopolies_and_corporations;
#[path = "../ordinary_resources.rs"]
mod ordinary_resources;
#[path = "../ordinary_trade_capacity.rs"]
mod ordinary_trade_capacity;
#[path = "../support/owner_activation.rs"]
mod owner_activation;
#[path = "../strategic_resource_game_speed.rs"]
mod strategic_resource_game_speed;
#[path = "../sukiennice.rs"]
mod sukiennice;
#[path = "../trade_complete.rs"]
mod trade_complete;
#[path = "../support/trade_fixture.rs"]
mod trade_fixture;

fn free_cities(game: &Game) -> PlayerId {
    game.players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap()
}

fn end_free_cities_turn(sim: &mut Simulator) -> Report {
    sim.execute(free_cities(&sim.game), Command::EndTurn)
        .unwrap()
}
