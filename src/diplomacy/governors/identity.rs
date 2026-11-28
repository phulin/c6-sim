use super::{GovernorKind, Promotion};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error, ser::SerializeSeq};
use std::{borrow::Cow, fmt};

fn parse_governor_key<E: Error>(key: &str) -> Result<GovernorKind, E> {
    GovernorKind::from_key(key).ok_or_else(|| E::custom(format!("unknown governor kind `{key}`")))
}

// Saved cities and Governor records use lowercase keys. Commands and Congress
// targets retain their enum serialization.
pub(crate) mod governor_key {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(
        kind: &GovernorKind,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(kind.key())
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<GovernorKind, D::Error> {
        parse_governor_key(&Cow::<str>::deserialize(deserializer)?)
    }
}

pub(crate) mod optional_governor_key {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(
        kind: &Option<GovernorKind>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        kind.map(GovernorKind::key).serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<GovernorKind>, D::Error> {
        Option::<Cow<str>>::deserialize(deserializer)?
            .as_deref()
            .map(parse_governor_key)
            .transpose()
    }
}

// Saved sets use lexical key order. Options use Promotion::ALL in branch order.
const PROMOTIONS_BY_KEY: [Promotion; Promotion::ALL.len()] = [
    Promotion::Affluence,
    Promotion::AirDefenseInitiative,
    Promotion::Aquaculture,
    Promotion::ArmsRaceProponent,
    Promotion::BlackMarketeer,
    Promotion::CapouAgha,
    Promotion::CitadelOfGod,
    Promotion::Connoisseur,
    Promotion::Contractor,
    Promotion::Curator,
    Promotion::DefenseLogistics,
    Promotion::DivineArchitect,
    Promotion::Embrasure,
    Promotion::Emissary,
    Promotion::ForeignInvestor,
    Promotion::ForestryManagement,
    Promotion::GarrisonCommander,
    Promotion::GrandInquisitor,
    Promotion::GrandVizier,
    Promotion::Grants,
    Promotion::Harbormaster,
    Promotion::HeadFalconer,
    Promotion::Industrialist,
    Promotion::KhassOdaBashi,
    Promotion::LayingOnOfHands,
    Promotion::LocalInformants,
    Promotion::ParksAndRecreation,
    Promotion::PatronSaint,
    Promotion::Provision,
    Promotion::Puppeteer,
    Promotion::ReinforcedMaterials,
    Promotion::RenewableSubsidizer,
    Promotion::Researcher,
    Promotion::Serasker,
    Promotion::SpaceInitiative,
    Promotion::SurplusLogistics,
    Promotion::TaxCollector,
    Promotion::VerticalIntegration,
    Promotion::WaterWorks,
    Promotion::ZoningCommissioner,
];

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

/// Stock Governor promotion membership, serialized in lexical key order.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct GovernorPromotionSet(u64);

impl GovernorPromotionSet {
    pub fn contains_id(&self, promotion: Promotion) -> bool {
        self.0 & promotion.bit() != 0
    }

    pub fn insert_id(&mut self, promotion: Promotion) -> bool {
        let previous = self.0;
        self.0 |= promotion.bit();
        self.0 != previous
    }

    pub fn clear(&mut self) {
        self.0 = 0;
    }

    pub fn len(&self) -> usize {
        self.0.count_ones() as usize
    }

    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = Promotion> {
        PROMOTIONS_BY_KEY
            .iter()
            .copied()
            .filter(|&promotion| self.contains_id(promotion))
    }
}

impl fmt::Debug for GovernorPromotionSet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.iter()).finish()
    }
}

impl<const N: usize> From<[Promotion; N]> for GovernorPromotionSet {
    fn from(promotions: [Promotion; N]) -> Self {
        promotions.into_iter().collect()
    }
}

impl FromIterator<Promotion> for GovernorPromotionSet {
    fn from_iter<T: IntoIterator<Item = Promotion>>(promotions: T) -> Self {
        let mut membership = Self::default();
        membership.extend(promotions);
        membership
    }
}

impl Extend<Promotion> for GovernorPromotionSet {
    fn extend<T: IntoIterator<Item = Promotion>>(&mut self, promotions: T) {
        for promotion in promotions {
            self.insert_id(promotion);
        }
    }
}

impl Serialize for GovernorPromotionSet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for promotion in self.iter() {
            sequence.serialize_element(promotion.key())?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for GovernorPromotionSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<Cow<str>>::deserialize(deserializer)?
            .into_iter()
            .map(|key| {
                Promotion::from_key(&key)
                    .ok_or_else(|| D::Error::custom(format!("unknown governor promotion `{key}`")))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        diplomacy::Command,
        ids::CityId,
        model::{City, Governor},
    };
    use serde_json::json;
    use std::collections::BTreeSet;

    #[test]
    fn every_stock_governor_and_promotion_key_roundtrips() {
        for kind in GovernorKind::ALL {
            let governor = Governor::new(kind);
            let saved = serde_json::to_value(governor).unwrap();
            assert_eq!(saved["kind"], kind.key());
            assert_eq!(
                serde_json::from_value::<Governor>(saved).unwrap().kind,
                kind
            );
        }

        let mut membership = GovernorPromotionSet::default();
        for promotion in Promotion::ALL {
            assert_eq!(Promotion::from_key(promotion.key()), Some(promotion));
            assert!(membership.insert_id(promotion));
            assert!(!membership.insert_id(promotion));
        }
        let expected: BTreeSet<_> = Promotion::ALL.map(Promotion::key).into();
        assert_eq!(membership.len(), expected.len());
        assert!(membership.iter().map(Promotion::key).eq(expected));
        let saved = serde_json::to_value(&membership).unwrap();
        assert_eq!(
            serde_json::from_value::<GovernorPromotionSet>(saved).unwrap(),
            membership
        );
    }

    #[test]
    fn legacy_governor_snapshot_preserves_lexical_order_and_history_shape() {
        let snapshot = json!({
            "kind": "victor",
            "city": 2,
            "promotions": ["garrison_commander", "embrasure", "embrasure"],
            "established_turn": 12,
        });
        let governor: Governor = serde_json::from_value(snapshot).unwrap();
        assert_eq!(governor.kind, GovernorKind::Victor);
        assert_eq!(governor.return_establishment_delay(CityId(2), 10), Some(2));
        assert_eq!(
            serde_json::to_value(&governor).unwrap(),
            json!({
                "kind": "victor",
                "city": 2,
                "promotions": ["embrasure", "garrison_commander"],
                "established_turn": 12,
                "established_departures": {},
            }),
        );
        crate::diplomacy::validate_governor_promotions(&governor).unwrap();
    }

    #[test]
    fn city_marker_and_command_keep_their_wire_formats() {
        let command = Command::PromoteGovernor {
            kind: GovernorKind::Victor,
            promotion: Promotion::GarrisonCommander,
        };
        let saved = json!({"PromoteGovernor": {
            "kind": "Victor",
            "promotion": "GarrisonCommander",
        }});
        assert_eq!(serde_json::to_value(command).unwrap(), saved);
        let city = City {
            governor: Some(GovernorKind::Victor),
            ..City::default()
        };
        let mut saved = serde_json::to_value(&city).unwrap();
        assert_eq!(saved["governor"], "victor");
        assert_eq!(
            serde_json::from_value::<City>(saved.clone())
                .unwrap()
                .governor,
            city.governor
        );
        saved["governor"] = json!(null);
        assert_eq!(
            serde_json::from_value::<City>(saved.clone())
                .unwrap()
                .governor,
            None
        );
        saved.as_object_mut().unwrap().remove("governor");
        assert_eq!(
            serde_json::from_value::<City>(saved).unwrap().governor,
            None
        );
    }

    #[test]
    fn validation_checks_typed_promotions_in_lexical_order() {
        use crate::diplomacy::validate_governor_promotions;

        let mut governor = Governor {
            promotions: [Promotion::AirDefenseInitiative, Promotion::Grants].into(),
            ..Governor::new(GovernorKind::Victor)
        };
        assert_eq!(
            validate_governor_promotions(&governor).unwrap_err(),
            "persisted governor promotion prerequisite missing"
        );
        governor.promotions.insert_id(Promotion::Affluence);
        assert_eq!(
            validate_governor_promotions(&governor).unwrap_err(),
            "invalid governor promotion"
        );
    }

    #[test]
    fn unknown_saved_governor_and_promotion_keys_are_rejected() {
        let mut saved = json!({
            "kind": "custom_governor",
            "city": null,
            "promotions": [],
            "established_turn": 0,
        });
        let error = serde_json::from_value::<Governor>(saved.clone()).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("unknown governor kind `custom_governor`")
        );
        saved["kind"] = json!("victor");
        saved["promotions"] = json!(["custom_promotion"]);
        let error = serde_json::from_value::<Governor>(saved).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("unknown governor promotion `custom_promotion`")
        );
    }
}
