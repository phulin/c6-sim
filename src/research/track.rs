use std::{collections::BTreeMap, fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{
    ResearchKind, ResearchWork,
    membership::{CivicId, TechnologyId},
};

/// A stock item in either research tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResearchKey {
    Technology(TechnologyId),
    Civic(CivicId),
}

impl ResearchKey {
    pub const fn kind(self) -> ResearchKind {
        match self {
            Self::Technology(_) => ResearchKind::Technology,
            Self::Civic(_) => ResearchKind::Civic,
        }
    }

    pub const fn technology(self) -> Option<TechnologyId> {
        match self {
            Self::Technology(id) => Some(id),
            Self::Civic(_) => None,
        }
    }

    pub const fn civic(self) -> Option<CivicId> {
        match self {
            Self::Civic(id) => Some(id),
            Self::Technology(_) => None,
        }
    }

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Technology(id) => id.index(),
            Self::Civic(id) => id.index(),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Technology(id) => id.as_str(),
            Self::Civic(id) => id.as_str(),
        }
    }
}

impl From<TechnologyId> for ResearchKey {
    fn from(id: TechnologyId) -> Self {
        Self::Technology(id)
    }
}

impl From<CivicId> for ResearchKey {
    fn from(id: CivicId) -> Self {
        Self::Civic(id)
    }
}

impl fmt::Display for ResearchKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ResearchKey {
    type Err = String;

    fn from_str(key: &str) -> Result<Self, Self::Err> {
        TechnologyId::from_key(key)
            .map(Self::Technology)
            .or_else(|| CivicId::from_key(key).map(Self::Civic))
            .ok_or_else(|| format!("unknown research {key}"))
    }
}

impl Serialize for ResearchKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ResearchKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
        name.parse().map_err(serde::de::Error::custom)
    }
}

/// Item investments serialized as a map in research key order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ResearchInvestments(BTreeMap<ResearchKey, ResearchWork>);

impl ResearchInvestments {
    pub fn get(&self, key: &ResearchKey) -> Option<&ResearchWork> {
        self.0.get(key)
    }

    pub fn insert(&mut self, key: ResearchKey, amount: i32) -> Option<ResearchWork> {
        self.insert_key(&key, amount.into())
    }

    pub(super) fn insert_key(
        &mut self,
        key: &ResearchKey,
        amount: ResearchWork,
    ) -> Option<ResearchWork> {
        self.0.insert(*key, amount)
    }

    pub fn remove(&mut self, key: &ResearchKey) -> Option<ResearchWork> {
        self.0.remove(key)
    }

    pub fn retain(&mut self, keep: impl FnMut(&ResearchKey, &mut ResearchWork) -> bool) {
        self.0.retain(keep);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn values(&self) -> impl Iterator<Item = &ResearchWork> {
        self.0.values()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&ResearchKey, &ResearchWork)> {
        self.0.iter()
    }

    pub(super) fn increase(&mut self, key: &ResearchKey, amount: ResearchWork) {
        let invested = self.0.entry(*key).or_default();
        *invested = invested.add(amount);
    }
}

impl std::ops::Index<&ResearchKey> for ResearchInvestments {
    type Output = ResearchWork;

    fn index(&self, key: &ResearchKey) -> &Self::Output {
        &self.0[key]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_ids_decode_existing_wire_keys_and_reject_unknown_keys() {
        let technology = ResearchKey::Technology(TechnologyId::Mining);
        let civic = ResearchKey::Civic(CivicId::CodeOfLaws);
        assert_eq!(
            serde_json::to_string(&[technology, civic]).unwrap(),
            r#"["mining","code_of_laws"]"#
        );
        assert_eq!(
            serde_json::from_str::<[ResearchKey; 2]>(r#"["mining","code_of_laws"]"#).unwrap(),
            [technology, civic]
        );
        assert!(serde_json::from_str::<TechnologyId>(r#""code_of_laws""#).is_err());
        assert!(serde_json::from_str::<CivicId>(r#""mining""#).is_err());
        assert!(serde_json::from_str::<ResearchKey>(r#""invented_research""#).is_err());
    }
}
