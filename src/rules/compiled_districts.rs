//! Stock district identities and the compiled district table.
use serde::{Deserialize, Serialize};

use super::{
    DistrictDef, Ruleset,
    compiled_construction::{CompiledConstruction, Prerequisites},
    stock_kinds::{KindMap, stock_kind},
};

stock_kind!(
    /// A stock district.
    DistrictKind, "district" {
        Acropolis = "acropolis",
        Aerodrome = "aerodrome",
        Aqueduct = "aqueduct",
        Bath = "bath",
        Campus = "campus",
        Canal = "canal",
        CityCenter = "city_center",
        CommercialHub = "commercial_hub",
        Copacabana = "copacabana",
        Cothon = "cothon",
        Dam = "dam",
        DiplomaticQuarter = "diplomatic_quarter",
        Encampment = "encampment",
        EntertainmentComplex = "entertainment_complex",
        GovernmentPlaza = "government_plaza",
        Hansa = "hansa",
        Harbor = "harbor",
        Hippodrome = "hippodrome",
        HolySite = "holy_site",
        Ikanda = "ikanda",
        IndustrialZone = "industrial_zone",
        Lavra = "lavra",
        Mbanza = "mbanza",
        Neighborhood = "neighborhood",
        Observatory = "observatory",
        Oppidum = "oppidum",
        Preserve = "preserve",
        RoyalNavyDockyard = "royal_navy_dockyard",
        Seowon = "seowon",
        Spaceport = "spaceport",
        StreetCarnival = "street_carnival",
        Suguba = "suguba",
        Thanh = "thanh",
        TheaterSquare = "theater_square",
        WaterPark = "water_park",
    }
);

/// A base district and its stock replacements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum DistrictFamily {
    Aerodrome,
    Aqueduct,
    Campus,
    Canal,
    CityCenter,
    CommercialHub,
    Dam,
    DiplomaticQuarter,
    Encampment,
    EntertainmentComplex,
    GovernmentPlaza,
    Harbor,
    HolySite,
    IndustrialZone,
    Neighborhood,
    Preserve,
    Spaceport,
    TheaterSquare,
    WaterPark,
}

impl DistrictFamily {
    pub(crate) const COUNT: usize = Self::WaterPark.index() + 1;

    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

impl DistrictKind {
    /// The family assigned to this kind in the stock rules.
    pub fn stock_family(self) -> DistrictFamily {
        match self {
            Self::Aerodrome => DistrictFamily::Aerodrome,
            Self::Aqueduct | Self::Bath => DistrictFamily::Aqueduct,
            Self::Campus | Self::Observatory | Self::Seowon => DistrictFamily::Campus,
            Self::Canal => DistrictFamily::Canal,
            Self::CityCenter => DistrictFamily::CityCenter,
            Self::CommercialHub | Self::Suguba => DistrictFamily::CommercialHub,
            Self::Dam => DistrictFamily::Dam,
            Self::DiplomaticQuarter => DistrictFamily::DiplomaticQuarter,
            Self::Encampment | Self::Ikanda | Self::Thanh => DistrictFamily::Encampment,
            Self::EntertainmentComplex | Self::Hippodrome | Self::StreetCarnival => {
                DistrictFamily::EntertainmentComplex
            }
            Self::GovernmentPlaza => DistrictFamily::GovernmentPlaza,
            Self::Harbor | Self::Cothon | Self::RoyalNavyDockyard => DistrictFamily::Harbor,
            Self::HolySite | Self::Lavra => DistrictFamily::HolySite,
            Self::IndustrialZone | Self::Hansa | Self::Oppidum => DistrictFamily::IndustrialZone,
            Self::Neighborhood | Self::Mbanza => DistrictFamily::Neighborhood,
            Self::Preserve => DistrictFamily::Preserve,
            Self::Spaceport => DistrictFamily::Spaceport,
            Self::TheaterSquare | Self::Acropolis => DistrictFamily::TheaterSquare,
            Self::WaterPark | Self::Copacabana => DistrictFamily::WaterPark,
        }
    }
}

/// Placeholder kind for partially built records; real districts always set it.
impl Default for DistrictKind {
    fn default() -> Self {
        Self::CityCenter
    }
}

pub(crate) struct CompiledDistricts<'r> {
    entries: KindMap<DistrictKind, (&'r DistrictDef, Prerequisites)>,
}

impl<'r> CompiledDistricts<'r> {
    pub(super) fn new(rules: &'r Ruleset, construction: &CompiledConstruction<'r>) -> Self {
        Self {
            entries: rules
                .districts
                .iter()
                .map(|(kind, def)| (kind, (def, construction.compile(&def.requirements))))
                .collect(),
        }
    }

    pub(super) fn entry_for(
        &self,
        kind: DistrictKind,
    ) -> Option<(&'r DistrictDef, &Prerequisites)> {
        self.entries
            .get(kind)
            .map(|(def, requirements)| (*def, requirements))
    }

    pub(super) fn iter(
        &self,
    ) -> impl Iterator<Item = (DistrictKind, &'r DistrictDef, &Prerequisites)> {
        self.entries
            .iter()
            .map(|(kind, (def, requirements))| (kind, *def, requirements))
    }
}
