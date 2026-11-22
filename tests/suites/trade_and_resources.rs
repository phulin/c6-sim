#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../bankruptcy.rs"]
mod bankruptcy;
#[path = "../bilateral_trade.rs"]
mod bilateral_trade;
#[path = "../dido_capacity.rs"]
mod dido_capacity;
#[path = "../feitoria.rs"]
mod feitoria;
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
