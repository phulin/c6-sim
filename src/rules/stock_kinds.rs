//! Stock content identities declared as enums, and flat tables indexed by them.
//!
//! Variants are declared in lexical key order, so the derived ordering matches
//! the authored key order and each discriminant is the table index.
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, MapAccess, Visitor},
    ser::SerializeMap,
};
use std::{fmt, marker::PhantomData};

/// A stock content kind: a dense, ordered enum with a stable content key.
pub trait StockKind: crate::ids::Id + 'static {
    /// Every kind, in index order.
    const ALL: &'static [Self];
    fn as_str(self) -> &'static str;
    fn from_key(key: &str) -> Option<Self>;
}

macro_rules! stock_kind {
    ($(#[$meta:meta])* $kind:ident, $what:literal { $($variant:ident = $key:literal),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u16)]
        pub enum $kind {
            $($variant),*
        }

        impl $kind {
            /// Every kind, in index order.
            pub const ALL: &'static [Self] = &[$($kind::$variant),*];
            const NAMES: &'static [&'static str] = &[$($key),*];

            pub const fn index(self) -> usize {
                self as usize
            }

            pub const fn as_str(self) -> &'static str {
                Self::NAMES[self as usize]
            }

            pub fn from_key(key: &str) -> Option<Self> {
                Self::NAMES
                    .binary_search(&key)
                    .ok()
                    .map(|index| Self::ALL[index])
            }
        }

        impl $crate::rules::stock_kinds::StockKind for $kind {
            const ALL: &'static [Self] = $kind::ALL;

            fn as_str(self) -> &'static str {
                Self::NAMES[self as usize]
            }

            fn from_key(key: &str) -> Option<Self> {
                $kind::from_key(key)
            }
        }

        impl $crate::ids::Id for $kind {
            fn from_index(index: usize) -> Self {
                Self::ALL[index]
            }

            fn index(self) -> usize {
                self as usize
            }
        }

        impl AsRef<str> for $kind {
            fn as_ref(&self) -> &str {
                self.as_str()
            }
        }

        impl std::fmt::Debug for $kind {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                std::fmt::Debug::fmt(self.as_str(), formatter)
            }
        }

        impl std::fmt::Display for $kind {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $kind {
            type Err = String;

            fn from_str(key: &str) -> Result<Self, String> {
                Self::from_key(key).ok_or_else(|| format!(concat!("unknown ", $what, " {}"), key))
            }
        }

        impl serde::Serialize for $kind {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $kind {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let key = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
                key.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}
pub(crate) use stock_kind;

/// Definitions indexed by kind. Absent kinds are not installed in this ruleset.
#[derive(Clone, PartialEq, Eq)]
pub struct KindMap<K, V> {
    slots: Vec<Option<V>>,
    len: usize,
    kind: PhantomData<K>,
}

impl<K: StockKind, V> KindMap<K, V> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, kind: K) -> Option<&V> {
        self.slots.get(kind.index())?.as_ref()
    }

    pub fn get_mut(&mut self, kind: K) -> Option<&mut V> {
        self.slots.get_mut(kind.index())?.as_mut()
    }

    pub fn contains_key(&self, kind: K) -> bool {
        self.get(kind).is_some()
    }

    pub fn insert(&mut self, kind: K, value: V) -> Option<V> {
        if self.slots.len() <= kind.index() {
            self.slots.resize_with(K::ALL.len(), || None);
        }
        let previous = self.slots[kind.index()].replace(value);
        if previous.is_none() {
            self.len += 1;
        }
        previous
    }

    pub fn remove(&mut self, kind: K) -> Option<V> {
        let removed = self.slots.get_mut(kind.index())?.take();
        if removed.is_some() {
            self.len -= 1;
        }
        removed
    }

    pub fn retain(&mut self, mut keep: impl FnMut(K, &mut V) -> bool) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if let Some(value) = slot
                && !keep(K::ALL[index], value)
            {
                *slot = None;
                self.len -= 1;
            }
        }
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.len = 0;
    }

    pub fn entry(&mut self, kind: K) -> &mut Option<V> {
        if self.slots.len() <= kind.index() {
            self.slots.resize_with(K::ALL.len(), || None);
        }
        &mut self.slots[kind.index()]
    }

    pub fn get_or_insert_with(&mut self, kind: K, value: impl FnOnce() -> V) -> &mut V {
        if !self.contains_key(kind) {
            self.insert(kind, value());
        }
        self.get_mut(kind).expect("inserted kind")
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (K, &V)> + Clone {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| slot.as_ref().map(|value| (K::ALL[index], value)))
    }

    pub fn iter_mut(&mut self) -> impl DoubleEndedIterator<Item = (K, &mut V)> {
        self.slots
            .iter_mut()
            .enumerate()
            .filter_map(|(index, slot)| slot.as_mut().map(|value| (K::ALL[index], value)))
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = K> + Clone + '_ {
        self.iter().map(|(kind, _)| kind)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> + Clone {
        self.slots.iter().filter_map(Option::as_ref)
    }

    pub fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut V> {
        self.slots.iter_mut().filter_map(Option::as_mut)
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl<K, V> Default for KindMap<K, V> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            len: 0,
            kind: PhantomData,
        }
    }
}

impl<K: StockKind, V> std::ops::Index<K> for KindMap<K, V> {
    type Output = V;

    fn index(&self, kind: K) -> &V {
        self.get(kind)
            .unwrap_or_else(|| panic!("{kind:?} is not installed"))
    }
}

impl<K: StockKind, V> FromIterator<(K, V)> for KindMap<K, V> {
    fn from_iter<T: IntoIterator<Item = (K, V)>>(entries: T) -> Self {
        let mut map = Self::new();
        for (kind, value) in entries {
            map.insert(kind, value);
        }
        map
    }
}

impl<K: StockKind, V, const N: usize> From<[(K, V); N]> for KindMap<K, V> {
    fn from(entries: [(K, V); N]) -> Self {
        entries.into_iter().collect()
    }
}

impl<K: StockKind, V: fmt::Debug> fmt::Debug for KindMap<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

/// Serialized as a map from content key to definition, in key order.
impl<K: StockKind, V: Serialize> Serialize for KindMap<K, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len))?;
        for (kind, value) in self.iter() {
            map.serialize_entry(kind.as_str(), value)?;
        }
        map.end()
    }
}

impl<'de, K: StockKind, V: Deserialize<'de>> Deserialize<'de> for KindMap<K, V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<K, V>(PhantomData<(K, V)>);
        impl<'de, K: StockKind, V: Deserialize<'de>> Visitor<'de> for Entries<K, V> {
            type Value = KindMap<K, V>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map of stock content keys")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut map = KindMap::new();
                while let Some(key) = access.next_key::<std::borrow::Cow<'de, str>>()? {
                    let kind = K::from_key(&key)
                        .ok_or_else(|| de::Error::custom(format!("unknown content key {key}")))?;
                    if map.insert(kind, access.next_value()?).is_some() {
                        return Err(de::Error::custom(format!("duplicate content key {key}")));
                    }
                }
                Ok(map)
            }
        }
        deserializer.deserialize_map(Entries(PhantomData))
    }
}
