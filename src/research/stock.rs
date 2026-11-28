//! Prerequisite vector ordering for the ordinary Gathering Storm trees.

use super::{ResearchKey, ResearchKind, layout};
use crate::{
    model::{Era, Game},
    rules::Ruleset,
    standard_rules::definition_order,
};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Debug)]
pub(crate) struct Graphs {
    technologies: OnceLock<Option<Graph>>,
    civics: OnceLock<Option<Graph>>,
    config: layout::Config,
    layout: layout::Layout,
}

impl Graphs {
    fn new(rules: &Ruleset, game: &Game) -> Self {
        Self {
            technologies: OnceLock::new(),
            civics: OnceLock::new(),
            config: rules.future_layout.clone(),
            layout: game.research_layout.clone(),
        }
    }

    pub(super) fn get<'a>(rules: &Ruleset, game: &'a Game) -> Cow<'a, Self> {
        match &game.systems.research_graphs {
            Some(graphs)
                if graphs.config == rules.future_layout
                    && graphs.layout == game.research_layout =>
            {
                Cow::Borrowed(graphs)
            }
            _ => Cow::Owned(Self::new(rules, game)),
        }
    }

    pub(super) fn shared(rules: &Ruleset, game: &Game) -> Arc<Self> {
        match Self::get(rules, game) {
            Cow::Borrowed(_) => Arc::clone(game.systems.research_graphs.as_ref().unwrap()),
            Cow::Owned(graphs) => Arc::new(graphs),
        }
    }

    pub(super) fn track(&self, kind: ResearchKind) -> Option<&Graph> {
        let graph = match kind {
            ResearchKind::Technology => &self.technologies,
            ResearchKind::Civic => &self.civics,
        };
        graph
            .get_or_init(|| Graph::new(&self.layout, kind))
            .as_ref()
    }
}

#[derive(Clone, Debug)]
pub(super) struct Graph {
    ids: BTreeMap<ResearchKey, usize>,
    keys: &'static [ResearchKey],
    base_costs: Vec<i32>,
    prerequisites: Vec<Vec<usize>>,
    paths: Vec<OnceLock<Vec<ResearchKey>>>,
}

impl Graph {
    fn new(layout: &layout::Layout, kind: ResearchKind) -> Option<Self> {
        let keys = match kind {
            ResearchKind::Technology => definition_order::TECHNOLOGIES,
            ResearchKind::Civic => definition_order::CIVICS,
        };
        let ids: BTreeMap<_, _> = keys
            .iter()
            .enumerate()
            .map(|(id, &key)| (key, id))
            .collect();
        let mut base_costs = vec![0; keys.len()];
        let mut dependents = vec![Vec::new(); keys.len()];
        let mut indegree = vec![0; keys.len()];
        // Authored changes fall back per route. The global sort still sees every
        // stock definition and each generated entry, regardless of disclosure.
        for &(key, _, era, base_cost, parents) in crate::standard_rules::stock_tree_rows(kind) {
            let id = ids[&key];
            let (cost, parents) = if era == Era::Future {
                let node = layout.track(kind).get(&key)?;
                (
                    node.cost,
                    node.prerequisites.iter().copied().collect::<Vec<_>>(),
                )
            } else {
                (base_cost * 100, parents.to_vec())
            };
            base_costs[id] = cost;
            indegree[id] = parents.len();
            for parent in parents {
                dependents[*ids.get(&parent)?].push(id);
            }
        }
        let mut work: Vec<_> = base_costs
            .iter()
            .enumerate()
            .map(|(id, &cost)| Candidate {
                id,
                score: if indegree[id] == 0 {
                    i32::MAX
                } else {
                    cost.max(1)
                },
            })
            .collect();

        // The graph is traversed even through owned nodes. Guard against cycles in
        // authored state before doing that traversal without a visited cutoff.
        let mut ready: Vec<_> = (0..keys.len()).filter(|&id| indegree[id] == 0).collect();
        let mut reached = 0;
        while let Some(id) = ready.pop() {
            reached += 1;
            for &child in &dependents[id] {
                indegree[child] -= 1;
                if indegree[child] == 0 {
                    ready.push(child);
                }
            }
        }
        if reached != keys.len() {
            return None;
        }

        let mut prerequisites = vec![Vec::new(); keys.len()];
        while !work.is_empty() {
            sort_candidates(&mut work);
            let parent = work.pop().expect("nonempty research work list");
            for &child in &dependents[parent.id] {
                prerequisites[child].push(parent.id);
            }
        }
        Some(Self {
            ids,
            keys,
            base_costs,
            prerequisites,
            paths: vec![OnceLock::new(); keys.len()],
        })
    }

    pub(super) fn matches_path(
        &self,
        rules: &Ruleset,
        game: &Game,
        kind: ResearchKind,
        items: &[ResearchKey],
    ) -> bool {
        items.iter().all(|&key| {
            let id = self.ids[&key];
            let parents = &self.prerequisites[id];
            layout::resolve(rules, game, kind, &key).is_some_and(|node| {
                node.cost == self.base_costs[id]
                    && node.prerequisites.len() == parents.len()
                    && parents.iter().all(|&id| {
                        node.prerequisites
                            .iter()
                            .any(|parent| *parent == self.keys[id])
                    })
            })
        })
    }

    pub(super) fn ordered_items(&self, destination: &ResearchKey) -> Option<&[ResearchKey]> {
        let id = *self.ids.get(destination)?;
        Some(self.paths[id].get_or_init(|| path(id, &self.prerequisites, self.keys)))
    }

    pub(super) fn changed_definitions(
        &self,
        rules: &Ruleset,
        game: &Game,
        kind: ResearchKind,
    ) -> Vec<ResearchKey> {
        self.keys
            .iter()
            .copied()
            .filter(|key| !self.matches_path(rules, game, kind, &[*key]))
            .collect()
    }
}

fn path(
    destination: usize,
    prerequisites: &[Vec<usize>],
    keys: &[ResearchKey],
) -> Vec<ResearchKey> {
    let mut layer = vec![destination];
    let mut next = Vec::new();
    let mut visited = vec![false; keys.len()];
    let mut order = Vec::new();
    while !layer.is_empty() {
        order.extend(layer.iter().rev().copied());
        visited.fill(false);
        // Traverse each breadth-first layer in reverse to keep the last
        // encounter of each node. Earlier duplicates would emit the same
        // prerequisites earlier in the next layer and cannot change its order.
        for &id in &layer {
            for &parent in prerequisites[id].iter().rev() {
                if !std::mem::replace(&mut visited[parent], true) {
                    next.push(parent);
                }
            }
        }
        layer.clear();
        std::mem::swap(&mut layer, &mut next);
    }
    visited.fill(false);
    order
        .into_iter()
        .rev()
        .filter_map(|id| (!std::mem::replace(&mut visited[id], true)).then_some(keys[id]))
        .collect()
}

#[derive(Clone, Copy)]
struct Candidate {
    id: usize,
    score: i32,
}

// Each extraction sorts the remaining, already-permuted work list. The
// partition swaps contribute to the order in which equal prices are removed.
fn sort_candidates(work: &mut [Candidate]) {
    partition_ranges(work, 2 * work.len().ilog2());
    for i in 1..work.len() {
        let candidate = work[i];
        let mut j = i;
        while j > 0 && work[j - 1].score < candidate.score {
            work[j] = work[j - 1];
            j -= 1;
        }
        work[j] = candidate;
    }
}

fn partition_ranges(work: &mut [Candidate], depth: u32) {
    if work.len() <= 28 {
        return;
    }
    if depth == 0 {
        work.sort_unstable_by_key(|candidate| std::cmp::Reverse(candidate.score));
        return;
    }
    let last = work.len() - 1;
    let mut scores = [work[0].score, work[work.len() / 2].score, work[last].score];
    scores.sort_unstable();
    let pivot = scores[1];
    let (mut left, mut right) = (0, last);
    loop {
        while work[left].score > pivot {
            left += 1;
        }
        while work[right].score < pivot {
            right -= 1;
        }
        if left >= right {
            break;
        }
        work.swap(left, right);
        left += 1;
        right -= 1;
    }
    let (first, second) = work.split_at_mut(left);
    partition_ranges(first, depth - 1);
    partition_ranges(second, depth - 1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::research::membership::{CivicId, TechnologyId};
    use crate::{
        rng::Rng,
        setup::{GameConfig, new_game},
    };
    use std::collections::VecDeque;

    #[test]
    fn stock_routes_keep_the_last_breadth_first_visit_of_each_prerequisite() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        for seed in [1, 39, 95, 917_431] {
            game.research_layout =
                layout::generate(&rules, &mut Rng::stock_gameplay(seed)).unwrap();
            let graphs = Graphs::get(&rules, &game);
            for kind in ResearchKind::ALL {
                let graph = graphs.track(kind).unwrap();
                for (destination, &key) in graph.keys.iter().enumerate() {
                    let mut pending = VecDeque::from([destination]);
                    let mut visits = Vec::new();
                    while let Some(id) = pending.pop_front() {
                        pending.extend(graph.prerequisites[id].iter().copied());
                        visits.retain(|&earlier| earlier != id);
                        visits.push(id);
                    }
                    assert!(
                        graph
                            .ordered_items(&key)
                            .unwrap()
                            .iter()
                            .copied()
                            .eq(visits.into_iter().rev().map(|id| graph.keys[id])),
                        "{kind:?} seed {seed}, destination {key}"
                    );
                }
            }
        }
    }

    #[test]
    fn global_cost_sort_keeps_native_ties_even_behind_hidden_future_research() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                width: 24,
                height: 16,
                major_players: 2,
                city_states: 0,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let cases = [
            (
                95,
                &[][..],
                [
                    ResearchKey::Civic(CivicId::CodeOfLaws),
                    ResearchKey::Civic(CivicId::ForeignTrade),
                    ResearchKey::Civic(CivicId::Craftsmanship),
                    ResearchKey::Civic(CivicId::EarlyEmpire),
                    ResearchKey::Civic(CivicId::StateWorkforce),
                    ResearchKey::Civic(CivicId::PoliticalPhilosophy),
                ],
            ),
            (
                39,
                &[ResearchKey::Civic(CivicId::CulturalHegemony)][..],
                [
                    ResearchKey::Civic(CivicId::CodeOfLaws),
                    ResearchKey::Civic(CivicId::Craftsmanship),
                    ResearchKey::Civic(CivicId::ForeignTrade),
                    ResearchKey::Civic(CivicId::StateWorkforce),
                    ResearchKey::Civic(CivicId::EarlyEmpire),
                    ResearchKey::Civic(CivicId::PoliticalPhilosophy),
                ],
            ),
        ];
        for (seed, second_group, expected) in cases {
            game.research_layout =
                layout::generate(&rules, &mut Rng::stock_gameplay(seed)).unwrap();
            assert!(
                game.research_layout
                    .civics
                    .iter()
                    .filter(|(_, node)| node.cost == 330_000)
                    .map(|(key, _)| *key)
                    .eq(second_group.iter().copied())
            );
            let graphs = Graphs::get(&rules, &game);
            let civic = graphs.track(ResearchKind::Civic).unwrap();
            let technology = graphs.track(ResearchKind::Technology).unwrap();
            assert_eq!(
                civic.ordered_items(&ResearchKey::Civic(CivicId::PoliticalPhilosophy)),
                Some(expected.as_slice())
            );
            assert_eq!(
                technology
                    .ordered_items(&ResearchKey::Technology(TechnologyId::CelestialNavigation)),
                Some(
                    [
                        ResearchKey::Technology(TechnologyId::Sailing),
                        ResearchKey::Technology(TechnologyId::Astrology),
                        ResearchKey::Technology(TechnologyId::CelestialNavigation)
                    ]
                    .as_slice()
                )
            );
        }
    }
}
