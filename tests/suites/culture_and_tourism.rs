#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../support/founding.rs"]
mod founding;
#[path = "../support/owner_activation.rs"]
mod owner_activation;

#[path = "../archaeologist_home.rs"]
mod archaeologist_home;
#[path = "../archaeology_history.rs"]
mod archaeology_history;
#[path = "../biosphere_tourism.rs"]
mod biosphere_tourism;
#[path = "../cultural_dominance.rs"]
mod cultural_dominance;
#[path = "../culture.rs"]
mod culture;
#[path = "../culture_person_view.rs"]
mod culture_person_view;
#[path = "../foreign_archaeology.rs"]
mod foreign_archaeology;
#[path = "../marae_features.rs"]
mod marae_features;
#[path = "../nkisi_work_yields.rs"]
mod nkisi_work_yields;
#[path = "../shipwreck_archaeology.rs"]
mod shipwreck_archaeology;
#[path = "../ski_resort.rs"]
mod ski_resort;
#[path = "../thanh_tourism.rs"]
mod thanh_tourism;
#[path = "../tokugawa_tourism.rs"]
mod tokugawa_tourism;
#[path = "../tourism_complete.rs"]
mod tourism_complete;
