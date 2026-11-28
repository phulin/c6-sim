//! A broad, approximate, independently authored Civilization VI-inspired catalog.
//!
//! This is a playable representative ruleset, not an official game database or a
//! claim of native parity. See `docs/rules.md` for the catalog and scope.
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;

// ID, display name, era ordinal, cost in whole science/culture, all prerequisites.
type ResearchRow = (&'static str, &'static str, u8, i32, &'static [&'static str]);
const TECHS: &[ResearchRow] = &[
    ("pottery", "Pottery", 0, 25, &[]),
    ("animal_husbandry", "Animal Husbandry", 0, 25, &[]),
    ("mining", "Mining", 0, 25, &[]),
    ("sailing", "Sailing", 0, 50, &[]),
    ("astrology", "Astrology", 0, 50, &[]),
    ("irrigation", "Irrigation", 0, 50, &["pottery"]),
    ("writing", "Writing", 0, 50, &["pottery"]),
    ("archery", "Archery", 0, 50, &["animal_husbandry"]),
    ("bronze_working", "Bronze Working", 0, 80, &["mining"]),
    ("masonry", "Masonry", 0, 80, &["mining"]),
    ("wheel", "Wheel", 0, 80, &["mining"]),
    (
        "celestial_navigation",
        "Celestial Navigation",
        1,
        120,
        &["sailing", "astrology"],
    ),
    ("currency", "Currency", 1, 120, &["writing"]),
    (
        "horseback_riding",
        "Horseback Riding",
        1,
        120,
        &["animal_husbandry"],
    ),
    ("iron_working", "Iron Working", 1, 120, &["bronze_working"]),
    ("engineering", "Engineering", 1, 200, &["wheel", "masonry"]),
    ("mathematics", "Mathematics", 1, 200, &["writing", "wheel"]),
    (
        "construction",
        "Construction",
        1,
        200,
        &["masonry", "horseback_riding"],
    ),
    (
        "apprenticeship",
        "Apprenticeship",
        2,
        275,
        &["currency", "engineering"],
    ),
    (
        "stirrups",
        "Stirrups",
        2,
        360,
        &["horseback_riding", "iron_working"],
    ),
    (
        "machinery",
        "Machinery",
        2,
        360,
        &["engineering", "iron_working"],
    ),
    (
        "education",
        "Education",
        2,
        390,
        &["mathematics", "apprenticeship"],
    ),
    (
        "military_engineering",
        "Military Engineering",
        2,
        390,
        &["construction"],
    ),
    ("castles", "Castles", 2, 390, &["construction"]),
    (
        "cartography",
        "Cartography",
        3,
        490,
        &["celestial_navigation", "education"],
    ),
    (
        "mass_production",
        "Mass Production",
        3,
        490,
        &["apprenticeship", "celestial_navigation"],
    ),
    ("banking", "Banking", 3, 490, &["education", "currency"]),
    (
        "gunpowder",
        "Gunpowder",
        3,
        490,
        &["military_engineering", "apprenticeship"],
    ),
    ("printing", "Printing", 3, 490, &["machinery"]),
    ("astronomy", "Astronomy", 3, 600, &["education"]),
    ("metal_casting", "Metal Casting", 3, 660, &["gunpowder"]),
    (
        "industrialization",
        "Industrialization",
        4,
        700,
        &["mass_production", "banking"],
    ),
    (
        "scientific_theory",
        "Scientific Theory",
        4,
        700,
        &["astronomy", "printing"],
    ),
    ("ballistics", "Ballistics", 4, 840, &["metal_casting"]),
    ("steam_power", "Steam Power", 4, 840, &["industrialization"]),
    (
        "military_science",
        "Military Science",
        4,
        840,
        &["printing", "gunpowder"],
    ),
    ("sanitation", "Sanitation", 4, 700, &["scientific_theory"]),
    ("electricity", "Electricity", 5, 985, &["steam_power"]),
    (
        "radio",
        "Radio",
        5,
        985,
        &["scientific_theory", "electricity"],
    ),
    ("chemistry", "Chemistry", 5, 985, &["sanitation"]),
    (
        "steel",
        "Steel",
        5,
        1140,
        &["ballistics", "industrialization"],
    ),
    (
        "combustion",
        "Combustion",
        5,
        1140,
        &["steam_power", "military_science"],
    ),
    (
        "flight",
        "Flight",
        5,
        985,
        &["industrialization", "scientific_theory"],
    ),
    (
        "advanced_flight",
        "Advanced Flight",
        6,
        1250,
        &["flight", "radio"],
    ),
    ("rocketry", "Rocketry", 6, 1480, &["radio", "chemistry"]),
    (
        "nuclear_fission",
        "Nuclear Fission",
        6,
        1480,
        &["chemistry", "steel"],
    ),
    ("computers", "Computers", 6, 1250, &["electricity", "radio"]),
    (
        "combined_arms",
        "Combined Arms",
        6,
        1480,
        &["combustion", "steel"],
    ),
    (
        "satellites",
        "Satellites",
        7,
        1850,
        &["rocketry", "advanced_flight"],
    ),
    (
        "robotics",
        "Robotics",
        7,
        2155,
        &["computers", "combined_arms"],
    ),
    (
        "nanotechnology",
        "Nanotechnology",
        7,
        2155,
        &["satellites", "nuclear_fission"],
    ),
    (
        "telecommunications",
        "Telecommunications",
        7,
        1850,
        &["computers", "radio"],
    ),
    (
        "smart_materials",
        "Smart Materials",
        8,
        2400,
        &["nanotechnology", "robotics"],
    ),
    (
        "offworld_mission",
        "Offworld Mission",
        8,
        2600,
        &["smart_materials"],
    ),
    (
        "future_tech",
        "Future Technology",
        8,
        3000,
        &["offworld_mission", "telecommunications"],
    ),
];
const CIVICS: &[ResearchRow] = &[
    ("code_of_laws", "Code of Laws", 0, 20, &[]),
    ("craftsmanship", "Craftsmanship", 0, 40, &["code_of_laws"]),
    ("foreign_trade", "Foreign Trade", 0, 40, &["code_of_laws"]),
    (
        "military_tradition",
        "Military Tradition",
        0,
        50,
        &["craftsmanship"],
    ),
    (
        "state_workforce",
        "State Workforce",
        0,
        70,
        &["craftsmanship"],
    ),
    ("early_empire", "Early Empire", 0, 70, &["foreign_trade"]),
    ("mysticism", "Mysticism", 0, 50, &["foreign_trade"]),
    (
        "political_philosophy",
        "Political Philosophy",
        1,
        110,
        &["state_workforce", "early_empire"],
    ),
    (
        "drama_and_poetry",
        "Drama and Poetry",
        1,
        110,
        &["early_empire"],
    ),
    (
        "military_training",
        "Military Training",
        1,
        120,
        &["military_tradition", "state_workforce"],
    ),
    (
        "theology",
        "Theology",
        1,
        120,
        &["mysticism", "drama_and_poetry"],
    ),
    (
        "defensive_tactics",
        "Defensive Tactics",
        1,
        175,
        &["political_philosophy"],
    ),
    (
        "recorded_history",
        "Recorded History",
        1,
        175,
        &["political_philosophy", "drama_and_poetry"],
    ),
    ("feudalism", "Feudalism", 2, 275, &["defensive_tactics"]),
    (
        "civil_service",
        "Civil Service",
        2,
        275,
        &["defensive_tactics", "recorded_history"],
    ),
    (
        "mercenaries",
        "Mercenaries",
        2,
        290,
        &["military_training", "feudalism"],
    ),
    ("medieval_faires", "Medieval Faires", 2, 385, &["feudalism"]),
    ("guilds", "Guilds", 2, 385, &["civil_service", "feudalism"]),
    (
        "divine_right",
        "Divine Right",
        2,
        385,
        &["theology", "civil_service"],
    ),
    (
        "exploration",
        "Exploration",
        3,
        400,
        &["mercenaries", "medieval_faires"],
    ),
    ("humanism", "Humanism", 3, 540, &["guilds"]),
    (
        "reformed_church",
        "Reformed Church",
        3,
        540,
        &["divine_right"],
    ),
    (
        "diplomatic_service",
        "Diplomatic Service",
        3,
        600,
        &["guilds"],
    ),
    (
        "enlightenment",
        "The Enlightenment",
        3,
        655,
        &["humanism", "diplomatic_service"],
    ),
    (
        "civil_engineering",
        "Civil Engineering",
        4,
        920,
        &["enlightenment"],
    ),
    (
        "nationalism",
        "Nationalism",
        4,
        920,
        &["enlightenment", "exploration"],
    ),
    (
        "colonialism",
        "Colonialism",
        4,
        920,
        &["exploration", "diplomatic_service"],
    ),
    (
        "urbanization",
        "Urbanization",
        4,
        1060,
        &["civil_engineering"],
    ),
    ("natural_history", "Natural History", 4, 870, &["humanism"]),
    (
        "scorched_earth",
        "Scorched Earth",
        4,
        1060,
        &["nationalism"],
    ),
    (
        "conservation",
        "Conservation",
        5,
        1255,
        &["natural_history", "urbanization"],
    ),
    ("mass_media", "Mass Media", 5, 1410, &["urbanization"]),
    ("mobilization", "Mobilization", 5, 1410, &["nationalism"]),
    (
        "ideology",
        "Ideology",
        5,
        1410,
        &["mass_media", "mobilization"],
    ),
    ("democracy", "Democracy", 5, 1715, &["ideology"]),
    ("fascism", "Fascism", 5, 1715, &["ideology"]),
    ("communism", "Communism", 5, 1715, &["ideology"]),
    (
        "cultural_heritage",
        "Cultural Heritage",
        6,
        1955,
        &["conservation", "mass_media"],
    ),
    ("cold_war", "Cold War", 6, 2185, &["ideology"]),
    ("space_race", "Space Race", 6, 2415, &["cold_war"]),
    (
        "professional_sports",
        "Professional Sports",
        6,
        2185,
        &["mass_media"],
    ),
    (
        "social_media",
        "Social Media",
        7,
        2880,
        &["cultural_heritage", "cold_war"],
    ),
    ("globalization", "Globalization", 7, 2880, &["space_race"]),
    (
        "environmentalism",
        "Environmentalism",
        7,
        2880,
        &["conservation", "globalization"],
    ),
    (
        "near_future_governance",
        "Near Future Governance",
        8,
        3200,
        &["social_media", "globalization"],
    ),
    (
        "future_civic",
        "Future Civic",
        8,
        3600,
        &["near_future_governance", "environmentalism"],
    ),
];

use crate::{
    model::{Era, Terrain},
    modifier::{Condition, Effect, Modifier, Target},
    rules::*,
    yields::Yields,
};

fn era(value: u8) -> Era {
    match value {
        0 => Era::Ancient,
        1 => Era::Classical,
        2 => Era::Medieval,
        3 => Era::Renaissance,
        4 => Era::Industrial,
        5 => Era::Modern,
        6 => Era::Atomic,
        7 => Era::Information,
        _ => Era::Future,
    }
}
fn key(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}
fn requirements(technology: &str, civic: &str) -> Requirements {
    Requirements {
        technology: key(technology),
        civic: key(civic),
        resource: None,
    }
}
fn yields(food: i32, production: i32, gold: i32, science: i32, culture: i32, faith: i32) -> Yields {
    Yields {
        food: food * 100,
        production: production * 100,
        gold: gold * 100,
        science: science * 100,
        culture: culture * 100,
        faith: faith * 100,
    }
}
fn modifier(target: Target, effect: Effect) -> Modifier {
    Modifier {
        target,
        condition: Condition::Always,
        effect,
    }
}
fn research(row: &ResearchRow) -> ResearchDef {
    ResearchDef {
        name: row.1.into(),
        era: era(row.2),
        cost: row.3 * 100,
        prerequisites: row.4.iter().map(|s| (*s).into()).collect(),
        boost_description: String::new(),
    }
}

/// Construct the stock approximate ruleset with deterministic, semantic string IDs.
///
/// Values use the engine's hundredths convention for yields/costs; unit movement,
/// strength, population, housing, amenities and charges are whole numbers.
/// Callers may freely edit the returned owned definitions before creating a game.
pub fn stock_ruleset() -> Ruleset {
    let mut rules = Ruleset {
        name: "Broad Civ VI-inspired approximate rules".into(),
        ..Ruleset::default()
    };
    rules.technologies = TECHS.iter().map(|r| (r.0.into(), research(r))).collect();
    rules.civics = CIVICS.iter().map(|r| (r.0.into(), research(r))).collect();
    add_districts(&mut rules);
    add_buildings(&mut rules);
    add_improvements_resources(&mut rules);
    add_governments(&mut rules);
    add_projects_beliefs(&mut rules);
    crate::standard_rules::install(&mut rules);
    crate::ordinary_content::install_rules(&mut rules);
    crate::religion::install_rules(&mut rules);
    crate::culture::install_rules(&mut rules);
    crate::diplomacy::install_rules(&mut rules);
    crate::environment::install_rules(&mut rules);
    crate::congress::install_rules(&mut rules);
    crate::air::install_rules(&mut rules);
    crate::espionage::install_rules(&mut rules);
    crate::civilization::catalog::register(&mut rules);
    crate::ordinary_content::install_building_effects(&mut rules);
    crate::city_economy::specialists::install(&mut rules);
    crate::culture::finalize_people_metadata(&mut rules);
    install_resource_amenity_order(&mut rules);
    rules.unit_production_rules = crate::production_rules::catalog::compile(&rules);
    crate::unit_economy::install(&mut rules).expect("stock unit acquisition registry is valid");
    let research_domains = crate::research::membership::Domains::new(&rules);
    rules.policies.build_research_hints(&research_domains);
    rules
}

fn install_resource_amenity_order(rules: &mut Ruleset) {
    for (order, key) in [
        ResourceKind::Citrus,
        ResourceKind::Cocoa,
        ResourceKind::Coffee,
        ResourceKind::Cotton,
        ResourceKind::Diamonds,
        ResourceKind::Dyes,
        ResourceKind::Furs,
        ResourceKind::Gypsum,
        ResourceKind::Incense,
        ResourceKind::Ivory,
        ResourceKind::Jade,
        ResourceKind::Marble,
        ResourceKind::Mercury,
        ResourceKind::Pearls,
        ResourceKind::Salt,
        ResourceKind::Silk,
        ResourceKind::Silver,
        ResourceKind::Spices,
        ResourceKind::Sugar,
        ResourceKind::Tea,
        ResourceKind::Tobacco,
        ResourceKind::Truffles,
        ResourceKind::Whales,
        ResourceKind::Wine,
        ResourceKind::Jeans,
        ResourceKind::Perfume,
        ResourceKind::Cosmetics,
        ResourceKind::Toys,
        ResourceKind::Cinnamon,
        ResourceKind::Cloves,
        ResourceKind::Amber,
        ResourceKind::Olives,
        ResourceKind::Turtles,
    ]
    .into_iter()
    .enumerate()
    {
        rules.resources.get_mut(key).unwrap().amenity_order = Some(order as u32);
    }
}

impl Ruleset {
    /// Convenience constructor for [`stock_ruleset`].
    pub fn stock() -> Self {
        stock_ruleset()
    }
}

fn add_districts(r: &mut Ruleset) {
    // id/name/cost/technology/civic/base yields/adjacency/coastal/housing/amenities
    for (id, name, cost, tech, civic, base, adjacency, coastal, housing, amenities) in [
        (
            DistrictKind::CityCenter,
            "City Center",
            0,
            "",
            "",
            Yields::ZERO,
            Yields::ZERO,
            false,
            0,
            0,
        ),
        (
            DistrictKind::Campus,
            "Campus",
            60,
            "writing",
            "",
            Yields::ZERO,
            yields(0, 0, 0, 1, 0, 0),
            false,
            0,
            0,
        ),
        (
            DistrictKind::HolySite,
            "Holy Site",
            60,
            "astrology",
            "",
            Yields::ZERO,
            yields(0, 0, 0, 0, 0, 1),
            false,
            0,
            0,
        ),
        (
            DistrictKind::Encampment,
            "Encampment",
            60,
            "bronze_working",
            "",
            Yields::ZERO,
            Yields::ZERO,
            false,
            0,
            0,
        ),
        (
            DistrictKind::CommercialHub,
            "Commercial Hub",
            60,
            "currency",
            "",
            Yields::ZERO,
            yields(0, 0, 1, 0, 0, 0),
            false,
            0,
            0,
        ),
        (
            DistrictKind::Harbor,
            "Harbor",
            60,
            "celestial_navigation",
            "",
            Yields::ZERO,
            yields(0, 0, 1, 0, 0, 0),
            true,
            0,
            0,
        ),
        (
            DistrictKind::TheaterSquare,
            "Theater Square",
            60,
            "",
            "drama_and_poetry",
            Yields::ZERO,
            yields(0, 0, 0, 0, 1, 0),
            false,
            0,
            0,
        ),
        (
            DistrictKind::EntertainmentComplex,
            "Entertainment Complex",
            60,
            "",
            "defensive_tactics",
            Yields::ZERO,
            Yields::ZERO,
            false,
            0,
            1,
        ),
        (
            DistrictKind::IndustrialZone,
            "Industrial Zone",
            60,
            "apprenticeship",
            "",
            Yields::ZERO,
            yields(0, 1, 0, 0, 0, 0),
            false,
            0,
            0,
        ),
        (
            DistrictKind::Aqueduct,
            "Aqueduct",
            80,
            "engineering",
            "",
            Yields::ZERO,
            Yields::ZERO,
            false,
            4,
            0,
        ),
        (
            DistrictKind::Neighborhood,
            "Neighborhood",
            200,
            "",
            "urbanization",
            Yields::ZERO,
            Yields::ZERO,
            false,
            6,
            0,
        ),
        (
            DistrictKind::Aerodrome,
            "Aerodrome",
            300,
            "flight",
            "",
            Yields::ZERO,
            Yields::ZERO,
            false,
            0,
            0,
        ),
        (
            DistrictKind::Spaceport,
            "Spaceport",
            1200,
            "rocketry",
            "",
            Yields::ZERO,
            Yields::ZERO,
            false,
            0,
            0,
        ),
        (
            DistrictKind::GovernmentPlaza,
            "Government Plaza",
            30,
            "",
            "state_workforce",
            Yields::ZERO,
            Yields::ZERO,
            false,
            0,
            0,
        ),
    ] {
        let specialty = !matches!(
            id,
            DistrictKind::CityCenter
                | DistrictKind::Aqueduct
                | DistrictKind::Neighborhood
                | DistrictKind::Spaceport
        );
        r.districts.insert(
            id.into(),
            DistrictDef {
                defensible: id == DistrictKind::Encampment,
                city_strength_modifier: None,
                research_scaling: false,
                discount_count: false,
                discount: crate::district_pricing::Discount::None,
                specialist_yields: None,
                naval_passage: false,
                land_formation_training: false,
                building_bonus_yields: Yields::ZERO,
                naval_training_movement: 0,
                foreign_continent_loyalty: 0,
                great_person_expenditure_tiles: 0,
                naval_full_heal: false,
                flight_culture_adjacency_tourism: false,
                great_people_points: Vec::new(),
                name: name.into(),
                cost: cost * 100,
                maintenance: 0,
                specialty,
                population_required: if specialty { 1 } else { 0 },
                coastal,
                base_yields: base,
                adjacency,
                adjacency_rules: Vec::new(),
                adjacency_contribution_percent: 0,
                housing,
                amenities,
                requirements: requirements(tech, civic),
            },
        );
    }
}

fn add_buildings(r: &mut Ruleset) {
    // id, name, district, cost, tech, civic, predecessor, yields, housing, amenities, defense
    for (id, name, district, cost, tech, civic, previous, output, housing, amenities, defense) in [
        (
            BuildingKind::Monument,
            "Monument",
            DistrictKind::CityCenter,
            60,
            "",
            "",
            None,
            yields(0, 0, 0, 0, 2, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Granary,
            "Granary",
            DistrictKind::CityCenter,
            65,
            "pottery",
            "",
            None,
            yields(1, 0, 0, 0, 0, 0),
            2,
            0,
            0,
        ),
        (
            BuildingKind::WaterMill,
            "Water Mill",
            DistrictKind::CityCenter,
            80,
            "wheel",
            "",
            None,
            yields(1, 1, 0, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::AncientWalls,
            "Ancient Walls",
            DistrictKind::CityCenter,
            80,
            "masonry",
            "",
            None,
            Yields::ZERO,
            0,
            0,
            100,
        ),
        (
            BuildingKind::MedievalWalls,
            "Medieval Walls",
            DistrictKind::CityCenter,
            220,
            "castles",
            "",
            Some(BuildingKind::AncientWalls),
            Yields::ZERO,
            0,
            0,
            100,
        ),
        (
            BuildingKind::RenaissanceWalls,
            "Renaissance Walls",
            DistrictKind::CityCenter,
            300,
            "metal_casting",
            "",
            Some(BuildingKind::MedievalWalls),
            Yields::ZERO,
            0,
            0,
            100,
        ),
        (
            BuildingKind::Sewer,
            "Sewer",
            DistrictKind::CityCenter,
            200,
            "sanitation",
            "",
            None,
            Yields::ZERO,
            2,
            0,
            0,
        ),
        (
            BuildingKind::Library,
            "Library",
            DistrictKind::Campus,
            90,
            "writing",
            "",
            None,
            yields(0, 0, 0, 2, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::University,
            "University",
            DistrictKind::Campus,
            250,
            "education",
            "",
            Some(BuildingKind::Library),
            yields(0, 0, 0, 4, 0, 0),
            1,
            0,
            0,
        ),
        (
            BuildingKind::ResearchLab,
            "Research Lab",
            DistrictKind::Campus,
            440,
            "chemistry",
            "",
            Some(BuildingKind::University),
            yields(0, 0, 0, 8, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Shrine,
            "Shrine",
            DistrictKind::HolySite,
            70,
            "astrology",
            "",
            None,
            yields(0, 0, 0, 0, 0, 2),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Temple,
            "Temple",
            DistrictKind::HolySite,
            120,
            "",
            "theology",
            Some(BuildingKind::Shrine),
            yields(0, 0, 0, 0, 0, 4),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Cathedral,
            "Cathedral",
            DistrictKind::HolySite,
            190,
            "",
            "reformed_church",
            Some(BuildingKind::Temple),
            yields(0, 0, 0, 0, 1, 3),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Barracks,
            "Barracks",
            DistrictKind::Encampment,
            90,
            "bronze_working",
            "",
            None,
            yields(0, 1, 0, 0, 0, 0),
            1,
            0,
            0,
        ),
        (
            BuildingKind::Stable,
            "Stable",
            DistrictKind::Encampment,
            120,
            "horseback_riding",
            "",
            None,
            yields(0, 1, 0, 0, 0, 0),
            1,
            0,
            0,
        ),
        (
            BuildingKind::Armory,
            "Armory",
            DistrictKind::Encampment,
            195,
            "military_engineering",
            "",
            Some(BuildingKind::Barracks),
            yields(0, 2, 0, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::MilitaryAcademy,
            "Military Academy",
            DistrictKind::Encampment,
            330,
            "military_science",
            "",
            Some(BuildingKind::Armory),
            yields(0, 4, 0, 0, 0, 0),
            1,
            0,
            0,
        ),
        (
            BuildingKind::Market,
            "Market",
            DistrictKind::CommercialHub,
            120,
            "currency",
            "",
            None,
            yields(0, 0, 3, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Bank,
            "Bank",
            DistrictKind::CommercialHub,
            290,
            "banking",
            "",
            Some(BuildingKind::Market),
            yields(0, 0, 5, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::StockExchange,
            "Stock Exchange",
            DistrictKind::CommercialHub,
            390,
            "electricity",
            "",
            Some(BuildingKind::Bank),
            yields(0, 0, 9, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Lighthouse,
            "Lighthouse",
            DistrictKind::Harbor,
            120,
            "celestial_navigation",
            "",
            None,
            yields(1, 0, 1, 0, 0, 0),
            1,
            0,
            0,
        ),
        (
            BuildingKind::Shipyard,
            "Shipyard",
            DistrictKind::Harbor,
            290,
            "mass_production",
            "",
            Some(BuildingKind::Lighthouse),
            yields(0, 3, 0, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Seaport,
            "Seaport",
            DistrictKind::Harbor,
            440,
            "electricity",
            "",
            Some(BuildingKind::Shipyard),
            yields(2, 2, 2, 0, 0, 0),
            1,
            0,
            0,
        ),
        (
            BuildingKind::Amphitheater,
            "Amphitheater",
            DistrictKind::TheaterSquare,
            150,
            "",
            "drama_and_poetry",
            None,
            yields(0, 0, 0, 0, 2, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::ArtMuseum,
            "Art Museum",
            DistrictKind::TheaterSquare,
            290,
            "",
            "humanism",
            Some(BuildingKind::Amphitheater),
            yields(0, 0, 0, 0, 4, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::ArchaeologicalMuseum,
            "Archaeological Museum",
            DistrictKind::TheaterSquare,
            290,
            "",
            "natural_history",
            Some(BuildingKind::Amphitheater),
            yields(0, 0, 0, 0, 4, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::BroadcastCenter,
            "Broadcast Center",
            DistrictKind::TheaterSquare,
            440,
            "radio",
            "",
            Some(BuildingKind::ArtMuseum),
            yields(0, 0, 0, 0, 6, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Arena,
            "Arena",
            DistrictKind::EntertainmentComplex,
            150,
            "",
            "defensive_tactics",
            None,
            yields(0, 0, 0, 0, 1, 0),
            0,
            1,
            0,
        ),
        (
            BuildingKind::Zoo,
            "Zoo",
            DistrictKind::EntertainmentComplex,
            360,
            "",
            "natural_history",
            Some(BuildingKind::Arena),
            Yields::ZERO,
            0,
            1,
            0,
        ),
        (
            BuildingKind::Stadium,
            "Stadium",
            DistrictKind::EntertainmentComplex,
            480,
            "",
            "professional_sports",
            Some(BuildingKind::Zoo),
            yields(0, 0, 0, 0, 2, 0),
            0,
            2,
            0,
        ),
        (
            BuildingKind::Workshop,
            "Workshop",
            DistrictKind::IndustrialZone,
            195,
            "apprenticeship",
            "",
            None,
            yields(0, 3, 0, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Factory,
            "Factory",
            DistrictKind::IndustrialZone,
            330,
            "industrialization",
            "",
            Some(BuildingKind::Workshop),
            yields(0, 6, 0, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::CoalPowerPlant,
            "Coal Power Plant",
            DistrictKind::IndustrialZone,
            300,
            "industrialization",
            "",
            Some(BuildingKind::Factory),
            yields(0, 4, 0, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::NuclearPowerPlant,
            "Nuclear Power Plant",
            DistrictKind::IndustrialZone,
            480,
            "nuclear_fission",
            "",
            Some(BuildingKind::Factory),
            yields(0, 6, 0, 3, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Hangar,
            "Hangar",
            DistrictKind::Aerodrome,
            465,
            "flight",
            "",
            None,
            yields(0, 2, 0, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::Airport,
            "Airport",
            DistrictKind::Aerodrome,
            600,
            "advanced_flight",
            "",
            Some(BuildingKind::Hangar),
            yields(0, 4, 0, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::AncestralHall,
            "Ancestral Hall",
            DistrictKind::GovernmentPlaza,
            150,
            "",
            "political_philosophy",
            None,
            yields(0, 1, 0, 0, 0, 0),
            0,
            0,
            0,
        ),
        (
            BuildingKind::RoyalSociety,
            "Royal Society",
            DistrictKind::GovernmentPlaza,
            580,
            "",
            "democracy",
            Some(BuildingKind::AncestralHall),
            yields(0, 2, 0, 2, 0, 0),
            0,
            0,
            0,
        ),
    ] {
        let mut modifiers = Vec::new();
        if matches!(id, BuildingKind::Market | BuildingKind::Lighthouse) {
            modifiers.push(modifier(Target::Player, Effect::TradeCapacity(1)));
        }
        r.buildings.insert(
            id,
            BuildingDef {
                specialist_slots: 0,
                specialist_yield_bonus: Yields::ZERO,
                effects: Vec::new(),
                power_load: None,
                modifier_rules: Vec::new(),
                cavalry_training_movement: 0,
                great_people_points: Vec::new(),
                name: name.into(),
                district,
                cost: cost * 100,
                gold_cost: cost * 400,
                maintenance: if cost >= 190 { 200 } else { 100 },
                yields: output,
                housing,
                amenities,
                defense,
                outer_defense_strength: None,
                prerequisite_building: previous,
                prerequisite_building_any: Vec::new(),
                mutually_exclusive_buildings: Vec::new(),
                requirements: requirements(tech, civic),
                modifiers,
            },
        );
    }
}

fn add_improvements_resources(r: &mut Ruleset) {
    use Terrain::*;
    let land = vec![Grassland, Plains, Desert, Tundra, Snow];
    for (id, name, output, housing_hundredths, hills, terrains, resources, tech, civic) in [
        (
            ImprovementKind::Farm,
            "Farm",
            yields(1, 0, 0, 0, 0, 0),
            50,
            false,
            vec![Grassland, Plains, Desert],
            vec![ResourceKind::Wheat, ResourceKind::Rice, ResourceKind::Maize],
            "",
            "",
        ),
        (
            ImprovementKind::Mine,
            "Mine",
            yields(0, 1, 0, 0, 0, 0),
            0,
            true,
            land.clone(),
            vec![
                ResourceKind::Iron,
                ResourceKind::Niter,
                ResourceKind::Coal,
                ResourceKind::Aluminum,
                ResourceKind::Uranium,
                ResourceKind::Copper,
                ResourceKind::Silver,
                ResourceKind::Diamonds,
                ResourceKind::Amber,
                ResourceKind::Jade,
                ResourceKind::Mercury,
                ResourceKind::Salt,
            ],
            "mining",
            "",
        ),
        (
            ImprovementKind::Quarry,
            "Quarry",
            yields(0, 1, 0, 0, 0, 0),
            0,
            false,
            land.clone(),
            vec![
                ResourceKind::Stone,
                ResourceKind::Marble,
                ResourceKind::Gypsum,
            ],
            "masonry",
            "",
        ),
        (
            ImprovementKind::Pasture,
            "Pasture",
            yields(0, 1, 0, 0, 0, 0),
            50,
            false,
            land.clone(),
            vec![
                ResourceKind::Cattle,
                ResourceKind::Sheep,
                ResourceKind::Horses,
            ],
            "animal_husbandry",
            "",
        ),
        (
            ImprovementKind::Camp,
            "Camp",
            yields(0, 0, 1, 0, 0, 0),
            50,
            false,
            land.clone(),
            vec![
                ResourceKind::Deer,
                ResourceKind::Furs,
                ResourceKind::Ivory,
                ResourceKind::Honey,
                ResourceKind::Truffles,
            ],
            "animal_husbandry",
            "",
        ),
        (
            ImprovementKind::Plantation,
            "Plantation",
            yields(0, 0, 2, 0, 0, 0),
            50,
            false,
            land.clone(),
            vec![
                ResourceKind::Silk,
                ResourceKind::Spices,
                ResourceKind::Incense,
                ResourceKind::Cotton,
                ResourceKind::Sugar,
                ResourceKind::Coffee,
                ResourceKind::Tea,
                ResourceKind::Bananas,
                ResourceKind::Citrus,
                ResourceKind::Cocoa,
                ResourceKind::Dyes,
                ResourceKind::Olives,
                ResourceKind::Tobacco,
                ResourceKind::Wine,
            ],
            "irrigation",
            "",
        ),
        (
            ImprovementKind::FishingBoats,
            "Fishing Boats",
            yields(1, 0, 0, 0, 0, 0),
            50,
            false,
            vec![Coast, Ocean],
            vec![
                ResourceKind::Fish,
                ResourceKind::Crabs,
                ResourceKind::Pearls,
                ResourceKind::Whales,
                ResourceKind::Amber,
                ResourceKind::Turtles,
            ],
            "sailing",
            "",
        ),
        (
            ImprovementKind::LumberMill,
            "Lumber Mill",
            yields(0, 2, 0, 0, 0, 0),
            0,
            false,
            land.clone(),
            vec![],
            "construction",
            "",
        ),
        (
            ImprovementKind::OilWell,
            "Oil Well",
            yields(0, 2, 0, 0, 0, 0),
            0,
            false,
            land.clone(),
            vec![ResourceKind::Oil],
            "combustion",
            "",
        ),
        (
            ImprovementKind::OffshoreOilRig,
            "Offshore Oil Rig",
            yields(0, 2, 0, 0, 0, 0),
            0,
            false,
            vec![Coast, Ocean],
            vec![ResourceKind::Oil],
            "combustion",
            "",
        ),
        (
            ImprovementKind::Fort,
            "Fort",
            Yields::ZERO,
            0,
            false,
            land.clone(),
            vec![],
            "military_engineering",
            "",
        ),
        (
            ImprovementKind::SeasideResort,
            "Seaside Resort",
            yields(0, 0, 4, 0, 2, 0),
            0,
            false,
            vec![Grassland, Plains, Desert],
            vec![],
            "radio",
            "",
        ),
        (
            ImprovementKind::SolarFarm,
            "Solar Farm",
            yields(0, 2, 1, 0, 0, 0),
            0,
            false,
            vec![Grassland, Plains, Desert],
            vec![],
            "smart_materials",
            "",
        ),
    ] {
        r.improvements.insert(
            id,
            ImprovementDef {
                automatic_fortification: id == ImprovementKind::Fort,
                flight_tourism_source: None,
                owner_change: None,
                destination_route_yields: None,
                tourism: 0,
                adjacency_effects: Vec::new(),
                effects: Vec::new(),
                pillage_reward: None,
                forbidden_features: Vec::new(),
                requires_resource_free: false,
                work_target: Default::default(),
                disallow_adjacent_same_kind: false,
                one_per_city: false,
                can_pillage: true,
                can_remove: true,
                workable: true,
                name: name.into(),
                yields: output,
                housing_hundredths,
                amenities: 0,
                valid_terrains: terrains,
                valid_resources: resources,
                requires_hills: hills,
                requirements: requirements(tech, civic),
            },
        );
    }
    // Strategic resource extraction is permitted on its deposit even without hills.
    // Consumers must use valid_resources as the explicit resource-placement exception.
    for (id, name, class, output, improvement, reveal, terrains) in [
        (
            ResourceKind::Wheat,
            "Wheat",
            ResourceClass::Bonus,
            yields(1, 0, 0, 0, 0, 0),
            ImprovementKind::Farm,
            "",
            vec![Plains, Desert],
        ),
        (
            ResourceKind::Rice,
            "Rice",
            ResourceClass::Bonus,
            yields(1, 0, 0, 0, 0, 0),
            ImprovementKind::Farm,
            "",
            vec![Grassland],
        ),
        (
            ResourceKind::Cattle,
            "Cattle",
            ResourceClass::Bonus,
            yields(1, 0, 0, 0, 0, 0),
            ImprovementKind::Pasture,
            "",
            vec![Grassland],
        ),
        (
            ResourceKind::Sheep,
            "Sheep",
            ResourceClass::Bonus,
            yields(1, 0, 0, 0, 0, 0),
            ImprovementKind::Pasture,
            "",
            vec![Grassland, Plains, Tundra],
        ),
        (
            ResourceKind::Deer,
            "Deer",
            ResourceClass::Bonus,
            yields(0, 1, 0, 0, 0, 0),
            ImprovementKind::Camp,
            "",
            vec![Grassland, Plains, Tundra],
        ),
        (
            ResourceKind::Fish,
            "Fish",
            ResourceClass::Bonus,
            yields(1, 0, 0, 0, 0, 0),
            ImprovementKind::FishingBoats,
            "",
            vec![Coast, Ocean],
        ),
        (
            ResourceKind::Crabs,
            "Crabs",
            ResourceClass::Bonus,
            yields(0, 0, 2, 0, 0, 0),
            ImprovementKind::FishingBoats,
            "",
            vec![Coast],
        ),
        (
            ResourceKind::Stone,
            "Stone",
            ResourceClass::Bonus,
            yields(0, 1, 0, 0, 0, 0),
            ImprovementKind::Quarry,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Copper,
            "Copper",
            ResourceClass::Bonus,
            yields(0, 0, 2, 0, 0, 0),
            ImprovementKind::Mine,
            "",
            vec![Grassland, Plains, Desert, Tundra],
        ),
        (
            ResourceKind::Bananas,
            "Bananas",
            ResourceClass::Bonus,
            yields(1, 0, 0, 0, 0, 0),
            ImprovementKind::Plantation,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Horses,
            "Horses",
            ResourceClass::Strategic,
            yields(1, 1, 0, 0, 0, 0),
            ImprovementKind::Pasture,
            "animal_husbandry",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Iron,
            "Iron",
            ResourceClass::Strategic,
            yields(0, 0, 0, 1, 0, 0),
            ImprovementKind::Mine,
            "bronze_working",
            land.clone(),
        ),
        (
            ResourceKind::Niter,
            "Niter",
            ResourceClass::Strategic,
            yields(1, 1, 0, 0, 0, 0),
            ImprovementKind::Mine,
            "military_engineering",
            land.clone(),
        ),
        (
            ResourceKind::Coal,
            "Coal",
            ResourceClass::Strategic,
            yields(0, 2, 0, 0, 0, 0),
            ImprovementKind::Mine,
            "industrialization",
            land.clone(),
        ),
        (
            ResourceKind::Oil,
            "Oil",
            ResourceClass::Strategic,
            yields(0, 3, 0, 0, 0, 0),
            ImprovementKind::OilWell,
            "refining",
            vec![Desert, Tundra, Snow, Coast, Ocean],
        ),
        (
            ResourceKind::Aluminum,
            "Aluminum",
            ResourceClass::Strategic,
            yields(0, 0, 0, 1, 0, 0),
            ImprovementKind::Mine,
            "radio",
            land.clone(),
        ),
        (
            ResourceKind::Uranium,
            "Uranium",
            ResourceClass::Strategic,
            yields(0, 2, 0, 0, 0, 0),
            ImprovementKind::Mine,
            "combined_arms",
            land.clone(),
        ),
        (
            ResourceKind::Silver,
            "Silver",
            ResourceClass::Luxury,
            yields(0, 0, 3, 0, 0, 0),
            ImprovementKind::Mine,
            "",
            land.clone(),
        ),
        (
            ResourceKind::Diamonds,
            "Diamonds",
            ResourceClass::Luxury,
            yields(0, 0, 3, 0, 0, 0),
            ImprovementKind::Mine,
            "",
            land.clone(),
        ),
        (
            ResourceKind::Marble,
            "Marble",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 1, 0),
            ImprovementKind::Quarry,
            "",
            land.clone(),
        ),
        (
            ResourceKind::Gypsum,
            "Gypsum",
            ResourceClass::Luxury,
            yields(0, 1, 1, 0, 0, 0),
            ImprovementKind::Quarry,
            "",
            land.clone(),
        ),
        (
            ResourceKind::Silk,
            "Silk",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 1, 0),
            ImprovementKind::Plantation,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Spices,
            "Spices",
            ResourceClass::Luxury,
            yields(2, 0, 0, 0, 0, 0),
            ImprovementKind::Plantation,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Incense,
            "Incense",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 0, 1),
            ImprovementKind::Plantation,
            "",
            vec![Plains, Desert],
        ),
        (
            ResourceKind::Cotton,
            "Cotton",
            ResourceClass::Luxury,
            yields(0, 0, 3, 0, 0, 0),
            ImprovementKind::Plantation,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Sugar,
            "Sugar",
            ResourceClass::Luxury,
            yields(2, 0, 0, 0, 0, 0),
            ImprovementKind::Plantation,
            "",
            vec![Grassland],
        ),
        (
            ResourceKind::Coffee,
            "Coffee",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 1, 0),
            ImprovementKind::Plantation,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Tea,
            "Tea",
            ResourceClass::Luxury,
            yields(0, 0, 0, 1, 0, 0),
            ImprovementKind::Plantation,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Furs,
            "Furs",
            ResourceClass::Luxury,
            yields(0, 0, 1, 0, 0, 0),
            ImprovementKind::Camp,
            "",
            vec![Tundra, Snow],
        ),
        (
            ResourceKind::Ivory,
            "Ivory",
            ResourceClass::Luxury,
            yields(0, 1, 1, 0, 0, 0),
            ImprovementKind::Camp,
            "",
            vec![Plains, Desert],
        ),
        (
            ResourceKind::Pearls,
            "Pearls",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 0, 1),
            ImprovementKind::FishingBoats,
            "",
            vec![Coast],
        ),
        (
            ResourceKind::Whales,
            "Whales",
            ResourceClass::Luxury,
            yields(0, 1, 1, 0, 0, 0),
            ImprovementKind::FishingBoats,
            "",
            vec![Coast, Ocean],
        ),
        (
            ResourceKind::Maize,
            "Maize",
            ResourceClass::Bonus,
            yields(0, 0, 2, 0, 0, 0),
            ImprovementKind::Farm,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Honey,
            "Honey",
            ResourceClass::Luxury,
            yields(2, 0, 0, 0, 0, 0),
            ImprovementKind::Camp,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Amber,
            "Amber",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 1, 0),
            ImprovementKind::Mine,
            "",
            vec![Grassland, Plains, Tundra, Coast],
        ),
        (
            ResourceKind::Citrus,
            "Citrus",
            ResourceClass::Luxury,
            yields(2, 0, 0, 0, 0, 0),
            ImprovementKind::Plantation,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Cocoa,
            "Cocoa",
            ResourceClass::Luxury,
            yields(0, 0, 3, 0, 0, 0),
            ImprovementKind::Plantation,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Dyes,
            "Dyes",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 0, 1),
            ImprovementKind::Plantation,
            "",
            vec![Grassland, Plains, Tundra],
        ),
        (
            ResourceKind::Jade,
            "Jade",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 1, 0),
            ImprovementKind::Mine,
            "",
            vec![Grassland, Plains, Tundra],
        ),
        (
            ResourceKind::Mercury,
            "Mercury",
            ResourceClass::Luxury,
            yields(0, 0, 0, 1, 0, 0),
            ImprovementKind::Mine,
            "",
            vec![Plains],
        ),
        (
            ResourceKind::Olives,
            "Olives",
            ResourceClass::Luxury,
            yields(0, 1, 1, 0, 0, 0),
            ImprovementKind::Plantation,
            "",
            vec![Grassland],
        ),
        (
            ResourceKind::Salt,
            "Salt",
            ResourceClass::Luxury,
            yields(1, 0, 1, 0, 0, 0),
            ImprovementKind::Mine,
            "",
            vec![Plains, Desert, Tundra],
        ),
        (
            ResourceKind::Tobacco,
            "Tobacco",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 0, 1),
            ImprovementKind::Plantation,
            "",
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Truffles,
            "Truffles",
            ResourceClass::Luxury,
            yields(0, 0, 3, 0, 0, 0),
            ImprovementKind::Camp,
            "",
            vec![Grassland, Plains, Tundra],
        ),
        (
            ResourceKind::Turtles,
            "Turtles",
            ResourceClass::Luxury,
            yields(0, 0, 0, 1, 0, 0),
            ImprovementKind::FishingBoats,
            "",
            vec![Coast],
        ),
        (
            ResourceKind::Wine,
            "Wine",
            ResourceClass::Luxury,
            yields(1, 0, 1, 0, 0, 0),
            ImprovementKind::Plantation,
            "",
            vec![Grassland, Plains],
        ),
    ] {
        r.resources.insert(
            id,
            ResourceDef {
                acquisition: ResourceAcquisition::Map,
                amenity_cities: 4,
                amenity_order: None,
                name: name.into(),
                class,
                yields: output,
                valid_terrains: terrains,
                improvement: Some(improvement),
                reveal_technology: key(reveal),
                placement: Vec::new(),
                harvest: match id {
                    ResourceKind::Wheat | ResourceKind::Rice => {
                        Some(("pottery", HarvestYield::Food, 2000))
                    }
                    ResourceKind::Maize => Some(("pottery", HarvestYield::Gold, 4000)),
                    ResourceKind::Cattle | ResourceKind::Sheep => {
                        Some(("animal_husbandry", HarvestYield::Food, 2000))
                    }
                    ResourceKind::Deer => {
                        Some(("animal_husbandry", HarvestYield::Production, 2000))
                    }
                    ResourceKind::Fish => Some(("celestial_navigation", HarvestYield::Food, 2000)),
                    ResourceKind::Crabs => Some(("celestial_navigation", HarvestYield::Gold, 4000)),
                    ResourceKind::Stone => Some(("masonry", HarvestYield::Production, 2000)),
                    ResourceKind::Copper => Some(("mining", HarvestYield::Gold, 4000)),
                    ResourceKind::Bananas => Some(("irrigation", HarvestYield::Food, 2000)),
                    _ => None,
                }
                .map(|(technology, yield_kind, base_yield)| ResourceHarvest {
                    technology: technology.into(),
                    yield_kind,
                    base_yield,
                }),
            },
        );
    }
    // Public Civilopedia placement categories, represented as explicit alternatives.
    // Distribution weights remain independently authored simulator approximations.
    use crate::model::Feature::{Marsh, Rainforest, Reef, Woods};
    for (id, branches) in [
        (
            ResourceKind::Maize,
            vec![(vec![Grassland, Plains], vec![None], Some(false))],
        ),
        (
            ResourceKind::Honey,
            vec![(vec![Grassland, Plains], vec![None], Some(false))],
        ),
        (
            ResourceKind::Amber,
            vec![
                (
                    vec![Grassland, Plains, Tundra],
                    vec![Some(Woods), Some(Rainforest)],
                    None,
                ),
                (vec![Coast], vec![None], Some(false)),
            ],
        ),
        (
            ResourceKind::Citrus,
            vec![(
                vec![Grassland, Plains],
                vec![None, Some(Woods), Some(Rainforest)],
                Some(false),
            )],
        ),
        (
            ResourceKind::Cocoa,
            vec![(vec![Grassland, Plains], vec![Some(Rainforest)], None)],
        ),
        (
            ResourceKind::Dyes,
            vec![(
                vec![Grassland, Plains, Tundra],
                vec![Some(Woods), Some(Rainforest)],
                None,
            )],
        ),
        (
            ResourceKind::Jade,
            vec![(vec![Grassland, Plains, Tundra], vec![None], Some(false))],
        ),
        (
            ResourceKind::Mercury,
            vec![(vec![Plains], vec![None], Some(false))],
        ),
        (
            ResourceKind::Olives,
            vec![(vec![Grassland], vec![None], Some(false))],
        ),
        (
            ResourceKind::Salt,
            vec![(vec![Plains, Desert, Tundra], vec![None], Some(false))],
        ),
        (
            ResourceKind::Tobacco,
            vec![(
                vec![Grassland, Plains],
                vec![None, Some(Woods), Some(Rainforest)],
                Some(false),
            )],
        ),
        (
            ResourceKind::Truffles,
            vec![(
                vec![Grassland, Plains, Tundra],
                vec![Some(Woods), Some(Rainforest), Some(Marsh)],
                None,
            )],
        ),
        (
            ResourceKind::Turtles,
            vec![(vec![Coast], vec![Some(Reef)], Some(false))],
        ),
        (
            ResourceKind::Wine,
            vec![(
                vec![Grassland, Plains],
                vec![None, Some(Woods)],
                Some(false),
            )],
        ),
    ] {
        r.resources.get_mut(id).unwrap().placement = branches
            .into_iter()
            .map(|(terrains, features, hills)| ResourcePlacement {
                terrains,
                features,
                hills,
            })
            .collect();
    }
}

fn add_governments(r: &mut Ruleset) {
    use crate::model::GovernmentKind;
    for (id, name, civic, military, economic, diplomatic, wildcard, effect) in [
        (GovernmentKind::Chiefdom, "Chiefdom", "", 1, 1, 0, 0, None),
        (
            GovernmentKind::Autocracy,
            "Autocracy",
            "political_philosophy",
            1,
            1,
            1,
            1,
            None,
        ),
        (
            GovernmentKind::Oligarchy,
            "Oligarchy",
            "political_philosophy",
            2,
            1,
            0,
            1,
            None,
        ),
        (
            GovernmentKind::ClassicalRepublic,
            "Classical Republic",
            "political_philosophy",
            0,
            2,
            1,
            1,
            None,
        ),
        (
            GovernmentKind::Monarchy,
            "Monarchy",
            "divine_right",
            2,
            1,
            1,
            2,
            None,
        ),
        (
            GovernmentKind::MerchantRepublic,
            "Merchant Republic",
            "exploration",
            1,
            2,
            2,
            1,
            None,
        ),
        (
            GovernmentKind::Theocracy,
            "Theocracy",
            "reformed_church",
            2,
            2,
            1,
            1,
            Some(Effect::ReligiousStrength(5)),
        ),
        (
            GovernmentKind::Democracy,
            "Democracy",
            "democracy",
            1,
            3,
            2,
            2,
            None,
        ),
        (
            GovernmentKind::Fascism,
            "Fascism",
            "fascism",
            4,
            1,
            1,
            2,
            Some(Effect::CombatStrength(5)),
        ),
        (
            GovernmentKind::Communism,
            "Communism",
            "communism",
            3,
            3,
            1,
            1,
            None,
        ),
        (
            GovernmentKind::DigitalDemocracy,
            "Digital Democracy",
            "digital_democracy",
            1,
            1,
            3,
            5,
            Some(Effect::Amenities(2)),
        ),
        (
            GovernmentKind::SyntheticTechnocracy,
            "Synthetic Technocracy",
            "synthetic_technocracy",
            1,
            3,
            1,
            5,
            None,
        ),
        (
            GovernmentKind::CorporateLibertarianism,
            "Corporate Libertarianism",
            "corporate_libertarianism",
            3,
            1,
            1,
            5,
            Some(Effect::YieldPercent(Yields {
                science: -10,
                ..Yields::ZERO
            })),
        ),
    ] {
        let target = match effect {
            Some(Effect::CombatStrength(_) | Effect::ReligiousStrength(_)) => Target::Unit,
            Some(Effect::TradeCapacity(_)) => Target::Player,
            Some(Effect::YieldPercent(_)) if id == GovernmentKind::CorporateLibertarianism => {
                Target::Player
            }
            _ => Target::City,
        };
        r.governments.insert(
            id,
            GovernmentDef {
                tier: match id {
                    GovernmentKind::Chiefdom => 0,
                    GovernmentKind::Autocracy
                    | GovernmentKind::Oligarchy
                    | GovernmentKind::ClassicalRepublic => 1,
                    GovernmentKind::Monarchy
                    | GovernmentKind::MerchantRepublic
                    | GovernmentKind::Theocracy => 2,
                    GovernmentKind::Democracy
                    | GovernmentKind::Fascism
                    | GovernmentKind::Communism => 3,
                    _ => 4,
                },
                name: name.into(),
                military_slots: military,
                economic_slots: economic,
                diplomatic_slots: diplomatic,
                wildcard_slots: wildcard,
                requirements: requirements("", civic),
                modifiers: {
                    let mut modifiers: Vec<_> = effect
                        .into_iter()
                        .map(|effect| modifier(target, effect))
                        .collect();
                    if id == GovernmentKind::Communism {
                        modifiers.push(modifier(
                            Target::Player,
                            Effect::YieldPercent(Yields {
                                science: 10,
                                ..Yields::ZERO
                            }),
                        ));
                    }
                    modifiers
                },
                abilities: match id {
                    GovernmentKind::Autocracy => GovernmentAbilities {
                        government_building_yields: yields(1, 1, 1, 1, 1, 1),
                        wonder_production_percent: 10,
                        favor_per_turn: 1,
                        ..Default::default()
                    },
                    GovernmentKind::Oligarchy => GovernmentAbilities {
                        unit_combat: Some(GovernmentUnitCombat {
                            strength: 4,
                            classes: vec![
                                UnitClass::Melee,
                                UnitClass::AntiCavalry,
                                UnitClass::NavalMelee,
                            ],
                            excluded_units: vec![],
                        }),
                        experience_percent: 20,
                        favor_per_turn: 1,
                        ..Default::default()
                    },
                    GovernmentKind::ClassicalRepublic => GovernmentAbilities {
                        district_housing: 1,
                        district_amenities: 1,
                        great_people_percent: 15,
                        favor_per_turn: 1,
                        ..Default::default()
                    },
                    GovernmentKind::Monarchy => GovernmentAbilities {
                        wall_housing: 1,
                        renaissance_walls_favor: 2,
                        influence_percent: 50,
                        favor_per_turn: 2,
                        ..Default::default()
                    },
                    GovernmentKind::MerchantRepublic => GovernmentAbilities {
                        established_governor_gold_percent: 10,
                        district_production_percent: 15,
                        favor_per_turn: 2,
                        ..Default::default()
                    },
                    GovernmentKind::Theocracy => GovernmentAbilities {
                        governor_citizen_yields: Yields {
                            faith: 50,
                            ..Yields::ZERO
                        },
                        faith_purchase_discount: 15,
                        favor_per_turn: 2,
                        ..Default::default()
                    },
                    GovernmentKind::Democracy => GovernmentAbilities {
                        friendly_trade_yields: yields(4, 4, 0, 0, 0, 0),
                        alliance_points: 25,
                        gold_purchase_discount: 15,
                        favor_per_turn: 3,
                        ..Default::default()
                    },
                    GovernmentKind::Fascism => GovernmentAbilities {
                        war_weariness_percent: -15,
                        unit_production_percent: 50,
                        favor_per_turn: 3,
                        ..Default::default()
                    },
                    GovernmentKind::Communism => GovernmentAbilities {
                        governor_citizen_yields: Yields {
                            production: 60,
                            ..Yields::ZERO
                        },
                        favor_per_turn: 3,
                        ..Default::default()
                    },
                    GovernmentKind::SyntheticTechnocracy => GovernmentAbilities {
                        favor_per_turn: 4,
                        power_per_city: 3,
                        project_production_percent: 30,
                        tourism_percent: -10,
                        ..Default::default()
                    },
                    GovernmentKind::DigitalDemocracy => GovernmentAbilities {
                        favor_per_turn: 4,
                        culture_per_specialty_district: 200,
                        unit_combat: Some(GovernmentUnitCombat {
                            strength: -3,
                            classes: vec![
                                UnitClass::Melee,
                                UnitClass::Ranged,
                                UnitClass::AntiCavalry,
                                UnitClass::LightCavalry,
                                UnitClass::HeavyCavalry,
                                UnitClass::Siege,
                                UnitClass::Recon,
                                UnitClass::NavalMelee,
                                UnitClass::NavalRanged,
                                UnitClass::NavalRaider,
                                UnitClass::AirFighter,
                                UnitClass::AirBomber,
                            ],
                            excluded_units: vec!["warrior_monk".into()],
                        }),
                        ..Default::default()
                    },
                    GovernmentKind::CorporateLibertarianism => GovernmentAbilities {
                        favor_per_turn: 4,
                        production_districts: vec![
                            DistrictKind::CommercialHub,
                            DistrictKind::Encampment,
                        ],
                        production_percent_per_district: 10,
                        strategic_accumulation_per_improved_deposit: 1,
                        ..Default::default()
                    },
                    _ => GovernmentAbilities::default(),
                },
            },
        );
    }
}

fn add_projects_beliefs(r: &mut Ruleset) {
    use crate::culture::Class;
    use DistrictProjectYield::{Culture, Faith, Gold, Science};
    for (id, name, district, tech, civic, conversion, classes, points) in [
        (
            ProjectKind::CampusResearchGrants,
            "Campus Research Grants",
            DistrictKind::Campus,
            "writing",
            "",
            Some((Science, 15)),
            &[Class::Scientist][..],
            10,
        ),
        (
            ProjectKind::HolySitePrayers,
            "Holy Site Prayers",
            DistrictKind::HolySite,
            "astrology",
            "",
            Some((Faith, 15)),
            &[Class::Prophet],
            10,
        ),
        (
            ProjectKind::TheaterSquareFestival,
            "Theater Square Festival",
            DistrictKind::TheaterSquare,
            "",
            "drama_and_poetry",
            Some((Culture, 15)),
            &[Class::Writer, Class::Artist, Class::Musician],
            5,
        ),
        (
            ProjectKind::CommercialHubInvestment,
            "Commercial Hub Investment",
            DistrictKind::CommercialHub,
            "currency",
            "",
            Some((Gold, 30)),
            &[Class::Merchant],
            10,
        ),
        (
            ProjectKind::IndustrialZoneLogistics,
            "Industrial Zone Logistics",
            DistrictKind::IndustrialZone,
            "apprenticeship",
            "",
            None,
            &[Class::Engineer],
            10,
        ),
        (
            ProjectKind::EncampmentTraining,
            "Encampment Training",
            DistrictKind::Encampment,
            "bronze_working",
            "",
            Some((Gold, 15)),
            &[Class::General],
            10,
        ),
        (
            ProjectKind::HarborShipping,
            "Harbor Shipping",
            DistrictKind::Harbor,
            "celestial_navigation",
            "",
            Some((Gold, 15)),
            &[Class::Admiral],
            10,
        ),
    ] {
        r.projects.insert(
            id,
            ProjectDef {
                name: name.into(),
                cost: 2500,
                district: Some(district),
                requirements: requirements(tech, civic),
                district_economy: Some(DistrictProjectEconomy {
                    conversion: conversion.map(|(yield_kind, percent)| DistrictProjectConversion {
                        yield_kind,
                        percent,
                    }),
                    base_points: classes.iter().map(|&class| (class, points)).collect(),
                }),
                ..ProjectDef::default()
            },
        );
    }
    for (id, name, district) in [
        (
            ProjectKind::BreadAndCircuses,
            "Bread and Circuses",
            DistrictKind::EntertainmentComplex,
        ),
        (
            ProjectKind::BreadAndCircusesCoastal,
            "Bread and Circuses (Coastal)",
            DistrictKind::WaterPark,
        ),
    ] {
        r.projects.insert(
            id,
            ProjectDef {
                name: name.into(),
                cost: 2_500,
                district: Some(district),
                district_economy: Some(DistrictProjectEconomy {
                    conversion: None,
                    base_points: Default::default(),
                }),
                loyalty: Some(ProjectLoyalty {
                    half_pressure_per_citizen: 2,
                    completion: 20,
                }),
                ..ProjectDef::default()
            },
        );
    }
    for (id, name, cost, district, tech, civic) in [
        (
            ProjectKind::LaunchEarthSatellite,
            "Launch Earth Satellite",
            900,
            Some(DistrictKind::Spaceport),
            "rocketry",
            "",
        ),
        (
            ProjectKind::LaunchMoonLanding,
            "Launch Moon Landing",
            1500,
            Some(DistrictKind::Spaceport),
            "satellites",
            "",
        ),
        (
            ProjectKind::LaunchMarsColony,
            "Launch Mars Colony",
            1800,
            Some(DistrictKind::Spaceport),
            "nanotechnology",
            "",
        ),
        (
            ProjectKind::LaunchExoplanetExpedition,
            "Launch Exoplanet Expedition",
            2100,
            Some(DistrictKind::Spaceport),
            "smart_materials",
            "",
        ),
        (
            ProjectKind::TerrestrialLaserStation,
            "Terrestrial Laser Station",
            600,
            Some(DistrictKind::Spaceport),
            "offworld_mission",
            "",
        ),
        (
            ProjectKind::LagrangeLaserStation,
            "Lagrange Laser Station",
            600,
            Some(DistrictKind::Spaceport),
            "offworld_mission",
            "",
        ),
        (
            ProjectKind::ManhattanProject,
            "Manhattan Project",
            1000,
            None,
            "nuclear_fission",
            "",
        ),
    ] {
        r.projects.insert(
            id,
            ProjectDef {
                name: name.into(),
                cost: cost * 100,
                district,
                requirements: requirements(tech, civic),
                start_resource: (id == ProjectKind::LagrangeLaserStation).then(|| {
                    crate::unit_economy::ResourcePayment {
                        resource: ResourceKind::Aluminum,
                        amount: 30,
                    }
                }),
                ..ProjectDef::default()
            },
        );
    }
    r.projects.insert(
        ProjectKind::RepairOuterDefenses,
        ProjectDef {
            recovery: Some(crate::fortifications::RecoveryProcess::OuterDefenses),
            name: "Repair Outer Defenses".into(),
            district: Some(DistrictKind::CityCenter),
            ..ProjectDef::default()
        },
    );
    use crate::religion::BeliefId;
    for (id, name, target, effect) in [
        (
            BeliefId::DivineSpark,
            "Divine Spark",
            Target::City,
            Effect::FlatYields(yields(0, 0, 0, 1, 1, 1)),
        ),
        (
            BeliefId::ReligiousSettlements,
            "Religious Settlements",
            Target::City,
            Effect::FlatYields(yields(1, 0, 0, 0, 0, 0)),
        ),
        (
            BeliefId::GodOfTheForge,
            "God of the Forge",
            Target::City,
            Effect::ProductionPercent(15),
        ),
        (
            BeliefId::FertilityRites,
            "Fertility Rites",
            Target::City,
            Effect::FlatYields(yields(1, 0, 0, 0, 0, 0)),
        ),
        (
            BeliefId::GodOfTheSea,
            "God of the Sea",
            Target::City,
            Effect::FlatYields(yields(0, 1, 0, 0, 0, 0)),
        ),
        (
            BeliefId::DesertFolklore,
            "Desert Folklore",
            Target::City,
            Effect::FlatYields(yields(0, 0, 0, 0, 0, 2)),
        ),
        (
            BeliefId::WorkEthic,
            "Work Ethic",
            Target::City,
            Effect::ProductionPercent(10),
        ),
        (
            BeliefId::ChoralMusic,
            "Choral Music",
            Target::City,
            Effect::FlatYields(yields(0, 0, 0, 0, 2, 0)),
        ),
        (
            BeliefId::JesuitEducation,
            "Jesuit Education",
            Target::City,
            Effect::FlatYields(yields(0, 0, 0, 2, 0, 0)),
        ),
        (
            BeliefId::ReligiousCommunity,
            "Religious Community",
            Target::City,
            Effect::Housing(2),
        ),
        (
            BeliefId::Tithe,
            "Tithe",
            Target::City,
            Effect::FlatYields(yields(0, 0, 3, 0, 0, 0)),
        ),
        (
            BeliefId::WorldChurch,
            "World Church",
            Target::City,
            Effect::FlatYields(yields(0, 0, 0, 0, 2, 0)),
        ),
        (
            BeliefId::CrossCulturalDialogue,
            "Cross-Cultural Dialogue",
            Target::City,
            Effect::FlatYields(yields(0, 0, 0, 2, 0, 0)),
        ),
        (
            BeliefId::HolyOrder,
            "Holy Order",
            Target::City,
            Effect::FlatYields(yields(0, 0, 0, 0, 0, 2)),
        ),
        (
            BeliefId::Crusade,
            "Crusade",
            Target::Unit,
            Effect::ReligiousStrength(10),
        ),
        (
            BeliefId::DefenderOfTheFaith,
            "Defender of the Faith",
            Target::Unit,
            Effect::ReligiousStrength(5),
        ),
        (
            BeliefId::MissionaryZeal,
            "Missionary Zeal",
            Target::Unit,
            Effect::Movement(1),
        ),
    ] {
        let condition = if id == BeliefId::DesertFolklore {
            Condition::Terrain(Terrain::Desert)
        } else {
            Condition::Always
        };
        r.beliefs.insert(
            id,
            BeliefDef {
                name: name.into(),
                modifiers: vec![Modifier {
                    target,
                    condition,
                    effect,
                }],
                ..Default::default()
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn broad_catalog_has_closed_references_and_connected_research() {
        let r = stock_ruleset();
        assert!(
            r.technologies.len() >= 30
                && r.civics.len() >= 25
                && r.units.len() >= 25
                && r.buildings.len() >= 20
        );
        for tree in [&r.technologies, &r.civics] {
            let mut reached = BTreeSet::new();
            loop {
                let before = reached.len();
                for (id, definition) in tree {
                    assert!(definition.cost > 0);
                    assert!(
                        definition
                            .prerequisites
                            .iter()
                            .all(|p| tree.contains_key(p)),
                        "unknown prerequisite of {id}"
                    );
                    if definition.prerequisites.iter().all(|p| reached.contains(p)) {
                        reached.insert(id.clone());
                    }
                }
                if reached.len() == before {
                    break;
                }
            }
            assert_eq!(
                reached.len(),
                tree.len(),
                "research cycle or unreachable research"
            );
        }
        fn check(req: &Requirements, r: &Ruleset) {
            if let Some(k) = &req.technology {
                assert!(r.technologies.contains_key(k), "technology {k}");
            }
            if let Some(k) = &req.civic {
                assert!(r.civics.contains_key(k), "civic {k}");
            }
            if let Some(k) = &req.resource {
                assert!(r.resources.contains_key(*k), "resource {k}");
            }
        }
        for d in r.units.values() {
            check(&d.requirements, &r);
            if let Some(k) = &d.upgrades_to {
                assert!(r.units.contains_key(k));
            }
        }
        for d in r.districts.values() {
            check(&d.requirements, &r);
        }
        for d in r.buildings.values() {
            check(&d.requirements, &r);
            assert!(
                r.districts.contains_key(d.district),
                "building {} district {}",
                d.name,
                d.district
            );
            if let Some(k) = &d.prerequisite_building {
                assert!(
                    r.buildings.contains_key(*k),
                    "building {} prerequisite {}",
                    d.name,
                    k
                );
            }
        }
        for d in r.improvements.values() {
            check(&d.requirements, &r);
            assert!(
                d.valid_resources
                    .iter()
                    .all(|k| r.resources.contains_key(*k))
            );
        }
        for d in r.resources.values() {
            match d.acquisition {
                crate::rules::ResourceAcquisition::Map => {
                    assert!(
                        d.improvement
                            .is_some_and(|kind| r.improvements.contains_key(kind))
                    )
                }
                crate::rules::ResourceAcquisition::Granted => {
                    assert!(d.improvement.is_none());
                    assert!(d.valid_terrains.is_empty());
                }
            }
            if let Some(k) = &d.reveal_technology {
                assert!(r.technologies.contains_key(k));
            }
        }
        for d in r.governments.values() {
            check(&d.requirements, &r);
        }
        for d in r.policies.values() {
            check(&d.requirements, &r);
        }
        for d in r.wonders.values() {
            check(&d.requirements, &r);
        }
        for d in r.projects.values() {
            check(&d.requirements, &r);
            if let Some(k) = &d.district {
                assert!(r.districts.contains_key(*k));
            }
        }
    }
}
