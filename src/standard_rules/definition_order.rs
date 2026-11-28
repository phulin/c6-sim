//! Definition order in ordinary Gathering Storm. Supplemental definitions follow in key order.
use crate::model::BuildingKind;
use crate::model::{DistrictKind, WonderKind};

use crate::{
    model::Key,
    rules::{DistrictDef, UnitCatalog, UnitDef, stock_kinds::KindMap},
};
use std::collections::BTreeMap;

pub(crate) fn entries<'a, T>(
    catalog: &'a BTreeMap<Key, T>,
    order: &'static [&'static str],
) -> impl Iterator<Item = (&'a Key, &'a T)> + 'a {
    ordered_entries(order, |key| catalog.get_key_value(key), catalog.iter())
}

/// District entries in stock order, then any remaining districts in key order.
pub(crate) fn district_entries(
    catalog: &KindMap<DistrictKind, DistrictDef>,
) -> impl Iterator<Item = (DistrictKind, &DistrictDef)> + '_ {
    DISTRICTS
        .iter()
        .filter_map(move |&kind| catalog.get(kind).map(|definition| (kind, definition)))
        .chain(catalog.iter().filter(|(kind, _)| !DISTRICTS.contains(kind)))
}

pub(crate) fn building_entries(
    catalog: &KindMap<BuildingKind, crate::rules::BuildingDef>,
) -> impl Iterator<Item = (BuildingKind, &crate::rules::BuildingDef)> + '_ {
    BUILDINGS
        .iter()
        .filter_map(move |&kind| catalog.get(kind).map(|definition| (kind, definition)))
        .chain(catalog.iter().filter(|(kind, _)| !BUILDINGS.contains(kind)))
}

pub(crate) fn unit_entries(catalog: &UnitCatalog) -> impl Iterator<Item = (&Key, &UnitDef)> {
    ordered_entries(UNITS, |key| catalog.get_key_value(key), catalog.iter())
}

fn ordered_entries<'a, T: 'a>(
    order: &'static [&'static str],
    get: impl Fn(&str) -> Option<(&'a Key, &'a T)> + 'a,
    entries: impl Iterator<Item = (&'a Key, &'a T)> + 'a,
) -> impl Iterator<Item = (&'a Key, &'a T)> + 'a {
    order
        .iter()
        .filter_map(move |&key| get(key))
        .chain(entries.filter(move |(key, _)| !order.contains(&key.as_str())))
}

#[rustfmt::skip]
pub(crate) const UNITS: &[&str] = &[
    "settler", "builder", "trader", "missionary", "apostle", "inquisitor", "guru", "warrior_monk",
    "archaeologist", "great_general", "great_admiral", "great_engineer", "great_merchant", "great_prophet",
    "great_scientist", "great_writer", "great_artist", "great_musician", "spy", "naturalist", "scout", "warrior",
    "slinger", "barbarian_horseman", "barbarian_horse_archer", "war_cart", "galley", "viking_longship", "archer",
    "spearman", "heavy_chariot", "battering_ram", "hoplite", "swordsman", "horseman", "saka_horse_archer",
    "legion", "ngao_mbeba", "catapult", "siege_tower", "quadrireme", "maryannu_chariot_archer", "samurai",
    "berserker", "knight", "varu", "mamluk", "crossbowman", "crouching_tiger", "military_engineer", "pikeman",
    "musketman", "conquistador", "caravel", "bombard", "frigate", "privateer", "sea_dog", "field_cannon",
    "cavalry", "cossack", "redcoat", "garde_imperiale", "medic", "ironclad", "rough_rider", "ranger",
    "observation_balloon", "biplane", "infantry", "artillery", "battleship", "minas_geraes", "submarine",
    "u_boat", "anti_tank_crew", "tank", "fighter", "p51_mustang", "bomber", "anti_air_gun", "machine_gun",
    "aircraft_carrier", "destroyer", "helicopter", "nuclear_submarine", "mechanized_infantry", "rocket_artillery",
    "mobile_sam", "jet_fighter", "jet_bomber", "missile_cruiser", "modern_at", "modern_armor", "man_at_arms",
    "line_infantry", "trebuchet", "spec_ops", "drone", "pike_and_shot", "supply_convoy", "skirmisher", "courser",
    "cuirassier", "giant_death_robot", "rock_band", "mountie", "black_army", "huszar", "warakaq",
    "mandekalu_cavalry", "toa", "barbary_corsair", "bireme", "janissary", "carolean",
];

#[rustfmt::skip]
pub(crate) const DISTRICTS: &[DistrictKind] = &[
    DistrictKind::CityCenter, DistrictKind::HolySite, DistrictKind::Campus, DistrictKind::Encampment, DistrictKind::Harbor, DistrictKind::Aerodrome, DistrictKind::CommercialHub,
    DistrictKind::EntertainmentComplex, DistrictKind::TheaterSquare, DistrictKind::IndustrialZone, DistrictKind::Neighborhood, DistrictKind::Aqueduct, DistrictKind::Spaceport,
    DistrictKind::Acropolis, DistrictKind::Bath, DistrictKind::Hansa, DistrictKind::Lavra, DistrictKind::Mbanza, DistrictKind::StreetCarnival, DistrictKind::RoyalNavyDockyard,
    DistrictKind::GovernmentPlaza, DistrictKind::WaterPark, DistrictKind::Copacabana, DistrictKind::Canal, DistrictKind::Dam, DistrictKind::Cothon, DistrictKind::Suguba,
];

/// Relative order of ordinary Buildings in the Gathering Storm catalog.
#[rustfmt::skip]
pub(crate) const BUILDINGS: &[BuildingKind] = &[
    BuildingKind::Monument, BuildingKind::Palace, BuildingKind::Barracks, BuildingKind::Granary, BuildingKind::Library, BuildingKind::Shrine, BuildingKind::AncientWalls, BuildingKind::WaterMill,
    BuildingKind::Arena, BuildingKind::Lighthouse, BuildingKind::Market, BuildingKind::Stable, BuildingKind::Temple, BuildingKind::StaveChurch, BuildingKind::Amphitheater, BuildingKind::MedievalWalls,
    BuildingKind::University, BuildingKind::Madrasa, BuildingKind::Workshop, BuildingKind::Armory, BuildingKind::Shipyard, BuildingKind::Bank, BuildingKind::RenaissanceWalls, BuildingKind::ArtMuseum,
    BuildingKind::ArchaeologicalMuseum, BuildingKind::Factory, BuildingKind::ElectronicsFactory, BuildingKind::StockExchange, BuildingKind::MilitaryAcademy,
    BuildingKind::Sewer, BuildingKind::Zoo, BuildingKind::Hangar, BuildingKind::Seaport, BuildingKind::NuclearPowerPlant, BuildingKind::BroadcastCenter, BuildingKind::FilmStudio,
    BuildingKind::ResearchLab, BuildingKind::Airport, BuildingKind::Stadium, BuildingKind::Cathedral, BuildingKind::Gurdwara, BuildingKind::MeetingHouse, BuildingKind::Mosque, BuildingKind::Pagoda,
    BuildingKind::Synagogue, BuildingKind::Wat, BuildingKind::Stupa, BuildingKind::DarEMehr, BuildingKind::FerrisWheel, BuildingKind::Aquarium, BuildingKind::AquaticCenter,
    BuildingKind::AudienceChamber, BuildingKind::AncestralHall, BuildingKind::WarlordsThrone, BuildingKind::ForeignMinistry, BuildingKind::IntelligenceAgency,
    BuildingKind::GrandMastersChapel, BuildingKind::WarDepartment, BuildingKind::NationalHistoryMuseum, BuildingKind::RoyalSociety, BuildingKind::FoodMarket,
    BuildingKind::ShoppingMall, BuildingKind::FloodBarrier, BuildingKind::HydroelectricDam, BuildingKind::CoalPowerPlant, BuildingKind::OilPowerPlant,
    BuildingKind::GrandBazaar, BuildingKind::Marae, BuildingKind::QueensBibliotheque, BuildingKind::ThermalBath,
];

/// Relative order of World Wonders in the verified ordinary Building rows.
pub(crate) const WONDERS: &[WonderKind] = &[
    WonderKind::Stonehenge,
    WonderKind::HangingGardens,
    WonderKind::Pyramids,
    WonderKind::Oracle,
    WonderKind::GreatLighthouse,
    WonderKind::Colossus,
    WonderKind::Petra,
    WonderKind::Colosseum,
    WonderKind::GreatLibrary,
    WonderKind::MahabodhiTemple,
    WonderKind::TerracottaArmy,
    WonderKind::HagiaSophia,
    WonderKind::Alhambra,
    WonderKind::ChichenItza,
    WonderKind::MontStMichel,
    WonderKind::VenetianArsenal,
    WonderKind::GreatZimbabwe,
    WonderKind::ForbiddenCity,
    WonderKind::PotalaPalace,
    WonderKind::RuhrValley,
    WonderKind::BolshoiTheatre,
    WonderKind::OxfordUniversity,
    WonderKind::BigBen,
    WonderKind::Hermitage,
    WonderKind::EiffelTower,
    WonderKind::Broadway,
    WonderKind::CristoRedentor,
    WonderKind::EstadioDoMaracana,
    WonderKind::SydneyOperaHouse,
    WonderKind::GreatBath,
    WonderKind::MachuPicchu,
    WonderKind::MeenakshiTemple,
    WonderKind::UniversityOfSankore,
    WonderKind::Orszaghaz,
    WonderKind::PanamaCanal,
    WonderKind::GoldenGateBridge,
];

#[rustfmt::skip]
pub(crate) const TECHNOLOGIES: &[&str] = &[
    "pottery", "animal_husbandry", "mining", "sailing", "astrology", "irrigation", "archery", "writing",
    "masonry", "bronze_working", "wheel", "celestial_navigation", "currency", "horseback_riding", "iron_working",
    "shipbuilding", "mathematics", "construction", "engineering", "military_tactics", "apprenticeship",
    "machinery", "education", "stirrups", "military_engineering", "castles", "cartography", "mass_production",
    "banking", "gunpowder", "printing", "square_rigging", "astronomy", "metal_casting", "siege_tactics",
    "industrialization", "scientific_theory", "ballistics", "military_science", "steam_power", "sanitation",
    "economics", "rifling", "flight", "replaceable_parts", "steel", "electricity", "radio", "chemistry",
    "combustion", "advanced_flight", "rocketry", "advanced_ballistics", "combined_arms", "plastics", "computers",
    "nuclear_fission", "synthetic_materials", "telecommunications", "satellites", "guidance_systems", "lasers",
    "composites", "stealth_technology", "robotics", "nanotechnology", "nuclear_fusion", "buttress", "refining",
    "seasteads", "advanced_ai", "advanced_power_cells", "cybernetics", "smart_materials", "predictive_systems",
    "offworld_mission", "future_tech",
];

#[rustfmt::skip]
pub(crate) const CIVICS: &[&str] = &[
    "code_of_laws", "craftsmanship", "foreign_trade", "military_tradition", "state_workforce", "early_empire",
    "mysticism", "games_and_recreation", "political_philosophy", "drama_and_poetry", "military_training",
    "defensive_tactics", "recorded_history", "theology", "naval_tradition", "feudalism", "civil_service",
    "mercenaries", "medieval_faires", "guilds", "divine_right", "exploration", "humanism", "diplomatic_service",
    "reformed_church", "mercantilism", "enlightenment", "colonialism", "civil_engineering", "nationalism",
    "opera_and_ballet", "natural_history", "scorched_earth", "urbanization", "conservation", "capitalism",
    "nuclear_program", "mass_media", "mobilization", "ideology", "democracy", "fascism", "communism", "cold_war",
    "professional_sports", "cultural_heritage", "rapid_deployment", "space_race", "globalization", "social_media",
    "future_civic", "environmentalism", "corporate_libertarianism", "digital_democracy", "synthetic_technocracy",
    "near_future_governance", "global_warming_mitigation", "smart_power_doctrine", "information_warfare",
    "exodus_imperative", "cultural_hegemony",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_quest_entries_keep_stock_rows_before_lexical_supplements() {
        let units = ["warrior", "zzz_custom", "archer", "aaa_custom", "scout"]
            .into_iter()
            .map(|key| (key.to_owned(), UnitDef::default()))
            .collect();
        let ordered = unit_entries(&units)
            .map(|(key, _)| key.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            ordered,
            ["scout", "warrior", "archer", "aaa_custom", "zzz_custom"]
        );
    }
}
