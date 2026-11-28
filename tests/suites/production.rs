#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../support/city_state_opening.rs"]
mod city_state_opening;
#[path = "../dockyard_training.rs"]
mod dockyard_training;
#[path = "../domrey.rs"]
mod domrey;
#[path = "../formation_production.rs"]
mod formation_production;
#[path = "../support/founding.rs"]
mod founding;
#[path = "../ordu_training.rs"]
mod ordu_training;
#[path = "../support/owner_activation.rs"]
mod owner_activation;
#[path = "../production_complete.rs"]
mod production_complete;
#[path = "../production_game_speed.rs"]
mod production_game_speed;
#[path = "../production_queue.rs"]
mod production_queue;
#[path = "../production_rules.rs"]
mod production_rules;
#[path = "../purchase_game_speed.rs"]
mod purchase_game_speed;
#[path = "../stock_building_wonder_repair.rs"]
mod stock_building_wonder_repair;
#[path = "../unit_availability.rs"]
mod unit_availability;
#[path = "../unit_economy_complete.rs"]
mod unit_economy_complete;
#[path = "../winged_hussar.rs"]
mod winged_hussar;
