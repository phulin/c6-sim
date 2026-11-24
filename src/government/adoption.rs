//! Name-stable adoption storage with compact slots for the ordinary governments.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::Index,
    sync::Arc,
};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    ser::{SerializeMap, SerializeSeq},
};

use crate::{
    ids::merge_names,
    model::Key,
    rules::compiled_governments::{GovernmentKind, GovernmentNames, STOCK_NAMES},
};

const _: () = assert!(STOCK_NAMES.len() <= u16::BITS as usize);

#[derive(Clone, Copy)]
struct StockGovernmentId(usize);

impl StockGovernmentId {
    fn for_name(name: &str) -> Option<Self> {
        STOCK_NAMES.binary_search(&name).ok().map(Self)
    }

    fn for_kind(kind: &GovernmentKind) -> Option<Self> {
        kind.stock_index()
            .map(Self)
            .or_else(|| Self::for_name(kind.as_str()))
    }

    fn name(self) -> &'static str {
        STOCK_NAMES[self.0]
    }

    fn bit(self) -> u16 {
        1 << self.0
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct StockGovernments(u16);

impl StockGovernments {
    fn contains(self, id: StockGovernmentId) -> bool {
        self.0 & id.bit() != 0
    }

    fn insert(&mut self, id: StockGovernmentId) -> bool {
        let inserted = !self.contains(id);
        self.0 |= id.bit();
        inserted
    }

    fn iter(self) -> impl Iterator<Item = StockGovernmentId> {
        let mut bits = self.0;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let index = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(StockGovernmentId(index))
        })
    }
}

/// Adoption counts serialized as a map of government names.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct GovernmentHistory {
    present: StockGovernments,
    counts: [u32; STOCK_NAMES.len()],
    authored: BTreeMap<GovernmentKind, u32>,
}

impl GovernmentHistory {
    pub fn is_empty(&self) -> bool {
        self.present.0 == 0 && self.authored.is_empty()
    }

    pub fn len(&self) -> usize {
        self.present.0.count_ones() as usize + self.authored.len()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn get(&self, name: &str) -> Option<&u32> {
        match StockGovernmentId::for_name(name) {
            Some(id) => self.present.contains(id).then(|| &self.counts[id.0]),
            None => self.authored.get(name),
        }
    }

    pub(super) fn get_kind(&self, kind: &GovernmentKind) -> Option<&u32> {
        match StockGovernmentId::for_kind(kind) {
            Some(id) => self.present.contains(id).then(|| &self.counts[id.0]),
            None => self.authored.get(kind),
        }
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut u32> {
        match StockGovernmentId::for_name(name) {
            Some(id) => self.present.contains(id).then(|| &mut self.counts[id.0]),
            None => self.authored.get_mut(name),
        }
    }

    pub fn insert(&mut self, name: Key, count: u32) -> Option<u32> {
        match StockGovernmentId::for_name(&name) {
            Some(id) => {
                let inserted = self.present.insert(id);
                let previous = std::mem::replace(&mut self.counts[id.0], count);
                (!inserted).then_some(previous)
            }
            None => self.authored.insert(name.into(), count),
        }
    }

    pub(super) fn record_adoption(&mut self, kind: &GovernmentKind) -> u32 {
        let count = match StockGovernmentId::for_kind(kind) {
            Some(id) => {
                self.present.insert(id);
                &mut self.counts[id.0]
            }
            None => self.authored.entry(kind.clone()).or_default(),
        };
        let previous = *count;
        *count = previous.saturating_add(1);
        previous
    }

    pub(super) fn bind(&mut self, names: &Arc<GovernmentNames>) {
        if self.authored.keys().any(|kind| kind.needs_binding(names)) {
            self.authored = std::mem::take(&mut self.authored)
                .into_iter()
                .map(|(mut kind, count)| {
                    kind.bind(names);
                    (kind, count)
                })
                .collect();
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &u32)> {
        let mut stock = self.present.iter().peekable();
        let mut authored = self.authored.iter().peekable();
        std::iter::from_fn(move || {
            if let Some(id) = stock.peek().copied()
                && authored
                    .peek()
                    .is_none_or(|(name, _)| id.name() < name.as_str())
            {
                stock.next();
                Some((id.name(), &self.counts[id.0]))
            } else {
                authored.next().map(|(name, count)| (name.as_str(), count))
            }
        })
    }
}

impl Index<&str> for GovernmentHistory {
    type Output = u32;

    fn index(&self, name: &str) -> &Self::Output {
        self.get(name)
            .expect("government missing from adoption history")
    }
}

impl fmt::Debug for GovernmentHistory {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_map().entries(self.iter()).finish()
    }
}

impl Serialize for GovernmentHistory {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (name, count) in self.iter() {
            map.serialize_entry(name, count)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for GovernmentHistory {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut history = Self::default();
        for (name, count) in BTreeMap::deserialize(deserializer)? {
            history.insert(name, count);
        }
        Ok(history)
    }
}

/// Free government destinations serialized as a lexical list of government names.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FreeGovernmentDestinations {
    stock: StockGovernments,
    authored: BTreeSet<GovernmentKind>,
}

impl FreeGovernmentDestinations {
    pub fn is_empty(&self) -> bool {
        self.stock.0 == 0 && self.authored.is_empty()
    }

    pub fn len(&self) -> usize {
        self.stock.0.count_ones() as usize + self.authored.len()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn contains(&self, name: &str) -> bool {
        match StockGovernmentId::for_name(name) {
            Some(id) => self.stock.contains(id),
            None => self.authored.contains(name),
        }
    }

    pub(super) fn contains_kind(&self, kind: &GovernmentKind) -> bool {
        match StockGovernmentId::for_kind(kind) {
            Some(id) => self.stock.contains(id),
            None => self.authored.contains(kind),
        }
    }

    pub fn insert(&mut self, name: Key) -> bool {
        match StockGovernmentId::for_name(&name) {
            Some(id) => self.stock.insert(id),
            None => self.authored.insert(name.into()),
        }
    }

    pub(super) fn insert_kind(&mut self, kind: GovernmentKind) -> bool {
        match StockGovernmentId::for_kind(&kind) {
            Some(id) => self.stock.insert(id),
            None => self.authored.insert(kind),
        }
    }

    pub(super) fn bind(&mut self, names: &Arc<GovernmentNames>) {
        if self.authored.iter().any(|kind| kind.needs_binding(names)) {
            self.authored = std::mem::take(&mut self.authored)
                .into_iter()
                .map(|mut kind| {
                    kind.bind(names);
                    kind
                })
                .collect();
        }
    }

    pub fn iter<'a>(&'a self) -> impl Iterator<Item = &'a str> {
        let stock = self.stock.iter().map(|id| -> &'a str { id.name() });
        merge_names(stock, self.authored.iter().map(GovernmentKind::as_str))
    }
}

impl fmt::Debug for FreeGovernmentDestinations {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.iter()).finish()
    }
}

impl Serialize for FreeGovernmentDestinations {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for name in self.iter() {
            sequence.serialize_element(name)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for FreeGovernmentDestinations {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut destinations = Self::default();
        for name in BTreeSet::deserialize(deserializer)? {
            destinations.insert(name);
        }
        Ok(destinations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_id_names_cover_the_ordinary_ruleset_in_lexical_order() {
        let rules = crate::content::stock_ruleset();
        assert!(rules.governments.keys().map(Key::as_str).eq(STOCK_NAMES));
        let names = GovernmentNames::new(&rules);
        for (index, name) in STOCK_NAMES.into_iter().enumerate() {
            let kind = GovernmentKind::in_catalog(name, Some(&names));
            assert_eq!(kind.stock_index(), Some(index));
            assert_eq!(StockGovernmentId::for_kind(&kind).unwrap().0, index);
        }

        let mut edited = rules;
        edited
            .governments
            .insert("aaa_custom".into(), Default::default());
        let names = GovernmentNames::new(&edited);
        let kind = GovernmentKind::in_catalog("chiefdom", Some(&names));
        assert!(kind.bound_id(&names).is_some());
        assert_eq!(kind.stock_index(), None);
        assert_eq!(StockGovernmentId::for_kind(&kind).unwrap().0, 1);
    }

    #[test]
    fn legacy_adoption_history_roundtrips_stock_and_authored_counts() {
        let json = r#"{"ab_custom":7,"autocracy":0,"chiefdom":2,"civic_custom":1,"theocracy":4294967295,"zz_custom":4294967295}"#;
        let mut history: GovernmentHistory = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&history).unwrap(), json);
        assert_eq!(history.len(), 6);
        assert_eq!(history.get("autocracy"), Some(&0));
        assert_eq!(history.get("oligarchy"), None);
        assert_eq!(*history.get_mut("ab_custom").unwrap(), 7);

        let mut rules = crate::content::stock_ruleset();
        rules
            .governments
            .insert("civic_custom".into(), Default::default());
        let names = GovernmentNames::new(&rules);
        history.bind(&names);
        let kind = |key| GovernmentKind::in_catalog(key, Some(&names));
        assert_eq!(
            history
                .authored
                .get_key_value("civic_custom")
                .unwrap()
                .0
                .bound_id(&names),
            names.resolve("civic_custom")
        );
        assert_eq!(history.record_adoption(&kind("autocracy")), 0);
        assert_eq!(history.record_adoption(&kind("civic_custom")), 1);
        for name in ["theocracy", "zz_custom"] {
            assert_eq!(history.record_adoption(&kind(name)), u32::MAX);
            assert_eq!(history[name], u32::MAX);
        }
        assert_eq!(history["autocracy"], 1);
        assert_eq!(history["civic_custom"], 2);
        assert_eq!(history.record_adoption(&kind("new_custom")), 0);
        assert_eq!(history["new_custom"], 1);
        history.clear();
        assert!(history.is_empty());
        assert_eq!(serde_json::to_string(&history).unwrap(), "{}");
    }

    #[test]
    fn legacy_free_destinations_roundtrip_stock_and_authored_names() {
        let json = r#"["ab_custom","autocracy","civic_custom","theocracy","zz_custom"]"#;
        let mut destinations: FreeGovernmentDestinations = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&destinations).unwrap(), json);
        assert_eq!(destinations.len(), 5);
        for name in ["autocracy", "civic_custom"] {
            assert!(destinations.contains(name));
            destinations.insert_kind(name.into());
            assert!(!destinations.insert(name.into()));
        }
        for name in ["democracy", "new_custom"] {
            assert!(!destinations.contains(name));
            destinations.insert_kind(name.into());
            assert!(destinations.contains(name));
        }
        assert_eq!(destinations.len(), 7);
        destinations.clear();
        assert!(destinations.is_empty());
        assert_eq!(serde_json::to_string(&destinations).unwrap(), "[]");
    }
}
