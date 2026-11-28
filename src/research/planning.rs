//! Deterministic plans from a player's disclosed Technology and Civics Trees.
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use super::membership::{CivicId, Domain, Domains, ResearchMembership, TechnologyId};
use super::track::TrackDomain;
use super::{
    ResearchKey, ResearchKind, ResearchWork, full_cost, layout, remaining_work_at_price, stock,
};
use crate::{
    ids::Id,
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

pub(super) struct Schedule {
    pub(super) items: Vec<ResearchKey>,
    pub(super) stock: bool,
}

fn stock_path<'a>(
    graphs: &'a stock::Graphs,
    rules: &Ruleset,
    game: &Game,
    kind: ResearchKind,
    destination: &str,
) -> Option<&'a [&'static str]> {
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
    destination: &str,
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
    destination: &str,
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
    destination: &str,
    stock_items: Option<&[&'static str]>,
) -> Option<Schedule> {
    let track = kind.track(player);
    if let Some(items) = stock_items {
        let mut scheduled = Vec::new();
        for &key in items {
            if kind.completed(player, key) {
                continue;
            }
            if !layout::revealed(rules, game, kind, player, key) {
                return None;
            }
            scheduled.push(track.key(key));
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
    destination: &str,
) -> Option<Vec<ResearchKey>> {
    Some(
        ordered_items(rules, game, player, kind, destination)?
            .into_iter()
            .map(|key| kind.track(player).key(key))
            .collect(),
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
pub(crate) fn plan(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    kind: ResearchKind,
    destination: &str,
    compiled: Option<&Compiled>,
) -> Option<Plan> {
    let items = selection_items(rules, game, player, kind, destination, compiled)?;
    Some(quote_items(
        rules,
        game,
        player,
        kind,
        items.items.iter().map(|key| &**key),
    ))
}

pub(super) fn quote_items<'a>(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    kind: ResearchKind,
    items: impl Iterator<Item = &'a str>,
) -> Plan {
    let track = kind.track(player);
    let mut remaining = -i128::from(track.overflow.lattice_units());
    let steps = items
        .enumerate()
        .map(|(index, key)| {
            let work = if kind.completed(player, key)
                && (index != 0 || track.selected.as_deref() != Some(key))
            {
                ResearchWork::ZERO
            } else {
                let cost = full_cost(rules, game, kind, key).expect("known plan item");
                remaining_work_at_price(player, kind, key, cost)
            };
            remaining += i128::from(work.lattice_units());
            Step {
                key: key.into(),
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
    technologies: IndexedTrack<TechnologyId>,
    civics: IndexedTrack<CivicId>,
}

struct IndexedTrack<I> {
    domain: Arc<Domain<I>>,
    undefined_keys: Vec<Key>,
    nodes: Vec<Option<IndexedNode<I>>>,
    dependents: Vec<Vec<I>>,
    stock_paths: Vec<Option<Vec<I>>>,
}

struct IndexedNode<I> {
    future: bool,
    prerequisites: Vec<I>,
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
        let domains = Domains::new(rules);
        let graphs = stock::Graphs::get(rules, game);
        Self {
            technologies: IndexedTrack::new(
                rules,
                game,
                ResearchKind::Technology,
                domains.technologies,
                &graphs,
            ),
            civics: IndexedTrack::new(rules, game, ResearchKind::Civic, domains.civics, &graphs),
        }
    }

    pub(crate) fn domains(&self) -> Domains {
        Domains {
            technologies: Arc::clone(&self.technologies.domain),
            civics: Arc::clone(&self.civics.domain),
        }
    }

    pub(crate) fn bind_membership(&self, game: &mut Game) {
        let technology_domain = TrackDomain::Technology(Arc::clone(&self.technologies.domain));
        let civic_domain = TrackDomain::Civic(Arc::clone(&self.civics.domain));
        for (_, player) in game.players.iter_mut() {
            player.technologies.bind(&self.technologies.domain);
            player.civics.bind(&self.civics.domain);
            player.boosted_techs.bind(&self.technologies.domain);
            player.boosted_civics.bind(&self.civics.domain);
            player.research.bind(&technology_domain);
            player.civic_research.bind(&civic_domain);
        }
    }

    pub(crate) fn unbind_membership(game: &mut Game) {
        for (_, player) in game.players.iter_mut() {
            player.technologies.unbind();
            player.civics.unbind();
            player.boosted_techs.unbind();
            player.boosted_civics.unbind();
            player.research.unbind();
            player.civic_research.unbind();
        }
    }

    pub(super) fn destination_step(
        &self,
        player: &Player,
        kind: ResearchKind,
        destination: &ResearchKey,
    ) -> Option<ResearchKey> {
        match kind {
            ResearchKind::Technology => {
                let track = &self.technologies;
                let id = destination.technology_id(&track.domain)?;
                let next = track.next_item(&player.technologies, &player.boosted_techs, id)?;
                Some(ResearchKey::technology(&track.domain, next))
            }
            ResearchKind::Civic => {
                let track = &self.civics;
                let id = destination.civic_id(&track.domain)?;
                let next = track.next_item(&player.civics, &player.boosted_civics, id)?;
                Some(ResearchKey::civic(&track.domain, next))
            }
        }
    }

    pub(super) fn selection_items(
        &self,
        player: &Player,
        kind: ResearchKind,
        destination: &str,
    ) -> Option<Schedule> {
        match kind {
            ResearchKind::Technology => {
                let track = &self.technologies;
                track.selection_items(
                    &player.technologies,
                    &player.boosted_techs,
                    track.domain.id(destination)?,
                    |id| ResearchKey::technology(&track.domain, id),
                )
            }
            ResearchKind::Civic => {
                let track = &self.civics;
                track.selection_items(
                    &player.civics,
                    &player.boosted_civics,
                    track.domain.id(destination)?,
                    |id| ResearchKey::civic(&track.domain, id),
                )
            }
        }
    }

    pub(super) fn direct_candidates(&self, player: &Player, kind: ResearchKind) -> Vec<&str> {
        let track = kind.track(player);
        let selected = track
            .selected
            .as_deref()
            .filter(|_| track.queue.as_ref().is_none_or(Vec::is_empty));
        let repeatable = (track.additional_completions < u32::MAX).then_some(kind.repeatable_key());
        match kind {
            ResearchKind::Technology => {
                self.technologies
                    .direct_candidates(&player.technologies, selected, repeatable)
            }
            ResearchKind::Civic => {
                self.civics
                    .direct_candidates(&player.civics, selected, repeatable)
            }
        }
    }

    pub(super) fn reachable_destinations(&self, player: &Player, kind: ResearchKind) -> Vec<&str> {
        match kind {
            ResearchKind::Technology => self
                .technologies
                .reachable_destinations(&player.technologies, &player.boosted_techs),
            ResearchKind::Civic => self
                .civics
                .reachable_destinations(&player.civics, &player.boosted_civics),
        }
    }
}

impl<I: Id> IndexedTrack<I> {
    fn new(
        rules: &Ruleset,
        game: &Game,
        kind: ResearchKind,
        domain: Arc<Domain<I>>,
        graphs: &stock::Graphs,
    ) -> Self {
        let definitions = kind.definitions(rules);
        // Only definitions can enter the ready queue. Their lexical order
        // sets priority, while undefined prerequisites get their own IDs.
        let mut undefined = BTreeMap::new();
        let mut undefined_keys = Vec::new();
        let mut dependents = vec![Vec::new(); definitions.len()];
        let nodes = definitions
            .iter()
            .enumerate()
            .map(|(index, (key, definition))| {
                let node = layout::resolve_definition(rules, game, kind, key, definition)?;
                let id = I::from_index(index);
                let in_future_layout = node.layer.is_some();
                let prerequisites = node
                    .prerequisites
                    .iter()
                    .map(|parent| match domain.id(parent) {
                        Some(parent) => {
                            dependents[parent.index()].push(id);
                            parent
                        }
                        None => *undefined.entry(parent).or_insert_with(|| {
                            let id = I::from_index(definitions.len() + undefined_keys.len());
                            undefined_keys.push(parent.clone());
                            id
                        }),
                    })
                    .collect();
                Some(IndexedNode {
                    future: in_future_layout,
                    prerequisites,
                })
            })
            .collect();
        // Rules and the generated layout are fixed for the decision session.
        // Validate each stock route once, including routes through edited rules.
        let stock_paths = graphs.track(kind).map_or_else(Vec::new, |graph| {
            let matches: Vec<_> = domain
                .keys()
                .iter()
                .map(|key| {
                    graph.ordered_items(key).is_some()
                        && graph.matches_path(rules, game, kind, &[key.as_str()])
                })
                .collect();
            domain
                .keys()
                .iter()
                .map(|key| {
                    graph
                        .ordered_items(key)?
                        .iter()
                        .map(|&key| domain.id(key).filter(|id| matches[id.index()]))
                        .collect()
                })
                .collect()
        });
        Self {
            domain,
            undefined_keys,
            nodes,
            dependents,
            stock_paths,
        }
    }

    fn key(&self, id: I) -> &str {
        let index = id.index();
        self.domain.keys().get(index).map_or_else(
            || self.undefined_keys[index - self.nodes.len()].as_str(),
            String::as_str,
        )
    }

    fn next_item(
        &self,
        completed: &ResearchMembership<I>,
        boosted: &ResearchMembership<I>,
        destination: I,
    ) -> Option<I> {
        self.visit_order(completed, boosted, destination, |_| {})
    }

    fn selection_items(
        &self,
        completed: &ResearchMembership<I>,
        boosted: &ResearchMembership<I>,
        destination: I,
        key: impl Fn(I) -> ResearchKey,
    ) -> Option<Schedule> {
        let mut items = Vec::new();
        let Some(Some(path)) = self.stock_paths.get(destination.index()) else {
            self.visit_order(completed, boosted, destination, |id| items.push(key(id)))?;
            return Some(Schedule {
                items,
                stock: false,
            });
        };
        let completed = completed.lookup(&self.domain);
        let boosted = boosted.lookup(&self.domain);
        let is_completed = |id| completed.contains(id, || self.key(id));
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
                && !boosted.contains(id, || self.key(id))
                && !node.prerequisites.iter().copied().all(is_completed)
            {
                return None;
            }
            items.push(key(id));
        }
        Some(Schedule { items, stock: true })
    }

    fn visit_order(
        &self,
        completed: &ResearchMembership<I>,
        boosted: &ResearchMembership<I>,
        destination: I,
        mut visit: impl FnMut(I),
    ) -> Option<I> {
        let node = self.nodes.get(destination.index())?.as_ref()?;
        let completed = completed.lookup(&self.domain);
        let boosted = boosted.lookup(&self.domain);
        let is_completed = |id| completed.contains(id, || self.key(id));
        if is_completed(destination) {
            return None;
        }
        if node.prerequisites.is_empty() {
            visit(destination);
            return Some(destination);
        }
        if node.future && !boosted.contains(destination, || self.key(destination)) {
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

        let mut visits = vec![Visit::Unseen; self.nodes.len() + self.undefined_keys.len()];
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
            } else if node.future && !boosted.contains(id, || self.key(id)) {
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
        completed: &ResearchMembership<I>,
        selected: Option<&str>,
        repeatable: Option<&str>,
    ) -> Vec<&str> {
        let selected = selected.and_then(|key| self.domain.id(key));
        let repeatable = repeatable.and_then(|key| self.domain.id(key));
        let completed = completed.lookup(&self.domain);
        let is_completed = |id| completed.contains(id, || self.key(id));

        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                let node = node.as_ref()?;
                let id = I::from_index(index);
                (Some(id) != selected
                    && (Some(id) == repeatable || !is_completed(id))
                    && node.prerequisites.iter().copied().all(is_completed))
                .then(|| self.key(id))
            })
            .collect()
    }

    fn reachability(
        &self,
        completed: &ResearchMembership<I>,
        boosted: &ResearchMembership<I>,
    ) -> Vec<Option<usize>> {
        let completed = completed.lookup(&self.domain);
        let boosted = boosted.lookup(&self.domain);
        let unfinished = |id: I| !completed.contains(id, || self.key(id));
        let mut ready = Vec::new();
        let mut prerequisites_left: Vec<_> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let id = I::from_index(index);
                let node = node.as_ref().filter(|_| unfinished(id))?;
                let count = node
                    .prerequisites
                    .iter()
                    .filter(|&&parent| unfinished(parent))
                    .count();
                if count == 0 {
                    ready.push(id);
                } else if node.future && !boosted.contains(id, || self.key(id)) {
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

    fn reachable_destinations(
        &self,
        completed: &ResearchMembership<I>,
        boosted: &ResearchMembership<I>,
    ) -> Vec<&str> {
        self.reachability(completed, boosted)
            .into_iter()
            .enumerate()
            .filter(|&(_, count)| count == Some(0))
            .map(|(index, _)| self.domain.keys()[index].as_str())
            .collect()
    }
}

pub(super) fn reachable_destinations<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    player: &Player,
    kind: ResearchKind,
) -> Vec<&'a str> {
    let unfinished = |key: &str| !kind.completed(player, key);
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
            Some((key.as_str(), resolved.prerequisites))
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
            if let Ok(parent) =
                disclosed.binary_search_by_key(&prerequisite.as_str(), |(key, _)| *key)
            {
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
        player.research.investments.insert("pottery".into(), 17);
        player.research.overflow = 13.into();
        player
            .civic_research
            .investments
            .insert("code_of_laws".into(), 19);
        player.civic_research.overflow = 11.into();
        let mut bound = named.clone();
        let compiled = Compiled::new(&rules, &bound);
        compiled.bind_membership(&mut bound);

        for (kind, destination) in [
            (ResearchKind::Technology, "writing"),
            (ResearchKind::Civic, "craftsmanship"),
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
        rules.technologies.get_mut("pottery").unwrap().cost += 100;
        let compiled = Compiled::new(&rules, &game);
        compiled.bind_membership(&mut game);
        let mut player = game.players.get(game.active_player).unwrap().clone();
        let compare = |player: &Player, key: &str| {
            let named = selection_items(&rules, &game, player, Technology, key, None);
            let dense = selection_items(&rules, &game, player, Technology, key, Some(&compiled));
            assert_eq!(
                dense.as_ref().map(|s| (&s.items, s.stock)),
                named.as_ref().map(|s| (&s.items, s.stock)),
                "{key}",
            );
            dense
        };
        assert!(!compare(&player, "writing").unwrap().stock);
        assert!(compare(&player, "mining").unwrap().stock);
        player.technologies.insert("pottery".into());
        assert!(!compare(&player, "writing").unwrap().stock);
    }

    #[test]
    fn compiled_stock_paths_use_live_future_disclosure() {
        use ResearchKind::Technology;

        let rules = Ruleset::stock();
        let mut game = stock_game(&rules);
        let compiled = Compiled::new(&rules, &game);
        compiled.bind_membership(&mut game);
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
                player.technologies.insert(key.clone());
            }
        }
        assert!(check_future(&player).is_none());
        player.boosted_techs.insert(destination.clone());
        assert!(check_future(&player).unwrap().1);
        player.boosted_techs.remove(destination);
        player.technologies.insert(missing.clone());
        assert!(check_future(&player).unwrap().1);
        player.technologies.insert(destination.clone());
        assert!(check_future(&player).is_none());
    }

    #[test]
    fn compiled_membership_uses_current_owner_and_keeps_unresolved_prerequisites() {
        use ResearchKind::{Civic, Technology};

        let mut rules = Ruleset::stock();
        let mut game = stock_game(&rules);
        rules.technologies.get_mut("pottery").unwrap().prerequisites = [
            "foreign_prerequisite",
            "mining",
            "animal_husbandry",
            "mining",
        ]
        .map(Key::from)
        .into();
        rules.technologies.get_mut("writing").unwrap().prerequisites =
            ["offworld_mission", "pottery"].map(Key::from).into();
        game.research_layout.technologies.remove("offworld_mission");
        game.research_layout
            .civics
            .get_mut("future_civic")
            .unwrap()
            .prerequisites = ["code_of_laws", "foreign_prerequisite"]
            .map(Key::from)
            .into();

        let compiled = Compiled::new(&rules, &game);
        compiled.bind_membership(&mut game);
        let mut player = game.players.get(game.active_player).unwrap().clone();
        let check = |player: &Player, expected: [Option<&str>; 3]| {
            let mut named = player.clone();
            named.technologies.unbind();
            named.civics.unbind();
            named.boosted_techs.unbind();
            named.boosted_civics.unbind();
            for ((kind, key), expected) in [
                (Technology, "pottery"),
                (Technology, "writing"),
                (Civic, "future_civic"),
            ]
            .into_iter()
            .zip(expected)
            {
                assert_eq!(
                    compiled
                        .destination_step(player, kind, &kind.track(player).key(key))
                        .as_deref(),
                    expected
                );
                assert_eq!(next_item(&rules, &game, &named, kind, key), expected);
                let quote = plan(&rules, &game, player, kind, key, Some(&compiled));
                assert_eq!(quote, plan(&rules, &game, &named, kind, key, None));
                assert_eq!(
                    quote
                        .and_then(|plan| plan.steps.into_iter().next())
                        .as_ref()
                        .map(|step| step.key.as_str()),
                    expected,
                );
            }
        };

        check(&player, [None; 3]);
        player.boosted_civics.insert("future_civic".into());
        player.boosted_civics.insert("foreign_inspiration".into());
        let future = compiled.civics.domain.id("future_civic").unwrap();
        assert!(
            player
                .boosted_civics
                .lookup(&compiled.civics.domain)
                .contains(future, || panic!("known ID"))
        );
        player.technologies.insert("foreign_prerequisite".into());
        check(&player, [Some("animal_husbandry"), None, None]);
        assert!(
            plan(
                &rules,
                &game,
                &player,
                Technology,
                "pottery",
                Some(&compiled)
            )
            .unwrap()
            .steps
            .iter()
            .map(|step| step.key.as_str())
            .eq(["animal_husbandry", "mining", "pottery"])
        );

        player.technologies.insert("offworld_mission".into());
        player.civics.insert("foreign_prerequisite".into());
        check(
            &player,
            [
                Some("animal_husbandry"),
                Some("animal_husbandry"),
                Some("code_of_laws"),
            ],
        );
        player.boosted_civics.remove("future_civic");
        check(
            &player,
            [Some("animal_husbandry"), Some("animal_husbandry"), None],
        );
        player.civics.insert("code_of_laws".into());
        check(
            &player,
            [
                Some("animal_husbandry"),
                Some("animal_husbandry"),
                Some("future_civic"),
            ],
        );
    }

    #[test]
    fn compiled_destination_rejects_a_cycle_with_an_initially_ready_item() {
        let mut rules = Ruleset::stock();
        let game = stock_game(&rules);
        rules.technologies.get_mut("pottery").unwrap().prerequisites =
            ["animal_husbandry", "mining"].map(Key::from).into();
        rules.technologies.get_mut("mining").unwrap().prerequisites = vec!["pottery".into()];

        let compiled = Compiled::new(&rules, &game);
        let player = game.players.get(game.active_player).unwrap();
        assert!(
            plan(
                &rules,
                &game,
                player,
                ResearchKind::Technology,
                "pottery",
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
                "pottery",
                Some(&compiled)
            )
            .is_none()
        );
        assert_eq!(
            compiled
                .destination_step(player, ResearchKind::Technology, &"pottery".into())
                .as_deref(),
            None
        );
    }
}
