//! Public Civilopedia GS/NFP wonder facts, with typed placement and effects.
use super::*;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::model::WonderKind;
use crate::research::membership::{CivicId, TechnologyId};
use crate::{
    culture::Class,
    diplomacy::CityStateCategory,
    modifier::{
        Condition, Operation,
        Operation::{Add, AddPercent},
        RecipientCondition, RecipientKind, Rule, TradeRouteCondition, TradeRouteEndpoint,
        TradeRouteResourceSelector, Value,
        recipient::{
            CityCondition as OrderCityCondition, OrderProductionRate, PlayerCondition,
            ProductionOrderModifier, ProductionOrderSelector,
        },
    },
    production_rules::UnitSelector,
};
use WonderEffect::*;
use WonderGrant::*;
use WonderPlacement::*;
use std::sync::LazyLock;
struct WonderRule {
    key: WonderKind,
    name: &'static str,
    cost: i32,
    technology: Option<TechnologyId>,
    civic: Option<CivicId>,
    placement: Vec<WonderPlacement>,
    amenities: i32,
    effects: Vec<WonderEffect>,
    modifier_rules: Vec<Rule>,
    grants: Vec<WonderGrant>,
}
fn local_city_modifier(operations: Vec<Operation>) -> Rule {
    Rule {
        recipient: RecipientKind::City,
        conditions: vec![RecipientCondition::SameCity],
        operations,
    }
}

fn kilwa_modifiers() -> Vec<Rule> {
    use CityStateCategory::{Cultural, Religious, Scientific, Trade};
    use RecipientCondition::{OwnerSuzerainties, SameCity, SameOwner};
    [
        (Scientific, Value::Science(15)),
        (Cultural, Value::Culture(15)),
        (Religious, Value::Faith(15)),
        (Trade, Value::Gold(15)),
    ]
    .into_iter()
    .flat_map(|(category, value)| {
        let rule = |recipient, scope, minimum| Rule {
            recipient,
            conditions: vec![scope, OwnerSuzerainties { category, minimum }],
            operations: vec![AddPercent(value)],
        };
        // National Science is applied at the recurring research stage.
        let empire_recipient = if category == Scientific {
            RecipientKind::Player
        } else {
            RecipientKind::City
        };
        [
            rule(RecipientKind::City, SameCity, 1),
            rule(empire_recipient, SameOwner, 2),
        ]
    })
    .collect()
}

fn stock_production_modifiers(key: WonderKind) -> Vec<ProductionOrderModifier> {
    match key {
        WonderKind::KilwaKisiwani => {
            use CityStateCategory::{Industrial, Militaristic};
            [
                (Industrial, ProductionOrderSelector::Infrastructure),
                (
                    Militaristic,
                    ProductionOrderSelector::Units(UnitSelector::All),
                ),
            ]
            .into_iter()
            .flat_map(|(category, selector)| {
                let suzerainties = |minimum| {
                    OrderCityCondition::Owner(PlayerCondition::SuzeraintiesAtLeast {
                        category,
                        minimum,
                    })
                };
                [
                    ProductionOrderModifier {
                        conditions: vec![OrderCityCondition::SameCity, suzerainties(1)],
                        selector: selector.clone(),
                        rate: OrderProductionRate(15),
                    },
                    ProductionOrderModifier {
                        conditions: vec![suzerainties(2)],
                        selector,
                        rate: OrderProductionRate(15),
                    },
                ]
            })
            .collect()
        }
        WonderKind::StatueOfZeus => vec![ProductionOrderModifier {
            conditions: Vec::new(),
            selector: ProductionOrderSelector::Units(UnitSelector::Classes {
                classes: vec![UnitClass::AntiCavalry],
                through: Era::Future,
            }),
            rate: OrderProductionRate(50),
        }],
        _ => Vec::new(),
    }
}

fn local_great_person_points(points: &[(Class, i32)]) -> Rule {
    Rule {
        recipient: RecipientKind::City,
        conditions: vec![RecipientCondition::SameCity],
        operations: points
            .iter()
            .map(|&(class, amount)| Add(Value::GreatPersonPoints { class, amount }))
            .collect(),
    }
}
fn plot_yields_in_city_context(
    scope: RecipientCondition,
    condition: RecipientCondition,
    operations: Vec<Operation>,
) -> Rule {
    Rule {
        recipient: RecipientKind::PlotInCityContext,
        conditions: vec![scope, condition],
        operations,
    }
}

pub(super) static STOCK_APPEAL_RULES: LazyLock<[(WonderKind, Rule); 2]> = LazyLock::new(|| {
    [
        (
            WonderKind::EiffelTower,
            Rule {
                recipient: RecipientKind::OwnedPlot,
                conditions: vec![RecipientCondition::SameOwner],
                operations: vec![Add(Value::Appeal(2))],
            },
        ),
        (
            WonderKind::GoldenGateBridge,
            Rule {
                recipient: RecipientKind::Plot,
                conditions: vec![RecipientCondition::SameOwner, RecipientCondition::SameCity],
                operations: vec![Add(Value::Appeal(4))],
            },
        ),
    ]
});

fn stock_appeal_rule(key: WonderKind) -> Rule {
    STOCK_APPEAL_RULES
        .iter()
        .find(|(wonder, _)| *wonder == key)
        .unwrap()
        .1
        .clone()
}

fn build_wonder_rules() -> Vec<WonderRule> {
    vec![
        WonderRule {
            key: WonderKind::Alhambra,
            name: "Alhambra",
            cost: 71000,
            technology: Some(TechnologyId::Castles),
            civic: None,
            placement: vec![Land, Hills, AdjacentDistrict(DistrictKind::Encampment)],
            amenities: 2,
            effects: vec![
                PolicySlot(crate::rules::PolicySlot::Military),
                FortDefense(4),
                GrantFortification(2),
            ],
            modifier_rules: vec![local_great_person_points(&[(Class::General, 200)])],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::AmundsenScottResearchStation,
            name: "Amundsen-Scott Research Station",
            cost: 162000,
            technology: None,
            civic: Some(CivicId::RapidDeployment),
            placement: vec![
                Land,
                Terrain(crate::model::Terrain::Snow),
                AdjacentBuilding(BuildingKind::ResearchLab),
            ],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                Rule {
                    recipient: RecipientKind::City,
                    conditions: vec![RecipientCondition::SameOwner],
                    operations: vec![
                        AddPercent(Value::Science(20)),
                        AddPercent(Value::Production(10)),
                    ],
                },
                Rule {
                    recipient: RecipientKind::City,
                    conditions: vec![
                        RecipientCondition::SameOwner,
                        RecipientCondition::CityTerritoryTerrain {
                            terrain: crate::model::Terrain::Snow,
                            radius: 3,
                            minimum: 5,
                        },
                    ],
                    operations: vec![
                        AddPercent(Value::Science(20)),
                        AddPercent(Value::Production(10)),
                    ],
                },
                local_great_person_points(&[(Class::Scientist, 500)]),
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::AngkorWat,
            name: "Angkor Wat",
            cost: 71000,
            technology: None,
            civic: Some(CivicId::MedievalFaires),
            placement: vec![Land, AdjacentDistrict(DistrictKind::Aqueduct)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Faith(200))]),
                Rule {
                    recipient: RecipientKind::City,
                    conditions: vec![RecipientCondition::SameOwner],
                    operations: vec![Add(Value::Housing(1))],
                },
            ],
            grants: vec![Population(1)],
        },
        WonderRule {
            key: WonderKind::Apadana,
            name: "Apadana",
            cost: 40000,
            technology: None,
            civic: Some(CivicId::PoliticalPhilosophy),
            placement: vec![Land, AdjacentCapital],
            amenities: 0,
            effects: vec![
                EnvoysPerWonder(2),
                GreatWorkSlots {
                    writing: 0,
                    art: 0,
                    music: 0,
                    any: 2,
                },
            ],
            modifier_rules: Vec::new(),
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::BigBen,
            name: "Big Ben",
            cost: 145000,
            technology: Some(TechnologyId::Economics),
            civic: None,
            placement: vec![Land, River, AdjacentBuilding(BuildingKind::Bank)],
            amenities: 0,
            effects: vec![PolicySlot(crate::rules::PolicySlot::Economic)],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Gold(600))]),
                local_great_person_points(&[(Class::Merchant, 300)]),
            ],
            grants: vec![GoldPercent(50)],
        },
        WonderRule {
            key: BIOSPHERE_KEY,
            name: "Biosphère",
            cost: 174000,
            technology: Some(TechnologyId::SyntheticMaterials),
            civic: None,
            placement: vec![Land, River, AdjacentDistrict(DistrictKind::Neighborhood)],
            amenities: 0,
            effects: vec![
                RenewablePowerTourism,
                MarshAdjacentAppeal(BIOSPHERE_APPEAL_PER_NEIGHBOR),
            ],
            modifier_rules: vec![Rule {
                recipient: RecipientKind::Player,
                conditions: vec![RecipientCondition::SameOwner],
                operations: vec![AddPercent(Value::RenewablePower(200))],
            }],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::BolshoiTheatre,
            name: "Bolshoi Theatre",
            cost: 124000,
            technology: None,
            civic: Some(CivicId::OperaAndBallet),
            placement: vec![Land, Flat, AdjacentDistrict(DistrictKind::TheaterSquare)],
            amenities: 0,
            effects: vec![GreatWorkSlots {
                writing: 1,
                art: 0,
                music: 1,
                any: 0,
            }],
            modifier_rules: vec![local_great_person_points(&[
                (Class::Writer, 200),
                (Class::Musician, 200),
            ])],
            grants: vec![Civic(2)],
        },
        WonderRule {
            key: WonderKind::Broadway,
            name: "Broadway",
            cost: 162000,
            technology: None,
            civic: Some(CivicId::MassMedia),
            placement: vec![Land, Flat, AdjacentDistrict(DistrictKind::TheaterSquare)],
            amenities: 0,
            effects: vec![GreatWorkSlots {
                writing: 1,
                art: 0,
                music: 2,
                any: 0,
            }],
            modifier_rules: vec![
                local_city_modifier(vec![AddPercent(Value::Culture(20))]),
                local_great_person_points(&[(Class::Writer, 300), (Class::Musician, 300)]),
            ],
            grants: vec![CivicBoost(Era::Atomic)],
        },
        WonderRule {
            key: WonderKind::CasaDeContratacion,
            name: "Casa de Contratación ",
            cost: 92000,
            technology: Some(TechnologyId::Cartography),
            civic: None,
            placement: vec![Land, AdjacentDistrict(DistrictKind::GovernmentPlaza)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                Rule {
                    recipient: RecipientKind::City,
                    conditions: vec![
                        RecipientCondition::SameOwner,
                        RecipientCondition::City(CityCondition::Governor),
                        RecipientCondition::ForeignContinentFromOriginalCapital,
                    ],
                    operations: vec![
                        AddPercent(Value::Gold(15)),
                        AddPercent(Value::Production(15)),
                        AddPercent(Value::Faith(15)),
                    ],
                },
                local_great_person_points(&[(Class::Merchant, 300)]),
            ],
            grants: vec![GovernorTitles(3)],
        },
        WonderRule {
            key: WonderKind::ChichenItza,
            name: "Chichen Itza",
            cost: 71000,
            technology: None,
            civic: Some(CivicId::Guilds),
            placement: vec![Land, Feature(crate::model::Feature::Rainforest)],
            amenities: 0,
            effects: vec![PreserveFeature(crate::model::Feature::Rainforest)],
            modifier_rules: vec![plot_yields_in_city_context(
                RecipientCondition::SameCity,
                RecipientCondition::HasFeature(crate::model::Feature::Rainforest),
                vec![Add(Value::Production(100)), Add(Value::Culture(200))],
            )],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::Colosseum,
            name: "Colosseum",
            cost: 40000,
            technology: None,
            civic: Some(CivicId::GamesAndRecreation),
            placement: vec![Land, Flat, AdjacentBuilding(BuildingKind::Arena)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![Rule {
                recipient: RecipientKind::City,
                conditions: vec![
                    RecipientCondition::SameOwner,
                    RecipientCondition::WithinRadius(6),
                ],
                operations: vec![
                    Add(Value::Culture(200)),
                    Add(Value::Amenities(2)),
                    Add(Value::Loyalty(2)),
                ],
            }],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::Colossus,
            name: "Colossus",
            cost: 40000,
            technology: Some(TechnologyId::Shipbuilding),
            civic: None,
            placement: vec![Coast, AdjacentLand, AdjacentDistrict(DistrictKind::Harbor)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Gold(300))]),
                local_great_person_points(&[(Class::Admiral, 100)]),
                Rule {
                    recipient: RecipientKind::Player,
                    conditions: vec![RecipientCondition::SameOwner],
                    operations: vec![Add(Value::TradeCapacity(1))],
                },
            ],
            grants: vec![WonderGrant::Unit(UnitKind::Trader.into(), 1)],
        },
        WonderRule {
            key: WonderKind::CristoRedentor,
            name: "Cristo Redentor",
            cost: 162000,
            technology: None,
            civic: Some(CivicId::MassMedia),
            placement: vec![Land, Hills],
            amenities: 0,
            effects: vec![NoReligiousTourismPenalty],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Culture(400))]),
                Rule {
                    recipient: RecipientKind::Player,
                    conditions: vec![RecipientCondition::SameOwner],
                    operations: vec![AddPercent(Value::Tourism {
                        source: TourismSource::SeasideResorts,
                        percent: 100,
                    })],
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::EiffelTower,
            name: "Eiffel Tower",
            cost: 162000,
            technology: Some(TechnologyId::Steel),
            civic: None,
            placement: vec![Land, Flat, AdjacentDistrict(DistrictKind::CityCenter)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![stock_appeal_rule(WonderKind::EiffelTower)],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::EstadioDoMaracana,
            name: "Estádio do Maracanã",
            cost: 174000,
            technology: None,
            civic: Some(CivicId::ProfessionalSports),
            placement: vec![Land, Flat, AdjacentBuilding(BuildingKind::Stadium)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Culture(600))]),
                Rule {
                    recipient: RecipientKind::City,
                    conditions: vec![RecipientCondition::SameOwner],
                    operations: vec![Add(Value::Amenities(2))],
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::Etemenanki,
            name: "Etemenanki",
            cost: 22000,
            technology: Some(TechnologyId::Writing),
            civic: None,
            placement: vec![
                Land,
                FeatureEither(
                    crate::model::Feature::Marsh,
                    crate::model::Feature::Floodplains,
                ),
            ],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Science(200))]),
                plot_yields_in_city_context(
                    RecipientCondition::SameOwner,
                    RecipientCondition::HasFeature(crate::model::Feature::Marsh),
                    vec![Add(Value::Production(100)), Add(Value::Science(200))],
                ),
                plot_yields_in_city_context(
                    RecipientCondition::SameCity,
                    RecipientCondition::HasFeature(crate::model::Feature::Floodplains),
                    vec![Add(Value::Production(100)), Add(Value::Science(100))],
                ),
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::ForbiddenCity,
            name: "Forbidden City",
            cost: 92000,
            technology: Some(TechnologyId::Printing),
            civic: None,
            placement: vec![Land, Flat, AdjacentDistrict(DistrictKind::CityCenter)],
            amenities: 0,
            effects: vec![PolicySlot(crate::rules::PolicySlot::Wildcard)],
            modifier_rules: vec![local_city_modifier(vec![Add(Value::Culture(500))])],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::GoldenGateBridge,
            name: "Golden Gate Bridge",
            cost: 162000,
            technology: Some(TechnologyId::Combustion),
            civic: None,
            placement: vec![Coast, Bridge],
            amenities: 3,
            effects: vec![],
            modifier_rules: vec![
                stock_appeal_rule(WonderKind::GoldenGateBridge),
                local_city_modifier(vec![
                    AddPercent(Value::Tourism {
                        source: TourismSource::NationalParks,
                        percent: 100,
                    }),
                    AddPercent(Value::Tourism {
                        source: TourismSource::Improvements,
                        percent: 100,
                    }),
                ]),
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::GreatBath,
            name: "Great Bath",
            cost: 18000,
            technology: Some(TechnologyId::Pottery),
            civic: None,
            placement: vec![Land, Feature(crate::model::Feature::Floodplains)],
            amenities: 1,
            effects: vec![DisasterImmunity],
            modifier_rules: vec![local_city_modifier(vec![Add(Value::Housing(3))])],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::GreatLibrary,
            name: "Great Library",
            cost: 40000,
            technology: None,
            civic: Some(CivicId::RecordedHistory),
            placement: vec![Land, Flat, AdjacentBuilding(BuildingKind::Library)],
            amenities: 0,
            effects: vec![
                ForeignScientistBoost,
                GreatWorkSlots {
                    writing: 2,
                    art: 0,
                    music: 0,
                    any: 0,
                },
            ],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Science(200))]),
                local_great_person_points(&[(Class::Scientist, 100), (Class::Writer, 100)]),
            ],
            grants: vec![TechnologyBoosts(Era::Ancient, Era::Classical)],
        },
        WonderRule {
            key: WonderKind::GreatLighthouse,
            name: "Great Lighthouse",
            cost: 29000,
            technology: Some(TechnologyId::CelestialNavigation),
            civic: None,
            placement: vec![
                Coast,
                AdjacentLand,
                AdjacentBuilding(BuildingKind::Lighthouse),
            ],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Gold(300))]),
                Rule {
                    recipient: RecipientKind::Unit,
                    conditions: vec![
                        RecipientCondition::SameOwner,
                        RecipientCondition::UnitDomain(Domain::Sea),
                    ],
                    operations: vec![Add(Value::Movement(1))],
                },
                local_great_person_points(&[(Class::Admiral, 100)]),
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::GreatZimbabwe,
            name: "Great Zimbabwe",
            cost: 92000,
            technology: Some(TechnologyId::Banking),
            civic: None,
            placement: vec![
                Land,
                AdjacentBuilding(BuildingKind::Market),
                AdjacentResource(ResourceKind::Cattle),
            ],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Gold(500))]),
                local_great_person_points(&[(Class::Merchant, 200)]),
                Rule {
                    recipient: RecipientKind::Player,
                    conditions: vec![RecipientCondition::SameOwner],
                    operations: vec![Add(Value::TradeCapacity(1))],
                },
                Rule {
                    recipient: RecipientKind::TradeRouteOriginPerResource(
                        TradeRouteResourceSelector::ORIGIN_BONUS_WITHIN_THREE,
                    ),
                    conditions: vec![RecipientCondition::TradeRoute(
                        TradeRouteCondition::OriginIsSourceCity,
                    )],
                    operations: vec![Add(Value::Gold(200))],
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::HagiaSophia,
            name: "Hagia Sophia",
            cost: 71000,
            technology: Some(TechnologyId::Education),
            civic: None,
            placement: vec![
                FoundedReligion,
                Land,
                Flat,
                AdjacentDistrict(DistrictKind::HolySite),
            ],
            amenities: 0,
            effects: vec![SpreadCharges(1)],
            modifier_rules: vec![local_city_modifier(vec![Add(Value::Faith(400))])],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::MausoleumAtHalicarnassus,
            name: "Mausoleum at Halicarnassus ",
            cost: 40000,
            technology: None,
            civic: Some(CivicId::DefensiveTactics),
            placement: vec![Land, AdjacentDistrict(DistrictKind::Harbor)],
            amenities: 0,
            effects: vec![EngineerChargeGrant],
            modifier_rules: vec![plot_yields_in_city_context(
                RecipientCondition::SameCity,
                RecipientCondition::Fact(Condition::Terrain(crate::model::Terrain::Coast)),
                vec![
                    Add(Value::Science(100)),
                    Add(Value::Culture(100)),
                    Add(Value::Faith(100)),
                ],
            )],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::HangingGardens,
            name: "Hanging Gardens",
            cost: 18000,
            technology: Some(TechnologyId::Irrigation),
            civic: None,
            placement: vec![Land, River],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                Rule {
                    recipient: RecipientKind::City,
                    conditions: vec![RecipientCondition::SameOwner],
                    operations: vec![AddPercent(Value::Growth(15))],
                },
                local_city_modifier(vec![Add(Value::Housing(2))]),
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::Hermitage,
            name: "Hermitage",
            cost: 145000,
            technology: None,
            civic: Some(CivicId::NaturalHistory),
            placement: vec![Land, River],
            amenities: 0,
            effects: vec![GreatWorkSlots {
                writing: 0,
                art: 4,
                music: 0,
                any: 0,
            }],
            modifier_rules: vec![local_great_person_points(&[(Class::Artist, 300)])],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::HueyTeocalli,
            name: "Huey Teocalli",
            cost: 71000,
            technology: Some(TechnologyId::MilitaryTactics),
            civic: None,
            placement: vec![Lake, AdjacentLand],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                plot_yields_in_city_context(
                    RecipientCondition::SameOwner,
                    RecipientCondition::Lake,
                    vec![Add(Value::Food(100)), Add(Value::Production(100))],
                ),
                Rule {
                    recipient: RecipientKind::PlotInCityContext,
                    conditions: vec![
                        RecipientCondition::SameCity,
                        RecipientCondition::WithinRadius(1),
                        RecipientCondition::Lake,
                    ],
                    operations: vec![Add(Value::Amenities(1))],
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::JebelBarkal,
            name: "Jebel Barkal",
            cost: 40000,
            technology: Some(TechnologyId::IronWorking),
            civic: None,
            placement: vec![Land, Hills, Terrain(crate::model::Terrain::Desert)],
            amenities: 0,
            effects: vec![Resource(ResourceKind::Iron, 6)],
            modifier_rules: vec![Rule {
                recipient: RecipientKind::City,
                conditions: vec![
                    RecipientCondition::SameOwner,
                    RecipientCondition::WithinRadius(6),
                ],
                operations: vec![Add(Value::Faith(400))],
            }],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::KilwaKisiwani,
            name: "Kilwa Kisiwani",
            cost: 71000,
            technology: Some(TechnologyId::Machinery),
            civic: None,
            placement: vec![Land, Flat, AdjacentCoast],
            amenities: 0,
            effects: vec![],
            modifier_rules: kilwa_modifiers(),
            grants: vec![Envoys(3)],
        },
        WonderRule {
            key: WonderKind::KotokuIn,
            name: "Kotoku-in",
            cost: 71000,
            technology: None,
            civic: Some(CivicId::DivineRight),
            placement: vec![Land, AdjacentBuilding(BuildingKind::Temple)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![local_city_modifier(vec![AddPercent(Value::Faith(20))])],
            grants: vec![WonderGrant::ReligiousUnit(UnitKind::WarriorMonk.into(), 4)],
        },
        WonderRule {
            key: WonderKind::MachuPicchu,
            name: "Machu Picchu",
            cost: 40000,
            technology: Some(TechnologyId::Engineering),
            civic: None,
            placement: vec![Mountain],
            amenities: 0,
            effects: vec![MountainAdjacency],
            modifier_rules: vec![local_city_modifier(vec![Add(Value::Gold(400))])],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::MahabodhiTemple,
            name: "Mahabodhi Temple",
            cost: 40000,
            technology: None,
            civic: Some(CivicId::Theology),
            placement: vec![
                FoundedReligion,
                Land,
                Feature(crate::model::Feature::Woods),
                AdjacentDistrictWithBuilding(DistrictKind::HolySite, BuildingKind::Temple),
            ],
            amenities: 0,
            effects: vec![PreserveFeature(crate::model::Feature::Woods)],
            modifier_rules: vec![local_city_modifier(vec![Add(Value::Faith(400))])],
            grants: vec![QueuedReligiousUnit(UnitKind::Apostle.into(), 2)],
        },
        WonderRule {
            key: WonderKind::MeenakshiTemple,
            name: "Meenakshi Temple",
            cost: 71000,
            technology: None,
            civic: Some(CivicId::CivilService),
            placement: vec![
                FoundedReligion,
                Land,
                AdjacentDistrict(DistrictKind::HolySite),
            ],
            amenities: 0,
            effects: vec![
                GuruProximityMovement(1),
                ReligiousUnitPurchaseDiscount(UnitKind::Guru.into(), 30),
            ],
            modifier_rules: vec![local_city_modifier(vec![Add(Value::Faith(300))])],
            grants: vec![QueuedReligiousUnit(UnitKind::Guru.into(), 2)],
        },
        WonderRule {
            key: WonderKind::MontStMichel,
            name: "Mont St. Michel",
            cost: 71000,
            technology: None,
            civic: Some(CivicId::DivineRight),
            placement: vec![
                Land,
                FeatureEither(
                    crate::model::Feature::Floodplains,
                    crate::model::Feature::Marsh,
                ),
            ],
            amenities: 0,
            effects: vec![
                GreatWorkSlotsRelics(2),
                ApostleMartyrPromotion,
                GrantFortification(2),
            ],
            modifier_rules: vec![local_city_modifier(vec![Add(Value::Faith(200))])],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::Oracle,
            name: "Oracle",
            cost: 29000,
            technology: None,
            civic: Some(CivicId::Mysticism),
            placement: vec![Land, Hills],
            amenities: 0,
            effects: vec![GreatPersonPatronageDiscount(25), DistrictGreatPeople(200)],
            modifier_rules: vec![local_city_modifier(vec![
                Add(Value::Culture(100)),
                Add(Value::Faith(100)),
            ])],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::Orszaghaz,
            name: "Országház",
            cost: 92000,
            technology: Some(TechnologyId::Sanitation),
            civic: None,
            placement: vec![Land, River],
            amenities: 0,
            effects: vec![FavorSuzeraintyPercent(100)],
            modifier_rules: vec![local_city_modifier(vec![Add(Value::Culture(400))])],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::OxfordUniversity,
            name: "Oxford University",
            cost: 124000,
            technology: Some(TechnologyId::ScientificTheory),
            civic: None,
            placement: vec![
                Land,
                GrasslandOrPlains,
                Flat,
                AdjacentBuilding(BuildingKind::University),
            ],
            amenities: 0,
            effects: vec![GreatWorkSlots {
                writing: 2,
                art: 0,
                music: 0,
                any: 0,
            }],
            modifier_rules: vec![
                local_city_modifier(vec![AddPercent(Value::Science(20))]),
                local_great_person_points(&[(Class::Scientist, 300)]),
            ],
            grants: vec![Technology(2)],
        },
        WonderRule {
            key: WonderKind::PanamaCanal,
            name: "Panama Canal",
            cost: 92000,
            technology: Some(TechnologyId::SteamPower),
            civic: None,
            placement: vec![Land, Flat, Canal],
            amenities: 0,
            effects: vec![Canals],
            modifier_rules: vec![local_city_modifier(vec![Add(Value::Gold(1000))])],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::Petra,
            name: "Petra",
            cost: 40000,
            technology: Some(TechnologyId::Mathematics),
            civic: None,
            placement: vec![Land, Flat, Terrain(crate::model::Terrain::Desert)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![Rule {
                recipient: RecipientKind::Plot,
                conditions: vec![
                    RecipientCondition::SameCity,
                    RecipientCondition::Fact(Condition::Terrain(crate::model::Terrain::Desert)),
                    RecipientCondition::ExcludesFeature(crate::model::Feature::Floodplains),
                ],
                operations: vec![
                    Add(Value::Food(200)),
                    Add(Value::Production(100)),
                    Add(Value::Gold(200)),
                ],
            }],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::PotalaPalace,
            name: "Potala Palace",
            cost: 106000,
            technology: Some(TechnologyId::Astronomy),
            civic: None,
            placement: vec![Hills, AdjacentMountain],
            amenities: 0,
            effects: vec![PolicySlot(crate::rules::PolicySlot::Diplomatic)],
            modifier_rules: vec![local_city_modifier(vec![
                Add(Value::Culture(200)),
                Add(Value::Faith(300)),
            ])],
            grants: vec![DiplomaticVictory(1)],
        },
        WonderRule {
            key: WonderKind::Pyramids,
            name: "Pyramids",
            cost: 22000,
            technology: Some(TechnologyId::Masonry),
            civic: None,
            placement: vec![Land, Flat, Terrain(crate::model::Terrain::Desert)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Culture(200))]),
                Rule {
                    recipient: RecipientKind::Unit,
                    conditions: vec![
                        RecipientCondition::SameOwner,
                        RecipientCondition::UnitCanImprove,
                    ],
                    operations: vec![Add(Value::BuildCharges(1))],
                },
            ],
            grants: vec![WonderGrant::Unit(UnitKind::Builder.into(), 1)],
        },
        WonderRule {
            key: WonderKind::RuhrValley,
            name: "Ruhr Valley",
            cost: 124000,
            technology: Some(TechnologyId::Industrialization),
            civic: None,
            placement: vec![Land, River, AdjacentBuilding(BuildingKind::Factory)],
            amenities: 0,
            effects: vec![],
            modifier_rules: std::iter::once(local_city_modifier(vec![AddPercent(
                Value::Production(20),
            )]))
            .chain(
                [ImprovementKind::Mine, ImprovementKind::Quarry]
                    .into_iter()
                    .map(|kind| {
                        plot_yields_in_city_context(
                            RecipientCondition::SameCity,
                            RecipientCondition::OperatingImprovement(kind),
                            vec![Add(Value::Production(100))],
                        )
                    }),
            )
            .collect(),
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::StBasilsCathedral,
            name: "St. Basil's Cathedral",
            cost: 92000,
            technology: None,
            civic: Some(CivicId::ReformedChurch),
            placement: vec![Land, AdjacentDistrict(DistrictKind::CityCenter)],
            amenities: 0,
            effects: vec![GreatWorkSlotsRelics(3)],
            modifier_rules: vec![
                plot_yields_in_city_context(
                    RecipientCondition::SameCity,
                    RecipientCondition::Fact(Condition::Terrain(crate::model::Terrain::Tundra)),
                    vec![
                        Add(Value::Food(100)),
                        Add(Value::Production(100)),
                        Add(Value::Culture(100)),
                    ],
                ),
                local_city_modifier(vec![AddPercent(Value::Tourism {
                    source: TourismSource::Religious,
                    percent: 100,
                })]),
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::StatueOfLiberty,
            name: "Statue of Liberty",
            cost: 124000,
            technology: None,
            civic: Some(CivicId::CivilEngineering),
            placement: vec![Coast, AdjacentLand, AdjacentDistrict(DistrictKind::Harbor)],
            amenities: 0,
            effects: vec![LoyaltyAlways { radius: 6 }],
            modifier_rules: Vec::new(),
            grants: vec![DiplomaticVictory(4)],
        },
        WonderRule {
            key: WonderKind::StatueOfZeus,
            name: "Statue of Zeus",
            cost: 40000,
            technology: None,
            civic: Some(CivicId::MilitaryTraining),
            placement: vec![Land, Flat, AdjacentBuilding(BuildingKind::Barracks)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![local_city_modifier(vec![Add(Value::Gold(300))])],
            grants: vec![
                WonderGrant::Unit(UnitKind::Archer.into(), 3),
                WonderGrant::Unit(UnitKind::Spearman.into(), 3),
                WonderGrant::Unit(UnitKind::BatteringRam.into(), 1),
            ],
        },
        WonderRule {
            key: WonderKind::Stonehenge,
            name: "Stonehenge",
            cost: 18000,
            technology: Some(TechnologyId::Astrology),
            civic: None,
            placement: vec![Land, Flat, AdjacentResource(ResourceKind::Stone)],
            amenities: 0,
            effects: vec![ProphetFoundingSite],
            modifier_rules: vec![local_city_modifier(vec![Add(Value::Faith(200))])],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::SydneyOperaHouse,
            name: "Sydney Opera House",
            cost: 185000,
            technology: None,
            civic: Some(CivicId::CulturalHeritage),
            placement: vec![Coast, AdjacentLand, AdjacentDistrict(DistrictKind::Harbor)],
            amenities: 0,
            effects: vec![GreatWorkSlots {
                writing: 0,
                art: 0,
                music: 3,
                any: 0,
            }],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Culture(800))]),
                local_great_person_points(&[(Class::Musician, 500)]),
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::TajMahal,
            name: "Taj Mahal",
            cost: 92000,
            technology: None,
            civic: Some(CivicId::Humanism),
            placement: vec![Land, River],
            amenities: 0,
            effects: vec![EraScoreThresholdBonus {
                threshold: 2,
                bonus: 1,
            }],
            modifier_rules: Vec::new(),
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::TempleOfArtemis,
            name: "Temple of Artemis",
            cost: 18000,
            technology: Some(TechnologyId::Archery),
            civic: None,
            placement: vec![Land, AdjacentImprovement(ImprovementKind::Camp)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Food(400)), Add(Value::Housing(3))]),
                Rule::regional_plot_amenities(ImprovementKind::Camp, 4, 1),
                Rule::regional_plot_amenities(ImprovementKind::Pasture, 4, 1),
                Rule::regional_plot_amenities(ImprovementKind::Plantation, 4, 1),
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::TerracottaArmy,
            name: "Terracotta Army",
            cost: 40000,
            technology: Some(TechnologyId::Construction),
            civic: None,
            placement: vec![
                Land,
                Flat,
                GrasslandOrPlains,
                AdjacentBuildingEither(BuildingKind::Barracks, BuildingKind::Stable),
            ],
            amenities: 0,
            effects: vec![ArchaeologistBorders],
            modifier_rules: vec![local_great_person_points(&[(Class::General, 100)])],
            grants: vec![AllUnitsPromotion],
        },
        WonderRule {
            key: WonderKind::TorreDeBelem,
            name: "Torre de Belém",
            cost: 92000,
            technology: None,
            civic: Some(CivicId::Mercantilism),
            placement: vec![Coast, AdjacentDistrict(DistrictKind::Harbor)],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Gold(500))]),
                local_great_person_points(&[(Class::Admiral, 100)]),
                Rule {
                    recipient: RecipientKind::TradeRouteOriginPerResource(
                        TradeRouteResourceSelector::CONNECTED_DESTINATION_LUXURIES,
                    ),
                    conditions: vec![
                        RecipientCondition::TradeRoute(TradeRouteCondition::OriginIsSourceCity),
                        RecipientCondition::TradeRoute(TradeRouteCondition::International),
                    ],
                    operations: vec![Add(Value::Gold(200))],
                },
            ],
            grants: vec![ForeignContinentLowerTierBuildings],
        },
        WonderRule {
            key: WonderKind::UniversityOfSankore,
            name: "University of Sankore",
            cost: 71000,
            technology: Some(TechnologyId::Education),
            civic: None,
            placement: vec![
                Land,
                Terrain(crate::model::Terrain::Desert),
                AdjacentBuilding(BuildingKind::University),
            ],
            amenities: 0,
            effects: vec![],
            modifier_rules: vec![
                local_city_modifier(vec![Add(Value::Science(300)), Add(Value::Faith(100))]),
                local_great_person_points(&[(Class::Scientist, 200)]),
                Rule {
                    recipient: RecipientKind::TradeRoute(TradeRouteEndpoint::Origin),
                    conditions: vec![
                        RecipientCondition::TradeRoute(
                            TradeRouteCondition::DestinationIsSourceCity,
                        ),
                        RecipientCondition::TradeRoute(TradeRouteCondition::International),
                    ],
                    operations: vec![Add(Value::Gold(100)), Add(Value::Science(100))],
                },
                Rule {
                    recipient: RecipientKind::TradeRoute(TradeRouteEndpoint::Destination),
                    conditions: vec![RecipientCondition::TradeRoute(
                        TradeRouteCondition::DestinationIsSourceCity,
                    )],
                    operations: vec![Add(Value::Science(200))],
                },
                Rule {
                    recipient: RecipientKind::TradeRoute(TradeRouteEndpoint::Destination),
                    conditions: vec![
                        RecipientCondition::TradeRoute(
                            TradeRouteCondition::DestinationIsSourceCity,
                        ),
                        RecipientCondition::TradeRoute(TradeRouteCondition::Domestic),
                    ],
                    operations: vec![Add(Value::Faith(100))],
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: WonderKind::VenetianArsenal,
            name: "Venetian Arsenal",
            cost: 92000,
            technology: Some(TechnologyId::MassProduction),
            civic: None,
            placement: vec![Coast, AdjacentDistrict(DistrictKind::IndustrialZone)],
            amenities: 0,
            effects: vec![DuplicateTrainedNaval],
            modifier_rules: vec![local_great_person_points(&[(Class::Engineer, 200)])],
            grants: vec![],
        },
    ]
}
pub(super) fn install(rules: &mut Ruleset) {
    for w in build_wonder_rules() {
        rules.wonders.insert(
            w.key,
            WonderDef {
                name: w.name.into(),
                cost: w.cost,
                requirements: Requirements {
                    technology: w.technology,
                    civic: w.civic,
                    resource: None,
                },
                placement: w.placement,
                effects: w.effects,
                grants: w.grants,
                modifier_rules: w.modifier_rules,
                production_modifiers: stock_production_modifiers(w.key),
                yields: Yields::ZERO,
                housing: 0,
                amenities: w.amenities,
                modifiers: Vec::new(),
                district_adjacency_modifiers: Vec::new(),
            },
        );
    }
}

pub use crate::geography::is_lake;

pub fn wonder_allowed(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: WonderKind,
    plot: PlotId,
) -> Result<(), String> {
    crate::query::construction::truth_wonder_placement(rules, game, city, key, plot)
}
