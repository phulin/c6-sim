//! Checked adjacent Swap Units for stock units on ordinary land.

use crate::{
    content::STOCK_RULESET_ID,
    engine::{
        actions::{self, MovementAttempt},
        events::PublicationState,
    },
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, MainPlotOccupant},
    query::movement,
    rules::{Domain, FormationClass, Ruleset, StockUnitLocationLayer},
    tactics,
};

pub(in crate::engine) struct Plan {
    initiator: Leg,
    target: Leg,
}

struct Leg {
    unit: UnitId,
    from: PlotId,
    to: PlotId,
}

pub(in crate::engine) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    initiator: UnitId,
    to: PlotId,
) -> Result<Plan, String> {
    prepare_swap(rules, game, actor, initiator, to, false)
}

pub(crate) fn allows_observed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    initiator: UnitId,
    to: PlotId,
) -> bool {
    prepare_swap(rules, game, actor, initiator, to, true).is_ok()
}

fn prepare_swap(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    initiator: UnitId,
    to: PlotId,
    disclosed_only: bool,
) -> Result<Plan, String> {
    if rules.id != STOCK_RULESET_ID {
        return Err("Swap Units requires the stock ruleset".into());
    }
    let unit = actions::own_unit(game, actor, initiator)?;
    let definition = crate::unit_orders::route_definition(rules, unit)
        .filter(|definition| definition.domain == Domain::Land && !unit.embarked && unit.hp > 0)
        .ok_or("Swap Units requires an unembarked land unit")?;
    let layer = rules
        .stock_unit_location_layer(&unit.kind)
        .ok_or("Swap Units participant has no stock location layer")?;
    let from = unit.plot;
    if game.board.distance(from, to) != Some(1) {
        return Err("Swap Units requires adjacent plots".into());
    }
    let raw_return_price = movement::stock_swap_land_plot_cost(game, from)
        .filter(|_| {
            game.board
                .get(to)
                .is_some_and(|tile| !crate::query::is_water(tile))
        })
        .ok_or("Swap Units requires ordinary land plots")?;
    let target = select_target(rules, game, actor, to, layer, definition.formation_class())?;
    let target_unit = game.units.get(target).unwrap();
    if target_unit.embarked
        || crate::unit_orders::route_definition(rules, target_unit)
            .is_none_or(|definition| definition.domain != Domain::Land)
    {
        return Err("Swap Units requires an unembarked land target".into());
    }
    if unit.movement.is_empty() || target_unit.movement.is_empty() {
        return Err("Swap Units requires remaining movement on both units".into());
    }
    if target_unit.movement < raw_return_price
        && target_unit.movement < crate::readiness::individual_allowance(rules, game, target)
    {
        return Err("Swap Units target has insufficient movement for the source terrain".into());
    }
    movement::prepare_stock_swap_step(rules, game, initiator, to, Some(target), disclosed_only)
        .map_err(|reason| {
            format!("Swap Units requires a legal direct move for the initiator ({reason})")
        })?;
    movement::prepare_stock_swap_step(rules, game, target, from, Some(initiator), disclosed_only)
        .map_err(|reason| {
        format!("Swap Units requires a legal direct move for the target ({reason})")
    })?;
    Ok(Plan {
        initiator: Leg {
            unit: initiator,
            from,
            to,
        },
        target: Leg {
            unit: target,
            from: to,
            to: from,
        },
    })
}

fn select_target(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
    layer: StockUnitLocationLayer,
    class: FormationClass,
) -> Result<UnitId, String> {
    let eligible = |id| {
        game.units.get(id).is_some_and(|unit| {
            unit.owner == actor
                && unit.hp > 0
                && rules.stock_unit_location_layer(&unit.kind) == Some(layer)
                && rules
                    .units
                    .get_kind(&unit.kind)
                    .is_some_and(|def| def.formation_class() == class)
        })
    };
    if layer == StockUnitLocationLayer::Main && class == FormationClass::Civilian {
        for occupant in game.main_plot_occupants_in_entry_order(rules, plot) {
            match occupant {
                MainPlotOccupant::Unit(id) if eligible(id) => return Ok(id),
                MainPlotOccupant::GreatPerson(index) => {
                    let person = &game.systems.culture.people[index as usize];
                    if person.owner == actor && crate::culture::person_active(game, person) {
                        return Err(
                            "Swap Units with a standalone Great Person is unsupported".into()
                        );
                    }
                }
                _ => {}
            }
        }
    } else if let Some(target) = game
        .units
        .ids_at_plot_in_entry_order(plot)
        .into_iter()
        .find(|&id| eligible(id))
    {
        return Ok(target);
    }
    Err(
        "Swap Units requires a same-owner unit of the same formation class and location layer"
            .into(),
    )
}

pub(in crate::engine) fn apply(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plan: Plan,
    events: &mut Vec<String>,
    publication: &mut PublicationState<'_>,
) {
    // The target gets an ordinary live move to the saved source. Entry or
    // publication on the first leg can change the state seen by this quote.
    for (leg, bypass) in [
        (plan.initiator, Some(plan.target.unit)),
        (plan.target, None),
    ] {
        if !move_leg(rules, game, actor, &leg, bypass, events, publication) {
            events.push(format!(
                "Unit {} could not complete its Swap Units move",
                leg.unit.0
            ));
        }
    }
}

fn move_leg(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    leg: &Leg,
    bypass: Option<UnitId>,
    events: &mut Vec<String>,
    publication: &mut PublicationState<'_>,
) -> bool {
    if game
        .units
        .get(leg.unit)
        .is_none_or(|unit| unit.owner != actor || unit.plot != leg.from)
    {
        return false;
    }
    let participants: Vec<_> = tactics::movement_participants(game, leg.unit).collect();
    for member in participants {
        if let Some(unit) = game
            .units
            .get_mut(member)
            .filter(|unit| unit.owner == actor)
        {
            unit.resume_attention();
        }
    }
    let Ok(step) = movement::prepare_stock_swap_step(rules, game, leg.unit, leg.to, bypass, false)
    else {
        return false;
    };
    let changes = publication.movement(game, actor, leg.unit, &[leg.to]);
    publication.start(game, &changes);
    let attempt = MovementAttempt::new(leg.unit, leg.from, leg.to);
    actions::apply_move(rules, game, actor, &attempt, step, events);
    publication.publish(rules, game, events, None, changes);
    game.units
        .get(leg.unit)
        .is_some_and(|unit| unit.owner == actor && unit.plot == leg.to)
}

pub(super) fn execute_npc_request(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    (unit, to): (UnitId, PlotId),
    events: &mut Vec<String>,
    publication: &mut PublicationState<'_>,
) -> bool {
    if rules.id != STOCK_RULESET_ID || actions::own_unit(game, actor, unit).is_err() {
        return false;
    }
    // A native tactical request replaces the initiator's prior operation
    // before admission. Deferred or invalid transient Swap operations are
    // outside the simulator's standing-order model.
    game.units.get_mut(unit).unwrap().resume_attention();
    let Ok(plan) = prepare(rules, game, actor, unit, to) else {
        return false;
    };
    apply(rules, game, actor, plan, events, publication);
    true
}

#[cfg(test)]
mod tests;
