//! Ordinary Gathering Storm resolutions and typed target identities.
use crate::engine::Currency;
use crate::model::GovernmentKind;
use crate::model::ResourceKind;
use crate::model::{DistrictKind, Era, ProjectKind};
use crate::rules::UnitClass;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Resolution {
    MilitaryAdvisory,
    UrbanDevelopment,
    MercenaryCompanies,
    Patronage,
    TradePolicy,
    LuxuryPolicy,
    PublicWorks,
    DiplomaticVictory,
    PolicyTreaty,
    WorldReligion,
    GovernanceDoctrine,
    ArmsControl,
    HeritageOrganization,
    WorldIdeology,
    BorderControl,
    TreatyOrganization,
    GlobalEnergyTreaty,
    Sovereignty,
    MigrationTreaty,
    DeforestationTreaty,
    PublicRelations,
    EspionagePact,
    /// A yes/no proposal to start the named competition.
    ScoredCompetition(ScoredKind),
}
/// Stock ordinary resolutions in database order.
pub const ROSTER: &[Resolution] = &[
    Resolution::LuxuryPolicy,
    Resolution::TradePolicy,
    Resolution::WorldReligion,
    Resolution::MercenaryCompanies,
    Resolution::ArmsControl,
    Resolution::HeritageOrganization,
    Resolution::WorldIdeology,
    Resolution::UrbanDevelopment,
    Resolution::BorderControl,
    Resolution::PublicWorks,
    Resolution::Patronage,
    Resolution::GlobalEnergyTreaty,
    Resolution::Sovereignty,
    Resolution::MigrationTreaty,
    Resolution::DeforestationTreaty,
    Resolution::PublicRelations,
    Resolution::EspionagePact,
    Resolution::MilitaryAdvisory,
];
impl Resolution {
    /// Implemented resolutions, including those retained for authored and saved agendas.
    pub fn supported(self) -> bool {
        if matches!(self, Self::ScoredCompetition(_)) {
            return true;
        }
        matches!(
            self,
            Self::MilitaryAdvisory
                | Self::UrbanDevelopment
                | Self::MercenaryCompanies
                | Self::Patronage
                | Self::TradePolicy
                | Self::LuxuryPolicy
                | Self::PublicWorks
                | Self::DiplomaticVictory
                | Self::PolicyTreaty
                | Self::ArmsControl
                | Self::GlobalEnergyTreaty
                | Self::WorldReligion
                | Self::GovernanceDoctrine
                | Self::HeritageOrganization
                | Self::WorldIdeology
                | Self::BorderControl
                | Self::TreatyOrganization
                | Self::Sovereignty
                | Self::MigrationTreaty
                | Self::DeforestationTreaty
                | Self::PublicRelations
                | Self::EspionagePact
        )
    }
    /// Inclusive era ranges for agenda eligibility.
    pub fn available_in(self, era: Era) -> bool {
        use Era::*;
        use Resolution::*;
        let (min, max) = match self {
            DiplomaticVictory | HeritageOrganization | WorldIdeology | GlobalEnergyTreaty => {
                (Modern, Future)
            }
            ArmsControl => (Atomic, Future),
            ScoredCompetition(_) => (Industrial, Future),
            PublicWorks | DeforestationTreaty => (Atomic, Information),
            MigrationTreaty => (Industrial, Future),
            EspionagePact => (Industrial, Atomic),
            WorldReligion => (Ancient, Industrial),
            UrbanDevelopment | BorderControl | Patronage | Sovereignty => (Ancient, Modern),
            PublicRelations | MilitaryAdvisory => (Ancient, Atomic),
            LuxuryPolicy | TradePolicy | MercenaryCompanies => (Ancient, Future),
            _ => (Medieval, Future),
        };
        era >= min && era <= max
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ScoredKind {
    WorldsFair,
    WorldGames,
    ClimateAccords,
    InternationalSpaceStation,
    NobelPeace,
    NobelLiterature,
    NobelPhysics,
}
impl ScoredKind {
    pub const ALL: [Self; 7] = [
        Self::NobelLiterature,
        Self::NobelPeace,
        Self::NobelPhysics,
        Self::ClimateAccords,
        Self::WorldGames,
        Self::InternationalSpaceStation,
        Self::WorldsFair,
    ];
    pub fn available_in(self, era: Era, has_nobel_prize: bool) -> bool {
        match self {
            Self::NobelPeace | Self::NobelLiterature | Self::NobelPhysics => {
                has_nobel_prize && era >= Era::Industrial
            }
            Self::ClimateAccords => era >= Era::Information,
            Self::WorldGames => era >= Era::Atomic,
            Self::InternationalSpaceStation => era >= Era::Future,
            Self::WorldsFair => era == Era::Modern,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::NobelLiterature => "Nobel Prize in Literature",
            Self::NobelPeace => "Nobel Peace Prize",
            Self::NobelPhysics => "Nobel Prize in Physics",
            Self::ClimateAccords => "Climate Accords",
            Self::WorldGames => "World Games",
            Self::InternationalSpaceStation => "International Space Station",
            Self::WorldsFair => "World's Fair",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CityStateType {
    Scientific,
    Cultural,
    Religious,
    Militaristic,
    Industrial,
    Trade,
}
impl From<crate::diplomacy::CityStateCategory> for CityStateType {
    fn from(value: crate::diplomacy::CityStateCategory) -> Self {
        use crate::diplomacy::CityStateCategory as C;
        match value {
            C::Scientific => Self::Scientific,
            C::Cultural => Self::Cultural,
            C::Religious => Self::Religious,
            C::Militaristic => Self::Militaristic,
            C::Industrial => Self::Industrial,
            C::Trade => Self::Trade,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum WorkType {
    Writing,
    Art,
    Music,
    Artifact,
    Relic,
    Sculpture,
    Portrait,
    Landscape,
    ReligiousArt,
}
impl WorkType {
    pub fn matches(self, kind: crate::culture::WorkKind) -> bool {
        use crate::culture::{ArtKind, WorkKind as W};
        matches!(
            (self, kind),
            (Self::Writing, W::Writing)
                | (Self::Art, W::Art(_))
                | (Self::Sculpture, W::Art(ArtKind::Sculpture))
                | (Self::Portrait, W::Art(ArtKind::Portrait))
                | (Self::Landscape, W::Art(ArtKind::Landscape))
                | (Self::ReligiousArt, W::Art(ArtKind::Religious))
                | (Self::Music, W::Music)
                | (Self::Artifact, W::Artifact)
                | (Self::Relic, W::Relic)
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ClearableFeature {
    Woods,
    Rainforest,
    Marsh,
}
impl ClearableFeature {
    pub const ALL: [Self; 3] = [Self::Woods, Self::Rainforest, Self::Marsh];

    pub fn feature(self) -> crate::model::Feature {
        match self {
            Self::Woods => crate::model::Feature::Woods,
            Self::Rainforest => crate::model::Feature::Rainforest,
            Self::Marsh => crate::model::Feature::Marsh,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn era_gates_and_nobel_prize_ability_are_explicit() {
        assert!(!Resolution::ArmsControl.available_in(Era::Modern));
        assert!(Resolution::ArmsControl.available_in(Era::Atomic));
        assert!(!Resolution::WorldReligion.available_in(Era::Modern));
        assert!(!Resolution::MilitaryAdvisory.available_in(Era::Information));
        assert!(!ScoredKind::NobelPeace.available_in(Era::Industrial, false));
        assert!(ScoredKind::NobelPeace.available_in(Era::Industrial, true));
        assert!(!ScoredKind::WorldGames.available_in(Era::Modern, false));
        assert!(ScoredKind::WorldGames.available_in(Era::Atomic, false));
        assert!(!ScoredKind::ClimateAccords.available_in(Era::Atomic, false));
        assert!(ScoredKind::ClimateAccords.available_in(Era::Information, false));
        assert!(!ScoredKind::InternationalSpaceStation.available_in(Era::Information, false));
        assert!(ScoredKind::InternationalSpaceStation.available_in(Era::Future, false));
        assert!(!ScoredKind::WorldsFair.available_in(Era::Industrial, false));
        assert!(ScoredKind::WorldsFair.available_in(Era::Modern, false));
        assert!(!ScoredKind::WorldsFair.available_in(Era::Atomic, false));
    }
}

/// Yields affected by Mercenary Companies, including unit training with Production.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MercenaryCurrency {
    Purchase(Currency),
    Production,
}

impl From<Currency> for MercenaryCurrency {
    fn from(currency: Currency) -> Self {
        Self::Purchase(currency)
    }
}

impl MercenaryCurrency {
    fn key_order(self) -> u8 {
        match self {
            Self::Purchase(Currency::Faith) => 0,
            Self::Purchase(Currency::Gold) => 1,
            Self::Production => 2,
        }
    }
}

impl Ord for MercenaryCurrency {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key_order().cmp(&other.key_order())
    }
}

impl PartialOrd for MercenaryCurrency {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Serialize for MercenaryCurrency {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Self::Purchase(Currency::Faith) => "faith",
            Self::Purchase(Currency::Gold) => "gold",
            Self::Production => "production",
        })
    }
}

impl<'de> Deserialize<'de> for MercenaryCurrency {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?;
        match key.as_str() {
            "faith" => Ok(Self::Purchase(Currency::Faith)),
            "gold" => Ok(Self::Purchase(Currency::Gold)),
            "production" => Ok(Self::Production),
            _ => Err(serde::de::Error::unknown_variant(
                &key,
                &["faith", "gold", "production"],
            )),
        }
    }
}

pub(super) mod unit_class_key {
    use super::*;
    use crate::query::class_key;

    // Legacy ties outside the opening roster used the alphabetical save keys.
    const BY_KEY: [UnitClass; 17] = [
        UnitClass::AirBomber,
        UnitClass::AirFighter,
        UnitClass::AntiCavalry,
        UnitClass::Civilian,
        UnitClass::GiantDeathRobot,
        UnitClass::HeavyCavalry,
        UnitClass::LightCavalry,
        UnitClass::Melee,
        UnitClass::NavalCarrier,
        UnitClass::NavalMelee,
        UnitClass::NavalRaider,
        UnitClass::NavalRanged,
        UnitClass::Ranged,
        UnitClass::Recon,
        UnitClass::Religious,
        UnitClass::Siege,
        UnitClass::Support,
    ];

    pub(in crate::congress) fn order(class: UnitClass) -> usize {
        BY_KEY
            .iter()
            .position(|&candidate| candidate == class)
            .unwrap()
    }

    pub(super) fn serialize<S: serde::Serializer>(
        class: &UnitClass,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(class_key(*class))
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<UnitClass, D::Error> {
        let key = String::deserialize(deserializer)?;
        BY_KEY
            .into_iter()
            .find(|&class| class_key(class) == key)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown unit class: {key}")))
    }
}

/// Targets use stable typed identities and are validated against the current resolution.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Target {
    Player(crate::ids::PlayerId),
    UnitClass(#[serde(with = "unit_class_key")] UnitClass),
    District(DistrictKind),
    Currency(MercenaryCurrency),
    GreatPersonClass(#[serde(with = "crate::culture::class_key")] crate::culture::Class),
    Resource(ResourceKind),
    Project(ProjectKind),
    Policy(crate::model::PolicyKind),
    Religion(crate::ids::ReligionId),
    Governor(crate::diplomacy::GovernorKind),
    Work(WorkType),
    Government(GovernmentKind),
    CityState(CityStateType),
    Feature(ClearableFeature),
    Mission(crate::espionage::Mission),
    Building(crate::model::BuildingKind),
    /// The ballot identity for a targetless scored competition.
    Competition(ScoredKind),
}
