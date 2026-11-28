use crate::{
    ids::Id,
    model::Key,
    resources::{ResourceTypeId, ResourceTypeNames},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap};
use std::{borrow::Borrow, collections::BTreeMap, fmt, ops::Index, sync::Arc};

/// Resource balances, serialized as a lexical map of resource keys.
#[derive(Clone, Default)]
pub struct ResourceBalances {
    bound: Option<BoundBalances>,
    /// All balances before binding, or keys outside the installed catalog.
    named: BTreeMap<Key, i32>,
}

#[derive(Clone)]
struct BoundBalances {
    names: Arc<ResourceTypeNames>,
    slots: Box<[Option<i32>]>,
}

/// An installed key is scoped to the catalog of the balance that resolved it.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum BalanceKey<'a> {
    Installed(ResourceTypeId),
    Named(&'a str),
}

impl<'a> BalanceKey<'a> {
    pub(crate) fn from_name(names: Option<&Arc<ResourceTypeNames>>, key: &'a str) -> Self {
        names
            .and_then(|names| names.resolve(key))
            .map_or(Self::Named(key), Self::Installed)
    }
}

impl ResourceBalances {
    pub(super) fn empty_with_names(names: Option<&Arc<ResourceTypeNames>>) -> Self {
        let mut balances = Self::default();
        if let Some(names) = names {
            balances.bind(names);
        }
        balances
    }

    pub(crate) fn names(&self) -> Option<&Arc<ResourceTypeNames>> {
        self.bound.as_ref().map(|bound| &bound.names)
    }

    pub(crate) fn bind(&mut self, names: &Arc<ResourceTypeNames>) {
        if self
            .names()
            .is_some_and(|current| Arc::ptr_eq(current, names))
        {
            return;
        }
        if let Some(previous) = self.bound.take() {
            self.named.extend(
                previous
                    .names
                    .keys()
                    .iter()
                    .zip(previous.slots)
                    .filter_map(|(key, slot)| slot.map(|amount| (key.clone(), amount))),
            );
        }
        let mut slots = vec![None; names.keys().len()].into_boxed_slice();
        self.named.retain(|key, amount| {
            let Some(id) = names.resolve(key) else {
                return true;
            };
            slots[id.index()] = Some(*amount);
            false
        });
        self.bound = Some(BoundBalances {
            names: Arc::clone(names),
            slots,
        });
    }

    pub(crate) fn get_installed(
        &self,
        names: &Arc<ResourceTypeNames>,
        id: ResourceTypeId,
    ) -> Option<&i32> {
        match &self.bound {
            Some(bound) if Arc::ptr_eq(&bound.names, names) => {
                bound.slots.get(id.index()).and_then(Option::as_ref)
            }
            _ => self.get(names.keys().get(id.index())?),
        }
    }

    pub(super) fn resolve<'a>(&self, key: &'a str) -> BalanceKey<'a> {
        BalanceKey::from_name(self.names(), key)
    }

    pub(crate) fn get_resolved(&self, key: BalanceKey<'_>) -> Option<&i32> {
        match key {
            BalanceKey::Installed(id) => self.bound.as_ref()?.slots[id.index()].as_ref(),
            BalanceKey::Named(key) => self.named.get(key),
        }
    }

    pub(crate) fn entry_resolved(&mut self, key: BalanceKey<'_>) -> &mut i32 {
        match key {
            BalanceKey::Installed(id) => {
                self.bound.as_mut().unwrap().slots[id.index()].get_or_insert(0)
            }
            BalanceKey::Named(key) => self.named.entry(key.into()).or_default(),
        }
    }

    pub(crate) fn entry_by_name(&mut self, key: &str) -> &mut i32 {
        self.entry_resolved(self.resolve(key))
    }

    pub(crate) fn into_named(mut self) -> BTreeMap<Key, i32> {
        if let Some(bound) = self.bound {
            self.named.extend(
                bound
                    .names
                    .keys()
                    .iter()
                    .zip(bound.slots)
                    .filter_map(|(key, slot)| slot.map(|amount| (key.clone(), amount))),
            );
        }
        self.named
    }

    pub(crate) fn credit_income(&mut self, income: &Self) {
        if let (Some(stock), Some(earned)) = (&mut self.bound, &income.bound)
            && Arc::ptr_eq(&stock.names, &earned.names)
        {
            for (balance, amount) in stock.slots.iter_mut().zip(earned.slots.iter()) {
                if let Some(amount) = amount {
                    *balance = Some(balance.unwrap_or(0).saturating_add(*amount));
                }
            }
            for (key, amount) in &income.named {
                let balance = self.named.entry(key.clone()).or_default();
                *balance = balance.saturating_add(*amount);
            }
        } else {
            for (key, amount) in income.iter() {
                let balance = self.entry_by_name(key);
                *balance = balance.saturating_add(*amount);
            }
        }
    }

    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&i32>
    where
        Key: Borrow<Q>,
    {
        if let Some(bound) = &self.bound
            && let Some(id) = bound.names.resolve(key)
        {
            return bound.slots[id.index()].as_ref();
        }
        self.named.get(key)
    }

    pub fn get_mut<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<&mut i32>
    where
        Key: Borrow<Q>,
    {
        if let Some(bound) = &mut self.bound
            && let Some(id) = bound.names.resolve(key)
        {
            return bound.slots[id.index()].as_mut();
        }
        self.named.get_mut(key)
    }

    pub fn contains_key<Q: Ord + ?Sized>(&self, key: &Q) -> bool
    where
        Key: Borrow<Q>,
    {
        self.get(key).is_some()
    }

    pub(crate) fn deduct_clamped(&mut self, resource: &str, amount: i32) {
        self.deduct_resolved(self.resolve(resource), amount);
    }

    pub(crate) fn deduct_resolved(&mut self, key: BalanceKey<'_>, amount: i32) {
        debug_assert!(amount >= 0);
        let balance = match key {
            BalanceKey::Installed(id) => self.bound.as_mut().unwrap().slots[id.index()].as_mut(),
            BalanceKey::Named(key) => self.named.get_mut(key),
        };
        if let Some(balance) = balance {
            *balance = balance.saturating_sub(amount).max(0);
        }
    }

    /// Pay from stock after reservations, up to demand, without creating a missing balance.
    pub(crate) fn spend_available_up_to(
        &mut self,
        reserved: &Self,
        resource: &str,
        demand: i64,
    ) -> i32 {
        debug_assert!(demand >= 0);
        let key = self.resolve(resource);
        let reservation = match key {
            BalanceKey::Installed(id) => reserved.get_installed(self.names().unwrap(), id),
            BalanceKey::Named(name) => reserved.get(name),
        };
        let available = self
            .get_resolved(key)
            .copied()
            .unwrap_or(0)
            .saturating_sub(reservation.copied().unwrap_or(0))
            .max(0);
        let paid = i64::from(available).min(demand) as i32;
        self.deduct_resolved(key, paid);
        paid
    }

    pub fn insert(&mut self, key: Key, amount: i32) -> Option<i32> {
        if let Some(bound) = &mut self.bound
            && let Some(id) = bound.names.resolve(&key)
        {
            return bound.slots[id.index()].replace(amount);
        }
        self.named.insert(key, amount)
    }

    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<i32>
    where
        Key: Borrow<Q>,
    {
        if let Some(bound) = &mut self.bound
            && let Some(id) = bound.names.resolve(key)
        {
            return bound.slots[id.index()].take();
        }
        self.named.remove(key)
    }

    pub fn entry(&mut self, key: Key) -> ResourceBalanceEntry<'_> {
        ResourceBalanceEntry {
            balances: self,
            key,
        }
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&Key, &mut i32) -> bool) {
        if let Some(bound) = &mut self.bound {
            for (key, slot) in bound.names.keys().iter().zip(bound.slots.iter_mut()) {
                if slot.as_mut().is_some_and(|amount| !keep(key, amount)) {
                    *slot = None;
                }
            }
        }
        self.named.retain(keep);
    }

    pub fn clear(&mut self) {
        if let Some(bound) = &mut self.bound {
            bound.slots.fill(None);
        }
        self.named.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Key, &i32)> {
        let mut dense = self
            .bound
            .iter()
            .flat_map(|bound| {
                bound
                    .names
                    .keys()
                    .iter()
                    .zip(bound.slots.iter())
                    .filter_map(|(key, slot)| slot.as_ref().map(|amount| (key, amount)))
            })
            .peekable();
        let mut named = self.named.iter().peekable();
        std::iter::from_fn(move || match (dense.peek(), named.peek()) {
            (Some((key, _)), Some((extra, _))) if extra < key => named.next(),
            (Some(_), _) => dense.next(),
            (None, _) => named.next(),
        })
    }

    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.iter().map(|(key, _)| key)
    }

    pub fn values(&self) -> impl Iterator<Item = &i32> {
        self.iter().map(|(_, amount)| amount)
    }
}

pub struct ResourceBalanceEntry<'a> {
    balances: &'a mut ResourceBalances,
    key: Key,
}

impl<'a> ResourceBalanceEntry<'a> {
    pub fn or_default(self) -> &'a mut i32 {
        let Self { balances, key } = self;
        if let Some(bound) = &mut balances.bound
            && let Some(id) = bound.names.resolve(&key)
        {
            return bound.slots[id.index()].get_or_insert(0);
        }
        balances.named.entry(key).or_default()
    }
}

impl Extend<(Key, i32)> for ResourceBalances {
    fn extend<T: IntoIterator<Item = (Key, i32)>>(&mut self, iter: T) {
        for (key, amount) in iter {
            self.insert(key, amount);
        }
    }
}

impl FromIterator<(Key, i32)> for ResourceBalances {
    fn from_iter<T: IntoIterator<Item = (Key, i32)>>(iter: T) -> Self {
        Self {
            named: iter.into_iter().collect(),
            ..Self::default()
        }
    }
}

impl<const N: usize> From<[(Key, i32); N]> for ResourceBalances {
    fn from(entries: [(Key, i32); N]) -> Self {
        entries.into_iter().collect()
    }
}

impl<Q: Ord + ?Sized> Index<&Q> for ResourceBalances
where
    Key: Borrow<Q>,
{
    type Output = i32;

    fn index(&self, key: &Q) -> &Self::Output {
        self.get(key).expect("no entry found for key")
    }
}

impl fmt::Debug for ResourceBalances {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_map().entries(self.iter()).finish()
    }
}

impl PartialEq for ResourceBalances {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl Eq for ResourceBalances {}

impl Serialize for ResourceBalances {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let installed = self.bound.as_ref().map_or(0, |bound| {
            bound.slots.iter().filter(|slot| slot.is_some()).count()
        });
        let mut map = serializer.serialize_map(Some(installed + self.named.len()))?;
        for (key, amount) in self.iter() {
            map.serialize_entry(key, amount)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for ResourceBalances {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self {
            named: BTreeMap::deserialize(deserializer)?,
            ..Self::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{ResourceDef, Ruleset};

    fn catalog(keys: &[&str]) -> Arc<ResourceTypeNames> {
        let rules = Ruleset {
            resources: keys
                .iter()
                .map(|&key| (key.into(), ResourceDef::default()))
                .collect(),
            ..Ruleset::default()
        };
        ResourceTypeNames::new(&rules)
    }

    #[test]
    fn bound_resource_balances_preserve_canonical_map() {
        let names = catalog(&["amber", "coal", "iron", "silk"]);
        let wire = r#"{"amber":0,"custom":-17,"iron":3,"wool":1}"#;
        let authored: ResourceBalances = serde_json::from_str(wire).unwrap();
        assert_eq!(
            authored.get_installed(&names, names.resolve("iron").unwrap()),
            Some(&3)
        );
        let mut bound = authored.clone();
        bound.bind(&names);
        assert_eq!(bound, authored);
        assert_eq!(serde_json::to_string(&bound).unwrap(), wire);
        assert_eq!(
            bound.get_installed(&names, names.resolve("coal").unwrap()),
            None
        );
        assert_eq!(
            bound.get_installed(&names, names.resolve("amber").unwrap()),
            Some(&0)
        );

        assert_eq!(bound.remove("amber"), Some(0));
        assert_eq!(bound.get("amber"), None);
        *bound.entry("amber".into()).or_default() += 4;
        assert_eq!(bound.insert("custom".into(), 5), Some(-17));
        bound.retain(|key, _| key != "iron");
        assert_eq!(
            serde_json::to_string(&bound).unwrap(),
            r#"{"amber":4,"custom":5,"wool":1}"#
        );
        bound.clear();
        assert!(bound.is_empty());
        assert_eq!(serde_json::to_string(&bound).unwrap(), "{}");
    }

    #[test]
    fn custom_resource_balances_rebind_by_name() {
        let original = catalog(&["amber", "coal", "custom", "iron"]);
        let foreign = catalog(&["coal", "custom", "wool"]);
        let mut balances: ResourceBalances = [
            ("custom".into(), 12),
            ("iron".into(), -4),
            ("wool".into(), 0),
        ]
        .into_iter()
        .collect();
        balances.bind(&original);
        let custom = foreign.resolve("custom").unwrap();
        let wool = foreign.resolve("wool").unwrap();
        assert_ne!(original.resolve("custom"), Some(custom));
        assert_eq!(balances.get_installed(&foreign, custom), Some(&12));
        assert_eq!(balances.get_installed(&foreign, wool), Some(&0));
        let before = balances.clone();
        balances.bind(&foreign);
        assert_eq!(balances, before);
        assert_eq!(balances.get_installed(&foreign, custom), Some(&12));
        assert_eq!(balances.get_installed(&foreign, wool), Some(&0));
        assert_eq!(balances.get("iron"), Some(&-4));
        assert_eq!(balances.get("amber"), None);
    }

    #[test]
    fn income_credit_preserves_keys_and_saturates_across_catalogs() {
        let stock_names = catalog(&["amber", "coal", "iron"]);
        let income_names = catalog(&["coal", "iron"]);
        let mut stock = ResourceBalances::from([("iron".into(), i32::MAX - 1)]);
        stock.bind(&stock_names);
        let mut income =
            ResourceBalances::from([("coal".into(), 3), ("iron".into(), 2), ("ore".into(), 5)]);
        income.bind(&income_names);
        stock.credit_income(&income);
        assert_eq!(stock.get("amber"), None);
        assert_eq!(stock.get("coal"), Some(&3));
        assert_eq!(stock.get("iron"), Some(&i32::MAX));
        assert_eq!(stock.get("ore"), Some(&5));

        income.bind(&stock_names);
        stock.credit_income(&income);
        assert_eq!(stock.get("amber"), None);
        assert_eq!(stock.get("coal"), Some(&6));
        assert_eq!(stock.get("iron"), Some(&i32::MAX));
        assert_eq!(stock.get("ore"), Some(&10));
    }
}
