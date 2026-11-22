//! Dense installed policy definitions and sparse player loadouts.
use super::PolicyDef;
use crate::{ids::Id, model::Key};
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
}

impl PolicyCatalog {
    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&PolicyDef>
    where
        Key: Borrow<Q>,
    {
        self.names.search(key).ok().map(|i| &self.definitions[i])
    }

    pub fn get_mut<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<&mut PolicyDef>
    where
        Key: Borrow<Q>,
    {
        self.names
            .search(key)
            .ok()
            .map(|i| &mut self.definitions[i])
    }

    pub fn contains_key<Q: Ord + ?Sized>(&self, key: &Q) -> bool
    where
        Key: Borrow<Q>,
    {
        self.names.search(key).is_ok()
    }

    pub fn insert(&mut self, key: Key, definition: PolicyDef) -> Option<PolicyDef> {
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
        Arc::make_mut(&mut self.names).0.remove(i);
        Some(self.definitions.remove(i))
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&Key, &mut PolicyDef) -> bool) {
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
        })
    }
}

/// Installed cards serialized as a lexical array of policy keys.
#[derive(Clone, Default)]
pub struct InstalledPolicies {
    names: Option<Arc<PolicyNames>>,
    ids: Vec<PolicyId>,
    named: Vec<Key>,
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
        match self.id(&key) {
            Some(id) => insert_sorted(&mut self.ids, id),
            None => insert_sorted(&mut self.named, key),
        }
    }

    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> bool
    where
        Key: Borrow<Q>,
    {
        match self.id(key) {
            Some(id) => remove_at(&mut self.ids, |ids| ids.binary_search(&id)),
            None => remove_at(&mut self.named, |names| {
                names.binary_search_by(|name| name.borrow().cmp(key))
            }),
        }
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.named.clear();
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&Key) -> bool) {
        let removed: Vec<_> = self.iter().filter(|key| !keep(key)).cloned().collect();
        for key in removed {
            self.remove(&key);
        }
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

    pub(crate) fn from_keys<'a>(
        catalog: &PolicyCatalog,
        keys: impl IntoIterator<Item = &'a Key>,
    ) -> Self {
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

    pub(crate) fn bind(&mut self, catalog: &PolicyCatalog) {
        if !self.matches(catalog) {
            *self = Self::from_keys(catalog, self.iter());
        }
    }

    /// Yield installed definitions in lexical order, skipping unrecognized names.
    pub(crate) fn definitions<'a>(
        &'a self,
        catalog: &'a PolicyCatalog,
    ) -> impl Iterator<Item = (&'a Key, &'a PolicyDef)> + 'a {
        let indexed = self.matches(catalog);
        let ids = if indexed { self.ids.as_slice() } else { &[] };
        ids.iter()
            .map(|&id| (catalog.names.key(id), &catalog.definitions[id.index()]))
            .chain(
                (!indexed)
                    .then(|| self.iter())
                    .into_iter()
                    .flatten()
                    .filter_map(|key| catalog.get(key).map(|def| (key, def))),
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
        f.debug_set().entries(self).finish()
    }
}

impl PartialEq for InstalledPolicies {
    fn eq(&self, other: &Self) -> bool {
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
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for key in self {
            sequence.serialize_element(key)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for InstalledPolicies {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Vec::<Key>::deserialize(deserializer)?.into_iter().collect())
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
                policy_loadout_ready(&rules, game, actor),
                active_policy_effects(&rules, game, actor)
                    .any(|effect| matches!(effect, PolicyEffect::NoSettlers)),
            )
        };
        assert_eq!(state(&game), (true, true));
        game.bind_policy_types(&rules);
        assert_eq!(state(&game), (true, true));

        // A missing definition with held slots still suspends the entire loadout.
        rules.policies.remove("military");
        assert!(!policy_loadout_ready(&rules, &game, actor));
        assert!(active_policy_effects(&rules, &game, actor).next().is_none());
        game.bind_policy_types(&rules);
        assert!(!policy_loadout_ready(&rules, &game, actor));
        assert!(active_policy_effects(&rules, &game, actor).next().is_none());
    }
}
