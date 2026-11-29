//! Broad official identity catalog with bounded, public-documentation-based mechanics.
//! Unmodeled traits are data, never substituted with an unrelated generic bonus.
use crate::model::UnitKind;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::model::ResourceKind;
use crate::research::membership::{CivicId, TechnologyId};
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
fn req(technology: Option<TechnologyId>, civic: Option<CivicId>) -> Requirements {
    Requirements {
        technology,
        civic,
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
            CivilizationKind::America,
            "America",
            LeaderKind::TeddyRoosevelt,
            "Founding Fathers: diplomatic policy slots converted to wildcard; diplomatic favor from wildcard slots",
        ),
        (
            CivilizationKind::Arabia,
            "Arabia",
            LeaderKind::Saladin,
            "The Last Prophet: free last Prophet; science from foreign followers",
        ),
        (
            CivilizationKind::Australia,
            "Australia",
            LeaderKind::JohnCurtin,
            "Land Down Under: coastal housing, pasture culture bombs, appeal-based district yields",
        ),
        (
            CivilizationKind::Aztec,
            "Aztec",
            LeaderKind::Montezuma,
            "Legend of the Five Suns: Builder charges rush districts",
        ),
        (
            CivilizationKind::Babylon,
            "Babylon",
            LeaderKind::Hammurabi,
            "Enuma Anu Enlil: Eurekas complete technologies; reduced science",
        ),
        (
            CivilizationKind::Brazil,
            "Brazil",
            LeaderKind::PedroIi,
            "Amazon: rainforest adjacency and appeal; great-person refunds",
        ),
        (
            CivilizationKind::Byzantium,
            "Byzantium",
            LeaderKind::BasilIi,
            "Taxis: holy-city combat bonuses, religion spread on kills, Prophet points",
        ),
        (
            CivilizationKind::Canada,
            "Canada",
            LeaderKind::WilfridLaurier,
            "Four Faces of Peace: surprise-war restrictions; diplomatic favor and competition bonuses",
        ),
        (
            CivilizationKind::China,
            "China",
            LeaderKind::QinShiHuang,
            "Dynastic Cycle: stronger Eurekas and Inspirations; wonder-triggered boosts",
        ),
        (
            CivilizationKind::Cree,
            "Cree",
            LeaderKind::Poundmaker,
            "Nihithaw: trade capacity and Trader at Pottery; trader tile acquisition",
        ),
        (
            CivilizationKind::Egypt,
            "Egypt",
            LeaderKind::Cleopatra,
            "Iteru: river district/wonder production; flood immunity",
        ),
        (
            CivilizationKind::England,
            "England",
            LeaderKind::Victoria,
            "Workshop of the World: resource accumulation, engineer charges/production, powered building yields",
        ),
        (
            CivilizationKind::Ethiopia,
            "Ethiopia",
            LeaderKind::MenelikIi,
            "Aksumite Legacy: resource faith, international trade faith and faith archaeology",
        ),
        (
            CivilizationKind::France,
            "France",
            LeaderKind::CatherineDeMedici,
            "Grand Tour: medieval/renaissance/industrial wonder production and doubled wonder tourism",
        ),
        (
            CivilizationKind::Gaul,
            "Gaul",
            LeaderKind::Ambiorix,
            "Hallstatt Culture: mine culture and culture bombs; district placement and adjacency changes",
        ),
        (
            CivilizationKind::Georgia,
            "Georgia",
            LeaderKind::Tamar,
            "Strength in Unity: era dedication effects and defensive building production",
        ),
        (
            CivilizationKind::Germany,
            "Germany",
            LeaderKind::FrederickBarbarossa,
            "Free Imperial Cities: one extra specialty district per city",
        ),
        (
            CivilizationKind::GranColombia,
            "Gran Colombia",
            LeaderKind::SimonBolivar,
            "Ejercito Patriota: extra movement; promotions do not end movement",
        ),
        (
            CivilizationKind::Greece,
            "Greece",
            LeaderKind::Pericles,
            "Plato's Republic: extra wildcard policy slot",
        ),
        (
            CivilizationKind::Hungary,
            "Hungary",
            LeaderKind::MatthiasCorvinus,
            "Pearl of the Danube: district/building production across rivers",
        ),
        (
            CivilizationKind::Inca,
            "Inca",
            LeaderKind::Pachacuti,
            "Mit'a: mountain working and mountain yields; terrace-farm interactions",
        ),
        (
            CivilizationKind::India,
            "India",
            LeaderKind::Gandhi,
            "Dharma: follower beliefs from all religions, missionary charges, trade religion spread, religious amenities",
        ),
        (
            CivilizationKind::Indonesia,
            "Indonesia",
            LeaderKind::Gitarja,
            "Great Nusantara: coastal adjacency and coastal Entertainment Complex amenities",
        ),
        (
            CivilizationKind::Japan,
            "Japan",
            LeaderKind::HojoTokimune,
            "Meiji Restoration: major district adjacency",
        ),
        (
            CivilizationKind::Khmer,
            "Khmer",
            LeaderKind::JayavarmanVii,
            "Grand Barays: river Holy Site yields/housing and Aqueduct amenities/faith",
        ),
        (
            CivilizationKind::Kongo,
            "Kongo",
            LeaderKind::MvembaANzinga,
            "Nkisi: relic/artifact/sculpture yields, Great Person points and extra Palace slots",
        ),
        (
            CivilizationKind::Korea,
            "Korea",
            LeaderKind::Seondeok,
            "Three Kingdoms: mine science and farm food beside Seowon",
        ),
        (
            CivilizationKind::Macedon,
            "Macedon",
            LeaderKind::Alexander,
            "Hellenistic Fusion: conquest Eurekas/Inspirations and wonder-city healing",
        ),
        (
            CivilizationKind::Mali,
            "Mali",
            LeaderKind::MansaMusa,
            "Songs of the Jeli: desert city-center food/faith, mine gold/production exchange and reduced unit/building production",
        ),
        (
            CivilizationKind::Maori,
            "Maori",
            LeaderKind::Kupe,
            "Mana: ocean embarkation, fishing boats, unimproved woods/rainforest yields, harvesting restrictions",
        ),
        (
            CivilizationKind::Mapuche,
            "Mapuche",
            LeaderKind::Lautaro,
            "Toqui: Governor yields/experience/loyalty and combat against Golden Ages",
        ),
        (
            CivilizationKind::Maya,
            "Maya",
            LeaderKind::LadySixSky,
            "Mayab: farm housing/gold; luxury adjacency amenities; freshwater/coastal housing changes",
        ),
        (
            CivilizationKind::Mongolia,
            "Mongolia",
            LeaderKind::GenghisKhan,
            "Ortoo: trading posts, visibility and diplomatic visibility combat bonus",
        ),
        (
            CivilizationKind::Netherlands,
            "Netherlands",
            LeaderKind::Wilhelmina,
            "Grote Rivieren: river Campus/Theater/Industrial adjacency, Harbor culture bomb and flood-defense production",
        ),
        (
            CivilizationKind::Norway,
            "Norway",
            LeaderKind::HaraldHardrada,
            "Knarr: early ocean access, embarkation costs, neutral-territory naval healing",
        ),
        (
            CivilizationKind::Nubia,
            "Nubia",
            LeaderKind::Amanitore,
            "Ta-Seti: ranged production/experience and mine resource yields",
        ),
        (
            CivilizationKind::Ottoman,
            "Ottoman",
            LeaderKind::Suleiman,
            "Great Turkish Bombard: siege production/strength, conquest population/amenities/loyalty",
        ),
        (
            CivilizationKind::Persia,
            "Persia",
            LeaderKind::Cyrus,
            "Satrapies: extra route capacity at Political Philosophy, domestic trade yields, road upgrades",
        ),
        (
            CivilizationKind::Phoenicia,
            "Phoenicia",
            LeaderKind::Dido,
            "Mediterranean Colonies: Writing Eureka; coastal same-continent loyalty; Settler embarkation",
        ),
        (
            CivilizationKind::Poland,
            "Poland",
            LeaderKind::Jadwiga,
            "Golden Liberty: culture bombs from Encampments/forts; military-to-wildcard slot",
        ),
        (
            CivilizationKind::Portugal,
            "Portugal",
            LeaderKind::JoaoIii,
            "Casa da India: enhanced international routes, coastal destination restrictions and trader embarkation",
        ),
        (
            CivilizationKind::Rome,
            "Rome",
            LeaderKind::Trajan,
            "All Roads Lead to Rome: free roads/trading posts and domestic route gold",
        ),
        (
            CivilizationKind::Russia,
            "Russia",
            LeaderKind::Peter,
            "Mother Russia: extra founded territory; tundra yields; blizzard immunity and enemy damage",
        ),
        (
            CivilizationKind::Scotland,
            "Scotland",
            LeaderKind::RobertTheBruce,
            "Scottish Enlightenment: happy/ecstatic yields and Great Person points",
        ),
        (
            CivilizationKind::Scythia,
            "Scythia",
            LeaderKind::Tomyris,
            "People of the Steppe: double light cavalry and Saka Horse Archer production",
        ),
        (
            CivilizationKind::Spain,
            "Spain",
            LeaderKind::PhilipIi,
            "Treasure Fleet: early fleets/armadas; trade yields, continent bonuses and colonial Builder/district bonuses",
        ),
        (
            CivilizationKind::Sumeria,
            "Sumeria",
            LeaderKind::Gilgamesh,
            "Epic Quest: tribal-village rewards from outposts; discounted levies",
        ),
        (
            CivilizationKind::Sweden,
            "Sweden",
            LeaderKind::Kristina,
            "Nobel Prize: Great Person favor, university/factory points and Nobel competitions",
        ),
        (
            CivilizationKind::Vietnam,
            "Vietnam",
            LeaderKind::BaTrieu,
            "Nine Dragon River Delta: district feature restrictions and building terrain yields; early woods planting",
        ),
        (
            CivilizationKind::Zulu,
            "Zulu",
            LeaderKind::Shaka,
            "Isibongo: garrison loyalty and conquest corps/army upgrades",
        ),
    ] {
        r.civilizations.insert(
            id,
            CivilizationDef {
                name: name.into(),
                default_leader: Some(leader),
                start_biases: start_biases::civilization(id),
                unsupported: vec![unsupported.into()],
                ..CivilizationDef::default()
            },
        );
    }
    let leaders: &[(LeaderKind, &str, &[CivilizationKind], &str)] = &[
        (
            LeaderKind::TeddyRoosevelt,
            "Teddy Roosevelt (Bull Moose)",
            &[CivilizationKind::America],
            "Antiquities and Parks: appeal-dependent science/culture and National Park appeal",
        ),
        (
            LeaderKind::RoughRiderTeddy,
            "Teddy Roosevelt (Rough Rider)",
            &[CivilizationKind::America],
            "Roosevelt Corollary: home-continent strength, envoys and Rough Rider",
        ),
        (
            LeaderKind::AbrahamLincoln,
            "Abraham Lincoln",
            &[CivilizationKind::America],
            "Emancipation Proclamation: Industrial Zone loyalty and free melee units; plantation loyalty penalty",
        ),
        (
            LeaderKind::Saladin,
            "Saladin (Vizier)",
            &[CivilizationKind::Arabia],
            "Righteousness of the Faith: discounted worship buildings and their city yield bonuses",
        ),
        (
            LeaderKind::SultanSaladin,
            "Saladin (Sultan)",
            &[CivilizationKind::Arabia],
            "The Victorious: doubled flanking/support bonuses",
        ),
        (
            LeaderKind::JohnCurtin,
            "John Curtin",
            &[CivilizationKind::Australia],
            "Citadel of Civilization: temporary production after war declaration or liberation",
        ),
        (
            LeaderKind::Montezuma,
            "Montezuma",
            &[CivilizationKind::Aztec],
            "Gifts for the Tlatoani: luxury amenities and combat strength",
        ),
        (
            LeaderKind::Hammurabi,
            "Hammurabi",
            &[CivilizationKind::Babylon],
            "Ninu Ilu Sirum: first district buildings and first district envoy",
        ),
        (
            LeaderKind::PedroIi,
            "Pedro II",
            &[CivilizationKind::Brazil],
            "Magnanimous: Great Person point refund",
        ),
        (
            LeaderKind::BasilIi,
            "Basil II",
            &[CivilizationKind::Byzantium],
            "Porphyrogennetos: cavalry wall damage and Tagma",
        ),
        (
            LeaderKind::Theodora,
            "Theodora",
            &[CivilizationKind::Byzantium],
            "Metanoia: Holy Site culture, farms and Hippodrome/Holy Site faith adjacency",
        ),
        (
            LeaderKind::WilfridLaurier,
            "Wilfrid Laurier",
            &[CivilizationKind::Canada],
            "The Last Best West: tundra/snow improvements, yields and tile purchase discounts",
        ),
        (
            LeaderKind::QinShiHuang,
            "Qin Shi Huang (Mandate of Heaven)",
            &[CivilizationKind::China],
            "The First Emperor: extra Builder charge and ancient/classical wonder rush",
        ),
        (
            LeaderKind::QinUnifier,
            "Qin Shi Huang (Unifier)",
            &[CivilizationKind::China],
            "Thirty-Six Stratagems: convert adjacent barbarians by sacrificing melee units",
        ),
        (
            LeaderKind::KublaiKhan,
            "Kublai Khan",
            &[CivilizationKind::China, CivilizationKind::Mongolia],
            "Gerege: economic policy slot; first foreign trading-post Eureka/Inspirations",
        ),
        (
            LeaderKind::Yongle,
            "Yongle",
            &[CivilizationKind::China],
            "Lijia: food/faith/gold conversion projects and population-based yields",
        ),
        (
            LeaderKind::WuZetian,
            "Wu Zetian",
            &[CivilizationKind::China],
            "Manual of Entrapment: spy level, free spy and successful-mission science/culture",
        ),
        (
            LeaderKind::Poundmaker,
            "Poundmaker",
            &[CivilizationKind::Cree],
            "Favorable Terms: alliance visibility and trade yields from camps/pastures",
        ),
        (
            LeaderKind::Cleopatra,
            "Cleopatra (Egyptian)",
            &[CivilizationKind::Egypt],
            "Mediterranean's Bride: international gold; partner trade food/gold and alliance points",
        ),
        (
            LeaderKind::PtolemaicCleopatra,
            "Cleopatra (Ptolemaic)",
            &[CivilizationKind::Egypt],
            "Arrival of Hapi: floodplain resource food/culture and appeal",
        ),
        (
            LeaderKind::RamsesIi,
            "Ramses II",
            &[CivilizationKind::Egypt],
            "Abu Simbel: culture from completed buildings and wonders",
        ),
        (
            LeaderKind::Victoria,
            "Victoria (Age of Empire)",
            &[CivilizationKind::England],
            "Pax Britannica: off-continent first-city units/capacity and Royal Navy Dockyard units",
        ),
        (
            LeaderKind::VictoriaSteam,
            "Victoria (Age of Steam)",
            &[CivilizationKind::England],
            "Age of Steam: Industrial Zone building production and strategic-resource production",
        ),
        (
            LeaderKind::ElizabethI,
            "Elizabeth I",
            &[CivilizationKind::England],
            "Drake's Legacy: Admiral route capacity, city-state trade gold and privateer pillage yields",
        ),
        (
            LeaderKind::Eleanor,
            "Eleanor of Aquitaine",
            &[CivilizationKind::England, CivilizationKind::France],
            "Court of Love: Great Work loyalty pressure and peaceful city transfers",
        ),
        (
            LeaderKind::MenelikIi,
            "Menelik II",
            &[CivilizationKind::Ethiopia],
            "Council of Ministers: hills city faith conversion to science/culture and hills combat",
        ),
        (
            LeaderKind::CatherineDeMedici,
            "Catherine de Medici (Black Queen)",
            &[CivilizationKind::France],
            "Catherine's Flying Squadron: diplomatic visibility and spy bonuses",
        ),
        (
            LeaderKind::MagnificentCatherine,
            "Catherine de Medici (Magnificence)",
            &[CivilizationKind::France],
            "Catherine's Magnificences: luxury culture and Court Festival project",
        ),
        (
            LeaderKind::Ambiorix,
            "Ambiorix",
            &[CivilizationKind::Gaul],
            "King of the Eburones: culture from unit training and adjacent-unit combat strength",
        ),
        (
            LeaderKind::Tamar,
            "Tamar",
            &[CivilizationKind::Georgia],
            "Glory of the World, Kingdom and Faith: combat-kill faith and double religious city-state envoys",
        ),
        (
            LeaderKind::FrederickBarbarossa,
            "Frederick Barbarossa",
            &[CivilizationKind::Germany],
            "Holy Roman Emperor: military policy slot and city-state combat",
        ),
        (
            LeaderKind::LudwigIi,
            "Ludwig II",
            &[CivilizationKind::Germany],
            "Swan King: unfinished wonder culture and early culture-adjacency tourism",
        ),
        (
            LeaderKind::SimonBolivar,
            "Simon Bolivar",
            &[CivilizationKind::GranColombia],
            "Campana Admirable: Comandante General each era",
        ),
        (
            LeaderKind::Pericles,
            "Pericles",
            &[CivilizationKind::Greece],
            "Surrounded by Glory: culture per suzerained city-state",
        ),
        (
            LeaderKind::Gorgo,
            "Gorgo",
            &[CivilizationKind::Greece],
            "Thermopylae: culture from kills and military-policy combat strength",
        ),
        (
            LeaderKind::MatthiasCorvinus,
            "Matthias Corvinus",
            &[CivilizationKind::Hungary],
            "Raven King: levy movement/strength/upgrades/envoys and Black Army",
        ),
        (
            LeaderKind::Pachacuti,
            "Pachacuti",
            &[CivilizationKind::Inca],
            "Qhapaq Nan: mountain domestic-route food and mountain tunnels",
        ),
        (
            LeaderKind::Gandhi,
            "Gandhi",
            &[CivilizationKind::India],
            "Satyagraha: faith from peaceful religious civilizations and enemy war weariness",
        ),
        (
            LeaderKind::Chandragupta,
            "Chandragupta",
            &[CivilizationKind::India],
            "Arthashastra: early territorial wars and temporary combat/movement",
        ),
        (
            LeaderKind::Gitarja,
            "Gitarja",
            &[CivilizationKind::Indonesia],
            "Exalted Goddess of the Three Worlds: naval faith purchase and religious embarkation; coastal capital faith",
        ),
        (
            LeaderKind::HojoTokimune,
            "Hojo Tokimune",
            &[CivilizationKind::Japan],
            "Divine Wind: coastal combat, Encampment/Holy Site/Theater production, hurricane effects",
        ),
        (
            LeaderKind::Tokugawa,
            "Tokugawa",
            &[CivilizationKind::Japan],
            "Bakuhan: domestic trade yields, international penalties, isolation tourism and capital loyalty",
        ),
        (
            LeaderKind::JayavarmanVii,
            "Jayavarman VII",
            &[CivilizationKind::Khmer],
            "Monasteries of the King: Holy Site food/housing; river food and culture bombs",
        ),
        (
            LeaderKind::MvembaANzinga,
            "Mvemba a Nzinga",
            &[CivilizationKind::Kongo],
            "Religious Convert: religion restrictions, majority religion beliefs and free Apostles",
        ),
        (
            LeaderKind::NzingaMbande,
            "Nzinga Mbande",
            &[CivilizationKind::Kongo],
            "Queen of Ndongo and Matamba: home-continent yields and other-continent penalty",
        ),
        (
            LeaderKind::Seondeok,
            "Seondeok",
            &[CivilizationKind::Korea],
            "Hwarang: Governor promotion science/culture",
        ),
        (
            LeaderKind::Sejong,
            "Sejong",
            &[CivilizationKind::Korea],
            "Hangul: culture upon first technology of each era",
        ),
        (
            LeaderKind::Alexander,
            "Alexander",
            &[CivilizationKind::Macedon],
            "To the World's End: no war weariness, military science and Hetairoi",
        ),
        (
            LeaderKind::MansaMusa,
            "Mansa Musa",
            &[CivilizationKind::Mali],
            "Sahel Merchants: international trade desert gold and Golden Age route capacity",
        ),
        (
            LeaderKind::SundiataKeita,
            "Sundiata Keita",
            &[CivilizationKind::Mali],
            "Sogolon: gold Great Person discounts and writing gold/production",
        ),
        (
            LeaderKind::Kupe,
            "Kupe",
            &[CivilizationKind::Maori],
            "Kupe's Voyage: ocean start yields, founding population/Builder/Palace housing and amenities",
        ),
        (
            LeaderKind::Lautaro,
            "Lautaro",
            &[CivilizationKind::Mapuche],
            "Swift Hawk: combat-kill loyalty damage and free-city combat bonus",
        ),
        (
            LeaderKind::LadySixSky,
            "Lady Six Sky",
            &[CivilizationKind::Maya],
            "Ix Mutal Ajaw: nearby noncapital yield/combat/Builder bonuses and distant-city penalties",
        ),
        (
            LeaderKind::GenghisKhan,
            "Genghis Khan",
            &[CivilizationKind::Mongolia],
            "Mongol Horde: cavalry combat strength and capture",
        ),
        (
            LeaderKind::Wilhelmina,
            "Wilhelmina",
            &[CivilizationKind::Netherlands],
            "Radio Oranje: domestic route loyalty and international route culture",
        ),
        (
            LeaderKind::HaraldHardrada,
            "Harald Hardrada (Konge)",
            &[CivilizationKind::Norway],
            "Thunderbolt of the North: naval melee production, coastal raids and Viking Longship",
        ),
        (
            LeaderKind::VarangianHarald,
            "Harald Hardrada (Varangian)",
            &[CivilizationKind::Norway],
            "Varangian Guard: discounted levies and levy-kill yields",
        ),
        (
            LeaderKind::Amanitore,
            "Amanitore",
            &[CivilizationKind::Nubia],
            "Kandake of Meroe: district production, stronger beside Nubian Pyramid",
        ),
        (
            LeaderKind::Suleiman,
            "Suleiman (Kanuni)",
            &[CivilizationKind::Ottoman],
            "Grand Vizier: Ibrahim Governor and Janissary",
        ),
        (
            LeaderKind::SuleimanMuhtesem,
            "Suleiman (Muhtesem)",
            &[CivilizationKind::Ottoman],
            "The Magnificent: Golden Age science/culture and non-Golden combat bonus",
        ),
        (
            LeaderKind::Cyrus,
            "Cyrus",
            &[CivilizationKind::Persia],
            "Fall of Babylon: surprise-war movement and occupation rules",
        ),
        (
            LeaderKind::NaderShah,
            "Nader Shah",
            &[CivilizationKind::Persia],
            "Sword of Persia: full-health combat and conquered-city domestic route yields",
        ),
        (
            LeaderKind::Dido,
            "Dido",
            &[CivilizationKind::Phoenicia],
            "Founder of Carthage: capital relocation, Government Plaza capacity and Cothon Settlers",
        ),
        (
            LeaderKind::Jadwiga,
            "Jadwiga",
            &[CivilizationKind::Poland],
            "Lithuanian Union: culture-bomb conversion, Holy Site adjacency and relic yields",
        ),
        (
            LeaderKind::JoaoIii,
            "Joao III",
            &[CivilizationKind::Portugal],
            "Porta do Cerco: sight, city-state open borders and meet-civilization trade capacity",
        ),
        (
            LeaderKind::Trajan,
            "Trajan",
            &[CivilizationKind::Rome],
            "Trajan's Column: free city-center building when founding",
        ),
        (
            LeaderKind::JuliusCaesar,
            "Julius Caesar",
            &[CivilizationKind::Rome],
            "Veni, Vidi, Vici: city/outpost gold, barbarian experience and combat",
        ),
        (
            LeaderKind::Peter,
            "Peter",
            &[CivilizationKind::Russia],
            "The Grand Embassy: trade science/culture from more advanced civilizations",
        ),
        (
            LeaderKind::RobertTheBruce,
            "Robert the Bruce",
            &[CivilizationKind::Scotland],
            "Bannockburn: liberation-war timing and temporary production/movement",
        ),
        (
            LeaderKind::Tomyris,
            "Tomyris",
            &[CivilizationKind::Scythia],
            "Killer of Cyrus: combat against wounded units and kill healing",
        ),
        (
            LeaderKind::PhilipIi,
            "Philip II",
            &[CivilizationKind::Spain],
            "El Escorial: Inquisitor charges, inquisition strength and combat against other religions",
        ),
        (
            LeaderKind::Gilgamesh,
            "Gilgamesh",
            &[CivilizationKind::Sumeria],
            "Adventures of Enkidu: joint war rules, alliance experience and shared pillage rewards",
        ),
        (
            LeaderKind::Kristina,
            "Kristina",
            &[CivilizationKind::Sweden],
            "Minerva of the North: automatic theming and Queen's Bibliotheque",
        ),
        (
            LeaderKind::BaTrieu,
            "Ba Trieu",
            &[CivilizationKind::Vietnam],
            "Drive Out the Aggressors: feature combat/movement doubled in own territory",
        ),
        (
            LeaderKind::Shaka,
            "Shaka",
            &[CivilizationKind::Zulu],
            "Amabutho: earlier corps/armies and stronger formations",
        ),
    ];
    for &(id, name, civs, unsupported) in leaders {
        r.leaders.insert(
            id,
            LeaderDef {
                name: name.into(),
                civilizations: civs.to_vec(),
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
    if let Some(spain) = r.civilizations.get_mut(CivilizationKind::Spain) {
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
            CivilizationKind::China,
            vec![ResearchBoostPercent {
                technology: 50,
                civic: 50,
            }],
        ),
        (
            CivilizationKind::India,
            vec![UnitCharges {
                unit: UnitKind::Missionary,
                extra: 2,
            }],
        ),
        (
            CivilizationKind::Persia,
            vec![TradeYields {
                international: false,
                yields: y(0, 0, 2, 0, 1, 0),
            }],
        ),
        (
            CivilizationKind::Russia,
            vec![
                FoundingExtraTiles(5),
                TerrainYields {
                    terrain: Terrain::Tundra,
                    yields: y(0, 1, 0, 0, 0, 1),
                },
            ],
        ),
        (
            CivilizationKind::Nubia,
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
            CivilizationKind::Gaul,
            vec![ImprovementYields {
                improvement: ImprovementKind::Mine,
                yields: y(0, 0, 0, 0, 1, 0),
            }],
        ),
        (
            CivilizationKind::Maya,
            vec![ImprovementYields {
                improvement: ImprovementKind::Farm,
                yields: y(0, 0, 1, 0, 0, 0),
            }],
        ),
        (
            CivilizationKind::Maori,
            vec![ImprovementYields {
                improvement: ImprovementKind::FishingBoats,
                yields: y(1, 0, 0, 0, 0, 0),
            }],
        ),
        (
            CivilizationKind::Spain,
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
            CivilizationKind::Ottoman,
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
            LeaderKind::QinShiHuang,
            vec![UnitCharges {
                unit: UnitKind::Builder,
                extra: 1,
            }],
        ),
        (
            LeaderKind::Trajan,
            vec![FoundingBuilding {
                building: BuildingKind::Monument,
                capital_only: false,
            }],
        ),
        (
            LeaderKind::Gorgo,
            vec![KillYields {
                per_strength: y(0, 0, 0, 0, 50, 0),
            }],
        ),
        (
            LeaderKind::Tamar,
            vec![KillYields {
                per_strength: y(0, 0, 0, 0, 0, 50),
            }],
        ),
        (
            LeaderKind::Cleopatra,
            vec![TradeYields {
                international: true,
                yields: y(0, 0, 4, 0, 0, 0),
            }],
        ),
        (
            LeaderKind::Wilhelmina,
            vec![TradeYields {
                international: true,
                yields: y(0, 0, 0, 0, 2, 0),
            }],
        ),
        (
            LeaderKind::HaraldHardrada,
            vec![UnitClassProduction {
                class: UnitClass::NavalMelee,
                percent: 50,
            }],
        ),
        (
            LeaderKind::Amanitore,
            vec![DistrictProduction {
                district: None,
                percent: 20,
            }],
        ),
        (
            LeaderKind::HojoTokimune,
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
        .get_mut(CivilizationKind::GranColombia)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Unit,
            condition: Condition::Always,
            effect: Effect::Movement(1),
        });
    r.leaders
        .get_mut(LeaderKind::GenghisKhan)
        .unwrap()
        .modifiers
        .extend(
            [UnitClass::LightCavalry, UnitClass::HeavyCavalry]
                .into_iter()
                .map(|class| Modifier {
                    target: Target::Unit,
                    condition: Condition::UnitClass(class.into()),
                    effect: Effect::CombatStrength(3),
                }),
        );
    for (id, gap) in [
        (
            CivilizationKind::China,
            "Dynastic Cycle: wonder completion Eureka/Inspirations unsupported",
        ),
        (
            CivilizationKind::India,
            "Dharma uses simulator follower allocation and trade pressure. Warrior Monk purchases require a city majority.",
        ),
        (
            CivilizationKind::Persia,
            "Satrapies: additional route capacity and road upgrades unsupported",
        ),
        (
            CivilizationKind::Russia,
            "Mother Russia: Blizzard immunity/enemy damage unsupported; founding tile selection uses simulator ordering",
        ),
        (
            CivilizationKind::Nubia,
            "Ta-Seti: ranged experience and resource-specific mine yields unsupported",
        ),
        (
            CivilizationKind::GranColombia,
            "Ejercito Patriota: promotions without ending movement unsupported",
        ),
        (
            CivilizationKind::Gaul,
            "Hallstatt Culture: mine culture bombs, adjacency changes and district placement restrictions unsupported",
        ),
        (
            CivilizationKind::Maya,
            "Mayab: farm housing/Observatory production, luxury amenities and freshwater/coast housing changes unsupported",
        ),
        (
            CivilizationKind::Maori,
            "Mana: starting technologies/ocean access and embarked movement use bounded simulator rules; unimproved feature production/scaling, resource harvest prohibition and Great Writer exclusion implemented",
        ),
        (
            CivilizationKind::Spain,
            "Treasure Fleet uses simulator trade/formation/founding kernels; native equivalence is not claimed",
        ),
        (
            CivilizationKind::Ottoman,
            "Great Turkish Bombard: siege strength and conquest population/amenity/loyalty effects unsupported",
        ),
    ] {
        r.civilizations.get_mut(id).unwrap().unsupported[0] = gap.into();
    }
    for (id, gap) in [
        (
            LeaderKind::QinShiHuang,
            "The First Emperor: Builder wonder-rush action unsupported",
        ),
        (
            LeaderKind::Gorgo,
            "Thermopylae: combat strength per military policy unsupported",
        ),
        (
            LeaderKind::Tamar,
            "Glory of the World, Kingdom and Faith: double envoys for religious city-states unsupported",
        ),
        (
            LeaderKind::Cleopatra,
            "Mediterranean's Bride: alliance points unsupported",
        ),
        (
            LeaderKind::Wilhelmina,
            "Radio Oranje: domestic route loyalty unsupported",
        ),
        (
            LeaderKind::HaraldHardrada,
            "Thunderbolt of the North: coastal raids, pillage science/culture and Longship special abilities unsupported",
        ),
        (
            LeaderKind::Amanitore,
            "Kandake of Meroe: additional district production beside City Center-adjacent Nubian Pyramid unsupported",
        ),
        (
            LeaderKind::HojoTokimune,
            "Divine Wind: coastal combat and Hurricane immunity/damage unsupported",
        ),
        (
            LeaderKind::GenghisKhan,
            "Mongol Horde: cavalry capture and ranged cavalry Keshig strength bonus unsupported",
        ),
    ] {
        r.leaders.get_mut(id).unwrap().unsupported[0] = gap.into();
    }
    // Only these traits are fully covered by the bounded operation itself. Other
    // entries retain the original full trait text as an explicit coverage gap.
    r.leaders.get_mut(LeaderKind::Trajan).unwrap().unsupported=vec!["Free founding building is fixed to Monument (ancient-start profile only); later starting eras unsupported".into()];
}
fn unique(
    r: &mut Ruleset,
    id: UnitKind,
    kind: ContentKind,
    civ: Option<CivilizationKind>,
    leader: Option<LeaderKind>,
    base: Option<UnitKind>,
) {
    r.unique_content.items.insert(
        id,
        UniqueContent {
            kind,
            constructible: true,
            civilization: civ,
            leader,
            replaces: base,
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
fn unique_readiness(id: UnitKind) -> UniqueReadiness {
    match id {
        UnitKind::MaryannuChariotArcher => UniqueReadiness::Set(StartMovementBonus {
            condition: crate::rules::StartMovementCondition::OpenTerrain,
            amount: 2,
        }),
        UnitKind::VikingLongship => UniqueReadiness::Set(StartMovementBonus {
            condition: crate::rules::StartMovementCondition::CoastalWaters,
            amount: 1,
        }),
        UnitKind::WarCart => UniqueReadiness::Set(StartMovementBonus {
            condition: crate::rules::StartMovementCondition::OpenTerrain,
            amount: 1,
        }),
        UnitKind::Berserker => UniqueReadiness::Set(StartMovementBonus {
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
            UnitKind::P51Mustang,
            "P-51 Mustang",
            Some(CivilizationKind::America),
            None,
            UnitKind::Fighter,
            520,
            5,
            105,
            105,
            5,
            Some(TechnologyId::AdvancedFlight),
            None,
        ),
        (
            UnitKind::RoughRider,
            "Rough Rider",
            None,
            Some(LeaderKind::RoughRiderTeddy),
            UnitKind::Cuirassier,
            385,
            5,
            67,
            0,
            0,
            Some(TechnologyId::Ballistics),
            None,
        ),
        (
            UnitKind::Mamluk,
            "Mamluk",
            Some(CivilizationKind::Arabia),
            None,
            UnitKind::Knight,
            180,
            4,
            50,
            0,
            0,
            Some(TechnologyId::Stirrups),
            None,
        ),
        (
            UnitKind::Digger,
            "Digger",
            Some(CivilizationKind::Australia),
            None,
            UnitKind::Infantry,
            430,
            2,
            78,
            0,
            0,
            Some(TechnologyId::ReplaceableParts),
            None,
        ),
        (
            UnitKind::EagleWarrior,
            "Eagle Warrior",
            Some(CivilizationKind::Aztec),
            None,
            UnitKind::Warrior,
            65,
            2,
            28,
            0,
            0,
            None,
            None,
        ),
        (
            UnitKind::SabumKibittum,
            "Sabum Kibittum",
            Some(CivilizationKind::Babylon),
            None,
            UnitKind::Warrior,
            35,
            3,
            17,
            0,
            0,
            None,
            None,
        ),
        (
            UnitKind::MinasGeraes,
            "Minas Geraes",
            Some(CivilizationKind::Brazil),
            None,
            UnitKind::Battleship,
            430,
            5,
            70,
            80,
            3,
            None,
            Some(CivicId::Nationalism),
        ),
        (
            UnitKind::Dromon,
            "Dromon",
            Some(CivilizationKind::Byzantium),
            None,
            UnitKind::Quadrireme,
            120,
            3,
            20,
            25,
            2,
            Some(TechnologyId::Shipbuilding),
            None,
        ),
        (
            UnitKind::Tagma,
            "Tagma",
            None,
            Some(LeaderKind::BasilIi),
            UnitKind::Knight,
            220,
            4,
            50,
            0,
            0,
            None,
            Some(CivicId::DivineRight),
        ),
        (
            UnitKind::Mountie,
            "Mountie",
            Some(CivilizationKind::Canada),
            None,
            UnitKind::Cavalry,
            290,
            5,
            62,
            0,
            0,
            None,
            Some(CivicId::Conservation),
        ),
        (
            UnitKind::CrouchingTiger,
            "Crouching Tiger",
            Some(CivilizationKind::China),
            None,
            UnitKind::Crossbowman,
            140,
            2,
            30,
            50,
            1,
            Some(TechnologyId::Machinery),
            None,
        ),
        (
            UnitKind::Okihtcitaw,
            "Okihtcitaw",
            Some(CivilizationKind::Cree),
            None,
            UnitKind::Scout,
            40,
            3,
            20,
            0,
            0,
            None,
            None,
        ),
        (
            UnitKind::MaryannuChariotArcher,
            "Maryannu Chariot Archer",
            Some(CivilizationKind::Egypt),
            None,
            UnitKind::HeavyChariot,
            90,
            2,
            25,
            35,
            2,
            Some(TechnologyId::Wheel),
            None,
        ),
        (
            UnitKind::SeaDog,
            "Sea Dog",
            Some(CivilizationKind::England),
            None,
            UnitKind::Privateer,
            280,
            4,
            40,
            55,
            2,
            None,
            Some(CivicId::Mercantilism),
        ),
        (
            UnitKind::Redcoat,
            "Redcoat",
            None,
            Some(LeaderKind::Victoria),
            UnitKind::LineInfantry,
            360,
            2,
            70,
            0,
            0,
            Some(TechnologyId::MilitaryScience),
            None,
        ),
        (
            UnitKind::OromoCavalry,
            "Oromo Cavalry",
            Some(CivilizationKind::Ethiopia),
            None,
            UnitKind::Courser,
            200,
            5,
            46,
            0,
            0,
            Some(TechnologyId::Castles),
            None,
        ),
        (
            UnitKind::GardeImperiale,
            "Garde Imperiale",
            Some(CivilizationKind::France),
            None,
            UnitKind::LineInfantry,
            360,
            2,
            70,
            0,
            0,
            Some(TechnologyId::MilitaryScience),
            None,
        ),
        (
            UnitKind::Gaesatae,
            "Gaesatae",
            Some(CivilizationKind::Gaul),
            None,
            UnitKind::Warrior,
            60,
            2,
            20,
            0,
            0,
            None,
            None,
        ),
        (
            UnitKind::Khevsur,
            "Khevsur",
            Some(CivilizationKind::Georgia),
            None,
            UnitKind::ManAtArms,
            160,
            2,
            48,
            0,
            0,
            Some(TechnologyId::MilitaryTactics),
            None,
        ),
        (
            UnitKind::UBoat,
            "U-Boat",
            Some(CivilizationKind::Germany),
            None,
            UnitKind::Submarine,
            430,
            3,
            65,
            75,
            2,
            Some(TechnologyId::Electricity),
            None,
        ),
        (
            UnitKind::Llanero,
            "Llanero",
            Some(CivilizationKind::GranColombia),
            None,
            UnitKind::Cavalry,
            330,
            5,
            62,
            0,
            0,
            Some(TechnologyId::MilitaryScience),
            None,
        ),
        (
            UnitKind::Hoplite,
            "Hoplite",
            Some(CivilizationKind::Greece),
            None,
            UnitKind::Spearman,
            65,
            2,
            28,
            0,
            0,
            Some(TechnologyId::BronzeWorking),
            None,
        ),
        (
            UnitKind::BlackArmy,
            "Black Army",
            None,
            Some(LeaderKind::MatthiasCorvinus),
            UnitKind::Courser,
            205,
            5,
            49,
            0,
            0,
            Some(TechnologyId::Castles),
            None,
        ),
        (
            UnitKind::Huszar,
            "Huszar",
            Some(CivilizationKind::Hungary),
            None,
            UnitKind::Cavalry,
            335,
            5,
            65,
            0,
            0,
            Some(TechnologyId::MilitaryScience),
            None,
        ),
        (
            UnitKind::Warakaq,
            "Warak'aq",
            Some(CivilizationKind::Inca),
            None,
            UnitKind::Skirmisher,
            165,
            3,
            20,
            40,
            1,
            Some(TechnologyId::Machinery),
            None,
        ),
        (
            UnitKind::Varu,
            "Varu",
            Some(CivilizationKind::India),
            None,
            UnitKind::Horseman,
            120,
            2,
            40,
            0,
            0,
            Some(TechnologyId::HorsebackRiding),
            None,
        ),
        (
            UnitKind::Jong,
            "Jong",
            Some(CivilizationKind::Indonesia),
            None,
            UnitKind::Frigate,
            300,
            5,
            45,
            55,
            2,
            None,
            Some(CivicId::Mercenaries),
        ),
        (
            UnitKind::Samurai,
            "Samurai",
            Some(CivilizationKind::Japan),
            None,
            UnitKind::ManAtArms,
            160,
            2,
            48,
            0,
            0,
            None,
            Some(CivicId::Feudalism),
        ),
        (
            UnitKind::Domrey,
            "Domrey",
            Some(CivilizationKind::Khmer),
            None,
            UnitKind::Trebuchet,
            200,
            2,
            40,
            50,
            2,
            Some(TechnologyId::MilitaryEngineering),
            None,
        ),
        (
            UnitKind::NgaoMbeba,
            "Ngao Mbeba",
            Some(CivilizationKind::Kongo),
            None,
            UnitKind::Swordsman,
            110,
            2,
            38,
            0,
            0,
            Some(TechnologyId::IronWorking),
            None,
        ),
        (
            UnitKind::Hwacha,
            "Hwacha",
            Some(CivilizationKind::Korea),
            None,
            UnitKind::FieldCannon,
            250,
            2,
            45,
            60,
            2,
            Some(TechnologyId::Gunpowder),
            None,
        ),
        (
            UnitKind::Hetairoi,
            "Hetairoi",
            None,
            Some(LeaderKind::Alexander),
            UnitKind::Horseman,
            100,
            4,
            36,
            0,
            0,
            Some(TechnologyId::HorsebackRiding),
            None,
        ),
        (
            UnitKind::Hypaspist,
            "Hypaspist",
            Some(CivilizationKind::Macedon),
            None,
            UnitKind::Swordsman,
            100,
            2,
            38,
            0,
            0,
            Some(TechnologyId::IronWorking),
            None,
        ),
        (
            UnitKind::MandekaluCavalry,
            "Mandekalu Cavalry",
            Some(CivilizationKind::Mali),
            None,
            UnitKind::Knight,
            220,
            4,
            55,
            0,
            0,
            Some(TechnologyId::Stirrups),
            None,
        ),
        (
            UnitKind::Toa,
            "Toa",
            Some(CivilizationKind::Maori),
            None,
            UnitKind::Swordsman,
            120,
            2,
            38,
            0,
            0,
            Some(TechnologyId::Construction),
            None,
        ),
        (
            UnitKind::MalonRaider,
            "Malon Raider",
            Some(CivilizationKind::Mapuche),
            None,
            UnitKind::Cavalry,
            250,
            4,
            55,
            0,
            0,
            Some(TechnologyId::Gunpowder),
            None,
        ),
        (
            UnitKind::Hulche,
            "Hul'che",
            Some(CivilizationKind::Maya),
            None,
            UnitKind::Archer,
            60,
            2,
            15,
            28,
            2,
            Some(TechnologyId::Archery),
            None,
        ),
        (
            UnitKind::Keshig,
            "Keshig",
            Some(CivilizationKind::Mongolia),
            None,
            UnitKind::Crossbowman,
            180,
            4,
            30,
            40,
            2,
            Some(TechnologyId::Stirrups),
            None,
        ),
        (
            UnitKind::DeZevenProvincien,
            "De Zeven Provincien",
            Some(CivilizationKind::Netherlands),
            None,
            UnitKind::Frigate,
            280,
            4,
            50,
            60,
            2,
            Some(TechnologyId::SquareRigging),
            None,
        ),
        (
            UnitKind::Berserker,
            "Berserker",
            Some(CivilizationKind::Norway),
            None,
            UnitKind::ManAtArms,
            160,
            2,
            48,
            0,
            0,
            Some(TechnologyId::MilitaryTactics),
            None,
        ),
        (
            UnitKind::VikingLongship,
            "Viking Longship",
            None,
            Some(LeaderKind::HaraldHardrada),
            UnitKind::Galley,
            65,
            3,
            35,
            0,
            0,
            Some(TechnologyId::Sailing),
            None,
        ),
        (
            UnitKind::PitatiArcher,
            "Pitati Archer",
            Some(CivilizationKind::Nubia),
            None,
            UnitKind::Archer,
            70,
            3,
            17,
            30,
            2,
            Some(TechnologyId::Archery),
            None,
        ),
        (
            UnitKind::Janissary,
            "Janissary",
            None,
            Some(LeaderKind::Suleiman),
            UnitKind::Musketman,
            120,
            2,
            60,
            0,
            0,
            Some(TechnologyId::Gunpowder),
            None,
        ),
        (
            UnitKind::BarbaryCorsair,
            "Barbary Corsair",
            Some(CivilizationKind::Ottoman),
            None,
            UnitKind::Privateer,
            240,
            4,
            40,
            50,
            2,
            None,
            Some(CivicId::MedievalFaires),
        ),
        (
            UnitKind::Immortal,
            "Immortal",
            Some(CivilizationKind::Persia),
            None,
            UnitKind::Swordsman,
            100,
            2,
            35,
            25,
            2,
            Some(TechnologyId::IronWorking),
            None,
        ),
        (
            UnitKind::Bireme,
            "Bireme",
            Some(CivilizationKind::Phoenicia),
            None,
            UnitKind::Galley,
            65,
            4,
            35,
            0,
            0,
            Some(TechnologyId::Sailing),
            None,
        ),
        (
            UnitKind::WingedHussar,
            "Winged Hussar",
            Some(CivilizationKind::Poland),
            None,
            UnitKind::Cuirassier,
            330,
            4,
            64,
            0,
            0,
            None,
            Some(CivicId::Mercantilism),
        ),
        (
            UnitKind::Nau,
            "Nau",
            Some(CivilizationKind::Portugal),
            None,
            UnitKind::Caravel,
            240,
            4,
            55,
            0,
            0,
            Some(TechnologyId::Cartography),
            None,
        ),
        (
            UnitKind::Legion,
            "Legion",
            Some(CivilizationKind::Rome),
            None,
            UnitKind::Swordsman,
            110,
            2,
            40,
            0,
            0,
            Some(TechnologyId::IronWorking),
            None,
        ),
        (
            UnitKind::Cossack,
            "Cossack",
            Some(CivilizationKind::Russia),
            None,
            UnitKind::Cavalry,
            340,
            5,
            67,
            0,
            0,
            Some(TechnologyId::MilitaryScience),
            None,
        ),
        (
            UnitKind::Highlander,
            "Highlander",
            Some(CivilizationKind::Scotland),
            None,
            UnitKind::Ranger,
            380,
            3,
            50,
            65,
            1,
            Some(TechnologyId::Rifling),
            None,
        ),
        (
            UnitKind::SakaHorseArcher,
            "Saka Horse Archer",
            Some(CivilizationKind::Scythia),
            None,
            UnitKind::Archer,
            100,
            4,
            20,
            25,
            1,
            Some(TechnologyId::HorsebackRiding),
            None,
        ),
        (
            UnitKind::Conquistador,
            "Conquistador",
            Some(CivilizationKind::Spain),
            None,
            UnitKind::Musketman,
            250,
            2,
            58,
            0,
            0,
            Some(TechnologyId::Gunpowder),
            None,
        ),
        (
            UnitKind::WarCart,
            "War-Cart",
            Some(CivilizationKind::Sumeria),
            None,
            UnitKind::HeavyChariot,
            55,
            3,
            30,
            0,
            0,
            None,
            None,
        ),
        (
            UnitKind::Carolean,
            "Carolean",
            Some(CivilizationKind::Sweden),
            None,
            UnitKind::PikeAndShot,
            250,
            3,
            55,
            0,
            0,
            Some(TechnologyId::MetalCasting),
            None,
        ),
        (
            UnitKind::VoiChien,
            "Voi Chien",
            Some(CivilizationKind::Vietnam),
            None,
            UnitKind::Crossbowman,
            200,
            3,
            35,
            40,
            2,
            Some(TechnologyId::Machinery),
            None,
        ),
        (
            UnitKind::Impi,
            "Impi",
            Some(CivilizationKind::Zulu),
            None,
            UnitKind::Pikeman,
            125,
            2,
            45,
            0,
            0,
            Some(TechnologyId::MilitaryTactics),
            None,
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
        d.knockback = id == UnitKind::WingedHussar;
        d.cost = cost * 100;
        d.gold_cost = cost * 400;
        d.movement = moves;
        d.start_movement_bonus = unique_readiness(id).resolve();
        d.melee = melee;
        d.naval_prize_capture = id == UnitKind::SeaDog;
        d.ranged = ranged;
        d.range = range;
        d.charges = match id {
            UnitKind::Legion | UnitKind::Toa => 1,
            UnitKind::Nau | UnitKind::Mountie => 2,
            _ => d.charges,
        };
        if matches!(id, UnitKind::Legion | UnitKind::Toa | UnitKind::Nau) {
            d.can_remove_improvements = true;
            d.worker = crate::rules::WorkerCapabilities {
                remove_improvements: true,
                repair: true,
                clear_features: if id == UnitKind::Nau {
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
        if id == UnitKind::SabumKibittum {
            d.sight = 3;
        }
        if id == UnitKind::Mountie {
            d.can_create_national_park = true;
        }
        let inherited_resource = d.requirements.resource.clone();
        d.requirements = req(tech, civic);
        d.requirements.resource = inherited_resource;
        match id {
            UnitKind::RoughRider | UnitKind::Keshig => d.requirements.resource = Some(ResourceKind::Horses),
            UnitKind::Digger
            | UnitKind::Varu
            | UnitKind::Toa
            | UnitKind::SakaHorseArcher
            | UnitKind::Mountie
            | UnitKind::WarCart
            | UnitKind::MaryannuChariotArcher
            | UnitKind::MalonRaider
            | UnitKind::UBoat => d.requirements.resource = None,
            _ => {}
        }
        d.era = tech
            .and_then(|id| r.technologies.get(&id.into()))
            .or_else(|| civic.and_then(|id| r.civics.get(&id.into())))
            .map(|d| d.era)
            .unwrap_or_default();
        if d.class == UnitClass::Siege {
            d.bombard = ranged;
            d.ranged = 0;
        }
        d.attack_modes = crate::rules::ordinary_attack_modes(d.class, d.melee, d.ranged, d.bombard);
        if id == UnitKind::Immortal {
            d.attack_modes.push(crate::rules::AttackMode::Melee);
        }
        let replacement = if matches!(
            id,
            UnitKind::SabumKibittum
                | UnitKind::Keshig
                | UnitKind::Mountie
                | UnitKind::CrouchingTiger
                | UnitKind::MaryannuChariotArcher
                | UnitKind::Varu
                | UnitKind::MalonRaider
                | UnitKind::WarCart
                | UnitKind::SakaHorseArcher
        ) {
            None
        } else {
            Some(base)
        };
        // Some official unique units use a different promotion class than their
        // nearest generic template. Keep those combat classes explicit.
        match id {
            UnitKind::Hetairoi => {
                d.class = UnitClass::HeavyCavalry;
                d.requirements.resource = Some(ResourceKind::Horses);
            }
            UnitKind::MaryannuChariotArcher | UnitKind::SakaHorseArcher | UnitKind::Keshig => {
                d.class = UnitClass::Ranged
            }
            UnitKind::WarCart => d.class = UnitClass::HeavyCavalry,
            _ => {}
        }
        d.support_aura = None;
        d.support_modifier = (id == UnitKind::Tagma).then(|| Rule {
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
            (id == UnitKind::Conquistador).then_some(crate::rules::ReligiousSupportStrength {
                range: 1,
                strength: 10,
            });
        d.converts_captured_city = id == UnitKind::Conquistador;
        d.free_disembark = id == UnitKind::Redcoat;
        d.move_and_fire = id == UnitKind::Domrey;
        d.exerts_zone_of_control = id == UnitKind::Domrey;
        d.cavalry_training = id == UnitKind::Keshig;
        d.escort_mobility = matches!(id, UnitKind::Keshig | UnitKind::Jong);
        d.escort_strength = if id == UnitKind::Jong { 5 } else { 0 };
        r.units.insert(id, d);
        unique(r, id, ContentKind::Unit, civ, leader, replacement);
        let owner_gap = "Unique unit base statistics and availability are modeled; special promotions, triggered abilities, exact resource costs and upgrade exceptions are unsupported";
        if let Some(civ) = civ {
            let gaps = &mut r.civilizations.get_mut(civ).unwrap().unsupported;
            if !gaps.iter().any(|g| g == owner_gap) {
                gaps.push(owner_gap.into());
            }
        } else {
            r.leaders
                .get_mut(leader.expect("unique unit owner"))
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
            CivilizationKind::America,
            BuildingKind::BroadcastCenter,
            440,
            Some(TechnologyId::Radio),
            None,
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
            CivilizationKind::Portugal,
            BuildingKind::University,
            250,
            Some(TechnologyId::Education),
            None,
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
            CivilizationKind::Arabia,
            BuildingKind::University,
            250,
            None,
            Some(CivicId::Theology),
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
            CivilizationKind::Aztec,
            BuildingKind::Arena,
            135,
            None,
            Some(CivicId::GamesAndRecreation),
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
            CivilizationKind::Babylon,
            BuildingKind::WaterMill,
            80,
            Some(TechnologyId::Irrigation),
            None,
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
            CivilizationKind::Georgia,
            BuildingKind::RenaissanceWalls,
            260,
            Some(TechnologyId::SiegeTactics),
            None,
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
            CivilizationKind::Hungary,
            BuildingKind::Zoo,
            360,
            None,
            Some(CivicId::NaturalHistory),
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
            CivilizationKind::Japan,
            BuildingKind::Factory,
            330,
            Some(TechnologyId::Industrialization),
            None,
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
            CivilizationKind::Khmer,
            BuildingKind::Temple,
            120,
            None,
            Some(CivicId::Theology),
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
            CivilizationKind::Maori,
            BuildingKind::Amphitheater,
            150,
            None,
            Some(CivicId::DramaAndPoetry),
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
            CivilizationKind::Mongolia,
            BuildingKind::Stable,
            120,
            Some(TechnologyId::HorsebackRiding),
            None,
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
            CivilizationKind::Norway,
            BuildingKind::Temple,
            120,
            None,
            Some(CivicId::Theology),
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
            CivilizationKind::Ottoman,
            BuildingKind::Bank,
            220,
            Some(TechnologyId::Banking),
            None,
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
            CivilizationKind::Poland,
            BuildingKind::Market,
            120,
            Some(TechnologyId::Currency),
            None,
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
            CivilizationKind::Macedon,
            BuildingKind::Barracks,
            90,
            Some(TechnologyId::BronzeWorking),
            None,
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
                civilization: Some(civ),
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
            CivilizationKind::Brazil,
            DistrictKind::EntertainmentComplex,
            27,
            None,
            Some(CivicId::GamesAndRecreation),
            0,
            2,
        ),
        (
            DistrictKind::Copacabana,
            "Copacabana",
            CivilizationKind::Brazil,
            DistrictKind::WaterPark,
            27,
            None,
            Some(CivicId::NaturalHistory),
            0,
            2,
        ),
        (
            DistrictKind::Hippodrome,
            "Hippodrome",
            CivilizationKind::Byzantium,
            DistrictKind::EntertainmentComplex,
            27,
            None,
            Some(CivicId::GamesAndRecreation),
            0,
            3,
        ),
        (
            DistrictKind::RoyalNavyDockyard,
            "Royal Navy Dockyard",
            CivilizationKind::England,
            DistrictKind::Harbor,
            27,
            Some(TechnologyId::CelestialNavigation),
            None,
            0,
            0,
        ),
        (
            DistrictKind::Oppidum,
            "Oppidum",
            CivilizationKind::Gaul,
            DistrictKind::IndustrialZone,
            27,
            Some(TechnologyId::IronWorking),
            None,
            0,
            0,
        ),
        (
            DistrictKind::Hansa,
            "Hansa",
            CivilizationKind::Germany,
            DistrictKind::IndustrialZone,
            27,
            Some(TechnologyId::Apprenticeship),
            None,
            0,
            0,
        ),
        (
            DistrictKind::Acropolis,
            "Acropolis",
            CivilizationKind::Greece,
            DistrictKind::TheaterSquare,
            27,
            None,
            Some(CivicId::DramaAndPoetry),
            0,
            0,
        ),
        (
            DistrictKind::Mbanza,
            "Mbanza",
            CivilizationKind::Kongo,
            DistrictKind::Neighborhood,
            54,
            None,
            Some(CivicId::Guilds),
            5,
            0,
        ),
        (
            DistrictKind::Seowon,
            "Seowon",
            CivilizationKind::Korea,
            DistrictKind::Campus,
            27,
            Some(TechnologyId::Writing),
            None,
            0,
            0,
        ),
        (
            DistrictKind::Suguba,
            "Suguba",
            CivilizationKind::Mali,
            DistrictKind::CommercialHub,
            27,
            Some(TechnologyId::Currency),
            None,
            0,
            0,
        ),
        (
            DistrictKind::Observatory,
            "Observatory",
            CivilizationKind::Maya,
            DistrictKind::Campus,
            27,
            Some(TechnologyId::Writing),
            None,
            0,
            0,
        ),
        (
            DistrictKind::Cothon,
            "Cothon",
            CivilizationKind::Phoenicia,
            DistrictKind::Harbor,
            27,
            Some(TechnologyId::CelestialNavigation),
            None,
            0,
            0,
        ),
        (
            DistrictKind::Bath,
            "Bath",
            CivilizationKind::Rome,
            DistrictKind::Aqueduct,
            18,
            Some(TechnologyId::Engineering),
            None,
            2,
            1,
        ),
        (
            DistrictKind::Lavra,
            "Lavra",
            CivilizationKind::Russia,
            DistrictKind::HolySite,
            27,
            Some(TechnologyId::Astrology),
            None,
            0,
            0,
        ),
        (
            DistrictKind::Thanh,
            "Thanh",
            CivilizationKind::Vietnam,
            DistrictKind::Encampment,
            27,
            Some(TechnologyId::BronzeWorking),
            None,
            0,
            0,
        ),
        (
            DistrictKind::Ikanda,
            "Ikanda",
            CivilizationKind::Zulu,
            DistrictKind::Encampment,
            27,
            Some(TechnologyId::BronzeWorking),
            None,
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
                civilization: Some(civ),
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
            CivilizationKind::GranColombia,
            None,
            Some(CivicId::Mercantilism),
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
            CivilizationKind::Australia,
            None,
            Some(CivicId::Guilds),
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
            CivilizationKind::Canada,
            None,
            Some(CivicId::Colonialism),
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
            CivilizationKind::China,
            Some(TechnologyId::Masonry),
            None,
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
            CivilizationKind::Cree,
            Some(TechnologyId::Pottery),
            None,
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
            CivilizationKind::Egypt,
            None,
            Some(CivicId::Craftsmanship),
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
            CivilizationKind::Ethiopia,
            None,
            Some(CivicId::DramaAndPoetry),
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
            CivilizationKind::France,
            None,
            Some(CivicId::Humanism),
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
            CivilizationKind::Inca,
            None,
            None,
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
            CivilizationKind::India,
            Some(TechnologyId::Irrigation),
            None,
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
            CivilizationKind::Indonesia,
            Some(TechnologyId::Shipbuilding),
            None,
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
            CivilizationKind::Mapuche,
            None,
            Some(CivicId::Craftsmanship),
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
            CivilizationKind::Netherlands,
            None,
            Some(CivicId::Guilds),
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
            CivilizationKind::Nubia,
            Some(TechnologyId::Masonry),
            None,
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
            CivilizationKind::Persia,
            None,
            Some(CivicId::EarlyEmpire),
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
            CivilizationKind::Scotland,
            None,
            Some(CivicId::ReformedChurch),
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
            CivilizationKind::Scythia,
            Some(TechnologyId::AnimalHusbandry),
            None,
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
            CivilizationKind::Spain,
            Some(TechnologyId::Education),
            None,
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
            CivilizationKind::Sumeria,
            None,
            None,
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
            CivilizationKind::Sweden,
            None,
            Some(CivicId::Nationalism),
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
                civilization: Some(civ),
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
            civic: CivicId::CulturalHeritage,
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
        UnitKind::ComandanteGeneral,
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
        UnitKind::ComandanteGeneral,
        ContentKind::Unit,
        Some(CivilizationKind::GranColombia),
        None,
        None,
    );
    r.units.get_mut(UnitKind::ComandanteGeneral).unwrap().acquisition = UnitAcquisition::GrantedOnly;
    r.unique_content
        .items
        .get_mut(UnitKind::ComandanteGeneral)
        .unwrap()
        .constructible = false;
    for (id, name, civ, tech, civic) in [
        (
            ImprovementKind::RomanFort,
            "Roman Fort",
            CivilizationKind::Rome,
            Some(TechnologyId::IronWorking),
            None,
        ),
        (
            ImprovementKind::Pa,
            "Pa",
            CivilizationKind::Maori,
            Some(TechnologyId::Construction),
            None,
        ),
        (
            ImprovementKind::QhapaqNan,
            "Qhapaq Nan",
            CivilizationKind::Inca,
            None,
            Some(CivicId::ForeignTrade),
        ),
        (
            ImprovementKind::Feitoria,
            "Feitoria",
            CivilizationKind::Portugal,
            Some(TechnologyId::Cartography),
            None,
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
                civilization: Some(civ),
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
            requirements: req(None, None),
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
            leader: Some(LeaderKind::Kristina),
            replaces: None,
        },
    );
    // The Bibliotheque's Great Work slots and per-city construction limit need
    // dedicated storage; retain its identity without presenting a useless build.
}
