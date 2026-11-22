#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../engineer_harvesting.rs"]
mod engineer_harvesting;
#[path = "../feature_removal.rs"]
mod feature_removal;
#[path = "../forestry.rs"]
mod forestry;
#[path = "../poland_culture_bombs.rs"]
mod poland_culture_bombs;
#[path = "../rainforest_lumber_mill.rs"]
mod rainforest_lumber_mill;
#[path = "../resource_harvest.rs"]
mod resource_harvest;
#[path = "../seasteads.rs"]
mod seasteads;
#[path = "../workers.rs"]
mod workers;
