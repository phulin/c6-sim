//! Prepare movement through occupied tiles.
use super::super::attack_ended_movement;
use super::{
    Entry, Facts, Landing, MemberStep, RouteEdge, StepCost, StepPlan, ZoneOfControlTarget,
    control_member, cost_profile, fact_step_cost, fact_transition_cap, fact_zone_of_control,
    formation_affordability, formation_ignores_zone_of_control, member_affordability,
    member_can_attack, member_cost_for, movement_start, stock_control_domain,
    stock_route_controlled, stock_truth_zone_of_control, truth_transition_cap,
};
use crate::{
    MovementPoints,
    content::STOCK_RULESET_ID,
    geography,
    ids::{PlotId, UnitId},
    model::{Game, PlayerKind, Unit},
    rules::{Domain, Ruleset},
    tactics,
};

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct MemberBudget {
    remaining: MovementPoints,
    allowance: Option<MovementPoints>,
    ignores_hills: bool,
    attack_ended_movement: bool,
}

impl MemberBudget {
    fn effective(self) -> MovementPoints {
        if self.attack_ended_movement {
            MovementPoints::ZERO
        } else {
            self.remaining
        }
    }

    fn after(
        mut self,
        cost: StepCost,
        delta: i32,
        stock_has_moved: Option<bool>,
        cap: Option<MovementPoints>,
    ) -> Option<Self> {
        if self.remaining.is_empty() || stock_has_moved.is_some() && self.attack_ended_movement {
            return None;
        }
        let budget = self.remaining.with_whole_bonus(delta);
        self.allowance = self.allowance.map(|full| full.with_whole_bonus(delta));
        let affordability = match stock_has_moved {
            Some(has_moved) => formation_affordability(Some(cost), budget, has_moved),
            None => member_affordability(Some(cost), budget, self.allowance),
        };
        if affordability != super::Affordability::Affordable {
            return None;
        }
        self.remaining = cost.remaining_after_cap(budget, cap);
        Some(self)
    }

    fn charge(self, cost: StepCost, delta: i32, cap: Option<MovementPoints>) -> Self {
        let remaining = self.remaining.with_whole_bonus(delta);
        Self {
            remaining: cost.remaining_after_cap(remaining, cap),
            allowance: self.allowance.map(|full| full.with_whole_bonus(delta)),
            ..self
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TransitBudget {
    members: [MemberBudget; 3],
    formation_has_moved: bool,
}

fn stock_group<'a>(
    rules: &Ruleset,
    game: &'a Game,
    id: UnitId,
) -> Option<tactics::EscortGroup<'a>> {
    if rules.id == STOCK_RULESET_ID {
        tactics::active_escort(rules, game, id)
    } else {
        None
    }
}

fn has_moved(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    rules.id == STOCK_RULESET_ID
        && stock_group(rules, game, id).map_or_else(
            || tactics::escort_movement_marked(game, id),
            |group| group.has_moved(rules, game),
        )
}

impl TransitBudget {
    fn can_continue(
        self,
        rules: &Ruleset,
        game: &Game,
        group: Option<tactics::EscortGroup<'_>>,
        index: impl Fn(UnitId) -> usize,
        len: usize,
    ) -> bool {
        if let Some(group) = group {
            !group
                .movement_allowance(rules, game, |id| self.members[index(id)].effective())
                .is_empty()
        } else {
            self.members[..len].iter().all(|budget| {
                !budget.remaining.is_empty()
                    && (rules.id != STOCK_RULESET_ID || !budget.attack_ended_movement)
            })
        }
    }

    fn charge(
        &mut self,
        rules: &Ruleset,
        game: &Game,
        group: Option<tactics::EscortGroup<'_>>,
        index: impl Fn(UnitId) -> usize,
        len: usize,
        (cost, can_attack): (StepCost, bool),
        delta: i32,
        cap: impl Fn(usize) -> Option<MovementPoints>,
    ) -> Option<()> {
        let budgets = &mut self.members[..len];
        let stock = rules.id == STOCK_RULESET_ID;
        if let Some(group) = group {
            let remaining =
                group.movement_allowance(rules, game, |id| budgets[index(id)].effective());
            let adjusted = group.movement_allowance(rules, game, |id| {
                let budget = budgets[index(id)];
                if budget.attack_ended_movement {
                    MovementPoints::ZERO
                } else {
                    budget.remaining.with_whole_bonus(delta)
                }
            });
            let cost = cost.stock_settlement(adjusted, can_attack);
            if remaining.is_empty()
                || formation_affordability(Some(cost), adjusted, self.formation_has_moved)
                    != super::Affordability::Affordable
            {
                return None;
            }
            for (index, budget) in budgets.iter_mut().enumerate() {
                *budget = budget.charge(cost, delta, cap(index));
            }
        } else {
            for (index, budget) in budgets.iter_mut().enumerate() {
                let (cost, has_moved) = if stock {
                    (
                        cost.stock_settlement(budget.remaining.with_whole_bonus(delta), can_attack),
                        Some(
                            self.formation_has_moved
                                || budget.allowance.is_some_and(|full| budget.remaining < full),
                        ),
                    )
                } else {
                    (cost, None)
                };
                *budget = budget.after(cost, delta, has_moved, cap(index))?;
            }
        }
        self.formation_has_moved |= stock;
        Some(())
    }
}

pub(crate) fn route_transit_budget(
    rules: &Ruleset,
    facts: Facts<'_>,
    members: &[(UnitId, Unit)],
    origin: PlotId,
    refreshed: bool,
) -> Option<TransitBudget> {
    let mut budget = TransitBudget {
        formation_has_moved: !refreshed && has_moved(rules, facts.game, members.first()?.0),
        ..Default::default()
    };
    for (slot, (id, unit)) in budget.members.iter_mut().zip(members) {
        let stats = if rules.id == STOCK_RULESET_ID && members.len() > 1 {
            Some(crate::readiness::stored_allowance(rules, facts.game, *id))
        } else {
            facts.full_movement(rules, *id)
        };
        let current_full = unit.movement_start.or(stats);
        let profile = facts.profile(rules, *id)?;
        let mut allowance = current_full;
        if refreshed {
            let delta =
                facts.movement_delta(unit.owner, facts.tile(origin)?, facts.tile(unit.plot)?)?;
            allowance = current_full
                .max(stats)
                .map(|full| full.with_whole_bonus(delta));
        }
        *slot = MemberBudget {
            remaining: if refreshed { allowance? } else { unit.movement },
            allowance,
            ignores_hills: profile.ignores_hills,
            attack_ended_movement: !refreshed
                && attack_ended_movement(rules, facts.game, *id, unit),
        };
    }
    Some(budget)
}

pub(crate) fn route_transit_edge(
    rules: &Ruleset,
    facts: Facts<'_>,
    published: bool,
    members: &[(UnitId, Unit)],
    RouteEdge {
        to,
        adjacent,
        tunnel,
    }: RouteEdge,
    (embarked, passing_through, destination_plot): (u8, bool, Option<PlotId>),
    mut budgets: TransitBudget,
) -> Option<(TransitBudget, MovementPoints)> {
    let geometry = facts.geometry()?;
    let destination = facts.tile(to)?;
    let (_, lead) = members.first()?;
    let from = facts.tile(lead.plot)?;
    let delta = facts.movement_delta(lead.owner, from, destination)?;
    let mut adjacent_tiles = [PlotId(0); 6];
    let adjacent_tiles = geometry.neighbors_into(to, &mut adjacent_tiles);
    let wonders = || adjacent_tiles.iter().filter_map(|&tile| facts.wonder(tile));
    let stock = rules.id == STOCK_RULESET_ID;
    let quote_control = passing_through && !stock;
    let mut costs = members.iter().enumerate().map(|(index, (id, unit))| {
        let mut profile = facts.profile(rules, *id)?;
        profile.ignores_hills = budgets.members[index].ignores_hills;
        let mut cost = fact_step_cost(rules, facts, (*id, unit, profile), to, adjacent, || tunnel)?;
        if quote_control && profile.affected_by_zone_of_control {
            let in_water = super::super::is_water(destination)
                && (!profile.land_transition
                    || facts
                        .bridge_step(rules, unit.plot, to)
                        .land_arrives_embarked(unit.embarked, true));
            let definition = rules.units.get_kind(&unit.kind)?;
            cost.stop =
                ZoneOfControlTarget::target(definition, unit, in_water).is_some_and(|target| {
                    fact_zone_of_control(rules, facts, geometry, to, target, published)
                });
        }
        Some(cost)
    });
    let mut cost = costs.next()??;
    for peer in costs {
        cost = cost.combine(peer?);
    }
    let mut cost = cost.with_tunnel()?;
    if stock {
        if passing_through
            && stock_route_controlled(rules, facts, published, members, (to, None), Some(embarked))
        {
            return None;
        }
        cost.stop = stock_route_controlled(
            rules,
            facts,
            published,
            members,
            (to, destination_plot),
            None,
        );
    }
    let can_attack = members
        .iter()
        .any(|(_, unit)| member_can_attack(rules, unit));
    let group = stock_group(rules, facts.game, members[0].0);
    budgets.charge(
        rules,
        facts.game,
        group,
        |id| members.iter().position(|(peer, _)| *peer == id).unwrap(),
        members.len(),
        (cost, can_attack),
        delta,
        |index| {
            // Keep the existing formation projection. Independent Move To previews
            // project the edge price without settling the destination cap here.
            group?;
            let (id, unit) = &members[index];
            fact_transition_cap(rules, facts, *id, unit, to, embarked & (1 << index) != 0)
        },
    )?;
    if passing_through {
        for (index, ((_, unit), budget)) in members.iter().zip(&mut budgets.members).enumerate() {
            if route_forced_stop(rules, facts, unit, to, embarked & (1 << index) != 0) {
                return None;
            }
            budget.ignores_hills |= geography::entry_hill_discount(
                rules
                    .units
                    .get_kind(&unit.kind)
                    .expect("transit unit definition"),
                wonders(),
            );
        }
        if !budgets.can_continue(
            rules,
            facts.game,
            group,
            |id| members.iter().position(|(peer, _)| *peer == id).unwrap(),
            members.len(),
        ) {
            return None;
        }
    }
    Some((budgets, cost.price))
}

fn route_forced_stop(
    rules: &Ruleset,
    facts: Facts<'_>,
    unit: &Unit,
    to: PlotId,
    embarked: bool,
) -> bool {
    facts.wonder(to).is_some_and(geography::entry_displaces)
        || !embarked
            && rules
                .units
                .get_kind(&unit.kind)
                .expect("transit unit definition")
                .domain
                == Domain::Land
            && (facts.player_kind() == PlayerKind::Major && facts.visible_village(to)
                || facts.player_kind() != PlayerKind::Barbarian && facts.visible_outpost(to))
}

pub(crate) enum StockRouteStep {
    Enter(StepPlan),
    Pause,
    Obstructed { undisclosed: bool },
}

pub(crate) fn prepare_stock_route_step(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    destination: PlotId,
    allow_attack: bool,
) -> StockRouteStep {
    let visible_obstruction = StockRouteStep::Obstructed { undisclosed: false };
    let Some(lead) = game.units.get(id) else {
        return visible_obstruction;
    };
    let visible = game
        .players
        .get(lead.owner)
        .is_some_and(|p| p.visible.contains(&to));
    let group = tactics::active_escort(rules, game, id);
    if group.is_none() && tactics::is_escorted(game, id) {
        return visible_obstruction;
    }
    let members: Vec<_> = tactics::movement_participants(game, id).collect();
    let intermediate = to != destination;
    let attack_placement = allow_attack
        && !intermediate
        && members.iter().any(|&member| {
            game.units
                .get(member)
                .is_some_and(|unit| member_can_attack(rules, unit))
        });
    let mut landing = Landing::Open;
    let mut cost = None::<StepCost>;
    for &id in &members {
        let Some(unit) = game.units.get(id) else {
            return visible_obstruction;
        };
        let Some(profile) = cost_profile(rules, game, id) else {
            return visible_obstruction;
        };
        let Ok((price, entry)) = member_cost_for(
            rules,
            game,
            (id, unit, profile),
            to,
            super::EntryOptions {
                knowledge: super::EntryKnowledge::ClassifyHidden,
                formation_capture: true,
                attack_placement,
                excluded: &members,
            },
        ) else {
            return StockRouteStep::Obstructed {
                undisclosed: !visible,
            };
        };
        let Entry::Known(entry) = entry else {
            return StockRouteStep::Obstructed { undisclosed: true };
        };
        landing = landing.combine(entry);
        cost = Some(cost.map_or(price, |own| own.combine(price)));
    }
    if !(landing.can_stop() || intermediate && landing == Landing::PassThrough) {
        return visible_obstruction;
    }
    let Some(cost) = cost else {
        return visible_obstruction;
    };
    match super::settle_step_cost(rules, game, id, (to, destination), cost, group) {
        Ok(plan) => StockRouteStep::Enter(plan),
        Err(super::StepSettlementError::Unaffordable(_)) => StockRouteStep::Pause,
        Err(super::StepSettlementError::Obstructed(_)) => StockRouteStep::Obstructed {
            undisclosed: !visible,
        },
    }
}

pub(crate) fn prepare_stock_route_return(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
) -> Option<Vec<MemberStep>> {
    tactics::movement_participants(game, id)
        .map(|id| {
            let unit = game.units.get(id)?;
            let embarked = crate::bridges::embarked_after(rules, game, unit, to);
            let cap = truth_transition_cap(rules, game, id, unit, to, embarked);
            Some(MemberStep {
                id,
                remaining: unit.movement.min(cap.unwrap_or(unit.movement)),
                allowance: unit.movement_start,
                embarked,
            })
        })
        .collect()
}

pub(crate) struct TransitWaypoint {
    pub plot: PlotId,
    pub embarked: u8,
}

pub(crate) struct PreparedTransit {
    pub through: Vec<TransitWaypoint>,
    pub participants: Vec<UnitId>,
    pub final_step: StepPlan,
}

pub(crate) fn prepare_transit(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    path: &[PlotId],
    destination: PlotId,
) -> Result<PreparedTransit, PlotId> {
    debug_assert!(path.len() > 1);
    let first = path[0];
    if super::ordinary_move_stopped(rules, game, id)
        || rules.id == STOCK_RULESET_ID
            && crate::query::remaining_movement(rules, game, id).is_empty()
    {
        return Err(first);
    }
    let group =
        crate::tactics::escort_group_from(&game.systems.tactics.units, id).map_err(|_| first)?;
    if group.is_some() && crate::tactics::active_escort(rules, game, id).is_none() {
        return Err(first);
    }
    // Movement steps use the commanded unit first. Formation compatibility is
    // still evaluated using the formation's anchor, regardless of that order.
    let participants: Vec<_> = crate::tactics::movement_participants(game, id).collect();
    let mut members = participants
        .iter()
        .map(|&id| {
            let mut unit = game.units.get(id)?.clone();
            unit.movement_start = movement_start(rules, game, id, &unit);
            Some((id, unit, cost_profile(rules, game, id)?))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(first)?;
    let stock_group = group.filter(|_| rules.id == STOCK_RULESET_ID);
    let mut budgets = TransitBudget {
        formation_has_moved: has_moved(rules, game, id),
        ..Default::default()
    };
    for (budget, (id, unit, profile)) in budgets.members.iter_mut().zip(&members) {
        *budget = MemberBudget {
            remaining: unit.movement,
            allowance: unit.movement_start,
            ignores_hills: profile.ignores_hills,
            attack_ended_movement: attack_ended_movement(rules, game, *id, unit),
        };
    }
    let check_control =
        rules.id == STOCK_RULESET_ID && !formation_ignores_zone_of_control(rules, game, id);
    let control_index = participants
        .iter()
        .position(|&member| member == control_member(game, id))
        .ok_or(first)?;
    let mut through = Vec::with_capacity(path.len() - 1);
    for (index, &to) in path.iter().enumerate() {
        let passing_through = index + 1 < path.len();
        let mut landing = Landing::Open;
        let mut cost: Option<StepCost> = None;
        for (id, unit, profile) in &members {
            let (next_cost, entry) = member_cost_for(
                rules,
                game,
                (*id, unit, *profile),
                to,
                super::EntryOptions {
                    knowledge: super::EntryKnowledge::ClassifyHidden,
                    formation_capture: true,
                    excluded: &participants,
                    ..super::EntryOptions::default()
                },
            )
            .map_err(|_| to)?;
            let Entry::Known(entry) = entry else {
                return Err(to);
            };
            landing = landing.combine(entry);
            cost = Some(cost.map_or(next_cost, |cost| cost.combine(next_cost)));
        }
        if (passing_through && !matches!(landing, Landing::Open | Landing::PassThrough))
            || (!passing_through && !landing.can_stop())
        {
            return Err(to);
        }
        let lead = &members[0].1;
        let delta = crate::congress::emergency_movement_bonus(game, lead.owner, to)
            - crate::congress::emergency_movement_bonus(game, lead.owner, lead.plot);
        let index_of = |id| participants.iter().position(|&peer| peer == id).unwrap();
        let mut cost = cost.and_then(StepCost::with_tunnel).ok_or(to)?;
        if check_control {
            let mover = &members[control_index].1;
            let before = stock_control_domain(
                rules,
                members.iter().map(|(_, unit, _)| (unit, unit.embarked)),
            )
            .ok_or(to)?;
            let owner_sees =
                |source| crate::visibility::unit_visible(rules, game, mover.owner, source);
            cost.stop = stock_truth_zone_of_control(
                rules,
                game,
                (id, mover),
                (to, Some(destination)),
                before,
                owner_sees,
            );
            if passing_through {
                let embarked = members
                    .iter()
                    .enumerate()
                    .fold(0, |bits, (index, (_, unit, _))| {
                        bits | (u8::from(crate::bridges::embarked_after(rules, game, unit, to))
                            << index)
                    });
                let after = stock_control_domain(
                    rules,
                    members
                        .iter()
                        .enumerate()
                        .map(|(index, (_, unit, _))| (unit, embarked & (1 << index) != 0)),
                )
                .ok_or(to)?;
                let sight = crate::visibility::PassageSight {
                    actor: lead.owner,
                    participants: participants.clone(),
                    waypoints: vec![TransitWaypoint { plot: to, embarked }],
                };
                if stock_truth_zone_of_control(
                    rules,
                    game,
                    (id, mover),
                    (to, None),
                    after,
                    |source| {
                        owner_sees(source)
                            || participants.iter().any(|&id| {
                                sight
                                    .sights(rules, game, id)
                                    .any(|sight| sight.spots(source))
                            })
                    },
                ) {
                    return Err(to);
                }
            }
        }
        let can_attack = members
            .iter()
            .any(|(_, unit, _)| member_can_attack(rules, unit));
        budgets
            .charge(
                rules,
                game,
                stock_group,
                index_of,
                members.len(),
                (cost, can_attack),
                delta,
                |index| {
                    let (id, unit, _) = &members[index];
                    let embarked = crate::bridges::embarked_after(rules, game, unit, to);
                    truth_transition_cap(rules, game, *id, unit, to, embarked)
                },
            )
            .ok_or(to)?;
        if passing_through
            && !budgets.can_continue(rules, game, stock_group, index_of, members.len())
        {
            return Err(to);
        }
        for ((id, unit, profile), adjusted) in members.iter_mut().zip(budgets.members) {
            unit.movement = adjusted.remaining;
            unit.movement_start = adjusted.allowance;
            unit.embarked = crate::bridges::embarked_after(rules, game, unit, to);
            unit.plot = to;
            if passing_through {
                if forced_stop(rules, game, *id, unit, to) {
                    return Err(to);
                }
                if !profile.ignores_hills {
                    profile.ignores_hills = geography::truth_entry_hill_discount(
                        game,
                        rules
                            .units
                            .get_kind(&unit.kind)
                            .expect("transit unit definition"),
                        to,
                    );
                }
            }
        }
        if let Some(group) = group {
            let member = |id| {
                members
                    .iter()
                    .find(|(member, _, _)| *member == id)
                    .map(|(_, unit, _)| unit)
                    .unwrap()
            };
            let anchor = member(group.anchor);
            if !crate::tactics::compatible_escort_members(
                rules,
                anchor,
                anchor.embarked,
                group
                    .companions
                    .iter()
                    .copied()
                    .map(member)
                    .map(|peer| (peer, peer.embarked)),
            ) {
                return Err(to);
            }
        }
        if passing_through {
            let embarked = members
                .iter()
                .enumerate()
                .fold(0, |bits, (index, (_, unit, _))| {
                    bits | (u8::from(unit.embarked) << index)
                });
            through.push(TransitWaypoint { plot: to, embarked });
        }
    }
    let mut steps = members.into_iter().map(|(id, unit, _)| MemberStep {
        id,
        remaining: unit.movement,
        allowance: unit.movement_start,
        embarked: unit.embarked,
    });
    let member = steps.next().ok_or(first)?;
    Ok(PreparedTransit {
        through,
        participants,
        final_step: StepPlan::Move {
            member,
            companions: steps.collect(),
        },
    })
}

fn forced_stop(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit, to: PlotId) -> bool {
    geography::natural_wonder_at(game, to)
        .is_some_and(|(_, wonder)| geography::entry_displaces(wonder))
        || !unit.embarked
            && rules
                .units
                .get_kind(&unit.kind)
                .expect("transit unit definition")
                .domain
                == Domain::Land
            && (crate::npc::village_available(game, id, to)
                || game.world.camps.contains_key(&to)
                    && game
                        .players
                        .get(unit.owner)
                        .is_some_and(|p| p.kind != PlayerKind::Barbarian))
}
