#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../dharma.rs"]
mod dharma;
#[path = "../support/founding.rs"]
mod founding;
#[path = "../lavra_borders.rs"]
mod lavra_borders;
#[path = "../mvemba_apostles.rs"]
mod mvemba_apostles;
#[path = "../pantheon_game_speed.rs"]
mod pantheon_game_speed;
#[path = "../philip_inquisition.rs"]
mod philip_inquisition;
#[path = "../religion_complete.rs"]
mod religion_complete;
#[path = "../religious_purchases.rs"]
mod religious_purchases;
#[path = "../shared_conversion_rules.rs"]
mod shared_conversion_rules;
