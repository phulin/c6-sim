#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

fn disable_domination(game: &mut c6_sim::model::Game) {
    use c6_sim::model::{VictoryConditions, VictoryKind};
    game.world.victory_conditions =
        VictoryConditions::from_enabled(VictoryKind::ALL.into_iter().filter(|&kind| {
            kind != VictoryKind::Domination && game.world.victory_conditions.is_enabled(kind)
        }));
}

#[path = "../support/city_state_opening.rs"]
mod city_state_opening;
#[path = "../support/founding.rs"]
mod founding;
#[path = "../support/owner_activation.rs"]
mod owner_activation;

#[path = "../city_state_border_access.rs"]
mod city_state_border_access;
#[path = "../city_state_border_growth.rs"]
mod city_state_border_growth;
#[path = "../city_state_liberation_placement.rs"]
mod city_state_liberation_placement;
#[path = "../city_state_picker.rs"]
mod city_state_picker;
#[path = "../citystate_improvement_tourism.rs"]
mod citystate_improvement_tourism;
#[path = "../citystate_policy_income.rs"]
mod citystate_policy_income;
#[path = "../citystate_quest_lifecycle.rs"]
mod citystate_quest_lifecycle;
#[path = "../envoy_buildings.rs"]
mod envoy_buildings;
#[path = "../governor_establishment_memory.rs"]
mod governor_establishment_memory;
#[path = "../governors_citystates_complete.rs"]
mod governors_citystates_complete;
#[path = "../hanno_grant.rs"]
mod hanno_grant;
#[path = "../levy_game_speed.rs"]
mod levy_game_speed;
#[path = "../stock_initial_city_state_quests.rs"]
mod stock_initial_city_state_quests;
#[path = "../suzerain_visibility.rs"]
mod suzerain_visibility;
