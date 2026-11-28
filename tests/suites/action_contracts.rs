#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../action_spaces.rs"]
mod action_spaces;
#[path = "../completion_integration.rs"]
mod completion_integration;
#[path = "../support/founding.rs"]
mod founding;
#[path = "../founding_action_contract.rs"]
mod founding_action_contract;
#[path = "../movement_action_contract.rs"]
mod movement_action_contract;
#[path = "../offer_response_contract.rs"]
mod offer_response_contract;
#[path = "../pillage_action_contract.rs"]
mod pillage_action_contract;
#[path = "../quest_action_contract.rs"]
mod quest_action_contract;
#[path = "../tile_purchase_contract.rs"]
mod tile_purchase_contract;
#[path = "../trade_destination_contract.rs"]
mod trade_destination_contract;
