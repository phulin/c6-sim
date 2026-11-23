//! Rebuild a route from disclosed map and unit facts.
use crate::{
    hex::HexGeometry,
    ids::{PlotId, UnitId},
    model::Terrain,
    query::{
        Landing,
        movement::{
            self, TransitBudget,
            observed::{Facts, Occupant},
        },
    },
    rules::{Domain, Ruleset},
    visibility::Observation,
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
    plan_move_to_route(rules, Facts::Snapshot(o), true, id, destination).map(|route| route.plots)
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
    facts: Facts<'_>,
    published: bool,
    id: UnitId,
    destination: PlotId,
) -> Option<PlannedRoute> {
    let geometry = facts.geometry()?;
    geometry.hex(destination)?;
    facts.tile(destination)?;
    plan_route(
        rules,
        facts,
        published,
        geometry,
        id,
        Goal::Destination(destination),
    )
}

pub(crate) fn plan_exploration_route(
    rules: &Ruleset,
    facts: Facts<'_>,
    published: bool,
    id: UnitId,
) -> Option<PlannedRoute> {
    let geometry = facts.geometry()?;
    plan_route(rules, facts, published, geometry, id, Goal::Frontier)
}

fn plan_route(
    rules: &Ruleset,
    facts: Facts<'_>,
    published: bool,
    geometry: HexGeometry,
    id: UnitId,
    goal: Goal,
) -> Option<PlannedRoute> {
    let unit = facts.owned_unit(id)?;
    if unit.hp <= 0
        || matches!(goal, Goal::Destination(destination) if unit.plot == destination)
        || !super::has_route_domain(rules, unit)
    {
        return None;
    }
    let group = facts.escort(id).ok()?;
    // Index zero is the anchor when the route moves a formation.
    let mut members = if let Some(group) = group {
        group
            .members()
            .map(|member| {
                let unit = facts.owned_unit(member)?;
                super::has_route_domain(rules, unit).then(|| (member, unit.clone()))
            })
            .collect::<Option<Vec<_>>>()?
    } else {
        vec![(id, unit.clone())]
    };
    if members.iter().any(|(_, member)| member.plot != unit.plot) {
        return None;
    }
    let mut occupants = BTreeMap::<PlotId, Vec<Occupant<'_>>>::new();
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
                            facts.tile(*plot).is_none()
                                && members
                                    .iter()
                                    .all(|(_, member)| !facts.cliff(rules, member, *plot))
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
                facts
                    .tile(*plot)
                    .is_some_and(crate::movement::tunnel_portal)
            })
            && facts
                .tile(position.plot)
                .is_some_and(|p| !crate::query::is_water(p) && p.terrain != Terrain::Mountain)
        {
            crate::movement::tunnel_exits(geometry, position.plot, |plot| {
                let remaining = tunnel_reads.get().checked_sub(1)?;
                tunnel_reads.set(remaining);
                facts.tile(plot)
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
            let Some(tile) = facts.tile(to) else {
                continue;
            };
            let occupants = occupants.entry(to).or_insert_with(|| {
                let mut at = Vec::new();
                if facts.visible(to) {
                    facts.units_at_with_publication(rules, to, published, |other| {
                        if !members.iter().any(|(member, _)| *member == other.id) {
                            at.push(other);
                        }
                        false
                    });
                }
                at
            });
            if matches!(goal, Goal::Frontier)
                && (tile.city.is_some() && tile.owner != Some(facts.actor())
                    || occupants.iter().any(|other| facts.at_war(other.owner)))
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
                let member_landing = movement::fact_member_landing(
                    rules,
                    facts,
                    *id,
                    member,
                    to,
                    published,
                    |test| occupants.iter().copied().any(test),
                );
                landing = landing.combine(member_landing);
                if landing == Landing::Blocked {
                    break;
                }
                let Some((edge_price, state)) =
                    movement::route_step(rules, facts, *id, member, edge)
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
                        movement::route_transit_budget(
                            rules,
                            facts,
                            &members,
                            origin.position.plot,
                            true,
                        )
                    })
                else {
                    continue;
                };
                let current = if node == origin {
                    movement::route_transit_budget(
                        rules,
                        facts,
                        &members,
                        origin.position.plot,
                        false,
                    )
                } else {
                    node.transit.and_then(|progress| progress.current)
                };
                let quote = |budget| {
                    movement::route_transit_edge(
                        rules,
                        facts,
                        published,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MovementPoints,
        hex::Board,
        ids::PlayerId,
        model::{Game, Plot, Unit},
        player_view::PlayerView,
        setup::{GameConfig, new_game},
        visibility,
    };

    const ACTOR: PlayerId = PlayerId(0);
    const RIVAL: PlayerId = PlayerId(1);

    fn line() -> (Ruleset, Game, UnitId, UnitId) {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        game.board = Board::new(7, 1, false, Plot::default());
        game.units = Default::default();
        game.systems.geography = Default::default();
        game.systems.entity_knowledge = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.known_plots.clear();
            player.known_cliff_edges.clear();
            player.discovered.clear();
            player.visible.clear();
        }
        game.active_player = ACTOR;
        let mut add = |owner, plot| {
            crate::lifecycle::insert_unit(
                &mut game,
                Unit {
                    owner,
                    kind: "warrior".into(),
                    plot,
                    hp: 100,
                    movement: MovementPoints::from_whole(2),
                    movement_start: Some(MovementPoints::from_whole(2)),
                    ..Default::default()
                },
            )
        };
        let mover = add(ACTOR, PlotId(0));
        let blocker = add(RIVAL, PlotId(1));
        visibility::refresh_visibility(&rules, &mut game);
        (rules, game, mover, blocker)
    }

    #[test]
    fn borrowed_and_snapshot_routes_quote_the_same_first_passage() {
        let (rules, mut game, mover, _) = line();
        let destination = PlotId(2);
        for ready in [true, false] {
            if !ready {
                game.units.get_mut(mover).unwrap().movement = MovementPoints::ONE;
            }
            let view = PlayerView::new(&rules, &game).unwrap();
            let observation = view.export().unwrap();
            let borrowed =
                plan_move_to_route(&rules, view.movement_facts(), true, mover, destination)
                    .unwrap();
            let snapshot = plan_move_to_route(
                &rules,
                Facts::Snapshot(&observation),
                true,
                mover,
                destination,
            )
            .unwrap();
            assert_eq!(borrowed.first_segment(), [PlotId(1), destination]);
            assert_eq!(borrowed.first_segment(), snapshot.first_segment());
            assert_eq!(borrowed.first_ready(), ready);
            assert_eq!(borrowed.first_ready(), snapshot.first_ready());
            assert_eq!(
                plan_move_to(&rules, &observation, mover, destination),
                Some(borrowed.plots)
            );
        }
    }

    #[test]
    fn borrowed_routes_check_current_sight_when_publication_may_be_stale() {
        let (rules, mut game, mover, blocker) = line();
        // The blocker leaves the last published plot for one still in sight.
        let destination = PlotId(2);
        game.units.get_mut(blocker).unwrap().plot = destination;
        let view = PlayerView::new(&rules, &game).unwrap();
        let observation = view.export().unwrap();
        let facts = view.movement_facts();
        assert!(plan_move_to(&rules, &observation, mover, destination).is_none());
        assert!(plan_move_to_route(&rules, facts, false, mover, destination).is_none());
        assert!(plan_move_to_route(&rules, facts, true, mover, destination).is_some());

        // A remembered destination behind the sight boundary cannot disclose
        // whether a foreign unit occupies it.
        let hidden = PlotId(3);
        game.units.get_mut(blocker).unwrap().plot = hidden;
        let remembered = game.board.get(hidden).unwrap().clone();
        let player = game.players.get_mut(ACTOR).unwrap();
        assert!(!player.visible.contains(&hidden));
        player.known_plots.insert(hidden, remembered);
        let view = PlayerView::new(&rules, &game).unwrap();
        let observation = view.export().unwrap();
        let borrowed =
            plan_move_to_route(&rules, view.movement_facts(), false, mover, hidden).unwrap();
        assert_eq!(borrowed.plots, [PlotId(1), destination, hidden]);
        assert_eq!(
            plan_move_to(&rules, &observation, mover, hidden),
            Some(borrowed.plots)
        );
    }

    #[test]
    fn exploration_can_reach_a_frontier_through_disclosed_occupancy() {
        let (rules, game, mover, _) = line();
        let view = PlayerView::new(&rules, &game).unwrap();
        let observation = view.export().unwrap();
        let borrowed = plan_exploration_route(&rules, view.movement_facts(), true, mover).unwrap();
        let snapshot =
            plan_exploration_route(&rules, Facts::Snapshot(&observation), true, mover).unwrap();
        assert_eq!(borrowed.first_segment(), [PlotId(1), PlotId(2)]);
        assert_eq!(borrowed.plots, snapshot.plots);
        assert!(borrowed.first_ready());
    }
}
