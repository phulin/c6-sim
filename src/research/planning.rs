//! Deterministic plans from a player's disclosed Technology and Civics Trees.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{ResearchKind, full_cost, layout, price_from_base, remaining_at_price};
use crate::{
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
fn order<'a>(
    nodes: &BTreeMap<&'a str, &'a [Key]>,
    completed: impl Fn(&str) -> bool,
) -> Vec<&'a str> {
    let mut prerequisites_left = BTreeMap::new();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut ready = BTreeSet::new();
    for (&key, &prerequisites) in nodes {
        let mut count = 0usize;
        for prerequisite in prerequisites {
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
        for dependent in dependents.remove(key).into_iter().flatten() {
            let count = prerequisites_left
                .get_mut(dependent)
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
fn required_order<'a>(
    destination: &'a str,
    prerequisites: impl Fn(&str) -> Option<&'a [Key]>,
    completed: impl Fn(&str) -> bool,
) -> Option<Vec<&'a str>> {
    if completed(destination) {
        return None;
    }
    let mut pending = vec![destination];
    let mut nodes = BTreeMap::new();
    while let Some(key) = pending.pop() {
        if nodes.contains_key(key) {
            continue;
        }
        let parents = prerequisites(key)?;
        pending.extend(
            parents
                .iter()
                .map(String::as_str)
                .filter(|parent| !completed(parent)),
        );
        nodes.insert(key, parents);
    }
    let ordered = order(&nodes, completed);
    (ordered.len() == nodes.len()).then_some(ordered)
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
