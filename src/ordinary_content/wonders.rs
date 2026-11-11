//! Public Civilopedia GS/NFP wonder facts, with typed placement and effects.
use super::*;
use WonderEffect::*;
use WonderGrant::*;
use WonderPlacement::*;
const fn y(
    food: i32,
    production: i32,
    gold: i32,
    science: i32,
    culture: i32,
    faith: i32,
) -> Yields {
    Yields {
        food,
        production,
        gold,
        science,
        culture,
        faith,
    }
}
fn build_wonder_rules() -> Vec<WonderRule> {
    vec![
        WonderRule {
            key: "alhambra",
            name: "Alhambra",
            cost: 71000,
            technology: Some("castles"),
            civic: None,
            placement: vec![Land, Hills, AdjacentDistrict("encampment")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 2,
            effects: vec![
                PolicySlot(crate::rules::PolicySlot::Military),
                FortDefense(4),
                GreatPeople {
                    class: crate::culture::Class::General,
                    points: 200,
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: "amundsen_scott_research_station",
            name: "Amundsen-Scott Research Station",
            cost: 162000,
            technology: None,
            civic: Some("rapid_deployment"),
            placement: vec![
                Land,
                Terrain(crate::model::Terrain::Snow),
                AdjacentBuilding("research_lab"),
            ],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                SnowScienceProduction,
                GreatPeople {
                    class: crate::culture::Class::Scientist,
                    points: 500,
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: "angkor_wat",
            name: "Angkor Wat",
            cost: 71000,
            technology: None,
            civic: Some("medieval_faires"),
            placement: vec![Land, AdjacentDistrict("aqueduct")],
            yields: y(0, 0, 0, 0, 0, 200),
            housing: 0,
            amenities: 0,
            effects: vec![],
            grants: vec![Population(1), WonderGrant::Housing(1)],
        },
        WonderRule {
            key: "apadana",
            name: "Apadana",
            cost: 40000,
            technology: None,
            civic: Some("political_philosophy"),
            placement: vec![Land, AdjacentCapital],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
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
            grants: vec![],
        },
        WonderRule {
            key: "big_ben",
            name: "Big Ben",
            cost: 145000,
            technology: Some("economics"),
            civic: None,
            placement: vec![Land, River, AdjacentBuilding("bank")],
            yields: y(0, 0, 600, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                PolicySlot(crate::rules::PolicySlot::Economic),
                GreatPeople {
                    class: crate::culture::Class::Merchant,
                    points: 300,
                },
            ],
            grants: vec![GoldPercent(50)],
        },
        WonderRule {
            key: "biosphere",
            name: "Biosphère",
            cost: 174000,
            technology: Some("synthetic_materials"),
            civic: None,
            placement: vec![Land, River, AdjacentDistrict("neighborhood")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                PowerYieldPercent(200),
                RenewablePowerTourism,
                MarshAdjacentAppeal(1),
            ],
            grants: vec![],
        },
        WonderRule {
            key: "bolshoi_theatre",
            name: "Bolshoi Theatre",
            cost: 124000,
            technology: None,
            civic: Some("opera_and_ballet"),
            placement: vec![Land, Flat, AdjacentDistrict("theater_square")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                GreatPeople {
                    class: crate::culture::Class::Writer,
                    points: 200,
                },
                GreatPeople {
                    class: crate::culture::Class::Musician,
                    points: 200,
                },
                GreatWorkSlots {
                    writing: 1,
                    art: 0,
                    music: 1,
                    any: 0,
                },
            ],
            grants: vec![Civic(2)],
        },
        WonderRule {
            key: "broadway",
            name: "Broadway",
            cost: 162000,
            technology: None,
            civic: Some("mass_media"),
            placement: vec![Land, Flat, AdjacentDistrict("theater_square")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                CityYieldPercent(CityCondition::All, y(0, 0, 0, 0, 20, 0)),
                GreatPeople {
                    class: crate::culture::Class::Writer,
                    points: 300,
                },
                GreatPeople {
                    class: crate::culture::Class::Musician,
                    points: 300,
                },
                GreatWorkSlots {
                    writing: 1,
                    art: 0,
                    music: 2,
                    any: 0,
                },
            ],
            grants: vec![CivicBoost(Era::Atomic)],
        },
        WonderRule {
            key: "casa_de_contratacion",
            name: "Casa de Contratación ",
            cost: 92000,
            technology: Some("cartography"),
            civic: None,
            placement: vec![Land, AdjacentDistrict("government_plaza")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                GovernorForeignContinentPercent(y(0, 15, 15, 0, 0, 15)),
                GreatPeople {
                    class: crate::culture::Class::Merchant,
                    points: 300,
                },
            ],
            grants: vec![GovernorTitles(3)],
        },
        WonderRule {
            key: "chichen_itza",
            name: "Chichen Itza",
            cost: 71000,
            technology: None,
            civic: Some("guilds"),
            placement: vec![Land, Feature(crate::model::Feature::Rainforest)],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![PlotYields {
                empire: false,
                terrain: None,
                feature: Some(crate::model::Feature::Rainforest),
                improvement: None,
                hills: None,
                exclude_floodplains: false,
                yields: y(0, 100, 0, 0, 200, 0),
            }],
            grants: vec![],
        },
        WonderRule {
            key: "colosseum",
            name: "Colosseum",
            cost: 40000,
            technology: None,
            civic: Some("games_and_recreation"),
            placement: vec![Land, Flat, AdjacentBuilding("arena")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![RegionalYields {
                radius: 6,
                yields: y(0, 0, 0, 0, 200, 0),
                amenities: 2,
                loyalty: 2,
            }],
            grants: vec![],
        },
        WonderRule {
            key: "colossus",
            name: "Colossus",
            cost: 40000,
            technology: Some("shipbuilding"),
            civic: None,
            placement: vec![Coast, AdjacentLand, AdjacentDistrict("harbor")],
            yields: y(0, 0, 300, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                WonderEffect::TradeCapacity(1),
                GreatPeople {
                    class: crate::culture::Class::Admiral,
                    points: 100,
                },
            ],
            grants: vec![WonderGrant::Unit("trader", 1)],
        },
        WonderRule {
            key: "cristo_redentor",
            name: "Cristo Redentor",
            cost: 162000,
            technology: None,
            civic: Some("mass_media"),
            placement: vec![Land, Hills],
            yields: y(0, 0, 0, 0, 400, 0),
            housing: 0,
            amenities: 0,
            effects: vec![NoReligiousTourismPenalty, SeasideResortTourism(100)],
            grants: vec![],
        },
        WonderRule {
            key: "eiffel_tower",
            name: "Eiffel Tower",
            cost: 162000,
            technology: Some("steel"),
            civic: None,
            placement: vec![Land, Flat, AdjacentDistrict("city_center")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![Appeal(2)],
            grants: vec![],
        },
        WonderRule {
            key: "estadio_do_maracana",
            name: "Estádio do Maracanã",
            cost: 174000,
            technology: None,
            civic: Some("professional_sports"),
            placement: vec![Land, Flat, AdjacentBuilding("stadium")],
            yields: y(0, 0, 0, 0, 600, 0),
            housing: 0,
            amenities: 0,
            effects: vec![EmpireAmenities(2)],
            grants: vec![],
        },
        WonderRule {
            key: "etemenanki",
            name: "Etemenanki",
            cost: 22000,
            technology: Some("writing"),
            civic: None,
            placement: vec![
                Land,
                FeatureEither(
                    crate::model::Feature::Marsh,
                    crate::model::Feature::Floodplains,
                ),
            ],
            yields: y(0, 0, 0, 200, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                PlotYields {
                    empire: true,
                    terrain: None,
                    feature: Some(crate::model::Feature::Marsh),
                    improvement: None,
                    hills: None,
                    exclude_floodplains: false,
                    yields: y(0, 100, 0, 200, 0, 0),
                },
                PlotYields {
                    empire: false,
                    terrain: None,
                    feature: Some(crate::model::Feature::Floodplains),
                    improvement: None,
                    hills: None,
                    exclude_floodplains: false,
                    yields: y(0, 100, 0, 100, 0, 0),
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: "forbidden_city",
            name: "Forbidden City",
            cost: 92000,
            technology: Some("printing"),
            civic: None,
            placement: vec![Land, Flat, AdjacentDistrict("city_center")],
            yields: y(0, 0, 0, 0, 500, 0),
            housing: 0,
            amenities: 0,
            effects: vec![PolicySlot(crate::rules::PolicySlot::Wildcard)],
            grants: vec![],
        },
        WonderRule {
            key: "golden_gate_bridge",
            name: "Golden Gate Bridge",
            cost: 162000,
            technology: Some("combustion"),
            civic: None,
            placement: vec![Coast, Bridge],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 3,
            effects: vec![CityAppeal(4), Tourism(TourismSource::NationalParks, 100)],
            grants: vec![],
        },
        WonderRule {
            key: "great_bath",
            name: "Great Bath",
            cost: 18000,
            technology: Some("pottery"),
            civic: None,
            placement: vec![Land, Feature(crate::model::Feature::Floodplains)],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 3,
            amenities: 1,
            effects: vec![DisasterImmunity],
            grants: vec![],
        },
        WonderRule {
            key: "great_library",
            name: "Great Library",
            cost: 40000,
            technology: None,
            civic: Some("recorded_history"),
            placement: vec![Land, Flat, AdjacentBuilding("library")],
            yields: y(0, 0, 0, 200, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                ForeignScientistBoost,
                GreatPeople {
                    class: crate::culture::Class::Scientist,
                    points: 100,
                },
                GreatPeople {
                    class: crate::culture::Class::Writer,
                    points: 100,
                },
                GreatWorkSlots {
                    writing: 2,
                    art: 0,
                    music: 0,
                    any: 0,
                },
            ],
            grants: vec![TechnologyBoosts(Era::Ancient, Era::Classical)],
        },
        WonderRule {
            key: "great_lighthouse",
            name: "Great Lighthouse",
            cost: 29000,
            technology: Some("celestial_navigation"),
            civic: None,
            placement: vec![Coast, AdjacentLand, AdjacentBuilding("lighthouse")],
            yields: y(0, 0, 300, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                NavalMovement(1),
                GreatPeople {
                    class: crate::culture::Class::Admiral,
                    points: 100,
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: "great_zimbabwe",
            name: "Great Zimbabwe",
            cost: 92000,
            technology: Some("banking"),
            civic: None,
            placement: vec![Land, AdjacentBuilding("market"), AdjacentResource("cattle")],
            yields: y(0, 0, 500, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                WonderEffect::TradeCapacity(1),
                CityTradeGoldPerBonus(200),
                GreatPeople {
                    class: crate::culture::Class::Merchant,
                    points: 200,
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: "hagia_sophia",
            name: "Hagia Sophia",
            cost: 71000,
            technology: Some("buttress"),
            civic: None,
            placement: vec![Land, Flat, AdjacentDistrict("holy_site")],
            yields: y(0, 0, 0, 0, 0, 400),
            housing: 0,
            amenities: 0,
            effects: vec![],
            grants: vec![],
        },
        WonderRule {
            key: "mausoleum_at_halicarnassus",
            name: "Mausoleum at Halicarnassus ",
            cost: 40000,
            technology: None,
            civic: Some("defensive_tactics"),
            placement: vec![Land, Land, AdjacentDistrict("harbor")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![],
            grants: vec![],
        },
        WonderRule {
            key: "hanging_gardens",
            name: "Hanging Gardens",
            cost: 18000,
            technology: Some("irrigation"),
            civic: None,
            placement: vec![Land, River],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 2,
            amenities: 0,
            effects: vec![WonderEffect::Growth(15)],
            grants: vec![],
        },
        WonderRule {
            key: "hermitage",
            name: "Hermitage",
            cost: 145000,
            technology: None,
            civic: Some("natural_history"),
            placement: vec![Land, River],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                GreatPeople {
                    class: crate::culture::Class::Artist,
                    points: 300,
                },
                GreatWorkSlots {
                    writing: 0,
                    art: 4,
                    music: 0,
                    any: 0,
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: "huey_teocalli",
            name: "Huey Teocalli",
            cost: 71000,
            technology: Some("military_tactics"),
            civic: None,
            placement: vec![Lake, AdjacentLand],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![LakeYields(y(100, 100, 0, 0, 0, 0)), LakeAmenities],
            grants: vec![],
        },
        WonderRule {
            key: "jebel_barkal",
            name: "Jebel Barkal",
            cost: 40000,
            technology: Some("iron_working"),
            civic: None,
            placement: vec![Land, Hills, Terrain(crate::model::Terrain::Desert)],
            yields: y(0, 0, 0, 0, 0, 400),
            housing: 0,
            amenities: 0,
            effects: vec![
                RegionalFaith {
                    radius: 6,
                    faith: 400,
                },
                Resource("iron", 4),
            ],
            grants: vec![],
        },
        WonderRule {
            key: "kilwa_kisiwani",
            name: "Kilwa Kisiwani",
            cost: 71000,
            technology: Some("machinery"),
            civic: None,
            placement: vec![Land, Flat, AdjacentCoast],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![SuzerainYieldPercent(15)],
            grants: vec![Envoys(3)],
        },
        WonderRule {
            key: "kotoku_in",
            name: "Kotoku-in",
            cost: 71000,
            technology: None,
            civic: Some("divine_right"),
            placement: vec![Land, AdjacentBuilding("temple")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![CityYieldPercent(CityCondition::All, y(0, 0, 0, 0, 0, 20))],
            grants: vec![WonderGrant::ReligiousUnit("warrior_monk", 4)],
        },
        WonderRule {
            key: "machu_picchu",
            name: "Machu Picchu",
            cost: 40000,
            technology: Some("engineering"),
            civic: None,
            placement: vec![Mountain],
            yields: y(0, 0, 400, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![MountainAdjacency],
            grants: vec![],
        },
        WonderRule {
            key: "mahabodhi_temple",
            name: "Mahabodhi Temple",
            cost: 40000,
            technology: None,
            civic: Some("theology"),
            placement: vec![
                Land,
                Feature(crate::model::Feature::Woods),
                AdjacentBuilding("temple"),
            ],
            yields: y(0, 0, 0, 0, 0, 400),
            housing: 0,
            amenities: 0,
            effects: vec![],
            grants: vec![],
        },
        WonderRule {
            key: "meenakshi_temple",
            name: "Meenakshi Temple",
            cost: 71000,
            technology: None,
            civic: Some("civil_service"),
            placement: vec![Land, AdjacentDistrict("holy_site")],
            yields: y(0, 0, 0, 0, 0, 300),
            housing: 0,
            amenities: 0,
            effects: vec![],
            grants: vec![],
        },
        WonderRule {
            key: "mont_st_michel",
            name: "Mont St. Michel",
            cost: 71000,
            technology: None,
            civic: Some("divine_right"),
            placement: vec![
                Land,
                FeatureEither(
                    crate::model::Feature::Floodplains,
                    crate::model::Feature::Marsh,
                ),
            ],
            yields: y(0, 0, 0, 0, 0, 200),
            housing: 0,
            amenities: 0,
            effects: vec![GreatWorkSlotsRelics(2)],
            grants: vec![],
        },
        WonderRule {
            key: "oracle",
            name: "Oracle",
            cost: 29000,
            technology: None,
            civic: Some("mysticism"),
            placement: vec![Land, Hills],
            yields: y(0, 0, 0, 0, 100, 100),
            housing: 0,
            amenities: 0,
            effects: vec![GreatPersonPatronageDiscount(25), DistrictGreatPeople(200)],
            grants: vec![],
        },
        WonderRule {
            key: "orszaghaz",
            name: "Országház",
            cost: 92000,
            technology: Some("sanitation"),
            civic: None,
            placement: vec![Land, River],
            yields: y(0, 0, 0, 0, 400, 0),
            housing: 0,
            amenities: 0,
            effects: vec![FavorSuzeraintyPercent(100)],
            grants: vec![],
        },
        WonderRule {
            key: "oxford_university",
            name: "Oxford University",
            cost: 124000,
            technology: Some("scientific_theory"),
            civic: None,
            placement: vec![
                Land,
                GrasslandOrPlains,
                Flat,
                AdjacentBuilding("university"),
            ],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                CityYieldPercent(CityCondition::All, y(0, 0, 0, 20, 0, 0)),
                GreatPeople {
                    class: crate::culture::Class::Scientist,
                    points: 300,
                },
                GreatWorkSlots {
                    writing: 2,
                    art: 0,
                    music: 0,
                    any: 0,
                },
            ],
            grants: vec![Technology(2)],
        },
        WonderRule {
            key: "panama_canal",
            name: "Panama Canal",
            cost: 92000,
            technology: Some("steam_power"),
            civic: None,
            placement: vec![Land, Flat, Canal],
            yields: y(0, 0, 1000, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![Canals],
            grants: vec![],
        },
        WonderRule {
            key: "petra",
            name: "Petra",
            cost: 40000,
            technology: Some("mathematics"),
            civic: None,
            placement: vec![Land, Flat, Terrain(crate::model::Terrain::Desert)],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![PlotYields {
                empire: false,
                terrain: Some(crate::model::Terrain::Desert),
                feature: None,
                improvement: None,
                hills: None,
                exclude_floodplains: true,
                yields: y(200, 100, 200, 0, 0, 0),
            }],
            grants: vec![],
        },
        WonderRule {
            key: "potala_palace",
            name: "Potala Palace",
            cost: 106000,
            technology: Some("astronomy"),
            civic: None,
            placement: vec![Hills, AdjacentMountain],
            yields: y(0, 0, 0, 0, 200, 300),
            housing: 0,
            amenities: 0,
            effects: vec![PolicySlot(crate::rules::PolicySlot::Diplomatic)],
            grants: vec![DiplomaticVictory(1)],
        },
        WonderRule {
            key: "pyramids",
            name: "Pyramids",
            cost: 22000,
            technology: Some("masonry"),
            civic: None,
            placement: vec![Land, Flat, Terrain(crate::model::Terrain::Desert)],
            yields: y(0, 0, 0, 0, 200, 0),
            housing: 0,
            amenities: 0,
            effects: vec![WonderEffect::BuilderCharges(1)],
            grants: vec![WonderGrant::Unit("builder", 1)],
        },
        WonderRule {
            key: "ruhr_valley",
            name: "Ruhr Valley",
            cost: 124000,
            technology: Some("industrialization"),
            civic: None,
            placement: vec![Land, River, AdjacentBuilding("factory")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                CityYieldPercent(CityCondition::All, y(0, 20, 0, 0, 0, 0)),
                MineQuarryProduction(100),
            ],
            grants: vec![],
        },
        WonderRule {
            key: "st_basils_cathedral",
            name: "St. Basil's Cathedral",
            cost: 92000,
            technology: None,
            civic: Some("reformed_church"),
            placement: vec![Land, AdjacentDistrict("city_center")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                ReligiousTourism(100),
                TundraYields(y(100, 100, 0, 0, 100, 0)),
                GreatWorkSlotsRelics(3),
            ],
            grants: vec![],
        },
        WonderRule {
            key: "statue_of_liberty",
            name: "Statue of Liberty",
            cost: 124000,
            technology: None,
            civic: Some("civil_engineering"),
            placement: vec![Coast, AdjacentLand, AdjacentDistrict("harbor")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![LoyaltyAlways { radius: 6 }],
            grants: vec![DiplomaticVictory(4)],
        },
        WonderRule {
            key: "statue_of_zeus",
            name: "Statue of Zeus",
            cost: 40000,
            technology: None,
            civic: Some("military_training"),
            placement: vec![Land, Flat, AdjacentBuilding("barracks")],
            yields: y(0, 0, 300, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![UnitProduction {
                class: UnitClass::AntiCavalry,
                percent: 50,
            }],
            grants: vec![
                WonderGrant::Unit("archer", 3),
                WonderGrant::Unit("spearman", 3),
                WonderGrant::Unit("battering_ram", 1),
            ],
        },
        WonderRule {
            key: "stonehenge",
            name: "Stonehenge",
            cost: 18000,
            technology: Some("astrology"),
            civic: None,
            placement: vec![Land, Flat, AdjacentResource("stone")],
            yields: y(0, 0, 0, 0, 0, 200),
            housing: 0,
            amenities: 0,
            effects: vec![],
            grants: vec![],
        },
        WonderRule {
            key: "sydney_opera_house",
            name: "Sydney Opera House",
            cost: 185000,
            technology: None,
            civic: Some("cultural_heritage"),
            placement: vec![Coast, AdjacentLand, AdjacentDistrict("harbor")],
            yields: y(0, 0, 0, 0, 800, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                GreatPeople {
                    class: crate::culture::Class::Musician,
                    points: 500,
                },
                GreatWorkSlots {
                    writing: 0,
                    art: 0,
                    music: 3,
                    any: 0,
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: "taj_mahal",
            name: "Taj Mahal",
            cost: 92000,
            technology: None,
            civic: Some("humanism"),
            placement: vec![Land, River],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![EraScoreThresholdBonus {
                threshold: 2,
                bonus: 1,
            }],
            grants: vec![],
        },
        WonderRule {
            key: "temple_of_artemis",
            name: "Temple of Artemis",
            cost: 18000,
            technology: Some("archery"),
            civic: None,
            placement: vec![Land, AdjacentImprovement("camp")],
            yields: y(400, 0, 0, 0, 0, 0),
            housing: 3,
            amenities: 0,
            effects: vec![ImprovementAmenities {
                radius: 4,
                kinds: &["camp", "pasture", "plantation"],
                amount: 1,
            }],
            grants: vec![],
        },
        WonderRule {
            key: "terracotta_army",
            name: "Terracotta Army",
            cost: 40000,
            technology: Some("construction"),
            civic: None,
            placement: vec![
                Land,
                Flat,
                GrasslandOrPlains,
                AdjacentBuildingEither("barracks", "stable"),
            ],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                ArchaeologistBorders,
                GreatPeople {
                    class: crate::culture::Class::General,
                    points: 100,
                },
            ],
            grants: vec![AllUnitsPromotion],
        },
        WonderRule {
            key: "torre_de_belem",
            name: "Torre de Belém",
            cost: 92000,
            technology: None,
            civic: Some("mercantilism"),
            placement: vec![Coast, AdjacentDistrict("harbor")],
            yields: y(0, 0, 500, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                CityTradeGoldPerDestinationLuxury(200),
                GreatPeople {
                    class: crate::culture::Class::Admiral,
                    points: 100,
                },
            ],
            grants: vec![ForeignContinentLowerTierBuildings],
        },
        WonderRule {
            key: "university_of_sankore",
            name: "University of Sankore",
            cost: 71000,
            technology: Some("education"),
            civic: None,
            placement: vec![
                Land,
                Terrain(crate::model::Terrain::Desert),
                AdjacentBuilding("university"),
            ],
            yields: y(0, 0, 0, 300, 0, 100),
            housing: 0,
            amenities: 0,
            effects: vec![
                CityTradeIncomingForeign(y(0, 0, 100, 100, 0, 0)),
                CityTradeIncoming(y(0, 0, 0, 200, 0, 0)),
                CityTradeIncomingDomestic(y(0, 0, 0, 0, 0, 100)),
                GreatPeople {
                    class: crate::culture::Class::Scientist,
                    points: 200,
                },
            ],
            grants: vec![],
        },
        WonderRule {
            key: "venetian_arsenal",
            name: "Venetian Arsenal",
            cost: 92000,
            technology: Some("mass_production"),
            civic: None,
            placement: vec![Coast, AdjacentDistrict("industrial_zone")],
            yields: y(0, 0, 0, 0, 0, 0),
            housing: 0,
            amenities: 0,
            effects: vec![
                DuplicateTrainedNaval,
                GreatPeople {
                    class: crate::culture::Class::Engineer,
                    points: 200,
                },
            ],
            grants: vec![],
        },
    ]
}
pub fn wonder_rules() -> &'static [WonderRule] {
    static RULES: std::sync::OnceLock<Vec<WonderRule>> = std::sync::OnceLock::new();
    RULES.get_or_init(build_wonder_rules)
}
pub fn wonder_rule(key: &str) -> Option<WonderRule> {
    wonder_rules().iter().find(|r| r.key == key).cloned()
}
pub(super) fn install(rules: &mut Ruleset) {
    for w in wonder_rules() {
        // Religion and Great People own these complete definitions and specialized effects.
        if matches!(
            w.key,
            "stonehenge"
                | "mahabodhi_temple"
                | "hagia_sophia"
                | "meenakshi_temple"
                | "mausoleum_at_halicarnassus"
        ) {
            continue;
        }
        rules.wonders.insert(
            w.key.into(),
            WonderDef {
                name: w.name.into(),
                cost: w.cost,
                requirements: Requirements {
                    technology: w.technology.map(Into::into),
                    civic: w.civic.map(Into::into),
                    resource: None,
                },
                yields: w.yields,
                housing: w.housing,
                amenities: w.amenities,
                ..WonderDef::default()
            },
        );
    }
}

/// Lakes are connected inland Coast components of at most nine tiles. Ocean edges are seas.
pub fn is_lake(game: &Game, plot: PlotId) -> bool {
    if !game
        .board
        .get(plot)
        .is_some_and(|p| p.terrain == crate::model::Terrain::Coast)
    {
        return false;
    }
    let mut seen = BTreeSet::from([plot]);
    let mut pending = vec![plot];
    while let Some(p) = pending.pop() {
        for n in game.board.neighbors(p) {
            let Some(t) = game.board.get(n) else { continue };
            if t.terrain == crate::model::Terrain::Ocean {
                return false;
            }
            if t.terrain == crate::model::Terrain::Coast && seen.insert(n) {
                if seen.len() > 9 {
                    return false;
                }
                pending.push(n)
            }
        }
    }
    true
}
pub fn wonder_allowed(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: &str,
    plot: PlotId,
) -> Result<(), String> {
    let Some(w) = wonder_rule(key) else {
        return Ok(());
    };
    let c = game.cities.get(city).ok_or("unknown wonder city")?;
    let p = game.board.get(plot).ok_or("unknown wonder tile")?;
    let adjacent = game.board.neighbors(plot);
    let district = |kind: &str| {
        adjacent.iter().any(|n| {
            if kind == "city_center" {
                *n == c.plot
            } else {
                game.board
                    .get(*n)
                    .and_then(|p| p.district)
                    .and_then(|id| game.districts.get(id))
                    .is_some_and(|d| {
                        d.city == city
                            && !d.pillaged
                            && crate::civilization::is_kind(
                                rules,
                                crate::civilization::ContentKind::District,
                                &d.kind,
                                kind,
                            )
                    })
            }
        })
    };
    let building = |kind: &str| {
        adjacent.iter().any(|n| {
            game.board
                .get(*n)
                .and_then(|p| p.district)
                .and_then(|id| game.districts.get(id))
                .is_some_and(|d| {
                    d.city == city
                        && !d.pillaged
                        && d.operating_buildings().any(|k| {
                            crate::civilization::is_kind(
                                rules,
                                crate::civilization::ContentKind::Building,
                                k,
                                kind,
                            )
                        })
                })
        })
    };
    for r in w.placement {
        let valid = match r {
            Land => !crate::query::is_water(p) && p.terrain != crate::model::Terrain::Mountain,
            Flat => !p.hills,
            Hills => p.hills,
            Water => crate::query::is_water(p),
            Coast => p.terrain == crate::model::Terrain::Coast && !is_lake(game, plot),
            Lake => is_lake(game, plot),
            Mountain => p.terrain == crate::model::Terrain::Mountain,
            AdjacentLand => adjacent.iter().any(|n| {
                game.board
                    .get(*n)
                    .is_some_and(|p| !crate::query::is_water(p))
            }),
            AdjacentCoast => adjacent.iter().any(|n| {
                game.board
                    .get(*n)
                    .is_some_and(|p| crate::query::is_water(p) && !is_lake(game, *n))
            }),
            River | AdjacentRiver => p.river,
            AdjacentMountain => adjacent.iter().any(|n| {
                game.board
                    .get(*n)
                    .is_some_and(|p| p.terrain == crate::model::Terrain::Mountain)
            }),
            AdjacentDistrict(k) => district(k),
            AdjacentBuilding(k) => building(k),
            AdjacentBuildingEither(a, b) => building(a) || building(b),
            AdjacentCapital => {
                game.players
                    .get(c.owner)
                    .is_some_and(|p| p.capital == Some(city))
                    && adjacent.contains(&c.plot)
            }
            AdjacentResource(k) => adjacent.iter().any(|n| {
                game.board
                    .get(*n)
                    .is_some_and(|p| p.resource.as_deref() == Some(k))
            }),
            AdjacentImprovement(k) => adjacent.iter().any(|n| {
                game.board
                    .get(*n)
                    .and_then(|p| p.improvement.as_ref())
                    .is_some_and(|i| i.kind == k && !i.pillaged)
            }),
            Feature(f) => p.feature == Some(f),
            FeatureEither(a, b) => p.feature == Some(a) || p.feature == Some(b),
            Terrain(t) => p.terrain == t,
            GrasslandOrPlains => matches!(
                p.terrain,
                crate::model::Terrain::Grassland | crate::model::Terrain::Plains
            ),
            TundraOrSnow => matches!(
                p.terrain,
                crate::model::Terrain::Tundra | crate::model::Terrain::Snow
            ),
            NotTundraSnow => !matches!(
                p.terrain,
                crate::model::Terrain::Tundra | crate::model::Terrain::Snow
            ),
            ContinentDifferent => {
                crate::geography::continent(game, plot)
                    != crate::geography::original_capital_continent(game, c.owner)
            }
            AdjacentTwoHarbors => {
                adjacent
                    .iter()
                    .filter(|n| {
                        game.board
                            .get(**n)
                            .and_then(|p| p.district)
                            .and_then(|id| game.districts.get(id))
                            .is_some_and(|d| d.kind == "harbor")
                    })
                    .count()
                    >= 2
            }
            Bridge => {
                let h = game.board.hex(plot).unwrap();
                (0..3).any(|i| {
                    let a = game.board.id_at(h.neighbor(i));
                    let b = game.board.id_at(h.neighbor(i + 3));
                    a.zip(b).is_some_and(|(a, b)| {
                        !crate::query::is_water(game.board.get(a).unwrap())
                            && !crate::query::is_water(game.board.get(b).unwrap())
                            && (1..3).any(|j| {
                                game.board.id_at(h.neighbor((i + j) % 6)).is_some_and(|n| {
                                    crate::query::is_water(game.board.get(n).unwrap())
                                })
                            })
                            && (4..6).any(|j| {
                                game.board.id_at(h.neighbor((i + j) % 6)).is_some_and(|n| {
                                    crate::query::is_water(game.board.get(n).unwrap())
                                })
                            })
                    })
                })
            }
            Canal => {
                let h = game.board.hex(plot).unwrap();
                (0..3).any(|i| {
                    game.board
                        .id_at(h.neighbor(i))
                        .zip(game.board.id_at(h.neighbor(i + 3)))
                        .is_some_and(|(a, b)| {
                            let end = |n| {
                                game.board.get(n).is_some_and(|p| {
                                    crate::query::is_water(p)
                                        || p.city.is_some()
                                        || p.district
                                            .and_then(|d| game.districts.get(d))
                                            .is_some_and(|d| d.kind == "canal")
                                })
                            };
                            end(a) && end(b)
                        })
                })
            }
        };
        if !valid {
            return Err(format!("wonder {key} placement requirement {r:?} unmet"));
        }
    }
    Ok(())
}
