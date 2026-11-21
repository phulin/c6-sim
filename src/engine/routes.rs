//! Movement automation settles each step at the ordinary decision checkpoint.
use super::{
    actions::{self, MovementAttempt, PreparedAction},
    events::publish_decisions,
};
use crate::{
    engine::Command,
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Phase, StandingOrder},
    query::movement::{self, Affordability, StepPlan},
    rules::{Domain, Ruleset},
    systems::SystemCommand,
    unit_orders::{exploration_stop_reason, has_route_domain, plan_exploration_step, plan_move_to},
};
use std::collections::BTreeSet;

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
                .is_some_and(|u| u.standing_order.automates_movement())
        })
        .collect();
    units.sort_unstable();
    for unit in units {
        advance(rules, game, unit, events);
    }
}

pub(super) fn advance(rules: &Ruleset, game: &mut Game, id: UnitId, events: &mut Vec<String>) {
    let actor = game.active_player;
    for step_index in 0..MAX_STEPS_PER_ACTIVATION {
        let Some(unit) = game.units.get(id).filter(|u| u.owner == actor) else {
            return;
        };
        let order = unit.standing_order;
        if !order.automates_movement() {
            return;
        }
        if step_index == 0
            && order == StandingOrder::AutomateExploration
            && let Some(reason) = exploration_stop_reason(rules, game, id, unit)
        {
            stop(game, id, reason, events);
            return;
        }
        if unit.movement.is_empty() || blocked(rules, game) {
            return;
        }
        let from = unit.plot;
        if !has_route_domain(rules, unit)
            || crate::trade::is_active_trader(game, id)
            || crate::tactics::unit_pending(game, id)
        {
            stop(game, id, "the unit cannot move on this order", events);
            return;
        }
        let exploring = order == StandingOrder::AutomateExploration;
        let land_explorer = exploring && rules.units[&unit.kind].domain == Domain::Land;
        let villages_before = land_explorer.then(|| villages_in_sight(rules, game, actor, id));
        let Ok(observation) = crate::visibility::observe_movement(rules, game, actor) else {
            stop(game, id, "movement facts are unavailable", events);
            return;
        };
        let goal = match order {
            StandingOrder::MoveTo { destination } => {
                plan_move_to(rules, &observation, id, destination)
                    .and_then(|route| route.first().copied())
            }
            StandingOrder::AutomateExploration => plan_exploration_step(rules, &observation, id),
            _ => unreachable!(),
        };
        let Some(to) = goal else {
            stop(game, id, "no reachable frontier was found", events);
            return;
        };
        if land_explorer
            && observation.visible.contains(&to)
            && game.systems.npc.villages.contains(&to)
        {
            stop(
                game,
                id,
                &format!("a Tribal Village is at plot {}", to.0),
                events,
            );
            return;
        }
        if movement::observed_affordability(rules, &observation, id, to)
            == Affordability::Unaffordable
        {
            // The route is still usable when the formation's budget refreshes.
            return;
        }
        // The destination is fixed by the observation. Any undisclosed
        // obstruction now settles as an attempted step.
        let Ok(mut plan) = movement::prepare_step(rules, game, id, to) else {
            stop(game, id, "the plotted step is obstructed", events);
            return;
        };
        let planned_entry = matches!(plan, StepPlan::Move { .. });
        let hidden_village =
            planned_entry && land_explorer && game.systems.npc.villages.contains(&to);
        if hidden_village || planned_entry && exploring && has_hostile_occupant(game, actor, to) {
            // Stop before a hidden village reward or hostile entry effect.
            plan = StepPlan::Stop {
                escort: crate::tactics::escort(game, id),
            };
        }
        let moved = matches!(plan, StepPlan::Move { .. });
        let attempt = MovementAttempt::new(id, from, to);
        actions::apply_move(rules, game, actor, &attempt, plan, events);
        let arrived = moved
            && game
                .units
                .get(id)
                .is_some_and(|unit| unit.owner == actor && unit.plot == to);
        let reached_destination =
            matches!(order, StandingOrder::MoveTo { destination } if to == destination);
        if arrived {
            if reached_destination {
                events.push(format!("Unit {} reached its Move To destination", id.0));
            } else {
                game.units.get_mut(id).unwrap().standing_order = order;
            }
        }
        publish_decisions(rules, game, events);
        if hidden_village {
            events.push(format!(
                "Unit {} discovered a Tribal Village at plot {}",
                id.0, to.0
            ));
        }
        if !arrived || reached_destination {
            return;
        }
        if let Some(before) = villages_before
            && game
                .units
                .get(id)
                .is_some_and(|unit| unit.standing_order == order)
            && let Some(village) = villages_in_sight(rules, game, actor, id)
                .difference(&before)
                .next()
        {
            stop(
                game,
                id,
                &format!("a Tribal Village was spotted at plot {}", village.0),
                events,
            );
            return;
        }
    }
}

fn villages_in_sight(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
) -> BTreeSet<PlotId> {
    let Some(sight) = crate::visibility::unit_sight(rules, game, id) else {
        return BTreeSet::new();
    };
    game.systems
        .npc
        .villages
        .intersection(&game.players.get(actor).unwrap().visible)
        .copied()
        .filter(|&plot| sight.sees_plot(plot))
        .collect()
}

fn has_hostile_occupant(game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    game.units.iter().any(|(_, unit)| {
        unit.plot == plot && unit.kind != "spy" && crate::query::at_war(game, actor, unit.owner)
    }) || game.systems.culture.people.iter().any(|person| {
        crate::query::at_war(game, actor, person.owner)
            && person.on_map().is_some_and(|(current, _)| current == plot)
            && crate::culture::person_active(game, person)
    })
}

fn stop(game: &mut Game, id: UnitId, reason: &str, events: &mut Vec<String>) {
    let unit = game.units.get_mut(id).unwrap();
    let message = match unit.standing_order {
        StandingOrder::AutomateExploration => {
            format!("Unit {} ended Automate Exploration because {reason}", id.0)
        }
        _ => format!(
            "Unit {} stopped its Move To order and needs new orders",
            id.0
        ),
    };
    unit.resume_attention();
    events.push(message);
}
