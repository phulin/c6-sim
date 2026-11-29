//! A broad, approximate, independently authored Civilization VI-inspired catalog.
//!
//! This is a playable representative ruleset, not an official game database or a
//! claim of native parity. See `docs/rules.md` for the catalog and scope.
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::research::membership::{CivicId, TechnologyId};
use crate::{
    model::{BuildingKind, Terrain},
    modifier::{Condition, Effect, Modifier, Target},
    rules::*,
    yields::Yields,
};

fn requirements(technology: Option<TechnologyId>, civic: Option<CivicId>) -> Requirements {
    Requirements {
        technology,
        civic,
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
/// Construct the stock approximate ruleset with stable content IDs.
///
/// Values use the engine's hundredths convention for yields/costs; unit movement,
/// strength, population, housing, amenities and charges are whole numbers.
/// Callers may freely edit the returned owned definitions before creating a game.
pub fn stock_ruleset() -> Ruleset {
    let mut rules = Ruleset {
        name: "Broad Civ VI-inspired approximate rules".into(),
        ..Ruleset::default()
    };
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
            None,
            None,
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
            Some(TechnologyId::Writing),
            None,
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
            Some(TechnologyId::Astrology),
            None,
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
            Some(TechnologyId::BronzeWorking),
            None,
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
            Some(TechnologyId::Currency),
            None,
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
            Some(TechnologyId::CelestialNavigation),
            None,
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
            None,
            Some(CivicId::DramaAndPoetry),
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
            None,
            Some(CivicId::DefensiveTactics),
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
            Some(TechnologyId::Apprenticeship),
            None,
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
            Some(TechnologyId::Engineering),
            None,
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
            None,
            Some(CivicId::Urbanization),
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
            Some(TechnologyId::Flight),
            None,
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
            Some(TechnologyId::Rocketry),
            None,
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
            None,
            Some(CivicId::StateWorkforce),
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
            None,
            None,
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
            Some(TechnologyId::Pottery),
            None,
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
            Some(TechnologyId::Wheel),
            None,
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
            Some(TechnologyId::Masonry),
            None,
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
            Some(TechnologyId::Castles),
            None,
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
            Some(TechnologyId::MetalCasting),
            None,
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
            Some(TechnologyId::Sanitation),
            None,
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
            Some(TechnologyId::Writing),
            None,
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
            Some(TechnologyId::Education),
            None,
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
            Some(TechnologyId::Chemistry),
            None,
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
            Some(TechnologyId::Astrology),
            None,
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
            None,
            Some(CivicId::Theology),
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
            None,
            Some(CivicId::ReformedChurch),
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
            Some(TechnologyId::BronzeWorking),
            None,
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
            Some(TechnologyId::HorsebackRiding),
            None,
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
            Some(TechnologyId::MilitaryEngineering),
            None,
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
            Some(TechnologyId::MilitaryScience),
            None,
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
            Some(TechnologyId::Currency),
            None,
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
            Some(TechnologyId::Banking),
            None,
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
            Some(TechnologyId::Electricity),
            None,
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
            Some(TechnologyId::CelestialNavigation),
            None,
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
            Some(TechnologyId::MassProduction),
            None,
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
            Some(TechnologyId::Electricity),
            None,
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
            None,
            Some(CivicId::DramaAndPoetry),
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
            None,
            Some(CivicId::Humanism),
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
            None,
            Some(CivicId::NaturalHistory),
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
            Some(TechnologyId::Radio),
            None,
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
            None,
            Some(CivicId::DefensiveTactics),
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
            None,
            Some(CivicId::NaturalHistory),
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
            None,
            Some(CivicId::ProfessionalSports),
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
            Some(TechnologyId::Apprenticeship),
            None,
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
            Some(TechnologyId::Industrialization),
            None,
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
            Some(TechnologyId::Industrialization),
            None,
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
            Some(TechnologyId::NuclearFission),
            None,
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
            Some(TechnologyId::Flight),
            None,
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
            Some(TechnologyId::AdvancedFlight),
            None,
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
            None,
            Some(CivicId::PoliticalPhilosophy),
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
            None,
            Some(CivicId::Democracy),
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
                district_adjacency_modifiers: Vec::new(),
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
            None,
            None,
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
            Some(TechnologyId::Mining),
            None,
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
            Some(TechnologyId::Masonry),
            None,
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
            Some(TechnologyId::AnimalHusbandry),
            None,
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
            Some(TechnologyId::AnimalHusbandry),
            None,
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
            Some(TechnologyId::Irrigation),
            None,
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
            Some(TechnologyId::Sailing),
            None,
        ),
        (
            ImprovementKind::LumberMill,
            "Lumber Mill",
            yields(0, 2, 0, 0, 0, 0),
            0,
            false,
            land.clone(),
            vec![],
            Some(TechnologyId::Construction),
            None,
        ),
        (
            ImprovementKind::OilWell,
            "Oil Well",
            yields(0, 2, 0, 0, 0, 0),
            0,
            false,
            land.clone(),
            vec![ResourceKind::Oil],
            Some(TechnologyId::Combustion),
            None,
        ),
        (
            ImprovementKind::OffshoreOilRig,
            "Offshore Oil Rig",
            yields(0, 2, 0, 0, 0, 0),
            0,
            false,
            vec![Coast, Ocean],
            vec![ResourceKind::Oil],
            Some(TechnologyId::Combustion),
            None,
        ),
        (
            ImprovementKind::Fort,
            "Fort",
            Yields::ZERO,
            0,
            false,
            land.clone(),
            vec![],
            Some(TechnologyId::MilitaryEngineering),
            None,
        ),
        (
            ImprovementKind::SeasideResort,
            "Seaside Resort",
            yields(0, 0, 4, 0, 2, 0),
            0,
            false,
            vec![Grassland, Plains, Desert],
            vec![],
            Some(TechnologyId::Radio),
            None,
        ),
        (
            ImprovementKind::SolarFarm,
            "Solar Farm",
            yields(0, 2, 1, 0, 0, 0),
            0,
            false,
            vec![Grassland, Plains, Desert],
            vec![],
            Some(TechnologyId::SmartMaterials),
            None,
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
            None,
            vec![Plains, Desert],
        ),
        (
            ResourceKind::Rice,
            "Rice",
            ResourceClass::Bonus,
            yields(1, 0, 0, 0, 0, 0),
            ImprovementKind::Farm,
            None,
            vec![Grassland],
        ),
        (
            ResourceKind::Cattle,
            "Cattle",
            ResourceClass::Bonus,
            yields(1, 0, 0, 0, 0, 0),
            ImprovementKind::Pasture,
            None,
            vec![Grassland],
        ),
        (
            ResourceKind::Sheep,
            "Sheep",
            ResourceClass::Bonus,
            yields(1, 0, 0, 0, 0, 0),
            ImprovementKind::Pasture,
            None,
            vec![Grassland, Plains, Tundra],
        ),
        (
            ResourceKind::Deer,
            "Deer",
            ResourceClass::Bonus,
            yields(0, 1, 0, 0, 0, 0),
            ImprovementKind::Camp,
            None,
            vec![Grassland, Plains, Tundra],
        ),
        (
            ResourceKind::Fish,
            "Fish",
            ResourceClass::Bonus,
            yields(1, 0, 0, 0, 0, 0),
            ImprovementKind::FishingBoats,
            None,
            vec![Coast, Ocean],
        ),
        (
            ResourceKind::Crabs,
            "Crabs",
            ResourceClass::Bonus,
            yields(0, 0, 2, 0, 0, 0),
            ImprovementKind::FishingBoats,
            None,
            vec![Coast],
        ),
        (
            ResourceKind::Stone,
            "Stone",
            ResourceClass::Bonus,
            yields(0, 1, 0, 0, 0, 0),
            ImprovementKind::Quarry,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Copper,
            "Copper",
            ResourceClass::Bonus,
            yields(0, 0, 2, 0, 0, 0),
            ImprovementKind::Mine,
            None,
            vec![Grassland, Plains, Desert, Tundra],
        ),
        (
            ResourceKind::Bananas,
            "Bananas",
            ResourceClass::Bonus,
            yields(1, 0, 0, 0, 0, 0),
            ImprovementKind::Plantation,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Horses,
            "Horses",
            ResourceClass::Strategic,
            yields(1, 1, 0, 0, 0, 0),
            ImprovementKind::Pasture,
            Some(TechnologyId::AnimalHusbandry),
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Iron,
            "Iron",
            ResourceClass::Strategic,
            yields(0, 0, 0, 1, 0, 0),
            ImprovementKind::Mine,
            Some(TechnologyId::BronzeWorking),
            land.clone(),
        ),
        (
            ResourceKind::Niter,
            "Niter",
            ResourceClass::Strategic,
            yields(1, 1, 0, 0, 0, 0),
            ImprovementKind::Mine,
            Some(TechnologyId::MilitaryEngineering),
            land.clone(),
        ),
        (
            ResourceKind::Coal,
            "Coal",
            ResourceClass::Strategic,
            yields(0, 2, 0, 0, 0, 0),
            ImprovementKind::Mine,
            Some(TechnologyId::Industrialization),
            land.clone(),
        ),
        (
            ResourceKind::Oil,
            "Oil",
            ResourceClass::Strategic,
            yields(0, 3, 0, 0, 0, 0),
            ImprovementKind::OilWell,
            Some(TechnologyId::Refining),
            vec![Desert, Tundra, Snow, Coast, Ocean],
        ),
        (
            ResourceKind::Aluminum,
            "Aluminum",
            ResourceClass::Strategic,
            yields(0, 0, 0, 1, 0, 0),
            ImprovementKind::Mine,
            Some(TechnologyId::Radio),
            land.clone(),
        ),
        (
            ResourceKind::Uranium,
            "Uranium",
            ResourceClass::Strategic,
            yields(0, 2, 0, 0, 0, 0),
            ImprovementKind::Mine,
            Some(TechnologyId::CombinedArms),
            land.clone(),
        ),
        (
            ResourceKind::Silver,
            "Silver",
            ResourceClass::Luxury,
            yields(0, 0, 3, 0, 0, 0),
            ImprovementKind::Mine,
            None,
            land.clone(),
        ),
        (
            ResourceKind::Diamonds,
            "Diamonds",
            ResourceClass::Luxury,
            yields(0, 0, 3, 0, 0, 0),
            ImprovementKind::Mine,
            None,
            land.clone(),
        ),
        (
            ResourceKind::Marble,
            "Marble",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 1, 0),
            ImprovementKind::Quarry,
            None,
            land.clone(),
        ),
        (
            ResourceKind::Gypsum,
            "Gypsum",
            ResourceClass::Luxury,
            yields(0, 1, 1, 0, 0, 0),
            ImprovementKind::Quarry,
            None,
            land.clone(),
        ),
        (
            ResourceKind::Silk,
            "Silk",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 1, 0),
            ImprovementKind::Plantation,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Spices,
            "Spices",
            ResourceClass::Luxury,
            yields(2, 0, 0, 0, 0, 0),
            ImprovementKind::Plantation,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Incense,
            "Incense",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 0, 1),
            ImprovementKind::Plantation,
            None,
            vec![Plains, Desert],
        ),
        (
            ResourceKind::Cotton,
            "Cotton",
            ResourceClass::Luxury,
            yields(0, 0, 3, 0, 0, 0),
            ImprovementKind::Plantation,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Sugar,
            "Sugar",
            ResourceClass::Luxury,
            yields(2, 0, 0, 0, 0, 0),
            ImprovementKind::Plantation,
            None,
            vec![Grassland],
        ),
        (
            ResourceKind::Coffee,
            "Coffee",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 1, 0),
            ImprovementKind::Plantation,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Tea,
            "Tea",
            ResourceClass::Luxury,
            yields(0, 0, 0, 1, 0, 0),
            ImprovementKind::Plantation,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Furs,
            "Furs",
            ResourceClass::Luxury,
            yields(0, 0, 1, 0, 0, 0),
            ImprovementKind::Camp,
            None,
            vec![Tundra, Snow],
        ),
        (
            ResourceKind::Ivory,
            "Ivory",
            ResourceClass::Luxury,
            yields(0, 1, 1, 0, 0, 0),
            ImprovementKind::Camp,
            None,
            vec![Plains, Desert],
        ),
        (
            ResourceKind::Pearls,
            "Pearls",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 0, 1),
            ImprovementKind::FishingBoats,
            None,
            vec![Coast],
        ),
        (
            ResourceKind::Whales,
            "Whales",
            ResourceClass::Luxury,
            yields(0, 1, 1, 0, 0, 0),
            ImprovementKind::FishingBoats,
            None,
            vec![Coast, Ocean],
        ),
        (
            ResourceKind::Maize,
            "Maize",
            ResourceClass::Bonus,
            yields(0, 0, 2, 0, 0, 0),
            ImprovementKind::Farm,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Honey,
            "Honey",
            ResourceClass::Luxury,
            yields(2, 0, 0, 0, 0, 0),
            ImprovementKind::Camp,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Amber,
            "Amber",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 1, 0),
            ImprovementKind::Mine,
            None,
            vec![Grassland, Plains, Tundra, Coast],
        ),
        (
            ResourceKind::Citrus,
            "Citrus",
            ResourceClass::Luxury,
            yields(2, 0, 0, 0, 0, 0),
            ImprovementKind::Plantation,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Cocoa,
            "Cocoa",
            ResourceClass::Luxury,
            yields(0, 0, 3, 0, 0, 0),
            ImprovementKind::Plantation,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Dyes,
            "Dyes",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 0, 1),
            ImprovementKind::Plantation,
            None,
            vec![Grassland, Plains, Tundra],
        ),
        (
            ResourceKind::Jade,
            "Jade",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 1, 0),
            ImprovementKind::Mine,
            None,
            vec![Grassland, Plains, Tundra],
        ),
        (
            ResourceKind::Mercury,
            "Mercury",
            ResourceClass::Luxury,
            yields(0, 0, 0, 1, 0, 0),
            ImprovementKind::Mine,
            None,
            vec![Plains],
        ),
        (
            ResourceKind::Olives,
            "Olives",
            ResourceClass::Luxury,
            yields(0, 1, 1, 0, 0, 0),
            ImprovementKind::Plantation,
            None,
            vec![Grassland],
        ),
        (
            ResourceKind::Salt,
            "Salt",
            ResourceClass::Luxury,
            yields(1, 0, 1, 0, 0, 0),
            ImprovementKind::Mine,
            None,
            vec![Plains, Desert, Tundra],
        ),
        (
            ResourceKind::Tobacco,
            "Tobacco",
            ResourceClass::Luxury,
            yields(0, 0, 0, 0, 0, 1),
            ImprovementKind::Plantation,
            None,
            vec![Grassland, Plains],
        ),
        (
            ResourceKind::Truffles,
            "Truffles",
            ResourceClass::Luxury,
            yields(0, 0, 3, 0, 0, 0),
            ImprovementKind::Camp,
            None,
            vec![Grassland, Plains, Tundra],
        ),
        (
            ResourceKind::Turtles,
            "Turtles",
            ResourceClass::Luxury,
            yields(0, 0, 0, 1, 0, 0),
            ImprovementKind::FishingBoats,
            None,
            vec![Coast],
        ),
        (
            ResourceKind::Wine,
            "Wine",
            ResourceClass::Luxury,
            yields(1, 0, 1, 0, 0, 0),
            ImprovementKind::Plantation,
            None,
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
                reveal_technology: reveal,
                placement: Vec::new(),
                harvest: match id {
                    ResourceKind::Wheat | ResourceKind::Rice => {
                        Some((TechnologyId::Pottery, HarvestYield::Food, 2000))
                    }
                    ResourceKind::Maize => Some((TechnologyId::Pottery, HarvestYield::Gold, 4000)),
                    ResourceKind::Cattle | ResourceKind::Sheep => {
                        Some((TechnologyId::AnimalHusbandry, HarvestYield::Food, 2000))
                    }
                    ResourceKind::Deer => Some((
                        TechnologyId::AnimalHusbandry,
                        HarvestYield::Production,
                        2000,
                    )),
                    ResourceKind::Fish => {
                        Some((TechnologyId::CelestialNavigation, HarvestYield::Food, 2000))
                    }
                    ResourceKind::Crabs => {
                        Some((TechnologyId::CelestialNavigation, HarvestYield::Gold, 4000))
                    }
                    ResourceKind::Stone => {
                        Some((TechnologyId::Masonry, HarvestYield::Production, 2000))
                    }
                    ResourceKind::Copper => Some((TechnologyId::Mining, HarvestYield::Gold, 4000)),
                    ResourceKind::Bananas => {
                        Some((TechnologyId::Irrigation, HarvestYield::Food, 2000))
                    }
                    _ => None,
                }
                .map(|(technology, yield_kind, base_yield)| ResourceHarvest {
                    technology,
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
        (GovernmentKind::Chiefdom, "Chiefdom", None, 1, 1, 0, 0, None),
        (
            GovernmentKind::Autocracy,
            "Autocracy",
            Some(CivicId::PoliticalPhilosophy),
            1,
            1,
            1,
            1,
            None,
        ),
        (
            GovernmentKind::Oligarchy,
            "Oligarchy",
            Some(CivicId::PoliticalPhilosophy),
            2,
            1,
            0,
            1,
            None,
        ),
        (
            GovernmentKind::ClassicalRepublic,
            "Classical Republic",
            Some(CivicId::PoliticalPhilosophy),
            0,
            2,
            1,
            1,
            None,
        ),
        (
            GovernmentKind::Monarchy,
            "Monarchy",
            Some(CivicId::DivineRight),
            2,
            1,
            1,
            2,
            None,
        ),
        (
            GovernmentKind::MerchantRepublic,
            "Merchant Republic",
            Some(CivicId::Exploration),
            1,
            2,
            2,
            1,
            None,
        ),
        (
            GovernmentKind::Theocracy,
            "Theocracy",
            Some(CivicId::ReformedChurch),
            2,
            2,
            1,
            1,
            Some(Effect::ReligiousStrength(5)),
        ),
        (
            GovernmentKind::Democracy,
            "Democracy",
            Some(CivicId::Democracy),
            1,
            3,
            2,
            2,
            None,
        ),
        (
            GovernmentKind::Fascism,
            "Fascism",
            Some(CivicId::Fascism),
            4,
            1,
            1,
            2,
            Some(Effect::CombatStrength(5)),
        ),
        (
            GovernmentKind::Communism,
            "Communism",
            Some(CivicId::Communism),
            3,
            3,
            1,
            1,
            None,
        ),
        (
            GovernmentKind::DigitalDemocracy,
            "Digital Democracy",
            Some(CivicId::DigitalDemocracy),
            1,
            1,
            3,
            5,
            Some(Effect::Amenities(2)),
        ),
        (
            GovernmentKind::SyntheticTechnocracy,
            "Synthetic Technocracy",
            Some(CivicId::SyntheticTechnocracy),
            1,
            3,
            1,
            5,
            None,
        ),
        (
            GovernmentKind::CorporateLibertarianism,
            "Corporate Libertarianism",
            Some(CivicId::CorporateLibertarianism),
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
                requirements: requirements(None, civic),
                district_adjacency_modifiers: Vec::new(),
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
                            excluded_units: vec![UnitKind::WarriorMonk.into()],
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
            Some(TechnologyId::Writing),
            None,
            Some((Science, 15)),
            &[Class::Scientist][..],
            10,
        ),
        (
            ProjectKind::HolySitePrayers,
            "Holy Site Prayers",
            DistrictKind::HolySite,
            Some(TechnologyId::Astrology),
            None,
            Some((Faith, 15)),
            &[Class::Prophet],
            10,
        ),
        (
            ProjectKind::TheaterSquareFestival,
            "Theater Square Festival",
            DistrictKind::TheaterSquare,
            None,
            Some(CivicId::DramaAndPoetry),
            Some((Culture, 15)),
            &[Class::Writer, Class::Artist, Class::Musician],
            5,
        ),
        (
            ProjectKind::CommercialHubInvestment,
            "Commercial Hub Investment",
            DistrictKind::CommercialHub,
            Some(TechnologyId::Currency),
            None,
            Some((Gold, 30)),
            &[Class::Merchant],
            10,
        ),
        (
            ProjectKind::IndustrialZoneLogistics,
            "Industrial Zone Logistics",
            DistrictKind::IndustrialZone,
            Some(TechnologyId::Apprenticeship),
            None,
            None,
            &[Class::Engineer],
            10,
        ),
        (
            ProjectKind::EncampmentTraining,
            "Encampment Training",
            DistrictKind::Encampment,
            Some(TechnologyId::BronzeWorking),
            None,
            Some((Gold, 15)),
            &[Class::General],
            10,
        ),
        (
            ProjectKind::HarborShipping,
            "Harbor Shipping",
            DistrictKind::Harbor,
            Some(TechnologyId::CelestialNavigation),
            None,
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
            Some(TechnologyId::Rocketry),
            None,
        ),
        (
            ProjectKind::LaunchMoonLanding,
            "Launch Moon Landing",
            1500,
            Some(DistrictKind::Spaceport),
            Some(TechnologyId::Satellites),
            None,
        ),
        (
            ProjectKind::LaunchMarsColony,
            "Launch Mars Colony",
            1800,
            Some(DistrictKind::Spaceport),
            Some(TechnologyId::Nanotechnology),
            None,
        ),
        (
            ProjectKind::LaunchExoplanetExpedition,
            "Launch Exoplanet Expedition",
            2100,
            Some(DistrictKind::Spaceport),
            Some(TechnologyId::SmartMaterials),
            None,
        ),
        (
            ProjectKind::TerrestrialLaserStation,
            "Terrestrial Laser Station",
            600,
            Some(DistrictKind::Spaceport),
            Some(TechnologyId::OffworldMission),
            None,
        ),
        (
            ProjectKind::LagrangeLaserStation,
            "Lagrange Laser Station",
            600,
            Some(DistrictKind::Spaceport),
            Some(TechnologyId::OffworldMission),
            None,
        ),
        (
            ProjectKind::ManhattanProject,
            "Manhattan Project",
            1000,
            None,
            Some(TechnologyId::NuclearFission),
            None,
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
                assert!(r.technologies.contains_key(&(*k).into()), "technology {k}");
            }
            if let Some(k) = &req.civic {
                assert!(r.civics.contains_key(&(*k).into()), "civic {k}");
            }
            if let Some(k) = &req.resource {
                assert!(r.resources.contains_key(*k), "resource {k}");
            }
        }
        for d in r.units.values() {
            check(&d.requirements, &r);
            if let Some(k) = &d.upgrades_to {
                assert!(r.units.contains_key(*k));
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
                assert!(r.technologies.contains_key(&(*k).into()));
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
