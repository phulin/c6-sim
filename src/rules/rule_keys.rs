//! Lexical identities shared by compiled rule catalogs.
use crate::{ids::Id, model::Key};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    borrow::Borrow,
    cmp::Ordering,
    collections::BTreeMap,
    hash::{Hash, Hasher},
    marker::PhantomData,
    sync::Arc,
};

/// The immutable name table that gives each ordinal its meaning.
#[derive(Clone, Debug)]
pub(crate) struct RuleNames<I> {
    keys: Vec<Key>,
    id: PhantomData<I>,
}

impl<I: Id> RuleNames<I> {
    pub(super) fn from_map<V>(map: &BTreeMap<Key, V>) -> Arc<Self> {
        Self::from_keys(map.keys().cloned().collect())
    }

    pub(super) fn from_keys(keys: Vec<Key>) -> Arc<Self> {
        Arc::new(Self {
            keys,
            id: PhantomData,
        })
    }

    pub(super) fn keys_mut(&mut self) -> &mut Vec<Key> {
        &mut self.keys
    }

    pub(super) fn matches_map<V>(&self, map: &BTreeMap<Key, V>) -> bool {
        self.keys.len() == map.len() && self.keys.iter().eq(map.keys())
    }

    pub(crate) fn resolve<Q: Ord + ?Sized>(&self, key: &Q) -> Option<I>
    where
        Key: Borrow<Q>,
    {
        self.search(key).ok().map(I::from_index)
    }

    pub(super) fn search<Q: Ord + ?Sized>(&self, key: &Q) -> Result<usize, usize>
    where
        Key: Borrow<Q>,
    {
        self.keys
            .binary_search_by(|candidate| candidate.borrow().cmp(key))
    }

    pub(crate) fn key(&self, id: I) -> &Key {
        &self.keys[id.index()]
    }

    pub(crate) fn keys(&self) -> &[Key] {
        &self.keys
    }

    pub(super) fn bound_key(self: &Arc<Self>, id: I) -> RuleKey<I> {
        RuleKey::Bound {
            names: Arc::clone(self),
            id,
        }
    }
}

#[derive(Clone)]
pub(super) enum RuleKey<I> {
    Named(Box<str>),
    Bound { names: Arc<RuleNames<I>>, id: I },
    Missing(Arc<MissingRuleKey<I>>),
}

/// A name known to be absent from one installed table. The lexical key
/// remains available for saves and lookups in other name tables.
pub(super) struct MissingRuleKey<I> {
    names: Arc<RuleNames<I>>,
    key: Box<str>,
}

impl<I: Id> RuleKey<I> {
    pub(super) fn as_str(&self) -> &str {
        match self {
            Self::Named(key) => key,
            Self::Bound { names, id } => names.key(*id),
            Self::Missing(missing) => &missing.key,
        }
    }

    pub(super) fn bound_id(&self, domain: &Arc<RuleNames<I>>) -> Option<I> {
        match self {
            Self::Bound { names, id } if Arc::ptr_eq(names, domain) => Some(*id),
            _ => None,
        }
    }

    pub(super) fn id_for(&self, names: &Arc<RuleNames<I>>) -> Option<I> {
        self.bound_id(names)
            .or_else(|| names.resolve(self.as_str()))
    }

    pub(super) fn id_for_remembering_missing(&self, names: &Arc<RuleNames<I>>) -> Option<I> {
        match self {
            Self::Bound { names: source, id } if Arc::ptr_eq(source, names) => Some(*id),
            Self::Missing(missing) if Arc::ptr_eq(&missing.names, names) => None,
            _ => names.resolve(self.as_str()),
        }
    }

    pub(super) fn bind_remembering_missing(&mut self, names: &Arc<RuleNames<I>>) {
        if matches!(self, Self::Missing(missing) if Arc::ptr_eq(&missing.names, names)) {
            return;
        }
        self.bind(names);
        if let Self::Named(key) = self {
            *self = Self::Missing(Arc::new(MissingRuleKey {
                names: Arc::clone(names),
                key: std::mem::take(key),
            }));
        }
    }

    pub(super) fn bind(&mut self, names: &Arc<RuleNames<I>>) {
        if self.bound_id(names).is_some() {
            return;
        }
        if let Some(id) = names.resolve(self.as_str()) {
            *self = names.bound_key(id);
        } else {
            self.unbind();
        }
    }

    pub(super) fn unbind(&mut self) {
        if !matches!(self, Self::Named(_)) {
            *self = Self::Named(self.as_str().into());
        }
    }
}

impl<I: Id> PartialEq for RuleKey<I> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl<I: Id> Eq for RuleKey<I> {}

impl<I: Id> Ord for RuleKey<I> {
    fn cmp(&self, other: &Self) -> Ordering {
        if let Self::Bound { names, id } = self
            && let Some(other_id) = other.bound_id(names)
        {
            return id.cmp(&other_id);
        }
        self.as_str().cmp(other.as_str())
    }
}

impl<I: Id> PartialOrd for RuleKey<I> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<I: Id> Hash for RuleKey<I> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl<I: Id> Serialize for RuleKey<I> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de, I> Deserialize<'de> for RuleKey<I> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|key| Self::Named(key.into_boxed_str()))
    }
}

/// Keep the public, domain-specific key APIs aligned with their shared representation.
macro_rules! rule_kind {
    ($(#[$meta:meta])* $kind:ident, $id:ident, $names:ident) => {
        $crate::rules::rule_keys::rule_kind!(@id $(#[$meta])* $kind, pub(crate) $id, $names);
    };
    ($(#[$meta:meta])* $kind:ident, pub $id:ident, $names:ident $(, $bind:ident)?) => {
        $crate::rules::rule_keys::rule_kind!(@id $(#[$meta])* $kind, pub $id, $names $(, $bind)?);
    };
    (@id $(#[$meta:meta])* $kind:ident, $visibility:vis $id:ident, $names:ident $(, $bind:ident)?) => {
        /// An ordinal in an installed catalog's lexical key order.
        #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
        $visibility struct $id(usize);

        impl $crate::ids::Id for $id {
            fn from_index(index: usize) -> Self {
                Self(index)
            }

            fn index(self) -> usize {
                self.0
            }
        }

        $crate::rules::rule_keys::rule_kind!(@with_id $(#[$meta])* $kind, $id, $names $(, $bind)?);
    };
    (@with_id $(#[$meta:meta])* $kind:ident, $id:ident, $names:ident $(, $bind:ident)?) => {
        pub(crate) type $names = $crate::rules::rule_keys::RuleNames<$id>;

        $(#[$meta])*
        #[derive(Clone, Eq, Hash, Ord, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize)]
        #[serde(transparent)]
        pub struct $kind($crate::rules::rule_keys::RuleKey<$id>);

        impl $kind {
            pub fn as_str(&self) -> &str {
                self.0.as_str()
            }

            pub(crate) fn bind(&mut self, names: &std::sync::Arc<$names>) {
                $crate::rules::rule_keys::rule_kind!(@bind self.0, names $(, $bind)?);
            }
        }

        impl Default for $kind {
            fn default() -> Self {
                "".into()
            }
        }

        impl std::ops::Deref for $kind {
            type Target = str;

            fn deref(&self) -> &str {
                self.as_str()
            }
        }

        impl From<$crate::model::Key> for $kind {
            fn from(key: $crate::model::Key) -> Self {
                Self($crate::rules::rule_keys::RuleKey::Named(key.into_boxed_str()))
            }
        }

        impl From<&str> for $kind {
            fn from(key: &str) -> Self {
                Self($crate::rules::rule_keys::RuleKey::Named(key.into()))
            }
        }

        impl From<&$crate::model::Key> for $kind {
            fn from(key: &$crate::model::Key) -> Self {
                key.as_str().into()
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

        impl PartialEq<&str> for $kind {
            fn eq(&self, other: &&str) -> bool {
                self.as_str() == *other
            }
        }

        impl PartialEq<$crate::model::Key> for $kind {
            fn eq(&self, other: &$crate::model::Key) -> bool {
                self.as_str() == other
            }
        }
    };
    (@bind $key:expr, $names:expr) => {
        $key.bind($names)
    };
    (@bind $key:expr, $names:expr, $bind:ident) => {
        $key.$bind($names)
    };
}
pub(super) use rule_kind;
