//! Dense installed policy definitions and sparse player loadouts.
use super::{
    DecisionRules, PolicyDef,
    compiled_construction::{CompiledConstruction, Prerequisites, ResearchCompletions},
};
use crate::{
    ids::Id,
    model::{Key, Player},
    research::membership::{CivicId, Domains, TechnologyId},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeSeq};
use std::{
    borrow::Borrow, collections::BTreeSet, fmt, iter::Peekable, ops::Index, slice, sync::Arc,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct PolicyId(u32);

impl Id for PolicyId {
    fn from_index(index: usize) -> Self {
        Self(u32::try_from(index).expect("policy catalog exceeds ID space"))
    }

    fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Debug, Default)]
struct PolicyNames(Vec<Key>);

impl PolicyNames {
    fn search<Q: Ord + ?Sized>(&self, name: &Q) -> Result<usize, usize>
    where
        Key: Borrow<Q>,
    {
        self.0.binary_search_by(|key| key.borrow().cmp(name))
    }

    fn key(&self, id: PolicyId) -> &Key {
        &self.0[id.index()]
    }
}

/// Policy definitions in lexical key order, with the same named map on the wire.
#[derive(Clone, Debug, Default)]
pub struct PolicyCatalog {
    names: Arc<PolicyNames>,
    definitions: Vec<PolicyDef>,
    research_hints: Option<Arc<[PolicyResearchHints]>>,
}

#[derive(Clone, Copy, Debug)]
struct PolicyResearchHints {
    technology: Option<TechnologyId>,
    civic: Option<CivicId>,
}

impl PolicyCatalog {
    pub(crate) fn build_research_hints(&mut self, domains: &Domains) {
        self.research_hints = Some(
            self.values()
                .map(|definition| PolicyResearchHints {
                    technology: definition
                        .requirements
                        .technology
                        .as_ref()
                        .and_then(|key| domains.technologies.id(key)),
                    civic: definition
                        .requirements
                        .civic
                        .as_ref()
                        .and_then(|key| domains.civics.id(key)),
                })
                .collect(),
        );
    }

    pub(crate) fn requirements_met(
        &self,
        id: PolicyId,
        definition: &PolicyDef,
        player: &Player,
    ) -> bool {
        let requirements = &definition.requirements;
        let Some(hints) = &self.research_hints else {
            return crate::query::requirements_met(player, requirements);
        };
        let hints = hints[id.index()];
        requirements.technology.as_deref().is_none_or(|key| {
            player
                .technologies
                .contains_with_hint(hints.technology, key)
        }) && requirements
            .civic
            .as_deref()
            .is_none_or(|key| player.civics.contains_with_hint(hints.civic, key))
            && requirements
                .resource
                .as_deref()
                .is_none_or(|key| crate::query::has_resource(player, key))
    }

    pub(crate) fn successor_civic_completed(&self, key: &str, player: &Player) -> bool {
        self.identified(key).is_some_and(|(id, successor)| {
            successor.requirements.civic.as_deref().is_some_and(|key| {
                let hint = self
                    .research_hints
                    .as_ref()
                    .and_then(|hints| hints[id.index()].civic);
                player.civics.contains_with_hint(hint, key)
            })
        })
    }

    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&PolicyDef>
    where
        Key: Borrow<Q>,
    {
        self.names.search(key).ok().map(|i| &self.definitions[i])
    }

    pub(crate) fn identified<Q: Ord + ?Sized>(&self, key: &Q) -> Option<(PolicyId, &PolicyDef)>
    where
        Key: Borrow<Q>,
    {
        let index = self.names.search(key).ok()?;
        Some((PolicyId::from_index(index), &self.definitions[index]))
    }

    pub fn get_mut<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<&mut PolicyDef>
    where
        Key: Borrow<Q>,
    {
        let i = self.names.search(key).ok()?;
        self.research_hints = None;
        Some(&mut self.definitions[i])
    }

    pub fn contains_key<Q: Ord + ?Sized>(&self, key: &Q) -> bool
    where
        Key: Borrow<Q>,
    {
        self.names.search(key).is_ok()
    }

    pub fn insert(&mut self, key: Key, definition: PolicyDef) -> Option<PolicyDef> {
        self.research_hints = None;
        match self.names.search(&key) {
            Ok(i) => Some(std::mem::replace(&mut self.definitions[i], definition)),
            Err(i) => {
                Arc::make_mut(&mut self.names).0.insert(i, key);
                self.definitions.insert(i, definition);
                None
            }
        }
    }

    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<PolicyDef>
    where
        Key: Borrow<Q>,
    {
        let i = self.names.search(key).ok()?;
        self.research_hints = None;
        Arc::make_mut(&mut self.names).0.remove(i);
        Some(self.definitions.remove(i))
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&Key, &mut PolicyDef) -> bool) {
        self.research_hints = None;
        let kept: Vec<_> = self
            .names
            .0
            .iter()
            .zip(&mut self.definitions)
            .map(|(key, definition)| keep(key, definition))
            .collect();
        if kept.contains(&false) {
            let mut keep_keys = kept.iter();
            Arc::make_mut(&mut self.names)
                .0
                .retain(|_| *keep_keys.next().unwrap());
            let mut keep_definitions = kept.into_iter();
            self.definitions
                .retain(|_| keep_definitions.next().unwrap());
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Key, &PolicyDef)> {
        self.into_iter()
    }

    pub(crate) fn iter_identified(&self) -> impl Iterator<Item = (PolicyId, &Key, &PolicyDef)> {
        self.iter()
            .enumerate()
            .map(|(i, (key, def))| (PolicyId::from_index(i), key, def))
    }

    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.names.0.iter()
    }

    pub fn values(&self) -> impl Iterator<Item = &PolicyDef> {
        self.definitions.iter()
    }

    pub fn len(&self) -> usize {
        self.definitions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.definitions.is_empty()
    }
}

impl<'a> IntoIterator for &'a PolicyCatalog {
    type Item = (&'a Key, &'a PolicyDef);
    type IntoIter = std::iter::Zip<slice::Iter<'a, Key>, slice::Iter<'a, PolicyDef>>;

    fn into_iter(self) -> Self::IntoIter {
        self.names.0.iter().zip(&self.definitions)
    }
}

impl<Q: Ord + ?Sized> Index<&Q> for PolicyCatalog
where
    Key: Borrow<Q>,
{
    type Output = PolicyDef;

    fn index(&self, key: &Q) -> &Self::Output {
        self.get(key).expect("no entry found for key")
    }
}

impl<const N: usize> From<[(Key, PolicyDef); N]> for PolicyCatalog {
    fn from(entries: [(Key, PolicyDef); N]) -> Self {
        entries.into_iter().collect()
    }
}

impl FromIterator<(Key, PolicyDef)> for PolicyCatalog {
    fn from_iter<T: IntoIterator<Item = (Key, PolicyDef)>>(entries: T) -> Self {
        let entries: std::collections::BTreeMap<_, _> = entries.into_iter().collect();
        let (keys, definitions) = entries.into_iter().unzip();
        Self {
            names: Arc::new(PolicyNames(keys)),
            definitions,
            research_hints: None,
        }
    }
}

impl Serialize for PolicyCatalog {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self)
    }
}

impl<'de> Deserialize<'de> for PolicyCatalog {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entries = std::collections::BTreeMap::<Key, PolicyDef>::deserialize(deserializer)?;
        let (keys, definitions) = entries.into_iter().unzip();
        Ok(Self {
            names: Arc::new(PolicyNames(keys)),
            definitions,
            research_hints: None,
        })
    }
}

struct CompiledPolicy<'r> {
    prerequisites: Prerequisites<'r>,
    successors: Box<[PolicyId]>,
}

/// Policy prerequisites and successors in the immutable catalog's lexical order.
pub(super) struct CompiledPolicies<'r> {
    catalog: &'r PolicyCatalog,
    definitions: Vec<CompiledPolicy<'r>>,
}

impl<'r> CompiledPolicies<'r> {
    pub(super) fn new(catalog: &'r PolicyCatalog, construction: &CompiledConstruction<'r>) -> Self {
        Self {
            catalog,
            definitions: catalog
                .values()
                .map(|definition| CompiledPolicy {
                    prerequisites: construction.compile(&definition.requirements),
                    successors: definition
                        .eligibility
                        .obsolete_by
                        .iter()
                        .filter_map(|key| catalog.identified(key).map(|(id, _)| id))
                        .collect(),
                })
                .collect(),
        }
    }
}

pub(crate) struct PolicyPrerequisites<'a> {
    rules: &'a DecisionRules<'a>,
    player: &'a Player,
    research: ResearchCompletions<'a>,
}

impl<'a> DecisionRules<'a> {
    pub(crate) fn policy_prerequisites(
        &'a self,
        catalog: &PolicyCatalog,
        player: &'a Player,
    ) -> Option<PolicyPrerequisites<'a>> {
        std::ptr::eq(self.policies.catalog, catalog).then(|| PolicyPrerequisites {
            rules: self,
            player,
            research: self.construction.research_completions(player),
        })
    }
}

impl PolicyPrerequisites<'_> {
    pub(crate) fn requirements_met(&self, id: PolicyId) -> bool {
        self.rules.construction.requirements_met(
            &self.rules.policies.definitions[id.index()].prerequisites,
            self.player,
            &self.research,
        )
    }

    pub(crate) fn obsolete(&self, id: PolicyId) -> bool {
        let definitions = &self.rules.policies.definitions;
        definitions[id.index()].successors.iter().any(|successor| {
            definitions[successor.index()]
                .prerequisites
                .required_civic_completed(&self.research)
        })
    }
}

/// Installed cards stored as catalog IDs when bound and serialized by policy key.
#[derive(Clone, Default)]
pub struct InstalledPolicies {
    names: Option<Arc<PolicyNames>>,
    ids: Vec<PolicyId>,
    named: Vec<Key>,
    layout: Option<Box<PolicyLayout>>,
}

#[derive(Clone, Debug)]
struct PolicyLayout {
    /// Military, Economic, Diplomatic, and Wildcard positions with trailing vacancies omitted.
    /// Occupied positions point into the lexical key order of the installed cards.
    slots: [Vec<Option<usize>>; 4],
    effects_detached: bool,
    unassigned_active: Vec<Key>,
    buffered_slots: Option<[Vec<Option<Key>>; 4]>,
}

#[derive(Deserialize, Serialize)]
struct SlottedPolicies<K> {
    slots: [Vec<Option<K>>; 4],
    #[serde(default)]
    effects_detached: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unassigned_active: Vec<Key>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    buffered_slots: Option<[Vec<Option<Key>>; 4]>,
}

impl InstalledPolicies {
    pub fn contains<Q: Ord + ?Sized>(&self, key: &Q) -> bool
    where
        Key: Borrow<Q>,
    {
        match self.id(key) {
            Some(id) => self.ids.binary_search(&id).is_ok(),
            None => self
                .named
                .binary_search_by(|name| name.borrow().cmp(key))
                .is_ok(),
        }
    }

    pub fn insert(&mut self, key: Key) -> bool {
        let inserted = match self.id(&key) {
            Some(id) => insert_sorted(&mut self.ids, id),
            None => insert_sorted(&mut self.named, key),
        };
        if inserted {
            self.layout = None;
        }
        inserted
    }

    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> bool
    where
        Key: Borrow<Q>,
    {
        let removed = match self.id(key) {
            Some(id) => remove_at(&mut self.ids, |ids| ids.binary_search(&id)),
            None => remove_at(&mut self.named, |names| {
                names.binary_search_by(|name| name.borrow().cmp(key))
            }),
        };
        if removed {
            self.layout = None;
        }
        removed
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.named.clear();
        self.layout = None;
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&Key) -> bool) {
        let removed: Vec<_> = self.iter().filter(|key| !keep(key)).cloned().collect();
        for key in removed {
            self.remove(&key);
        }
    }

    /// Remove policy flags and vacate their positions, preserving all other slot assignments.
    pub(crate) fn retire(&mut self, catalog: &PolicyCatalog, retired: &BTreeSet<Key>) -> bool {
        let slotted = self.iter().any(|key| retired.contains(key));
        let unassigned = self
            .unassigned_active()
            .iter()
            .any(|key| retired.contains(key));
        let buffered = self.buffered_slots().is_some_and(|groups| {
            groups
                .iter()
                .flatten()
                .flatten()
                .any(|key| retired.contains(key))
        });
        if !slotted && !unassigned && !buffered {
            return false;
        }
        let unassigned_active = self
            .unassigned_active()
            .iter()
            .filter(|key| !retired.contains(*key))
            .cloned()
            .collect();
        if let Some(groups) = self.buffered_slots() {
            let slots = groups.each_ref().map(|group| {
                group
                    .iter()
                    .map(|key| key.as_ref().filter(|key| !retired.contains(*key)))
                    .collect()
            });
            *self = Self::buffer_slots(catalog, slots, unassigned_active);
        } else if let Some(slots) = self.slotted_keys() {
            let slots = slots.map(|group| {
                group
                    .into_iter()
                    .map(|key| key.filter(|key| !retired.contains(*key)))
                    .collect()
            });
            *self = Self::from_slots(catalog, slots, self.effects_detached(), unassigned_active);
        } else {
            self.retain(|key| !retired.contains(key));
        }
        slotted
    }

    pub fn len(&self) -> usize {
        self.ids.len() + self.named.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self) -> InstalledPolicyKeys<'_> {
        InstalledPolicyKeys {
            domain: self.names.as_deref(),
            ids: self.ids.iter().peekable(),
            named: self.named.iter().peekable(),
        }
    }

    pub fn first(&self) -> Option<&Key> {
        self.iter().next()
    }

    fn id<Q: Ord + ?Sized>(&self, key: &Q) -> Option<PolicyId>
    where
        Key: Borrow<Q>,
    {
        self.names
            .as_ref()?
            .search(key)
            .ok()
            .map(PolicyId::from_index)
    }

    fn matches(&self, catalog: &PolicyCatalog) -> bool {
        self.names
            .as_ref()
            .is_some_and(|domain| Arc::ptr_eq(domain, &catalog.names))
    }

    fn from_keys<'a>(catalog: &PolicyCatalog, keys: impl IntoIterator<Item = &'a Key>) -> Self {
        let mut bound = Self {
            names: Some(Arc::clone(&catalog.names)),
            ..Self::default()
        };
        for key in keys {
            match bound.id(key) {
                Some(id) => bound.ids.push(id),
                None => bound.named.push(key.clone()),
            }
        }
        bound.ids.sort_unstable();
        bound.ids.dedup();
        bound.named.sort_unstable();
        bound.named.dedup();
        bound
    }

    pub(crate) fn from_slots(
        catalog: &PolicyCatalog,
        slots: [Vec<Option<&Key>>; 4],
        effects_detached: bool,
        unassigned_active: Vec<Key>,
    ) -> Self {
        let mut installed = Self::from_keys(catalog, slots.iter().flatten().flatten().copied());
        installed.record_slots(slots, effects_detached, unassigned_active);
        installed
    }

    fn record_slots(
        &mut self,
        slots: [Vec<Option<&Key>>; 4],
        effects_detached: bool,
        mut unassigned_active: Vec<Key>,
    ) {
        let lexical: Vec<_> = self.iter().collect();
        let mut slots = slots.map(|group| {
            group
                .into_iter()
                .map(|key| {
                    key.map(|key| {
                        lexical
                            .binary_search(&key)
                            .expect("assigned policy is installed")
                    })
                })
                .collect::<Vec<_>>()
        });
        for group in &mut slots {
            while group.last() == Some(&None) {
                group.pop();
            }
        }
        unassigned_active.sort_unstable();
        self.layout = Some(Box::new(PolicyLayout {
            slots,
            effects_detached,
            unassigned_active,
            buffered_slots: None,
        }));
    }

    pub(crate) fn buffer_slots(
        catalog: &PolicyCatalog,
        buffered: [Vec<Option<&Key>>; 4],
        unassigned_active: Vec<Key>,
    ) -> Self {
        if buffered.iter().flatten().all(Option::is_none) && unassigned_active.is_empty() {
            return Self::default();
        }
        let mut installed = Self::from_slots(catalog, Default::default(), false, unassigned_active);
        installed.layout.as_mut().unwrap().buffered_slots =
            Some(buffered.map(|group| group.into_iter().map(|card| card.cloned()).collect()));
        installed
    }

    pub(crate) fn buffered_slots(&self) -> Option<&[Vec<Option<Key>>; 4]> {
        self.layout.as_ref()?.buffered_slots.as_ref()
    }

    pub(crate) fn slotted_keys(&self) -> Option<[Vec<Option<&Key>>; 4]> {
        let layout = self.layout.as_ref()?;
        let lexical: Vec<_> = self.iter().collect();
        Some(std::array::from_fn(|i| {
            layout.slots[i]
                .iter()
                .map(|rank| rank.map(|rank| lexical[rank]))
                .collect()
        }))
    }

    pub(crate) fn unassigned_active(&self) -> &[Key] {
        self.layout
            .as_ref()
            .map_or(&[], |layout| layout.unassigned_active.as_slice())
    }

    pub(crate) fn has_unassigned_active(&self, key: &str) -> bool {
        self.unassigned_active()
            .binary_search_by(|name| name.as_str().cmp(key))
            .is_ok()
    }

    pub(crate) fn fits_slots(&self, capacity: [u32; 4]) -> bool {
        self.layout.as_ref().is_none_or(|layout| {
            layout
                .slots
                .iter()
                .zip(capacity)
                .all(|(group, capacity)| group.len() <= capacity as usize)
        })
    }

    pub(crate) fn effects_detached(&self) -> bool {
        self.layout
            .as_ref()
            .is_some_and(|layout| layout.effects_detached)
    }

    pub(crate) fn bind(&mut self, catalog: &PolicyCatalog) {
        if !self.matches(catalog) {
            let mut rebound = Self::from_keys(catalog, self.iter());
            rebound.layout = self.layout.take();
            *self = rebound;
        }
    }

    /// Yield installed definitions in lexical order, skipping unrecognized names.
    pub(crate) fn definitions<'a>(
        &'a self,
        catalog: &'a PolicyCatalog,
    ) -> impl Iterator<Item = (&'a Key, &'a PolicyDef)> + 'a {
        self.identified_definitions(catalog)
            .map(|(_, key, definition)| (key, definition))
    }

    pub(crate) fn identified_definitions<'a>(
        &'a self,
        catalog: &'a PolicyCatalog,
    ) -> impl Iterator<Item = (PolicyId, &'a Key, &'a PolicyDef)> + 'a {
        let indexed = self.matches(catalog);
        let ids = if indexed { self.ids.as_slice() } else { &[] };
        ids.iter()
            .map(|&id| (id, catalog.names.key(id), &catalog.definitions[id.index()]))
            .chain(
                (!indexed)
                    .then(|| self.iter())
                    .into_iter()
                    .flatten()
                    .filter_map(|key| catalog.identified(key).map(|(id, def)| (id, key, def))),
            )
    }
}

fn insert_sorted<T: Ord>(items: &mut Vec<T>, item: T) -> bool {
    match items.binary_search(&item) {
        Ok(_) => false,
        Err(i) => {
            items.insert(i, item);
            true
        }
    }
}

fn remove_at<T>(items: &mut Vec<T>, search: impl FnOnce(&[T]) -> Result<usize, usize>) -> bool {
    match search(items) {
        Ok(i) => {
            items.remove(i);
            true
        }
        Err(_) => false,
    }
}

pub struct InstalledPolicyKeys<'a> {
    domain: Option<&'a PolicyNames>,
    ids: Peekable<slice::Iter<'a, PolicyId>>,
    named: Peekable<slice::Iter<'a, Key>>,
}

impl<'a> Iterator for InstalledPolicyKeys<'a> {
    type Item = &'a Key;

    fn next(&mut self) -> Option<Self::Item> {
        let Some(id) = self.ids.peek() else {
            return self.named.next();
        };
        let key = self.domain.unwrap().key(**id);
        if self.named.peek().is_some_and(|&name| name < key) {
            return self.named.next();
        }
        self.ids.next();
        Some(key)
    }
}

impl<'a> IntoIterator for &'a InstalledPolicies {
    type Item = &'a Key;
    type IntoIter = InstalledPolicyKeys<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl fmt::Debug for InstalledPolicies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(slots) = self.slotted_keys() {
            return f
                .debug_struct("InstalledPolicies")
                .field("slots", &slots)
                .field("effects_detached", &self.effects_detached())
                .field("unassigned_active", &self.unassigned_active())
                .field("buffered_slots", &self.buffered_slots())
                .finish();
        }
        f.debug_set().entries(self).finish()
    }
}

impl PartialEq for InstalledPolicies {
    fn eq(&self, other: &Self) -> bool {
        // This collection compares the assigned key set, independent of its slot layout.
        self.len() == other.len() && self.iter().eq(other)
    }
}

impl Eq for InstalledPolicies {}

impl From<BTreeSet<Key>> for InstalledPolicies {
    fn from(keys: BTreeSet<Key>) -> Self {
        Self {
            named: keys.into_iter().collect(),
            ..Self::default()
        }
    }
}

impl<const N: usize> From<[Key; N]> for InstalledPolicies {
    fn from(keys: [Key; N]) -> Self {
        keys.into_iter().collect()
    }
}

impl FromIterator<Key> for InstalledPolicies {
    fn from_iter<T: IntoIterator<Item = Key>>(keys: T) -> Self {
        let mut named: Vec<_> = keys.into_iter().collect();
        named.sort_unstable();
        named.dedup();
        Self {
            named,
            ..Self::default()
        }
    }
}

impl Extend<Key> for InstalledPolicies {
    fn extend<T: IntoIterator<Item = Key>>(&mut self, keys: T) {
        for key in keys {
            self.insert(key);
        }
    }
}

impl Serialize for InstalledPolicies {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(slots) = self.slotted_keys() {
            return SlottedPolicies {
                slots,
                effects_detached: self.effects_detached(),
                unassigned_active: self.unassigned_active().to_vec(),
                buffered_slots: self.buffered_slots().cloned(),
            }
            .serialize(serializer);
        }
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for key in self {
            sequence.serialize_element(key)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for InstalledPolicies {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Keys(Vec<Key>),
            Slotted(SlottedPolicies<Key>),
        }
        match Wire::deserialize(deserializer)? {
            Wire::Keys(keys) => Ok(keys.into_iter().collect()),
            Wire::Slotted(SlottedPolicies {
                slots,
                effects_detached,
                unassigned_active,
                buffered_slots,
            }) => {
                let assigned = slots.iter().flatten().flatten();
                let mut installed: Self = assigned.clone().cloned().collect();
                if installed.len() != assigned.count() {
                    return Err(serde::de::Error::custom("a policy occupies multiple slots"));
                }
                if unassigned_active.iter().collect::<BTreeSet<_>>().len()
                    != unassigned_active.len()
                    || unassigned_active.iter().any(|key| installed.contains(key))
                {
                    return Err(serde::de::Error::custom("duplicate active policy"));
                }
                installed.record_slots(
                    slots
                        .each_ref()
                        .map(|group| group.iter().map(Option::as_ref).collect()),
                    effects_detached,
                    unassigned_active,
                );
                installed.layout.as_mut().unwrap().buffered_slots = buffered_slots;
                Ok(installed)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ids::PlayerId,
        ordinary_content::{PolicyEffect, active_policy_effects, policy_loadout_ready},
        rules::{PolicySlot, Ruleset},
        setup::{GameConfig, new_game},
    };

    #[test]
    fn stock_research_hints_follow_policy_names_across_shifted_rules_and_saves() {
        use crate::research::planning::Compiled;

        let stock = Ruleset::stock();
        let mut authored = stock.clone();
        let domains = Domains::new(&stock);
        let original = domains.civics.id("code_of_laws").unwrap();
        authored
            .civics
            .insert("aaa_authored".into(), Default::default());
        assert_eq!(stock.id, authored.id);
        let shifted = Domains::new(&authored);
        let collision = shifted
            .civics
            .entries()
            .find_map(|(id, key)| (id == original).then_some(key.clone()))
            .unwrap();
        assert_ne!(collision, "code_of_laws");

        let mut game = new_game(&stock, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let check = |rules: &Ruleset, game: &crate::model::Game, completed| {
            let player = game.players.get(actor).unwrap();
            let (id, definition) = rules.policies.identified("discipline").unwrap();
            assert_eq!(
                rules.policies.research_hints.as_ref().unwrap()[id.index()].civic,
                Some(original)
            );
            assert_eq!(
                rules.policies.requirements_met(id, definition, player),
                completed
            );
            assert_eq!(
                rules
                    .policies
                    .successor_civic_completed("discipline", player),
                completed
            );
            assert_eq!(
                crate::ordinary_content::policy_allowed(rules, game, actor, "discipline").is_ok(),
                completed,
            );
        };
        Compiled::new(&stock, &game).bind_membership(&mut game);
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("code_of_laws".into());
        check(&stock, &game, true);

        let research = Compiled::new(&authored, &game);
        research.bind_membership(&mut game);
        let player = game.players.get_mut(actor).unwrap();
        player.civics.clear();
        player.civics.insert(collision);
        check(&authored, &game, false);
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("code_of_laws".into());
        check(&authored, &game, true);

        authored.civics.remove("code_of_laws");
        Compiled::new(&authored, &game).bind_membership(&mut game);
        check(&authored, &game, true);
        let mut loaded = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        check(&authored, &loaded, true);
        Compiled::new(&authored, &loaded).bind_membership(&mut loaded);
        check(&authored, &loaded, true);
    }

    #[test]
    fn edited_or_decoded_policy_catalogs_discard_stock_research_hints() {
        let stock = Ruleset::stock();
        let mut edited = stock.policies.clone();
        edited.get_mut("discipline").unwrap().requirements.civic = Some("authored".into());
        assert!(edited.research_hints.is_none());

        let mut edited = stock.policies.clone();
        edited.insert("discipline".into(), PolicyDef::default());
        assert!(edited.research_hints.is_none());

        let mut edited = stock.policies.clone();
        edited.remove("discipline").unwrap();
        assert!(edited.research_hints.is_none());

        let mut edited = stock.policies.clone();
        edited.retain(|_, definition| {
            definition.requirements.civic = None;
            true
        });
        assert!(edited.research_hints.is_none());

        let mut edited = stock.policies.clone();
        edited.clear();
        assert!(edited.research_hints.is_none());

        let wire = serde_json::to_vec(&stock.policies).unwrap();
        let loaded: PolicyCatalog = serde_json::from_slice(&wire).unwrap();
        assert!(loaded.research_hints.is_none());
        assert_eq!(serde_json::to_vec(&loaded).unwrap(), wire);
    }

    #[test]
    fn installed_ordinals_share_definitions_and_preserve_named_wire() {
        let mut catalog = PolicyCatalog::default();
        catalog.insert("z_card".into(), PolicyDef::default());
        catalog.insert("b_card".into(), PolicyDef::default());
        let mut selected: InstalledPolicies = ["z_card".into(), "a_unknown".into()].into();
        let wire = br#"["a_unknown","z_card"]"#;
        assert_eq!(serde_json::to_vec(&selected).unwrap(), wire);

        selected.bind(&catalog);
        assert!(selected.matches(&catalog));
        assert_eq!(selected.ids, [PolicyId::from_index(1)]);
        assert!(!selected.insert("z_card".into()));
        assert!(selected.insert("b_card".into()));
        assert!(selected.remove("b_card"));
        assert_eq!(serde_json::to_vec(&selected).unwrap(), wire);
        assert_eq!(
            serde_json::from_slice::<InstalledPolicies>(wire).unwrap(),
            selected
        );

        let original_definitions: std::collections::BTreeMap<_, _> = catalog
            .iter()
            .map(|(key, definition)| (key.clone(), definition.clone()))
            .collect();
        let catalog_json = serde_json::to_vec(&catalog).unwrap();
        assert_eq!(
            serde_json::to_vec(&original_definitions).unwrap(),
            catalog_json
        );
        let restored_catalog: PolicyCatalog = serde_json::from_slice(&catalog_json).unwrap();
        assert_eq!(serde_json::to_vec(&restored_catalog).unwrap(), catalog_json);

        let mut edited = catalog.clone();
        edited.get_mut("z_card").unwrap().name = "Edited in place".into();
        assert!(selected.matches(&edited));
        assert!(std::ptr::eq(
            selected.definitions(&edited).next().unwrap().1,
            &edited["z_card"],
        ));
        edited.insert("a_unknown".into(), PolicyDef::default());
        assert!(!selected.matches(&edited));
        assert_eq!(
            selected
                .definitions(&edited)
                .map(|(key, card)| (key.as_str(), card.name.as_str()))
                .collect::<Vec<_>>(),
            [("a_unknown", ""), ("z_card", "Edited in place")]
        );
        selected.bind(&edited);
        assert_eq!(
            selected.ids,
            [PolicyId::from_index(0), PolicyId::from_index(2)]
        );
        assert!(selected.named.is_empty());
        assert_eq!(serde_json::to_vec(&selected).unwrap(), wire);
    }

    #[test]
    fn bound_and_named_loadouts_have_the_same_effects_and_readiness() {
        let mut rules = Ruleset::stock();
        rules.policies = [
            (
                "military".into(),
                PolicyDef {
                    slot: PolicySlot::Military,
                    ..Default::default()
                },
            ),
            (
                "economic".into(),
                PolicyDef {
                    effects: vec![PolicyEffect::NoSettlers],
                    ..Default::default()
                },
            ),
        ]
        .into();
        let mut game = new_game(
            &rules,
            GameConfig {
                width: 20,
                height: 14,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        let actor = PlayerId(0);
        let player = game.players.get_mut(actor).unwrap();
        player.policies = ["military".into(), "economic".into()].into();

        let state = |game: &crate::model::Game| {
            (
                policy_loadout_ready(&rules, game, actor, None),
                active_policy_effects(&rules, game, actor)
                    .any(|effect| matches!(effect, PolicyEffect::NoSettlers)),
            )
        };
        assert_eq!(state(&game), (true, true));
        game.bind_policy_types(&rules);
        assert_eq!(state(&game), (true, true));

        // A missing definition with held slots still suspends the entire loadout.
        rules.policies.remove("military");
        assert!(!policy_loadout_ready(&rules, &game, actor, None));
        assert!(active_policy_effects(&rules, &game, actor).next().is_none());
        game.bind_policy_types(&rules);
        assert!(!policy_loadout_ready(&rules, &game, actor, None));
        assert!(active_policy_effects(&rules, &game, actor).next().is_none());
    }
}
