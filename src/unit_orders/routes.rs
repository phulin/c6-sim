//! Route planning for player orders and stock NPC behavior.
use crate::{
    MovementPoints,
    content::STOCK_RULESET_ID,
    hex::HexGeometry,
    ids::{PlotId, UnitId},
    model::{Terrain, Unit},
    query::{
        Landing,
        movement::{
            self, RouteEdgeFacts, RouteLanding, RouteMemberFacts, TransitBudget,
            observed::{Facts, Occupant},
        },
    },
    rules::{Domain, Ruleset},
};
use std::{
    cell::Cell,
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

const MAX_EXPANDED_STATES: usize = 4_096;
const MAX_TUNNEL_TILE_READS: usize = 16_384;

mod stock;
pub(crate) use stock::{
    stock_attack_origins, stock_free_city_wander_destinations, stock_operation_reachable_arrivals,
    stock_operation_reachable_plots,
};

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

struct Passage {
    transit: Option<Transit>,
    price: MovementPoints,
    ready: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Node {
    position: Position,
    transit: Option<Transit>,
}

pub(crate) struct PlannedRoute {
    plots: Vec<PlotId>,
    stops: Vec<usize>,
    first_ready: bool,
    first_turn_stop: Option<usize>,
    stock_turns: Vec<u32>,
}

impl PlannedRoute {
    pub(crate) fn first_segment(&self) -> &[PlotId] {
        self.segment_from(0).expect("route contains a segment")
    }

    pub(crate) fn segment_from(&self, offset: usize) -> Option<&[PlotId]> {
        let stop = *self
            .stops
            .get(self.stops.partition_point(|&end| end <= offset))?;
        self.plots.get(offset..stop)
    }

    pub(crate) fn first_turn_end(&self) -> Option<PlotId> {
        self.first_turn_stop.map(|stop| self.plots[stop - 1])
    }

    pub(crate) fn stock_edge(&self, offset: usize) -> Option<(PlotId, u32)> {
        Some((*self.plots.get(offset)?, *self.stock_turns.get(offset)?))
    }

    pub(crate) fn stock_segment_ready(&self, offset: usize) -> bool {
        self.segment_from(offset)
            .and_then(|segment| self.stock_edge(offset + segment.len() - 1))
            .is_some_and(|(_, turn)| turn == 1)
    }

    pub(crate) fn first_hidden(&self, mut visible: impl FnMut(PlotId) -> bool) -> Option<usize> {
        self.plots.iter().position(|&plot| !visible(plot))
    }

    pub(crate) fn first_ready(&self) -> bool {
        self.first_ready
    }

    pub(crate) fn into_plots(self) -> Vec<PlotId> {
        self.plots
    }
}

#[derive(Clone, Copy)]
enum Goal {
    Destination(PlotId),
    Frontier,
    ReachableLand,
    OperationReachability,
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
    allow_attack: bool,
) -> Option<PlannedRoute> {
    let geometry = facts.geometry()?;
    geometry.hex(destination)?;
    facts.tile(destination)?;
    let goal = Goal::Destination(destination);
    if rules.id == STOCK_RULESET_ID {
        return stock::plan(
            RouteSearch::new(rules, facts, published, id, goal, allow_attack)?,
            geometry,
            id,
            destination,
        );
    }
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

struct RouteSearch<'a, 'r> {
    rules: &'r Ruleset,
    facts: Facts<'a>,
    published: bool,
    goal: Goal,
    attacker: Option<UnitId>,
    allows_attack_placement: bool,
    members: Vec<(UnitId, Unit)>,
    member_facts: Vec<RouteMemberFacts<'r>>,
    origin: Position,
    occupants: BTreeMap<PlotId, Vec<Occupant<'a>>>,
    can_use_tunnels: bool,
    tunnel_reads: Cell<usize>,
}

impl<'a, 'r> RouteSearch<'a, 'r> {
    fn new(
        rules: &'r Ruleset,
        facts: Facts<'a>,
        published: bool,
        id: UnitId,
        goal: Goal,
        allow_attack: bool,
    ) -> Option<Self> {
        let unit = facts.owned_unit(id)?;
        if unit.hp <= 0
            || matches!(goal, Goal::Destination(destination) if unit.plot == destination)
            || !super::has_route_domain(rules, unit)
        {
            return None;
        }
        let group = facts.escort(id).ok()?;
        // Index zero is the anchor when the route moves a formation.
        let member_ids = group
            .into_iter()
            .flat_map(|group| group.members())
            .chain(group.is_none().then_some(id));
        let mut members = Vec::new();
        let mut member_facts = Vec::new();
        for member in member_ids {
            let unit = facts.owned_unit(member)?;
            member_facts.push(RouteMemberFacts::new(rules, member, unit)?);
            members.push((member, unit.clone()));
        }
        if members.iter().any(|(_, member)| member.plot != unit.plot) {
            return None;
        }
        let attacker = if allow_attack && crate::tactics::military_kind(rules, &unit.kind) {
            Some(id)
        } else if allow_attack {
            members
                .iter()
                .find(|(_, member)| crate::tactics::military_kind(rules, &member.kind))
                .map(|&(member, _)| member)
        } else {
            None
        };
        let allows_attack_placement = allow_attack
            && members
                .iter()
                .any(|(_, member)| movement::member_can_attack(rules, member));
        let can_use_tunnels = member_facts
            .iter()
            .all(|member| member.domain() == Domain::Land);
        let origin = Position {
            plot: unit.plot,
            embarked: members
                .iter()
                .enumerate()
                .fold(0, |bits, (index, (_, unit))| {
                    bits | (u8::from(unit.embarked) << index)
                }),
        };
        Some(Self {
            rules,
            facts,
            published,
            goal,
            attacker,
            allows_attack_placement,
            members,
            member_facts,
            origin,
            occupants: BTreeMap::new(),
            can_use_tunnels,
            tunnel_reads: Cell::new(MAX_TUNNEL_TILE_READS),
        })
    }

    fn set_position(&mut self, position: Position) {
        for (index, (_, member)) in self.members.iter_mut().enumerate() {
            member.plot = position.plot;
            member.embarked = position.embarked & (1 << index) != 0;
        }
    }

    fn tunnel_exits(&self, plot: PlotId) -> Vec<PlotId> {
        if !self.can_use_tunnels {
            return Vec::new();
        }
        crate::movement::portals::known_exits(
            self.rules,
            self.facts.game,
            self.facts.actor(),
            plot,
            |plot| {
                let tile = self.facts.tile(plot)?;
                if tile.terrain == Terrain::Mountain {
                    let remaining = self.tunnel_reads.get().checked_sub(1)?;
                    self.tunnel_reads.set(remaining);
                }
                Some(tile)
            },
        )
    }

    fn quote_passage(
        &self,
        (transit, at_origin): (Option<Transit>, bool),
        edge: movement::RouteEdge,
        embarked: u8,
        passing_through: bool,
    ) -> Option<Passage> {
        let Self {
            rules,
            facts,
            published,
            members,
            origin,
            goal,
            ..
        } = self;
        let (rules, facts, published) = (*rules, *facts, *published);
        let refreshed = transit
            .map(|progress| progress.refreshed)
            .or_else(|| movement::route_transit_budget(rules, facts, members, origin.plot, true))?;
        let current = if at_origin {
            movement::route_transit_budget(rules, facts, members, origin.plot, false)
        } else {
            transit.and_then(|progress| progress.current)
        };
        let quote = |budget| {
            movement::route_transit_edge(
                rules,
                facts,
                published,
                members,
                edge,
                (
                    embarked,
                    passing_through,
                    match goal {
                        Goal::Destination(destination) => Some(*destination),
                        Goal::Frontier | Goal::ReachableLand | Goal::OperationReachability => None,
                    },
                ),
                budget,
            )
        };
        let (refreshed, price) = quote(refreshed)?;
        let current = current.and_then(quote);
        Some(Passage {
            transit: passing_through.then_some(Transit {
                refreshed,
                current: current.map(|(budget, _)| budget),
            }),
            price,
            ready: current.is_some(),
        })
    }

    fn quote(
        &mut self,
        edge: movement::RouteEdge,
        can_attack_from: bool,
    ) -> Option<(Position, Landing, movement::StepCost)> {
        let Self {
            rules,
            facts,
            published,
            goal,
            members,
            ..
        } = self;
        let (rules, facts, published) = (*rules, *facts, *published);
        let to = edge.to;
        let operation = matches!(goal, Goal::OperationReachability);
        let actual_terrain = operation || matches!(goal, Goal::ReachableLand);
        let tile = if actual_terrain {
            let tile = facts.game.board.get(to)?;
            if matches!(goal, Goal::ReachableLand) && crate::query::is_water(tile)
                || crate::geography::natural_wonder_at(facts.game, to)
                    .is_some_and(|(_, wonder)| !crate::geography::definition(wonder).passable)
            {
                return None;
            }
            tile
        } else {
            facts.tile(to)?
        };
        let occupants = self.occupants.entry(to).or_insert_with(|| {
            if operation {
                return facts
                    .game
                    .units
                    .iter()
                    .filter_map(|(id, unit)| {
                        (unit.plot == to
                            && unit.hp > 0
                            && !members.iter().any(|(member, _)| *member == id))
                        .then(|| Occupant {
                            id,
                            owner: unit.owner,
                            kind: &unit.kind,
                            embarked: unit.embarked,
                            hp: unit.hp,
                            patrolling: crate::air::deployed(facts.game, id),
                            grounded_at_airfield: crate::air::grounded_at_airfield(
                                rules, facts.game, id, unit,
                            ),
                        })
                    })
                    .collect();
            }
            let mut at = Vec::new();
            facts.units_at_with_publication(rules, to, published, |other| {
                if (!actual_terrain || other.hp > 0)
                    && !members.iter().any(|(member, _)| *member == other.id)
                {
                    at.push(other);
                }
                false
            });
            at
        });
        if matches!(goal, Goal::Frontier)
            && (tile.city.is_some() && tile.owner != Some(facts.actor())
                || occupants.iter().any(|other| facts.at_war(other.owner)))
        {
            return None;
        }
        let can_attack = can_attack_from && self.allows_attack_placement;
        let mode = if operation {
            movement::stock_operation_landing_mode(
                rules,
                facts,
                (to, tile),
                self.attacker.filter(|_| can_attack),
            )?
        } else {
            let attack_placement = can_attack
                && (actual_terrain
                    || matches!(goal, Goal::Destination(destination) if *destination == to))
                && facts.visible(to);
            let zero_garrison = attack_placement
                && facts
                    .stock_enemy_defensive_district(rules, to)
                    .is_some_and(movement::garrison_depleted);
            let assault = attack_placement
                && edge.adjacent
                && self.attacker.is_some_and(|id| {
                    let (_, attacker) = members.iter().find(|(member, _)| *member == id).unwrap();
                    facts
                        .move_to_target(rules, attacker, to, occupants)
                        .is_some()
                });
            if assault {
                RouteLanding::Attack
            } else if zero_garrison {
                RouteLanding::AttackPlacement
            } else {
                RouteLanding::Move
            }
        };
        let mut landing = Landing::Open;
        let mut cost: Option<movement::StepCost> = None;
        let mut embarked = 0;
        let mut edge_facts = RouteEdgeFacts::new(rules, facts, members[0].1.plot, to, tile);
        if actual_terrain {
            edge_facts = edge_facts.with_actual_terrain(operation);
        }
        for (index, ((_, member), member_facts)) in
            members.iter().zip(&self.member_facts).enumerate()
        {
            let member_landing =
                member_facts.landing(&edge_facts, member, (published, mode), |test| {
                    occupants.iter().copied().any(test)
                });
            landing = landing.combine(member_landing);
            if landing == Landing::Blocked {
                return None;
            }
            let (edge_cost, state) = member_facts.step(&edge_facts, member, edge)?;
            cost = Some(cost.map_or(edge_cost, |cost| cost.combine(edge_cost)));
            embarked |= u8::from(state) << index;
        }
        if members.len() > 1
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
            return None;
        }
        Some((Position { plot: to, embarked }, landing, cost?))
    }
}

fn route_edges<'a>(
    adjacent: &'a [PlotId],
    tunnel_exits: &'a [PlotId],
) -> impl Iterator<Item = movement::RouteEdge> + 'a {
    adjacent
        .iter()
        .copied()
        .chain(
            tunnel_exits
                .iter()
                .copied()
                .filter(|to| !adjacent.contains(to)),
        )
        .map(|to| movement::RouteEdge {
            to,
            adjacent: adjacent.contains(&to),
            tunnel: tunnel_exits.contains(&to),
        })
}

fn plan_route(
    rules: &Ruleset,
    facts: Facts<'_>,
    published: bool,
    geometry: HexGeometry,
    id: UnitId,
    goal: Goal,
) -> Option<PlannedRoute> {
    let mut search = RouteSearch::new(rules, facts, published, id, goal, false)?;
    let origin = Node {
        position: search.origin,
        transit: None,
    };
    let origin_cost = (0u64, 0u32);
    let mut paths = BTreeMap::from([(origin, (origin_cost, origin, true))]);
    let mut open = BinaryHeap::from([Reverse((origin_cost, origin))]);
    let mut expanded = 0;
    let mut adjacent_buffer = [PlotId(0); 6];
    while let Some(Reverse((distance, node))) = open.pop() {
        if paths[&node].0 != distance {
            continue;
        }
        let position = node.position;
        search.set_position(position);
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
                                && search
                                    .members
                                    .iter()
                                    .all(|(_, member)| !facts.cliff(rules, member, *plot))
                        })
                        .min();
                    if node == origin
                        && let Some(to) = uncharted
                    {
                        return Some(PlannedRoute {
                            plots: vec![to],
                            stops: vec![1],
                            first_ready: true,
                            first_turn_stop: None,
                            stock_turns: Vec::new(),
                        });
                    }
                    uncharted.is_some()
                }
                Goal::ReachableLand | Goal::OperationReachability => {
                    unreachable!("stock reachability uses its own search")
                }
            };
        if reached_goal {
            let mut cursor = node;
            let mut reverse_plots = Vec::new();
            let mut reverse_stops = Vec::new();
            let mut first_ready = true;
            while cursor != origin {
                if cursor.transit.is_none() {
                    reverse_stops.push(reverse_plots.len());
                    first_ready = paths[&cursor].2;
                }
                reverse_plots.push(cursor.position.plot);
                cursor = paths[&cursor].1;
            }
            let stops = reverse_stops
                .into_iter()
                .rev()
                .map(|after_stop| reverse_plots.len() - after_stop)
                .collect();
            reverse_plots.reverse();
            return Some(PlannedRoute {
                plots: reverse_plots,
                stops,
                first_ready,
                first_turn_stop: None,
                stock_turns: Vec::new(),
            });
        }
        if expanded == MAX_EXPANDED_STATES {
            break;
        }
        expanded += 1;
        let tunnel_exits = search.tunnel_exits(position.plot);
        for edge in route_edges(adjacent, &tunnel_exits) {
            let Some((position, landing, cost)) = search.quote(edge, false) else {
                continue;
            };
            let members = &search.members;
            let embarked = position.embarked;
            let Some(mut price) = movement::route_price(rules, facts, members, cost) else {
                continue;
            };
            let passing_through = landing == Landing::PassThrough;
            let mut transit = None;
            let mut ready = true;
            if passing_through || node.transit.is_some() {
                let Some(passage) = search.quote_passage(
                    (node.transit, node == origin),
                    edge,
                    embarked,
                    passing_through,
                ) else {
                    continue;
                };
                price = passage.price;
                transit = passage.transit;
                ready = passage.ready;
            }
            let next = Node { position, transit };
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
        model::{City, Feature, Game, Plot, Unit},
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
                    attacks_remaining: 1,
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
    fn move_to_keeps_occupied_passage_together_in_the_first_segment() {
        let (rules, mut game, mover, _) = line();
        let destination = PlotId(2);
        for ready in [true, false] {
            if !ready {
                game.units.get_mut(mover).unwrap().movement = MovementPoints::ONE;
            }
            for published in [false, true] {
                let view = PlayerView::new(&rules, &game)
                    .unwrap()
                    .with_published_sightings(published);
                let route = plan_move_to_route(
                    &rules,
                    view.movement_facts(),
                    published,
                    mover,
                    destination,
                    false,
                )
                .unwrap();
                assert_eq!(route.first_segment(), [PlotId(1), destination]);
                assert_eq!(route.first_ready(), ready);
                assert_eq!(
                    movement::prepare_transit(
                        &rules,
                        &game,
                        mover,
                        route.first_segment(),
                        destination
                    )
                    .is_ok(),
                    ready
                );
                assert_eq!(view.plan_move_to(mover, destination), Some(route.plots));
            }
        }
    }

    #[test]
    fn stock_move_to_penalizes_exhausting_movement_on_an_occupied_plot() {
        let (rules, mut game, mover, _) = line();
        game.board = Board::new(7, 2, false, Plot::default());
        visibility::refresh_visibility(&rules, &mut game);
        let destination = PlotId(2);
        let view = PlayerView::new(&rules, &game).unwrap();
        assert_eq!(
            view.plan_move_to(mover, destination),
            Some(vec![PlotId(1), destination])
        );

        game.units.get_mut(mover).unwrap().movement = MovementPoints::ONE;
        let view = PlayerView::new(&rules, &game).unwrap();
        assert_eq!(
            view.plan_move_to(mover, destination),
            Some(vec![PlotId(7), PlotId(8), destination])
        );
    }

    #[test]
    fn stock_move_to_projects_shore_exit_cost_on_the_following_step() {
        let (rules, mut game, mover, blocker) = line();
        let (origin, shore, destination) = (PlotId(0), PlotId(1), PlotId(2));
        game.board.get_mut(origin).unwrap().terrain = Terrain::Coast;
        game.board.get_mut(destination).unwrap().hills = true;
        game.units.get_mut(blocker).unwrap().plot = PlotId(6);
        let builder = game.units.get_mut(mover).unwrap();
        builder.kind = "builder".into();
        builder.embarked = true;
        let player = game.players.get_mut(ACTOR).unwrap();
        player.civilization = "norway".into();
        player.leader = "harald_hardrada".into();
        player.technologies.insert("shipbuilding".into());
        let port = game.cities.insert(City {
            owner: ACTOR,
            plot: PlotId(5),
            ..Default::default()
        });
        game.world.wonders.insert("great_lighthouse".into(), port);
        visibility::refresh_visibility(&rules, &mut game);
        for (dedication, whole_movement) in [(false, 3), (true, 5)] {
            if dedication {
                let era = game.systems.environment.eras.entry(ACTOR).or_default();
                era.age = crate::environment::Age::Golden;
                era.dedications
                    .insert(crate::environment::Dedication::HicSuntDracones);
            }
            let movement = MovementPoints::from_whole(whole_movement);
            let builder = game.units.get_mut(mover).unwrap();
            builder.movement = movement;
            builder.movement_start = Some(movement);
            assert_eq!(
                crate::query::stock_route_base_movement(&rules, &game, mover,),
                Some([MovementPoints::from_whole(2), movement])
            );
            assert_eq!(
                crate::query::unit_stats(&rules, &game, mover)
                    .unwrap()
                    .movement,
                movement
            );
            let view = PlayerView::new(&rules, &game).unwrap();
            let route = plan_move_to_route(
                &rules,
                view.movement_facts(),
                false,
                mover,
                destination,
                false,
            )
            .unwrap();
            assert_eq!(route.plots, [shore, destination]);
            assert_eq!(route.first_segment(), [shore]);
            assert!(route.first_ready());
            assert_eq!(route.first_turn_end(), Some(shore));
            assert!(
                route
                    .stock_edge(1)
                    .is_some_and(|(plot, turn)| plot == destination && turn > 1)
            );
        }
        for (kind, embarked) in [("galley", false), ("giant_death_robot", true)] {
            let unit = game.units.get_mut(mover).unwrap();
            unit.kind = kind.into();
            unit.embarked = embarked;
            let base = MovementPoints::from_whole(rules.units[kind].movement);
            let land_base = if embarked { base } else { MovementPoints::ZERO };
            assert_eq!(
                crate::query::stock_route_base_movement(&rules, &game, mover),
                Some([land_base, base])
            );
            let live_bonus = if embarked { 0 } else { 3 };
            assert_eq!(
                crate::query::unit_stats(&rules, &game, mover)
                    .unwrap()
                    .movement,
                base.with_whole_bonus(live_bonus)
            );
        }
    }

    #[test]
    fn stock_move_to_uses_the_slowest_escort_base_on_arrival() {
        let (rules, mut game, keshig, blocker) = line();
        let (origin, shore, destination) = (PlotId(0), PlotId(1), PlotId(2));
        game.board.get_mut(origin).unwrap().terrain = Terrain::Coast;
        game.board.get_mut(destination).unwrap().hills = true;
        game.units.get_mut(blocker).unwrap().plot = PlotId(6);
        let player = game.players.get_mut(ACTOR).unwrap();
        player.civilization = "norway".into();
        player.leader = "harald_hardrada".into();
        for technology in ["shipbuilding", "square_rigging"] {
            player.technologies.insert(technology.into());
        }
        let movement = MovementPoints::from_whole(3);
        let military = game.units.get_mut(keshig).unwrap();
        military.kind = "keshig".into();
        military.embarked = true;
        military.movement = movement;
        military.movement_start = Some(movement);
        let builder = crate::lifecycle::insert_unit(
            &mut game,
            Unit {
                owner: ACTOR,
                kind: "builder".into(),
                plot: origin,
                hp: 100,
                embarked: true,
                movement,
                movement_start: Some(movement),
                ..Default::default()
            },
        );
        let link = crate::tactics::Command::LinkEscort {
            military: keshig,
            civilian: builder,
        };
        crate::tactics::prepare_escort(&rules, &game, ACTOR, &link)
            .unwrap()
            .apply(&rules, &mut game);
        visibility::refresh_visibility(&rules, &mut game);

        assert!(crate::tactics::grants_escort_movement(
            &rules, &game, keshig
        ));
        let view = PlayerView::new(&rules, &game).unwrap();
        let route = plan_move_to_route(
            &rules,
            view.movement_facts(),
            false,
            builder,
            destination,
            false,
        )
        .unwrap();
        assert_eq!(route.plots, [shore, destination]);
        assert!(route.first_ready());
        assert_eq!(route.first_turn_end(), Some(shore));
    }

    #[test]
    fn stock_move_to_uses_the_domain_base_after_exhaustion() {
        let (rules, mut game, mover, blocker) = line();
        game.board = Board::new(7, 2, false, Plot::default());
        let (road, destination) = (PlotId(1), PlotId(7));
        game.units.get_mut(blocker).unwrap().plot = PlotId(6);
        game.units.get_mut(mover).unwrap().movement = MovementPoints::ZERO;
        game.board.get_mut(road).unwrap().road = crate::RouteTier::Ancient;
        let rough = game.board.get_mut(destination).unwrap();
        rough.road = crate::RouteTier::Ancient;
        rough.hills = true;
        rough.feature = Some(Feature::Woods);
        game.systems
            .civilization
            .players
            .entry(ACTOR)
            .or_default()
            .movement_until = game.turn + 1;
        visibility::refresh_visibility(&rules, &mut game);

        assert_eq!(
            crate::query::unit_stats(&rules, &game, mover)
                .unwrap()
                .movement,
            MovementPoints::from_whole(4)
        );
        let view = PlayerView::new(&rules, &game).unwrap();
        assert_eq!(
            view.plan_move_to(mover, destination),
            Some(vec![destination])
        );
    }

    #[test]
    fn borrowed_routes_check_current_sight_when_publication_may_be_stale() {
        let (rules, mut game, mover, blocker) = line();
        // The blocker leaves the last published plot for one still in sight.
        let destination = PlotId(2);
        game.units.get_mut(blocker).unwrap().plot = destination;
        let view = PlayerView::new(&rules, &game).unwrap();
        assert!(view.plan_move_to(mover, destination).is_none());
        visibility::refresh_visibility(&rules, &mut game);
        let published = PlayerView::new(&rules, &game)
            .unwrap()
            .with_published_sightings(true);
        assert!(published.plan_move_to(mover, destination).is_none());

        // A remembered destination behind the sight boundary cannot disclose
        // whether a foreign unit occupies it.
        let hidden = PlotId(3);
        game.units.get_mut(blocker).unwrap().plot = hidden;
        let remembered = game.board.get(hidden).unwrap().clone();
        let player = game.players.get_mut(ACTOR).unwrap();
        assert!(!player.visible.contains(&hidden));
        player.known_plots.insert(hidden, remembered);
        let view = PlayerView::new(&rules, &game).unwrap();
        assert_eq!(
            view.plan_move_to(mover, hidden),
            Some(vec![PlotId(1), destination, hidden])
        );
    }

    #[test]
    fn exploration_can_reach_a_frontier_through_disclosed_occupancy() {
        let (rules, game, mover, _) = line();
        let view = PlayerView::new(&rules, &game).unwrap();
        let route = plan_exploration_route(&rules, view.movement_facts(), true, mover).unwrap();
        assert_eq!(route.first_segment(), [PlotId(1), PlotId(2)]);
        assert_eq!(route.plots, route.first_segment());
        assert!(route.first_ready());
    }
}
