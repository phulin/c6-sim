#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../conquest_historic_moments.rs"]
mod conquest_historic_moments;
#[path = "../district_historic_moments.rs"]
mod district_historic_moments;
#[path = "../engineer_historic_moments.rs"]
mod engineer_historic_moments;
#[path = "../era_score_thresholds.rs"]
mod era_score_thresholds;
#[path = "../exploration_historic_moments.rs"]
mod exploration_historic_moments;
#[path = "../formation_historic_moments.rs"]
mod formation_historic_moments;
#[path = "../support/founding.rs"]
mod founding;
