//! Prepare movement through occupied tiles.
use super::super::attack_ended_movement;
use super::{
    Entry, Facts, Landing, LiveCrossing, MemberStep, RouteEdge, RouteEdgeFacts, RouteMemberFacts,
    RouteTileFacts, StepCost, StepCostProfile, StepPlan, control_member, formation_affordability,
    formation_ignores_zone_of_control, member_affordability, member_can_attack,
    member_cost_with_profile, movement_start, stock_control_domain, stock_truth_zone_of_control,
    transition_cap, truth_transition_cap,
};
use crate::{
    MovementPoints, geography,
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
    tactics::active_escort(rules, game, id)
}

fn has_moved(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    stock_group(rules, game, id).map_or_else(
        || tactics::escort_movement_marked(game, id),
        |group| group.has_moved(rules, game),
    )
}

#[derive(Clone, Copy)]
struct FormationBudget {
    members: usize,
    formed: bool,
    lenders: u8,
}

impl FormationBudget {
    fn new<'a>(
        rules: &Ruleset,
        game: &Game,
        group: Option<tactics::EscortGroup<'_>>,
        members: impl Iterator<Item = &'a UnitId>,
    ) -> Self {
        let mut result = Self {
            members: 0,
            formed: group.is_some(),
            lenders: 0,
        };
        for (index, &id) in members.enumerate() {
            result.members += 1;
            if result.formed && tactics::grants_escort_movement(rules, game, id) {
                result.lenders |= 1 << index;
            }
        }
        result
    }

    fn allowance(self, movement: impl Fn(usize) -> MovementPoints) -> MovementPoints {
        tactics::movement_allowance_for_members(
            (0..self.members).map(|index| (movement(index), self.lenders & (1 << index) != 0)),
        )
    }
}

impl TransitBudget {
    fn can_continue(self, formation: FormationBudget) -> bool {
        if formation.formed {
            !formation
                .allowance(|index| self.members[index].effective())
                .is_empty()
        } else {
            self.members[..formation.members]
                .iter()
                .all(|budget| !budget.effective().is_empty())
        }
    }

    fn charge(
        &mut self,
        formation: FormationBudget,
        (cost, can_attack): (StepCost, bool),
        delta: i32,
        cap: impl Fn(usize) -> Option<MovementPoints>,
    ) -> Option<()> {
        let budgets = &mut self.members[..formation.members];

        if formation.formed {
            let remaining = formation.allowance(|index| budgets[index].effective());
            let adjusted = formation.allowance(|index| {
                let budget = budgets[index];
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
                let (cost, has_moved) = {
                    (
                        cost.stock_settlement(budget.remaining.with_whole_bonus(delta), can_attack),
                        Some(
                            self.formation_has_moved
                                || budget.allowance.is_some_and(|full| budget.remaining < full),
                        ),
                    )
                };
                *budget = budget.after(cost, delta, has_moved, cap(index))?;
            }
        }
        self.formation_has_moved |= true;
        Some(())
    }
}

/// The original turn budgets and movement lenders stay fixed throughout one route search.
pub(crate) struct RouteTransitRoster {
    formation: FormationBudget,
    current: TransitBudget,
    refreshed: TransitBudget,
    base_hills: u8,
}

impl RouteTransitRoster {
    pub(crate) fn new(
        rules: &Ruleset,
        facts: Facts<'_>,
        members: &[(UnitId, Unit)],
        member_facts: &[RouteMemberFacts<'_>],
    ) -> Option<Self> {
        let game = facts.game;
        let lead = members.first()?.0;
        let group = stock_group(rules, game, lead);
        let formation = FormationBudget::new(rules, game, group, members.iter().map(|(id, _)| id));
        let mut current = TransitBudget {
            formation_has_moved: group.map_or_else(
                || tactics::escort_movement_marked(game, lead),
                |group| group.has_moved(rules, game),
            ),
            ..TransitBudget::default()
        };
        let mut refreshed = TransitBudget::default();
        let mut base_hills = 0;
        for (index, ((id, unit), member)) in members.iter().zip(member_facts).enumerate() {
            let stats = if members.len() > 1 {
                Some(crate::readiness::stored_allowance(rules, game, *id))
            } else {
                facts.full_movement(rules, *id)
            };
            let current_full = unit.movement_start.or(stats);
            let ignores_hills = member.profile(rules, facts)?.base.ignores_hills;
            base_hills |= u8::from(ignores_hills) << index;
            current.members[index] = MemberBudget {
                remaining: unit.movement,
                allowance: current_full,
                ignores_hills,
                attack_ended_movement: attack_ended_movement(rules, game, *id, unit),
            };
            refreshed.members[index] = MemberBudget {
                allowance: current_full.max(stats),
                ignores_hills,
                ..MemberBudget::default()
            };
        }
        Some(Self {
            formation,
            current,
            refreshed,
            base_hills,
        })
    }

    pub(crate) fn current(&self) -> TransitBudget {
        self.current
    }

    pub(crate) fn refreshed(&self, delta: i32) -> Option<TransitBudget> {
        let mut budget = self.refreshed;
        for member in &mut budget.members[..self.formation.members] {
            let full = member.allowance?.with_whole_bonus(delta);
            member.remaining = full;
            member.allowance = Some(full);
        }
        Some(budget)
    }
}

pub(crate) struct RoutePassage<'q, 'a, 'r> {
    pub(crate) roster: &'q RouteTransitRoster,
    pub(crate) members: &'q [(UnitId, Unit)],
    pub(crate) member_facts: &'q [RouteMemberFacts<'r>],
    pub(crate) edge: &'q RouteEdgeFacts<'a, 'r>,
    pub(crate) route: RouteEdge,
    pub(crate) destination: RouteTileFacts<'a>,
    pub(crate) delta: i32,
    pub(crate) prices: [Option<StepCost>; 3],
    pub(crate) embarked: u8,
    pub(crate) passing_through: bool,
    pub(crate) can_attack: bool,
}

impl RoutePassage<'_, '_, '_> {
    pub(crate) fn quote(
        self,
        (current, refreshed): (Option<TransitBudget>, TransitBudget),
        controls: impl FnOnce() -> Option<bool>,
    ) -> Option<(TransitBudget, Option<TransitBudget>, MovementPoints)> {
        let formation = self.roster.formation;
        let to = self.route.to;
        let rules = self.edge.rules;
        let facts = self.edge.facts;
        let stopped = controls()?;
        let mut caps = [None; 3];
        if formation.formed {
            for (index, (id, unit)) in self.members.iter().enumerate() {
                caps[index] = transition_cap(
                    rules,
                    facts.game,
                    *id,
                    unit,
                    (to, self.destination.tile, self.destination.movement_bonus),
                    self.embarked & (1 << index) != 0,
                );
            }
        }
        let mut entry_hill_discounts = 0;
        if self.passing_through {
            if self.edge.wonder().is_some_and(geography::entry_displaces)
                || self.member_facts.iter().enumerate().any(|(index, member)| {
                    self.embarked & (1 << index) == 0 && member.domain() == Domain::Land
                }) && (facts.player_kind() == PlayerKind::Major && facts.visible_village(to)
                    || facts.player_kind() != PlayerKind::Barbarian && facts.visible_outpost(to))
            {
                return None;
            }
            let mut adjacent = [PlotId(0); 6];
            let geometry = facts.geometry()?;
            let neighbors = geometry.neighbors_into(to, &mut adjacent);
            let mut wonders = [None; 6];
            for (&plot, wonder) in neighbors.iter().zip(&mut wonders) {
                *wonder = facts.wonder(plot);
            }
            for (index, member) in self.member_facts.iter().enumerate() {
                if self.roster.base_hills & (1 << index) == 0
                    && geography::entry_hill_discount(
                        member.definition?,
                        wonders.into_iter().flatten(),
                    )
                {
                    entry_hill_discounts |= 1 << index;
                }
            }
        }
        let mut discounted = [None; 3];
        for (index, budget) in refreshed.members.iter().enumerate().take(formation.members) {
            if self.roster.base_hills & (1 << index) == 0
                && (budget.ignores_hills
                    || current.is_some_and(|budget| budget.members[index].ignores_hills))
            {
                discounted[index] = Some(self.member_facts[index].price_with_hills(
                    self.edge,
                    &self.members[index].1,
                    self.route,
                    true,
                )?);
            }
        }
        let quote = |mut budget: TransitBudget| {
            let prices = |index: usize| {
                if budget.members[index].ignores_hills {
                    discounted[index].or(self.prices[index])
                } else {
                    self.prices[index]
                }
            };
            let mut cost = (1..formation.members)
                .try_fold(prices(0)?, |cost, index| Some(cost.combine(prices(index)?)))?
                .with_tunnel()?;
            cost.stop = stopped;
            budget.charge(formation, (cost, self.can_attack), self.delta, |index| {
                caps[index]
            })?;
            if self.passing_through {
                for (index, member) in budget
                    .members
                    .iter_mut()
                    .enumerate()
                    .take(formation.members)
                {
                    member.ignores_hills |= entry_hill_discounts & (1 << index) != 0;
                }
                if !budget.can_continue(formation) {
                    return None;
                }
            }
            Some((budget, cost.price))
        };
        let (refreshed, price) = quote(refreshed)?;
        let current = current.and_then(quote).map(|(budget, _)| budget);
        Some((refreshed, current, price))
    }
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
    let crossing = LiveCrossing::new(rules, game, lead.plot, to);
    let mut landing = Landing::Open;
    let mut cost = None::<StepCost>;
    for &id in &members {
        let Some(unit) = game.units.get(id) else {
            return visible_obstruction;
        };
        let Some(profile) = StepCostProfile::read(rules, game, id) else {
            return visible_obstruction;
        };
        let Ok((price, entry)) = member_cost_with_profile(
            &crossing,
            (id, unit, &profile),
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
    match super::settle_step_cost(id, (&crossing, destination), cost, group) {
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
        || crate::query::remaining_movement(rules, game, id).is_empty()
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
            Some((id, unit, StepCostProfile::read(rules, game, id)?))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(first)?;
    let formation = FormationBudget::new(rules, game, group, participants.iter());
    let mut budgets = TransitBudget {
        formation_has_moved: has_moved(rules, game, id),
        ..Default::default()
    };
    for (budget, (id, unit, profile)) in budgets.members.iter_mut().zip(&members) {
        *budget = MemberBudget {
            remaining: unit.movement,
            allowance: unit.movement_start,
            ignores_hills: profile.base.ignores_hills,
            attack_ended_movement: attack_ended_movement(rules, game, *id, unit),
        };
    }
    let check_control = !formation_ignores_zone_of_control(rules, game, id);
    let control_index = participants
        .iter()
        .position(|&member| member == control_member(game, id))
        .ok_or(first)?;
    let mut through = Vec::with_capacity(path.len() - 1);
    for (index, &to) in path.iter().enumerate() {
        let passing_through = index + 1 < path.len();
        let crossing = LiveCrossing::new(rules, game, members[0].1.plot, to);
        let mut landing = Landing::Open;
        let mut cost: Option<StepCost> = None;
        for (id, unit, profile) in &members {
            let (next_cost, entry) = member_cost_with_profile(
                &crossing,
                (*id, unit, profile),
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
        let arrivals: [bool; 3] = std::array::from_fn(|index| {
            members
                .get(index)
                .is_some_and(|(_, unit, _)| crossing.arrives_embarked(unit))
        });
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
                let embarked = members.iter().enumerate().fold(0, |bits, (index, _)| {
                    bits | (u8::from(arrivals[index]) << index)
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
            .charge(formation, (cost, can_attack), delta, |index| {
                let (id, unit, _) = &members[index];
                truth_transition_cap(rules, game, *id, unit, to, arrivals[index])
            })
            .ok_or(to)?;
        if passing_through && !budgets.can_continue(formation) {
            return Err(to);
        }
        for (index, ((id, unit, profile), adjusted)) in
            members.iter_mut().zip(budgets.members).enumerate()
        {
            unit.movement = adjusted.remaining;
            unit.movement_start = adjusted.allowance;
            unit.embarked = arrivals[index];
            unit.plot = to;
            if passing_through {
                if forced_stop(rules, game, *id, unit, to) {
                    return Err(to);
                }
                if !profile.base.ignores_hills {
                    profile.base.ignores_hills = geography::truth_entry_hill_discount(
                        game,
                        rules.units.get(unit.kind).expect("transit unit definition"),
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
                .get(unit.kind)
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
