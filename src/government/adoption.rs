//! Compact government adoption state with stable serialized keys.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::Index,
};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    ser::{SerializeMap, SerializeSeq},
};

use super::GovernmentKind;

const _: () = assert!(GovernmentKind::ALL.len() <= u16::BITS as usize);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct GovernmentSet(u16);

impl GovernmentSet {
    fn is_empty(self) -> bool {
        self.0 == 0
    }

    fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    fn contains(self, kind: GovernmentKind) -> bool {
        self.0 & (1 << kind.index()) != 0
    }

    fn insert(&mut self, kind: GovernmentKind) -> bool {
        let inserted = !self.contains(kind);
        self.0 |= 1 << kind.index();
        inserted
    }

    fn iter(self) -> impl Iterator<Item = GovernmentKind> {
        let mut bits = self.0;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let index = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(GovernmentKind::ALL[index])
        })
    }
}

/// Adoption counts serialized as a map of government names.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct GovernmentHistory {
    present: GovernmentSet,
    counts: [u32; GovernmentKind::ALL.len()],
}

impl GovernmentHistory {
    pub fn is_empty(&self) -> bool {
        self.present.is_empty()
    }

    pub fn len(&self) -> usize {
        self.present.len()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn get(&self, kind: GovernmentKind) -> Option<&u32> {
        self.present
            .contains(kind)
            .then(|| &self.counts[kind.index()])
    }

    pub fn get_mut(&mut self, kind: GovernmentKind) -> Option<&mut u32> {
        self.present
            .contains(kind)
            .then(|| &mut self.counts[kind.index()])
    }

    pub fn insert(&mut self, kind: GovernmentKind, count: u32) -> Option<u32> {
        let inserted = self.present.insert(kind);
        let previous = std::mem::replace(&mut self.counts[kind.index()], count);
        (!inserted).then_some(previous)
    }

    pub(super) fn record_adoption(&mut self, kind: GovernmentKind) -> u32 {
        self.present.insert(kind);
        let count = &mut self.counts[kind.index()];
        let previous = *count;
        *count = previous.saturating_add(1);
        previous
    }

    pub fn iter(&self) -> impl Iterator<Item = (GovernmentKind, &u32)> {
        self.present
            .iter()
            .map(|kind| (kind, &self.counts[kind.index()]))
    }
}

impl Index<GovernmentKind> for GovernmentHistory {
    type Output = u32;

    fn index(&self, kind: GovernmentKind) -> &Self::Output {
        self.get(kind)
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
        for (kind, count) in self.iter() {
            map.serialize_entry(&kind, count)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for GovernmentHistory {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut history = Self::default();
        for (kind, count) in BTreeMap::deserialize(deserializer)? {
            history.insert(kind, count);
        }
        Ok(history)
    }
}

/// Free government destinations serialized as a lexical list of government names.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FreeGovernmentDestinations(GovernmentSet);

impl FreeGovernmentDestinations {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn contains(&self, kind: GovernmentKind) -> bool {
        self.0.contains(kind)
    }

    pub fn insert(&mut self, kind: GovernmentKind) -> bool {
        self.0.insert(kind)
    }

    pub fn iter(&self) -> impl Iterator<Item = GovernmentKind> {
        self.0.iter()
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
        for kind in self.iter() {
            sequence.serialize_element(&kind)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for FreeGovernmentDestinations {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut destinations = Self::default();
        for kind in BTreeSet::deserialize(deserializer)? {
            destinations.insert(kind);
        }
        Ok(destinations)
    }
}

#[cfg(test)]
mod tests {
    use super::{GovernmentKind::*, *};

    #[test]
    fn legacy_adoption_history_preserves_counts_and_order() {
        let json = r#"{"autocracy":0,"chiefdom":2,"theocracy":4294967295}"#;
        let mut history: GovernmentHistory = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&history).unwrap(), json);
        assert_eq!(history.len(), 3);
        assert_eq!(history.get(Autocracy), Some(&0));
        assert_eq!(history.get(Oligarchy), None);
        assert_eq!(*history.get_mut(Chiefdom).unwrap(), 2);
        assert_eq!(history.record_adoption(Autocracy), 0);
        assert_eq!(history.record_adoption(Theocracy), u32::MAX);
        assert_eq!(history[Theocracy], u32::MAX);
        assert_eq!(history[Autocracy], 1);
        assert_eq!(history.record_adoption(Oligarchy), 0);
        assert_eq!(history[Oligarchy], 1);
        history.clear();
        assert!(history.is_empty());
        assert_eq!(serde_json::to_string(&history).unwrap(), "{}");
    }
}
