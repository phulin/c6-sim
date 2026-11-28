//! Standard Gathering Storm district costs, upkeep, unlocks and ordinary adjacency.
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::research::membership::{CivicId, TechnologyId};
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
const DISTRICTS: &[(DistrictKind, &str, i32, i32, Option<TechnologyId>, Option<CivicId>)] = &[
    // Key, name, Production cost, Gold maintenance, technology, civic.
    (DistrictKind::Campus, "Campus", 54, 1, Some(TechnologyId::Writing), None),
    (DistrictKind::HolySite, "Holy Site", 54, 1, Some(TechnologyId::Astrology), None),
    (DistrictKind::Encampment, "Encampment", 54, 1, Some(TechnologyId::BronzeWorking), None),
    (DistrictKind::Harbor, "Harbor", 54, 0, Some(TechnologyId::CelestialNavigation), None),
    (DistrictKind::CommercialHub, "Commercial Hub", 54, 0, Some(TechnologyId::Currency), None),
    (DistrictKind::EntertainmentComplex, "Entertainment Complex", 54, 1, None, Some(CivicId::GamesAndRecreation)),
    (DistrictKind::TheaterSquare, "Theater Square", 54, 1, None, Some(CivicId::DramaAndPoetry)),
    (DistrictKind::IndustrialZone, "Industrial Zone", 54, 1, Some(TechnologyId::Apprenticeship), None),
    (DistrictKind::Aqueduct, "Aqueduct", 36, 0, Some(TechnologyId::Engineering), None),
    (DistrictKind::Neighborhood, "Neighborhood", 54, 0, None, Some(CivicId::Urbanization)),
    (DistrictKind::Aerodrome, "Aerodrome", 54, 1, Some(TechnologyId::Flight), None),
    (DistrictKind::Spaceport, "Spaceport", 1800, 0, Some(TechnologyId::Rocketry), None),
    (DistrictKind::GovernmentPlaza, "Government Plaza", 30, 1, None, Some(CivicId::StateWorkforce)),
    (DistrictKind::WaterPark, "Water Park", 54, 1, None, Some(CivicId::NaturalHistory)),
    (DistrictKind::Dam, "Dam", 81, 0, Some(TechnologyId::Buttress), None),
    (DistrictKind::Canal, "Canal", 81, 0, Some(TechnologyId::SteamPower), None),
    (DistrictKind::DiplomaticQuarter, "Diplomatic Quarter", 30, 1, Some(TechnologyId::Mathematics), None),
    (DistrictKind::Preserve, "Preserve", 54, 0, None, Some(CivicId::Mysticism)),
];

/// Stock yields paid to the origin for each completed destination district.
pub(crate) fn trade_route_yields(district: DistrictKind, international: bool) -> Yields {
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
        DistrictKind::CityCenter => (food_and_production, gold),
        DistrictKind::HolySite | DistrictKind::Lavra => (
            food,
            Yields {
                faith: 100,
                ..Yields::ZERO
            },
        ),
        DistrictKind::Campus | DistrictKind::Seowon | DistrictKind::Observatory => (
            food,
            Yields {
                science: 100,
                ..Yields::ZERO
            },
        ),
        DistrictKind::Encampment
        | DistrictKind::Ikanda
        | DistrictKind::Thanh
        | DistrictKind::IndustrialZone
        | DistrictKind::Hansa
        | DistrictKind::Oppidum => (production, production),
        DistrictKind::Harbor
        | DistrictKind::RoyalNavyDockyard
        | DistrictKind::Cothon
        | DistrictKind::CommercialHub
        | DistrictKind::Suguba => (production, gold),
        DistrictKind::EntertainmentComplex
        | DistrictKind::StreetCarnival
        | DistrictKind::Hippodrome
        | DistrictKind::WaterPark
        | DistrictKind::Copacabana => (food, food),
        DistrictKind::TheaterSquare | DistrictKind::Acropolis => (
            food,
            Yields {
                culture: 100,
                ..Yields::ZERO
            },
        ),
        DistrictKind::GovernmentPlaza => (
            food_and_production,
            Yields {
                gold: 200,
                ..Yields::ZERO
            },
        ),
        DistrictKind::DiplomaticQuarter => (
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

pub(crate) fn adjacency_rules(district: DistrictKind) -> Vec<DistrictAdjacencyRule> {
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
    let family = DistrictFamily;
    let improvement = Improvement;
    let pamukkale = NaturalWonderKind(Pamukkale);
    let mut rules = match district {
        DistrictKind::Campus => vec![
            each(Mountain, 100),
            pair(Feature(Rainforest)),
            each(Feature(Reef), 200),
            each(Feature(Geothermal), 200),
            each(NaturalWonderKind(GreatBarrierReef), 200),
            each(pamukkale, 200),
        ],
        DistrictKind::HolySite => vec![
            each(Mountain, 100),
            pair(Feature(Woods)),
            each(NaturalWonder, 200),
            each(pamukkale, 100),
        ],
        DistrictKind::CommercialHub => vec![
            each(River, 200),
            each(family(DistrictKind::Harbor), 200),
            each(pamukkale, 200),
        ],
        DistrictKind::Harbor => vec![
            each(family(DistrictKind::CityCenter), 200),
            each(CoastalResource, 100),
        ],
        DistrictKind::IndustrialZone => vec![
            each(family(DistrictKind::Aqueduct), 200),
            each(family(DistrictKind::Dam), 200),
            each(family(DistrictKind::Canal), 200),
            each(StrategicResource, 100),
            each(improvement(ImprovementKind::Quarry), 100),
            pair(improvement(ImprovementKind::Mine)),
            pair(improvement(ImprovementKind::LumberMill)),
        ],
        DistrictKind::TheaterSquare => vec![
            each(WorldWonder, 200),
            each(family(DistrictKind::EntertainmentComplex), 200),
            each(family(DistrictKind::WaterPark), 200),
            each(pamukkale, 200),
        ],
        _ => return Vec::new(),
    };
    rules.push(pair(District));
    rules
}

pub(super) fn install(rules: &mut Ruleset) {
    for &(id, name, cost, maintenance, technology, civic) in DISTRICTS {
        let definition = rules.districts.get_or_insert_with(id, || DistrictDef {
            naval_passage: id == DistrictKind::Canal,
            specialty: !matches!(
                id,
                DistrictKind::Aqueduct
                    | DistrictKind::Dam
                    | DistrictKind::Canal
                    | DistrictKind::Neighborhood
                    | DistrictKind::Spaceport
            ),
            population_required: 1,
            coastal: id == DistrictKind::WaterPark || id == DistrictKind::Harbor,
            amenities: if id == DistrictKind::WaterPark { 1 } else { 0 },
            ..DistrictDef::default()
        });
        definition.research_scaling = id != DistrictKind::Spaceport;
        definition.discount_count = !matches!(
            id,
            DistrictKind::Aqueduct
                | DistrictKind::Dam
                | DistrictKind::Canal
                | DistrictKind::Neighborhood
                | DistrictKind::Spaceport
        );
        if id == DistrictKind::GovernmentPlaza {
            definition.adjacency_contribution_percent = 100;
        }
        definition.discount = match id {
            DistrictKind::Preserve
            | DistrictKind::Aqueduct
            | DistrictKind::Dam
            | DistrictKind::Canal
            | DistrictKind::Neighborhood
            | DistrictKind::Spaceport => crate::district_pricing::Discount::None,
            DistrictKind::GovernmentPlaza | DistrictKind::DiplomaticQuarter => {
                crate::district_pricing::Discount::Government
            }
            _ => crate::district_pricing::Discount::Ordinary,
        };
        definition.name = name.into();
        definition.cost = cost * 100;
        definition.maintenance = maintenance * 100;
        definition.adjacency_rules = adjacency_rules(id);
        definition.requirements = Requirements {
            technology,
            civic,
            resource: None,
        };
    }
}
