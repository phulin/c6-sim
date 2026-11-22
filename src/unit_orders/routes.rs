//! Rebuild a route from disclosed map and unit facts.
use crate::{
    hex::HexGeometry,
    ids::{PlotId, UnitId},
    model::Terrain,
    query::{
        Landing,
        movement::{self, TransitBudget},
    },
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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Transit {
    refreshed: TransitBudget,
    current: Option<TransitBudget>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Node {
    position: Position,
    transit: Option<Transit>,
}

pub(crate) struct PlannedRoute {
    plots: Vec<PlotId>,
    first_stop: usize,
    first_ready: bool,
}

impl PlannedRoute {
    pub(crate) fn first_segment(&self) -> &[PlotId] {
        &self.plots[..self.first_stop]
    }

    pub(crate) fn first_ready(&self) -> bool {
        self.first_ready
    }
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
    plan_move_to_route(rules, o, id, destination).map(|route| route.plots)
}

pub(crate) fn validate_move_to_endpoint(
    origin: PlotId,
    geometry: HexGeometry,
    destination: PlotId,
    charted: impl FnOnce(PlotId) -> bool,
) -> Result<(), &'static str> {
    if destination == origin {
        return Err("unit is already at the Move To destination");
    }
    if geometry.hex(destination).is_none() || !charted(destination) {
        return Err("Move To destination must be a known plot");
    }
    Ok(())
}

pub(crate) fn plan_move_to_route(
    rules: &Ruleset,
    o: &Observation,
    id: UnitId,
    destination: PlotId,
) -> Option<PlannedRoute> {
    let geometry = HexGeometry::new(o.width, o.height, o.wrap_x)?;
    geometry.hex(destination)?;
    if !o.known_tiles.contains_key(&destination) {
        return None;
    }
    plan_route(rules, o, geometry, id, Goal::Destination(destination))
}

pub(crate) fn plan_exploration_route(
    rules: &Ruleset,
    o: &Observation,
    id: UnitId,
) -> Option<PlannedRoute> {
    let geometry = HexGeometry::new(o.width, o.height, o.wrap_x)?;
    plan_route(rules, o, geometry, id, Goal::Frontier)
}

fn plan_route(
    rules: &Ruleset,
    o: &Observation,
    geometry: HexGeometry,
    id: UnitId,
    goal: Goal,
) -> Option<PlannedRoute> {
    let owned = |id| {
        o.units
            .iter()
            .find(|(candidate, view)| *candidate == id && view.owner == o.player_id)?
            .1
            .owned
            .as_deref()
    };
    let unit = owned(id)?;
    let tactics = o.domains.tactics.as_ref()?;
    if unit.hp <= 0
        || matches!(goal, Goal::Destination(destination) if unit.plot == destination)
        || !super::has_route_domain(rules, unit)
    {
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
        .all(|(_, member)| rules.units[member.kind.as_str()].domain == Domain::Land);
    let origin_position = Position {
        plot: unit.plot,
        embarked: members
            .iter()
            .enumerate()
            .fold(0, |bits, (index, (_, unit))| {
                bits | (u8::from(unit.embarked) << index)
            }),
    };
    let origin = Node {
        position: origin_position,
        transit: None,
    };
    let origin_cost = (0u64, 0u32);
    let mut paths = BTreeMap::from([(origin, (origin_cost, origin, true))]);
    let mut open = BinaryHeap::from([Reverse((origin_cost, origin))]);
    let tunnel_reads = Cell::new(MAX_TUNNEL_TILE_READS);
    let mut expanded = 0;
    let mut adjacent_buffer = [PlotId(0); 6];
    while let Some(Reverse((distance, node))) = open.pop() {
        if paths[&node].0 != distance {
            continue;
        }
        let position = node.position;
        for (index, (_, member)) in members.iter_mut().enumerate() {
            member.plot = position.plot;
            member.embarked = position.embarked & (1 << index) != 0;
        }
        let adjacent = geometry.neighbors_into(position.plot, &mut adjacent_buffer);
        let reached_goal = node.transit.is_none()
            && match goal {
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
                    if node == origin
                        && let Some(to) = uncharted
                    {
                        return Some(PlannedRoute {
                            plots: vec![to],
                            first_stop: 1,
                            first_ready: true,
                        });
                    }
                    uncharted.is_some()
                }
            };
        if reached_goal {
            let mut cursor = node;
            let mut reverse_plots = Vec::new();
            let mut after_first_stop = 0;
            let mut first_ready = true;
            while cursor != origin {
                if cursor.transit.is_none() {
                    after_first_stop = reverse_plots.len();
                    first_ready = paths[&cursor].2;
                }
                reverse_plots.push(cursor.position.plot);
                cursor = paths[&cursor].1;
            }
            let first_stop = reverse_plots.len() - after_first_stop;
            reverse_plots.reverse();
            return Some(PlannedRoute {
                plots: reverse_plots,
                first_stop,
                first_ready,
            });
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
            let edge = movement::RouteEdge {
                to,
                adjacent: adjacent.contains(&to),
                tunnel: tunnel_exits.contains(&to),
            };
            let mut landing = Landing::Open;
            let mut price = crate::MovementPoints::ZERO;
            let mut embarked = 0;
            for (index, (id, member)) in members.iter().enumerate() {
                let member_landing = movement::observed_member_landing(
                    rules,
                    o,
                    *id,
                    member,
                    to,
                    occupants.get(&to).into_iter().flatten().copied(),
                );
                landing = landing.combine(member_landing);
                if landing == Landing::Blocked {
                    break;
                }
                let Some((edge_price, state)) =
                    movement::observed_route_step(rules, o, *id, member, edge)
                else {
                    landing = Landing::Blocked;
                    break;
                };
                price = price.max(edge_price);
                embarked |= u8::from(state) << index;
            }
            if landing == Landing::Blocked {
                continue;
            }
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
            let passing_through = landing == Landing::PassThrough;
            let mut transit = None;
            let mut ready = true;
            if passing_through || node.transit.is_some() {
                let Some(refreshed) =
                    node.transit.map(|progress| progress.refreshed).or_else(|| {
                        movement::observed_transit_budget(o, &members, origin.position.plot, true)
                    })
                else {
                    continue;
                };
                let current = if node == origin {
                    movement::observed_transit_budget(o, &members, origin.position.plot, false)
                } else {
                    node.transit.and_then(|progress| progress.current)
                };
                let quote = |budget| {
                    movement::observed_transit_edge(
                        rules,
                        o,
                        geometry,
                        &members,
                        edge,
                        (embarked, passing_through),
                        budget,
                    )
                };
                let Some((refreshed, passage_price)) = quote(refreshed) else {
                    continue;
                };
                let current = current.and_then(quote);
                ready = current.is_some();
                price = passage_price;
                if passing_through {
                    transit = Some(Transit {
                        refreshed,
                        current: current.map(|(budget, _)| budget),
                    });
                }
            }
            let next = Node {
                position: Position { plot: to, embarked },
                transit,
            };
            // Break ties on step count so zero-price edges cannot form cycles.
            let new_distance = (distance.0 + price.quarters(), distance.1 + 1);
            if paths.get(&next).is_none_or(|&(old, _, old_ready)| {
                new_distance < old || new_distance == old && ready && !old_ready
            }) {
                paths.insert(next, (new_distance, node, ready));
                open.push(Reverse((new_distance, next)));
            }
        }
    }
    None
}
