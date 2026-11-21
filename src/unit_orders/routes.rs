//! Rebuild a route from disclosed map and unit facts.
use crate::{
    hex::HexGeometry,
    ids::{PlotId, UnitId},
    model::Terrain,
    query::movement,
    rules::{Domain, Ruleset},
    visibility::{Observation, UnitView},
};
use std::{
    cell::Cell,
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
};

const MAX_EXPANDED_STATES: usize = 4_096;
const MAX_TUNNEL_TILE_READS: usize = 16_384;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Position {
    plot: PlotId,
    embarked: u8,
}

#[derive(Clone, Copy)]
enum Goal {
    Destination(PlotId),
    Frontier,
}

/// Find a lowest estimated movement-cost route through remembered plots, with
/// stable tie breaking. The returned sequence excludes the unit's origin.
/// Returns no route if the supplied observation is incomplete or the search
/// reaches its work limit. Freshly disclosed blockers can affect later steps.
pub fn plan_move_to(
    rules: &Ruleset,
    o: &Observation,
    id: UnitId,
    destination: PlotId,
) -> Option<Vec<PlotId>> {
    let geometry = HexGeometry::new(o.width, o.height, o.wrap_x)?;
    geometry.hex(destination)?;
    if !o.known_tiles.contains_key(&destination) {
        return None;
    }
    plan_route(rules, o, geometry, id, Goal::Destination(destination))
}

pub(crate) fn plan_exploration_step(
    rules: &Ruleset,
    o: &Observation,
    id: UnitId,
) -> Option<PlotId> {
    let geometry = HexGeometry::new(o.width, o.height, o.wrap_x)?;
    plan_route(rules, o, geometry, id, Goal::Frontier)?
        .first()
        .copied()
}

fn plan_route(
    rules: &Ruleset,
    o: &Observation,
    geometry: HexGeometry,
    id: UnitId,
    goal: Goal,
) -> Option<Vec<PlotId>> {
    let owned = |id| {
        o.units
            .iter()
            .find(|(candidate, view)| *candidate == id && view.owner == o.player_id)?
            .1
            .owned
            .as_ref()
    };
    let unit = owned(id)?;
    let routes = &o.domains.trade.as_ref()?.routes;
    let tactics = o.domains.tactics.as_ref()?;
    if unit.hp <= 0
        || matches!(goal, Goal::Destination(destination) if unit.plot == destination)
        || !super::has_route_domain(rules, &unit)
        || tactics.liberation.contains_key(&id)
    {
        return None;
    }
    let active_traders: BTreeSet<_> = routes.iter().map(|r| r.trader).collect();
    if active_traders.contains(&id) {
        return None;
    }
    let group = crate::tactics::escort_group_from(&tactics.units, id).ok()?;
    // Index zero is the anchor when the route moves a formation.
    let mut members = if let Some(group) = group {
        group
            .members()
            .map(|member| {
                let unit = owned(member)?;
                super::has_route_domain(rules, unit).then(|| (member, unit.clone()))
            })
            .collect::<Option<Vec<_>>>()?
    } else {
        vec![(id, unit.clone())]
    };
    if members.iter().any(|(_, member)| member.plot != unit.plot) {
        return None;
    }
    let mut occupants = BTreeMap::<PlotId, Vec<(UnitId, &UnitView)>>::new();
    for (other, view) in &o.units {
        if !members.iter().any(|&(member, _)| member == *other) {
            occupants.entry(view.plot).or_default().push((*other, view));
        }
    }
    let can_use_tunnels = members
        .iter()
        .all(|(_, member)| rules.units[&member.kind].domain == Domain::Land);
    let origin = Position {
        plot: unit.plot,
        embarked: members
            .iter()
            .enumerate()
            .fold(0, |bits, (index, (_, unit))| {
                bits | (u8::from(unit.embarked) << index)
            }),
    };
    let origin_cost = (0u64, 0u32);
    let mut paths = BTreeMap::from([(origin, (origin_cost, origin))]);
    let mut open = BinaryHeap::from([Reverse((origin_cost, origin))]);
    let tunnel_reads = Cell::new(MAX_TUNNEL_TILE_READS);
    let mut expanded = 0;
    while let Some(Reverse((distance, position))) = open.pop() {
        if paths[&position].0 != distance {
            continue;
        }
        for (index, (_, member)) in members.iter_mut().enumerate() {
            member.plot = position.plot;
            member.embarked = position.embarked & (1 << index) != 0;
        }
        let adjacent = geometry.neighbors(position.plot);
        let reached_goal = match goal {
            Goal::Destination(destination) => position.plot == destination,
            Goal::Frontier => {
                let uncharted = adjacent
                    .iter()
                    .copied()
                    .filter(|plot| {
                        !o.known_tiles.contains_key(plot)
                            && members.iter().all(|(peer, member)| {
                                !crate::cliffs::observed_blocked(rules, o, *peer, member, *plot)
                            })
                    })
                    .min();
                if position == origin
                    && let Some(to) = uncharted
                {
                    return Some(vec![to]);
                }
                uncharted.is_some()
            }
        };
        if reached_goal {
            let mut node = position;
            let mut route = Vec::new();
            while node != origin {
                route.push(node.plot);
                node = paths[&node].1;
            }
            route.reverse();
            return Some(route);
        }
        if expanded == MAX_EXPANDED_STATES {
            break;
        }
        expanded += 1;
        let tunnel_exits = if can_use_tunnels
            && adjacent.iter().any(|plot| {
                o.known_tiles
                    .get(plot)
                    .is_some_and(crate::movement::tunnel_portal)
            })
            && o.known_tiles
                .get(&position.plot)
                .is_some_and(|p| !crate::query::is_water(p) && p.terrain != Terrain::Mountain)
        {
            crate::movement::tunnel_exits(geometry, position.plot, |plot| {
                let remaining = tunnel_reads.get().checked_sub(1)?;
                tunnel_reads.set(remaining);
                o.known_tiles.get(&plot)
            })
        } else {
            BTreeSet::new()
        };
        for to in adjacent.iter().copied().chain(
            tunnel_exits
                .iter()
                .copied()
                .filter(|to| !adjacent.contains(to)),
        ) {
            let Some(tile) = o.known_tiles.get(&to) else {
                continue;
            };
            if matches!(goal, Goal::Frontier)
                && (tile.city.is_some() && tile.owner != Some(o.player_id)
                    || occupants.get(&to).into_iter().flatten().any(|(_, view)| {
                        o.known_players
                            .get(&view.owner)
                            .is_some_and(|player| player.at_war)
                    }))
            {
                continue;
            }
            let edge = (adjacent.contains(&to), tunnel_exits.contains(&to));
            let step = |id, member| {
                let entering = movement::observed_member_can_enter(
                    rules,
                    o,
                    id,
                    member,
                    to,
                    &active_traders,
                    occupants.get(&to).into_iter().flatten().copied(),
                );
                if !entering {
                    return None;
                }
                movement::observed_route_step(rules, o, id, member, to, edge)
            };
            let landing = members.iter().enumerate().try_fold(
                (crate::MovementPoints::ZERO, 0u8),
                |(price, embarked), (index, (id, member))| {
                    let (cost, state) = step(*id, member)?;
                    Some((price.max(cost), embarked | (u8::from(state) << index)))
                },
            );
            let Some((price, embarked)) = landing else {
                continue;
            };
            if group.is_some()
                && !crate::tactics::compatible_escort_members(
                    rules,
                    &members[0].1,
                    embarked & 1 != 0,
                    members
                        .iter()
                        .enumerate()
                        .skip(1)
                        .map(|(index, (_, member))| (member, embarked & (1 << index) != 0)),
                )
            {
                continue;
            }
            let next = Position { plot: to, embarked };
            // Break ties on step count so zero-price edges cannot form cycles.
            let new_distance = (distance.0 + price.quarters(), distance.1 + 1);
            if paths.get(&next).is_none_or(|&(old, _)| new_distance < old) {
                paths.insert(next, (new_distance, position));
                open.push(Reverse((new_distance, next)));
            }
        }
    }
    None
}
