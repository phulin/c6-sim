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
    embarked: bool,
    escort_embarked: bool,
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
    let mut unit = owned(id)?.clone();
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
    let mut escort = if let Some(peer) = tactics.units.get(&id).and_then(|facts| facts.escort) {
        let member = owned(peer)?;
        if member.plot != unit.plot || !super::has_route_domain(rules, member) {
            return None;
        }
        Some((peer, member.clone()))
    } else {
        None
    };
    let mut occupants = BTreeMap::<PlotId, Vec<(UnitId, &UnitView)>>::new();
    for (other, view) in &o.units {
        if *other != id && escort.as_ref().is_none_or(|(peer, _)| *other != *peer) {
            occupants.entry(view.plot).or_default().push((*other, view));
        }
    }
    let can_use_tunnels = rules.units[&unit.kind].domain == Domain::Land
        && escort
            .as_ref()
            .is_none_or(|(_, peer)| rules.units[&peer.kind].domain == Domain::Land);
    let origin = Position {
        plot: unit.plot,
        embarked: unit.embarked,
        escort_embarked: escort.as_ref().is_some_and(|(_, peer)| peer.embarked),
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
        unit.plot = position.plot;
        unit.embarked = position.embarked;
        if let Some((_, peer)) = &mut escort {
            peer.plot = position.plot;
            peer.embarked = position.escort_embarked;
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
                            && !crate::cliffs::observed_blocked(rules, o, id, &unit, *plot)
                            && escort.as_ref().is_none_or(|(peer, member)| {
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
            let Some((price, embarked)) = step(id, &unit) else {
                continue;
            };
            let (price, escort_embarked) = if let Some((peer, member)) = &escort {
                let Some((other_price, embarked)) = step(*peer, member) else {
                    continue;
                };
                (price.max(other_price), embarked)
            } else {
                (price, false)
            };
            let next = Position {
                plot: to,
                embarked,
                escort_embarked,
            };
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
