//! Resolve world facts for the quote evaluator.
use super::{UpgradeFacts, UpgradePlan, known_friendly_upgrade_plot, plan_upgrade_at_speed};
use crate::{
    ids::{CityId, PlayerId, UnitId},
    model::{Game, Player, Unit},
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

/// Quote a field upgrade from the addressed unit and the actor's published facts.
pub(crate) fn upgrade_option<'r>(
    rules: &'r Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    id: UnitId,
    unit: &Unit,
) -> Option<UpgradePlan<'r>> {
    if unit.movement.is_empty()
        || (!player.policies.is_empty() && player.kind != crate::model::PlayerKind::Major)
        || !known_friendly_upgrade_plot(
            player.visible.contains(&unit.plot),
            player.known_plots.get(&unit.plot),
            |owner| crate::territory::from_visible_border(game, actor, player, owner),
        )
        || crate::trade::is_active_trader(game, id)
    {
        return None;
    }
    let policies = crate::ordinary_content::active_policy_keys(rules, game, actor)
        .cloned()
        .collect();
    plan_upgrade_at_speed(
        rules,
        unit,
        player,
        true,
        &policies,
        upgrade_facts(game, id),
        crate::environment::speed_percent(game),
    )
    .ok()
}

pub fn validate_stocks(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (_, player) in game.players.iter() {
        if player.reserved_resources.iter().any(|(key, stock)| {
            *stock < 0
                || rules
                    .resources
                    .get(key)
                    .is_none_or(|resource| resource.class != ResourceClass::Strategic)
        }) {
            return Err("invalid strategic resource reservation".into());
        }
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
