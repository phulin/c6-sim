//! Movement automation settles each step at the ordinary decision checkpoint.
use super::{
    actions::{self, MovementAttempt, PreparedAction},
    events::publish_decisions,
};
use crate::{
    engine::Command,
    ids::{PlayerId, UnitId},
    model::{Game, Phase, StandingOrder},
    query::movement::{self, Affordability, StepPlan},
    rules::Ruleset,
    systems::SystemCommand,
    unit_orders::{has_route_domain, plan_move_to},
};

const MAX_STEPS_PER_ACTIVATION: usize = 64;

fn blocked(rules: &Ruleset, game: &Game) -> bool {
    game.phase == Phase::Finished
        || game.world.winner.is_some()
        || actions::blocking_obligations(rules, game, game.active_player)
            .next()
            .is_some()
}

pub(super) fn resolves_gate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    action: &PreparedAction<'_, Command>,
) -> bool {
    matches!(
        action,
        PreparedAction::Configuration { .. }
            | PreparedAction::Legacy(Command::System(
                SystemCommand::ResolveCapturedCity { .. }
                    | SystemCommand::Tactics(crate::tactics::Command::ResolveCivilian { .. })
            ))
    ) && actions::blocking_obligations(rules, game, actor)
        .next()
        .is_some()
}

pub(super) fn advance_activation(rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) {
    if blocked(rules, game) {
        return;
    }
    let actor = game.active_player;
    let mut units: Vec<_> = game
        .players
        .get(actor)
        .into_iter()
        .flat_map(|player| player.units.iter().copied())
        .filter(|&id| {
            game.units
                .get(id)
                .is_some_and(|u| matches!(u.standing_order, StandingOrder::MoveTo { .. }))
        })
        .collect();
    units.sort_unstable();
    for unit in units {
        advance(rules, game, unit, events);
    }
}

pub(super) fn advance(rules: &Ruleset, game: &mut Game, id: UnitId, events: &mut Vec<String>) {
    let actor = game.active_player;
    for _ in 0..MAX_STEPS_PER_ACTIVATION {
        let Some(unit) = game.units.get(id).filter(|u| u.owner == actor) else {
            return;
        };
        let StandingOrder::MoveTo { destination } = unit.standing_order else {
            return;
        };
        if unit.movement.is_empty() || blocked(rules, game) {
            return;
        }
        let from = unit.plot;
        if !has_route_domain(rules, unit)
            || crate::trade::is_active_trader(game, id)
            || crate::tactics::unit_pending(game, id)
        {
            stop(game, id, events);
            return;
        }
        let Ok(observation) = crate::visibility::observe_movement(rules, game, actor) else {
            stop(game, id, events);
            return;
        };
        let Some(to) = plan_move_to(rules, &observation, id, destination)
            .and_then(|route| route.first().copied())
        else {
            stop(game, id, events);
            return;
        };
        if movement::observed_affordability(rules, &observation, id, to)
            == Affordability::Unaffordable
        {
            // The route is still usable when the formation's budget refreshes.
            return;
        }
        let Ok(plan) = movement::prepare_step(rules, game, id, to) else {
            stop(game, id, events);
            return;
        };
        let moved = matches!(plan, StepPlan::Move { .. });
        let attempt = MovementAttempt::new(id, from, to);
        actions::apply_move(rules, game, actor, &attempt, plan, events);
        let arrived = moved
            && game
                .units
                .get(id)
                .is_some_and(|unit| unit.owner == actor && unit.plot == to);
        if arrived {
            if to == destination {
                events.push(format!("Unit {} reached its Move To destination", id.0));
            } else {
                game.units.get_mut(id).unwrap().standing_order =
                    StandingOrder::MoveTo { destination };
            }
        }
        publish_decisions(rules, game, events);
        if !arrived || to == destination {
            return;
        }
    }
}

fn stop(game: &mut Game, id: UnitId, events: &mut Vec<String>) {
    game.units.get_mut(id).unwrap().resume_attention();
    events.push(format!(
        "Unit {} stopped its Move To order and needs new orders",
        id.0
    ));
}
