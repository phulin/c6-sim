//! Ordinary Gathering Storm resolutions and typed target identities.
use crate::model::Era;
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
    /// A yes/no proposal to start the specifically targeted competition.
    ScoredCompetition(ScoredKind),
}
/// Stock ordinary resolutions, excluding the separately scheduled victory and competition ballots.
pub const ROSTER: &[Resolution] = &[
    Resolution::MilitaryAdvisory,
    Resolution::UrbanDevelopment,
    Resolution::MercenaryCompanies,
    Resolution::Patronage,
    Resolution::TradePolicy,
    Resolution::LuxuryPolicy,
    Resolution::PublicWorks,
    Resolution::WorldReligion,
    Resolution::ArmsControl,
    Resolution::HeritageOrganization,
    Resolution::WorldIdeology,
    Resolution::BorderControl,
    Resolution::GlobalEnergyTreaty,
    Resolution::Sovereignty,
    Resolution::MigrationTreaty,
    Resolution::DeforestationTreaty,
    Resolution::PublicRelations,
    Resolution::EspionagePact,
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
    /// Public Wiki era ranges; selection weights remain an explicit approximation.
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
            WorldReligion => (Medieval, Industrial),
            UrbanDevelopment | BorderControl | Patronage | Sovereignty => (Medieval, Modern),
            PublicRelations | MilitaryAdvisory => (Medieval, Atomic),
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
        Self::WorldsFair,
        Self::WorldGames,
        Self::ClimateAccords,
        Self::InternationalSpaceStation,
        Self::NobelPeace,
        Self::NobelLiterature,
        Self::NobelPhysics,
    ];
    pub fn available_in(self, era: Era, sweden_alive: bool) -> bool {
        match self {
            Self::NobelPeace | Self::NobelLiterature | Self::NobelPhysics => {
                sweden_alive && era >= Era::Industrial
            }
            Self::ClimateAccords | Self::WorldGames => era >= Era::Atomic,
            Self::InternationalSpaceStation => era >= Era::Information,
            Self::WorldsFair => era >= Era::Modern,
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
    fn era_gates_and_sweden_presence_are_explicit() {
        assert!(!Resolution::ArmsControl.available_in(Era::Modern));
        assert!(Resolution::ArmsControl.available_in(Era::Atomic));
        assert!(!Resolution::WorldReligion.available_in(Era::Modern));
        assert!(!Resolution::MilitaryAdvisory.available_in(Era::Information));
        assert!(!ScoredKind::NobelPeace.available_in(Era::Industrial, false));
        assert!(ScoredKind::NobelPeace.available_in(Era::Industrial, true));
        assert!(!ScoredKind::WorldGames.available_in(Era::Industrial, true));
    }
}

/// Full parameter domains use stable typed identities. Registry-defined targets
/// remain keys and must be checked against the current immutable Ruleset.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Target {
    Player(crate::ids::PlayerId),
    UnitClass(String),
    District(String),
    Currency(String),
    GreatPersonClass(String),
    Resource(String),
    Project(String),
    Policy(String),
    Religion(crate::ids::ReligionId),
    Governor(crate::diplomacy::GovernorKind),
    Work(WorkType),
    Government(String),
    CityState(CityStateType),
    Feature(ClearableFeature),
    Mission(crate::espionage::Mission),
    Building(String),
    Competition(ScoredKind),
}
