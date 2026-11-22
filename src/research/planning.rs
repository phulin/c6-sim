//! Deterministic plans from a player's disclosed Technology and Civics Trees.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{ResearchKind, full_cost, layout, remaining_at_price};
use crate::{
    model::{Game, Key, Player},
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
    let track = |kind: ResearchKind| {
        let completed = |key: &str| kind.completed(player, key);
        let disclosed: BTreeMap<_, _> = kind
            .definitions(rules)
            .keys()
            .filter(|key| !completed(key))
            .filter_map(|key| {
                Some((
                    key.as_str(),
                    disclosed_prerequisites(rules, game, player, kind, key)?,
                ))
            })
            .collect();
        let nodes = order(&disclosed, completed)
            .into_iter()
            .map(|key| {
                (
                    key.into(),
                    Node {
                        remaining_cost: item_cost(rules, game, player, kind, key),
                        prerequisites: disclosed[key]
                            .iter()
                            .filter(|parent| !completed(parent))
                            .cloned()
                            .collect(),
                    },
                )
            })
            .collect();
        Graph {
            nodes,
            overflow: kind.track(player).overflow,
        }
    };
    View {
        technologies: track(ResearchKind::Technology),
        civics: track(ResearchKind::Civic),
    }
}
