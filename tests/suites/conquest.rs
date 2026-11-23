#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

fn disable_domination(game: &mut c6_sim::model::Game) {
    use c6_sim::model::{VictoryConditions, VictoryKind};
    game.world.victory_conditions =
        VictoryConditions::from_enabled(VictoryKind::ALL.into_iter().filter(|&kind| {
            kind != VictoryKind::Domination && game.world.victory_conditions.is_enabled(kind)
        }));
}

#[path = "../alcazar_fortification.rs"]
mod alcazar_fortification;
#[path = "../captured_infrastructure.rs"]
mod captured_infrastructure;
#[path = "../city_order.rs"]
mod city_order;
#[path = "../eleanor.rs"]
mod eleanor;
#[path = "../fortifications.rs"]
mod fortifications;
#[path = "../free_city_defenders.rs"]
mod free_city_defenders;
#[path = "../loyalty_precision.rs"]
mod loyalty_precision;
#[path = "../military_capture.rs"]
mod military_capture;
#[path = "../military_capture_consequences.rs"]
mod military_capture_consequences;
#[path = "../ottoman_conquest.rs"]
mod ottoman_conquest;
#[path = "../sea_dog_capture.rs"]
mod sea_dog_capture;
#[path = "../siege_support.rs"]
mod siege_support;
#[path = "../zulu_capture.rs"]
mod zulu_capture;
