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

/// Per-unit upgrade facts before stock plot jurisdiction and owner waivers.
pub fn upgrade_facts(game: &Game, unit: UnitId) -> UpgradeFacts {
    UpgradeFacts {
        formation_size: crate::tactics::formation(game, unit),
        levied_discount: crate::diplomacy::levied_upgrade_discount(game, unit),
        resource_exempt: crate::civilization::complete::unit_resource_exempt(game, unit),
    }
}

pub(crate) fn plan_upgrade_on_plot<'r>(
    rules: &'r Ruleset,
    game: &Game,
    player: &Player,
    id: UnitId,
    unit: &Unit,
    plot_owner: Option<PlayerId>,
    friendly_territory: bool,
) -> Result<UpgradePlan<'r>, String> {
    let mut facts = upgrade_facts(game, id);
    if rules.id == crate::content::STOCK_RULESET_ID {
        // Stock field upgrades collect strategic payment through the plot's
        // governing city. The unit's individual upkeep exemption is unrelated.
        facts.resource_exempt = !plot_owner.is_some_and(|owner| {
            game.players.get(owner).is_some_and(|player| {
                player.cities.iter().any(|&city| {
                    game.cities.get(city).is_some_and(|city| {
                        city.owner == owner && city.territory.contains(&unit.plot)
                    })
                })
            })
        });
    }
    let policies = crate::ordinary_content::active_policy_keys(rules, game, unit.owner)
        .cloned()
        .collect();
    plan_upgrade_at_speed(
        rules,
        unit,
        player,
        friendly_territory,
        &policies,
        facts,
        crate::environment::speed_percent(game),
    )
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
    let known_tile = player.known_plots.get(&unit.plot);
    if unit.movement.is_empty()
        || (!player.policies.is_empty() && player.kind != crate::model::PlayerKind::Major)
        || !known_friendly_upgrade_plot(player.visible.contains(&unit.plot), known_tile, |owner| {
            crate::territory::from_visible_border(game, actor, player, owner)
        })
        || crate::trade::is_active_trader(game, id)
    {
        return None;
    }
    plan_upgrade_on_plot(
        rules,
        game,
        player,
        id,
        unit,
        known_tile.and_then(|tile| tile.owner),
        true,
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
