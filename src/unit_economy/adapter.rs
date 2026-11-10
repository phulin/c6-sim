//! Resolve world facts for the quote evaluator.
use super::UpgradeFacts;
use crate::{
    ids::{CityId, UnitId},
    model::Game,
    rules::{ResourceClass, Ruleset},
};

pub fn acquisition_retained_percent(game: &Game, city: CityId) -> i32 {
    crate::diplomacy::strategic_resource_requirement_percent(game, city)
}

pub fn upgrade_facts(game: &Game, unit: UnitId) -> UpgradeFacts {
    UpgradeFacts {
        formation_size: crate::tactics::formation(game, unit),
        levied_discount: crate::diplomacy::levied_upgrade_discount(game, unit),
        resource_exempt: crate::civilization::complete::unit_resource_exempt(game, unit),
    }
}

pub fn validate_stocks(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (_, player) in game.players.iter() {
        if player.resources.iter().any(|(key, stock)| {
            *stock < 0
                && rules
                    .resources
                    .get(key)
                    .is_some_and(|resource| resource.class == ResourceClass::Strategic)
        }) {
            return Err("negative strategic resource stock".into());
        }
    }
    Ok(())
}
