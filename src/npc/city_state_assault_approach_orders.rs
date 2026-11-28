//! Ordinary land movement for the City-State City Assault Approach node.

use super::{
    city_state_assault::AssaultStage,
    city_state_assault_approach::{ApproachDecision, ApproachReason, friendly_occupant},
};
use crate::{
    Command,
    content::STOCK_RULESET_ID,
    hex::visit_plot_rings,
    ids::{PlayerId, PlotId, UnitId},
    model::Game,
    query::{self, movement::observed::Facts},
    rules::{Domain, Ruleset},
    unit_orders::stock_operation_reachable_arrivals,
};

/// Apply the Move node after the saved Approach decision. The controller owns
/// the readiness and Leader Tag condition, subsequent attacks, and retirement.
pub(crate) fn execute(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    decision: ApproachDecision,
    ready_without_leader_tag: bool,
    execute_order: impl FnMut(&mut Game, Command) -> bool,
) {
    use ApproachReason::{Actual, Deadline, InvalidTarget, Predicted, StillApproaching};

    let stage = match decision.reason {
        InvalidTarget => return,
        Actual | Predicted { .. } => AssaultStage::Assault,
        StillApproaching | Deadline => AssaultStage::Approach,
    };
    if rules.id != STOCK_RULESET_ID
        || game.ruleset_id != STOCK_RULESET_ID
        || game.active_player != owner
    {
        return;
    }
    let Some(assault) = game.systems.npc.city_state_assaults.active(owner) else {
        return;
    };
    if assault.stage != stage || !assault.target.is_owned_city(game, assault.enemy) {
        return;
    }
    let target = assault.target.plot;
    let land = assault.land_members.clone();
    let naval = assault.naval_members.clone();
    execute_move(
        rules,
        game,
        owner,
        target,
        &land,
        naval.as_deref().unwrap_or_default(),
        decision.reason == Actual && ready_without_leader_tag,
        execute_order,
    );
}

pub(super) fn execute_move(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    target: PlotId,
    land: &[UnitId],
    naval: &[UnitId],
    suppress_movement: bool,
    mut execute_order: impl FnMut(&mut Game, Command) -> bool,
) {
    for &id in land.iter().chain(naval) {
        if let Some(unit) = game.units.get_mut(id)
            && unit.owner == owner
            && unit.standing_order.automates_movement()
        {
            unit.resume_attention();
        }
    }
    if suppress_movement {
        return;
    }

    let mut movers: Vec<_> = land
        .iter()
        .copied()
        .filter_map(|id| {
            let unit = game.units.get(id)?;
            let def = rules.units.get_kind(&unit.kind)?;
            if unit.owner != owner
                || unit.hp <= 0
                || unit.embarked
                || def.domain != Domain::Land
                || query::remaining_movement(rules, game, id).is_empty()
            {
                return None;
            }
            Some((game.board.distance(unit.plot, target)?, id))
        })
        .collect();
    movers.sort_by_key(|&(distance, _)| distance);
    for (_, id) in movers {
        // Movement of the previous unit can change the next unit's allowance,
        // visibility, and the destination's occupants.
        if query::remaining_movement(rules, game, id).is_empty() {
            continue;
        }
        let Some(destination) = move_destination(rules, game, owner, id, target) else {
            continue;
        };
        execute_order(
            game,
            Command::MoveTo {
                unit: id,
                destination,
            },
        );
    }
}

fn move_destination(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    id: UnitId,
    target: PlotId,
) -> Option<PlotId> {
    let facts = Facts {
        game,
        actor: owner,
        player: game.players.get(owner)?,
    };
    let mover = facts.owned_unit(id).filter(|unit| unit.hp > 0)?;
    let capabilities = query::movement_capabilities(rules, game, id)?;
    let layer = rules.stock_unit_location_layer(&mover.kind)?;
    let placement = |plot| {
        game.board.get(plot).is_some_and(|tile| {
            crate::geography::passable(game, plot)
                && query::terrain_entry_allowed(&capabilities, tile)
                && facts.territorial_entry(rules, mover, Some(&capabilities), tile.owner)
        })
    };
    let enemy_district =
        |plot| query::movement::enemy_defensible_district(rules, game, owner, plot);
    let friendly_blocker = |plot| plot != mover.plot && friendly_occupant(rules, facts, id, plot);
    let visible_enemy = |plot| {
        facts.units_at_with_publication(rules, plot, false, |other| {
            other.hp > 0
                && facts.at_war(other.owner)
                && rules.stock_unit_location_layer(other.kind) == Some(layer)
        })
    };
    let mut radius = if crate::tactics::active_escort(rules, game, id).is_some() {
        0
    } else {
        query::unit_stats(rules, game, id)?.range.min(2)
    };
    if target != mover.plot
        && (!placement(target)
            || enemy_district(target)
            || visible_enemy(target)
            || friendly_blocker(target))
    {
        radius = radius.max(1);
    }
    let region = |plot| {
        game.systems
            .geography
            .map_regions
            .as_ref()?
            .plot_regions
            .get(&plot)
            .copied()
    };
    let target_region = region(target);
    let board = &game.board;
    let reachable = stock_operation_reachable_arrivals(rules, facts, id)
        .map(|arrival| arrival.plot)
        .find(|&plot| {
            board.distance(target, plot) == Some(radius) && (radius == 0 || !friendly_blocker(plot))
        });
    if let Some(plot) = reachable.filter(|&plot| region(plot) == target_region) {
        return (plot != mover.plot).then_some(plot);
    }

    let geometry = board.geometry();
    let combat_unit = crate::tactics::military_kind(rules, &mover.kind);
    let mut best = None;
    visit_plot_rings(geometry.hex(target)?, radius as i32, |hex| {
        let Some(plot) = geometry.id_at(hex) else {
            return;
        };
        // The fallback tests placement directly using the live plot roster.
        if !placement(plot) || combat_unit && enemy_district(plot) {
            return;
        }
        if game.units.iter().any(|(_, other)| {
            other.plot == plot
                && other.hp > 0
                && rules.stock_unit_location_layer(&other.kind) == Some(layer)
                && (other.owner == owner && plot != mover.plot || facts.at_war(other.owner))
        }) {
            return;
        }
        let Some(distance) = board.distance(mover.plot, plot) else {
            return;
        };
        let rank = (region(plot) != target_region, distance);
        if best.is_none_or(|(previous, _)| rank < previous) {
            best = Some((rank, plot));
        }
    });
    let destination = best.map_or(target, |(_, plot)| plot);
    (destination != mover.plot).then_some(destination)
}

#[cfg(test)]
mod tests;
