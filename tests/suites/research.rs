#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../support/founding.rs"]
mod founding;
#[path = "../ordinary_boost_consumers.rs"]
mod ordinary_boost_consumers;
#[path = "../research_boosts.rs"]
mod research_boosts;
#[path = "../research_catch_up.rs"]
mod research_catch_up;
#[path = "../research_completion_rewards.rs"]
mod research_completion_rewards;
#[path = "../research_progress.rs"]
mod research_progress;
#[path = "../research_team_sharing.rs"]
mod research_team_sharing;
#[path = "../scientist_activation_sites.rs"]
mod scientist_activation_sites;
#[path = "../space_race.rs"]
mod space_race;
