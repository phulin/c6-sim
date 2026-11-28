//! Movement automation settles each step at the ordinary decision checkpoint.
pub(in crate::engine) mod stock_swap;

use super::{
    actions::{self, MovementAttempt, PreparedAction},
    events::PublicationState,
};
use crate::{
    content::STOCK_RULESET_ID,
    engine::{AttackMode, AttackTarget, Command, ObligationPriority},
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Phase, StandingOrder},
    player_view::PlayerView,
    query::movement::{self, Affordability, StepPlan, StockRouteStep, observed::Facts},
    rules::{Domain, Ruleset},
    unit_orders::{
        PlannedRoute, exploration_stop_reason, has_route_domain, hold_placement,
        plan_exploration_route, plan_move_to_route,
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
    let assault_members =
        crate::npc::city_state_assault_behavior::controlled_land_members(rules, game, actor);
    let mut units: Vec<_> = game
        .players
        .get(actor)
        .into_iter()
        .flat_map(|player| player.units.iter().copied())
        .filter(|&id| {
            game.units
                .get(id)
                .is_some_and(|u| u.standing_order.automates_movement())
                && !game.systems.npc.city_state_defenses.contains_member(id)
                && !assault_members.contains(&id)
        })
        .collect();
    units.sort_unstable();
    for unit in units {
        advance(rules, game, unit, events, publication);
    }
}

pub(super) fn execute_city_defense_order(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    command: Command,
    events: &mut Vec<String>,
    publication: &mut PublicationState,
) -> bool {
    // The nearby attack node handles combat for City Defense.
    execute_operation_order(rules, game, actor, command, false, events, publication)
}

pub(super) fn execute_operation_order(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    command: Command,
    allow_route_attack: bool,
    events: &mut Vec<String>,
    publication: &mut PublicationState,
) -> bool {
    if blocked(rules, game) {
        return false;
    }
    if let Command::SwapUnits { unit, to } = command {
        return stock_swap::execute_npc_request(
            rules,
            game,
            actor,
            (unit, to),
            events,
            publication,
        );
    }
    let changes = publication.command(rules, game, actor, &command);
    let route = match command {
        Command::MoveTo { unit, destination } => Some((unit, destination)),
        _ => None,
    };
    let Ok(action) = actions::prepare(rules, game, actor, command, None) else {
        return false;
    };
    publication.start(game, &changes);
    events.extend(actions::apply(rules, game, actor, action, None).events);
    if let Some((unit, destination)) = route {
        game.units.get_mut(unit).unwrap().standing_order = StandingOrder::MoveTo {
            destination,
            allow_attack: allow_route_attack,
        };
        advance(rules, game, unit, events, publication);
    }
    publication.publish(rules, game, events, None, changes);
    true
}

pub(super) fn advance(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    events: &mut Vec<String>,
    publication: &mut PublicationState,
) {
    let actor = game.active_player;
    if rules.id == STOCK_RULESET_ID
        && let Some(unit) = game.units.get(id).filter(|unit| unit.owner == actor)
        && matches!(unit.standing_order, StandingOrder::MoveTo { .. })
    {
        advance_stock_move(rules, game, id, events, publication);
        return;
    }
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
        let movement_stopped = movement::ordinary_move_stopped(rules, game, id);
        if movement_stopped {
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
        let next = match order {
            StandingOrder::MoveTo { destination, .. } => {
                plan_move_to_route(rules, facts, published, id, destination, false)
            }
            StandingOrder::AutomateExploration => {
                plan_exploration_route(rules, facts, published, id)
            }
            _ => unreachable!(),
        };
        let Some(next) = next else {
            stop(game, id, "no reachable frontier was found", events);
            return;
        };
        if !next.first_ready() {
            return;
        }
        let segment = next.first_segment();
        let to = *segment.last().expect("route has a step");
        let destination = match order {
            StandingOrder::MoveTo { destination, .. } => destination,
            _ => to,
        };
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
            if movement::fact_affordability(rules, facts, published, id, to)
                == Affordability::Unaffordable
            {
                // The route is still usable when the formation's budget refreshes.
                return;
            }
            // The destination is fixed by the observation. Any undisclosed
            // obstruction now settles as an attempted step.
            let Ok(mut plan) = movement::prepare_placement(rules, game, id, to, destination) else {
                stop(game, id, "the plotted step is obstructed", events);
                return;
            };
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
    let command = Command::Attack {
        attacker,
        target: AttackTarget::Plot(plot),
        mode: AttackMode::Melee,
    };
    let plan = actions::prepare(rules, game, facts.actor(), command.clone(), None).ok()?;
    Some((command, plan))
}

fn advance_stock_move(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    events: &mut Vec<String>,
    publication: &mut PublicationState,
) {
    let actor = game.active_player;
    let mut retained: Option<RetainedRoute> = None;
    // Each processing pass starts with the unit's actual position, even after an occupied pause.
    let mut return_plot = game.units.get(id).map(|unit| unit.plot);
    for _ in 0..MAX_SEGMENTS_PER_ACTIVATION {
        let Some(unit) = game.units.get(id).filter(|unit| unit.owner == actor) else {
            return;
        };
        let order @ StandingOrder::MoveTo {
            destination,
            allow_attack,
        } = unit.standing_order
        else {
            return;
        };
        if blocked(rules, game) {
            return;
        }
        if crate::query::remaining_movement(rules, game, id).is_empty() {
            return;
        }
        let from = unit.plot;
        let overstacked = hold_placement::overstacked(rules, game, id);
        if !overstacked {
            return_plot = Some(from);
        }
        let can_attack = allow_attack && !overstacked;
        let controlled = movement::ordinary_move_stopped(rules, game, id);
        if controlled && !(can_attack && game.board.distance(from, destination) == Some(1)) {
            report_control_stop(id, events);
            return;
        }
        if !has_route_domain(rules, unit) || crate::trade::is_active_trader(game, id) {
            stop(game, id, "the unit cannot move on this order", events);
            return;
        }
        let Ok(view) = PlayerView::new(rules, game) else {
            stop(game, id, "movement facts are unavailable", events);
            return;
        };
        let view = view.with_published_sightings(publication.has_published_sightings());
        let facts = view.movement_facts();
        let published = view.has_published_sightings();
        let mut intermediary = None;
        let cached = retained.take().filter(|cached| {
            let Some((to, turn)) = cached.route.stock_edge(cached.offset) else {
                return false;
            };
            if cached.destination_was_hidden && facts.visible(destination) {
                return false;
            }
            let first_hidden = cached.first_hidden == Some(cached.offset);
            if turn > 1 && !(first_hidden && facts.visible(to)) {
                return true;
            }
            if first_hidden || cached.destination_was_hidden && to == destination {
                intermediary = cached.route.first_turn_end().filter(|&plot| plot != from);
                return false;
            }
            true
        });
        let was_cached = cached.is_some();
        let next = cached.or_else(|| {
            let route = intermediary
                .filter(|&plot| plot != destination)
                .and_then(|plot| plan_move_to_route(rules, facts, published, id, plot, false))
                .or_else(|| {
                    plan_move_to_route(rules, facts, published, id, destination, can_attack)
                })?;
            let first_hidden = route.first_hidden(|plot| facts.visible(plot));
            Some(RetainedRoute {
                route,
                offset: 0,
                first_hidden,
                destination_was_hidden: !facts.visible(destination),
            })
        });
        let Some(mut next) = next else {
            if controlled {
                report_control_stop(id, events);
            } else {
                finish_stock_failure(rules, game, id, return_plot, events, publication);
            }
            return;
        };
        // Preview admission can wait at a legal stop. Once on the waypoint,
        // process the next cached edge independently and keep any live pause there.
        if next.offset == 0 && !next.route.first_ready()
            || !overstacked && !next.route.stock_segment_ready(next.offset)
        {
            return;
        }
        let (to, turn) = next
            .route
            .stock_edge(next.offset)
            .expect("route contains a step");
        if turn > 1 {
            return;
        }
        if can_attack
            && to == destination
            && facts.visible(to)
            && game.board.distance(from, to) == Some(1)
            && let Some((command, action)) = prepare_melee(rules, facts, id, to)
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
        let attempt = MovementAttempt::new(id, from, to);
        let prepared =
            movement::prepare_stock_route_step(rules, game, id, to, destination, can_attack);
        if controlled && !matches!(prepared, StockRouteStep::Obstructed { undisclosed: false }) {
            report_control_stop(id, events);
            return;
        }
        let plan = match prepared {
            StockRouteStep::Enter(plan) => plan,
            StockRouteStep::Pause => return,
            StockRouteStep::Obstructed { undisclosed } => {
                if !undisclosed && was_cached {
                    continue;
                }
                if undisclosed {
                    let changes = publication.movement(game, actor, id, &[to]);
                    actions::apply_move(
                        rules,
                        game,
                        actor,
                        &attempt,
                        movement::stopped_step(game, id),
                        events,
                    );
                    publication.publish(rules, game, events, None, changes);
                }
                finish_stock_failure(rules, game, id, return_plot, events, publication);
                return;
            }
        };
        let changes = publication.movement(game, actor, id, &[to]);
        actions::apply_move(rules, game, actor, &attempt, plan, events);
        let arrived = game
            .units
            .get(id)
            .is_some_and(|unit| unit.owner == actor && unit.plot == to);
        if arrived {
            if to == destination {
                events.push(format!("Unit {} reached its Move To destination", id.0));
            } else {
                game.units.get_mut(id).unwrap().standing_order = order;
            }
        }
        publication.publish(rules, game, events, None, changes);
        if !arrived || to == destination {
            return;
        }
        if next.first_hidden == Some(next.offset) {
            next.first_hidden = None;
        }
        next.offset += 1;
        retained = Some(next);
    }
}

fn finish_stock_failure(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    return_plot: Option<PlotId>,
    events: &mut Vec<String>,
    publication: &mut PublicationState,
) {
    let Some(unit) = game.units.get(id) else {
        return;
    };
    let from = unit.plot;
    let actor = unit.owner;
    if unit.standing_order.automates_movement() {
        stop(game, id, "the plotted step is obstructed", events);
    }
    if let Some(to) = return_plot.filter(|&plot| plot != from)
        && hold_placement::overstacked(rules, game, id)
        && let Some(steps) = movement::prepare_stock_route_return(rules, game, id, to)
    {
        let changes = publication.route_return(game, actor, id, from, to);
        for step in steps {
            crate::tactics::place_moving_unit(game, step.id, to, step.remaining, step.embarked);
        }
        events.push(format!("Unit {} returned to plot {}", id.0, to.0));
        publication.publish(rules, game, events, None, changes);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{PlayerKind, Unit},
        setup::{GameConfig, new_game},
    };

    #[test]
    fn checked_operation_orders_set_attack_intent_even_when_movement_is_exhausted() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game
            .players
            .iter()
            .find_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
            .unwrap();
        game.active_player = actor;
        let (start, destination) = game
            .board
            .ids()
            .find_map(|plot| {
                if !crate::query::is_passable_land(game.board.get(plot)?) {
                    return None;
                }
                let next = game.board.neighbors(plot).into_iter().find(|&neighbor| {
                    game.board
                        .get(neighbor)
                        .is_some_and(crate::query::is_passable_land)
                })?;
                Some((plot, next))
            })
            .unwrap();
        let tile = game.board.get(destination).unwrap().clone();
        game.players
            .get_mut(actor)
            .unwrap()
            .known_plots
            .insert(destination, tile);
        let unit = crate::lifecycle::insert_unit(
            &mut game,
            Unit {
                owner: actor,
                kind: "warrior".into(),
                hp: 100,
                plot: start,
                movement: crate::MovementPoints::ZERO,
                ..Unit::default()
            },
        );
        let mut events = Vec::new();
        let mut publication = PublicationState::default();
        for allow_attack in [false, true] {
            assert!(execute_operation_order(
                &rules,
                &mut game,
                actor,
                Command::MoveTo { unit, destination },
                allow_attack,
                &mut events,
                &mut publication,
            ));
            assert_eq!(game.units.get(unit).unwrap().plot, start);
            assert_eq!(
                game.units.get(unit).unwrap().standing_order,
                StandingOrder::MoveTo {
                    destination,
                    allow_attack
                }
            );
        }
    }
}
