use std::{
    borrow::{Borrow, Cow},
    collections::{BTreeMap, BTreeSet},
    fmt,
    marker::PhantomData,
    sync::Arc,
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeSeq};

use crate::{
    ids::{Id, merge_names},
    model::Key,
    rules::Ruleset,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TechnologyId(usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CivicId(usize);

impl Id for TechnologyId {
    fn from_index(index: usize) -> Self {
        Self(index)
    }

    fn index(self) -> usize {
        self.0
    }
}

impl Id for CivicId {
    fn from_index(index: usize) -> Self {
        Self(index)
    }

    fn index(self) -> usize {
        self.0
    }
}

/// Lexical rule keys shared by a compiled track and the players bound to it.
pub(crate) struct Domain<I> {
    keys: Vec<Key>,
    marker: PhantomData<I>,
}

impl<I: Id> Domain<I> {
    pub(super) fn new<T>(definitions: &BTreeMap<Key, T>) -> Self {
        Self {
            keys: definitions.keys().cloned().collect(),
            marker: PhantomData,
        }
    }

    pub(super) fn keys(&self) -> &[Key] {
        &self.keys
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (I, &Key)> {
        self.keys
            .iter()
            .enumerate()
            .map(|(index, key)| (I::from_index(index), key))
    }

    pub(crate) fn id<Q: Ord + ?Sized>(&self, key: &Q) -> Option<I>
    where
        Key: Borrow<Q>,
    {
        self.keys
            .binary_search_by(|candidate| candidate.borrow().cmp(key))
            .ok()
            .map(I::from_index)
    }
}

/// Shared immutable definition domains. Future Era layouts use these same IDs.
pub(crate) struct Domains {
    pub(crate) technologies: Arc<Domain<TechnologyId>>,
    pub(crate) civics: Arc<Domain<CivicId>>,
}

impl Domains {
    pub(crate) fn new(rules: &Ruleset) -> Self {
        Self {
            technologies: Arc::new(Domain::new(&rules.technologies)),
            civics: Arc::new(Domain::new(&rules.civics)),
        }
    }
}

/// Research membership serialized as a lexical array of rule keys.
#[derive(Clone)]
pub struct ResearchMembership<I>(Storage<I>);

/// Research membership used to track completed Technology and Civics.
pub type Completions<I> = ResearchMembership<I>;

#[derive(Clone)]
enum Storage<I> {
    Named(BTreeSet<Key>),
    Bound(Bound<I>),
}

#[derive(Clone)]
pub(crate) struct Bound<I> {
    domain: Arc<Domain<I>>,
    words: Vec<u64>,
    // Authored fixtures can use names outside the ruleset's definitions.
    extra: BTreeSet<Key>,
    len: usize,
}

impl<I: Id> Bound<I> {
    fn contains_id(&self, id: I) -> bool {
        self.words[id.index() / 64] & (1 << (id.index() % 64)) != 0
    }

    fn set(&mut self, id: I, known: bool) -> bool {
        let word = &mut self.words[id.index() / 64];
        let mask = 1 << (id.index() % 64);
        let previous = *word & mask != 0;
        if known {
            *word |= mask;
            self.len += usize::from(!previous);
        } else {
            *word &= !mask;
            self.len -= usize::from(previous);
        }
        known != previous
    }

    fn iter(&self) -> impl Iterator<Item = &Key> {
        let dense = self
            .words
            .iter()
            .enumerate()
            .flat_map(move |(index, &word)| {
                let mut bits = word;
                std::iter::from_fn(move || {
                    if bits == 0 {
                        return None;
                    }
                    let bit = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    Some(&self.domain.keys[index * 64 + bit])
                })
            });
        merge_names(dense, self.extra.iter())
    }
}

/// An indexed view can only read bits from the domain that produced its IDs.
pub(crate) enum MembershipLookup<'a, I> {
    Bound(&'a Bound<I>),
    ByName(&'a ResearchMembership<I>),
}

impl<I: Id> MembershipLookup<'_, I> {
    pub(crate) fn contains<'a>(&self, id: I, key: impl FnOnce() -> &'a str) -> bool {
        match self {
            Self::Bound(set) if id.index() < set.domain.keys.len() => set.contains_id(id),
            Self::Bound(set) => !set.extra.is_empty() && set.extra.contains(key()),
            Self::ByName(set) => set.contains(key()),
        }
    }

    /// The caller has already determined that the key has no definition in this domain.
    pub(crate) fn contains_undefined(&self, key: &str) -> bool {
        match self {
            Self::Bound(set) => set.extra.contains(key),
            Self::ByName(set) => set.contains(key),
        }
    }
}

impl<I: Id> ResearchMembership<I> {
    pub fn contains<Q: Ord + ?Sized>(&self, key: &Q) -> bool
    where
        Key: Borrow<Q>,
    {
        match &self.0 {
            Storage::Named(set) => set.contains(key),
            Storage::Bound(set) => {
                (set.len > 0 && set.domain.id(key).is_some_and(|id| set.contains_id(id)))
                    || set.extra.contains(key)
            }
        }
    }

    /// A catalog hint can point into a different lexical domain after a rules edit.
    pub(crate) fn contains_with_hint(&self, id: Option<I>, key: &str) -> bool {
        if let Storage::Bound(set) = &self.0 {
            if set.len == 0 {
                return set.extra.contains(key);
            }
            if let Some(id) = id
                && set
                    .domain
                    .keys
                    .get(id.index())
                    .is_some_and(|name| name == key)
            {
                return set.contains_id(id);
            }
        }
        self.contains(key)
    }

    pub fn insert(&mut self, key: Key) -> bool {
        self.insert_name(Cow::Owned(key))
    }

    pub(crate) fn insert_key(&mut self, key: &str) -> bool {
        self.insert_name(Cow::Borrowed(key))
    }

    fn insert_name(&mut self, key: Cow<'_, str>) -> bool {
        match &mut self.0 {
            Storage::Named(set) => set.insert(key.into_owned()),
            Storage::Bound(set) => match set.domain.id(key.as_ref()) {
                Some(id) => set.set(id, true),
                None => set.extra.insert(key.into_owned()),
            },
        }
    }

    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> bool
    where
        Key: Borrow<Q>,
    {
        match &mut self.0 {
            Storage::Named(set) => set.remove(key),
            Storage::Bound(set) => match set.domain.id(key) {
                Some(id) => set.set(id, false),
                None => set.extra.remove(key),
            },
        }
    }

    pub fn clear(&mut self) {
        match &mut self.0 {
            Storage::Named(set) => set.clear(),
            Storage::Bound(set) => {
                set.words.fill(0);
                set.extra.clear();
                set.len = 0;
            }
        }
    }

    pub fn len(&self) -> usize {
        match &self.0 {
            Storage::Named(set) => set.len(),
            Storage::Bound(set) => set.len + set.extra.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &Key> {
        let (named, bound) = match &self.0 {
            Storage::Named(set) => (Some(set), None),
            Storage::Bound(set) => (None, Some(set)),
        };
        named
            .into_iter()
            .flatten()
            .chain(bound.into_iter().flat_map(Bound::iter))
    }

    pub fn first(&self) -> Option<&Key> {
        self.iter().next()
    }

    pub fn difference<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = &'a Key> {
        self.iter().filter(|key| !other.contains(*key))
    }

    pub fn union<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = &'a Key> {
        merge_names(self.iter(), other.iter())
    }

    pub(crate) fn lookup(&self, domain: &Arc<Domain<I>>) -> MembershipLookup<'_, I> {
        match &self.0 {
            Storage::Bound(set) if Arc::ptr_eq(&set.domain, domain) => MembershipLookup::Bound(set),
            _ => MembershipLookup::ByName(self),
        }
    }

    pub(super) fn bind(&mut self, domain: &Arc<Domain<I>>) {
        if matches!(self.lookup(domain), MembershipLookup::Bound(_)) {
            return;
        }
        let mut bound = Self(Storage::Bound(Bound {
            domain: Arc::clone(domain),
            words: vec![0; domain.keys.len().div_ceil(64)],
            extra: BTreeSet::new(),
            len: 0,
        }));
        for key in self.iter() {
            bound.insert_key(key);
        }
        *self = bound;
    }

    pub(super) fn unbind(&mut self) {
        if let Storage::Bound(_) = self.0 {
            self.0 = Storage::Named(self.iter().cloned().collect());
        }
    }
}

impl<I> Default for ResearchMembership<I> {
    fn default() -> Self {
        Self(Storage::Named(BTreeSet::new()))
    }
}

impl<I: Id> fmt::Debug for ResearchMembership<I> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.iter()).finish()
    }
}

impl<I: Id> PartialEq for ResearchMembership<I> {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Storage::Bound(left), Storage::Bound(right))
                if Arc::ptr_eq(&left.domain, &right.domain) =>
            {
                left.words == right.words && left.extra == right.extra
            }
            _ => self.len() == other.len() && self.iter().eq(other.iter()),
        }
    }
}

impl<I: Id> Eq for ResearchMembership<I> {}

impl<I> From<BTreeSet<Key>> for ResearchMembership<I> {
    fn from(keys: BTreeSet<Key>) -> Self {
        Self(Storage::Named(keys))
    }
}

impl<I, const N: usize> From<[Key; N]> for ResearchMembership<I> {
    fn from(keys: [Key; N]) -> Self {
        BTreeSet::from(keys).into()
    }
}

impl<I> FromIterator<Key> for ResearchMembership<I> {
    fn from_iter<T: IntoIterator<Item = Key>>(keys: T) -> Self {
        BTreeSet::from_iter(keys).into()
    }
}

impl<I: Id> Extend<Key> for ResearchMembership<I> {
    fn extend<T: IntoIterator<Item = Key>>(&mut self, keys: T) {
        for key in keys {
            self.insert(key);
        }
    }
}

impl<I: Id> Serialize for ResearchMembership<I> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for key in self.iter() {
            sequence.serialize_element(key)?;
        }
        sequence.end()
    }
}

impl<'de, I> Deserialize<'de> for ResearchMembership<I> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeSet::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_storage_roundtrips_with_lexical_names_and_retains_unknowns() {
        let definitions = (0..70).map(|i| (format!("rule_{i:02}"), ())).collect();
        let domain = Arc::new(Domain::<TechnologyId>::new(&definitions));
        let mut completed: ResearchMembership<_> =
            ["rule_64", "aaa", "rule_63", "zzz"].map(Key::from).into();
        completed.bind(&domain);
        assert!(completed.insert("rule_63b".into()));
        assert!(!completed.insert("rule_63".into()));
        assert!(!completed.insert("rule_63b".into()));
        assert!(!completed.remove("rule_62"));
        assert_eq!(completed.len(), 5);
        let json = serde_json::to_string(&completed).unwrap();
        assert_eq!(json, r#"["aaa","rule_63","rule_63b","rule_64","zzz"]"#);
        let restored: ResearchMembership<TechnologyId> = serde_json::from_str(&json).unwrap();
        assert!(matches!(restored.0, Storage::Named(_)));
        assert_eq!(completed, restored);
        let mut boosted = ResearchMembership::from(["rule_64", "rule_65"].map(Key::from));
        boosted.bind(&domain);
        assert_eq!(boosted.first().map(Key::as_str), Some("rule_64"));
        assert!(
            boosted
                .difference(&completed)
                .map(Key::as_str)
                .eq(["rule_65"])
        );
        assert!(
            completed
                .union(&boosted)
                .map(Key::as_str)
                .eq(["aaa", "rule_63", "rule_63b", "rule_64", "rule_65", "zzz"])
        );
        assert!(completed.remove("rule_64"));
        assert!(completed.remove("rule_63b"));
        assert_eq!(completed.len(), 3);
        completed.clear();
        assert!(completed.is_empty());
        assert!(completed.iter().next().is_none());
    }

    #[test]
    fn a_changed_domain_never_reads_another_domains_bits() {
        let first = Arc::new(Domain::<CivicId>::new(&[("b".into(), ())].into()));
        let second = Arc::new(Domain::<CivicId>::new(
            &[("a".into(), ()), ("b".into(), ()), ("c".into(), ())].into(),
        ));
        let mut completed: ResearchMembership<_> = ["b", "c"].map(Key::from).into();
        completed.bind(&first);
        let b = first.id("b").unwrap();
        assert!(completed.lookup(&first).contains(b, || panic!("known ID")));
        assert_eq!(b, second.id("a").unwrap());
        for (key, known) in [("a", false), ("b", true), ("c", true)] {
            assert_eq!(
                completed
                    .lookup(&second)
                    .contains(second.id(key).unwrap(), || key),
                known
            );
        }
        completed.bind(&second);
        let c = second.id("c").unwrap();
        assert!(completed.lookup(&second).contains(c, || panic!("known ID")));
        completed.bind(&first);
        let c_outside_first = CivicId::from_index(first.keys().len());
        assert!(completed.lookup(&first).contains(c_outside_first, || "c"));
        completed.unbind();
        assert!(matches!(completed.0, Storage::Named(_)));
        assert!(completed.iter().map(Key::as_str).eq(["b", "c"]));
    }
}
