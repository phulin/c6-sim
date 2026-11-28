#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../activation_lifecycle.rs"]
mod activation_lifecycle;
#[path = "../support/city_state_opening.rs"]
mod city_state_opening;
#[path = "../completion_queries.rs"]
mod completion_queries;
#[path = "../engine.rs"]
mod engine;
#[path = "../engine_expansion.rs"]
mod engine_expansion;
#[path = "../expansion_invariants.rs"]
mod expansion_invariants;
#[path = "../support/founding.rs"]
mod founding;
#[path = "../npc.rs"]
mod npc;
#[path = "../outpost_quests.rs"]
mod outpost_quests;
#[path = "../policy.rs"]
mod policy;
#[path = "../snapshot_validation.rs"]
mod snapshot_validation;
#[path = "../systems.rs"]
mod systems;
#[path = "../terminal_snapshot.rs"]
mod terminal_snapshot;
#[path = "../validation_expansion.rs"]
mod validation_expansion;
