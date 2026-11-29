//! Stock Move To keeps projected movement and path priority separate.
use super::{
    Candidate, MAX_EXPANDED_STATES, Passage, PassageRequest, PlannedRoute, PlotCache, Position,
    RouteSearch, Transit, route_edges,
};
use crate::{
    MovementPoints,
    hex::{HexGeometry, MovementNeighbor},
    ids::{PlotId, UnitId},
    model::PlayerKind,
    query::{self, Landing, movement},
};
use std::collections::{BTreeMap, VecDeque};

mod attack_origins;
mod reachable;
pub(crate) use attack_origins::stock_attack_origins;
pub(crate) use reachable::{
    stock_free_city_wander_destinations, stock_operation_reachable_arrivals,
    stock_operation_reachable_plots,
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct StockScore(u64);

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct StockPriority {
    total: StockScore,
    known: StockScore,
}

// Contiguous buckets are ordered by total score. Known scores within a bucket
// can be out of order when a decrease appends an entry.
struct StockOpen<N>(VecDeque<(StockPriority, N)>);

impl<N: Copy + PartialEq> StockOpen<N> {
    fn pop(&mut self) -> Option<(StockPriority, N)> {
        self.0.pop_front()
    }

    fn insert(&mut self, priority: StockPriority, node: N) {
        self.insert_with_ties(priority, node, false);
    }

    fn insert_with_ties(&mut self, priority: StockPriority, node: N, reachability: bool) {
        let Some((head, _)) = self.0.front() else {
            self.0.push_front((priority, node));
            return;
        };
        if priority < *head {
            self.0.push_front((priority, node));
            return;
        }
        let (tail, _) = self.0.back().unwrap();
        if priority > *tail {
            self.0.push_back((priority, node));
            return;
        }
        let q8_as_float = |score: StockScore| score.0 as f32 / 256.0;
        let total = q8_as_float(priority.total);
        let from_head = (total - q8_as_float(head.total)).abs();
        let from_tail = (total - q8_as_float(tail.total)).abs();
        // Skip buckets only when the chosen end is outside the target total.
        // Search known scores in stock order from there.
        let index = if from_head <= from_tail {
            let index = if head.total == priority.total {
                self.0.iter().position(|&(key, _)| key >= priority).unwrap()
            } else {
                let start = self.bucket_start(priority.total);
                start
                    + self
                        .0
                        .range(start..)
                        .position(|&(key, _)| key >= priority)
                        .unwrap()
            };
            index + usize::from(reachability && self.0[index].0 == priority)
        } else {
            let index = if tail.total == priority.total {
                self.0
                    .iter()
                    .rposition(|&(key, _)| key <= priority)
                    .unwrap()
            } else {
                let end = self.bucket_end(priority.total);
                self.0
                    .range(..end)
                    .rposition(|&(key, _)| key <= priority)
                    .unwrap()
            };
            index + usize::from(!reachability || self.0[index].0 < priority)
        };
        self.0.insert(index, (priority, node));
    }

    fn bucket_start(&self, total: StockScore) -> usize {
        self.0
            .partition_point(|(priority, _)| priority.total < total)
    }

    fn bucket_end(&self, total: StockScore) -> usize {
        self.0
            .partition_point(|(priority, _)| priority.total <= total)
    }

    fn decrease(&mut self, previous_total: StockScore, priority: StockPriority, node: N) -> bool {
        debug_assert!(priority.total < previous_total);
        let Some(&(head, _)) = self.0.front() else {
            return false;
        };
        if previous_total < head.total {
            return false;
        }
        let start = if previous_total == head.total {
            0
        } else {
            self.bucket_start(previous_total)
        };
        let Some(offset) = self
            .0
            .range(start..)
            .take_while(|(key, _)| key.total == previous_total)
            .position(|&(_, entry)| entry == node)
        else {
            return false;
        };
        let index = start + offset;
        // The entry only moves past strictly larger totals.
        let before = if index == 0 || self.0[index - 1].0.total <= priority.total {
            index
        } else {
            self.bucket_end(priority.total)
        };
        self.0.remove(index);
        self.0.insert(before, (priority, node));
        true
    }
}

const SCORE_SCALE: u64 = 256;
const MOVEMENT_WEIGHT: u64 = 1_000;
const OCCUPIED_STOP_PENALTY: u64 = 1_000_000;

impl StockScore {
    fn points(points: u64) -> Self {
        Self(points * SCORE_SCALE)
    }

    fn movement(movement: MovementPoints) -> Self {
        Self(movement.quarters() * (SCORE_SCALE / 4) * MOVEMENT_WEIGHT)
    }

    fn plus(self, extra: Self) -> Self {
        Self(self.0 + extra.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Layer {
    Normal,
    Partial,
    Transit(Transit),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    plot: PlotId,
    layer: Layer,
}

impl Key {
    fn transit(self) -> Option<Transit> {
        match self.layer {
            Layer::Transit(transit) => Some(transit),
            Layer::Normal | Layer::Partial => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Travel {
    // Turn 1 is the current activation.
    turn: u32,
    remaining: MovementPoints,
    exit_cost: MovementPoints,
}

impl Travel {
    fn step(
        self,
        nominal: MovementPoints,
        renewed_allowance: Option<MovementPoints>,
        shore_arrival_base: Option<MovementPoints>,
        slowed: bool,
        untouched_origin: bool,
    ) -> (Self, MovementPoints) {
        let renewed = renewed_allowance.is_some();
        let budget = renewed_allowance.unwrap_or(self.remaining);
        let nominal = if slowed { nominal.max(budget) } else { nominal };
        let nominal = MovementPoints::from_quarters(nominal.quarters() + self.exit_cost.quarters());
        let mut turn = self.turn + u32::from(renewed);
        let mut charged = nominal;
        if nominal > budget && !budget.is_empty() {
            if renewed || untouched_origin {
                charged = budget;
            } else {
                turn += 1;
            }
        }
        (
            Self {
                turn,
                remaining: budget.spend(nominal),
                // A shore transition charges movement above the new domain's
                // base when leaving this plot, even if arrival spends the budget exactly.
                exit_cost: shore_arrival_base
                    .filter(|_| nominal <= budget)
                    .map_or(MovementPoints::ZERO, |base| budget.spend(base)),
            },
            charged,
        )
    }
}

#[derive(Clone, Copy)]
struct Label {
    parent: Option<Key>,
    position: Position,
    travel: Travel,
    ready_from_origin: bool,
    priority: StockPriority,
}

struct Records {
    normal: PlotCache<Record>,
    partial: PlotCache<Record>,
    transit: BTreeMap<(PlotId, Transit), Record>,
}

impl Records {
    fn new(plot_count: usize) -> Self {
        Self {
            normal: PlotCache::new(plot_count),
            partial: PlotCache::new(plot_count),
            transit: BTreeMap::new(),
        }
    }

    fn len(&self) -> usize {
        self.normal.len() + self.partial.len() + self.transit.len()
    }

    fn get(&self, key: Key) -> Option<&Record> {
        match key.layer {
            Layer::Normal => self.normal.get(key.plot),
            Layer::Partial => self.partial.get(key.plot),
            Layer::Transit(budget) => self.transit.get(&(key.plot, budget)),
        }
    }

    fn get_mut(&mut self, key: Key) -> Option<&mut Record> {
        match key.layer {
            Layer::Normal => self.normal.get_mut(key.plot),
            Layer::Partial => self.partial.get_mut(key.plot),
            Layer::Transit(budget) => self.transit.get_mut(&(key.plot, budget)),
        }
    }

    fn insert(&mut self, key: Key, label: Label) {
        let record = Record {
            label,
            children: Vec::new(),
        };
        match key.layer {
            Layer::Normal => self.normal.insert(key.plot, record),
            Layer::Partial => self.partial.insert(key.plot, record),
            Layer::Transit(budget) => {
                self.transit.insert((key.plot, budget), record);
            }
        }
    }
}

impl std::ops::Index<Key> for Records {
    type Output = Record;

    fn index(&self, key: Key) -> &Record {
        self.get(key).expect("populated stock route record")
    }
}

struct Record {
    label: Label,
    children: Vec<Edge>,
}

#[derive(Clone, Copy)]
struct Edge {
    movement: movement::RouteEdge,
    position: Position,
    passing: bool,
    occupied: bool,
    price: MovementPoints,
    shore_transition: bool,
    slowed: bool,
    exhausted_cost: u64,
    water_cost: u64,
}

pub(super) fn plan(
    search: RouteSearch<'_, '_>,
    geometry: HexGeometry,
    id: UnitId,
    destination: PlotId,
) -> Option<PlannedRoute> {
    let origin = Key {
        plot: search.origin.plot,
        layer: Layer::Normal,
    };
    let label = Label {
        parent: None,
        position: search.origin,
        travel: Travel {
            turn: 1,
            remaining: query::remaining_movement(search.rules, search.facts.game, id),
            exit_cost: MovementPoints::ZERO,
        },
        ready_from_origin: true,
        priority: StockPriority::default(),
    };
    let has_moved = movement::stock_route_has_moved(search.rules, search.facts, id);
    // The live budget may be lent by an escort. The explicit domain base for
    // a projected turn is the minimum among all members.
    let mut member_bases = search
        .members
        .iter()
        .map(|(id, _)| query::stock_route_base_movement(search.rules, search.facts.game, *id));
    let first_base = member_bases.next()??;
    let base_movement = member_bases.try_fold(first_base, |current, member| {
        let member = member?;
        Some([current[0].min(member[0]), current[1].min(member[1])])
    })?;
    let plot_count = search.facts.game.board.plots.len();
    let mut records = Records::new(plot_count);
    records.insert(origin, label);
    let mut route = Search {
        search,
        geometry,
        origin,
        has_moved,
        destination,
        records,
        base_movement,
        controlled_plots: PlotCache::new(plot_count),
        open: StockOpen(VecDeque::from([(label.priority, origin)])),
        work_remaining: MAX_EXPANDED_STATES,
    };
    while let Some((_, key)) = route.open.pop() {
        if !route.spend_work() {
            return None;
        }
        route.expand(key);
        if key.plot == destination && key.layer == Layer::Normal {
            return route.reconstruct(key);
        }
    }
    None
}

struct Search<'a, 'r> {
    search: RouteSearch<'a, 'r>,
    geometry: HexGeometry,
    origin: Key,
    has_moved: bool,
    destination: PlotId,
    records: Records,
    base_movement: [MovementPoints; 2],
    // Escorts have an anchor and up to two companions.
    controlled_plots: PlotCache<[Option<bool>; 8]>,
    open: StockOpen<Key>,
    work_remaining: usize,
}

impl Search<'_, '_> {
    fn spend_work(&mut self) -> bool {
        let Some(left) = self.work_remaining.checked_sub(1) else {
            return false;
        };
        self.work_remaining = left;
        true
    }

    fn quote(
        &mut self,
        parent: Key,
        departure: Position,
        movement: movement::RouteEdge,
    ) -> Option<(Edge, Option<Passage>)> {
        self.search.set_position(departure);
        let transit = parent.transit();
        let Candidate {
            position,
            landing,
            cost,
            passage,
        } = self.search.quote(
            movement,
            transit.is_none(),
            Some(PassageRequest {
                transit,
                at_origin: parent == self.origin,
            }),
        )?;
        let facts = self.search.facts;
        let rules = self.search.rules;
        let members = &self.search.members;
        let destination = self.search.known_tile(position.plot)?;
        let price = movement::route_price(rules, facts, members, cost)?;
        // The formation, sightings, and endpoint exception are fixed for this search.
        // Its departure embarkation determines which domain Zone of Control uses.
        let slowed = *self
            .controlled_plots
            .get_or_insert_with(position.plot, || [None; 8])[departure.embarked as usize]
            .get_or_insert_with(|| {
                self.search
                    .controlled((position.plot, Some(self.destination)), departure.embarked)
            });
        let occupied = crate::unit_orders::hold_placement::route_plot_full(
            rules,
            facts,
            members,
            position.plot,
            self.search.occupants(position.plot),
        );
        Some((
            Edge {
                movement,
                position,
                passing: landing == Landing::PassThrough,
                occupied,
                price,
                shore_transition: cost.route_shore_transition(),
                slowed,
                exhausted_cost: if destination.tile.owner == Some(facts.actor()) {
                    6
                } else {
                    9
                },
                water_cost: if facts.player_kind() != PlayerKind::Major
                    && self.search.can_use_tunnels
                    && destination.movement.water()
                {
                    1_000
                } else {
                    0
                },
            },
            passage,
        ))
    }

    fn project(
        &mut self,
        parent: Key,
        edge: Edge,
        passage: Option<Passage>,
    ) -> Option<(Key, Label)> {
        let label = self.records[parent].label;
        let parent_passage = parent.transit();
        let passage = if passage.is_none() && (edge.passing || parent_passage.is_some()) {
            self.search.set_position(label.position);
            Some(self.search.quote_saved_passage(
                PassageRequest {
                    transit: parent_passage,
                    at_origin: parent == self.origin,
                },
                edge.movement,
                edge.position.embarked,
                edge.passing,
            )?)
        } else {
            passage
        };
        let (transit, price, ready_from_origin) = passage
            .map_or((None, edge.price, true), |passage| {
                (passage.transit, passage.price, passage.ready)
            });
        let base_at = |position: Position| {
            let tile = self.search.known_tile(position.plot)?;
            Some(self.base_movement[usize::from(tile.movement.water())])
        };
        let shore_arrival_base = if edge.shore_transition {
            Some(base_at(edge.position)?)
        } else {
            None
        };
        let turn_allowance = if label.travel.remaining.is_empty() {
            let allowance_at = if edge.slowed {
                label.position
            } else {
                edge.position
            };
            Some(base_at(allowance_at)?)
        } else {
            None
        };
        let (travel, charged) = label.travel.step(
            price,
            turn_allowance,
            shore_arrival_base,
            edge.slowed,
            parent == self.origin && !self.has_moved,
        );
        let adjustment = if travel.remaining.is_empty() {
            edge.exhausted_cost
                + if edge.occupied {
                    OCCUPIED_STOP_PENALTY
                } else {
                    0
                }
        } else {
            2
        };
        let known = label
            .priority
            .known
            .plus(StockScore::movement(charged))
            .plus(StockScore::points(adjustment + edge.water_cost));
        let key = Key {
            plot: edge.position.plot,
            layer: transit.map_or(Layer::Normal, Layer::Transit),
        };
        Some((
            key,
            Label {
                parent: Some(parent),
                position: edge.position,
                travel,
                ready_from_origin,
                priority: StockPriority {
                    total: known,
                    known,
                },
            },
        ))
    }

    fn expand(&mut self, parent: Key) {
        let mut surrounding = [MovementNeighbor::EMPTY; 6];
        let adjacent = self
            .geometry
            .movement_neighbors_into::<true>(parent.plot, &mut surrounding);
        let tunnels = self.search.tunnel_exits(parent.plot);
        for movement in route_edges(adjacent, &tunnels) {
            let departure = self.records[parent].label.position;
            let Some((edge, passage)) = self.quote(parent, departure, movement) else {
                continue;
            };
            let Some((key, label)) = self.project(parent, edge, passage) else {
                continue;
            };
            if key.layer == Layer::Normal {
                self.records.get_mut(parent).unwrap().children.push(edge);
            }
            if self.relax(key, label, true) {
                self.propagate(key);
            }
        }
    }

    /// Returns whether a cheaper closed label needs its saved edges revisited.
    fn relax(&mut self, key: Key, label: Label, insert: bool) -> bool {
        if let Some(record) = self.records.get_mut(key) {
            if label.priority.known >= record.label.priority.known {
                return false;
            }
            // Projection only produces normal and transit labels, including
            // when revisiting saved edges. Their total equals their known score.
            let previous_total = record.label.priority.total;
            record.label = label;
            return !self.open.decrease(previous_total, label.priority, key)
                && !record.children.is_empty();
        }
        if insert {
            self.records.insert(key, label);
            self.open.insert(label.priority, key);
            if key.layer == Layer::Normal
                && key.plot != self.destination
                && !label.travel.remaining.is_empty()
            {
                let mut wait = label;
                wait.travel.remaining = MovementPoints::ZERO;
                // An insert carries over the normal record's total priority.
                wait.priority.known = wait
                    .priority
                    .known
                    .plus(StockScore::movement(label.travel.remaining));
                let key = Key {
                    plot: key.plot,
                    layer: Layer::Partial,
                };
                self.records.insert(key, wait);
                self.open.insert(wait.priority, key);
            }
        }
        false
    }

    fn propagate(&mut self, key: Key) {
        let mut pending = vec![key];
        while let Some(parent) = pending.pop() {
            if !self.spend_work() {
                return;
            }
            let previous = self.records[parent].label.parent.map(|key| key.plot);
            let children = self.records[parent].children.clone();
            for edge in children {
                if previous == Some(edge.position.plot) {
                    continue;
                }
                if let Some((key, label)) = self.project(parent, edge, None)
                    && self.relax(key, label, false)
                    && !pending.contains(&key)
                {
                    pending.push(key);
                }
            }
        }
    }

    fn reconstruct(&self, mut key: Key) -> Option<PlannedRoute> {
        let mut plots = Vec::new();
        let mut stock_turns = Vec::new();
        let mut stops = Vec::new();
        let mut first_ready = false;
        let mut steps_after_first_turn = None;
        while key != self.origin {
            let label = self.records.get(key)?.label;
            if !matches!(key.layer, Layer::Transit(_)) {
                if label.travel.turn == 1 {
                    steps_after_first_turn.get_or_insert(plots.len());
                }
                stops.push(plots.len());
                first_ready = label.travel.turn == 1 && label.ready_from_origin;
            }
            plots.push(key.plot);
            stock_turns.push(label.travel.turn);
            key = label.parent?;
            if plots.len() > self.records.len() {
                return None;
            }
        }
        let length = plots.len();
        plots.reverse();
        stock_turns.reverse();
        stops.reverse();
        for end in &mut stops {
            *end = length - *end;
        }
        Some(PlannedRoute {
            plots,
            stops,
            first_ready,
            first_turn_stop: steps_after_first_turn.map(|after| length - after),
            stock_turns,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn priority(total: u64, known: u64) -> StockPriority {
        StockPriority {
            total: StockScore(total),
            known: StockScore(known),
        }
    }

    #[test]
    fn stock_frontier_decrease_appends_within_total_before_inserting_ties() {
        let mut open = StockOpen(VecDeque::from([
            (priority(0, 0), 0),
            (priority(20, 30), 1),
            (priority(40, 40), 2),
            (priority(40, 40), 3),
            (priority(80, 80), 4),
        ]));
        assert!(open.decrease(StockScore(40), priority(20, 20), 3));
        assert!(!open.decrease(StockScore(40), priority(10, 10), 3));
        open.insert(priority(20, 20), 5);
        open.insert_with_ties(priority(20, 20), 6, true);

        let order: Vec<_> = std::iter::from_fn(|| open.pop())
            .map(|(_, id)| id)
            .collect();
        assert_eq!(order, [0, 5, 6, 1, 3, 2, 4]);
    }

    #[test]
    fn stock_frontier_keeps_tail_ties_and_floating_endpoint_choice() {
        for (base, expected) in [(0, [0, 1, 4, 3, 2]), (1 << 55, [0, 3, 4, 1, 2])] {
            let mut open = StockOpen(VecDeque::from([
                (priority(base, base), 0),
                (priority(base + 70, base + 70), 1),
                (priority(base + 80, base + 80), 2),
            ]));
            let tied = priority(base + 70, base + 70);
            open.insert(tied, 3);
            open.insert_with_ties(tied, 4, true);

            let order: Vec<_> = std::iter::from_fn(|| open.pop())
                .map(|(_, id)| id)
                .collect();
            assert_eq!(order, expected);
        }
    }

    #[test]
    fn stock_overspend_tracks_turn_and_score_separately() {
        let points = MovementPoints::from_whole;
        let start = Travel {
            turn: 1,
            remaining: points(2),
            exit_cost: MovementPoints::ZERO,
        };
        let (fresh, charged) = start.step(points(3), None, None, false, true);
        assert_eq!(
            (fresh.turn, fresh.remaining, charged),
            (1, points(0), points(2))
        );
        let (moved, charged) = start.step(points(3), None, None, false, false);
        assert_eq!(
            (moved.turn, moved.remaining, charged),
            (2, points(0), points(3))
        );
        let (renewed, charged) = fresh.step(points(3), Some(points(2)), None, false, false);
        assert_eq!(
            (renewed.turn, renewed.remaining, charged),
            (2, points(0), points(2))
        );
        let (slowed, charged) = start.step(points(1), None, None, true, false);
        assert_eq!(
            (slowed.turn, slowed.remaining, charged),
            (1, points(0), points(2))
        );
    }

    #[test]
    fn stock_zero_base_renews_without_reducing_the_edge_price() {
        let points = MovementPoints::from_whole;
        let exhausted = Travel {
            turn: 1,
            remaining: points(0),
            exit_cost: points(0),
        };
        let (next, charged) = exhausted.step(points(1), Some(points(0)), None, false, false);
        assert_eq!(
            (next.turn, next.remaining, charged),
            (2, points(0), points(1))
        );
    }
}
