//! Deterministic plans from a player's disclosed Technology and Civics Trees.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{ResearchKind, full_cost, layout, price_from_base, remaining_at_price};
use crate::{
    ids::Id,
    model::{Era, Game, Key, Player},
    rules::Ruleset,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub key: Key,
    /// Current price after accounting for work already invested in this item.
    pub remaining_cost: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// Ordered unfinished prerequisites followed by the destination.
    pub steps: Vec<Step>,
    /// Current total after applying the track's banked overflow once.
    pub remaining_ordinary_cost: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Graph {
    /// Disclosed unfinished items whose full prerequisite closure can be planned.
    pub nodes: BTreeMap<Key, Node>,
    pub overflow: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub remaining_cost: i32,
    pub prerequisites: Vec<Key>,
}

impl Graph {
    pub fn plan(&self, destination: &str) -> Option<Plan> {
        let items = required_order(
            destination,
            |key| {
                self.nodes
                    .get(key)
                    .map(|node| node.prerequisites.as_slice())
            },
            key_edges,
            |_| false,
        )?;
        Some(quote(items, self.overflow, |key| {
            self.nodes[key].remaining_cost
        }))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub technologies: Graph,
    pub civics: Graph,
}

impl View {
    pub fn track(&self, kind: ResearchKind) -> &Graph {
        match kind {
            ResearchKind::Technology => &self.technologies,
            ResearchKind::Civic => &self.civics,
        }
    }
}

/// Visit visible, reachable items one time, adding the lowest stable key
/// whenever all its prerequisites have been satisfied.
fn order<I: Copy + Ord, P: Copy, Edges: Iterator<Item = I>>(
    nodes: &BTreeMap<I, P>,
    edges: impl Fn(P) -> Edges,
    completed: impl Fn(I) -> bool,
) -> Vec<I> {
    let mut prerequisites_left = BTreeMap::new();
    let mut dependents: BTreeMap<I, Vec<I>> = BTreeMap::new();
    let mut ready = BTreeSet::new();
    for (&key, &prerequisites) in nodes {
        let mut count = 0usize;
        for prerequisite in edges(prerequisites) {
            if completed(prerequisite) {
                continue;
            }
            dependents.entry(prerequisite).or_default().push(key);
            count += 1;
        }
        prerequisites_left.insert(key, count);
        if count == 0 {
            ready.insert(key);
        }
    }

    let mut ordered = Vec::with_capacity(nodes.len());
    while let Some(key) = ready.pop_first() {
        ordered.push(key);
        for dependent in dependents.remove(&key).into_iter().flatten() {
            let count = prerequisites_left
                .get_mut(&dependent)
                .expect("known dependent");
            *count -= 1;
            if *count == 0 {
                ready.insert(dependent);
            }
        }
    }
    ordered
}

/// Resolve the destination's mandatory unfinished prerequisite closure.
fn required_order<I: Copy + Ord, P: Copy, Edges: Iterator<Item = I>>(
    destination: I,
    prerequisites: impl Fn(I) -> Option<P>,
    edges: impl Fn(P) -> Edges,
    completed: impl Fn(I) -> bool,
) -> Option<Vec<I>> {
    if completed(destination) {
        return None;
    }
    let mut pending = vec![destination];
    let mut nodes = BTreeMap::new();
    while let Some(key) = pending.pop() {
        if nodes.contains_key(&key) {
            continue;
        }
        let parents = prerequisites(key)?;
        pending.extend(edges(parents).filter(|&parent| !completed(parent)));
        nodes.insert(key, parents);
    }
    let ordered = order(&nodes, edges, completed);
    (ordered.len() == nodes.len()).then_some(ordered)
}

fn key_edges(prerequisites: &[Key]) -> impl Iterator<Item = &str> {
    prerequisites.iter().map(String::as_str)
}

fn disclosed_prerequisites<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    player: &Player,
    kind: ResearchKind,
    key: &str,
) -> Option<&'a [Key]> {
    if !layout::revealed(rules, game, kind, player, key) {
        return None;
    }
    Some(layout::resolve(rules, game, kind, key)?.prerequisites)
}

fn ordered_items<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    player: &Player,
    kind: ResearchKind,
    destination: &'a str,
) -> Option<Vec<&'a str>> {
    required_order(
        destination,
        |key| disclosed_prerequisites(rules, game, player, kind, key),
        key_edges,
        |key| kind.completed(player, key),
    )
}

pub(super) fn next_item<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    player: &Player,
    kind: ResearchKind,
    destination: &'a str,
) -> Option<&'a str> {
    ordered_items(rules, game, player, kind, destination)?
        .into_iter()
        .next()
}

/// Quote a destination using current prices, investments, and banked income.
pub fn plan(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    kind: ResearchKind,
    destination: &str,
) -> Option<Plan> {
    let items = ordered_items(rules, game, player, kind, destination)?;
    Some(quote(items, kind.track(player).overflow, |key| {
        item_cost(rules, game, player, kind, key)
    }))
}

fn item_cost(rules: &Ruleset, game: &Game, player: &Player, kind: ResearchKind, key: &str) -> i32 {
    let cost = full_cost(rules, game, kind, key).expect("known plan item");
    remaining_at_price(player, kind, key, cost)
}

fn quote(items: Vec<&str>, overflow: i32, cost: impl Fn(&str) -> i32) -> Plan {
    let steps: Vec<_> = items
        .into_iter()
        .map(|key| Step {
            key: key.into(),
            remaining_cost: cost(key),
        })
        .collect();
    let remaining_cost: i64 = steps
        .iter()
        .map(|step| i64::from(step.remaining_cost))
        .sum();
    Plan {
        steps,
        remaining_ordinary_cost: (remaining_cost - i64::from(overflow)).max(0),
    }
}

pub fn observe(rules: &Ruleset, game: &Game, player: &Player) -> View {
    View {
        technologies: observe_track(rules, game, player, ResearchKind::Technology),
        civics: observe_track(rules, game, player, ResearchKind::Civic),
    }
}

/// Research definitions and persisted Future Era overlays for an exclusive decision session.
/// Prices, completion, boosts, and visibility still come from the current game.
pub(crate) struct Compiled {
    technologies: IndexedTrack<TechnologyId>,
    civics: IndexedTrack<CivicId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct TechnologyId(usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CivicId(usize);

impl Id for TechnologyId {
    fn from_index(index: usize) -> Self {
        Self(index)
    }

    fn index(self) -> usize {
        self.0
    }
}

impl Id for CivicId {
    fn from_index(index: usize) -> Self {
        Self(index)
    }

    fn index(self) -> usize {
        self.0
    }
}

struct IndexedTrack<I> {
    kind: ResearchKind,
    keys: Vec<Key>,
    nodes: Vec<Option<IndexedNode<I>>>,
    dependents: Vec<Vec<I>>,
}

struct IndexedNode<I> {
    era: Era,
    base_cost: i32,
    future: bool,
    prerequisites: Vec<Result<I, Key>>,
}

impl Compiled {
    pub(crate) fn new(rules: &Ruleset, game: &Game) -> Self {
        Self {
            technologies: IndexedTrack::new(rules, game, ResearchKind::Technology),
            civics: IndexedTrack::new(rules, game, ResearchKind::Civic),
        }
    }

    pub(super) fn next_item(
        &self,
        player: &Player,
        kind: ResearchKind,
        destination: &str,
    ) -> Option<&str> {
        match kind {
            ResearchKind::Technology => self.technologies.next_item(player, destination),
            ResearchKind::Civic => self.civics.next_item(player, destination),
        }
    }

    pub(crate) fn observe(&self, game: &Game, player: &Player) -> View {
        View {
            technologies: self.technologies.observe(game, player),
            civics: self.civics.observe(game, player),
        }
    }
}

type Edge<'a, I> = Result<I, &'a str>;

fn indexed_edges<I: Copy>(prerequisites: &[Result<I, Key>]) -> impl Iterator<Item = Edge<'_, I>> {
    prerequisites
        .iter()
        .map(|edge| edge.as_ref().copied().map_err(String::as_str))
}

impl<I: Id> IndexedTrack<I> {
    fn new(rules: &Ruleset, game: &Game, kind: ResearchKind) -> Self {
        let definitions = kind.definitions(rules);
        // The lexical key order defines ready-node priority, independently of
        // the definition order used to generate Future Era cost groups.
        let keys: Vec<_> = definitions.keys().cloned().collect();
        let mut dependents = vec![Vec::new(); keys.len()];
        let nodes = definitions
            .iter()
            .enumerate()
            .map(|(index, (key, definition))| {
                let node = layout::resolve_definition(rules, game, kind, key, definition)?;
                let prerequisites = node
                    .prerequisites
                    .iter()
                    .map(|parent| match keys.binary_search(parent) {
                        Ok(parent) => {
                            dependents[parent].push(I::from_index(index));
                            Ok(I::from_index(parent))
                        }
                        Err(_) => Err(parent.clone()),
                    })
                    .collect();
                Some(IndexedNode {
                    era: definition.era,
                    base_cost: node.cost,
                    future: node.layer.is_some(),
                    prerequisites,
                })
            })
            .collect();
        Self {
            kind,
            keys,
            nodes,
            dependents,
        }
    }

    fn key<'a>(&'a self, edge: Edge<'a, I>) -> &'a str {
        match edge {
            Ok(id) => &self.keys[id.index()],
            Err(key) => key,
        }
    }

    fn next_item(&self, player: &Player, destination: &str) -> Option<&str> {
        let destination = I::from_index(
            self.keys
                .binary_search_by_key(&destination, String::as_str)
                .ok()?,
        );
        let completed = |edge| self.kind.completed(player, self.key(edge));
        required_order(
            Ok(destination),
            |edge| {
                let id = edge.ok()?;
                let node = self.nodes[id.index()].as_ref()?;
                (!node.future
                    || self.kind.boosted(player, self.key(edge))
                    || indexed_edges(&node.prerequisites).all(completed))
                .then_some(node.prerequisites.as_slice())
            },
            indexed_edges,
            completed,
        )?
        .first()
        .map(|&edge| self.key(edge))
    }

    fn observe(&self, game: &Game, player: &Player) -> Graph {
        let completed: Vec<_> = self
            .keys
            .iter()
            .map(|key| self.kind.completed(player, key))
            .collect();
        let unfinished = |edge| match edge {
            Ok(id) => !completed[I::index(id)],
            Err(key) => !self.kind.completed(player, key),
        };
        let mut ready = Vec::new();
        let mut prerequisites_left: Vec<_> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let node = node.as_ref().filter(|_| !completed[index])?;
                let count = indexed_edges(&node.prerequisites)
                    .filter(|&edge| unfinished(edge))
                    .count();
                if count == 0 {
                    ready.push(index);
                } else if node.future && !self.kind.boosted(player, &self.keys[index]) {
                    return None;
                }
                Some(count)
            })
            .collect();
        while let Some(index) = ready.pop() {
            for &dependent in &self.dependents[index] {
                if let Some(count) = &mut prerequisites_left[dependent.index()] {
                    *count -= 1;
                    if *count == 0 {
                        ready.push(dependent.index());
                    }
                }
            }
        }

        let track = self.kind.track(player);
        let nodes = prerequisites_left
            .into_iter()
            .enumerate()
            .filter(|&(_, count)| count == Some(0))
            .map(|(index, _)| {
                let key = &self.keys[index];
                let node = self.nodes[index].as_ref().expect("reachable node");
                let price = price_from_base(game, node.era, node.base_cost);
                let prerequisites = indexed_edges(&node.prerequisites)
                    .filter(|&edge| unfinished(edge))
                    .map(|edge| self.key(edge).into())
                    .collect();
                (
                    key.clone(),
                    Node {
                        remaining_cost: track.unpaid_at_price(key, price),
                        prerequisites,
                    },
                )
            })
            .collect();
        Graph {
            nodes,
            overflow: track.overflow,
        }
    }
}

struct DisclosedNode<'a> {
    key: &'a str,
    era: Era,
    base_cost: i32,
    prerequisites: Vec<Key>,
}

fn observe_track(rules: &Ruleset, game: &Game, player: &Player, kind: ResearchKind) -> Graph {
    let disclosed: Vec<_> = kind
        .definitions(rules)
        .iter()
        .filter(|(key, _)| !kind.completed(player, key))
        .filter_map(|(key, definition)| {
            let node = layout::resolve_definition(rules, game, kind, key, definition)?;
            let mut unfinished = node
                .prerequisites
                .iter()
                .filter(|parent| !kind.completed(player, parent));
            let prerequisites = if node.layer.is_some() && !kind.boosted(player, key) {
                // An unfinished Future Era node without a boost is revealed
                // only after all its prerequisites have been completed.
                if unfinished.next().is_some() {
                    return None;
                }
                Vec::new()
            } else {
                unfinished.cloned().collect()
            };
            Some(DisclosedNode {
                key,
                era: definition.era,
                base_cost: node.cost,
                prerequisites,
            })
        })
        .collect();

    // Observation needs only reachability. Keep the definitions' key order
    // for lookups and let ready nodes satisfy their dependents in any order.
    let mut prerequisites_left: Vec<_> = disclosed
        .iter()
        .map(|node| node.prerequisites.len())
        .collect();
    let mut dependents = vec![Vec::new(); disclosed.len()];
    let mut ready = Vec::new();
    for (index, node) in disclosed.iter().enumerate() {
        if node.prerequisites.is_empty() {
            ready.push(index);
        }
        for prerequisite in &node.prerequisites {
            // An unfinished hidden or undefined prerequisite never clears.
            if let Ok(parent) = disclosed.binary_search_by_key(&prerequisite.as_str(), |n| n.key) {
                dependents[parent].push(index);
            }
        }
    }
    while let Some(index) = ready.pop() {
        for &dependent in &dependents[index] {
            prerequisites_left[dependent] -= 1;
            if prerequisites_left[dependent] == 0 {
                ready.push(dependent);
            }
        }
    }

    let track = kind.track(player);
    let nodes = disclosed
        .into_iter()
        .zip(prerequisites_left)
        .filter(|(_, count)| *count == 0)
        .map(|(node, _)| {
            let price = price_from_base(game, node.era, node.base_cost);
            (
                node.key.into(),
                Node {
                    remaining_cost: track.unpaid_at_price(node.key, price),
                    prerequisites: node.prerequisites,
                },
            )
        })
        .collect();
    Graph {
        nodes,
        overflow: track.overflow,
    }
}
