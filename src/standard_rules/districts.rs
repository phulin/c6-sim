//! Standard speed GS district base costs/unlocks; placement/adjacency remain simulator rules.
use crate::rules::{DistrictDef, Requirements, Ruleset};
#[rustfmt::skip]
const DISTRICTS: &[(&str, &str, i32, &str, &str)] = &[
    ("campus", "Campus", 54, "writing", ""),
    ("holy_site", "Holy Site", 54, "astrology", ""),
    ("encampment", "Encampment", 54, "bronze_working", ""),
    ("harbor", "Harbor", 54, "celestial_navigation", ""),
    ("commercial_hub", "Commercial Hub", 54, "currency", ""),
    ("entertainment_complex", "Entertainment Complex", 54, "", "games_and_recreation"),
    ("theater_square", "Theater Square", 54, "", "drama_and_poetry"),
    ("industrial_zone", "Industrial Zone", 54, "apprenticeship", ""),
    ("aqueduct", "Aqueduct", 36, "engineering", ""),
    ("neighborhood", "Neighborhood", 54, "", "urbanization"),
    ("aerodrome", "Aerodrome", 54, "flight", ""),
    ("spaceport", "Spaceport", 1800, "rocketry", ""),
    ("government_plaza", "Government Plaza", 30, "", "state_workforce"),
    ("water_park", "Water Park", 54, "", "natural_history"),
    ("dam", "Dam", 81, "buttress", ""),
    ("canal", "Canal", 81, "steam_power", ""),
    ("diplomatic_quarter", "Diplomatic Quarter", 30, "mathematics", ""),
    ("preserve", "Preserve", 54, "", "mysticism"),
];
fn key(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.into())
}
pub(super) fn install(rules: &mut Ruleset) {
    for &(id, name, cost, technology, civic) in DISTRICTS {
        let definition = rules
            .districts
            .entry(id.into())
            .or_insert_with(|| DistrictDef {
                naval_passage: id == "canal",
                specialty: !matches!(
                    id,
                    "aqueduct" | "dam" | "canal" | "neighborhood" | "spaceport"
                ),
                population_required: 1,
                coastal: id == "water_park" || id == "harbor",
                amenities: if id == "water_park" { 1 } else { 0 },
                ..DistrictDef::default()
            });
        definition.research_scaling = id != "spaceport";
        definition.discount_count = !matches!(
            id,
            "aqueduct" | "dam" | "canal" | "neighborhood" | "spaceport"
        );
        if id == "government_plaza" {
            definition.adjacency_contribution_percent = 100;
        }
        definition.discount = match id {
            "preserve" | "aqueduct" | "dam" | "canal" | "neighborhood" | "spaceport" => {
                crate::district_pricing::Discount::None
            }
            "government_plaza" | "diplomatic_quarter" => {
                crate::district_pricing::Discount::Government
            }
            _ => crate::district_pricing::Discount::Ordinary,
        };
        definition.name = name.into();
        definition.cost = cost * 100;
        definition.requirements = Requirements {
            technology: key(technology),
            civic: key(civic),
            resource: None,
        };
    }
}
