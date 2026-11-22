//! Standalone approximate Civilization-inspired simulation; no native parity claims.
pub mod bankruptcy;
pub mod bridges;
pub mod canals;
mod captured_infrastructure;
pub mod civilization;
pub mod content;
pub mod engine;
mod feature_removal;
pub mod government;
pub mod hex;
pub mod ids;
mod lifecycle;
pub mod model;
pub mod movement;
pub use movement::{MovementPoints, RouteTier};
pub mod modifier;
pub mod npc;
pub mod player_view;
pub mod policy;
pub mod query;
pub mod rng;
pub mod rules;
pub mod setup;
pub mod space_race;
pub mod store;
pub mod systems;
pub mod validation;
pub mod visibility;
pub mod yields;

pub use engine::{Command, Decision, Simulator};
pub use setup::{DifficultySettings, GameConfig, GameDifficulty};

pub mod culture;
pub mod diplomacy;
pub mod environment;
pub mod religion;
pub mod resources;

pub mod tactics;

pub mod standard_rules;

pub mod air;
pub mod capital;
pub mod city_economy;

pub mod congress;

pub mod espionage;

pub mod research;
pub mod research_boosts;

pub mod geography;

pub mod rock_bands;

pub mod trade;

pub mod ordinary_content;

pub mod action_space;

pub mod production_rules;

pub mod production;
pub mod unit_economy;
pub mod unit_orders;

pub mod cliffs;
pub mod founding;

pub mod formation_production;

pub mod unit_auras;

pub mod territory;
mod vegetation;

mod traversal;

pub mod readiness;

pub mod district_pricing;

pub mod fortifications;
