//! Seeded Future Era cost groups and prerequisites.
use super::{ResearchKey, ResearchKind};
use crate::{
    model::{Era, Game, Player},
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
    /// The member order is the research definition order for cost draws and edge draws.
    pub members: Vec<RandomCostNode>,
    /// The fixed-cost group before the first generated group, in definition order.
    pub entry_prerequisites: Vec<ResearchKey>,
    /// Fixed-cost nodes included in prerequisite generation.
    pub terminals: Vec<ResearchKey>,
    /// A random cost group is eligible while its current size is at most this value.
    pub max_existing_group_size: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RandomCostNode {
    pub key: ResearchKey,
    /// Costs in fixed-point hundredths, in draw order.
    pub cost_groups: Vec<i32>,
}

impl TrackConfig {
    pub fn contains(&self, key: &ResearchKey) -> bool {
        self.members.iter().any(|member| &member.key == key)
            || self.terminals.iter().any(|terminal| terminal == key)
    }
}
impl Config {
    pub fn track(&self, kind: ResearchKind) -> Option<&TrackConfig> {
        match kind {
            ResearchKind::Technology => self.technologies.as_ref(),
            ResearchKind::Civic => self.civics.as_ref(),
        }
    }
    pub fn contains(&self, kind: ResearchKind, key: &ResearchKey) -> bool {
        self.track(kind).is_some_and(|c| c.contains(key))
    }
}
/// Authoritative generated facts are serialized in Game, never re-created on load.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub technologies: BTreeMap<ResearchKey, Node>,
    pub civics: BTreeMap<ResearchKey, Node>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub layer: u8,
    pub cost: i32,
    pub prerequisites: Vec<ResearchKey>,
}
impl Layout {
    pub fn track(&self, kind: ResearchKind) -> &BTreeMap<ResearchKey, Node> {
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
    pub prerequisites: &'a [ResearchKey],
    pub layer: Option<u8>,
}
pub fn resolve<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    kind: ResearchKind,
    key: &ResearchKey,
) -> Option<Resolved<'a>> {
    let definition = kind.definitions(rules).get(key)?;
    resolve_definition(rules, game, kind, key, definition)
}

pub(super) fn resolve_definition<'a>(
    rules: &Ruleset,
    game: &'a Game,
    kind: ResearchKind,
    key: &ResearchKey,
    definition: &'a ResearchDef,
) -> Option<Resolved<'a>> {
    if key.kind() != kind {
        return None;
    }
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

/// The native ratio is truncated to eight fractional bits before taking its ceiling.
fn prerequisite_count_bound(previous: usize, current: usize) -> u32 {
    ((previous * 256 / current).div_ceil(256)) as u32
}

fn draw_prerequisites(
    parents: &[&ResearchKey],
    weights: &mut [u32],
    bound: u32,
    rng: &mut Rng,
) -> Vec<ResearchKey> {
    let mut result = BTreeSet::new();
    let count = parents
        .len()
        .min(1 + rng.below(bound).unwrap_or(0) as usize);
    for _ in 0..count {
        let mut roll = rng
            .below(weights.iter().sum())
            .expect("nonempty prerequisite pool");
        for (index, weight) in weights.iter_mut().enumerate() {
            if roll < *weight {
                *weight = 1;
                result.insert(*parents[index]);
                break;
            }
            roll -= *weight;
        }
    }
    result.into_iter().collect()
}

fn cost_group_eligible(group_size: usize, config: &TrackConfig) -> bool {
    group_size <= config.max_existing_group_size
}

/// Draw civic costs and edges, then technology costs and edges. Cost assignments
/// visit members in definition order. Each occupied group shares a fresh weighted
/// candidate pool from the nearest occupied cheaper group.
pub fn generate(rules: &Ruleset, rng: &mut Rng) -> Result<Layout, String> {
    validate_config(rules)?;
    let mut layout = Layout::default();
    for kind in [ResearchKind::Civic, ResearchKind::Technology] {
        let Some(config) = rules.future_layout.track(kind) else {
            continue;
        };
        let defs = kind.definitions(rules);
        let mut groups = BTreeMap::<i32, Vec<&ResearchKey>>::new();
        for member in &config.members {
            let Some(def) = defs.get(&member.key) else {
                continue;
            };
            let eligible: Vec<_> = member
                .cost_groups
                .iter()
                .copied()
                .filter(|cost| cost_group_eligible(groups.get(cost).map_or(0, Vec::len), config))
                .collect();
            let cost = rng
                .below(eligible.len() as u32)
                .map_or(def.cost, |index| eligible[index as usize]);
            groups.entry(cost).or_default().push(&member.key);
        }
        for terminal in &config.terminals {
            if let Some(definition) = defs.get(terminal) {
                groups.entry(definition.cost).or_default().push(terminal);
            }
        }
        let mut parents: Vec<_> = config.entry_prerequisites.iter().collect();
        let mut nodes = BTreeMap::new();
        for (layer, (cost, children)) in groups.into_iter().enumerate() {
            let mut weights = vec![100; parents.len()];
            let bound = prerequisite_count_bound(parents.len(), children.len());
            for key in &children {
                let prerequisites = draw_prerequisites(&parents, &mut weights, bound, rng);
                nodes.insert(
                    **key,
                    Node {
                        layer: layer as u8,
                        cost,
                        prerequisites,
                    },
                );
            }
            parents = children;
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
        let Some(config) = rules.future_layout.track(kind) else {
            continue;
        };
        let defs = kind.definitions(rules);
        let keys: Vec<_> = config
            .members
            .iter()
            .map(|member| &member.key)
            .chain(&config.terminals)
            .collect();
        let entry: BTreeSet<_> = config.entry_prerequisites.iter().collect();
        let generated: BTreeSet<_> = keys.iter().copied().collect();
        if keys.iter().chain(&entry).any(|key| key.kind() != kind)
            || keys.len() > 128
            || generated.len() != keys.len()
            || entry.is_empty()
            || entry.len() > 128
            || entry.len() != config.entry_prerequisites.len()
            || !generated.is_disjoint(&entry)
            || entry.iter().any(|key| !defs.contains_key(*key))
            || config.members.iter().any(|member| {
                member.cost_groups.len() > 128
                    || member.cost_groups.iter().any(|&cost| cost <= 0)
                    || member.cost_groups.iter().collect::<BTreeSet<_>>().len()
                        != member.cost_groups.len()
            })
        {
            return Err("invalid Future layout configuration".into());
        }
        let entry_cost = defs[&config.entry_prerequisites[0]].cost;
        if entry.iter().any(|key| defs[*key].cost != entry_cost)
            || config
                .members
                .iter()
                .any(|member| member.cost_groups.iter().any(|&cost| cost <= entry_cost))
            || keys
                .into_iter()
                .filter_map(|key| defs.get(key))
                .any(|def| def.cost <= 0 || def.era != Era::Future)
        {
            return Err("invalid Future layout member or entry costs".into());
        }
    }
    Ok(())
}

/// Validate persisted facts directly without consuming randomness.
pub fn validate(rules: &Ruleset, game: &Game) -> Result<(), String> {
    validate_config(rules)?;
    for kind in ResearchKind::ALL {
        let nodes = game.research_layout.track(kind);
        let Some(config) = rules.future_layout.track(kind) else {
            if !nodes.is_empty() {
                return Err("unexpected Future layout".into());
            }
            continue;
        };
        let defs = kind.definitions(rules);
        let expected: BTreeSet<_> = config
            .members
            .iter()
            .map(|member| &member.key)
            .chain(&config.terminals)
            .filter(|key| defs.contains_key(*key))
            .collect();
        if nodes.keys().collect::<BTreeSet<_>>() != expected {
            return Err("Future layout membership mismatch".into());
        }
        let mut group_sizes = BTreeMap::<i32, usize>::new();
        for member in &config.members {
            let Some(node) = nodes.get(&member.key) else {
                continue;
            };
            let mut eligible = member
                .cost_groups
                .iter()
                .copied()
                .filter(|cost| {
                    cost_group_eligible(group_sizes.get(cost).copied().unwrap_or(0), config)
                })
                .peekable();
            let valid = if eligible.peek().is_some() {
                eligible.any(|cost| cost == node.cost)
            } else {
                node.cost == defs[&member.key].cost
            };
            if !valid {
                return Err("invalid Future layout member cost".into());
            }
            *group_sizes.entry(node.cost).or_default() += 1;
        }
        for key in &config.terminals {
            if let Some(node) = nodes.get(key)
                && node.cost != defs[key].cost
            {
                return Err("invalid Future layout terminal cost".into());
            }
        }
        let mut groups = BTreeMap::<i32, BTreeSet<&ResearchKey>>::new();
        for (key, node) in nodes {
            groups.entry(node.cost).or_default().insert(key);
        }
        let mut parents: BTreeSet<_> = config.entry_prerequisites.iter().collect();
        for (layer, children) in groups.into_values().enumerate() {
            let max_parents = parents
                .len()
                .min(prerequisite_count_bound(parents.len(), children.len()).max(1) as usize);
            for &key in &children {
                let node = &nodes[key];
                if usize::from(node.layer) != layer
                    || node.prerequisites.is_empty()
                    || node.prerequisites.len() > max_parents
                    || node.prerequisites.windows(2).any(|w| w[0] >= w[1])
                    || node
                        .prerequisites
                        .iter()
                        .any(|parent| !parents.contains(parent))
                {
                    return Err("invalid Future prerequisite or cost group".into());
                }
            }
            parents = children;
        }
    }
    for kind in ResearchKind::ALL {
        const INVALID_GRAPH: &str = "research graph has a cycle or missing prerequisite";
        let definitions: Vec<_> = kind.definitions(rules).iter().collect();
        let mut prerequisites_left = Vec::with_capacity(definitions.len());
        let mut dependents = vec![Vec::new(); definitions.len()];
        let mut ready = Vec::new();
        for (index, &(key, definition)) in definitions.iter().enumerate() {
            let node =
                resolve_definition(rules, game, kind, key, definition).ok_or(INVALID_GRAPH)?;
            prerequisites_left.push(node.prerequisites.len());
            if node.prerequisites.is_empty() {
                ready.push(index);
            }
            for parent in node.prerequisites {
                let parent = definitions
                    .binary_search_by_key(&parent, |&(key, _)| key)
                    .map_err(|_| INVALID_GRAPH)?;
                dependents[parent].push(index);
            }
        }
        let mut visited = 0;
        while let Some(node) = ready.pop() {
            visited += 1;
            for &dependent in &dependents[node] {
                prerequisites_left[dependent] -= 1;
                if prerequisites_left[dependent] == 0 {
                    ready.push(dependent);
                }
            }
        }
        if visited != definitions.len() {
            return Err(INVALID_GRAPH.into());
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
    key: &ResearchKey,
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
    pub prerequisites: Vec<ResearchKey>,
    pub hidden_prerequisites: usize,
    pub available: bool,
}
pub(crate) fn disclosed_node(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    kind: ResearchKind,
    key: &ResearchKey,
) -> Option<NodeView> {
    let resolved = resolve(rules, game, kind, key)?;
    let layer = resolved.layer?;
    if !revealed(rules, game, kind, player, key) {
        return None;
    }

    let cost = super::full_cost(rules, game, kind, key)?;
    let prerequisites: Vec<_> = resolved
        .prerequisites
        .iter()
        .filter(|p| revealed(rules, game, kind, player, p))
        .copied()
        .collect();
    Some(NodeView {
        layer,
        base_cost: resolved.cost,
        cost,
        remaining_cost: super::remaining_at_price(player, kind, key, cost),
        hidden_prerequisites: resolved.prerequisites.len() - prerequisites.len(),
        prerequisites,
        available: kind.available(rules, game, player, key),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::research::membership::TechnologyId;

    #[test]
    fn shared_weights_still_allow_duplicate_draws() {
        let keys = [
            ResearchKey::Technology(TechnologyId::Archery),
            ResearchKey::Technology(TechnologyId::Astrology),
        ];
        let parents = [&keys[0], &keys[1]];
        let mut rng = Rng::new(486);
        let mut expected = rng.clone();
        let mut weights = [100, 100];
        // Two draws of b produce one edge, while b remains eligible at weight one.
        assert_eq!(
            draw_prerequisites(&parents, &mut weights, 2, &mut rng),
            [keys[1]]
        );
        assert_eq!(weights, [100, 1]);
        assert_eq!(expected.below(2), Some(1));
        expected.below(200);
        expected.below(101);
        assert_eq!(rng, expected);
        // The second sibling still uses the lowered weight for b.
        assert_eq!(
            draw_prerequisites(&parents, &mut weights, 2, &mut rng),
            keys
        );
        assert_eq!(weights, [1, 1]);
    }

    #[test]
    fn validation_rejects_research_cycles_and_missing_prerequisites() {
        let mut rules = Ruleset::stock();
        let game = crate::setup::new_game(&rules, crate::setup::GameConfig::default()).unwrap();
        validate(&rules, &game).unwrap();

        let missing = ResearchKey::Technology(TechnologyId::Archery);
        rules.technologies.remove(&missing);
        for key in [ResearchKey::Technology(TechnologyId::Writing), missing] {
            rules
                .technologies
                .get_mut(&ResearchKey::Technology(TechnologyId::Pottery))
                .unwrap()
                .prerequisites = vec![key];
            assert_eq!(
                validate(&rules, &game).unwrap_err(),
                "research graph has a cycle or missing prerequisite"
            );
        }
    }
}
