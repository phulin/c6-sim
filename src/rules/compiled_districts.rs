//! Stock district identities and the compiled district table.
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

/// Placeholder kind for partially built records; real districts always set it.
impl Default for DistrictKind {
    fn default() -> Self {
        Self::CityCenter
    }
}

pub(crate) struct CompiledDistricts<'r> {
    entries: KindMap<DistrictKind, (&'r DistrictDef, Prerequisites<'r>)>,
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
    ) -> Option<(&'r DistrictDef, &Prerequisites<'r>)> {
        self.entries
            .get(kind)
            .map(|(def, requirements)| (*def, requirements))
    }

    pub(super) fn iter(
        &self,
    ) -> impl Iterator<Item = (DistrictKind, &'r DistrictDef, &Prerequisites<'r>)> {
        self.entries
            .iter()
            .map(|(kind, (def, requirements))| (kind, *def, requirements))
    }
}
