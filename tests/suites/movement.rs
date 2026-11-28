#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../activity_recovery.rs"]
mod activity_recovery;
#[path = "../canals.rs"]
mod canals;
#[path = "../cliffs.rs"]
mod cliffs;
#[path = "../support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "../cothon_healing.rs"]
mod cothon_healing;
#[path = "../escort_unique_units.rs"]
mod escort_unique_units;
#[path = "../support/flat_owned_city.rs"]
mod flat_owned_city;
#[path = "../support/founding.rs"]
mod founding;
#[path = "../friendly_territory.rs"]
mod friendly_territory;
#[path = "../gitarja_shore.rs"]
mod gitarja_shore;
#[path = "../golden_gate.rs"]
mod golden_gate;
#[path = "../longship_mobility.rs"]
mod longship_mobility;
#[path = "../movement_budget.rs"]
mod movement_budget;
#[path = "../occupied_tile_movement.rs"]
mod occupied_tile_movement;
#[path = "../qin_canals.rs"]
mod qin_canals;
#[path = "../redcoat_disembark.rs"]
mod redcoat_disembark;
#[path = "../scout_return_routes.rs"]
mod scout_return_routes;
#[path = "../tunnel_movement.rs"]
mod tunnel_movement;
