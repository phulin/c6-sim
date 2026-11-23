//! Standard Gathering Storm district costs, upkeep, unlocks and ordinary adjacency.
use crate::{
    geography::NaturalWonder::{GreatBarrierReef, Pamukkale},
    model::Feature::{Geothermal, Rainforest, Reef, Woods},
    rules::{
        DistrictAdjacencyRule, DistrictAdjacencySource::*, DistrictDef, Requirements, Ruleset,
    },
    yields::Yields,
};
use std::num::NonZeroU8;
#[rustfmt::skip]
const DISTRICTS: &[(&str, &str, i32, i32, &str, &str)] = &[
    // Key, name, Production cost, Gold maintenance, technology, civic.
    ("campus", "Campus", 54, 1, "writing", ""),
    ("holy_site", "Holy Site", 54, 1, "astrology", ""),
    ("encampment", "Encampment", 54, 1, "bronze_working", ""),
    ("harbor", "Harbor", 54, 0, "celestial_navigation", ""),
    ("commercial_hub", "Commercial Hub", 54, 0, "currency", ""),
    ("entertainment_complex", "Entertainment Complex", 54, 1, "", "games_and_recreation"),
    ("theater_square", "Theater Square", 54, 1, "", "drama_and_poetry"),
    ("industrial_zone", "Industrial Zone", 54, 1, "apprenticeship", ""),
    ("aqueduct", "Aqueduct", 36, 0, "engineering", ""),
    ("neighborhood", "Neighborhood", 54, 0, "", "urbanization"),
    ("aerodrome", "Aerodrome", 54, 1, "flight", ""),
    ("spaceport", "Spaceport", 1800, 0, "rocketry", ""),
    ("government_plaza", "Government Plaza", 30, 1, "", "state_workforce"),
    ("water_park", "Water Park", 54, 1, "", "natural_history"),
    ("dam", "Dam", 81, 0, "buttress", ""),
    ("canal", "Canal", 81, 0, "steam_power", ""),
    ("diplomatic_quarter", "Diplomatic Quarter", 30, 1, "mathematics", ""),
    ("preserve", "Preserve", 54, 0, "", "mysticism"),
];
fn key(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.into())
}

/// Stock yields paid to the origin for each completed destination district.
pub(crate) fn trade_route_yields(district: &str, international: bool) -> Yields {
    let food = Yields {
        food: 100,
        ..Yields::ZERO
    };
    let production = Yields {
        production: 100,
        ..Yields::ZERO
    };
    let food_and_production = food + production;
    let gold = Yields {
        gold: 300,
        ..Yields::ZERO
    };
    let (domestic, foreign) = match district {
        "city_center" => (food_and_production, gold),
        "holy_site" | "lavra" => (
            food,
            Yields {
                faith: 100,
                ..Yields::ZERO
            },
        ),
        "campus" | "seowon" | "observatory" => (
            food,
            Yields {
                science: 100,
                ..Yields::ZERO
            },
        ),
        "encampment" | "ikanda" | "thanh" | "industrial_zone" | "hansa" | "oppidum" => {
            (production, production)
        }
        "harbor" | "royal_navy_dockyard" | "cothon" | "commercial_hub" | "suguba" => {
            (production, gold)
        }
        "entertainment_complex"
        | "street_carnival"
        | "hippodrome"
        | "water_park"
        | "copacabana" => (food, food),
        "theater_square" | "acropolis" => (
            food,
            Yields {
                culture: 100,
                ..Yields::ZERO
            },
        ),
        "government_plaza" => (
            food_and_production,
            Yields {
                gold: 200,
                ..Yields::ZERO
            },
        ),
        "diplomatic_quarter" => (
            food_and_production,
            Yields {
                culture: 100,
                ..Yields::ZERO
            },
        ),
        _ => return Yields::ZERO,
    };
    if international { foreign } else { domestic }
}

pub(crate) fn adjacency_rules(district: &str) -> Vec<DistrictAdjacencyRule> {
    let each = |source, percent| DistrictAdjacencyRule {
        source,
        per: NonZeroU8::MIN,
        percent,
    };
    let pair = |source| DistrictAdjacencyRule {
        source,
        per: NonZeroU8::new(2).unwrap(),
        percent: 100,
    };
    let family = |key: &str| DistrictFamily(key.into());
    let improvement = |key: &str| Improvement(key.into());
    let pamukkale = NaturalWonderKind(Pamukkale);
    let mut rules = match district {
        "campus" => vec![
            each(Mountain, 100),
            pair(Feature(Rainforest)),
            each(Feature(Reef), 200),
            each(Feature(Geothermal), 200),
            each(NaturalWonderKind(GreatBarrierReef), 200),
            each(pamukkale, 200),
        ],
        "holy_site" => vec![
            each(Mountain, 100),
            pair(Feature(Woods)),
            each(NaturalWonder, 200),
            each(pamukkale, 100),
        ],
        "commercial_hub" => vec![
            each(River, 200),
            each(family("harbor"), 200),
            each(pamukkale, 200),
        ],
        "harbor" => vec![each(family("city_center"), 200), each(CoastalResource, 100)],
        "industrial_zone" => vec![
            each(family("aqueduct"), 200),
            each(family("dam"), 200),
            each(family("canal"), 200),
            each(StrategicResource, 100),
            each(improvement("quarry"), 100),
            pair(improvement("mine")),
            pair(improvement("lumber_mill")),
        ],
        "theater_square" => vec![
            each(WorldWonder, 200),
            each(family("entertainment_complex"), 200),
            each(family("water_park"), 200),
            each(pamukkale, 200),
        ],
        _ => return Vec::new(),
    };
    rules.push(pair(District));
    rules
}

pub(super) fn install(rules: &mut Ruleset) {
    for &(id, name, cost, maintenance, technology, civic) in DISTRICTS {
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
        definition.maintenance = maintenance * 100;
        definition.adjacency_rules = adjacency_rules(id);
        definition.requirements = Requirements {
            technology: key(technology),
            civic: key(civic),
            resource: None,
        };
    }
}
