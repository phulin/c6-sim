//! Public GS ordinary building base facts; powered yields are environment effects.
use crate::model::DistrictKind;
use crate::{
    rules::{BuildingDef, Requirements, Ruleset},
    yields::Yields,
};
type Row = (
    &'static str,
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
    &'static [&'static str],
    &'static [&'static str],
);
#[rustfmt::skip]
const BUILDINGS: &[Row] = &[
    ("monument", "Monument", DistrictKind::CityCenter, 60, 240, 0, [0, 0, 0, 0, 1, 0], 0, 0, 0, "", "", &[], &[]),
    ("granary", "Granary", DistrictKind::CityCenter, 65, 260, 0, [1, 0, 0, 0, 0, 0], 2, 0, 0, "pottery", "", &[], &[]),
    ("water_mill", "Water Mill", DistrictKind::CityCenter, 80, 320, 0, [1, 1, 0, 0, 0, 0], 0, 0, 0, "wheel", "", &[], &[]),
    ("sewer", "Sewer", DistrictKind::CityCenter, 200, 800, 2, [0, 0, 0, 0, 0, 0], 2, 0, 0, "sanitation", "", &[], &[]),
    ("ancient_walls", "Ancient Walls", DistrictKind::CityCenter, 80, 0, 0, [0, 0, 0, 0, 0, 0], 0, 0, 100, "masonry", "", &[], &[]),
    ("medieval_walls", "Medieval Walls", DistrictKind::CityCenter, 220, 0, 0, [0, 0, 0, 0, 0, 0], 0, 0, 100, "castles", "", &["ancient_walls"], &[]),
    ("renaissance_walls", "Renaissance Walls", DistrictKind::CityCenter, 300, 0, 0, [0, 0, 0, 0, 0, 0], 0, 0, 100, "siege_tactics", "", &["medieval_walls"], &[]),
    ("library", "Library", DistrictKind::Campus, 90, 360, 1, [0, 0, 0, 2, 0, 0], 0, 0, 0, "writing", "", &[], &[]),
    ("university", "University", DistrictKind::Campus, 250, 1000, 2, [0, 0, 0, 4, 0, 0], 1, 0, 0, "education", "", &["library"], &[]),
    ("research_lab", "Research Lab", DistrictKind::Campus, 440, 1760, 3, [0, 0, 0, 3, 0, 0], 0, 0, 0, "chemistry", "", &["university"], &[]),
    ("barracks", "Barracks", DistrictKind::Encampment, 90, 360, 1, [0, 1, 0, 0, 0, 0], 1, 0, 0, "bronze_working", "", &[], &["stable"]),
    ("stable", "Stable", DistrictKind::Encampment, 120, 480, 1, [0, 1, 0, 0, 0, 0], 1, 0, 0, "horseback_riding", "", &[], &["barracks"]),
    ("armory", "Armory", DistrictKind::Encampment, 195, 780, 2, [0, 3, 0, 0, 0, 0], 0, 0, 0, "military_engineering", "", &["barracks", "stable"], &[]),
    ("military_academy", "Military Academy", DistrictKind::Encampment, 330, 1320, 2, [0, 4, 0, 0, 0, 0], 1, 0, 0, "military_science", "", &["armory"], &[]),
    ("arena", "Arena", DistrictKind::EntertainmentComplex, 150, 600, 1, [0, 0, 0, 0, 1, 0], 0, 2, 0, "", "games_and_recreation", &[], &[]),
    ("zoo", "Zoo", DistrictKind::EntertainmentComplex, 360, 1440, 2, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "natural_history", &["arena"], &[]),
    ("stadium", "Stadium", DistrictKind::EntertainmentComplex, 480, 1920, 3, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "professional_sports", &["zoo"], &[]),
    ("ferris_wheel", "Ferris Wheel", DistrictKind::WaterPark, 290, 1160, 1, [0, 0, 0, 0, 3, 0], 0, 2, 0, "", "natural_history", &[], &[]),
    ("aquarium", "Aquarium", DistrictKind::WaterPark, 360, 1440, 2, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "natural_history", &["ferris_wheel"], &[]),
    ("aquatic_center", "Aquatics Center", DistrictKind::WaterPark, 480, 1920, 3, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "professional_sports", &["aquarium"], &[]),
    ("market", "Market", DistrictKind::CommercialHub, 120, 480, 0, [0, 0, 2, 0, 0, 0], 0, 0, 0, "currency", "", &[], &[]),
    ("bank", "Bank", DistrictKind::CommercialHub, 290, 1160, 0, [0, 0, 5, 0, 0, 0], 0, 0, 0, "banking", "", &["market"], &[]),
    ("stock_exchange", "Stock Exchange", DistrictKind::CommercialHub, 330, 1320, 0, [0, 0, 4, 0, 0, 0], 0, 0, 0, "economics", "", &["bank"], &[]),
    ("lighthouse", "Lighthouse", DistrictKind::Harbor, 120, 480, 0, [0, 0, 0, 0, 0, 0], 1, 0, 0, "celestial_navigation", "", &[], &[]),
    ("shipyard", "Shipyard", DistrictKind::Harbor, 290, 1160, 1, [1, 0, 0, 0, 0, 0], 0, 0, 0, "mass_production", "", &["lighthouse"], &[]),
    ("seaport", "Seaport", DistrictKind::Harbor, 440, 1760, 0, [2, 0, 2, 0, 0, 0], 1, 0, 0, "electricity", "", &["shipyard"], &[]),
    ("workshop", "Workshop", DistrictKind::IndustrialZone, 195, 780, 1, [0, 3, 0, 0, 0, 0], 0, 0, 0, "apprenticeship", "", &[], &[]),
    ("factory", "Factory", DistrictKind::IndustrialZone, 330, 1320, 2, [0, 3, 0, 0, 0, 0], 0, 0, 0, "industrialization", "", &["workshop"], &[]),
    ("coal_power_plant", "Coal Power Plant", DistrictKind::IndustrialZone, 300, 1200, 3, [0, 0, 0, 0, 0, 0], 0, 0, 0, "industrialization", "", &["factory"], &["oil_power_plant", "nuclear_power_plant"]),
    ("oil_power_plant", "Oil Power Plant", DistrictKind::IndustrialZone, 360, 1440, 3, [0, 3, 0, 0, 0, 0], 0, 0, 0, "electricity", "", &["factory"], &["coal_power_plant", "nuclear_power_plant"]),
    ("nuclear_power_plant", "Nuclear Power Plant", DistrictKind::IndustrialZone, 480, 1920, 3, [0, 4, 0, 3, 0, 0], 0, 0, 0, "nuclear_fission", "", &["factory"], &["coal_power_plant", "oil_power_plant"]),
    ("hangar", "Hangar", DistrictKind::Aerodrome, 380, 1520, 1, [0, 2, 0, 0, 0, 0], 0, 0, 0, "flight", "", &[], &[]),
    ("airport", "Airport", DistrictKind::Aerodrome, 480, 1920, 2, [0, 4, 0, 0, 0, 0], 0, 0, 0, "advanced_flight", "", &["hangar"], &[]),
    ("food_market", "Food Market", DistrictKind::Neighborhood, 380, 1520, 1, [4, 0, 0, 0, 0, 0], 0, 0, 0, "replaceable_parts", "", &[], &["shopping_mall"]),
    ("shopping_mall", "Shopping Mall", DistrictKind::Neighborhood, 440, 1760, 1, [0, 0, 2, 0, 0, 0], 0, 1, 0, "", "capitalism", &[], &["food_market"]),
    ("amphitheater", "Amphitheater", DistrictKind::TheaterSquare, 150, 600, 1, [0, 0, 0, 0, 2, 0], 0, 0, 0, "", "drama_and_poetry", &[], &[]),
    ("art_museum", "Art Museum", DistrictKind::TheaterSquare, 290, 1160, 2, [0, 0, 0, 0, 2, 0], 0, 0, 0, "", "humanism", &["amphitheater"], &["archaeological_museum"]),
    ("archaeological_museum", "Archaeological Museum", DistrictKind::TheaterSquare, 290, 1160, 2, [0, 0, 0, 0, 2, 0], 0, 0, 0, "", "humanism", &["amphitheater"], &["art_museum"]),
    ("broadcast_center", "Broadcast Center", DistrictKind::TheaterSquare, 440, 1760, 3, [0, 0, 0, 0, 2, 0], 0, 0, 0, "radio", "", &["art_museum", "archaeological_museum"], &[]),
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
            id.into(),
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
                    Some(prerequisites[0].into())
                } else {
                    None
                },
                prerequisite_building_any: if prerequisites.len() > 1 {
                    prerequisites.iter().map(|s| (*s).into()).collect()
                } else {
                    vec![]
                },
                mutually_exclusive_buildings: exclusive.iter().map(|s| (*s).into()).collect(),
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
