//! Quote an occupied-tile passage without putting a unit on a transit plot.
use super::{
    Entry, Landing, MemberStep, RouteEdge, StepCost, StepPlan, ZoneOfControlTarget, cost_profile,
    member_affordability, member_cost_for, observed_movement_delta,
    observed_step_cost_with_profile, observed_zone_of_control_for,
};
use crate::{
    MovementPoints, geography,
    hex::HexGeometry,
    ids::{PlotId, UnitId},
    model::{Game, PlayerKind, Unit},
    rules::{Domain, Ruleset},
    visibility::Observation,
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

pub(crate) fn observed_transit_budget(
    o: &Observation,
    members: &[(UnitId, Unit)],
    origin: PlotId,
    refreshed: bool,
) -> Option<TransitBudget> {
    let mut budget = TransitBudget::default();
    for (slot, (id, unit)) in budget.0.iter_mut().zip(members) {
        let stats = o.owned_unit_stats.get(id).map(|stats| stats.movement);
        let current_full = unit.movement_start.or(stats);
        let profile = o.movement_cost_profiles.get(id)?;
        let mut allowance = current_full;
        if refreshed {
            let delta = observed_movement_delta(
                o,
                unit.owner,
                o.known_tiles.get(&origin)?,
                o.known_tiles.get(&unit.plot)?,
            )?;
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

pub(crate) fn observed_transit_edge(
    rules: &Ruleset,
    o: &Observation,
    geometry: HexGeometry,
    members: &[(UnitId, Unit)],
    RouteEdge {
        to,
        adjacent,
        tunnel,
    }: RouteEdge,
    (embarked, passing_through): (u8, bool),
    mut budgets: TransitBudget,
) -> Option<(TransitBudget, MovementPoints)> {
    let destination = o.known_tiles.get(&to)?;
    let (_, lead) = members.first()?;
    let from = o.known_tiles.get(&lead.plot)?;
    let delta = observed_movement_delta(o, lead.owner, from, destination)?;
    let wonders = || {
        o.geography
            .wonders
            .values()
            .filter(|wonder| {
                wonder
                    .tiles
                    .iter()
                    .any(|&tile| geometry.distance(to, tile) == Some(1))
            })
            .map(|wonder| wonder.kind)
    };
    let mut costs = members.iter().enumerate().map(|(index, (id, unit))| {
        let mut profile = *o.movement_cost_profiles.get(id)?;
        profile.ignores_hills = budgets.0[index].ignores_hills;
        let mut cost =
            observed_step_cost_with_profile(rules, o, unit, to, adjacent, || tunnel, profile)?;
        if passing_through && profile.affected_by_zone_of_control {
            let deck_edge = !profile.naval
                && !unit.embarked
                && crate::bridges::observed_land_edge(rules, o, unit.plot, to);
            let in_water = super::super::is_water(destination) && !deck_edge;
            let definition = rules.units.get(unit.kind.as_str())?;
            cost.stop = ZoneOfControlTarget::target(definition, unit, in_water)
                .is_some_and(|target| observed_zone_of_control_for(rules, o, geometry, to, target));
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
                || observed_forced_stop(rules, o, unit, to, embarked & (1 << index) != 0)
            {
                return None;
            }
            budget.ignores_hills |=
                geography::entry_hill_discount(&rules.units[unit.kind.as_str()], wonders());
        }
    }
    Some((budgets, cost.price))
}

fn observed_forced_stop(
    rules: &Ruleset,
    o: &Observation,
    unit: &Unit,
    to: PlotId,
    embarked: bool,
) -> bool {
    o.geography
        .wonders
        .values()
        .any(|wonder| geography::entry_displaces(wonder.kind) && wonder.tiles.contains(&to))
        || !embarked
            && rules.units[unit.kind.as_str()].domain == Domain::Land
            && o.domains.npc.as_ref().is_some_and(|npc| {
                o.player.kind == PlayerKind::Major && npc.visible_villages.contains(&to)
                    || o.player.kind != PlayerKind::Barbarian && npc.visible_outposts.contains(&to)
            })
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
