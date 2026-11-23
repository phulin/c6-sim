use std::{
    borrow::Cow,
    collections::BTreeMap,
    fmt,
    ops::{Deref, Index},
    sync::Arc,
};

#[cfg(test)]
use std::marker::PhantomData;

use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap};

use super::{
    ResearchWork,
    membership::{CivicId, Domain, TechnologyId},
};
use crate::{ids::Id, model::Key};

#[derive(Clone)]
pub(super) enum TrackDomain {
    Technology(Arc<Domain<TechnologyId>>),
    Civic(Arc<Domain<CivicId>>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TrackId {
    Technology(TechnologyId),
    Civic(CivicId),
}

impl TrackDomain {
    fn keys(&self) -> &[Key] {
        match self {
            Self::Technology(domain) => domain.keys(),
            Self::Civic(domain) => domain.keys(),
        }
    }

    fn id(&self, key: &str) -> Option<TrackId> {
        match self {
            Self::Technology(domain) => domain.id(key).map(TrackId::Technology),
            Self::Civic(domain) => domain.id(key).map(TrackId::Civic),
        }
    }

    fn index(&self, id: TrackId) -> Option<usize> {
        match (self, id) {
            (Self::Technology(_), TrackId::Technology(id)) => Some(id.index()),
            (Self::Civic(_), TrackId::Civic(id)) => Some(id.index()),
            _ => None,
        }
    }

    fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Technology(a), Self::Technology(b)) => Arc::ptr_eq(a, b),
            (Self::Civic(a), Self::Civic(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub(super) fn resolve(&self, key: &str) -> ResearchKey {
        match self.id(key) {
            Some(id) => ResearchKey(KeyStorage::Bound(self.clone(), id)),
            None => key.into(),
        }
    }
}

/// A research selection, serialized as its rule key.
#[derive(Clone)]
pub struct ResearchKey(KeyStorage);

#[derive(Clone)]
enum KeyStorage {
    Named(Key),
    Bound(TrackDomain, TrackId),
}

impl ResearchKey {
    pub(super) fn technology(domain: &Arc<Domain<TechnologyId>>, id: TechnologyId) -> Self {
        Self(KeyStorage::Bound(
            TrackDomain::Technology(Arc::clone(domain)),
            TrackId::Technology(id),
        ))
    }

    pub(super) fn civic(domain: &Arc<Domain<CivicId>>, id: CivicId) -> Self {
        Self(KeyStorage::Bound(
            TrackDomain::Civic(Arc::clone(domain)),
            TrackId::Civic(id),
        ))
    }

    pub(super) fn technology_id(&self, domain: &Arc<Domain<TechnologyId>>) -> Option<TechnologyId> {
        match &self.0 {
            KeyStorage::Bound(TrackDomain::Technology(bound), TrackId::Technology(id))
                if Arc::ptr_eq(bound, domain) =>
            {
                Some(*id)
            }
            _ => domain.id(&**self),
        }
    }

    pub(super) fn civic_id(&self, domain: &Arc<Domain<CivicId>>) -> Option<CivicId> {
        match &self.0 {
            KeyStorage::Bound(TrackDomain::Civic(bound), TrackId::Civic(id))
                if Arc::ptr_eq(bound, domain) =>
            {
                Some(*id)
            }
            _ => domain.id(&**self),
        }
    }

    pub(super) fn bind(&mut self, domain: &TrackDomain) {
        if !matches!(&self.0, KeyStorage::Bound(bound, _) if bound.matches(domain)) {
            if let Some(id) = domain.id(self) {
                self.0 = KeyStorage::Bound(domain.clone(), id);
            } else {
                self.unbind();
            }
        }
    }

    pub(super) fn unbind(&mut self) {
        if matches!(self.0, KeyStorage::Bound(..)) {
            self.0 = KeyStorage::Named(self.to_string());
        }
    }
}

impl Deref for ResearchKey {
    type Target = str;

    fn deref(&self) -> &str {
        match &self.0 {
            KeyStorage::Named(key) => key,
            KeyStorage::Bound(domain, id) => {
                &domain.keys()[domain.index(*id).expect("research ID matches its domain")]
            }
        }
    }
}

impl From<Key> for ResearchKey {
    fn from(key: Key) -> Self {
        Self(KeyStorage::Named(key))
    }
}

impl From<&str> for ResearchKey {
    fn from(key: &str) -> Self {
        Self::from(Key::from(key))
    }
}

impl fmt::Debug for ResearchKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl fmt::Display for ResearchKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&**self, f)
    }
}

impl PartialEq for ResearchKey {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (KeyStorage::Bound(a, left), KeyStorage::Bound(b, right)) if a.matches(b) => {
                left == right
            }
            _ => **self == **other,
        }
    }
}

impl Eq for ResearchKey {}

impl Serialize for ResearchKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self)
    }
}

impl<'de> Deserialize<'de> for ResearchKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Key::deserialize(deserializer).map(Self::from)
    }
}

/// Item investments, serialized in lexical rule-key order.
#[derive(Clone)]
pub struct ResearchInvestments(InvestmentStorage);

#[derive(Clone)]
enum InvestmentStorage {
    Named(BTreeMap<Key, ResearchWork>),
    Bound(BoundInvestments),
}

#[derive(Clone)]
struct BoundInvestments {
    domain: TrackDomain,
    values: Vec<Option<ResearchWork>>,
    extra: BTreeMap<Key, ResearchWork>,
}

impl BoundInvestments {
    fn index(&self, key: &str) -> Option<usize> {
        self.domain.id(key).and_then(|id| self.domain.index(id))
    }

    fn item_index(&self, key: &ResearchKey) -> Option<usize> {
        match &key.0 {
            KeyStorage::Bound(domain, id) if self.domain.matches(domain) => self.domain.index(*id),
            _ => self.index(key),
        }
    }

    fn iter(&self) -> impl Iterator<Item = (&Key, &ResearchWork)> {
        let mut indexed = self
            .domain
            .keys()
            .iter()
            .zip(&self.values)
            .filter_map(|(key, value)| Some((key, value.as_ref()?)))
            .peekable();
        let mut extra = self.extra.iter().peekable();
        std::iter::from_fn(move || match (indexed.peek(), extra.peek()) {
            (Some((key, _)), Some((other, _))) if other < key => extra.next(),
            (Some(_), _) => indexed.next(),
            (None, _) => extra.next(),
        })
    }
}

#[cfg(test)]
pub(super) struct InvestmentLookup<'a, I> {
    investments: &'a ResearchInvestments,
    indexed: Option<&'a BoundInvestments>,
    marker: PhantomData<I>,
}

#[cfg(test)]
impl<I: Id> InvestmentLookup<'_, I> {
    pub(super) fn invested<'a>(&self, id: I, key: impl FnOnce() -> &'a str) -> i32 {
        let amount = match self.indexed {
            Some(bound) => match bound.values.get(id.index()) {
                Some(value) => value.as_ref(),
                None if bound.extra.is_empty() => None,
                None => bound.extra.get(key()),
            },
            None => self.investments.get(key()),
        };
        amount.copied().unwrap_or_default().hundredths()
    }
}

impl ResearchInvestments {
    pub(super) fn resolve(&self, key: &str) -> ResearchKey {
        match &self.0 {
            InvestmentStorage::Named(_) => key.into(),
            InvestmentStorage::Bound(bound) => bound.domain.resolve(key),
        }
    }

    pub fn get(&self, key: &str) -> Option<&ResearchWork> {
        match &self.0 {
            InvestmentStorage::Named(values) => values.get(key),
            InvestmentStorage::Bound(bound) => match bound.index(key) {
                Some(index) => bound.values[index].as_ref(),
                None => bound.extra.get(key),
            },
        }
    }

    pub fn insert(&mut self, key: Key, amount: i32) -> Option<ResearchWork> {
        self.insert_name(Cow::Owned(key), amount.into())
    }

    pub(super) fn insert_key(&mut self, key: &str, amount: ResearchWork) -> Option<ResearchWork> {
        self.insert_name(Cow::Borrowed(key), amount)
    }

    fn insert_name(&mut self, key: Cow<'_, str>, amount: ResearchWork) -> Option<ResearchWork> {
        match &mut self.0 {
            InvestmentStorage::Named(values) => values.insert(key.into_owned(), amount),
            InvestmentStorage::Bound(bound) => match bound.index(&key) {
                Some(index) => bound.values[index].replace(amount),
                None => bound.extra.insert(key.into_owned(), amount),
            },
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<ResearchWork> {
        match &mut self.0 {
            InvestmentStorage::Named(values) => values.remove(key),
            InvestmentStorage::Bound(bound) => match bound.index(key) {
                Some(index) => bound.values[index].take(),
                None => bound.extra.remove(key),
            },
        }
    }

    pub fn retain<F: FnMut(&Key, &mut ResearchWork) -> bool>(&mut self, mut keep: F) {
        match &mut self.0 {
            InvestmentStorage::Named(values) => values.retain(keep),
            InvestmentStorage::Bound(bound) => {
                let mut indexed = bound.domain.keys().iter().zip(&mut bound.values).peekable();
                let mut retain_before = |limit: Option<&Key>, keep: &mut F| {
                    while let Some((key, value)) =
                        indexed.next_if(|(key, _)| limit.is_none_or(|limit| *key < limit))
                    {
                        if value.as_mut().is_some_and(|amount| !keep(key, amount)) {
                            *value = None;
                        }
                    }
                };
                bound.extra.retain(|key, amount| {
                    retain_before(Some(key), &mut keep);
                    keep(key, amount)
                });
                retain_before(None, &mut keep);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }

    pub fn values(&self) -> impl Iterator<Item = &ResearchWork> {
        self.iter().map(|(_, value)| value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Key, &ResearchWork)> {
        let (named, bound) = match &self.0 {
            InvestmentStorage::Named(values) => (Some(values), None),
            InvestmentStorage::Bound(bound) => (None, Some(bound)),
        };
        named
            .into_iter()
            .flatten()
            .chain(bound.into_iter().flat_map(BoundInvestments::iter))
    }

    pub(super) fn invested_item(&self, key: &ResearchKey) -> ResearchWork {
        let value = match &self.0 {
            InvestmentStorage::Named(values) => values.get(&**key),
            InvestmentStorage::Bound(bound) => match bound.item_index(key) {
                Some(index) => bound.values[index].as_ref(),
                None => bound.extra.get(&**key),
            },
        };
        value.copied().unwrap_or_default()
    }

    pub(super) fn increase(&mut self, key: &str, amount: ResearchWork) {
        if let InvestmentStorage::Bound(bound) = &mut self.0
            && let Some(index) = bound.index(key)
        {
            let invested = bound.values[index].get_or_insert(ResearchWork::ZERO);
            *invested = invested.add(amount);
        } else {
            self.increase_named(key, amount);
        }
    }

    pub(super) fn set_item(&mut self, key: &ResearchKey, amount: ResearchWork) {
        if let InvestmentStorage::Bound(bound) = &mut self.0
            && let Some(index) = bound.item_index(key)
        {
            bound.values[index] = Some(amount);
        } else {
            self.insert_key(key, amount);
        }
    }

    fn increase_named(&mut self, key: &str, amount: ResearchWork) {
        let values = match &mut self.0 {
            InvestmentStorage::Named(values) => values,
            InvestmentStorage::Bound(bound) => &mut bound.extra,
        };
        if let Some(value) = values.get_mut(key) {
            *value = value.add(amount);
        } else {
            values.insert(key.into(), amount);
        }
    }

    #[cfg(test)]
    pub(super) fn lookup_technology(
        &self,
        domain: &Arc<Domain<TechnologyId>>,
    ) -> InvestmentLookup<'_, TechnologyId> {
        self.lookup(|own| matches!(own, TrackDomain::Technology(own) if Arc::ptr_eq(own, domain)))
    }

    #[cfg(test)]
    pub(super) fn lookup_civic(
        &self,
        domain: &Arc<Domain<CivicId>>,
    ) -> InvestmentLookup<'_, CivicId> {
        self.lookup(|own| matches!(own, TrackDomain::Civic(own) if Arc::ptr_eq(own, domain)))
    }

    #[cfg(test)]
    fn lookup<I>(&self, same_domain: impl FnOnce(&TrackDomain) -> bool) -> InvestmentLookup<'_, I> {
        let indexed = match &self.0 {
            InvestmentStorage::Bound(bound) if same_domain(&bound.domain) => Some(bound),
            _ => None,
        };
        InvestmentLookup {
            investments: self,
            indexed,
            marker: PhantomData,
        }
    }

    pub(super) fn bind(&mut self, domain: &TrackDomain) {
        if matches!(&self.0, InvestmentStorage::Bound(bound) if bound.domain.matches(domain)) {
            return;
        }
        let mut values = Self(InvestmentStorage::Bound(BoundInvestments {
            domain: domain.clone(),
            values: vec![None; domain.keys().len()],
            extra: BTreeMap::new(),
        }));
        for (key, amount) in self.iter() {
            values.insert_key(key, *amount);
        }
        *self = values;
    }

    pub(super) fn unbind(&mut self) {
        if matches!(self.0, InvestmentStorage::Bound(_)) {
            self.0 = InvestmentStorage::Named(
                self.iter()
                    .map(|(key, amount)| (key.clone(), *amount))
                    .collect(),
            );
        }
    }
}

impl Default for ResearchInvestments {
    fn default() -> Self {
        Self(InvestmentStorage::Named(BTreeMap::new()))
    }
}

impl Index<&str> for ResearchInvestments {
    type Output = ResearchWork;

    fn index(&self, key: &str) -> &ResearchWork {
        self.get(key).expect("no entry found for key")
    }
}

impl fmt::Debug for ResearchInvestments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl PartialEq for ResearchInvestments {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl Eq for ResearchInvestments {}

impl Serialize for ResearchInvestments {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.iter().count()))?;
        for (key, amount) in self.iter() {
            map.serialize_entry(key, amount)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for ResearchInvestments {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeMap::deserialize(deserializer).map(|values| Self(InvestmentStorage::Named(values)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::research::ResearchTrack;

    #[test]
    fn bound_track_round_trips_named_fields_in_lexical_order() {
        let json = concat!(
            r#"{"selected":"mining","destination":"writing","investments":"#,
            r#"{"animal_husbandry":0,"mining":50,"mining_custom":77,"pottery":-1},"#,
            r#""overflow":12,"additional_completions":0}"#,
        );
        let mut track: ResearchTrack = serde_json::from_str(json).unwrap();
        let domain = Arc::new(Domain::new(
            &["animal_husbandry", "mining", "pottery", "writing"]
                .map(|key| (key.into(), ()))
                .into(),
        ));
        track.bind(&TrackDomain::Technology(Arc::clone(&domain)));

        assert_eq!(track.selected.as_deref(), Some("mining"));
        assert_eq!(track.destination.as_deref(), Some("writing"));
        assert_eq!(
            track.investments.get("animal_husbandry"),
            Some(&ResearchWork::ZERO)
        );
        assert_eq!(track.investments.get("missing"), None);
        assert_eq!(track.invested("missing"), 0);
        let lookup = track.investments.lookup_technology(&domain);
        let mining = domain.id("mining").unwrap();
        assert_eq!(lookup.invested(mining, || panic!("bound ID")), 50);

        let encoded = serde_json::to_string(&track).unwrap();
        assert_eq!(encoded, json);
        let restored: ResearchTrack = serde_json::from_str(&encoded).unwrap();
        assert_eq!(track, restored);
        track.unbind();
        assert_eq!(track, restored);
    }

    #[test]
    fn foreign_catalog_ids_fall_back_to_names_before_and_after_rebinding() {
        let first = Arc::new(Domain::new(&[("b".into(), ())].into()));
        let second = Arc::new(Domain::new(
            &[("a".into(), ()), ("b".into(), ()), ("c".into(), ())].into(),
        ));
        let mut track = ResearchTrack {
            selected: Some("b".into()),
            destination: Some("c".into()),
            ..ResearchTrack::default()
        };
        track.investments.insert("b".into(), 13);
        track.investments.insert("c".into(), 29);
        track.bind(&TrackDomain::Civic(Arc::clone(&first)));

        let first_b = first.id("b").unwrap();
        let second_b = second.id("b").unwrap();
        assert_ne!(first_b, second_b);
        let first_selection = track.selected.clone().unwrap();
        assert_eq!(first_selection.civic_id(&first), Some(first_b));
        assert_eq!(first_selection.civic_id(&second), Some(second_b));
        let lookup = track.investments.lookup_civic(&second);
        assert_eq!(lookup.invested(first_b, || "a"), 0);
        assert_eq!(lookup.invested(second_b, || "b"), 13);
        let second_c = second.id("c").unwrap();
        assert_eq!(lookup.invested(second_c, || "c"), 29);

        track.bind(&TrackDomain::Civic(Arc::clone(&second)));
        track.investments.set_item(&first_selection, 25.into());
        let lookup = track.investments.lookup_civic(&second);
        assert_eq!(lookup.invested(second_b, || panic!("bound ID")), 25);
        assert_eq!(track.destination.unwrap().civic_id(&second), Some(second_c));
    }
}
