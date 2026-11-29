//! Deterministic plans from a player's disclosed Technology and Civics Trees.
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
};

use serde::{Deserialize, Serialize};

use super::membership::{CivicId, TechnologyId};
use super::{
    ResearchKey, ResearchKind, ResearchWork, full_cost, layout, remaining_work_at_price, stock,
};
use crate::{
    model::{Game, Player},
    rules::Ruleset,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub key: ResearchKey,
    /// Current price after accounting for work already invested in this item.
    pub remaining_cost: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// Ordered tasks. A completed task already in the queue can still appear here.
    pub steps: Vec<Step>,
    /// Current total after applying the track's banked overflow once.
    pub remaining_ordinary_cost: i64,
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

fn key_edges(prerequisites: &[ResearchKey]) -> impl Iterator<Item = &ResearchKey> {
    prerequisites.iter()
}

fn disclosed_prerequisites<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    player: &Player,
    kind: ResearchKind,
    key: &ResearchKey,
) -> Option<&'a [ResearchKey]> {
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
    destination: &'a ResearchKey,
) -> Option<Vec<&'a ResearchKey>> {
    required_order(
        destination,
        |key| disclosed_prerequisites(rules, game, player, kind, key),
        key_edges,
        |key| kind.completed(player, key),
    )
}

pub(super) struct Schedule {
    pub(super) items: Vec<ResearchKey>,
    pub(super) stock: bool,
}

fn stock_path<'a>(
    graphs: &'a stock::Graphs,
    rules: &Ruleset,
    game: &Game,
    kind: ResearchKind,
    destination: &ResearchKey,
) -> Option<&'a [ResearchKey]> {
    let graph = graphs.track(kind)?;
    let items = graph.ordered_items(destination)?;
    graph
        .matches_path(rules, game, kind, items)
        .then_some(items)
}

pub(super) fn is_stock_destination(
    rules: &Ruleset,
    game: &Game,
    kind: ResearchKind,
    destination: &ResearchKey,
) -> bool {
    stock_path(
        &stock::Graphs::get(rules, game),
        rules,
        game,
        kind,
        destination,
    )
    .is_some()
}

/// Resolve the same ordered plan for selection and for its quote.
pub(super) fn selection_items(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    kind: ResearchKind,
    destination: &ResearchKey,
    compiled: Option<&Compiled>,
) -> Option<Schedule> {
    if let Some(compiled) = compiled {
        return compiled.selection_items(player, kind, destination);
    }
    if kind.completed(player, destination) {
        return None;
    }
    let graphs = stock::Graphs::get(rules, game);
    let stock_items = stock_path(&graphs, rules, game, kind, destination);
    selection_with_stock_path(rules, game, player, kind, destination, stock_items)
}

pub(super) fn selection_with_stock_path(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    kind: ResearchKind,
    destination: &ResearchKey,
    stock_items: Option<&[ResearchKey]>,
) -> Option<Schedule> {
    if let Some(items) = stock_items {
        let mut scheduled = Vec::new();
        for &key in items {
            if kind.completed(player, &key) {
                continue;
            }
            if !layout::revealed(rules, game, kind, player, &key) {
                return None;
            }
            scheduled.push(key);
        }
        return Some(Schedule {
            items: scheduled,
            stock: true,
        });
    }
    Some(Schedule {
        items: legacy_items(rules, game, player, kind, destination)?,
        stock: false,
    })
}

pub(super) fn legacy_items(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    kind: ResearchKind,
    destination: &ResearchKey,
) -> Option<Vec<ResearchKey>> {
    Some(
        ordered_items(rules, game, player, kind, destination)?
            .into_iter()
            .copied()
            .collect(),
    )
}

pub(super) fn next_item<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    player: &Player,
    kind: ResearchKind,
    destination: &'a ResearchKey,
) -> Option<&'a ResearchKey> {
    ordered_items(rules, game, player, kind, destination)?
        .into_iter()
        .next()
}

/// Quote a destination using current prices, investments, and banked income.
pub(crate) fn plan(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    kind: ResearchKind,
    destination: &ResearchKey,
    compiled: Option<&Compiled>,
) -> Option<Plan> {
    let items = selection_items(rules, game, player, kind, destination, compiled)?;
    Some(quote_items(rules, game, player, kind, items.items.iter()))
}

pub(super) fn quote_items<'a>(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    kind: ResearchKind,
    items: impl Iterator<Item = &'a ResearchKey>,
) -> Plan {
    let track = kind.track(player);
    let mut remaining = -i128::from(track.overflow.lattice_units());
    let steps = items
        .enumerate()
        .map(|(index, key)| {
            let work = if kind.completed(player, key)
                && (index != 0 || track.selected.as_ref() != Some(key))
            {
                ResearchWork::ZERO
            } else {
                let cost = full_cost(rules, game, kind, key).expect("known plan item");
                remaining_work_at_price(player, kind, key, cost)
            };
            remaining += i128::from(work.lattice_units());
            Step {
                key: *key,
                remaining_cost: work.hundredths(),
            }
        })
        .collect();
    Plan {
        steps,
        remaining_ordinary_cost: (remaining / i128::from(ResearchWork::UNITS_PER_HUNDREDTH))
            .clamp(0, i128::from(i64::MAX)) as i64,
    }
}

/// Research definitions and persisted Future Era overlays for an exclusive decision session.
/// Prices, completion, boosts, and visibility still come from the current game.
pub(crate) struct Compiled {
    technologies: IndexedTrack,
    civics: IndexedTrack,
}

struct IndexedTrack {
    keys: Vec<ResearchKey>,
    nodes: Vec<Option<IndexedNode>>,
    dependents: Vec<Vec<ResearchKey>>,
    stock_paths: Vec<Option<Vec<ResearchKey>>>,
}

struct IndexedNode {
    future: bool,
    prerequisites: Vec<ResearchKey>,
}

#[derive(Clone, Copy)]
enum Visit {
    Unseen,
    Completed,
    Queued,
    Pending(usize),
}

impl Compiled {
    pub(crate) fn new(rules: &Ruleset, game: &Game) -> Self {
        let graphs = stock::Graphs::get(rules, game);
        Self {
            technologies: IndexedTrack::new(
                rules,
                game,
                ResearchKind::Technology,
                TechnologyId::ALL
                    .iter()
                    .copied()
                    .map(ResearchKey::Technology)
                    .collect(),
                &graphs,
            ),
            civics: IndexedTrack::new(
                rules,
                game,
                ResearchKind::Civic,
                CivicId::ALL
                    .iter()
                    .copied()
                    .map(ResearchKey::Civic)
                    .collect(),
                &graphs,
            ),
        }
    }

    fn track(&self, kind: ResearchKind) -> &IndexedTrack {
        match kind {
            ResearchKind::Technology => &self.technologies,
            ResearchKind::Civic => &self.civics,
        }
    }

    pub(crate) fn technology_prerequisites(
        &self,
        technology: TechnologyId,
    ) -> Option<&[ResearchKey]> {
        let node = self.technologies.nodes[technology.index()].as_ref()?;
        Some(&node.prerequisites)
    }

    pub(super) fn destination_step(
        &self,
        player: &Player,
        kind: ResearchKind,
        destination: &ResearchKey,
    ) -> Option<ResearchKey> {
        self.track(kind)
            .visit_order(player, kind, *destination, |_| {})
    }

    pub(super) fn selection_items(
        &self,
        player: &Player,
        kind: ResearchKind,
        destination: &ResearchKey,
    ) -> Option<Schedule> {
        self.track(kind).selection_items(player, kind, *destination)
    }

    pub(super) fn direct_candidates(
        &self,
        player: &Player,
        kind: ResearchKind,
    ) -> Vec<&ResearchKey> {
        let track = kind.track(player);
        let selected = track
            .selected
            .as_ref()
            .filter(|_| track.queue.as_ref().is_none_or(Vec::is_empty));
        let repeatable = (track.additional_completions < u32::MAX).then_some(kind.repeatable_key());
        self.track(kind)
            .direct_candidates(player, kind, selected, repeatable)
    }

    pub(super) fn reachable_destinations(
        &self,
        player: &Player,
        kind: ResearchKind,
    ) -> Vec<&ResearchKey> {
        self.track(kind).reachable_destinations(player, kind)
    }
}

impl IndexedTrack {
    fn new(
        rules: &Ruleset,
        game: &Game,
        kind: ResearchKind,
        keys: Vec<ResearchKey>,
        graphs: &stock::Graphs,
    ) -> Self {
        let mut dependents = vec![Vec::new(); keys.len()];
        let nodes = keys
            .iter()
            .map(|&key| {
                let node = layout::resolve(rules, game, kind, &key)?;
                if node
                    .prerequisites
                    .iter()
                    .any(|parent| parent.kind() != kind)
                {
                    return None;
                }
                for parent in node.prerequisites {
                    dependents[parent.index()].push(key);
                }
                Some(IndexedNode {
                    future: node.layer.is_some(),
                    prerequisites: node.prerequisites.to_vec(),
                })
            })
            .collect();
        let stock_paths = graphs.track(kind).map_or_else(Vec::new, |graph| {
            let matches: Vec<_> = keys
                .iter()
                .map(|key| graph.matches_path(rules, game, kind, &[*key]))
                .collect();
            keys.iter()
                .map(|key| {
                    let path = graph.ordered_items(key)?;
                    path.iter()
                        .all(|key| matches[key.index()])
                        .then(|| path.to_vec())
                })
                .collect()
        });
        Self {
            keys,
            nodes,
            dependents,
            stock_paths,
        }
    }

    fn selection_items(
        &self,
        player: &Player,
        kind: ResearchKind,
        destination: ResearchKey,
    ) -> Option<Schedule> {
        if destination.kind() != kind {
            return None;
        }
        let mut items = Vec::new();
        let Some(Some(path)) = self.stock_paths.get(destination.index()) else {
            self.visit_order(player, kind, destination, |id| items.push(id))?;
            return Some(Schedule {
                items,
                stock: false,
            });
        };
        let is_completed = |id| kind.completed(player, &id);
        if is_completed(destination) {
            return None;
        }
        for &id in path {
            if is_completed(id) {
                continue;
            }
            let node = self.nodes[id.index()]
                .as_ref()
                .expect("validated stock node");
            if node.future
                && !kind.boosted(player, &id)
                && !node.prerequisites.iter().copied().all(is_completed)
            {
                return None;
            }
            items.push(id);
        }
        Some(Schedule { items, stock: true })
    }

    fn visit_order(
        &self,
        player: &Player,
        kind: ResearchKind,
        destination: ResearchKey,
        mut visit: impl FnMut(ResearchKey),
    ) -> Option<ResearchKey> {
        if destination.kind() != kind {
            return None;
        }
        let node = self.nodes.get(destination.index())?.as_ref()?;
        let is_completed = |id| kind.completed(player, &id);
        if is_completed(destination) {
            return None;
        }
        if node.prerequisites.is_empty() {
            visit(destination);
            return Some(destination);
        }
        if node.future && !kind.boosted(player, &destination) {
            // An unboosted Future Era destination is disclosed only when
            // its entire immediate prerequisite list is already complete.
            return node
                .prerequisites
                .iter()
                .all(|&id| is_completed(id))
                .then(|| {
                    visit(destination);
                    destination
                });
        }

        let mut visits = vec![Visit::Unseen; self.nodes.len()];
        visits[destination.index()] = Visit::Queued;
        let mut pending = vec![destination];
        let mut ready = BinaryHeap::new();
        let mut remaining = 0;
        while let Some(id) = pending.pop() {
            let node = self.nodes.get(id.index())?.as_ref()?;
            let mut count = 0;
            for &parent in &node.prerequisites {
                let visit = &mut visits[parent.index()];
                if matches!(visit, Visit::Unseen) {
                    *visit = if is_completed(parent) {
                        Visit::Completed
                    } else {
                        pending.push(parent);
                        Visit::Queued
                    };
                }
                count += usize::from(!matches!(visit, Visit::Completed));
            }
            if count == 0 {
                ready.push(Reverse(id));
            } else if node.future && !kind.boosted(player, &id) {
                return None;
            }
            visits[id.index()] = Visit::Pending(count);
            remaining += 1;
        }

        // Visit the full closure to reject cycles behind the first ready item.
        let first = ready.peek()?.0;
        while let Some(Reverse(id)) = ready.pop() {
            visit(id);
            remaining -= 1;
            for &dependent in &self.dependents[id.index()] {
                if let Visit::Pending(count) = &mut visits[dependent.index()] {
                    *count -= 1;
                    if *count == 0 {
                        ready.push(Reverse(dependent));
                    }
                }
            }
        }
        (remaining == 0).then_some(first)
    }

    fn direct_candidates(
        &self,
        player: &Player,
        kind: ResearchKind,
        selected: Option<&ResearchKey>,
        repeatable: Option<&ResearchKey>,
    ) -> Vec<&ResearchKey> {
        let is_completed = |id| kind.completed(player, &id);

        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                let node = node.as_ref()?;
                let id = self.keys[index];
                (Some(&id) != selected
                    && (Some(&id) == repeatable || !is_completed(id))
                    && node.prerequisites.iter().copied().all(is_completed))
                .then(|| &self.keys[index])
            })
            .collect()
    }

    fn reachability(&self, player: &Player, kind: ResearchKind) -> Vec<Option<usize>> {
        let unfinished = |id: ResearchKey| !kind.completed(player, &id);
        let mut ready = Vec::new();
        let mut prerequisites_left: Vec<_> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let id = self.keys[index];
                let node = node.as_ref().filter(|_| unfinished(id))?;
                let count = node
                    .prerequisites
                    .iter()
                    .filter(|&&parent| unfinished(parent))
                    .count();
                if count == 0 {
                    ready.push(id);
                } else if node.future && !kind.boosted(player, &id) {
                    return None;
                }
                Some(count)
            })
            .collect();
        while let Some(id) = ready.pop() {
            for &dependent in &self.dependents[id.index()] {
                if let Some(count) = &mut prerequisites_left[dependent.index()] {
                    *count -= 1;
                    if *count == 0 {
                        ready.push(dependent);
                    }
                }
            }
        }
        prerequisites_left
    }

    fn reachable_destinations(&self, player: &Player, kind: ResearchKind) -> Vec<&ResearchKey> {
        self.reachability(player, kind)
            .into_iter()
            .enumerate()
            .filter(|&(_, count)| count == Some(0))
            .map(|(index, _)| &self.keys[index])
            .collect()
    }
}

pub(super) fn reachable_destinations<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    player: &Player,
    kind: ResearchKind,
) -> Vec<&'a ResearchKey> {
    let unfinished = |key: &ResearchKey| !kind.completed(player, key);
    let disclosed: Vec<_> = kind
        .definitions(rules)
        .iter()
        .filter(|(key, _)| unfinished(key))
        .filter_map(|(key, definition)| {
            let resolved = layout::resolve_definition(rules, game, kind, key, definition)?;
            if resolved.layer.is_some()
                && !kind.boosted(player, key)
                && resolved
                    .prerequisites
                    .iter()
                    .any(|parent| unfinished(parent))
            {
                return None;
            }
            Some((key, resolved.prerequisites))
        })
        .collect();

    // Keep the definitions' key order
    // for lookups and let ready nodes satisfy their dependents in any order.
    let mut prerequisites_left = vec![0; disclosed.len()];
    let mut dependents = vec![Vec::new(); disclosed.len()];
    let mut ready = Vec::new();
    for (index, (_, prerequisites)) in disclosed.iter().enumerate() {
        for prerequisite in prerequisites.iter().filter(|p| unfinished(p)) {
            prerequisites_left[index] += 1;
            // An unfinished hidden or undefined prerequisite never clears.
            if let Ok(parent) = disclosed.binary_search_by_key(&prerequisite, |(key, _)| *key) {
                dependents[parent].push(index);
            }
        }
        if prerequisites_left[index] == 0 {
            ready.push(index);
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

    disclosed
        .into_iter()
        .zip(prerequisites_left)
        .filter(|(_, count)| *count == 0)
        .map(|((key, _), _)| key)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::research::{SelectionPlan, credit_income_with_planning};
    use crate::setup::{GameConfig, new_game};

    fn stock_game(rules: &Ruleset) -> Game {
        new_game(
            rules,
            GameConfig {
                seed: 37,
                width: 24,
                height: 16,
                major_players: 2,
                city_states: 0,
                ..GameConfig::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn indexed_and_named_tracks_settle_the_same_destinations() {
        let rules = Ruleset::stock();
        let mut named = stock_game(&rules);
        let actor = named.active_player;
        let player = named.players.get_mut(actor).unwrap();
        player
            .research
            .investments
            .insert(ResearchKey::Technology(TechnologyId::Pottery), 17);
        player.research.overflow = 13.into();
        player
            .civic_research
            .investments
            .insert(ResearchKey::Civic(CivicId::CodeOfLaws), 19);
        player.civic_research.overflow = 11.into();
        let mut bound = named.clone();
        let compiled = Compiled::new(&rules, &bound);

        for (kind, destination) in [
            (
                ResearchKind::Technology,
                &ResearchKey::Technology(TechnologyId::Writing),
            ),
            (
                ResearchKind::Civic,
                &ResearchKey::Civic(CivicId::Craftsmanship),
            ),
        ] {
            for key in kind.definitions(&rules).keys() {
                assert_eq!(
                    plan(
                        &rules,
                        &bound,
                        bound.players.get(actor).unwrap(),
                        kind,
                        key,
                        Some(&compiled)
                    ),
                    plan(
                        &rules,
                        &named,
                        named.players.get(actor).unwrap(),
                        kind,
                        key,
                        None
                    ),
                    "{kind:?} {key}",
                );
            }
            for (game, graph) in [(&mut named, None), (&mut bound, Some(&compiled))] {
                let player = game.players.get(actor).unwrap();
                SelectionPlan::destination(&rules, game, player, kind, destination, graph)
                    .unwrap()
                    .apply(&rules, game, actor, graph)
                    .unwrap();
                for income in [23, 20_000, 100] {
                    credit_income_with_planning(&rules, game, actor, kind, income, graph).unwrap();
                }
            }
            assert!(
                serde_json::to_vec(&named).unwrap() == serde_json::to_vec(&bound).unwrap(),
                "settlement changed the game after choosing {destination}"
            );
        }
    }

    #[test]
    fn compiled_stock_paths_validate_completed_prerequisites_too() {
        use ResearchKind::Technology;

        let mut rules = Ruleset::stock();
        let mut game = stock_game(&rules);
        // An authored cost edit disqualifies every stock path through Pottery.
        rules
            .technologies
            .get_mut(&ResearchKey::Technology(TechnologyId::Pottery))
            .unwrap()
            .cost += 100;
        let compiled = Compiled::new(&rules, &game);
        let mut player = game.players.get(game.active_player).unwrap().clone();
        let compare = |player: &Player, key: &ResearchKey| {
            let named = selection_items(&rules, &game, player, Technology, key, None);
            let dense = selection_items(&rules, &game, player, Technology, key, Some(&compiled));
            assert_eq!(
                dense.as_ref().map(|s| (&s.items, s.stock)),
                named.as_ref().map(|s| (&s.items, s.stock)),
                "{key}",
            );
            dense
        };
        assert!(
            !compare(&player, &ResearchKey::Technology(TechnologyId::Writing))
                .unwrap()
                .stock
        );
        assert!(
            compare(&player, &ResearchKey::Technology(TechnologyId::Mining))
                .unwrap()
                .stock
        );
        player.technologies.insert(TechnologyId::Pottery);
        assert!(
            !compare(&player, &ResearchKey::Technology(TechnologyId::Writing))
                .unwrap()
                .stock
        );
    }

    #[test]
    fn compiled_stock_paths_use_live_future_disclosure() {
        use ResearchKind::Technology;

        let rules = Ruleset::stock();
        let mut game = stock_game(&rules);
        let compiled = Compiled::new(&rules, &game);
        let mut player = game.players.get(game.active_player).unwrap().clone();
        let future = &game.research_layout.technologies;
        let (destination, missing) = future
            .iter()
            .find_map(|(key, node)| {
                node.prerequisites
                    .iter()
                    .find(|parent| !future.contains_key(*parent))
                    .map(|parent| (key, parent))
            })
            .unwrap();
        let check_future = |player: &Player| {
            let schedule = |compiled| {
                selection_items(&rules, &game, player, Technology, destination, compiled)
                    .map(|s| (s.items, s.stock))
            };
            let result = schedule(Some(&compiled));
            assert_eq!(result, schedule(None));
            result
        };
        for key in rules.technologies.keys() {
            if key != destination && key != missing {
                player.technologies.insert(key.technology().unwrap());
            }
        }
        assert!(check_future(&player).is_none());
        player
            .boosted_techs
            .insert(destination.technology().unwrap());
        assert!(check_future(&player).unwrap().1);
        player
            .boosted_techs
            .remove(&destination.technology().unwrap());
        player.technologies.insert(missing.technology().unwrap());
        assert!(check_future(&player).unwrap().1);
        player
            .technologies
            .insert(destination.technology().unwrap());
        assert!(check_future(&player).is_none());
    }

    #[test]
    fn compiled_planning_uses_current_owner_and_keeps_uninstalled_prerequisites() {
        use ResearchKind::{Civic, Technology};

        let mut rules = Ruleset::stock();
        let mut game = stock_game(&rules);
        rules
            .technologies
            .get_mut(&ResearchKey::Technology(TechnologyId::Pottery))
            .unwrap()
            .prerequisites = [
            ResearchKey::Technology(TechnologyId::Sailing),
            ResearchKey::Technology(TechnologyId::Mining),
            ResearchKey::Technology(TechnologyId::AnimalHusbandry),
            ResearchKey::Technology(TechnologyId::Mining),
        ]
        .into();
        rules
            .technologies
            .get_mut(&ResearchKey::Technology(TechnologyId::Writing))
            .unwrap()
            .prerequisites = [
            ResearchKey::Technology(TechnologyId::OffworldMission),
            ResearchKey::Technology(TechnologyId::Pottery),
        ]
        .into();
        let uninstalled_technology = ResearchKey::Technology(TechnologyId::Sailing);
        let uninstalled_civic = ResearchKey::Civic(CivicId::MilitaryTradition);
        rules.technologies.remove(&uninstalled_technology);
        rules.civics.remove(&uninstalled_civic);
        game.research_layout
            .technologies
            .remove(&ResearchKey::Technology(TechnologyId::OffworldMission));
        game.research_layout
            .civics
            .get_mut(&ResearchKey::Civic(CivicId::FutureCivic))
            .unwrap()
            .prerequisites = [ResearchKey::Civic(CivicId::CodeOfLaws), uninstalled_civic].into();

        let compiled = Compiled::new(&rules, &game);
        let mut player = game.players.get(game.active_player).unwrap().clone();
        let check = |player: &Player, expected: [Option<&ResearchKey>; 3]| {
            for ((kind, key), expected) in [
                (Technology, &ResearchKey::Technology(TechnologyId::Pottery)),
                (Technology, &ResearchKey::Technology(TechnologyId::Writing)),
                (Civic, &ResearchKey::Civic(CivicId::FutureCivic)),
            ]
            .into_iter()
            .zip(expected)
            {
                assert_eq!(
                    compiled.destination_step(player, kind, key).as_ref(),
                    expected
                );
                assert_eq!(next_item(&rules, &game, player, kind, key), expected);
                let quote = plan(&rules, &game, player, kind, key, Some(&compiled));
                assert_eq!(quote, plan(&rules, &game, player, kind, key, None));
                assert_eq!(
                    quote
                        .and_then(|plan| plan.steps.into_iter().next())
                        .as_ref()
                        .map(|step| &step.key),
                    expected,
                );
            }
        };

        check(&player, [None; 3]);
        player.boosted_civics.insert(CivicId::FutureCivic);
        player.technologies.insert(TechnologyId::Sailing);
        check(
            &player,
            [
                Some(&ResearchKey::Technology(TechnologyId::AnimalHusbandry)),
                None,
                None,
            ],
        );
        assert!(
            plan(
                &rules,
                &game,
                &player,
                Technology,
                &ResearchKey::Technology(TechnologyId::Pottery),
                Some(&compiled)
            )
            .unwrap()
            .steps
            .iter()
            .map(|step| &step.key)
            .copied()
            .eq([
                ResearchKey::Technology(TechnologyId::AnimalHusbandry),
                ResearchKey::Technology(TechnologyId::Mining),
                ResearchKey::Technology(TechnologyId::Pottery)
            ])
        );

        player.technologies.insert(TechnologyId::OffworldMission);
        player.civics.insert(CivicId::MilitaryTradition);
        check(
            &player,
            [
                Some(&ResearchKey::Technology(TechnologyId::AnimalHusbandry)),
                Some(&ResearchKey::Technology(TechnologyId::AnimalHusbandry)),
                Some(&ResearchKey::Civic(CivicId::CodeOfLaws)),
            ],
        );
        player.boosted_civics.remove(&CivicId::FutureCivic);
        check(
            &player,
            [
                Some(&ResearchKey::Technology(TechnologyId::AnimalHusbandry)),
                Some(&ResearchKey::Technology(TechnologyId::AnimalHusbandry)),
                None,
            ],
        );
        player.civics.insert(CivicId::CodeOfLaws);
        check(
            &player,
            [
                Some(&ResearchKey::Technology(TechnologyId::AnimalHusbandry)),
                Some(&ResearchKey::Technology(TechnologyId::AnimalHusbandry)),
                Some(&ResearchKey::Civic(CivicId::FutureCivic)),
            ],
        );
    }

    #[test]
    fn compiled_destination_rejects_a_cycle_with_an_initially_ready_item() {
        let mut rules = Ruleset::stock();
        let game = stock_game(&rules);
        rules
            .technologies
            .get_mut(&ResearchKey::Technology(TechnologyId::Pottery))
            .unwrap()
            .prerequisites = [
            ResearchKey::Technology(TechnologyId::AnimalHusbandry),
            ResearchKey::Technology(TechnologyId::Mining),
        ]
        .into();
        rules
            .technologies
            .get_mut(&ResearchKey::Technology(TechnologyId::Mining))
            .unwrap()
            .prerequisites = vec![ResearchKey::Technology(TechnologyId::Pottery)];

        let compiled = Compiled::new(&rules, &game);
        let player = game.players.get(game.active_player).unwrap();
        assert!(
            plan(
                &rules,
                &game,
                player,
                ResearchKind::Technology,
                &ResearchKey::Technology(TechnologyId::Pottery),
                None
            )
            .is_none()
        );
        assert!(
            plan(
                &rules,
                &game,
                player,
                ResearchKind::Technology,
                &ResearchKey::Technology(TechnologyId::Pottery),
                Some(&compiled)
            )
            .is_none()
        );
        assert_eq!(
            compiled
                .destination_step(
                    player,
                    ResearchKind::Technology,
                    &ResearchKey::Technology(TechnologyId::Pottery)
                )
                .as_ref(),
            None
        );
    }
}
