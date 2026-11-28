//! Projected attack origins for an ordinary land formation.

use super::reachable::{REACHABLE_TURNS, visit_attack_steps};
use crate::{
    MovementPoints,
    content::STOCK_RULESET_ID,
    ids::{PlotId, UnitId},
    query::{self, movement::observed::Facts},
    rules::{Domain, Ruleset, StockUnitLocationLayer, UnitClass},
    tactics::{self, PromotionId, StockRawCombatStrengths},
    unit_orders::routes::{Goal, RouteSearch},
};
use std::num::NonZeroU32;

const MAX_ATTACK_ORIGINS: usize = 6;

pub(crate) struct StockAttackOrigins {
    /// Effective attack range chooses the origin search. The forecast may
    /// separately choose an attack mode using the unit's strengths.
    pub(crate) range: u32,
    pub(crate) strengths: StockRawCombatStrengths,
    pub(crate) targets: Vec<StockTargetAttackOrigins>,
}

pub(crate) struct StockTargetAttackOrigins {
    pub(crate) target: PlotId,
    pub(crate) origins: Vec<StockAttackOrigin>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StockAttackOrigin {
    pub(crate) plot: PlotId,
    /// The current turn is one. An exhausted second-turn ranged landing can
    /// supply an attack on turn three.
    pub(crate) turns: NonZeroU32,
}

/// Cache projected origins for supplied land targets in their published order.
/// Terrain and arrival validity follow ordinary stock operation reachability on
/// discovered land. Naval, embarked, and undiscovered routes are outside this
/// search. Sight is evaluated from each projected position.
pub(crate) fn stock_attack_origins(
    rules: &Ruleset,
    facts: Facts<'_>,
    id: UnitId,
    targets: &[PlotId],
) -> Option<StockAttackOrigins> {
    if rules.id != STOCK_RULESET_ID {
        return None;
    }
    let game = facts.game;
    let unit = facts.owned_unit(id)?;
    let definition = rules.units.get_kind(&unit.kind)?;
    if unit.hp <= 0
        || unit.embarked
        || definition.domain != Domain::Land
        || tactics::formation(game, id) == 0
        || game.board.get(unit.plot).is_none_or(query::is_water)
    {
        return None;
    }
    let strengths = tactics::stock_raw_combat_strengths(rules, game, id, unit, definition);
    if !strengths.is_combat() {
        return None;
    }
    let mut search = RouteSearch::new(rules, facts, false, id, Goal::OperationReachability, true)?;
    if search.origin.embarked != 0
        || search
            .member_facts
            .iter()
            .any(|member| member.domain() != Domain::Land)
    {
        return None;
    }
    let stats = query::unescorted_unit_stats(rules, game, id)?;
    let radius = stats.movement.quarters() / MovementPoints::ONE.quarters()
        * u64::from(REACHABLE_TURNS)
        + u64::from(stats.range);
    // Stock land units start with this flag. Siege setup clears it, except
    // for Domrey. Expert Crew restores it for a unit that has the promotion.
    let can_attack_after_moving = definition.class != UnitClass::Siege
        || definition.move_and_fire
        || unit.promotions.contains_id(PromotionId::ExpertCrew)
        || stats.movement > MovementPoints::from_whole(definition.movement);
    let mut targets: Vec<_> = targets
        .iter()
        .copied()
        .filter(|&target| {
            facts.player.discovered.contains(&target)
                && game
                    .board
                    .get(target)
                    .is_some_and(|tile| !query::is_water(tile))
                && game
                    .board
                    .distance(unit.plot, target)
                    .is_some_and(|distance| u64::from(distance) <= radius)
        })
        .map(|target| StockTargetAttackOrigins {
            target,
            origins: Vec::new(),
        })
        .collect();
    if !targets.is_empty() {
        let layer = rules.stock_unit_location_layer(&unit.kind)?;
        let sight = (stats.range >= 2)
            .then(|| crate::visibility::unit_sight(rules, game, id))
            .flatten();
        let foreign_occupants: Vec<_> = targets
            .iter()
            .map(|entry| {
                stats.range == 0 && foreign_unit_in_layer(rules, facts, entry.target, layer)
            })
            .collect();

        visit_attack_steps(&mut search, id, |parent, arrival| {
            // The placement check applies to the sampled child. A melee
            // entry can separately record the parent as its attack origin.
            if parent.is_some()
                && (strengths.ranged > strengths.melee || strengths.bombard > strengths.melee)
                && game.board.get(arrival.plot).is_some_and(|tile| {
                    tile.city
                        .and_then(|id| game.cities.get(id))
                        .is_some_and(|city| city.plot == arrival.plot && facts.at_war(city.owner))
                })
            {
                return;
            }
            for (target, &foreign_occupant) in targets.iter_mut().zip(&foreign_occupants) {
                if target.origins.len() == MAX_ATTACK_ORIGINS {
                    continue;
                }
                let distance = game
                    .board
                    .distance(arrival.plot, target.target)
                    .expect("attack origins and targets are on the board");
                let exhausted = arrival.travel.remaining.is_empty();
                let (plot, delay) = if stats.range == 0 {
                    match (distance, parent) {
                        (0, Some(parent)) => (parent, false),
                        (1, _) if (parent.is_none() || exhausted) && !foreign_occupant => {
                            (arrival.plot, exhausted)
                        }
                        _ => continue,
                    }
                } else {
                    if distance == 0 || distance > stats.range {
                        continue;
                    }
                    if distance >= 2
                        && !sight.as_ref().is_some_and(|sight| {
                            sight.sees_plot_from_attack_origin(
                                arrival.plot,
                                target.target,
                                distance,
                            )
                        })
                    {
                        continue;
                    }
                    (
                        arrival.plot,
                        exhausted || parent.is_none() && !can_attack_after_moving,
                    )
                };
                if target.origins.iter().all(|origin| origin.plot != plot) {
                    target.origins.push(StockAttackOrigin {
                        plot,
                        turns: NonZeroU32::new(arrival.travel.turn + u32::from(delay))
                            .expect("projected travel starts on turn one"),
                    });
                }
            }
        });
    }
    Some(StockAttackOrigins {
        range: stats.range,
        strengths,
        targets,
    })
}

fn foreign_unit_in_layer(
    rules: &Ruleset,
    facts: Facts<'_>,
    plot: PlotId,
    layer: StockUnitLocationLayer,
) -> bool {
    let game = facts.game;
    let foreign = game.units.iter().any(|(_, unit)| {
        unit.plot == plot
            && unit.hp > 0
            && unit.owner != facts.actor()
            && rules.stock_unit_location_layer(&unit.kind) == Some(layer)
    });
    foreign
        || layer == StockUnitLocationLayer::Main
            && game.systems.culture.people.iter().any(|person| {
                person.charges > 0
                    && person.owner != facts.actor()
                    && person
                        .on_map()
                        .is_some_and(|(position, _)| position == plot)
            })
}

#[cfg(test)]
mod tests;
