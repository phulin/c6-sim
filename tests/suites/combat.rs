#![allow(
    clippy::duplicate_mod,
    reason = "Case modules load fixtures through their existing paths"
)]

#[path = "../basil_city_damage.rs"]
mod basil_city_damage;
#[path = "../chariot_readiness.rs"]
mod chariot_readiness;
#[path = "../city_combat_war_weariness.rs"]
mod city_combat_war_weariness;
#[path = "../support/city_state_opening.rs"]
mod city_state_opening;
#[path = "../combat_assessment.rs"]
mod combat_assessment;
#[path = "../combat_defeat.rs"]
mod combat_defeat;
#[path = "../combat_experience.rs"]
mod combat_experience;
#[path = "../combat_method.rs"]
mod combat_method;
#[path = "../combat_policy_modifiers.rs"]
mod combat_policy_modifiers;
#[path = "../dual_attack_choice.rs"]
mod dual_attack_choice;
#[path = "../embarked_unit_defense.rs"]
mod embarked_unit_defense;
#[path = "../enkidu.rs"]
mod enkidu;
#[path = "../field_upgrade_progression.rs"]
mod field_upgrade_progression;
#[path = "../priority_target.rs"]
mod priority_target;
#[path = "../ranged_admission.rs"]
mod ranged_admission;
#[path = "../stock_battle_weariness.rs"]
mod stock_battle_weariness;
#[path = "../sultan_saladin_combat.rs"]
mod sultan_saladin_combat;
#[path = "../tactics.rs"]
mod tactics;
#[path = "../tactics_complete.rs"]
mod tactics_complete;
#[path = "../tagma_aura.rs"]
mod tagma_aura;
