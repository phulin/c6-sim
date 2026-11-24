//! Stock Move To keeps projected movement and path priority separate.
use super::{MAX_EXPANDED_STATES, PlannedRoute, Position, RouteSearch, Transit, route_edges};
use crate::{
    MovementPoints,
    hex::HexGeometry,
    ids::{PlotId, UnitId},
    model::PlayerKind,
    query::{Landing, movement},
};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct StockScore(u64);

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct StockPriority {
    total: StockScore,
    known: StockScore,
}

struct StockOpen<N>(VecDeque<(StockPriority, N)>);

impl<N: Copy + PartialEq> StockOpen<N> {
    fn pop(&mut self) -> Option<(StockPriority, N)> {
        self.0.pop_front()
    }

    fn insert(&mut self, priority: StockPriority, node: N) {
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
        let index = if from_head <= from_tail {
            self.0.iter().position(|&(key, _)| key >= priority).unwrap()
        } else {
            self.0
                .iter()
                .rposition(|&(key, _)| key <= priority)
                .unwrap()
                + 1
        };
        self.0.insert(index, (priority, node));
    }

    fn decrease(&mut self, priority: StockPriority, node: N) -> bool {
        let Some(index) = self.0.iter().position(|&(_, entry)| entry == node) else {
            return false;
        };
        let mut before = index;
        while before > 0 && self.0[before - 1].0.total > priority.total {
            before -= 1;
        }
        self.0.remove(index);
        self.0.insert(before, (priority, node));
        true
    }
}

fn stock_adjacent<'a>(
    geometry: HexGeometry,
    plot: PlotId,
    out: &'a mut [PlotId; 6],
) -> &'a [PlotId] {
    let hex = geometry.hex(plot).expect("route plot is on the board");
    let mut len = 0;
    for direction in [5, 0, 1, 2, 3, 4] {
        if let Some(next) = geometry.id_at(hex.neighbor(direction))
            && next != plot
            && !out[..len].contains(&next)
        {
            out[len] = next;
            len += 1;
        }
    }
    &out[..len]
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

#[derive(Clone, Copy)]
struct Travel {
    // Turn 1 is the current activation.
    turn: u32,
    remaining: MovementPoints,
}

impl Travel {
    fn step(
        self,
        nominal: MovementPoints,
        renewed_allowance: Option<MovementPoints>,
        slowed: bool,
        untouched_origin: bool,
    ) -> (Self, MovementPoints) {
        let renewed = renewed_allowance.is_some();
        let budget = renewed_allowance.unwrap_or(self.remaining);
        let nominal = if slowed { nominal.max(budget) } else { nominal };
        let mut turn = self.turn + u32::from(renewed);
        let mut charged = nominal;
        if nominal > budget {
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
            remaining: crate::query::remaining_movement(search.rules, search.facts.game, id),
        },
        ready_from_origin: true,
        priority: StockPriority::default(),
    };
    let has_moved = movement::stock_route_has_moved(search.rules, search.facts, id);
    let mut route = Search {
        search,
        geometry,
        origin,
        has_moved,
        destination,
        records: BTreeMap::from([(
            origin,
            Record {
                label,
                children: Vec::new(),
            },
        )]),
        renewed_allowances: BTreeMap::new(),
        controlled_plots: BTreeMap::new(),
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
    records: BTreeMap<Key, Record>,
    renewed_allowances: BTreeMap<Position, Option<MovementPoints>>,
    controlled_plots: BTreeMap<(PlotId, u8), bool>,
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
        layer: Layer,
        departure: Position,
        movement: movement::RouteEdge,
    ) -> Option<Edge> {
        self.search.set_position(departure);
        let (position, landing, cost) = self
            .search
            .quote(movement, !matches!(layer, Layer::Transit(_)))?;
        let facts = self.search.facts;
        let rules = self.search.rules;
        let members = &self.search.members;
        let plot = facts.tile(position.plot)?;
        let price = movement::route_price(rules, facts, members, cost)?;
        // The formation, sightings, and endpoint exception are fixed for this search.
        // Its departure embarkation determines which domain Zone of Control uses.
        let slowed = *self
            .controlled_plots
            .entry((position.plot, departure.embarked))
            .or_insert_with(|| {
                movement::stock_route_controlled(
                    rules,
                    facts,
                    self.search.published,
                    members,
                    (position.plot, Some(self.destination)),
                    None,
                )
            });
        let occupied = crate::unit_orders::hold_placement::route_plot_full(
            rules,
            facts,
            members,
            position.plot,
            &self.search.occupants[&position.plot],
        );
        Some(Edge {
            movement,
            position,
            passing: landing == Landing::PassThrough,
            occupied,
            price,
            slowed,
            exhausted_cost: if plot.owner == Some(facts.actor()) {
                6
            } else {
                9
            },
            water_cost: if facts.player_kind() != PlayerKind::Major
                && self.search.can_use_tunnels
                && crate::query::is_water(plot)
            {
                1_000
            } else {
                0
            },
        })
    }

    fn project(&mut self, parent: Key, edge: Edge) -> Option<(Key, Label)> {
        let label = self.records[&parent].label;
        self.search.set_position(label.position);
        let parent_passage = match parent.layer {
            Layer::Transit(budget) => Some(budget),
            Layer::Normal | Layer::Partial => None,
        };
        let (transit, price, ready_from_origin) = if edge.passing || parent_passage.is_some() {
            let passage = self.search.quote_passage(
                (parent_passage, parent == self.origin),
                edge.movement,
                edge.position.embarked,
                edge.passing,
            )?;
            (passage.transit, passage.price, passage.ready)
        } else {
            (None, edge.price, true)
        };
        let turn_allowance = if label.travel.remaining.is_empty() {
            let allowance_at = if edge.slowed {
                label.position
            } else {
                edge.position
            };
            // The query projects every member onto this position before
            // reading its stats. Other inputs stay fixed for the search.
            let allowance = self
                .renewed_allowances
                .entry(allowance_at)
                .or_insert_with(|| {
                    movement::stock_route_allowance(
                        self.search.rules,
                        self.search.facts,
                        &self.search.members,
                        &self.search.member_facts,
                        allowance_at.plot,
                        allowance_at.embarked,
                    )
                });
            let allowance = (*allowance)?;
            if allowance.is_empty() {
                return None;
            }
            Some(allowance)
        } else {
            None
        };
        let (travel, charged) = label.travel.step(
            price,
            turn_allowance,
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
        let mut surrounding = [PlotId(0); 6];
        let adjacent = stock_adjacent(self.geometry, parent.plot, &mut surrounding);
        let tunnels = self.search.tunnel_exits(parent.plot);
        for movement in route_edges(adjacent, &tunnels) {
            let departure = self.records[&parent].label.position;
            let Some(edge) = self.quote(parent.layer, departure, movement) else {
                continue;
            };
            let Some((key, label)) = self.project(parent, edge) else {
                continue;
            };
            if key.layer == Layer::Normal {
                self.records.get_mut(&parent).unwrap().children.push(edge);
            }
            if self.relax(key, label, true) {
                self.propagate(key);
            }
        }
    }

    /// Returns whether a cheaper closed label needs its saved edges revisited.
    fn relax(&mut self, key: Key, label: Label, insert: bool) -> bool {
        if let Some(record) = self.records.get_mut(&key) {
            if label.priority.known >= record.label.priority.known {
                return false;
            }
            record.label = label;
            return !self.open.decrease(label.priority, key) && !record.children.is_empty();
        }
        if insert {
            self.records.insert(
                key,
                Record {
                    label,
                    children: Vec::new(),
                },
            );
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
                self.records.insert(
                    key,
                    Record {
                        label: wait,
                        children: Vec::new(),
                    },
                );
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
            let previous = self.records[&parent].label.parent.map(|key| key.plot);
            let children = self.records[&parent].children.clone();
            for edge in children {
                if previous == Some(edge.position.plot) {
                    continue;
                }
                if let Some((key, label)) = self.project(parent, edge)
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
        let mut stops = Vec::new();
        let mut first_ready = false;
        let mut steps_after_first_turn = None;
        while key != self.origin {
            let label = self.records.get(&key)?.label;
            if !matches!(key.layer, Layer::Transit(_)) {
                if label.travel.turn == 1 {
                    steps_after_first_turn.get_or_insert(plots.len());
                }
                stops.push(plots.len());
                first_ready = label.travel.turn == 1 && label.ready_from_origin;
            }
            plots.push(key.plot);
            key = label.parent?;
            if plots.len() > self.records.len() {
                return None;
            }
        }
        let length = plots.len();
        plots.reverse();
        stops.reverse();
        for end in &mut stops {
            *end = length - *end;
        }
        Some(PlannedRoute {
            plots,
            stops,
            first_ready,
            first_turn_stop: steps_after_first_turn.map(|after| length - after),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_overspend_tracks_turn_and_score_separately() {
        let points = MovementPoints::from_whole;
        let start = Travel {
            turn: 1,
            remaining: points(2),
        };
        let (fresh, charged) = start.step(points(3), None, false, true);
        assert_eq!(
            (fresh.turn, fresh.remaining, charged),
            (1, points(0), points(2))
        );
        let (moved, charged) = start.step(points(3), None, false, false);
        assert_eq!(
            (moved.turn, moved.remaining, charged),
            (2, points(0), points(3))
        );
        let (renewed, charged) = fresh.step(points(3), Some(points(2)), false, false);
        assert_eq!(
            (renewed.turn, renewed.remaining, charged),
            (2, points(0), points(2))
        );
        let (slowed, charged) = start.step(points(1), None, true, false);
        assert_eq!(
            (slowed.turn, slowed.remaining, charged),
            (1, points(0), points(2))
        );
    }

    fn priority(total: u64, known: u64) -> StockPriority {
        StockPriority {
            total: StockScore(total),
            known: StockScore(known),
        }
    }

    #[test]
    fn stock_open_exact_ties_insert_from_the_closer_end() {
        let mut open = StockOpen(VecDeque::new());
        for (total, known, plot) in [
            (0, 0, 0),
            (256, 128, 1),
            (256, 128, 2),
            (512, 256, 3),
            (512, 256, 4),
            (256, 128, 5),
        ] {
            open.insert(priority(total, known), PlotId(plot));
        }
        assert_eq!(
            std::iter::from_fn(|| open.pop().map(|(_, node)| node)).collect::<Vec<_>>(),
            [0, 5, 1, 2, 3, 4].map(PlotId)
        );
    }

    #[test]
    fn stock_open_decrease_keeps_existing_neighbors_at_equal_total() {
        let mut open = StockOpen(VecDeque::new());
        open.insert(priority(128, 100), PlotId(0));
        open.insert(priority(256, 120), PlotId(1));
        open.insert(priority(512, 200), PlotId(2));
        assert!(open.decrease(priority(128, 50), PlotId(2)));
        assert_eq!(
            std::iter::from_fn(|| open.pop().map(|(_, node)| node)).collect::<Vec<_>>(),
            [0, 2, 1].map(PlotId)
        );
    }
}
