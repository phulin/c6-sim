//! Public GS ordinary building base facts; powered yields are environment effects.
use crate::{
    rules::{BuildingDef, Requirements, Ruleset},
    yields::Yields,
};
type Row = (
    &'static str,
    &'static str,
    &'static str,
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
    ("monument", "Monument", "city_center", 60, 240, 0, [0, 0, 0, 0, 1, 0], 0, 0, 0, "", "", &[], &[]),
    ("granary", "Granary", "city_center", 65, 260, 0, [1, 0, 0, 0, 0, 0], 2, 0, 0, "pottery", "", &[], &[]),
    ("water_mill", "Water Mill", "city_center", 80, 320, 0, [1, 1, 0, 0, 0, 0], 0, 0, 0, "wheel", "", &[], &[]),
    ("sewer", "Sewer", "city_center", 200, 800, 2, [0, 0, 0, 0, 0, 0], 2, 0, 0, "sanitation", "", &[], &[]),
    ("ancient_walls", "Ancient Walls", "city_center", 80, 0, 0, [0, 0, 0, 0, 0, 0], 0, 0, 100, "masonry", "", &[], &[]),
    ("medieval_walls", "Medieval Walls", "city_center", 220, 0, 0, [0, 0, 0, 0, 0, 0], 0, 0, 100, "castles", "", &["ancient_walls"], &[]),
    ("renaissance_walls", "Renaissance Walls", "city_center", 300, 0, 0, [0, 0, 0, 0, 0, 0], 0, 0, 100, "siege_tactics", "", &["medieval_walls"], &[]),
    ("library", "Library", "campus", 90, 360, 1, [0, 0, 0, 2, 0, 0], 0, 0, 0, "writing", "", &[], &[]),
    ("university", "University", "campus", 250, 1000, 2, [0, 0, 0, 4, 0, 0], 1, 0, 0, "education", "", &["library"], &[]),
    ("research_lab", "Research Lab", "campus", 440, 1760, 3, [0, 0, 0, 3, 0, 0], 0, 0, 0, "chemistry", "", &["university"], &[]),
    ("barracks", "Barracks", "encampment", 90, 360, 1, [0, 1, 0, 0, 0, 0], 1, 0, 0, "bronze_working", "", &[], &["stable"]),
    ("stable", "Stable", "encampment", 120, 480, 1, [0, 1, 0, 0, 0, 0], 1, 0, 0, "horseback_riding", "", &[], &["barracks"]),
    ("armory", "Armory", "encampment", 195, 780, 2, [0, 3, 0, 0, 0, 0], 0, 0, 0, "military_engineering", "", &["barracks", "stable"], &[]),
    ("military_academy", "Military Academy", "encampment", 330, 1320, 2, [0, 4, 0, 0, 0, 0], 1, 0, 0, "military_science", "", &["armory"], &[]),
    ("arena", "Arena", "entertainment_complex", 150, 600, 1, [0, 0, 0, 0, 1, 0], 0, 2, 0, "", "games_and_recreation", &[], &[]),
    ("zoo", "Zoo", "entertainment_complex", 360, 1440, 2, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "natural_history", &["arena"], &[]),
    ("stadium", "Stadium", "entertainment_complex", 480, 1920, 3, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "professional_sports", &["zoo"], &[]),
    ("ferris_wheel", "Ferris Wheel", "water_park", 290, 1160, 1, [0, 0, 0, 0, 3, 0], 0, 2, 0, "", "natural_history", &[], &[]),
    ("aquarium", "Aquarium", "water_park", 360, 1440, 2, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "natural_history", &["ferris_wheel"], &[]),
    ("aquatic_center", "Aquatics Center", "water_park", 480, 1920, 3, [0, 0, 0, 0, 0, 0], 0, 1, 0, "", "professional_sports", &["aquarium"], &[]),
    ("market", "Market", "commercial_hub", 120, 480, 0, [0, 0, 2, 0, 0, 0], 0, 0, 0, "currency", "", &[], &[]),
    ("bank", "Bank", "commercial_hub", 290, 1160, 0, [0, 0, 5, 0, 0, 0], 0, 0, 0, "banking", "", &["market"], &[]),
    ("stock_exchange", "Stock Exchange", "commercial_hub", 330, 1320, 0, [0, 0, 4, 0, 0, 0], 0, 0, 0, "economics", "", &["bank"], &[]),
    ("lighthouse", "Lighthouse", "harbor", 120, 480, 0, [0, 0, 0, 0, 0, 0], 1, 0, 0, "celestial_navigation", "", &[], &[]),
    ("shipyard", "Shipyard", "harbor", 290, 1160, 1, [1, 0, 0, 0, 0, 0], 0, 0, 0, "mass_production", "", &["lighthouse"], &[]),
    ("seaport", "Seaport", "harbor", 440, 1760, 0, [2, 0, 2, 0, 0, 0], 1, 0, 0, "electricity", "", &["shipyard"], &[]),
    ("workshop", "Workshop", "industrial_zone", 195, 780, 1, [0, 3, 0, 0, 0, 0], 0, 0, 0, "apprenticeship", "", &[], &[]),
    ("factory", "Factory", "industrial_zone", 330, 1320, 2, [0, 3, 0, 0, 0, 0], 0, 0, 0, "industrialization", "", &["workshop"], &[]),
    ("coal_power_plant", "Coal Power Plant", "industrial_zone", 300, 1200, 3, [0, 0, 0, 0, 0, 0], 0, 0, 0, "industrialization", "", &["factory"], &["oil_power_plant", "nuclear_power_plant"]),
    ("oil_power_plant", "Oil Power Plant", "industrial_zone", 360, 1440, 3, [0, 3, 0, 0, 0, 0], 0, 0, 0, "electricity", "", &["factory"], &["coal_power_plant", "nuclear_power_plant"]),
    ("nuclear_power_plant", "Nuclear Power Plant", "industrial_zone", 480, 1920, 3, [0, 4, 0, 3, 0, 0], 0, 0, 0, "nuclear_fission", "", &["factory"], &["coal_power_plant", "oil_power_plant"]),
    ("hangar", "Hangar", "aerodrome", 380, 1520, 1, [0, 2, 0, 0, 0, 0], 0, 0, 0, "flight", "", &[], &[]),
    ("airport", "Airport", "aerodrome", 480, 1920, 2, [0, 4, 0, 0, 0, 0], 0, 0, 0, "advanced_flight", "", &["hangar"], &[]),
    ("food_market", "Food Market", "neighborhood", 380, 1520, 1, [4, 0, 0, 0, 0, 0], 0, 0, 0, "replaceable_parts", "", &[], &["shopping_mall"]),
    ("shopping_mall", "Shopping Mall", "neighborhood", 440, 1760, 1, [0, 0, 2, 0, 0, 0], 0, 1, 0, "", "capitalism", &[], &["food_market"]),
    ("amphitheater", "Amphitheater", "theater_square", 150, 600, 1, [0, 0, 0, 0, 2, 0], 0, 0, 0, "", "drama_and_poetry", &[], &[]),
    ("art_museum", "Art Museum", "theater_square", 290, 1160, 2, [0, 0, 0, 0, 2, 0], 0, 0, 0, "", "humanism", &["amphitheater"], &["archaeological_museum"]),
    ("archaeological_museum", "Archaeological Museum", "theater_square", 290, 1160, 2, [0, 0, 0, 0, 2, 0], 0, 0, 0, "", "humanism", &["amphitheater"], &["art_museum"]),
    ("broadcast_center", "Broadcast Center", "theater_square", 440, 1760, 3, [0, 0, 0, 0, 2, 0], 0, 0, 0, "radio", "", &["art_museum", "archaeological_museum"], &[]),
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
                district: district.into(),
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
