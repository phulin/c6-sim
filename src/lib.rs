//! Standalone approximate Civilization-inspired simulation; no native parity claims.
pub mod content;
pub mod engine;
pub mod hex;
pub mod ids;
pub mod model;
pub mod modifier;
pub mod policy;
pub mod query;
pub mod rng;
pub mod rules;
pub mod setup;
pub mod store;
pub mod systems;
pub mod validation;
pub mod visibility;
pub mod yields;

pub use engine::{Command, Decision, Simulator};
pub use setup::GameConfig;
