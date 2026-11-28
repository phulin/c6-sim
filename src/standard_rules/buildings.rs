//! Public GS ordinary building base facts; powered yields are environment effects.
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::{
    rules::{BuildingDef, Requirements, Ruleset},
    yields::Yields,
};
type Row = (
    BuildingKind,
    &'static str,
    DistrictKind,
    i32,
    i32,
    i32,
    [i32; 6],
    i32,
    i32,
    i32,
    &'static str,
    &'static str,
    &'static [BuildingKind],
    &'static [BuildingKind],
);
#[rustfmt::skip]
const BUILDINGS: &[Row] = &[
    (BuildingKind::Monument, "Monument", DistrictKind::CityCenter, 60, 240, 0, [0, 0, 0, 0, 1, 0], 0, 0, 0, "", "", &[], &[]),
    (BuildingKind::Granary, "Granary", DistrictKind::CityCenter, 65, 260, 0, [1, 0, 0, 0, 0, 0], 2, 0, 0, "pottery", "", &[], &[]),
    (BuildingKind::WaterMill, "Water Mill", DistrictKind::CityCenter, 80, 320, 0, [1, 1, 0, 0, 0, 0], 0, 0, 0, "wheel", "", &[], &[]),
    (BuildingKind::Sewer, "Sewer", DistrictKind::CityCenter, 200, 800, 2, [0, 0, 0, 0, 0, 0], 2, 0, 0, "sanitation", "", &[], &[]),
    (BuildingKind::AncientWalls, "Ancient Walls", DistrictKind::CityCenter, 80, 0, 0, [0, 0, 0, 0, 0, 0], 0, 0, 100, "masonry", "", &[], &[]),
    (BuildingKind::MedievalWalls, "Medieval Walls", DistrictKind::CityCenter, 220, 0, 0, [0, 0, 0, 0, 0, 0], 0, 0, 100, "castles", "", &[BuildingKind::AncientWalls], &[]),
    (BuildingKind::RenaissanceWalls, "Renaissance Walls", DistrictKind::CityCenter, 300, 0, 0, [0, 0, 0, 0, 0, 0], 0, 0, 100, "siege_tactics", "", &[BuildingKind::MedievalWalls], &[]),
    (BuildingKind::Library, "Library", DistrictKind::Campus, 90, 360, 1, [0, 0, 0, 2, 0, 0], 0, 0, 0, "writing", "", &[], &[]),
    (BuildingKind::University, "University", DistrictKind::Campus, 250, 1000, 2, [0, 0, 0, 4, 0, 0], 1, 0, 0, "education", "", &[BuildingKind::Library], &[]),
    (BuildingKind::ResearchLab, "Research Lab", DistrictKind::Campus, 440, 1760, 3, [0, 0, 0, 3, 0, 0], 0, 0, 0, "chemistry", "", &[BuildingKind::University], &[]),
    (BuildingKind::Barracks, "Barracks", DistrictKind::Encampment, 90, 360, 1, [0, 1, 0, 0, 0, 0], 1, 0, 0, "bronze_working", "", &[], &[BuildingKind::Stable]),
    (BuildingKind::Stable, "Stable", DistrictKind::Encampment, 120, 480, 1, [0, 1, 0, 0, 0, 0], 1, 0, 0, "horseback_riding", "", &[], &[BuildingKind::Barracks]),
    (BuildingKind::Armory, "Armory", DistrictKind::Encampment, 195, 780, 2, [0, 3, 0, 0, 0, 0], 0, 0, 0, "military_engineering", "", &[BuildingKind::Barracks, BuildingKind::Stable], &[]),
    (BuildingKind::MilitaryAcademy, "Military Academy", DistrictKind::Encampment, 330, 1320, 2, [0, 4, 0, 0, 0, 0], 1, 0, 0, "military_science", "", &[BuildingKind::Armory], &[]),
    (BuildingKind::Arena, "Arena", DistrictKind::EntertainmentComplex, 150, 600, 1, [0, 0, 0, 0, 1, 0], 0, 2, 0, "", "games_and_recreation", &[], &[]),
    (BuildingKind::Zoo, "Zoo", DistrictKind::EntertainmentComplex, 360, 1440, 2, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "natural_history", &[BuildingKind::Arena], &[]),
    (BuildingKind::Stadium, "Stadium", DistrictKind::EntertainmentComplex, 480, 1920, 3, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "professional_sports", &[BuildingKind::Zoo], &[]),
    (BuildingKind::FerrisWheel, "Ferris Wheel", DistrictKind::WaterPark, 290, 1160, 1, [0, 0, 0, 0, 3, 0], 0, 2, 0, "", "natural_history", &[], &[]),
    (BuildingKind::Aquarium, "Aquarium", DistrictKind::WaterPark, 360, 1440, 2, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "natural_history", &[BuildingKind::FerrisWheel], &[]),
    (BuildingKind::AquaticCenter, "Aquatics Center", DistrictKind::WaterPark, 480, 1920, 3, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "professional_sports", &[BuildingKind::Aquarium], &[]),
    (BuildingKind::Market, "Market", DistrictKind::CommercialHub, 120, 480, 0, [0, 0, 2, 0, 0, 0], 0, 0, 0, "currency", "", &[], &[]),
    (BuildingKind::Bank, "Bank", DistrictKind::CommercialHub, 290, 1160, 0, [0, 0, 5, 0, 0, 0], 0, 0, 0, "banking", "", &[BuildingKind::Market], &[]),
    (BuildingKind::StockExchange, "Stock Exchange", DistrictKind::CommercialHub, 330, 1320, 0, [0, 0, 4, 0, 0, 0], 0, 0, 0, "economics", "", &[BuildingKind::Bank], &[]),
    (BuildingKind::Lighthouse, "Lighthouse", DistrictKind::Harbor, 120, 480, 0, [0, 0, 0, 0, 0, 0], 1, 0, 0, "celestial_navigation", "", &[], &[]),
    (BuildingKind::Shipyard, "Shipyard", DistrictKind::Harbor, 290, 1160, 1, [1, 0, 0, 0, 0, 0], 0, 0, 0, "mass_production", "", &[BuildingKind::Lighthouse], &[]),
    (BuildingKind::Seaport, "Seaport", DistrictKind::Harbor, 440, 1760, 0, [2, 0, 2, 0, 0, 0], 1, 0, 0, "electricity", "", &[BuildingKind::Shipyard], &[]),
    (BuildingKind::Workshop, "Workshop", DistrictKind::IndustrialZone, 195, 780, 1, [0, 3, 0, 0, 0, 0], 0, 0, 0, "apprenticeship", "", &[], &[]),
    (BuildingKind::Factory, "Factory", DistrictKind::IndustrialZone, 330, 1320, 2, [0, 3, 0, 0, 0, 0], 0, 0, 0, "industrialization", "", &[BuildingKind::Workshop], &[]),
    (BuildingKind::CoalPowerPlant, "Coal Power Plant", DistrictKind::IndustrialZone, 300, 1200, 3, [0, 0, 0, 0, 0, 0], 0, 0, 0, "industrialization", "", &[BuildingKind::Factory], &[BuildingKind::OilPowerPlant, BuildingKind::NuclearPowerPlant]),
    (BuildingKind::OilPowerPlant, "Oil Power Plant", DistrictKind::IndustrialZone, 360, 1440, 3, [0, 3, 0, 0, 0, 0], 0, 0, 0, "electricity", "", &[BuildingKind::Factory], &[BuildingKind::CoalPowerPlant, BuildingKind::NuclearPowerPlant]),
    (BuildingKind::NuclearPowerPlant, "Nuclear Power Plant", DistrictKind::IndustrialZone, 480, 1920, 3, [0, 4, 0, 3, 0, 0], 0, 0, 0, "nuclear_fission", "", &[BuildingKind::Factory], &[BuildingKind::CoalPowerPlant, BuildingKind::OilPowerPlant]),
    (BuildingKind::Hangar, "Hangar", DistrictKind::Aerodrome, 380, 1520, 1, [0, 2, 0, 0, 0, 0], 0, 0, 0, "flight", "", &[], &[]),
    (BuildingKind::Airport, "Airport", DistrictKind::Aerodrome, 480, 1920, 2, [0, 4, 0, 0, 0, 0], 0, 0, 0, "advanced_flight", "", &[BuildingKind::Hangar], &[]),
    (BuildingKind::FoodMarket, "Food Market", DistrictKind::Neighborhood, 380, 1520, 1, [4, 0, 0, 0, 0, 0], 0, 0, 0, "replaceable_parts", "", &[], &[BuildingKind::ShoppingMall]),
    (BuildingKind::ShoppingMall, "Shopping Mall", DistrictKind::Neighborhood, 440, 1760, 1, [0, 0, 2, 0, 0, 0], 0, 1, 0, "", "capitalism", &[], &[BuildingKind::FoodMarket]),
    (BuildingKind::Amphitheater, "Amphitheater", DistrictKind::TheaterSquare, 150, 600, 1, [0, 0, 0, 0, 2, 0], 0, 0, 0, "", "drama_and_poetry", &[], &[]),
    (BuildingKind::ArtMuseum, "Art Museum", DistrictKind::TheaterSquare, 290, 1160, 2, [0, 0, 0, 0, 2, 0], 0, 0, 0, "", "humanism", &[BuildingKind::Amphitheater], &[BuildingKind::ArchaeologicalMuseum]),
    (BuildingKind::ArchaeologicalMuseum, "Archaeological Museum", DistrictKind::TheaterSquare, 290, 1160, 2, [0, 0, 0, 0, 2, 0], 0, 0, 0, "", "humanism", &[BuildingKind::Amphitheater], &[BuildingKind::ArtMuseum]),
    (BuildingKind::BroadcastCenter, "Broadcast Center", DistrictKind::TheaterSquare, 440, 1760, 3, [0, 0, 0, 0, 2, 0], 0, 0, 0, "radio", "", &[BuildingKind::ArtMuseum, BuildingKind::ArchaeologicalMuseum], &[]),
];
fn key(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.into())
}
pub(super) fn install(rules: &mut Ruleset) {
    for &(
        id,
        name,
        district,
        cost,
        gold,
        maintenance,
        y,
        housing,
        amenities,
        defense,
        tech,
        civic,
        prerequisites,
        exclusive,
    ) in BUILDINGS
    {
        rules.buildings.insert(
            id,
            BuildingDef {
                name: name.into(),
                district,
                cost: cost * 100,
                gold_cost: gold * 100,
                maintenance: maintenance * 100,
                yields: Yields {
                    food: y[0] * 100,
                    production: y[1] * 100,
                    gold: y[2] * 100,
                    science: y[3] * 100,
                    culture: y[4] * 100,
                    faith: y[5] * 100,
                },
                housing,
                amenities,
                defense,
                prerequisite_building: if prerequisites.len() == 1 {
                    Some(prerequisites[0])
                } else {
                    None
                },
                prerequisite_building_any: if prerequisites.len() > 1 {
                    prerequisites.to_vec()
                } else {
                    vec![]
                },
                mutually_exclusive_buildings: exclusive.to_vec(),
                requirements: Requirements {
                    technology: key(tech),
                    civic: key(civic),
                    resource: None,
                },
                ..BuildingDef::default()
            },
        );
    }
}
