#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../city_policy_modifiers.rs"]
mod city_policy_modifiers;
#[path = "../colonial_policies.rs"]
mod colonial_policies;
#[path = "../government_anarchy.rs"]
mod government_anarchy;
#[path = "../government_plaza_adjacency.rs"]
mod government_plaza_adjacency;
#[path = "../government_plaza_lifecycle.rs"]
mod government_plaza_lifecycle;
#[path = "../gs_policy_catalog.rs"]
mod gs_policy_catalog;
#[path = "../ordinary_governments.rs"]
mod ordinary_governments;
#[path = "../policy_configuration.rs"]
mod policy_configuration;
#[path = "../policy_expansion.rs"]
mod policy_expansion;
#[path = "../standard_policy_effects.rs"]
mod standard_policy_effects;
#[path = "../tier4_governments.rs"]
mod tier4_governments;
