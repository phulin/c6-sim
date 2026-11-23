//! Name-stable adoption storage for the ordinary governments and authored extensions.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::Index,
};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    ser::{SerializeMap, SerializeSeq},
};

use crate::{ids::merge_names, model::Key};

// Lexical IDs let snapshots merge stock and authored names in BTree order.
const STOCK_NAMES: [&str; 13] = [
    "autocracy",
    "chiefdom",
    "classical_republic",
    "communism",
    "corporate_libertarianism",
    "democracy",
    "digital_democracy",
    "fascism",
    "merchant_republic",
    "monarchy",
    "oligarchy",
    "synthetic_technocracy",
    "theocracy",
];
const _: () = assert!(STOCK_NAMES.len() <= u16::BITS as usize);

#[derive(Clone, Copy)]
pub(super) struct StockGovernmentId(usize);

impl StockGovernmentId {
    fn name(self) -> &'static str {
        STOCK_NAMES[self.0]
    }

    fn bit(self) -> u16 {
        1 << self.0
    }
}

#[derive(Clone, Copy)]
pub(super) enum GovernmentKey<'a> {
    Stock(StockGovernmentId),
    Authored(&'a str),
}

impl<'a> GovernmentKey<'a> {
    pub(super) fn new(name: &'a str) -> Self {
        match STOCK_NAMES.binary_search(&name) {
            Ok(index) => Self::Stock(StockGovernmentId(index)),
            Err(_) => Self::Authored(name),
        }
    }

    pub(super) fn name(self) -> &'a str {
        match self {
            Self::Stock(id) => id.name(),
            Self::Authored(name) => name,
        }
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
    authored: BTreeMap<Key, u32>,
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
        match GovernmentKey::new(name) {
            GovernmentKey::Stock(id) => self.present.contains(id).then(|| &self.counts[id.0]),
            GovernmentKey::Authored(name) => self.authored.get(name),
        }
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut u32> {
        match GovernmentKey::new(name) {
            GovernmentKey::Stock(id) => self.present.contains(id).then(|| &mut self.counts[id.0]),
            GovernmentKey::Authored(name) => self.authored.get_mut(name),
        }
    }

    pub fn insert(&mut self, name: Key, count: u32) -> Option<u32> {
        match GovernmentKey::new(&name) {
            GovernmentKey::Stock(id) => {
                let inserted = self.present.insert(id);
                let previous = std::mem::replace(&mut self.counts[id.0], count);
                (!inserted).then_some(previous)
            }
            GovernmentKey::Authored(_) => self.authored.insert(name, count),
        }
    }

    pub(super) fn record_adoption(&mut self, key: GovernmentKey<'_>) -> u32 {
        let count = match key {
            GovernmentKey::Stock(id) => {
                self.present.insert(id);
                &mut self.counts[id.0]
            }
            GovernmentKey::Authored(name) => {
                if let Some(count) = self.authored.get_mut(name) {
                    let previous = *count;
                    *count = previous.saturating_add(1);
                    return previous;
                }
                self.authored.insert(name.to_owned(), 1);
                return 0;
            }
        };
        let previous = *count;
        *count = previous.saturating_add(1);
        previous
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
    authored: BTreeSet<Key>,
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
        self.contains_key(GovernmentKey::new(name))
    }

    pub(super) fn contains_key(&self, key: GovernmentKey<'_>) -> bool {
        match key {
            GovernmentKey::Stock(id) => self.stock.contains(id),
            GovernmentKey::Authored(name) => self.authored.contains(name),
        }
    }

    pub fn insert(&mut self, name: Key) -> bool {
        match GovernmentKey::new(&name) {
            GovernmentKey::Stock(id) => self.stock.insert(id),
            GovernmentKey::Authored(_) => self.authored.insert(name),
        }
    }

    pub(super) fn open(&mut self, key: GovernmentKey<'_>) {
        match key {
            GovernmentKey::Stock(id) => {
                self.stock.insert(id);
            }
            GovernmentKey::Authored(name) => {
                if !self.authored.contains(name) {
                    self.authored.insert(name.to_owned());
                }
            }
        }
    }

    pub fn iter<'a>(&'a self) -> impl Iterator<Item = &'a str> {
        let stock = self.stock.iter().map(|id| -> &'a str { id.name() });
        merge_names(stock, self.authored.iter().map(Key::as_str))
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
        for (index, name) in STOCK_NAMES.into_iter().enumerate() {
            assert!(matches!(GovernmentKey::new(name), GovernmentKey::Stock(id) if id.0 == index));
        }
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

        assert_eq!(history.record_adoption(GovernmentKey::new("autocracy")), 0);
        assert_eq!(
            history.record_adoption(GovernmentKey::new("civic_custom")),
            1
        );
        for name in ["theocracy", "zz_custom"] {
            assert_eq!(history.record_adoption(GovernmentKey::new(name)), u32::MAX);
            assert_eq!(history[name], u32::MAX);
        }
        assert_eq!(history["autocracy"], 1);
        assert_eq!(history["civic_custom"], 2);
        assert_eq!(history.record_adoption(GovernmentKey::new("new_custom")), 0);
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
            destinations.open(GovernmentKey::new(name));
            assert!(!destinations.insert(name.into()));
        }
        for name in ["democracy", "new_custom"] {
            assert!(!destinations.contains(name));
            destinations.open(GovernmentKey::new(name));
            assert!(destinations.contains(name));
        }
        assert_eq!(destinations.len(), 7);
        destinations.clear();
        assert!(destinations.is_empty());
        assert_eq!(serde_json::to_string(&destinations).unwrap(), "[]");
    }
}
