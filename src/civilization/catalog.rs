//! Broad official identity catalog with bounded, public-documentation-based mechanics.
//! Unmodeled traits are data, never substituted with an unrelated generic bonus.
use crate::model::ResourceKind;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::{
    civilization::{
        Ability, CivilizationDef, ContentKind, LeaderDef, UniqueContent, UniqueDistrict,
    },
    model::{Feature, Terrain},
    modifier::{
        Condition, Effect, Modifier, Operation, RecipientCondition, RecipientKind, Rule, Target,
        Value,
    },
    rules::*,
    yields::Yields,
};
mod start_biases;

fn y(food: i32, production: i32, gold: i32, science: i32, culture: i32, faith: i32) -> Yields {
    Yields {
        food: food * 100,
        production: production * 100,
        gold: gold * 100,
        science: science * 100,
        culture: culture * 100,
        faith: faith * 100,
    }
}
fn opt(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_owned())
}
fn req(tech: &str, civic: &str) -> Requirements {
    Requirements {
        technology: opt(tech),
        civic: opt(civic),
        resource: None,
    }
}
/// Install all 50 official civilizations, leaders/personas and their unique content.
///
/// Required ordinary unit templates must already be installed. Unique readiness
/// is explicitly set or cleared; other cloned fields keep their existing rules.
/// Call this stock assembly operation before customizing final definitions.
///
/// # Panics
/// Panics if a required unique-unit template is missing.
pub fn register(r: &mut Ruleset) {
    for (id, name, leader, unsupported) in [
        (
            "america",
            "America",
            "teddy_roosevelt",
            "Founding Fathers: diplomatic policy slots converted to wildcard; diplomatic favor from wildcard slots",
        ),
        (
            "arabia",
            "Arabia",
            "saladin",
            "The Last Prophet: free last Prophet; science from foreign followers",
        ),
        (
            "australia",
            "Australia",
            "john_curtin",
            "Land Down Under: coastal housing, pasture culture bombs, appeal-based district yields",
        ),
        (
            "aztec",
            "Aztec",
            "montezuma",
            "Legend of the Five Suns: Builder charges rush districts",
        ),
        (
            "babylon",
            "Babylon",
            "hammurabi",
            "Enuma Anu Enlil: Eurekas complete technologies; reduced science",
        ),
        (
            "brazil",
            "Brazil",
            "pedro_ii",
            "Amazon: rainforest adjacency and appeal; great-person refunds",
        ),
        (
            "byzantium",
            "Byzantium",
            "basil_ii",
            "Taxis: holy-city combat bonuses, religion spread on kills, Prophet points",
        ),
        (
            "canada",
            "Canada",
            "wilfrid_laurier",
            "Four Faces of Peace: surprise-war restrictions; diplomatic favor and competition bonuses",
        ),
        (
            "china",
            "China",
            "qin_shi_huang",
            "Dynastic Cycle: stronger Eurekas and Inspirations; wonder-triggered boosts",
        ),
        (
            "cree",
            "Cree",
            "poundmaker",
            "Nihithaw: trade capacity and Trader at Pottery; trader tile acquisition",
        ),
        (
            "egypt",
            "Egypt",
            "cleopatra",
            "Iteru: river district/wonder production; flood immunity",
        ),
        (
            "england",
            "England",
            "victoria",
            "Workshop of the World: resource accumulation, engineer charges/production, powered building yields",
        ),
        (
            "ethiopia",
            "Ethiopia",
            "menelik_ii",
            "Aksumite Legacy: resource faith, international trade faith and faith archaeology",
        ),
        (
            "france",
            "France",
            "catherine_de_medici",
            "Grand Tour: medieval/renaissance/industrial wonder production and doubled wonder tourism",
        ),
        (
            "gaul",
            "Gaul",
            "ambiorix",
            "Hallstatt Culture: mine culture and culture bombs; district placement and adjacency changes",
        ),
        (
            "georgia",
            "Georgia",
            "tamar",
            "Strength in Unity: era dedication effects and defensive building production",
        ),
        (
            "germany",
            "Germany",
            "frederick_barbarossa",
            "Free Imperial Cities: one extra specialty district per city",
        ),
        (
            "gran_colombia",
            "Gran Colombia",
            "simon_bolivar",
            "Ejercito Patriota: extra movement; promotions do not end movement",
        ),
        (
            "greece",
            "Greece",
            "pericles",
            "Plato's Republic: extra wildcard policy slot",
        ),
        (
            "hungary",
            "Hungary",
            "matthias_corvinus",
            "Pearl of the Danube: district/building production across rivers",
        ),
        (
            "inca",
            "Inca",
            "pachacuti",
            "Mit'a: mountain working and mountain yields; terrace-farm interactions",
        ),
        (
            "india",
            "India",
            "gandhi",
            "Dharma: follower beliefs from all religions, missionary charges, trade religion spread, religious amenities",
        ),
        (
            "indonesia",
            "Indonesia",
            "gitarja",
            "Great Nusantara: coastal adjacency and coastal Entertainment Complex amenities",
        ),
        (
            "japan",
            "Japan",
            "hojo_tokimune",
            "Meiji Restoration: major district adjacency",
        ),
        (
            "khmer",
            "Khmer",
            "jayavarman_vii",
            "Grand Barays: river Holy Site yields/housing and Aqueduct amenities/faith",
        ),
        (
            "kongo",
            "Kongo",
            "mvemba_a_nzinga",
            "Nkisi: relic/artifact/sculpture yields, Great Person points and extra Palace slots",
        ),
        (
            "korea",
            "Korea",
            "seondeok",
            "Three Kingdoms: mine science and farm food beside Seowon",
        ),
        (
            "macedon",
            "Macedon",
            "alexander",
            "Hellenistic Fusion: conquest Eurekas/Inspirations and wonder-city healing",
        ),
        (
            "mali",
            "Mali",
            "mansa_musa",
            "Songs of the Jeli: desert city-center food/faith, mine gold/production exchange and reduced unit/building production",
        ),
        (
            "maori",
            "Maori",
            "kupe",
            "Mana: ocean embarkation, fishing boats, unimproved woods/rainforest yields, harvesting restrictions",
        ),
        (
            "mapuche",
            "Mapuche",
            "lautaro",
            "Toqui: Governor yields/experience/loyalty and combat against Golden Ages",
        ),
        (
            "maya",
            "Maya",
            "lady_six_sky",
            "Mayab: farm housing/gold; luxury adjacency amenities; freshwater/coastal housing changes",
        ),
        (
            "mongolia",
            "Mongolia",
            "genghis_khan",
            "Ortoo: trading posts, visibility and diplomatic visibility combat bonus",
        ),
        (
            "netherlands",
            "Netherlands",
            "wilhelmina",
            "Grote Rivieren: river Campus/Theater/Industrial adjacency, Harbor culture bomb and flood-defense production",
        ),
        (
            "norway",
            "Norway",
            "harald_hardrada",
            "Knarr: early ocean access, embarkation costs, neutral-territory naval healing",
        ),
        (
            "nubia",
            "Nubia",
            "amanitore",
            "Ta-Seti: ranged production/experience and mine resource yields",
        ),
        (
            "ottoman",
            "Ottoman",
            "suleiman",
            "Great Turkish Bombard: siege production/strength, conquest population/amenities/loyalty",
        ),
        (
            "persia",
            "Persia",
            "cyrus",
            "Satrapies: extra route capacity at Political Philosophy, domestic trade yields, road upgrades",
        ),
        (
            "phoenicia",
            "Phoenicia",
            "dido",
            "Mediterranean Colonies: Writing Eureka; coastal same-continent loyalty; Settler embarkation",
        ),
        (
            "poland",
            "Poland",
            "jadwiga",
            "Golden Liberty: culture bombs from Encampments/forts; military-to-wildcard slot",
        ),
        (
            "portugal",
            "Portugal",
            "joao_iii",
            "Casa da India: enhanced international routes, coastal destination restrictions and trader embarkation",
        ),
        (
            "rome",
            "Rome",
            "trajan",
            "All Roads Lead to Rome: free roads/trading posts and domestic route gold",
        ),
        (
            "russia",
            "Russia",
            "peter",
            "Mother Russia: extra founded territory; tundra yields; blizzard immunity and enemy damage",
        ),
        (
            "scotland",
            "Scotland",
            "robert_the_bruce",
            "Scottish Enlightenment: happy/ecstatic yields and Great Person points",
        ),
        (
            "scythia",
            "Scythia",
            "tomyris",
            "People of the Steppe: double light cavalry and Saka Horse Archer production",
        ),
        (
            "spain",
            "Spain",
            "philip_ii",
            "Treasure Fleet: early fleets/armadas; trade yields, continent bonuses and colonial Builder/district bonuses",
        ),
        (
            "sumeria",
            "Sumeria",
            "gilgamesh",
            "Epic Quest: tribal-village rewards from outposts; discounted levies",
        ),
        (
            "sweden",
            "Sweden",
            "kristina",
            "Nobel Prize: Great Person favor, university/factory points and Nobel competitions",
        ),
        (
            "vietnam",
            "Vietnam",
            "ba_trieu",
            "Nine Dragon River Delta: district feature restrictions and building terrain yields; early woods planting",
        ),
        (
            "zulu",
            "Zulu",
            "shaka",
            "Isibongo: garrison loyalty and conquest corps/army upgrades",
        ),
    ] {
        r.civilizations.insert(
            id.into(),
            CivilizationDef {
                name: name.into(),
                default_leader: leader.into(),
                start_biases: start_biases::civilization(id),
                unsupported: vec![unsupported.into()],
                ..CivilizationDef::default()
            },
        );
    }
    for (id, name, civs, unsupported) in [
        (
            "teddy_roosevelt",
            "Teddy Roosevelt (Bull Moose)",
            "america",
            "Antiquities and Parks: appeal-dependent science/culture and National Park appeal",
        ),
        (
            "rough_rider_teddy",
            "Teddy Roosevelt (Rough Rider)",
            "america",
            "Roosevelt Corollary: home-continent strength, envoys and Rough Rider",
        ),
        (
            "abraham_lincoln",
            "Abraham Lincoln",
            "america",
            "Emancipation Proclamation: Industrial Zone loyalty and free melee units; plantation loyalty penalty",
        ),
        (
            "saladin",
            "Saladin (Vizier)",
            "arabia",
            "Righteousness of the Faith: discounted worship buildings and their city yield bonuses",
        ),
        (
            "sultan_saladin",
            "Saladin (Sultan)",
            "arabia",
            "The Victorious: doubled flanking/support bonuses",
        ),
        (
            "john_curtin",
            "John Curtin",
            "australia",
            "Citadel of Civilization: temporary production after war declaration or liberation",
        ),
        (
            "montezuma",
            "Montezuma",
            "aztec",
            "Gifts for the Tlatoani: luxury amenities and combat strength",
        ),
        (
            "hammurabi",
            "Hammurabi",
            "babylon",
            "Ninu Ilu Sirum: first district buildings and first district envoy",
        ),
        (
            "pedro_ii",
            "Pedro II",
            "brazil",
            "Magnanimous: Great Person point refund",
        ),
        (
            "basil_ii",
            "Basil II",
            "byzantium",
            "Porphyrogennetos: cavalry wall damage and Tagma",
        ),
        (
            "theodora",
            "Theodora",
            "byzantium",
            "Metanoia: Holy Site culture, farms and Hippodrome/Holy Site faith adjacency",
        ),
        (
            "wilfrid_laurier",
            "Wilfrid Laurier",
            "canada",
            "The Last Best West: tundra/snow improvements, yields and tile purchase discounts",
        ),
        (
            "qin_shi_huang",
            "Qin Shi Huang (Mandate of Heaven)",
            "china",
            "The First Emperor: extra Builder charge and ancient/classical wonder rush",
        ),
        (
            "qin_unifier",
            "Qin Shi Huang (Unifier)",
            "china",
            "Thirty-Six Stratagems: convert adjacent barbarians by sacrificing melee units",
        ),
        (
            "kublai_khan",
            "Kublai Khan",
            "china,mongolia",
            "Gerege: economic policy slot; first foreign trading-post Eureka/Inspirations",
        ),
        (
            "yongle",
            "Yongle",
            "china",
            "Lijia: food/faith/gold conversion projects and population-based yields",
        ),
        (
            "wu_zetian",
            "Wu Zetian",
            "china",
            "Manual of Entrapment: spy level, free spy and successful-mission science/culture",
        ),
        (
            "poundmaker",
            "Poundmaker",
            "cree",
            "Favorable Terms: alliance visibility and trade yields from camps/pastures",
        ),
        (
            "cleopatra",
            "Cleopatra (Egyptian)",
            "egypt",
            "Mediterranean's Bride: international gold; partner trade food/gold and alliance points",
        ),
        (
            "ptolemaic_cleopatra",
            "Cleopatra (Ptolemaic)",
            "egypt",
            "Arrival of Hapi: floodplain resource food/culture and appeal",
        ),
        (
            "ramses_ii",
            "Ramses II",
            "egypt",
            "Abu Simbel: culture from completed buildings and wonders",
        ),
        (
            "victoria",
            "Victoria (Age of Empire)",
            "england",
            "Pax Britannica: off-continent first-city units/capacity and Royal Navy Dockyard units",
        ),
        (
            "victoria_steam",
            "Victoria (Age of Steam)",
            "england",
            "Age of Steam: Industrial Zone building production and strategic-resource production",
        ),
        (
            "elizabeth_i",
            "Elizabeth I",
            "england",
            "Drake's Legacy: Admiral route capacity, city-state trade gold and privateer pillage yields",
        ),
        (
            "eleanor",
            "Eleanor of Aquitaine",
            "england,france",
            "Court of Love: Great Work loyalty pressure and peaceful city transfers",
        ),
        (
            "menelik_ii",
            "Menelik II",
            "ethiopia",
            "Council of Ministers: hills city faith conversion to science/culture and hills combat",
        ),
        (
            "catherine_de_medici",
            "Catherine de Medici (Black Queen)",
            "france",
            "Catherine's Flying Squadron: diplomatic visibility and spy bonuses",
        ),
        (
            "magnificent_catherine",
            "Catherine de Medici (Magnificence)",
            "france",
            "Catherine's Magnificences: luxury culture and Court Festival project",
        ),
        (
            "ambiorix",
            "Ambiorix",
            "gaul",
            "King of the Eburones: culture from unit training and adjacent-unit combat strength",
        ),
        (
            "tamar",
            "Tamar",
            "georgia",
            "Glory of the World, Kingdom and Faith: combat-kill faith and double religious city-state envoys",
        ),
        (
            "frederick_barbarossa",
            "Frederick Barbarossa",
            "germany",
            "Holy Roman Emperor: military policy slot and city-state combat",
        ),
        (
            "ludwig_ii",
            "Ludwig II",
            "germany",
            "Swan King: unfinished wonder culture and early culture-adjacency tourism",
        ),
        (
            "simon_bolivar",
            "Simon Bolivar",
            "gran_colombia",
            "Campana Admirable: Comandante General each era",
        ),
        (
            "pericles",
            "Pericles",
            "greece",
            "Surrounded by Glory: culture per suzerained city-state",
        ),
        (
            "gorgo",
            "Gorgo",
            "greece",
            "Thermopylae: culture from kills and military-policy combat strength",
        ),
        (
            "matthias_corvinus",
            "Matthias Corvinus",
            "hungary",
            "Raven King: levy movement/strength/upgrades/envoys and Black Army",
        ),
        (
            "pachacuti",
            "Pachacuti",
            "inca",
            "Qhapaq Nan: mountain domestic-route food and mountain tunnels",
        ),
        (
            "gandhi",
            "Gandhi",
            "india",
            "Satyagraha: faith from peaceful religious civilizations and enemy war weariness",
        ),
        (
            "chandragupta",
            "Chandragupta",
            "india",
            "Arthashastra: early territorial wars and temporary combat/movement",
        ),
        (
            "gitarja",
            "Gitarja",
            "indonesia",
            "Exalted Goddess of the Three Worlds: naval faith purchase and religious embarkation; coastal capital faith",
        ),
        (
            "hojo_tokimune",
            "Hojo Tokimune",
            "japan",
            "Divine Wind: coastal combat, Encampment/Holy Site/Theater production, hurricane effects",
        ),
        (
            "tokugawa",
            "Tokugawa",
            "japan",
            "Bakuhan: domestic trade yields, international penalties, isolation tourism and capital loyalty",
        ),
        (
            "jayavarman_vii",
            "Jayavarman VII",
            "khmer",
            "Monasteries of the King: Holy Site food/housing; river food and culture bombs",
        ),
        (
            "mvemba_a_nzinga",
            "Mvemba a Nzinga",
            "kongo",
            "Religious Convert: religion restrictions, majority religion beliefs and free Apostles",
        ),
        (
            "nzinga_mbande",
            "Nzinga Mbande",
            "kongo",
            "Queen of Ndongo and Matamba: home-continent yields and other-continent penalty",
        ),
        (
            "seondeok",
            "Seondeok",
            "korea",
            "Hwarang: Governor promotion science/culture",
        ),
        (
            "sejong",
            "Sejong",
            "korea",
            "Hangul: culture upon first technology of each era",
        ),
        (
            "alexander",
            "Alexander",
            "macedon",
            "To the World's End: no war weariness, military science and Hetairoi",
        ),
        (
            "mansa_musa",
            "Mansa Musa",
            "mali",
            "Sahel Merchants: international trade desert gold and Golden Age route capacity",
        ),
        (
            "sundiata_keita",
            "Sundiata Keita",
            "mali",
            "Sogolon: gold Great Person discounts and writing gold/production",
        ),
        (
            "kupe",
            "Kupe",
            "maori",
            "Kupe's Voyage: ocean start yields, founding population/Builder/Palace housing and amenities",
        ),
        (
            "lautaro",
            "Lautaro",
            "mapuche",
            "Swift Hawk: combat-kill loyalty damage and free-city combat bonus",
        ),
        (
            "lady_six_sky",
            "Lady Six Sky",
            "maya",
            "Ix Mutal Ajaw: nearby noncapital yield/combat/Builder bonuses and distant-city penalties",
        ),
        (
            "genghis_khan",
            "Genghis Khan",
            "mongolia",
            "Mongol Horde: cavalry combat strength and capture",
        ),
        (
            "wilhelmina",
            "Wilhelmina",
            "netherlands",
            "Radio Oranje: domestic route loyalty and international route culture",
        ),
        (
            "harald_hardrada",
            "Harald Hardrada (Konge)",
            "norway",
            "Thunderbolt of the North: naval melee production, coastal raids and Viking Longship",
        ),
        (
            "varangian_harald",
            "Harald Hardrada (Varangian)",
            "norway",
            "Varangian Guard: discounted levies and levy-kill yields",
        ),
        (
            "amanitore",
            "Amanitore",
            "nubia",
            "Kandake of Meroe: district production, stronger beside Nubian Pyramid",
        ),
        (
            "suleiman",
            "Suleiman (Kanuni)",
            "ottoman",
            "Grand Vizier: Ibrahim Governor and Janissary",
        ),
        (
            "suleiman_muhtesem",
            "Suleiman (Muhtesem)",
            "ottoman",
            "The Magnificent: Golden Age science/culture and non-Golden combat bonus",
        ),
        (
            "cyrus",
            "Cyrus",
            "persia",
            "Fall of Babylon: surprise-war movement and occupation rules",
        ),
        (
            "nader_shah",
            "Nader Shah",
            "persia",
            "Sword of Persia: full-health combat and conquered-city domestic route yields",
        ),
        (
            "dido",
            "Dido",
            "phoenicia",
            "Founder of Carthage: capital relocation, Government Plaza capacity and Cothon Settlers",
        ),
        (
            "jadwiga",
            "Jadwiga",
            "poland",
            "Lithuanian Union: culture-bomb conversion, Holy Site adjacency and relic yields",
        ),
        (
            "joao_iii",
            "Joao III",
            "portugal",
            "Porta do Cerco: sight, city-state open borders and meet-civilization trade capacity",
        ),
        (
            "trajan",
            "Trajan",
            "rome",
            "Trajan's Column: free city-center building when founding",
        ),
        (
            "julius_caesar",
            "Julius Caesar",
            "rome",
            "Veni, Vidi, Vici: city/outpost gold, barbarian experience and combat",
        ),
        (
            "peter",
            "Peter",
            "russia",
            "The Grand Embassy: trade science/culture from more advanced civilizations",
        ),
        (
            "robert_the_bruce",
            "Robert the Bruce",
            "scotland",
            "Bannockburn: liberation-war timing and temporary production/movement",
        ),
        (
            "tomyris",
            "Tomyris",
            "scythia",
            "Killer of Cyrus: combat against wounded units and kill healing",
        ),
        (
            "philip_ii",
            "Philip II",
            "spain",
            "El Escorial: Inquisitor charges, inquisition strength and combat against other religions",
        ),
        (
            "gilgamesh",
            "Gilgamesh",
            "sumeria",
            "Adventures of Enkidu: joint war rules, alliance experience and shared pillage rewards",
        ),
        (
            "kristina",
            "Kristina",
            "sweden",
            "Minerva of the North: automatic theming and Queen's Bibliotheque",
        ),
        (
            "ba_trieu",
            "Ba Trieu",
            "vietnam",
            "Drive Out the Aggressors: feature combat/movement doubled in own territory",
        ),
        (
            "shaka",
            "Shaka",
            "zulu",
            "Amabutho: earlier corps/armies and stronger formations",
        ),
    ] {
        r.leaders.insert(
            id.into(),
            LeaderDef {
                name: name.into(),
                civilizations: civs.split(',').map(str::to_owned).collect(),
                unsupported: vec![unsupported.into()],
                ..LeaderDef::default()
            },
        );
    }
    install_traits(r);
    install_units(r);
    install_infrastructure(r);
    install_generated_content(r);
    crate::civilization::traits::install(r);
    // Remove catalog-era blanket gaps now covered by ordinary Spain consumers.
    // Retain concrete public-source/profile uncertainties rather than claiming native parity.
    if let Some(spain) = r.civilizations.get_mut("spain") {
        spain.unsupported.retain(|gap| {
            !gap.starts_with("Treasure Fleet:")
                && !gap.starts_with("Unique unit base statistics and availability")
                && !gap.starts_with("Unique infrastructure beyond explicitly registered")
        });
        spain.unsupported.extend([
            "Spain uses shared approximate trade, combat, religion and turn kernels; native equivalence is unsupported".into(),
            "Conquistador nearby religious support uses a same-owner profile; allied/enemy eligibility is not established by the public sources".into(),
            "Public descriptions leave the Treasure Fleet capture Builder's repeat eligibility and the diplomatic consequences of Conquistador military conversion uncertain".into(),
        ]);
    }
}

fn install_traits(r: &mut Ruleset) {
    use Ability::*;
    for (civ, abilities) in [
        (
            "china",
            vec![ResearchBoostPercent {
                technology: 50,
                civic: 50,
            }],
        ),
        (
            "india",
            vec![UnitCharges {
                unit: "missionary".into(),
                extra: 2,
            }],
        ),
        (
            "persia",
            vec![TradeYields {
                international: false,
                yields: y(0, 0, 2, 0, 1, 0),
            }],
        ),
        (
            "russia",
            vec![
                FoundingExtraTiles(5),
                TerrainYields {
                    terrain: Terrain::Tundra,
                    yields: y(0, 1, 0, 0, 0, 1),
                },
            ],
        ),
        (
            "nubia",
            vec![UnitClassProduction {
                class: UnitClass::Ranged,
                percent: 30,
            }],
        ),
    ] {
        r.civilizations.get_mut(civ).unwrap().abilities = abilities;
    }
    for (civ, abilities) in [
        (
            "gaul",
            vec![ImprovementYields {
                improvement: ImprovementKind::Mine,
                yields: y(0, 0, 0, 0, 1, 0),
            }],
        ),
        (
            "maya",
            vec![ImprovementYields {
                improvement: ImprovementKind::Farm,
                yields: y(0, 0, 1, 0, 0, 0),
            }],
        ),
        (
            "maori",
            vec![ImprovementYields {
                improvement: ImprovementKind::FishingBoats,
                yields: y(1, 0, 0, 0, 0, 0),
            }],
        ),
        (
            "spain",
            vec![
                TradeYields {
                    international: false,
                    yields: y(0, 1, 3, 0, 0, 2),
                },
                TradeYields {
                    international: true,
                    yields: y(0, 1, 3, 0, 0, 2),
                },
            ],
        ),
        (
            "ottoman",
            vec![UnitClassProduction {
                class: UnitClass::Siege,
                percent: 50,
            }],
        ),
    ] {
        r.civilizations.get_mut(civ).unwrap().abilities = abilities;
    }
    for (leader, abilities) in [
        (
            "qin_shi_huang",
            vec![UnitCharges {
                unit: "builder".into(),
                extra: 1,
            }],
        ),
        (
            "trajan",
            vec![FoundingBuilding {
                building: BuildingKind::Monument,
                capital_only: false,
            }],
        ),
        (
            "gorgo",
            vec![KillYields {
                per_strength: y(0, 0, 0, 0, 50, 0),
            }],
        ),
        (
            "tamar",
            vec![KillYields {
                per_strength: y(0, 0, 0, 0, 0, 50),
            }],
        ),
        (
            "cleopatra",
            vec![TradeYields {
                international: true,
                yields: y(0, 0, 4, 0, 0, 0),
            }],
        ),
        (
            "wilhelmina",
            vec![TradeYields {
                international: true,
                yields: y(0, 0, 0, 0, 2, 0),
            }],
        ),
        (
            "harald_hardrada",
            vec![UnitClassProduction {
                class: UnitClass::NavalMelee,
                percent: 50,
            }],
        ),
        (
            "amanitore",
            vec![DistrictProduction {
                district: None,
                percent: 20,
            }],
        ),
        (
            "hojo_tokimune",
            vec![
                DistrictProduction {
                    district: Some(DistrictKind::Encampment),
                    percent: 100,
                },
                DistrictProduction {
                    district: Some(DistrictKind::HolySite),
                    percent: 100,
                },
                DistrictProduction {
                    district: Some(DistrictKind::TheaterSquare),
                    percent: 100,
                },
            ],
        ),
    ] {
        r.leaders.get_mut(leader).unwrap().abilities = abilities;
    }
    // This is the official unconditional +1 movement portion; promotion behavior
    // is explicitly unsupported, rather than approximated as a second bonus.
    r.civilizations
        .get_mut("gran_colombia")
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Unit,
            condition: Condition::Always,
            effect: Effect::Movement(1),
        });
    r.leaders.get_mut("genghis_khan").unwrap().modifiers.extend(
        ["light_cavalry", "heavy_cavalry"]
            .into_iter()
            .map(|class| Modifier {
                target: Target::Unit,
                condition: Condition::UnitClass(class.into()),
                effect: Effect::CombatStrength(3),
            }),
    );
    for (id, gap) in [
        (
            "china",
            "Dynastic Cycle: wonder completion Eureka/Inspirations unsupported",
        ),
        (
            "india",
            "Dharma uses simulator follower allocation and trade pressure. Warrior Monk purchases require a city majority.",
        ),
        (
            "persia",
            "Satrapies: additional route capacity and road upgrades unsupported",
        ),
        (
            "russia",
            "Mother Russia: Blizzard immunity/enemy damage unsupported; founding tile selection uses simulator ordering",
        ),
        (
            "nubia",
            "Ta-Seti: ranged experience and resource-specific mine yields unsupported",
        ),
        (
            "gran_colombia",
            "Ejercito Patriota: promotions without ending movement unsupported",
        ),
        (
            "gaul",
            "Hallstatt Culture: mine culture bombs, adjacency changes and district placement restrictions unsupported",
        ),
        (
            "maya",
            "Mayab: farm housing/Observatory production, luxury amenities and freshwater/coast housing changes unsupported",
        ),
        (
            "maori",
            "Mana: starting technologies/ocean access and embarked movement use bounded simulator rules; unimproved feature production/scaling, resource harvest prohibition and Great Writer exclusion implemented",
        ),
        (
            "spain",
            "Treasure Fleet uses simulator trade/formation/founding kernels; native equivalence is not claimed",
        ),
        (
            "ottoman",
            "Great Turkish Bombard: siege strength and conquest population/amenity/loyalty effects unsupported",
        ),
    ] {
        r.civilizations.get_mut(id).unwrap().unsupported[0] = gap.into();
    }
    for (id, gap) in [
        (
            "qin_shi_huang",
            "The First Emperor: Builder wonder-rush action unsupported",
        ),
        (
            "gorgo",
            "Thermopylae: combat strength per military policy unsupported",
        ),
        (
            "tamar",
            "Glory of the World, Kingdom and Faith: double envoys for religious city-states unsupported",
        ),
        (
            "cleopatra",
            "Mediterranean's Bride: alliance points unsupported",
        ),
        (
            "wilhelmina",
            "Radio Oranje: domestic route loyalty unsupported",
        ),
        (
            "harald_hardrada",
            "Thunderbolt of the North: coastal raids, pillage science/culture and Longship special abilities unsupported",
        ),
        (
            "amanitore",
            "Kandake of Meroe: additional district production beside City Center-adjacent Nubian Pyramid unsupported",
        ),
        (
            "hojo_tokimune",
            "Divine Wind: coastal combat and Hurricane immunity/damage unsupported",
        ),
        (
            "genghis_khan",
            "Mongol Horde: cavalry capture and ranged cavalry Keshig strength bonus unsupported",
        ),
    ] {
        r.leaders.get_mut(id).unwrap().unsupported[0] = gap.into();
    }
    // Only these traits are fully covered by the bounded operation itself. Other
    // entries retain the original full trait text as an explicit coverage gap.
    r.leaders.get_mut("trajan").unwrap().unsupported=vec!["Free founding building is fixed to Monument (ancient-start profile only); later starting eras unsupported".into()];
}
fn unique(r: &mut Ruleset, id: &str, kind: ContentKind, civ: &str, leader: &str, base: &str) {
    r.unique_content.items.insert(
        id.into(),
        UniqueContent {
            kind,
            constructible: true,
            civilization: opt(civ),
            leader: opt(leader),
            replaces: opt(base),
        },
    );
}

// Readiness is deliberately excluded from the stats-template inheritance contract.
// Preserve the existing explicit unique bonuses and suppression for every other
// unique, including when register() receives customized ordinary templates.
// Other UnitDef fields retain their existing clone/override behavior below.
enum UniqueReadiness {
    Set(StartMovementBonus),
    Clear,
}
impl UniqueReadiness {
    fn resolve(self) -> Option<StartMovementBonus> {
        match self {
            Self::Set(bonus) => Some(bonus),
            Self::Clear => None,
        }
    }
}
fn unique_readiness(id: &str) -> UniqueReadiness {
    match id {
        "maryannu_chariot_archer" => UniqueReadiness::Set(StartMovementBonus {
            condition: crate::rules::StartMovementCondition::OpenTerrain,
            amount: 2,
        }),
        "viking_longship" => UniqueReadiness::Set(StartMovementBonus {
            condition: crate::rules::StartMovementCondition::CoastalWaters,
            amount: 1,
        }),
        "war_cart" => UniqueReadiness::Set(StartMovementBonus {
            condition: crate::rules::StartMovementCondition::OpenTerrain,
            amount: 1,
        }),
        "berserker" => UniqueReadiness::Set(StartMovementBonus {
            condition: crate::rules::StartMovementCondition::EnemyTerritory,
            amount: 2,
        }),
        _ => UniqueReadiness::Clear,
    }
}

// Explicit base stats use the Gathering Storm-era unit roster. Installed
// capabilities and domain hooks supply the supported specialized abilities.
fn install_units(r: &mut Ruleset) {
    // id,name,civilization,leader,replacement/template,cost,moves,melee,ranged,range,tech,civic
    for (id, name, civ, leader, base, cost, moves, melee, ranged, range, tech, civic) in [
        (
            "p51_mustang",
            "P-51 Mustang",
            "america",
            "",
            "fighter",
            520,
            5,
            105,
            105,
            5,
            "advanced_flight",
            "",
        ),
        (
            "rough_rider",
            "Rough Rider",
            "",
            "rough_rider_teddy",
            "cuirassier",
            385,
            5,
            67,
            0,
            0,
            "ballistics",
            "",
        ),
        (
            "mamluk", "Mamluk", "arabia", "", "knight", 180, 4, 50, 0, 0, "stirrups", "",
        ),
        (
            "digger",
            "Digger",
            "australia",
            "",
            "infantry",
            430,
            2,
            78,
            0,
            0,
            "replaceable_parts",
            "",
        ),
        (
            "eagle_warrior",
            "Eagle Warrior",
            "aztec",
            "",
            "warrior",
            65,
            2,
            28,
            0,
            0,
            "",
            "",
        ),
        (
            "sabum_kibittum",
            "Sabum Kibittum",
            "babylon",
            "",
            "warrior",
            35,
            3,
            17,
            0,
            0,
            "",
            "",
        ),
        (
            "minas_geraes",
            "Minas Geraes",
            "brazil",
            "",
            "battleship",
            430,
            5,
            70,
            80,
            3,
            "",
            "nationalism",
        ),
        (
            "dromon",
            "Dromon",
            "byzantium",
            "",
            "quadrireme",
            120,
            3,
            20,
            25,
            2,
            "shipbuilding",
            "",
        ),
        (
            "tagma",
            "Tagma",
            "",
            "basil_ii",
            "knight",
            220,
            4,
            50,
            0,
            0,
            "",
            "divine_right",
        ),
        (
            "mountie",
            "Mountie",
            "canada",
            "",
            "cavalry",
            290,
            5,
            62,
            0,
            0,
            "",
            "conservation",
        ),
        (
            "crouching_tiger",
            "Crouching Tiger",
            "china",
            "",
            "crossbowman",
            140,
            2,
            30,
            50,
            1,
            "machinery",
            "",
        ),
        (
            "okihtcitaw",
            "Okihtcitaw",
            "cree",
            "",
            "scout",
            40,
            3,
            20,
            0,
            0,
            "",
            "",
        ),
        (
            "maryannu_chariot_archer",
            "Maryannu Chariot Archer",
            "egypt",
            "",
            "heavy_chariot",
            90,
            2,
            25,
            35,
            2,
            "wheel",
            "",
        ),
        (
            "sea_dog",
            "Sea Dog",
            "england",
            "",
            "privateer",
            280,
            4,
            40,
            55,
            2,
            "",
            "mercantilism",
        ),
        (
            "redcoat",
            "Redcoat",
            "",
            "victoria",
            "line_infantry",
            360,
            2,
            70,
            0,
            0,
            "military_science",
            "",
        ),
        (
            "oromo_cavalry",
            "Oromo Cavalry",
            "ethiopia",
            "",
            "courser",
            200,
            5,
            46,
            0,
            0,
            "castles",
            "",
        ),
        (
            "garde_imperiale",
            "Garde Imperiale",
            "france",
            "",
            "line_infantry",
            360,
            2,
            70,
            0,
            0,
            "military_science",
            "",
        ),
        (
            "gaesatae", "Gaesatae", "gaul", "", "warrior", 60, 2, 20, 0, 0, "", "",
        ),
        (
            "khevsur",
            "Khevsur",
            "georgia",
            "",
            "man_at_arms",
            160,
            2,
            48,
            0,
            0,
            "military_tactics",
            "",
        ),
        (
            "u_boat",
            "U-Boat",
            "germany",
            "",
            "submarine",
            430,
            3,
            65,
            75,
            2,
            "electricity",
            "",
        ),
        (
            "llanero",
            "Llanero",
            "gran_colombia",
            "",
            "cavalry",
            330,
            5,
            62,
            0,
            0,
            "military_science",
            "",
        ),
        (
            "hoplite",
            "Hoplite",
            "greece",
            "",
            "spearman",
            65,
            2,
            28,
            0,
            0,
            "bronze_working",
            "",
        ),
        (
            "black_army",
            "Black Army",
            "",
            "matthias_corvinus",
            "courser",
            205,
            5,
            49,
            0,
            0,
            "castles",
            "",
        ),
        (
            "huszar",
            "Huszar",
            "hungary",
            "",
            "cavalry",
            335,
            5,
            65,
            0,
            0,
            "military_science",
            "",
        ),
        (
            "warakaq",
            "Warak'aq",
            "inca",
            "",
            "skirmisher",
            165,
            3,
            20,
            40,
            1,
            "machinery",
            "",
        ),
        (
            "varu",
            "Varu",
            "india",
            "",
            "horseman",
            120,
            2,
            40,
            0,
            0,
            "horseback_riding",
            "",
        ),
        (
            "jong",
            "Jong",
            "indonesia",
            "",
            "frigate",
            300,
            5,
            45,
            55,
            2,
            "",
            "mercenaries",
        ),
        (
            "samurai",
            "Samurai",
            "japan",
            "",
            "man_at_arms",
            160,
            2,
            48,
            0,
            0,
            "",
            "feudalism",
        ),
        (
            "domrey",
            "Domrey",
            "khmer",
            "",
            "trebuchet",
            200,
            2,
            40,
            50,
            2,
            "military_engineering",
            "",
        ),
        (
            "ngao_mbeba",
            "Ngao Mbeba",
            "kongo",
            "",
            "swordsman",
            110,
            2,
            38,
            0,
            0,
            "iron_working",
            "",
        ),
        (
            "hwacha",
            "Hwacha",
            "korea",
            "",
            "field_cannon",
            250,
            2,
            45,
            60,
            2,
            "gunpowder",
            "",
        ),
        (
            "hetairoi",
            "Hetairoi",
            "",
            "alexander",
            "horseman",
            100,
            4,
            36,
            0,
            0,
            "horseback_riding",
            "",
        ),
        (
            "hypaspist",
            "Hypaspist",
            "macedon",
            "",
            "swordsman",
            100,
            2,
            38,
            0,
            0,
            "iron_working",
            "",
        ),
        (
            "mandekalu_cavalry",
            "Mandekalu Cavalry",
            "mali",
            "",
            "knight",
            220,
            4,
            55,
            0,
            0,
            "stirrups",
            "",
        ),
        (
            "toa",
            "Toa",
            "maori",
            "",
            "swordsman",
            120,
            2,
            38,
            0,
            0,
            "construction",
            "",
        ),
        (
            "malon_raider",
            "Malon Raider",
            "mapuche",
            "",
            "cavalry",
            250,
            4,
            55,
            0,
            0,
            "gunpowder",
            "",
        ),
        (
            "hulche", "Hul'che", "maya", "", "archer", 60, 2, 15, 28, 2, "archery", "",
        ),
        (
            "keshig",
            "Keshig",
            "mongolia",
            "",
            "crossbowman",
            180,
            4,
            30,
            40,
            2,
            "stirrups",
            "",
        ),
        (
            "de_zeven_provincien",
            "De Zeven Provincien",
            "netherlands",
            "",
            "frigate",
            280,
            4,
            50,
            60,
            2,
            "square_rigging",
            "",
        ),
        (
            "berserker",
            "Berserker",
            "norway",
            "",
            "man_at_arms",
            160,
            2,
            48,
            0,
            0,
            "military_tactics",
            "",
        ),
        (
            "viking_longship",
            "Viking Longship",
            "",
            "harald_hardrada",
            "galley",
            65,
            3,
            35,
            0,
            0,
            "sailing",
            "",
        ),
        (
            "pitati_archer",
            "Pitati Archer",
            "nubia",
            "",
            "archer",
            70,
            3,
            17,
            30,
            2,
            "archery",
            "",
        ),
        (
            "janissary",
            "Janissary",
            "",
            "suleiman",
            "musketman",
            120,
            2,
            60,
            0,
            0,
            "gunpowder",
            "",
        ),
        (
            "barbary_corsair",
            "Barbary Corsair",
            "ottoman",
            "",
            "privateer",
            240,
            4,
            40,
            50,
            2,
            "",
            "medieval_faires",
        ),
        (
            "immortal",
            "Immortal",
            "persia",
            "",
            "swordsman",
            100,
            2,
            35,
            25,
            2,
            "iron_working",
            "",
        ),
        (
            "bireme",
            "Bireme",
            "phoenicia",
            "",
            "galley",
            65,
            4,
            35,
            0,
            0,
            "sailing",
            "",
        ),
        (
            "winged_hussar",
            "Winged Hussar",
            "poland",
            "",
            "cuirassier",
            330,
            4,
            64,
            0,
            0,
            "",
            "mercantilism",
        ),
        (
            "nau",
            "Nau",
            "portugal",
            "",
            "caravel",
            240,
            4,
            55,
            0,
            0,
            "cartography",
            "",
        ),
        (
            "legion",
            "Legion",
            "rome",
            "",
            "swordsman",
            110,
            2,
            40,
            0,
            0,
            "iron_working",
            "",
        ),
        (
            "cossack",
            "Cossack",
            "russia",
            "",
            "cavalry",
            340,
            5,
            67,
            0,
            0,
            "military_science",
            "",
        ),
        (
            "highlander",
            "Highlander",
            "scotland",
            "",
            "ranger",
            380,
            3,
            50,
            65,
            1,
            "rifling",
            "",
        ),
        (
            "saka_horse_archer",
            "Saka Horse Archer",
            "scythia",
            "",
            "archer",
            100,
            4,
            20,
            25,
            1,
            "horseback_riding",
            "",
        ),
        (
            "conquistador",
            "Conquistador",
            "spain",
            "",
            "musketman",
            250,
            2,
            58,
            0,
            0,
            "gunpowder",
            "",
        ),
        (
            "war_cart",
            "War-Cart",
            "sumeria",
            "",
            "heavy_chariot",
            55,
            3,
            30,
            0,
            0,
            "",
            "",
        ),
        (
            "carolean",
            "Carolean",
            "sweden",
            "",
            "pike_and_shot",
            250,
            3,
            55,
            0,
            0,
            "metal_casting",
            "",
        ),
        (
            "voi_chien",
            "Voi Chien",
            "vietnam",
            "",
            "crossbowman",
            200,
            3,
            35,
            40,
            2,
            "machinery",
            "",
        ),
        (
            "impi",
            "Impi",
            "zulu",
            "",
            "pikeman",
            125,
            2,
            45,
            0,
            0,
            "military_tactics",
            "",
        ),
    ] {
        // Non-replacement uniques retain the nearest class template only. The
        // replacement relationship itself is recorded separately below.
        let mut d = r
            .units
            .get(base)
            .unwrap_or_else(|| panic!("unique unit {id} requires template {base}"))
            .clone();
        // Template stats do not establish a unique unit's hard cutoff.
        d.obsolete_technology = None;
        d.obsolete_civic = None;
        d.name = name.into();
        d.knockback = id == "winged_hussar";
        d.cost = cost * 100;
        d.gold_cost = cost * 400;
        d.movement = moves;
        d.start_movement_bonus = unique_readiness(id).resolve();
        d.melee = melee;
        d.naval_prize_capture = id == "sea_dog";
        d.ranged = ranged;
        d.range = range;
        d.charges = match id {
            "legion" | "toa" => 1,
            "nau" | "mountie" => 2,
            _ => d.charges,
        };
        if matches!(id, "legion" | "toa" | "nau") {
            d.can_remove_improvements = true;
            d.worker = crate::rules::WorkerCapabilities {
                remove_improvements: true,
                repair: true,
                clear_features: if id == "nau" {
                    Vec::new()
                } else {
                    vec![
                        crate::model::Feature::Woods,
                        crate::model::Feature::Rainforest,
                        crate::model::Feature::Marsh,
                    ]
                },
                clean_fallout: true,
                survives_last_charge: true,
            };
        }
        if id == "sabum_kibittum" {
            d.sight = 3;
        }
        if id == "mountie" {
            d.can_create_national_park = true;
        }
        let inherited_resource = d.requirements.resource.clone();
        d.requirements = req(tech, civic);
        d.requirements.resource = inherited_resource;
        match id {
            "rough_rider" | "keshig" => d.requirements.resource = Some(ResourceKind::Horses),
            "digger"
            | "varu"
            | "toa"
            | "saka_horse_archer"
            | "mountie"
            | "war_cart"
            | "maryannu_chariot_archer"
            | "malon_raider"
            | "u_boat" => d.requirements.resource = None,
            _ => {}
        }
        d.era = r
            .technologies
            .get(tech)
            .or_else(|| r.civics.get(civic))
            .map(|d| d.era)
            .unwrap_or_default();
        if d.class == UnitClass::Siege {
            d.bombard = ranged;
            d.ranged = 0;
        }
        d.attack_modes = crate::rules::ordinary_attack_modes(d.class, d.melee, d.ranged, d.bombard);
        if id == "immortal" {
            d.attack_modes.push(crate::rules::AttackMode::Melee);
        }
        let replacement = if matches!(
            id,
            "sabum_kibittum"
                | "keshig"
                | "mountie"
                | "crouching_tiger"
                | "maryannu_chariot_archer"
                | "varu"
                | "malon_raider"
                | "war_cart"
                | "saka_horse_archer"
        ) {
            ""
        } else {
            base
        };
        // Some official unique units use a different promotion class than their
        // nearest generic template. Keep those combat classes explicit.
        match id {
            "hetairoi" => {
                d.class = UnitClass::HeavyCavalry;
                d.requirements.resource = Some(ResourceKind::Horses);
            }
            "maryannu_chariot_archer" | "saka_horse_archer" | "keshig" => {
                d.class = UnitClass::Ranged
            }
            "war_cart" => d.class = UnitClass::HeavyCavalry,
            _ => {}
        }
        d.support_aura = None;
        d.support_modifier = (id == "tagma").then(|| Rule {
            recipient: RecipientKind::Unit,
            conditions: vec![
                RecipientCondition::SameOwner,
                RecipientCondition::OtherUnit,
                RecipientCondition::UnitDomain(Domain::Land),
                RecipientCondition::WithinRadius(1),
            ],
            operations: vec![
                Operation::Add(Value::CombatStrength(4)),
                Operation::Add(Value::ReligiousStrength(4)),
            ],
        });
        d.religious_support_strength =
            (id == "conquistador").then_some(crate::rules::ReligiousSupportStrength {
                range: 1,
                strength: 10,
            });
        d.converts_captured_city = id == "conquistador";
        d.free_disembark = id == "redcoat";
        d.move_and_fire = id == "domrey";
        d.exerts_zone_of_control = id == "domrey";
        d.cavalry_training = id == "keshig";
        d.escort_mobility = matches!(id, "keshig" | "jong");
        d.escort_strength = if id == "jong" { 5 } else { 0 };
        r.units.insert(id.into(), d);
        unique(r, id, ContentKind::Unit, civ, leader, replacement);
        let owner_gap = "Unique unit base statistics and availability are modeled; special promotions, triggered abilities, exact resource costs and upgrade exceptions are unsupported";
        if !civ.is_empty() {
            let gaps = &mut r.civilizations.get_mut(civ).unwrap().unsupported;
            if !gaps.iter().any(|g| g == owner_gap) {
                gaps.push(owner_gap.into());
            }
        } else {
            r.leaders
                .get_mut(leader)
                .unwrap()
                .unsupported
                .push(owner_gap.into());
        }
    }
}

fn install_infrastructure(r: &mut Ruleset) {
    for (
        id,
        name,
        civ,
        base,
        cost,
        tech,
        civic,
        food,
        prod,
        gold,
        science,
        culture,
        faith,
        housing,
        amenities,
    ) in [
        (
            BuildingKind::FilmStudio,
            "Film Studio",
            "america",
            BuildingKind::BroadcastCenter,
            440,
            "radio",
            "",
            0,
            0,
            0,
            0,
            4,
            0,
            0,
            0,
        ),
        (
            BuildingKind::NavigationSchool,
            "Navigation School",
            "portugal",
            BuildingKind::University,
            250,
            "education",
            "",
            0,
            0,
            0,
            4,
            0,
            0,
            1,
            0,
        ),
        (
            BuildingKind::Madrasa,
            "Madrasa",
            "arabia",
            BuildingKind::University,
            250,
            "",
            "theology",
            0,
            0,
            0,
            5,
            0,
            0,
            1,
            0,
        ),
        (
            BuildingKind::Tlachtli,
            "Tlachtli",
            "aztec",
            BuildingKind::Arena,
            135,
            "",
            "games_and_recreation",
            0,
            0,
            0,
            0,
            2,
            2,
            0,
            2,
        ),
        (
            BuildingKind::Palgum,
            "Palgum",
            "babylon",
            BuildingKind::WaterMill,
            80,
            "irrigation",
            "",
            0,
            2,
            0,
            0,
            0,
            0,
            1,
            0,
        ),
        (
            BuildingKind::Tsikhe,
            "Tsikhe",
            "georgia",
            BuildingKind::RenaissanceWalls,
            260,
            "siege_tactics",
            "",
            0,
            0,
            0,
            0,
            0,
            4,
            0,
            0,
        ),
        (
            BuildingKind::ThermalBath,
            "Thermal Bath",
            "hungary",
            BuildingKind::Zoo,
            360,
            "",
            "natural_history",
            0,
            2,
            0,
            0,
            0,
            0,
            0,
            2,
        ),
        (
            BuildingKind::ElectronicsFactory,
            "Electronics Factory",
            "japan",
            BuildingKind::Factory,
            330,
            "industrialization",
            "",
            0,
            3,
            0,
            0,
            0,
            0,
            0,
            0,
        ),
        (
            BuildingKind::Prasat,
            "Prasat",
            "khmer",
            BuildingKind::Temple,
            120,
            "",
            "theology",
            0,
            0,
            0,
            0,
            0,
            6,
            0,
            0,
        ),
        (
            BuildingKind::Marae,
            "Marae",
            "maori",
            BuildingKind::Amphitheater,
            150,
            "",
            "drama_and_poetry",
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ),
        (
            BuildingKind::Ordu,
            "Ordu",
            "mongolia",
            BuildingKind::Stable,
            120,
            "horseback_riding",
            "",
            0,
            1,
            0,
            0,
            0,
            0,
            1,
            0,
        ),
        (
            BuildingKind::StaveChurch,
            "Stave Church",
            "norway",
            BuildingKind::Temple,
            120,
            "",
            "theology",
            0,
            0,
            0,
            0,
            0,
            4,
            0,
            0,
        ),
        (
            BuildingKind::GrandBazaar,
            "Grand Bazaar",
            "ottoman",
            BuildingKind::Bank,
            220,
            "banking",
            "",
            0,
            0,
            5,
            0,
            0,
            0,
            0,
            0,
        ),
        (
            BuildingKind::Sukiennice,
            "Sukiennice",
            "poland",
            BuildingKind::Market,
            120,
            "currency",
            "",
            0,
            0,
            3,
            0,
            0,
            0,
            0,
            0,
        ),
        (
            BuildingKind::BasilikoiPaides,
            "Basilikoi Paides",
            "macedon",
            BuildingKind::Barracks,
            90,
            "bronze_working",
            "",
            0,
            1,
            0,
            0,
            0,
            0,
            1,
            0,
        ),
    ] {
        let has_base = r.buildings.contains_key(base);
        let mut d = r.buildings.get(base).cloned().unwrap_or_default();
        d.name = name.into();
        d.cost = cost * 100;
        d.gold_cost = cost * 400;
        d.requirements = req(tech, civic);
        d.yields = y(food, prod, gold, science, culture, faith);
        d.housing = housing;
        d.amenities = amenities;
        if !has_base {
            d.district = if id == BuildingKind::Palgum || id == BuildingKind::Tsikhe {
                DistrictKind::CityCenter
            } else {
                DistrictKind::TheaterSquare
            };
        }
        if id == BuildingKind::Marae {
            d.maintenance = 0;
        }
        if id == BuildingKind::Ordu {
            d.cavalry_training_movement = 1;
        }
        if id == BuildingKind::Tsikhe {
            d.defense = 200;
        }
        r.buildings.insert(id, d);
        r.unique_content.buildings.insert(
            id,
            crate::civilization::UniqueBuilding {
                constructible: true,
                civilization: opt(civ),
                leader: None,
                replaces: Some(base),
            },
        );
    }
    // Base yields/adjacency are inherited from the stock district. Their distinct
    // official conditional adjacency rules and triggered effects remain gaps.
    for (id, name, civ, base, cost, tech, civic, housing, amenities) in [
        (
            DistrictKind::StreetCarnival,
            "Street Carnival",
            "brazil",
            DistrictKind::EntertainmentComplex,
            27,
            "",
            "games_and_recreation",
            0,
            2,
        ),
        (
            DistrictKind::Copacabana,
            "Copacabana",
            "brazil",
            DistrictKind::WaterPark,
            27,
            "",
            "natural_history",
            0,
            2,
        ),
        (
            DistrictKind::Hippodrome,
            "Hippodrome",
            "byzantium",
            DistrictKind::EntertainmentComplex,
            27,
            "",
            "games_and_recreation",
            0,
            3,
        ),
        (
            DistrictKind::RoyalNavyDockyard,
            "Royal Navy Dockyard",
            "england",
            DistrictKind::Harbor,
            27,
            "celestial_navigation",
            "",
            0,
            0,
        ),
        (
            DistrictKind::Oppidum,
            "Oppidum",
            "gaul",
            DistrictKind::IndustrialZone,
            27,
            "iron_working",
            "",
            0,
            0,
        ),
        (
            DistrictKind::Hansa,
            "Hansa",
            "germany",
            DistrictKind::IndustrialZone,
            27,
            "apprenticeship",
            "",
            0,
            0,
        ),
        (
            DistrictKind::Acropolis,
            "Acropolis",
            "greece",
            DistrictKind::TheaterSquare,
            27,
            "",
            "drama_and_poetry",
            0,
            0,
        ),
        (
            DistrictKind::Mbanza,
            "Mbanza",
            "kongo",
            DistrictKind::Neighborhood,
            54,
            "",
            "guilds",
            5,
            0,
        ),
        (
            DistrictKind::Seowon,
            "Seowon",
            "korea",
            DistrictKind::Campus,
            27,
            "writing",
            "",
            0,
            0,
        ),
        (
            DistrictKind::Suguba,
            "Suguba",
            "mali",
            DistrictKind::CommercialHub,
            27,
            "currency",
            "",
            0,
            0,
        ),
        (
            DistrictKind::Observatory,
            "Observatory",
            "maya",
            DistrictKind::Campus,
            27,
            "writing",
            "",
            0,
            0,
        ),
        (
            DistrictKind::Cothon,
            "Cothon",
            "phoenicia",
            DistrictKind::Harbor,
            27,
            "celestial_navigation",
            "",
            0,
            0,
        ),
        (
            DistrictKind::Bath,
            "Bath",
            "rome",
            DistrictKind::Aqueduct,
            18,
            "engineering",
            "",
            2,
            1,
        ),
        (
            DistrictKind::Lavra,
            "Lavra",
            "russia",
            DistrictKind::HolySite,
            27,
            "astrology",
            "",
            0,
            0,
        ),
        (
            DistrictKind::Thanh,
            "Thanh",
            "vietnam",
            DistrictKind::Encampment,
            27,
            "bronze_working",
            "",
            0,
            0,
        ),
        (
            DistrictKind::Ikanda,
            "Ikanda",
            "zulu",
            DistrictKind::Encampment,
            27,
            "bronze_working",
            "",
            1,
            0,
        ),
    ] {
        let mut d = r.districts.get(base).cloned().unwrap_or_default();
        d.name = name.into();
        d.defensible = matches!(
            id,
            DistrictKind::Encampment
                | DistrictKind::Ikanda
                | DistrictKind::Thanh
                | DistrictKind::Oppidum
        );
        d.cost = cost * 100;
        d.requirements = req(tech, civic);
        d.housing = housing;
        d.amenities = amenities;
        d.naval_full_heal = id == DistrictKind::Cothon;
        d.naval_training_movement = i32::from(id == DistrictKind::RoyalNavyDockyard);
        d.foreign_continent_loyalty = if id == DistrictKind::RoyalNavyDockyard {
            4
        } else {
            0
        };
        d.land_formation_training = id == DistrictKind::Ikanda;
        if id == DistrictKind::Ikanda {
            d.building_bonus_yields = y(0, 0, 2, 1, 0, 0);
        }
        d.great_person_expenditure_tiles = u32::from(id == DistrictKind::Lavra);
        if id == DistrictKind::Mbanza {
            d.base_yields = y(2, 0, 4, 0, 0, 0);
        }
        if id == DistrictKind::Thanh {
            d.flight_culture_adjacency_tourism = true;
            d.specialty = false;
            d.discount_count = false;
            d.discount = crate::district_pricing::Discount::None;
            d.population_required = 0;
        }
        if matches!(
            id,
            DistrictKind::Copacabana | DistrictKind::Cothon | DistrictKind::RoyalNavyDockyard
        ) {
            d.coastal = true;
        }
        r.districts.insert(id, d);
        r.unique_districts.insert(
            id,
            UniqueDistrict {
                constructible: true,
                civilization: opt(civ),
                leader: None,
                replaces: Some(base),
            },
        );
    }
    for (
        id,
        name,
        civ,
        tech,
        civic,
        food,
        prod,
        gold,
        science,
        culture,
        faith,
        housing,
        amenities,
        hills,
    ) in [
        (
            ImprovementKind::Hacienda,
            "Hacienda",
            "gran_colombia",
            "",
            "mercantilism",
            0,
            1,
            2,
            0,
            0,
            0,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::OutbackStation,
            "Outback Station",
            "australia",
            "",
            "guilds",
            1,
            1,
            0,
            0,
            0,
            0,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::IceHockeyRink,
            "Ice Hockey Rink",
            "canada",
            "",
            "colonialism",
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            1,
            false,
        ),
        (
            ImprovementKind::GreatWall,
            "Great Wall",
            "china",
            "masonry",
            "",
            0,
            0,
            2,
            0,
            0,
            0,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::Mekewap,
            "Mekewap",
            "cree",
            "pottery",
            "",
            0,
            1,
            0,
            0,
            0,
            0,
            1,
            0,
            false,
        ),
        (
            ImprovementKind::Sphinx,
            "Sphinx",
            "egypt",
            "",
            "craftsmanship",
            0,
            0,
            0,
            0,
            1,
            1,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::RockHewnChurch,
            "Rock-Hewn Church",
            "ethiopia",
            "",
            "drama_and_poetry",
            0,
            0,
            0,
            0,
            0,
            1,
            0,
            0,
            true,
        ),
        (
            ImprovementKind::Chateau,
            "Chateau",
            "france",
            "",
            "humanism",
            0,
            0,
            1,
            0,
            2,
            0,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::TerraceFarm,
            "Terrace Farm",
            "inca",
            "",
            "",
            1,
            0,
            0,
            0,
            0,
            0,
            1,
            0,
            true,
        ),
        (
            ImprovementKind::Stepwell,
            "Stepwell",
            "india",
            "irrigation",
            "",
            1,
            0,
            0,
            0,
            0,
            0,
            1,
            0,
            false,
        ),
        (
            ImprovementKind::Kampung,
            "Kampung",
            "indonesia",
            "shipbuilding",
            "",
            0,
            1,
            0,
            0,
            0,
            0,
            1,
            0,
            false,
        ),
        (
            ImprovementKind::Chemamull,
            "Chemamull",
            "mapuche",
            "",
            "craftsmanship",
            0,
            1,
            0,
            0,
            0,
            0,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::Polder,
            "Polder",
            "netherlands",
            "",
            "guilds",
            1,
            1,
            0,
            0,
            0,
            0,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::NubianPyramid,
            "Nubian Pyramid",
            "nubia",
            "masonry",
            "",
            2,
            0,
            0,
            0,
            0,
            2,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::Pairidaeza,
            "Pairidaeza",
            "persia",
            "",
            "early_empire",
            0,
            0,
            2,
            0,
            1,
            0,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::GolfCourse,
            "Golf Course",
            "scotland",
            "",
            "reformed_church",
            0,
            0,
            2,
            0,
            0,
            0,
            0,
            2,
            false,
        ),
        (
            ImprovementKind::Kurgan,
            "Kurgan",
            "scythia",
            "animal_husbandry",
            "",
            0,
            0,
            3,
            0,
            0,
            1,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::Mission,
            "Mission",
            "spain",
            "education",
            "",
            0,
            0,
            0,
            0,
            0,
            2,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::Ziggurat,
            "Ziggurat",
            "sumeria",
            "",
            "",
            0,
            0,
            0,
            2,
            0,
            0,
            0,
            0,
            false,
        ),
        (
            ImprovementKind::OpenAirMuseum,
            "Open-Air Museum",
            "sweden",
            "",
            "nationalism",
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            false,
        ),
    ] {
        let valid_terrains = match id {
            ImprovementKind::Kampung | ImprovementKind::Polder => vec![Terrain::Coast],
            ImprovementKind::IceHockeyRink => vec![Terrain::Tundra, Terrain::Snow],
            ImprovementKind::NubianPyramid => vec![Terrain::Desert],
            _ => vec![
                Terrain::Grassland,
                Terrain::Plains,
                Terrain::Desert,
                Terrain::Tundra,
                Terrain::Snow,
            ],
        };
        r.improvements.insert(
            id,
            ImprovementDef {
                automatic_fortification: id == ImprovementKind::GreatWall,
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
                one_per_city: matches!(
                    id,
                    ImprovementKind::GolfCourse
                        | ImprovementKind::IceHockeyRink
                        | ImprovementKind::OpenAirMuseum
                ),
                can_pillage: true,
                can_remove: true,
                workable: true,
                name: name.into(),
                yields: y(food, prod, gold, science, culture, faith),
                housing_hundredths: if matches!(
                    id,
                    ImprovementKind::Hacienda
                        | ImprovementKind::OutbackStation
                        | ImprovementKind::Polder
                ) {
                    50
                } else {
                    housing * 100
                },
                amenities,
                valid_terrains,
                valid_resources: vec![],
                requires_hills: hills,
                requirements: req(tech, civic),
            },
        );
        r.unique_content.improvements.insert(
            id,
            super::UniqueImprovement {
                constructible: true,
                civilization: opt(civ),
                ..Default::default()
            },
        );
    }
    // Ordinary Mission mechanics belong to its installed definition, including after transfer.
    let mission = r.improvements.get_mut(ImprovementKind::Mission).unwrap();
    mission.requires_resource_free = true;
    mission.pillage_reward = Some(crate::tactics::Plunder::Faith(25));
    mission.forbidden_features = vec![
        Feature::Woods,
        Feature::Rainforest,
        Feature::Marsh,
        Feature::Floodplains,
        Feature::Oasis,
        Feature::Geothermal,
        Feature::Reef,
    ];
    mission.adjacency_effects = [DistrictKind::Campus, DistrictKind::HolySite]
        .into_iter()
        .map(|family| crate::rules::ImprovementAdjacencyEffect {
            source: crate::rules::ImprovementAdjacencySource::District(family),
            yields: y(0, 0, 0, 1, 0, 0),
            tourism: 0,
        })
        .collect();
    mission.effects = vec![
        crate::rules::ImprovementEffect::ForeignCapitalContinentYields(y(1, 1, 0, 0, 0, 2)),
        crate::rules::ImprovementEffect::CivicYields {
            civic: "cultural_heritage".into(),
            yields: y(0, 0, 0, 2, 0, 0),
        },
        crate::rules::ImprovementEffect::ForeignOriginalCapitalContinentCityLoyalty(2),
    ];
    for c in r.civilizations.values_mut() {
        c.unsupported.push("Unique infrastructure beyond explicitly registered contextual trait rules: remaining conditional adjacency, special placement, tourism, regional effects, scaling and special actions remain unsupported".into());
    }
}

/// These official unique entities are registered for inspection/import but their
/// special creation mechanism is unavailable. They must never become free generic
/// train/build actions as a side effect of completing the identity roster.
fn install_generated_content(r: &mut Ruleset) {
    r.units.insert(
        "comandante_general".into(),
        UnitDef {
            worker: Default::default(),
            name: "Comandante General".into(),
            class: UnitClass::Support,
            movement: 4,
            sight: 2,
            charges: 1,
            ..UnitDef::default()
        },
    );
    unique(
        r,
        "comandante_general",
        ContentKind::Unit,
        "gran_colombia",
        "",
        "",
    );
    r.units.get_mut("comandante_general").unwrap().acquisition = UnitAcquisition::GrantedOnly;
    r.unique_content
        .items
        .get_mut("comandante_general")
        .unwrap()
        .constructible = false;
    for (id, name, civ, tech, civic) in [
        (
            ImprovementKind::RomanFort,
            "Roman Fort",
            "rome",
            "iron_working",
            "",
        ),
        (ImprovementKind::Pa, "Pa", "maori", "construction", ""),
        (
            ImprovementKind::QhapaqNan,
            "Qhapaq Nan",
            "inca",
            "",
            "foreign_trade",
        ),
        (
            ImprovementKind::Feitoria,
            "Feitoria",
            "portugal",
            "cartography",
            "",
        ),
    ] {
        r.improvements.insert(
            id,
            ImprovementDef {
                automatic_fortification: matches!(
                    id,
                    ImprovementKind::RomanFort | ImprovementKind::Pa
                ),
                flight_tourism_source: None,
                owner_change: (id == ImprovementKind::Feitoria).then_some(
                    crate::rules::ImprovementOwnerChangeRule {
                        remove_for_trait: Some(super::traits::Trait::CasaIndia),
                        remove_for_free_cities: true,
                    },
                ),
                destination_route_yields: (id == ImprovementKind::Feitoria).then(|| {
                    crate::rules::DestinationRouteYield {
                        origin_trait: Some(super::traits::Trait::CasaIndia),
                        foreign_only: true,
                        yields: y(0, 1, 4, 0, 0, 0),
                    }
                }),
                tourism: 0,
                adjacency_effects: Vec::new(),
                effects: Vec::new(),
                pillage_reward: None,
                forbidden_features: Vec::new(),
                requires_resource_free: false,
                work_target: Default::default(),
                disallow_adjacent_same_kind: id == ImprovementKind::Feitoria,
                can_pillage: true,
                can_remove: id != ImprovementKind::Feitoria,
                workable: true,
                name: name.into(),
                yields: if id == ImprovementKind::Feitoria {
                    y(0, 1, 4, 0, 0, 0)
                } else {
                    Yields::ZERO
                },
                valid_terrains: if id == ImprovementKind::Feitoria {
                    vec![Terrain::Coast]
                } else {
                    vec![
                        Terrain::Grassland,
                        Terrain::Plains,
                        Terrain::Mountain,
                        Terrain::Coast,
                    ]
                },
                requirements: req(tech, civic),
                ..ImprovementDef::default()
            },
        );
        r.unique_content.improvements.insert(
            id,
            super::UniqueImprovement {
                constructible: false,
                civilization: opt(civ),
                ..Default::default()
            },
        );
    }
    r.buildings.insert(
        BuildingKind::QueensBibliotheque,
        BuildingDef {
            name: "Queen's Bibliotheque".into(),
            district: DistrictKind::GovernmentPlaza,
            cost: 21700,
            requirements: req("", ""),
            maintenance: 200,
            prerequisite_building_any: vec![
                BuildingKind::AncestralHall,
                BuildingKind::AudienceChamber,
                BuildingKind::WarlordsThrone,
            ],
            mutually_exclusive_buildings: vec![
                BuildingKind::ForeignMinistry,
                BuildingKind::GrandMastersChapel,
                BuildingKind::IntelligenceAgency,
            ],
            ..BuildingDef::default()
        },
    );
    r.unique_content.buildings.insert(
        BuildingKind::QueensBibliotheque,
        crate::civilization::UniqueBuilding {
            constructible: true,
            civilization: None,
            leader: Some("kristina".into()),
            replaces: None,
        },
    );
    // The Bibliotheque's Great Work slots and per-city construction limit need
    // dedicated storage; retain its identity without presenting a useless build.
}
