//! Quote an occupied-tile passage without putting a unit on a transit plot.
use super::{
    Entry, Facts, Landing, MemberStep, RouteEdge, StepCost, StepPlan, ZoneOfControlTarget,
    cost_profile, fact_step_cost, fact_zone_of_control, member_affordability, member_cost_for,
};
use crate::{
    MovementPoints, geography,
    ids::{PlotId, UnitId},
    model::{Game, PlayerKind, Unit},
    rules::{Domain, Ruleset},
};

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct MemberBudget {
    remaining: MovementPoints,
    allowance: Option<MovementPoints>,
    ignores_hills: bool,
}

impl MemberBudget {
    fn after(mut self, cost: StepCost, delta: i32) -> Option<Self> {
        if self.remaining.is_empty() {
            return None;
        }
        let budget = self.remaining.with_whole_bonus(delta);
        self.allowance = self.allowance.map(|full| full.with_whole_bonus(delta));
        if member_affordability(Some(cost), budget, self.allowance)
            != super::Affordability::Affordable
        {
            return None;
        }
        self.remaining = cost.remaining(budget);
        Some(self)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TransitBudget([MemberBudget; 3]);

pub(crate) fn route_transit_budget(
    rules: &Ruleset,
    facts: Facts<'_>,
    members: &[(UnitId, Unit)],
    origin: PlotId,
    refreshed: bool,
) -> Option<TransitBudget> {
    let mut budget = TransitBudget::default();
    for (slot, (id, unit)) in budget.0.iter_mut().zip(members) {
        let stats = facts.full_movement(rules, *id);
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
    (embarked, passing_through): (u8, bool),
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
    let mut costs = members.iter().enumerate().map(|(index, (id, unit))| {
        let mut profile = facts.profile(rules, *id)?;
        profile.ignores_hills = budgets.0[index].ignores_hills;
        let mut cost = fact_step_cost(rules, facts, unit, to, adjacent, || tunnel, profile)?;
        if passing_through && profile.affected_by_zone_of_control {
            let in_water = super::super::is_water(destination)
                && (!profile.land_transition
                    || facts
                        .bridge_step(rules, unit.plot, to)
                        .land_arrives_embarked(unit.embarked, true));
            let definition = rules.units.get(unit.kind.as_str())?;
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
    for (index, ((_, unit), budget)) in members.iter().zip(&mut budgets.0).enumerate() {
        *budget = budget.after(cost, delta)?;
        if passing_through {
            if budget.remaining.is_empty()
                || route_forced_stop(rules, facts, unit, to, embarked & (1 << index) != 0)
            {
                return None;
            }
            budget.ignores_hills |=
                geography::entry_hill_discount(&rules.units[unit.kind.as_str()], wonders());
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
            && rules.units[unit.kind.as_str()].domain == Domain::Land
            && (facts.player_kind() == PlayerKind::Major && facts.visible_village(to)
                || facts.player_kind() != PlayerKind::Barbarian && facts.visible_outpost(to))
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
) -> Result<PreparedTransit, PlotId> {
    debug_assert!(path.len() > 1);
    let first = path[0];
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
            unit.movement_start = unit
                .movement_start
                .or_else(|| super::super::unit_stats(rules, game, id).map(|s| s.movement));
            Some((id, unit, cost_profile(rules, game, id)?))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(first)?;
    let mut through = Vec::with_capacity(path.len() - 1);
    for (index, &to) in path.iter().enumerate() {
        let passing_through = index + 1 < path.len();
        let mut landing = Landing::Open;
        let mut cost: Option<StepCost> = None;
        for (id, unit, profile) in &members {
            let (next_cost, entry) =
                member_cost_for(rules, game, (*id, unit, *profile), to, true, &participants)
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
        for (id, unit, profile) in &mut members {
            let budget = MemberBudget {
                remaining: unit.movement,
                allowance: unit.movement_start,
                ignores_hills: profile.ignores_hills,
            };
            let adjusted = budget.after(cost.ok_or(to)?, delta).ok_or(to)?;
            unit.movement = adjusted.remaining;
            unit.movement_start = adjusted.allowance;
            unit.embarked = crate::bridges::embarked_after(rules, game, unit, to);
            unit.plot = to;
            if passing_through {
                if unit.movement.is_empty() || forced_stop(rules, game, *id, unit, to) {
                    return Err(to);
                }
                if !profile.ignores_hills {
                    profile.ignores_hills = geography::truth_entry_hill_discount(
                        game,
                        &rules.units[unit.kind.as_str()],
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
            && rules.units[unit.kind.as_str()].domain == Domain::Land
            && (crate::npc::village_available(game, id, to)
                || game.world.camps.contains_key(&to)
                    && game
                        .players
                        .get(unit.owner)
                        .is_some_and(|p| p.kind != PlayerKind::Barbarian))
}
