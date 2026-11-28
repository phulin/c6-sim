//! Execute the ordinary land attack plan for a City-State City Assault.

use super::{
    city_state_assault::{AssaultSite, AssaultTeam},
    city_state_assault_attack_assignment::AttackAssignment,
};
use crate::{
    MovementPoints,
    content::STOCK_RULESET_ID,
    engine::{AttackTarget, Command},
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Phase, PlayerKind, Unit},
    query::{self, movement::observed::Facts},
    rules::{AttackMode, Domain, FormationClass, Ruleset, UnitDef},
    unit_orders::{hold_placement::shares_formation_type, stock_operation_reachable_arrivals},
};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttackOrderBlocker {
    InvalidOrigin(UnitId, PlotId),
    MissingStockUnitId(UnitId),
    CyclicStagingOrder(AssaultTeam),
    RequiresCheckedSwap { mover: UnitId, occupant: UnitId },
    MissingMeleeReachability(UnitId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeleeReachability {
    WithinOneTurn,
    NotWithinOneTurn,
}

pub(crate) fn cache_melee_reachability(
    rules: &Ruleset,
    facts: Facts<'_>,
    id: UnitId,
    target: PlotId,
) -> Option<MeleeReachability> {
    let (unit, definition) = live_unit(rules, facts.game, facts.actor(), id)?;
    // Nihang melee strength can change with the owner's military buildings.
    if definition.ranged <= 0
        || !(raw_melee_exceeds_ranged(rules, facts.game, id, unit, definition)
            || unit.kind == "nihang")
    {
        return None;
    }
    let mut arrivals = stock_operation_reachable_arrivals(rules, facts, id).peekable();
    // An available cache always includes the starting plot. The native check
    // allows the city arrival to consume all projected movement.
    arrivals.peek()?;
    Some(
        if arrivals.any(|arrival| arrival.plot == target && arrival.turn <= 1) {
            MeleeReachability::WithinOneTurn
        } else {
            MeleeReachability::NotWithinOneTurn
        },
    )
}

fn raw_melee_exceeds_ranged(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: &UnitDef,
) -> bool {
    let raw = crate::tactics::stock_raw_combat_strengths(rules, game, id, unit, definition);
    raw.melee > raw.ranged
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttackOrder {
    Stage {
        unit: UnitId,
        destination: PlotId,
    },
    Strike {
        unit: UnitId,
        target: PlotId,
        mode: AttackMode,
    },
    FinalMoveTo {
        unit: UnitId,
        target: PlotId,
    },
}

impl AttackOrder {
    pub(crate) fn command(self) -> Command {
        match self {
            Self::Stage { unit, destination } => Command::MoveTo { unit, destination },
            Self::Strike { unit, target, mode } => Command::Attack {
                mode,
                attacker: unit,
                target: AttackTarget::Plot(target),
            },
            Self::FinalMoveTo { unit, target } => Command::MoveTo {
                unit,
                destination: target,
            },
        }
    }
}

/// The checked executor must disable attacks on Stage and allow them on FinalMoveTo.
/// The assignment planner returns contiguous teams in initialized team order.
pub(crate) fn execute(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    enemy: PlayerId,
    assignments: &[AttackAssignment],
    melee_reachability: impl Fn(UnitId, PlotId) -> Option<MeleeReachability>,
    mut execute_order: impl FnMut(&mut Game, AttackOrder) -> bool,
) -> Vec<AttackOrderBlocker> {
    let mut blockers = Vec::new();
    if rules.id != STOCK_RULESET_ID
        || game.ruleset_id != STOCK_RULESET_ID
        || game.active_player != owner
        || game.phase != Phase::Decisions
        || !game
            .players
            .get(owner)
            .is_some_and(|player| player.alive && player.kind == PlayerKind::CityState)
    {
        return blockers;
    }
    for team in assignments.chunk_by(|left, right| left.team == right.team) {
        let target = team[0].target;
        if !live_target(rules, game, owner, enemy, target) {
            continue;
        }
        let positions = team
            .iter()
            .filter(|assignment| assignment.target == target)
            .filter_map(|assignment| {
                let id = assignment.unit;
                let (unit, _) = live_unit(rules, game, owner, id)?;
                let staging = assignment.origin.plot;
                let Some(distance) = game
                    .board
                    .distance(unit.plot, staging)
                    .filter(|_| staging != target.plot)
                else {
                    blockers.push(AttackOrderBlocker::InvalidOrigin(id, staging));
                    return None;
                };
                Some(Position {
                    assignment,
                    start: unit.plot,
                    distance,
                    damage: (100 - unit.hp).max(0),
                    stock_id: game.units.stock_owner_unit_id(id).map(|word| word.raw()),
                })
            })
            .collect::<Vec<_>>();
        let order = match ordered_positions(team[0].team, &positions) {
            Ok(order) => order,
            Err(blocker) => {
                blockers.push(blocker);
                continue;
            }
        };
        for &index in &order {
            let assignment = positions[index].assignment;
            let id = assignment.unit;
            let destination = assignment.origin.plot;
            if !live_target(rules, game, owner, enemy, target) {
                break;
            }
            let Some((unit, definition)) = live_unit(rules, game, owner, id) else {
                continue;
            };
            if unit.plot == destination || query::remaining_movement(rules, game, id).is_empty() {
                continue;
            }
            if let Some(occupant) = swap_occupant(rules, game, owner, definition, destination) {
                blockers.push(AttackOrderBlocker::RequiresCheckedSwap {
                    mover: id,
                    occupant,
                });
                continue;
            }
            execute_order(
                game,
                AttackOrder::Stage {
                    unit: id,
                    destination,
                },
            );
        }
        for mode in [AttackMode::Bombard, AttackMode::Ranged] {
            for &index in &order {
                if !live_target(rules, game, owner, enemy, target) {
                    break;
                }
                let id = positions[index].assignment.unit;
                let Some((unit, definition)) = live_unit(rules, game, owner, id) else {
                    continue;
                };
                let strength = match mode {
                    AttackMode::Bombard => definition.bombard,
                    AttackMode::Ranged => definition.ranged,
                    AttackMode::Melee => unreachable!(),
                };
                if strength <= 0 || query::remaining_movement(rules, game, id).is_empty() {
                    continue;
                }
                if mode == AttackMode::Ranged
                    && raw_melee_exceeds_ranged(rules, game, id, unit, definition)
                {
                    match melee_reachability(id, target.plot) {
                        Some(MeleeReachability::WithinOneTurn) => continue,
                        Some(MeleeReachability::NotWithinOneTurn) => {}
                        None => {
                            blockers.push(AttackOrderBlocker::MissingMeleeReachability(id));
                            continue;
                        }
                    }
                }
                execute_order(
                    game,
                    AttackOrder::Strike {
                        unit: id,
                        target: target.plot,
                        mode,
                    },
                );
                finish_moves(game, owner, id);
            }
        }
        for &index in &order {
            if !live_target(rules, game, owner, enemy, target) {
                break;
            }
            let id = positions[index].assignment.unit;
            if controlled_unit(game, owner, id).is_some() {
                execute_order(
                    game,
                    AttackOrder::FinalMoveTo {
                        unit: id,
                        target: target.plot,
                    },
                );
                finish_moves(game, owner, id);
            }
        }
    }
    blockers
}

fn finish_moves(game: &mut Game, owner: PlayerId, id: UnitId) {
    if controlled_unit(game, owner, id).is_some_and(|unit| !unit.movement.is_empty()) {
        let members = crate::tactics::movement_participants(game, id).collect::<Vec<_>>();
        for member in members {
            if let Some(unit) = game
                .units
                .get_mut(member)
                .filter(|unit| unit.owner == owner)
            {
                unit.movement = MovementPoints::ZERO;
            }
        }
    }
}

fn live_target(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    enemy: PlayerId,
    target: AssaultSite,
) -> bool {
    game.active_player == owner
        && game.phase == Phase::Decisions
        && owner != enemy
        && target.is_owned_city(game, enemy)
        && query::at_war(game, owner, enemy)
        && crate::fortifications::capacity(rules, game, target.city) == 0
}

fn live_unit<'a, 'r>(
    rules: &'r Ruleset,
    game: &'a Game,
    owner: PlayerId,
    id: UnitId,
) -> Option<(&'a Unit, &'r UnitDef)> {
    let unit = controlled_unit(game, owner, id)?;
    let definition = rules.units.get_kind(&unit.kind)?;
    (!unit.embarked
        && definition.domain == Domain::Land
        && definition.formation_class() == FormationClass::LandCombat)
        .then_some((unit, definition))
}

fn controlled_unit(game: &Game, owner: PlayerId, id: UnitId) -> Option<&Unit> {
    game.units
        .get(id)
        .filter(|unit| unit.owner == owner && unit.hp > 0)
}

fn swap_occupant(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    definition: &UnitDef,
    destination: PlotId,
) -> Option<UnitId> {
    game.units
        .ids_at_plot_in_entry_order(destination)
        .into_iter()
        .find(|&id| {
            let Some(other) = controlled_unit(game, owner, id) else {
                return false;
            };
            rules.units.get_kind(&other.kind).is_some_and(|def| {
                shares_formation_type(definition, def.domain, def.formation_class())
            })
        })
}

struct Position<'a> {
    assignment: &'a AttackAssignment,
    start: PlotId,
    distance: u32,
    damage: i32,
    stock_id: Option<u32>,
}

impl Position<'_> {
    fn vacates_staging_for(&self, other: &Self) -> bool {
        self.distance != 0 && self.start == other.assignment.origin.plot
    }

    fn compare(&self, other: &Self) -> Result<Ordering, AttackOrderBlocker> {
        match (
            self.vacates_staging_for(other),
            other.vacates_staging_for(self),
        ) {
            (true, false) => return Ok(Ordering::Less),
            (false, true) => return Ok(Ordering::Greater),
            (true, true) => {
                return Err(AttackOrderBlocker::CyclicStagingOrder(self.assignment.team));
            }
            (false, false) => {}
        }
        let order = (self.distance, self.damage).cmp(&(other.distance, other.damage));
        if order != Ordering::Equal {
            return Ok(order);
        }
        let stock_id = |position: &Self| {
            position
                .stock_id
                .ok_or(AttackOrderBlocker::MissingStockUnitId(
                    position.assignment.unit,
                ))
        };
        Ok(stock_id(self)?.cmp(&stock_id(other)?))
    }
}

fn ordered_positions(
    team: AssaultTeam,
    positions: &[Position<'_>],
) -> Result<Vec<usize>, AttackOrderBlocker> {
    let mut successors = vec![Vec::new(); positions.len()];
    let mut predecessors = vec![0; positions.len()];
    for (left, position) in positions.iter().enumerate() {
        for (right, other) in positions.iter().enumerate().skip(left + 1) {
            let (first, second) = match position.compare(other)? {
                Ordering::Less | Ordering::Equal => (left, right),
                Ordering::Greater => (right, left),
            };
            successors[first].push(second);
            predecessors[second] += 1;
        }
    }
    let mut ordered = Vec::with_capacity(positions.len());
    // The pairwise stock priority can be cyclic. Sorting with a comparator
    // that violates transitivity would leave those plans dependent on the sort.
    while ordered.len() < positions.len() {
        let next = predecessors
            .iter()
            .position(|&count| count == 0)
            .ok_or(AttackOrderBlocker::CyclicStagingOrder(team))?;
        ordered.push(next);
        predecessors[next] = usize::MAX;
        for &successor in &successors[next] {
            predecessors[successor] -= 1;
        }
    }
    Ok(ordered)
}

#[cfg(test)]
mod tests;
