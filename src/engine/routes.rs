//! Movement automation settles each step at the ordinary decision checkpoint.
use super::{
    actions::{self, MovementAttempt, PreparedAction},
    events::PublicationState,
};
use crate::{
    content::STOCK_RULESET_ID,
    engine::{AttackMode, Command, ObligationPriority},
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Phase, StandingOrder},
    player_view::PlayerView,
    query::movement::{self, Affordability, StepPlan, observed::Facts},
    rules::{Domain, Ruleset},
    unit_orders::{
        PlannedRoute, exploration_stop_reason, has_route_domain, plan_exploration_route,
        plan_move_to_route,
    },
};
use std::collections::BTreeSet;

const MAX_SEGMENTS_PER_ACTIVATION: usize = 64;

struct RetainedRoute {
    route: PlannedRoute,
    offset: usize,
    first_hidden: Option<usize>,
    destination_was_hidden: bool,
}

fn blocked(rules: &Ruleset, game: &Game) -> bool {
    game.phase != Phase::Decisions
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
    let priority = match action {
        PreparedAction::Configuration { .. } => ObligationPriority::PolicyLoadout,
        PreparedAction::ResolveCapturedCity(_) if rules.id != STOCK_RULESET_ID => {
            ObligationPriority::CapturedCity
        }
        _ => return false,
    };
    actions::blocking_obligations(rules, game, actor).any(|need| need.priority() == priority)
}

pub(super) fn advance_activation(
    rules: &Ruleset,
    game: &mut Game,
    events: &mut Vec<String>,
    publication: &mut PublicationState,
) {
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
        advance(rules, game, unit, events, publication);
    }
}

pub(super) fn advance(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    events: &mut Vec<String>,
    publication: &mut PublicationState,
) {
    let actor = game.active_player;
    let mut retained: Option<RetainedRoute> = None;
    for step_index in 0..MAX_SEGMENTS_PER_ACTIVATION {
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
        if blocked(rules, game) {
            return;
        }
        let attack_destination = match order {
            StandingOrder::MoveTo {
                destination,
                allow_attack: true,
            } if rules.id == STOCK_RULESET_ID => Some(destination),
            _ => None,
        };
        let movement_stopped = movement::ordinary_move_stopped(rules, game, id);
        if movement_stopped
            && !attack_destination
                .is_some_and(|plot| game.board.distance(unit.plot, plot) == Some(1))
        {
            if matches!(order, StandingOrder::MoveTo { .. }) {
                report_control_stop(id, events);
            }
            return;
        }
        if crate::query::remaining_movement(rules, game, id).is_empty() {
            return;
        }
        let from = unit.plot;
        if !has_route_domain(rules, unit) || crate::trade::is_active_trader(game, id) {
            stop(game, id, "the unit cannot move on this order", events);
            return;
        }
        let exploring = order == StandingOrder::AutomateExploration;
        let land_explorer = exploring && rules.units[unit.kind.as_str()].domain == Domain::Land;
        let villages_before = land_explorer.then(|| villages_in_sight(rules, game, actor, id));
        let Ok(view) = PlayerView::new(rules, game) else {
            stop(game, id, "movement facts are unavailable", events);
            return;
        };
        let view = view.with_published_sightings(publication.has_published_sightings());
        let facts = view.movement_facts();
        let published = view.has_published_sightings();
        let stock_move = rules.id == STOCK_RULESET_ID && !exploring;
        let cached = retained.take();
        let mut was_cached = false;
        let next = match order {
            StandingOrder::MoveTo { destination, .. } => {
                let mut intermediary = None;
                let mut next = None;
                if let Some(cached) = cached
                    && let Some(segment) = cached.route.segment_from(cached.offset)
                {
                    let end = cached.offset + segment.len();
                    if !cached.route.ready_through(end) {
                        return;
                    }
                    if !(cached.destination_was_hidden && facts.visible(destination)) {
                        let flagged = cached.first_hidden.is_some_and(|index| index < end)
                            || cached.destination_was_hidden && segment.contains(&destination);
                        if flagged {
                            intermediary =
                                cached.route.first_turn_end().filter(|&plot| plot != from);
                        } else {
                            was_cached = true;
                            next = Some(cached);
                        }
                    }
                }
                next.or_else(|| {
                    let route = intermediary
                        .filter(|&plot| plot != destination)
                        .and_then(|plot| {
                            plan_move_to_route(rules, facts, published, id, plot, false)
                        })
                        .or_else(|| {
                            plan_move_to_route(
                                rules,
                                facts,
                                published,
                                id,
                                destination,
                                attack_destination.is_some(),
                            )
                        })?;
                    let first_hidden = stock_move
                        .then(|| route.first_hidden(|plot| facts.visible(plot)))
                        .flatten();
                    Some(RetainedRoute {
                        route,
                        offset: 0,
                        first_hidden,
                        destination_was_hidden: stock_move && !facts.visible(destination),
                    })
                })
            }
            StandingOrder::AutomateExploration => {
                plan_exploration_route(rules, facts, published, id).map(|route| RetainedRoute {
                    route,
                    offset: 0,
                    first_hidden: None,
                    destination_was_hidden: false,
                })
            }
            _ => unreachable!(),
        };
        let Some(mut next) = next else {
            if movement_stopped {
                report_control_stop(id, events);
            } else {
                stop(game, id, "no reachable frontier was found", events);
            }
            return;
        };
        if next.offset == 0 && !next.route.first_ready() {
            return;
        }
        let segment = if next.offset == 0 {
            next.route.first_segment()
        } else {
            next.route
                .segment_from(next.offset)
                .expect("route contains a step")
        };
        let end = next.offset + segment.len();
        let to = *segment.last().expect("route has a step");
        let destination = match order {
            StandingOrder::MoveTo { destination, .. } => destination,
            _ => to,
        };
        if segment.len() == 1
            && attack_destination == Some(to)
            && facts.visible(to)
            && game.board.distance(from, to) == Some(1)
            && let Some((command, action)) = prepare_melee(rules, facts, published, id, to)
        {
            let changes = publication.command(rules, game, actor, &command);
            publication.start(game, &changes);
            events.extend(actions::apply(rules, game, actor, action, None).events);
            if let Some(unit) = game.units.get_mut(id)
                && unit.standing_order == order
            {
                unit.resume_attention();
            }
            publication.publish(rules, game, events, None, changes);
            return;
        }
        if movement_stopped && segment.len() > 1 {
            report_control_stop(id, events);
            return;
        }
        if land_explorer && facts.visible_village(to) {
            stop(
                game,
                id,
                &format!("a Tribal Village is at plot {}", to.0),
                events,
            );
            return;
        }
        let attempt = MovementAttempt::new(id, from, to);
        let changes = publication.movement(game, actor, id, segment);
        let mut passage = None;
        let (moved, hidden_village) = if segment.len() == 1 {
            if !movement_stopped
                && movement::fact_affordability(rules, facts, published, id, to)
                    == Affordability::Unaffordable
            {
                // The route is still usable when the formation's budget refreshes.
                return;
            }
            // The destination is fixed by the observation. Any undisclosed
            // obstruction now settles as an attempted step.
            let Ok(mut plan) = movement::prepare_placement(rules, game, id, to, destination) else {
                if was_cached {
                    continue;
                }
                stop(game, id, "the plotted step is obstructed", events);
                return;
            };
            if movement_stopped {
                report_control_stop(id, events);
                return;
            }
            let planned_entry = matches!(plan, StepPlan::Move { .. });
            let hidden_village =
                planned_entry && land_explorer && game.systems.npc.villages.contains(&to);
            if hidden_village || planned_entry && exploring && has_hostile_occupant(game, actor, to)
            {
                plan = movement::stopped_step(game, id);
            }
            let moved = matches!(plan, StepPlan::Move { .. });
            actions::apply_move(rules, game, actor, &attempt, plan, events);
            (moved, hidden_village)
        } else {
            let prepared = movement::prepare_transit(rules, game, id, segment, destination);
            let hidden_village =
                prepared.is_ok() && land_explorer && game.systems.npc.villages.contains(&to);
            match prepared {
                Ok(plan)
                    if !hidden_village && !(exploring && has_hostile_occupant(game, actor, to)) =>
                {
                    passage = Some(actions::apply_transit(
                        rules, game, actor, &attempt, plan, events,
                    ));
                    (true, false)
                }
                Err(_) if was_cached => continue,
                blocked => {
                    let attempted = blocked.err().unwrap_or(to);
                    let attempt = MovementAttempt::new(id, from, attempted);
                    actions::apply_move(
                        rules,
                        game,
                        actor,
                        &attempt,
                        movement::stopped_step(game, id),
                        events,
                    );
                    (false, hidden_village)
                }
            }
        };
        let arrived = moved
            && game
                .units
                .get(id)
                .is_some_and(|unit| unit.owner == actor && unit.plot == to);
        let reached_destination =
            matches!(order, StandingOrder::MoveTo { destination, .. } if to == destination);
        if arrived {
            if reached_destination {
                events.push(format!("Unit {} reached its Move To destination", id.0));
            } else {
                game.units.get_mut(id).unwrap().standing_order = order;
            }
        }
        publication.publish(rules, game, events, passage.as_ref(), changes);
        if hidden_village {
            events.push(format!(
                "Unit {} discovered a Tribal Village at plot {}",
                id.0, to.0
            ));
        }
        if !arrived || reached_destination {
            return;
        }
        if game
            .units
            .get(id)
            .is_none_or(|unit| unit.standing_order != order)
        {
            return;
        }
        if stock_move {
            if next.first_hidden.is_some_and(|index| index < end) {
                next.first_hidden = None;
            }
            next.offset = end;
            retained = Some(next);
        }
        if exploring
            && let Some(passage) = &passage
            && passage.sights(rules, game, id).any(|sight| {
                game.units.iter().any(|(target, enemy)| {
                    crate::query::at_war(game, actor, enemy.owner) && sight.spots(target)
                })
            })
        {
            stop(
                game,
                id,
                "a hostile unit was in sight along the route",
                events,
            );
            return;
        }
        if let Some(before) = villages_before {
            let mut spotted = villages_in_sight(rules, game, actor, id);
            if let Some(passage) = &passage {
                for sight in passage.sights(rules, game, id) {
                    spotted.extend(
                        game.systems
                            .npc
                            .villages
                            .iter()
                            .copied()
                            .filter(|&village| sight.sees_plot(village)),
                    );
                }
            }
            if let Some(village) = spotted.difference(&before).next() {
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
}

fn prepare_melee<'r>(
    rules: &'r Ruleset,
    facts: Facts<'_>,
    published: bool,
    attacker: UnitId,
    plot: PlotId,
) -> Option<(Command, PreparedAction<'r, Command>)> {
    let game = facts.game;
    let mover = facts.owned_unit(attacker)?;
    if mover.hp <= 0 || !crate::tactics::military_kind(rules, &mover.kind) {
        return None;
    }
    if facts.escort(attacker).ok()?.is_some()
        && crate::tactics::active_escort(rules, game, attacker).is_none()
    {
        return None;
    }
    let mut occupants = Vec::new();
    facts.units_at_with_publication(rules, plot, published, |other| {
        occupants.push(other);
        false
    });
    let command = Command::Attack {
        attacker,
        target: facts.move_to_target(rules, mover, plot, &occupants)?,
        mode: AttackMode::Melee,
    };
    let plan = actions::prepare(rules, game, facts.actor(), command.clone(), None).ok()?;
    Some((command, plan))
}

fn report_control_stop(id: UnitId, events: &mut Vec<String>) {
    events.push(format!(
        "Unit {}'s Move To is stopped by Zone of Control until its next turn",
        id.0
    ));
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
