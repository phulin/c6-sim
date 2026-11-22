//! Per-game Future Era facts. This is a documented public-rule approximation,
//! not a reconstruction of Civilization VI's unpublished randomization algorithm.
use super::ResearchKind;
use crate::{
    model::{Era, Game, Key, Player},
    rng::Rng,
    rules::{ResearchDef, Ruleset},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Explicit opt-in membership; unrelated/custom definitions keep their own graph.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub technologies: Option<TrackConfig>,
    pub civics: Option<TrackConfig>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackConfig {
    pub members: BTreeSet<Key>,
    pub entry_prerequisites: BTreeSet<Key>,
    /// Fixed final sequence, e.g. Offworld Mission followed by Future Tech.
    pub terminals: Vec<Key>,
    /// Added to each definition's base cost for the second ordinary layer.
    pub second_layer_cost: i32,
}
impl Config {
    pub fn track(&self, kind: ResearchKind) -> Option<&TrackConfig> {
        match kind {
            ResearchKind::Technology => self.technologies.as_ref(),
            ResearchKind::Civic => self.civics.as_ref(),
        }
    }
    pub fn contains(&self, kind: ResearchKind, key: &str) -> bool {
        self.track(kind)
            .is_some_and(|c| c.members.contains(key) || c.terminals.iter().any(|k| k == key))
    }
}
/// Authoritative generated facts are serialized in Game, never re-created on load.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub technologies: BTreeMap<Key, Node>,
    pub civics: BTreeMap<Key, Node>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub layer: u8,
    pub cost: i32,
    pub prerequisites: Vec<Key>,
}
impl Layout {
    pub fn track(&self, kind: ResearchKind) -> &BTreeMap<Key, Node> {
        match kind {
            ResearchKind::Technology => &self.technologies,
            ResearchKind::Civic => &self.civics,
        }
    }
}
/// A single borrowed resolver for static and generated facts.
#[derive(Clone, Copy, Debug)]
pub struct Resolved<'a> {
    pub cost: i32,
    pub prerequisites: &'a [Key],
    pub layer: Option<u8>,
}
pub fn resolve<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    kind: ResearchKind,
    key: &str,
) -> Option<Resolved<'a>> {
    let definition = kind.definitions(rules).get(key)?;
    resolve_definition(rules, game, kind, key, definition)
}

pub(super) fn resolve_definition<'a>(
    rules: &Ruleset,
    game: &'a Game,
    kind: ResearchKind,
    key: &str,
    definition: &'a ResearchDef,
) -> Option<Resolved<'a>> {
    if rules.future_layout.contains(kind, key) {
        let n = game.research_layout.track(kind).get(key)?;
        Some(Resolved {
            cost: n.cost,
            prerequisites: &n.prerequisites,
            layer: Some(n.layer),
        })
    } else {
        Some(Resolved {
            cost: definition.cost,
            prerequisites: &definition.prerequisites,
            layer: None,
        })
    }
}

fn subset(keys: &[Key], rng: &mut Rng) -> Vec<Key> {
    let mut result: Vec<_> = keys
        .iter()
        .filter(|_| rng.below(2) == Some(1))
        .cloned()
        .collect();
    if result.is_empty() && !keys.is_empty() {
        result.push(keys[rng.below(keys.len() as u32).unwrap() as usize].clone());
    }
    result.sort();
    result
}
/// Draw order: technology then civic; stable sorted membership, Fisher-Yates,
/// layer split, then predecessor subsets in shuffled node order. Setup calls this
/// after existing world/start/NPC generation, using only the gameplay stream.
pub fn generate(rules: &Ruleset, rng: &mut Rng) -> Result<Layout, String> {
    validate_config(rules)?;
    let mut layout = Layout::default();
    for kind in ResearchKind::ALL {
        let Some(c) = rules.future_layout.track(kind) else {
            continue;
        };
        let defs = kind.definitions(rules);
        let mut members: Vec<_> = c
            .members
            .iter()
            .filter(|k| defs.contains_key(*k))
            .cloned()
            .collect();
        for i in (1..members.len()).rev() {
            let j = rng.below((i + 1) as u32).unwrap() as usize;
            members.swap(i, j);
        }
        let split = if members.len() > 1 {
            1 + rng.below((members.len() - 1) as u32).unwrap() as usize
        } else {
            members.len()
        };
        let roots = &members[..split];
        let anchors: Vec<_> = c.entry_prerequisites.iter().cloned().collect();
        let mut nodes = BTreeMap::new();
        for (i, key) in members.iter().enumerate() {
            let layer = u8::from(i >= split);
            nodes.insert(
                key.clone(),
                Node {
                    layer,
                    cost: defs[key].cost + i32::from(layer) * c.second_layer_cost,
                    prerequisites: subset(if layer == 0 { &anchors } else { roots }, rng),
                },
            );
        }
        let mut predecessors = if split < members.len() {
            members[split..].to_vec()
        } else {
            members.clone()
        };
        predecessors.sort();
        let first_terminal_layer = if split < members.len() { 2u8 } else { 1u8 };
        for (layer, key) in
            (first_terminal_layer..).zip(c.terminals.iter().filter(|k| defs.contains_key(*k)))
        {
            nodes.insert(
                key.clone(),
                Node {
                    layer,
                    cost: defs[key].cost,
                    prerequisites: subset(
                        if predecessors.is_empty() {
                            &anchors
                        } else {
                            &predecessors
                        },
                        rng,
                    ),
                },
            );
            predecessors = vec![key.clone()];
        }
        match kind {
            ResearchKind::Technology => layout.technologies = nodes,
            ResearchKind::Civic => layout.civics = nodes,
        }
    }
    Ok(layout)
}

pub fn validate_config(rules: &Ruleset) -> Result<(), String> {
    for kind in ResearchKind::ALL {
        let Some(c) = rules.future_layout.track(kind) else {
            continue;
        };
        let defs = kind.definitions(rules);
        let terminals: BTreeSet<_> = c.terminals.iter().collect();
        if c.members.len() > 128
            || c.terminals.len() > 8
            || terminals.len() != c.terminals.len()
            || c.members.iter().any(|k| terminals.contains(k))
            || c.second_layer_cost < 0
            || c.entry_prerequisites.is_empty()
            || c.entry_prerequisites.len() > 128
            || c.entry_prerequisites
                .iter()
                .any(|k| !defs.contains_key(k) || rules.future_layout.contains(kind, k))
        {
            return Err("invalid Future layout configuration".into());
        }
        for key in c.members.iter().chain(c.terminals.iter()) {
            if let Some(d) = defs.get(key)
                && (d.era != Era::Future
                    || d.cost <= 0
                    || d.cost.checked_add(c.second_layer_cost).is_none())
            {
                return Err("invalid Future layout member definition".into());
            }
        }
    }
    Ok(())
}
/// Validate persisted facts directly; never sample RNG or regenerate a graph.
pub fn validate(rules: &Ruleset, game: &Game) -> Result<(), String> {
    validate_config(rules)?;
    for kind in ResearchKind::ALL {
        let nodes = game.research_layout.track(kind);
        let Some(c) = rules.future_layout.track(kind) else {
            if !nodes.is_empty() {
                return Err("unexpected Future layout".into());
            }
            continue;
        };
        let defs = kind.definitions(rules);
        let expected: BTreeSet<_> = c
            .members
            .iter()
            .chain(&c.terminals)
            .filter(|k| defs.contains_key(*k))
            .collect();
        if nodes.keys().collect::<BTreeSet<_>>() != expected {
            return Err("Future layout membership mismatch".into());
        }
        let members: Vec<_> = c.members.iter().filter(|k| defs.contains_key(*k)).collect();
        if !members.is_empty() && !members.iter().any(|k| nodes[*k].layer == 0) {
            return Err("Future layout has no entry layer".into());
        }
        if members.len() > 1 && !members.iter().any(|k| nodes[*k].layer == 1) {
            return Err("Future layout has no second layer".into());
        }
        let max_member_layer = members.iter().map(|k| nodes[*k].layer).max();
        let mut previous_terminal: Option<&Key> = None;
        let mut terminal_layer = match max_member_layer {
            Some(l) => l.checked_add(1).ok_or("invalid Future layer")?,
            None => 1,
        };
        for key in c.terminals.iter().filter(|k| defs.contains_key(*k)) {
            let n = &nodes[key];
            if n.layer != terminal_layer
                || n.cost != defs[key].cost
                || previous_terminal.is_some_and(|p| n.prerequisites != [p.clone()])
            {
                return Err("invalid Future terminal".into());
            }
            previous_terminal = Some(key);
            terminal_layer = terminal_layer
                .checked_add(1)
                .ok_or("invalid Future terminal layer")?;
        }
        for (key, n) in nodes {
            let ordinary = c.members.contains(key);
            if n.prerequisites.is_empty()
                || n.prerequisites.windows(2).any(|w| w[0] >= w[1])
                || (ordinary
                    && (n.layer > 1
                        || n.cost != defs[key].cost + i32::from(n.layer) * c.second_layer_cost))
            {
                return Err("invalid Future layout node".into());
            }
            for p in &n.prerequisites {
                let valid = if n.layer == 0 || (members.is_empty() && n.layer == 1) {
                    c.entry_prerequisites.contains(p)
                } else {
                    nodes
                        .get(p)
                        .is_some_and(|parent| parent.layer.checked_add(1) == Some(n.layer))
                };
                if !valid {
                    return Err("invalid Future prerequisite or layer".into());
                }
            }
        }
    }
    for kind in ResearchKind::ALL {
        let mut pending: BTreeSet<_> = kind.definitions(rules).keys().collect();
        let mut done: BTreeSet<&Key> = BTreeSet::new();
        while !pending.is_empty() {
            let ready: Vec<_> = pending
                .iter()
                .copied()
                .filter(|key| {
                    resolve(rules, game, kind, key)
                        .is_some_and(|n| n.prerequisites.iter().all(|p| done.contains(p)))
                })
                .collect();
            if ready.is_empty() {
                return Err("research graph has a cycle or missing prerequisite".into());
            }
            for key in ready {
                pending.remove(key);
                done.insert(key);
            }
        }
    }
    Ok(())
}

/// Identity and generated position become public when all prerequisites are
/// discovered, on a boost, or on direct discovery. Observation never consumes RNG.
pub fn revealed(
    rules: &Ruleset,
    game: &Game,
    kind: ResearchKind,
    player: &Player,
    key: &str,
) -> bool {
    !rules.future_layout.contains(kind, key)
        || kind.completed(player, key)
        || kind.boosted(player, key)
        || resolve(rules, game, kind, key)
            .is_some_and(|n| n.prerequisites.iter().all(|p| kind.completed(player, p)))
}
/// Do not leak identities/positions of still-hidden predecessors of boosted nodes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeView {
    pub layer: u8,
    pub base_cost: i32,
    pub cost: i32,
    pub remaining_cost: i32,
    pub prerequisites: Vec<Key>,
    pub hidden_prerequisites: usize,
    pub available: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub technologies: BTreeMap<Key, NodeView>,
    pub civics: BTreeMap<Key, NodeView>,
}
pub fn observe(rules: &Ruleset, game: &Game, player: &Player) -> View {
    let mut view = View::default();
    for kind in ResearchKind::ALL {
        let target = match kind {
            ResearchKind::Technology => &mut view.technologies,
            ResearchKind::Civic => &mut view.civics,
        };
        for (key, n) in game.research_layout.track(kind) {
            if !revealed(rules, game, kind, player, key) {
                continue;
            }
            let prerequisites: Vec<_> = n
                .prerequisites
                .iter()
                .filter(|p| revealed(rules, game, kind, player, p))
                .cloned()
                .collect();
            target.insert(
                key.clone(),
                NodeView {
                    layer: n.layer,
                    base_cost: n.cost,
                    cost: super::full_cost(rules, game, kind, key).expect("known layout node"),
                    remaining_cost: super::remaining_at_price(
                        player,
                        kind,
                        key,
                        super::full_cost(rules, game, kind, key).expect("known layout node"),
                    ),
                    hidden_prerequisites: n.prerequisites.len() - prerequisites.len(),
                    prerequisites,
                    available: kind.available(rules, game, player, key),
                },
            );
        }
    }
    view
}
