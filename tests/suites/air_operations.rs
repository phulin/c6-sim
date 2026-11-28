#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../air_attack_great_person.rs"]
mod air_attack_great_person;
#[path = "../air_combat.rs"]
mod air_combat;
#[path = "../support/air_fixture.rs"]
mod air_fixture;
#[path = "../air_pillage.rs"]
mod air_pillage;
#[path = "../aircraft_sight.rs"]
mod aircraft_sight;
#[path = "../support/legacy_fortifications.rs"]
mod legacy_fortifications;
#[path = "../neutral_airstrips.rs"]
mod neutral_airstrips;
#[path = "../spec_ops_paradrop.rs"]
mod spec_ops_paradrop;
