#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../babylon_traits.rs"]
mod babylon_traits;
#[path = "../catalog_roster.rs"]
mod catalog_roster;
#[path = "../civilization.rs"]
mod civilization;
#[path = "../civilization_traits.rs"]
mod civilization_traits;
#[path = "../civilizations_complete.rs"]
mod civilizations_complete;
#[path = "../dutch_rivers.rs"]
mod dutch_rivers;
#[path = "../support/founding.rs"]
mod founding;
#[path = "../grand_bazaar.rs"]
mod grand_bazaar;
#[path = "../navigation_school.rs"]
mod navigation_school;
#[path = "../ordinary_content_complete.rs"]
mod ordinary_content_complete;
#[path = "../spain_content.rs"]
mod spain_content;
#[path = "../unit_definition_ownership.rs"]
mod unit_definition_ownership;
