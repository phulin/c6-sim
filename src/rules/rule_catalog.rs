//! Lexical rule definitions and their shared installed identities.
use super::rule_keys::{RuleKey, RuleNames};
use crate::{ids::Id, model::Key};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{borrow::Borrow, collections::BTreeMap, fmt, iter::Zip, ops::Index, slice, sync::Arc};

/// Rule definitions stored in lexical key order and serialized as a named map.
#[derive(Clone)]
pub struct RuleCatalog<V, I: Id> {
    names: Arc<RuleNames<I>>,
    definitions: Vec<V>,
}

impl<V, I: Id> RuleCatalog<V, I> {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn names(&self) -> Arc<RuleNames<I>> {
        Arc::clone(&self.names)
    }

    pub(super) fn has_names(&self, names: &Arc<RuleNames<I>>) -> bool {
        Arc::ptr_eq(&self.names, names)
    }

    pub(super) fn name_table(&self) -> &Arc<RuleNames<I>> {
        &self.names
    }

    pub(super) fn get_by_key(&self, key: &RuleKey<I>) -> Option<&V> {
        self.definitions.get(key.id_for(&self.names)?.index())
    }

    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        Key: Borrow<Q>,
    {
        self.names.search(key).ok().map(|i| &self.definitions[i])
    }

    pub fn get_key_value<Q: Ord + ?Sized>(&self, key: &Q) -> Option<(&Key, &V)>
    where
        Key: Borrow<Q>,
    {
        self.names
            .search(key)
            .ok()
            .map(|i| (&self.names.keys()[i], &self.definitions[i]))
    }

    pub fn get_mut<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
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

    fn insert_at(&mut self, index: usize, key: Key, definition: V) {
        Arc::make_mut(&mut self.names).keys_mut().insert(index, key);
        self.definitions.insert(index, definition);
    }

    pub fn insert(&mut self, key: Key, definition: V) -> Option<V> {
        match self.names.search(&key) {
            Ok(i) => Some(std::mem::replace(&mut self.definitions[i], definition)),
            Err(i) => {
                self.insert_at(i, key, definition);
                None
            }
        }
    }

    pub fn entry(&mut self, key: Key) -> RuleEntry<'_, V, I> {
        let position = self.names.search(&key);
        RuleEntry {
            catalog: self,
            key,
            position,
        }
    }

    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        Key: Borrow<Q>,
    {
        let i = self.names.search(key).ok()?;
        Arc::make_mut(&mut self.names).keys_mut().remove(i);
        Some(self.definitions.remove(i))
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&Key, &mut V) -> bool) {
        let kept: Vec<_> = self.iter_mut().map(|(key, def)| keep(key, def)).collect();
        if kept.contains(&false) {
            let mut keep_keys = kept.iter();
            Arc::make_mut(&mut self.names)
                .keys_mut()
                .retain(|_| *keep_keys.next().unwrap());
            let mut keep_definitions = kept.into_iter();
            self.definitions
                .retain(|_| keep_definitions.next().unwrap());
        }
    }

    pub fn clear(&mut self) {
        if !self.is_empty() {
            *self = Self::default();
        }
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&Key, &V)> + ExactSizeIterator {
        self.into_iter()
    }

    pub fn iter_mut(
        &mut self,
    ) -> impl DoubleEndedIterator<Item = (&Key, &mut V)> + ExactSizeIterator {
        self.into_iter()
    }

    pub fn keys(&self) -> slice::Iter<'_, Key> {
        self.names.keys().iter()
    }

    pub fn values(&self) -> slice::Iter<'_, V> {
        self.definitions.iter()
    }

    pub fn values_mut(&mut self) -> slice::IterMut<'_, V> {
        self.definitions.iter_mut()
    }

    pub fn len(&self) -> usize {
        self.definitions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.definitions.is_empty()
    }
}

/// A map entry with a single lookup for an authored ruleset key.
pub struct RuleEntry<'a, V, I: Id> {
    catalog: &'a mut RuleCatalog<V, I>,
    key: Key,
    position: Result<usize, usize>,
}

impl<'a, V, I: Id> RuleEntry<'a, V, I> {
    pub fn key(&self) -> &Key {
        &self.key
    }

    pub fn and_modify(self, edit: impl FnOnce(&mut V)) -> Self {
        if let Ok(index) = self.position {
            edit(&mut self.catalog.definitions[index]);
        }
        self
    }

    pub fn or_insert(self, definition: V) -> &'a mut V {
        self.or_insert_with(|| definition)
    }

    pub fn or_insert_with(self, definition: impl FnOnce() -> V) -> &'a mut V {
        self.or_insert_with_key(|_| definition())
    }

    pub fn or_insert_with_key(self, definition: impl FnOnce(&Key) -> V) -> &'a mut V {
        let index = match self.position {
            Ok(index) => index,
            Err(index) => {
                let definition = definition(&self.key);
                self.catalog.insert_at(index, self.key, definition);
                index
            }
        };
        &mut self.catalog.definitions[index]
    }

    pub fn or_default(self) -> &'a mut V
    where
        V: Default,
    {
        self.or_insert_with(V::default)
    }
}

impl<V, I: Id> Default for RuleCatalog<V, I> {
    fn default() -> Self {
        Self {
            names: RuleNames::from_keys(Vec::new()),
            definitions: Vec::new(),
        }
    }
}

impl<V: fmt::Debug, I: Id> fmt::Debug for RuleCatalog<V, I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self).finish()
    }
}

impl<V, I: Id, Q: Ord + ?Sized> Index<&Q> for RuleCatalog<V, I>
where
    Key: Borrow<Q>,
{
    type Output = V;

    fn index(&self, key: &Q) -> &Self::Output {
        self.get(key).expect("no entry found for key")
    }
}

impl<'a, V, I: Id> IntoIterator for &'a RuleCatalog<V, I> {
    type Item = (&'a Key, &'a V);
    type IntoIter = Zip<slice::Iter<'a, Key>, slice::Iter<'a, V>>;

    fn into_iter(self) -> Self::IntoIter {
        self.names.keys().iter().zip(&self.definitions)
    }
}

impl<'a, V, I: Id> IntoIterator for &'a mut RuleCatalog<V, I> {
    type Item = (&'a Key, &'a mut V);
    type IntoIter = Zip<slice::Iter<'a, Key>, slice::IterMut<'a, V>>;

    fn into_iter(self) -> Self::IntoIter {
        self.names.keys().iter().zip(&mut self.definitions)
    }
}

impl<V, I: Id> From<BTreeMap<Key, V>> for RuleCatalog<V, I> {
    fn from(entries: BTreeMap<Key, V>) -> Self {
        let (keys, definitions) = entries.into_iter().unzip();
        Self {
            names: RuleNames::from_keys(keys),
            definitions,
        }
    }
}

impl<V, I: Id, const N: usize> From<[(Key, V); N]> for RuleCatalog<V, I> {
    fn from(entries: [(Key, V); N]) -> Self {
        entries.into_iter().collect()
    }
}

impl<V, I: Id> FromIterator<(Key, V)> for RuleCatalog<V, I> {
    fn from_iter<T: IntoIterator<Item = (Key, V)>>(entries: T) -> Self {
        BTreeMap::from_iter(entries).into()
    }
}

impl<V: Serialize, I: Id> Serialize for RuleCatalog<V, I> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self)
    }
}

impl<'de, V: Deserialize<'de>, I: Id> Deserialize<'de> for RuleCatalog<V, I> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeMap::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{UnitCatalog, UnitDef};
    use std::collections::BTreeMap;

    fn definition(cost: i32) -> UnitDef {
        UnitDef {
            cost,
            ..UnitDef::default()
        }
    }

    #[test]
    fn authored_unit_catalog_keeps_the_named_map_wire_format() {
        let entries = [
            ("zulu".into(), definition(1)),
            ("alpha".into(), definition(2)),
        ];
        let mut catalog = UnitCatalog::from(entries.clone());
        let mut map = BTreeMap::from(entries);
        for (key, unit) in &mut catalog {
            map.get_mut(key).unwrap().sight = 3;
            unit.sight = 3;
        }
        for unit in catalog.values_mut() {
            unit.movement += 1;
        }
        for unit in map.values_mut() {
            unit.movement += 1;
        }
        let names = catalog.names();
        catalog
            .entry("alpha".into())
            .and_modify(|unit| unit.cost = 4)
            .or_default();
        map.get_mut("alpha").unwrap().cost = 4;
        catalog.retain(|_, _| true);
        assert!(catalog.has_names(&names));
        assert_eq!(catalog.get_key_value("alpha").unwrap().0, "alpha");
        assert_eq!(catalog["alpha"].cost, 4);
        catalog
            .entry("middle".into())
            .or_insert_with(|| definition(5));
        map.insert("middle".into(), definition(5));
        catalog.retain(|key, _| key != "zulu");
        map.remove("zulu");
        assert!(!catalog.has_names(&names));

        let old_json = serde_json::to_string(&map).unwrap();
        assert_eq!(serde_json::to_string(&catalog).unwrap(), old_json);
        let loaded: UnitCatalog = serde_json::from_str(&old_json).unwrap();
        assert_eq!(serde_json::to_string(&loaded).unwrap(), old_json);
    }

    #[test]
    fn unit_ordinals_are_checked_against_their_catalog() {
        let mut catalog = UnitCatalog::from([
            ("shared".into(), definition(1)),
            ("zulu".into(), definition(2)),
        ]);
        let names = catalog.names();
        let bound = names.kind("shared");
        let distinct = UnitCatalog::from([
            ("shared".into(), definition(10)),
            ("zulu".into(), definition(20)),
        ]);
        assert!(!distinct.has_names(&names));
        assert_eq!(distinct.get_kind(&bound).unwrap().cost, 10);
        assert_eq!(distinct.get_kind(&"shared".into()).unwrap().cost, 10);

        let unchanged = catalog.clone();
        catalog.insert("shared".into(), definition(3));
        assert!(catalog.has_names(&names));
        assert_eq!(catalog.get_kind(&bound).unwrap().cost, 3);
        assert_eq!(unchanged.get_kind(&bound).unwrap().cost, 1);

        catalog.insert("before".into(), definition(4));
        assert!(!catalog.has_names(&names));
        assert_eq!(bound.as_str(), "shared");
        assert_eq!(catalog.get_kind(&bound).unwrap().cost, 3);
        assert_eq!(catalog.remove("shared").unwrap().cost, 3);
        assert!(catalog.get_kind(&bound).is_none());
        assert_eq!(unchanged.get_kind(&bound).unwrap().cost, 1);
    }
}
