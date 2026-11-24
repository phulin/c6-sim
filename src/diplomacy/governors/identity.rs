use super::{GovernorKind, Promotion};
use crate::model::Key;
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeSeq};
use std::{collections::BTreeSet, fmt, sync::LazyLock};

/// A governor's saved rule key, with stock names stored as typed IDs.
#[derive(Clone, PartialEq, Eq)]
pub struct GovernorIdentity(Identity);

#[derive(Clone, PartialEq, Eq)]
enum Identity {
    Known(GovernorKind),
    Named(Box<str>),
}

impl GovernorIdentity {
    pub fn known(&self) -> Option<GovernorKind> {
        match &self.0 {
            Identity::Known(kind) => Some(*kind),
            Identity::Named(_) => None,
        }
    }

    pub fn as_str(&self) -> &str {
        match &self.0 {
            Identity::Known(kind) => kind.key(),
            Identity::Named(key) => key,
        }
    }
}

impl Default for GovernorIdentity {
    fn default() -> Self {
        Self(Identity::Named("".into()))
    }
}

impl fmt::Debug for GovernorIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), formatter)
    }
}

impl PartialEq<GovernorKind> for GovernorIdentity {
    fn eq(&self, kind: &GovernorKind) -> bool {
        self.known() == Some(*kind)
    }
}

impl From<GovernorKind> for GovernorIdentity {
    fn from(kind: GovernorKind) -> Self {
        Self(Identity::Known(kind))
    }
}

impl From<&str> for GovernorIdentity {
    fn from(key: &str) -> Self {
        match GovernorKind::from_key(key) {
            Some(kind) => kind.into(),
            None => Self(Identity::Named(key.into())),
        }
    }
}

impl From<Key> for GovernorIdentity {
    fn from(key: Key) -> Self {
        match GovernorKind::from_key(&key) {
            Some(kind) => kind.into(),
            None => Self(Identity::Named(key.into_boxed_str())),
        }
    }
}

impl Serialize for GovernorIdentity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for GovernorIdentity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Key::deserialize(deserializer).map(Self::from)
    }
}

// Option enumeration uses the existing branch order. Saved sets use lexical order.
static PROMOTIONS_BY_KEY: LazyLock<[Promotion; Promotion::ALL.len()]> = LazyLock::new(|| {
    let mut promotions = Promotion::ALL;
    promotions.sort_unstable_by_key(|promotion| promotion.key());
    promotions
});

const _: () = assert!(Promotion::ALL.len() <= u64::BITS as usize);

impl Promotion {
    pub fn from_key(key: &str) -> Option<Self> {
        PROMOTIONS_BY_KEY
            .binary_search_by_key(&key, |promotion| promotion.key())
            .ok()
            .map(|index| PROMOTIONS_BY_KEY[index])
    }

    fn bit(self) -> u64 {
        1 << self as usize
    }
}

/// Governor promotion membership, serialized in lexical key order.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct GovernorPromotionSet {
    known: u64,
    extra: BTreeSet<Key>,
}

impl GovernorPromotionSet {
    pub fn contains_id(&self, promotion: Promotion) -> bool {
        self.known & promotion.bit() != 0
    }

    pub fn insert_id(&mut self, promotion: Promotion) -> bool {
        let previous = self.known;
        self.known |= promotion.bit();
        self.known != previous
    }

    pub fn contains(&self, key: &str) -> bool {
        match Promotion::from_key(key) {
            Some(promotion) => self.contains_id(promotion),
            None => self.extra.contains(key),
        }
    }

    pub fn insert(&mut self, key: Key) -> bool {
        match Promotion::from_key(&key) {
            Some(promotion) => self.insert_id(promotion),
            None => self.extra.insert(key),
        }
    }

    pub fn clear(&mut self) {
        self.known = 0;
        self.extra.clear();
    }

    pub fn len(&self) -> usize {
        self.known.count_ones() as usize + self.extra.len()
    }

    pub fn is_empty(&self) -> bool {
        self.known == 0 && self.extra.is_empty()
    }

    pub(super) fn known_in_key_order(&self) -> impl Iterator<Item = Promotion> {
        PROMOTIONS_BY_KEY
            .iter()
            .copied()
            .filter(|&promotion| self.contains_id(promotion))
    }

    pub(super) fn first_unknown(&self) -> Option<&str> {
        self.extra.first().map(Key::as_str)
    }

    pub fn iter<'a>(&'a self) -> impl Iterator<Item = &'a str> {
        crate::ids::merge_names(
            self.known_in_key_order()
                .map(|promotion| -> &'a str { promotion.key() }),
            self.extra.iter().map(Key::as_str),
        )
    }
}

impl fmt::Debug for GovernorPromotionSet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.iter()).finish()
    }
}

impl<const N: usize> From<[Key; N]> for GovernorPromotionSet {
    fn from(keys: [Key; N]) -> Self {
        keys.into_iter().collect()
    }
}

impl FromIterator<Key> for GovernorPromotionSet {
    fn from_iter<T: IntoIterator<Item = Key>>(keys: T) -> Self {
        let mut promotions = Self::default();
        promotions.extend(keys);
        promotions
    }
}

impl Extend<Key> for GovernorPromotionSet {
    fn extend<T: IntoIterator<Item = Key>>(&mut self, keys: T) {
        for key in keys {
            self.insert(key);
        }
    }
}

impl Serialize for GovernorPromotionSet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for key in self.iter() {
            sequence.serialize_element(key)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for GovernorPromotionSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(|keys| keys.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        diplomacy::validate_governor_promotions,
        ids::CityId,
        model::{Governor, StockGovernorEstablishment},
    };
    use serde_json::json;

    #[test]
    fn every_stock_governor_and_promotion_key_roundtrips() {
        for kind in GovernorKind::ALL {
            let key = json!(kind.key());
            let identity: GovernorIdentity = serde_json::from_value(key.clone()).unwrap();
            assert_eq!(identity.known(), Some(kind));
            assert_eq!(serde_json::to_value(identity).unwrap(), key);
        }

        let mut membership = GovernorPromotionSet::default();
        for promotion in Promotion::ALL {
            assert_eq!(Promotion::from_key(promotion.key()), Some(promotion));
            assert!(membership.insert_id(promotion));
            assert!(!membership.insert_id(promotion));
        }
        let expected: BTreeSet<_> = Promotion::ALL.map(Promotion::key).into();
        assert_eq!(membership.len(), expected.len());
        assert!(membership.iter().eq(expected.into_iter()));
    }

    #[test]
    fn legacy_governor_snapshot_preserves_unknown_keys_and_promotion_order() {
        let snapshot = json!({
            "kind": "victor",
            "city": 2,
            "promotions": ["embrasure", "custom_title", "garrison_commander", "embrasure"],
            "established_turn": 12,
        });
        let mut governor: Governor = serde_json::from_value(snapshot).unwrap();
        assert_eq!(governor.kind, GovernorKind::Victor);
        assert_eq!(governor.return_establishment_delay(CityId(2), 10), Some(2));
        assert!(governor.promotions.contains_id(Promotion::Embrasure));
        assert!(governor.promotions.contains("custom_title"));
        let expected = json!({
            "kind": "victor",
            "city": 2,
            "promotions": ["custom_title", "embrasure", "garrison_commander"],
            "established_turn": 12,
            "established_departures": {},
        });
        assert_eq!(serde_json::to_value(&governor).unwrap(), expected);
        assert_eq!(
            validate_governor_promotions(&governor).unwrap_err(),
            "invalid governor promotion"
        );

        governor.kind = "custom_governor".into();
        assert_eq!(governor.kind.known(), None);
        assert_eq!(governor.return_establishment_delay(CityId(2), 12), None);
        assert!(governor.is_established(12));
        governor.stock_establishment = Some(StockGovernorEstablishment::default());
        assert!(!governor.is_established(12));
        let mut expected = expected;
        expected["kind"] = json!("custom_governor");
        expected["stock_establishment"] = json!({"tenure": {}, "recovery_remaining": 0});
        assert_eq!(serde_json::to_value(&governor).unwrap(), expected);
        let restored: Governor = serde_json::from_value(expected).unwrap();
        assert_eq!(restored.kind, governor.kind);
        assert_eq!(restored.promotions, governor.promotions);
        governor.promotions.clear();
        assert!(governor.promotions.is_empty());
    }

    #[test]
    fn invalid_governor_promotions_keep_lexical_error_order() {
        let mut governor = Governor {
            kind: GovernorKind::Victor.into(),
            promotions: ["air_defense_initiative".into(), "unknown".into()].into(),
            ..Default::default()
        };
        assert_eq!(
            validate_governor_promotions(&governor).unwrap_err(),
            "persisted governor promotion prerequisite missing"
        );
        governor.promotions.insert("a_custom_title".into());
        assert_eq!(
            validate_governor_promotions(&governor).unwrap_err(),
            "invalid governor promotion"
        );
    }
}
