//! Public-description civilization rules. Numeric values use the simulator's standard-speed economy.
//! Deterministic choices of free research boosts are simulator choices, not external policy decisions.
use super::{
    Ability, ContentKind,
    traits::{Trait, has},
};
use crate::model::DistrictKind;
use crate::{culture::Class, ids::*, model::*, rules::*, yields::Yields};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub players: BTreeMap<PlayerId, PlayerState>,
    pub city_terrain: BTreeMap<PlayerId, Vec<Terrain>>,
    pub generals: BTreeMap<UnitId, General>,
    pub generals_earned: BTreeSet<Comandante>,
    pub units: BTreeMap<UnitId, UnitState>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UnitState {
    pub emancipation: bool,
    pub resource_exempt: bool,
    pub permanent_strength: i32,
    pub district_strength: i32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerState {
    pub first_districts: BTreeSet<DistrictKind>,
    pub conquered_cities: BTreeSet<CityId>,
    pub technology_eras: BTreeSet<Era>,
    pub foreign_posts: BTreeSet<PlayerId>,
    pub settled_continents: BTreeSet<u32>,
    pub golden_eras: BTreeSet<Era>,
    pub retired_generals: BTreeSet<Comandante>,
    pub bonus_until: u32,
    pub movement_until: u32,
    pub combat_until: u32,
    pub admiral_rewarded: bool,
    pub cree_trader: bool,
    pub espionage_spy: bool,
}
pub use crate::engine::GameEvent as Event;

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
fn identity(g: &Game, actor: PlayerId) -> Option<(&str, &str)> {
    g.players
        .get(actor)
        .map(|p| (p.civilization.as_str(), p.leader.as_str()))
}
fn owns(r: &Ruleset, g: &Game, actor: PlayerId, t: Trait) -> bool {
    g.players.get(actor).is_some_and(|p| has(r, p, t))
}
pub fn install(r: &mut Ruleset) {
    install_projects(r);
    use Trait::*;
    for (id, ability) in [
        ("arabia", LastProphet),
        ("aztec", FiveSuns),
        ("babylon", EnumaAnuEnlil),
        ("byzantium", Taxis),
        ("canada", FourFacesPeace),
        ("cree", Nihithaw),
        ("england", WorkshopWorld),
        ("ethiopia", AksumiteLegacy),
        ("gaul", Hallstatt),
        ("gran_colombia", EjercitoPatriota),
        ("hungary", PearlDanube),
        ("india", Dharma),
        ("khmer", GrandBarays),
        ("kongo", Nkisi),
        ("macedon", HellenisticFusion),
        ("mapuche", Toqui),
        ("mongolia", Ortoo),
        ("norway", Knarr),
        ("nubia", TaSeti),
        ("ottoman", GreatTurkishBombard),
        ("persia", Satrapies),
        ("phoenicia", MediterraneanColonies),
        ("portugal", CasaIndia),
        ("rome", RoadsRome),
        ("russia", MotherRussia),
        ("scotland", ScottishEnlightenment),
        ("scythia", PeopleSteppe),
        ("spain", TreasureFleet),
        ("sumeria", EpicQuest),
        ("sweden", NobelPrize),
        ("zulu", Isibongo),
    ] {
        if let Some(c) = r.civilizations.get_mut(id) {
            c.abilities.push(Ability::Rule(ability));
        }
    }
    for (id, ability) in [
        ("rough_rider_teddy", RoughRider),
        ("abraham_lincoln", Emancipation),
        ("saladin", Righteousness),
        ("sultan_saladin", Victorious),
        ("john_curtin", CitadelCivilization),
        ("montezuma", GiftsTlatoani),
        ("hammurabi", NinuIluSirum),
        ("pedro_ii", Magnanimous),
        ("basil_ii", Porphyrogennetos),
        ("theodora", Metanoia),
        ("qin_shi_huang", MandateHeaven),
        ("qin_unifier", ThirtySixStratagems),
        ("wu_zetian", Entrapment),
        ("poundmaker", FavorableTerms),
        ("cleopatra", MediterraneanBride),
        ("ptolemaic_cleopatra", ArrivalHapi),
        ("ramses_ii", AbuSimbel),
        ("victoria", PaxBritannica),
        ("elizabeth_i", DrakeLegacy),
        ("eleanor", CourtLove),
        ("menelik_ii", CouncilMinisters),
        ("catherine_de_medici", FlyingSquadron),
        ("magnificent_catherine", Magnificences),
        ("ambiorix", KingEburones),
        ("ludwig_ii", SwanKing),
        ("simon_bolivar", CampanaAdmirable),
        ("pericles", SurroundedGlory),
        ("gorgo", Thermopylae),
        ("matthias_corvinus", RavenKing),
        ("gandhi", Satyagraha),
        ("chandragupta", Arthashastra),
        ("hojo_tokimune", DivineWind),
        ("tokugawa", Bakuhan),
        ("jayavarman_vii", MonasteriesKing),
        ("mvemba_a_nzinga", ReligiousConvert),
        ("nzinga_mbande", NdongoMatamba),
        ("seondeok", Hwarang),
        ("sejong", Hangul),
        ("alexander", WorldsEnd),
        ("sundiata_keita", Sogolon),
        ("lautaro", SwiftHawk),
        ("genghis_khan", MongolHorde),
        ("wilhelmina", RadioOranje),
        ("harald_hardrada", ThunderboltNorth),
        ("varangian_harald", VarangianGuard),
        ("amanitore", KandakeMeroe),
        ("suleiman", GrandVizier),
        ("suleiman_muhtesem", Magnificent),
        ("cyrus", FallBabylon),
        ("nader_shah", SwordPersia),
        ("dido", FounderCarthage),
        ("jadwiga", LithuanianUnion),
        ("joao_iii", PortaCerco),
        ("julius_caesar", VeniVidiVici),
        ("robert_the_bruce", Bannockburn),
        ("tomyris", KillerCyrus),
        ("philip_ii", ElEscorial),
        ("gilgamesh", Enkidu),
        ("kristina", MinervaNorth),
        ("ba_trieu", DriveAggressors),
        ("shaka", Amabutho),
    ] {
        if let Some(l) = r.leaders.get_mut(id) {
            l.abilities.push(Ability::Rule(ability));
        }
    }
    // Apply with the Court of Love and Enkidu consumer implementations.
    for (id, prefix) in [
        ("eleanor", "Court of Love:"),
        ("gilgamesh", "Adventures of Enkidu:"),
    ] {
        if let Some(l) = r.leaders.get_mut(id) {
            l.unsupported.retain(|gap| !gap.starts_with(prefix));
        }
    }
    // These descriptions predate the installed project and explicit rush consumers.
    if let Some(l) = r.leaders.get_mut("yongle") {
        l.unsupported.retain(|gap| !gap.starts_with("Lijia:"));
    }
    if let Some(l) = r.leaders.get_mut("qin_shi_huang") {
        l.unsupported
            .retain(|gap| gap != "The First Emperor: Builder wonder-rush action unsupported");
    }
    // These base-ability clauses now have conquest, recurring-city and reward consumers.
    // Keep the separate unique-infrastructure limitations in each definition.
    for (id, description) in [
        (
            "zulu",
            "Isibongo: garrison loyalty and conquest corps/army upgrades",
        ),
        (
            "ottoman",
            "Great Turkish Bombard: siege strength and conquest population/amenity/loyalty effects unsupported",
        ),
        (
            "canada",
            "Four Faces of Peace: surprise-war restrictions; diplomatic favor and competition bonuses",
        ),
    ] {
        if let Some(c) = r.civilizations.get_mut(id) {
            c.unsupported.retain(|gap| gap != description);
        }
    }
    if let Some(c) = r.civilizations.get_mut("poland") {
        c.unsupported
            .retain(|gap| !gap.starts_with("Golden Liberty:"));
    }
    if let Some(l) = r.leaders.get_mut("jadwiga") {
        l.unsupported
            .retain(|gap| !gap.starts_with("Lithuanian Union:"));
    }
}

fn reward(r: &Ruleset, g: &mut Game, actor: PlayerId, value: Yields) {
    if let Some(p) = g.players.get_mut(actor) {
        p.add_generated_gold_saturating(value.gold);
        p.add_generated_faith(&r.id, value.faith);
        crate::research::credit_yields(r, g, actor, value.science, value.culture);
    }
}

fn random_boost(r: &Ruleset, g: &mut Game, actor: PlayerId, civic: bool, era: Option<Era>) {
    let Some(p) = g.players.get(actor) else {
        return;
    };
    let kind = crate::research::ResearchKind::from_civic(civic);
    let options: Vec<_> = kind
        .definitions(r)
        .iter()
        .filter(|(key, d)| era.is_none_or(|e| d.era == e) && kind.can_receive_boost(p, key))
        .map(|(key, _)| key.clone())
        .collect();
    if let Some(index) = g.rng.gameplay.below(options.len() as u32) {
        grant_boost(r, g, actor, &options[index as usize], civic);
    }
}
fn family<'a>(r: &'a Ruleset, kind: &'a str) -> &'a str {
    r.unique_content
        .get(kind)
        .and_then(|u| u.replaces.as_deref())
        .unwrap_or(kind)
}
fn city_building(g: &Game, c: &City, kind: &str) -> bool {
    c.districts
        .iter()
        .filter_map(|id| g.districts.get(*id))
        .any(|d| d.building_operational(kind))
}
fn golden(g: &Game, p: PlayerId) -> bool {
    g.systems.environment.eras.get(&p).is_some_and(|e| {
        matches!(
            e.age,
            crate::environment::Age::Golden | crate::environment::Age::Heroic
        )
    })
}
fn coastal(g: &Game, id: PlotId) -> bool {
    g.board.neighbors(id).iter().any(|id| {
        g.board
            .get(*id)
            .is_some_and(|p| matches!(p.terrain, Terrain::Coast | Terrain::Ocean))
    })
}
fn capital_distance(g: &Game, actor: PlayerId, plot: PlotId) -> Option<u32> {
    g.players
        .get(actor)?
        .capital
        .and_then(|id| g.cities.get(id))
        .and_then(|c| g.board.distance(c.plot, plot))
}

fn caesar_gold(g: &Game, p: PlayerId) -> i32 {
    g.players.get(p).map_or(300, |p| {
        if p.technologies.contains("steel") {
            700
        } else if p.technologies.contains("metal_casting") {
            500
        } else {
            300
        }
    })
}
fn best_unit(r: &Ruleset, g: &Game, actor: PlayerId, class: UnitClass) -> Option<String> {
    let p = g.players.get(actor)?;
    r.units
        .iter()
        .filter(|(key, d)| {
            d.class == class
                && super::content_available(r, p, ContentKind::Unit, key)
                && d.requirements
                    .technology
                    .as_ref()
                    .is_none_or(|k| p.technologies.contains(k))
                && d.requirements
                    .civic
                    .as_ref()
                    .is_none_or(|k| p.civics.contains(k))
        })
        .max_by_key(|(key, d)| (d.melee, *key))
        .map(|(key, _)| key.clone())
}
fn free_melee(r: &Ruleset, g: &mut Game, actor: PlayerId, plot: PlotId) {
    if let Some(key) = best_unit(r, g, actor, UnitClass::Melee)
        && let Some(id) = spawn(r, g, actor, &key, plot)
    {
        if r.id == crate::content::STOCK_RULESET_ID {
            crate::tactics::on_unit_created(r, g, id);
        }
        g.systems
            .civilization
            .units
            .entry(id)
            .or_default()
            .emancipation = true;
        g.systems
            .civilization
            .units
            .entry(id)
            .or_default()
            .resource_exempt = true;
    }
}
fn free_cavalry(r: &Ruleset, g: &mut Game, actor: PlayerId, plot: PlotId) {
    if let Some(key) = best_unit(r, g, actor, UnitClass::HeavyCavalry)
        && let Some(id) = spawn(r, g, actor, &key, plot)
    {
        g.systems
            .civilization
            .units
            .entry(id)
            .or_default()
            .resource_exempt = true;
        crate::tactics::on_unit_created(r, g, id);
    }
}
fn road_path(g: &mut Game, mut from: PlotId, to: PlotId, actor: PlayerId) {
    let road = crate::RouteTier::for_era(g.players.get(actor).unwrap().era);
    for _ in 0..15 {
        if let Some(p) = g.board.get_mut(from) {
            p.upgrade_route(road);
        }
        if from == to {
            break;
        }
        let next = g
            .board
            .neighbors(from)
            .into_iter()
            .filter(|id| {
                g.board.get(*id).is_some_and(|p| {
                    !matches!(
                        p.terrain,
                        Terrain::Mountain | Terrain::Coast | Terrain::Ocean
                    ) && p.owner.is_none_or(|o| o == actor)
                })
            })
            .min_by_key(|id| (g.board.distance(*id, to), *id));
        let Some(next) = next else { break };
        if g.board.distance(next, to) >= g.board.distance(from, to) {
            break;
        }
        from = next;
    }
}

pub fn same_home_continent(g: &Game, actor: PlayerId, plot: PlotId) -> bool {
    g.players
        .get(actor)
        .and_then(|p| p.capital)
        .and_then(|id| g.cities.get(id))
        .and_then(|c| crate::geography::continent(g, c.plot))
        .is_some_and(|c| Some(c) == crate::geography::continent(g, plot))
}

fn is_worship(k: &str) -> bool {
    matches!(
        k,
        "cathedral"
            | "dar_e_mehr"
            | "gurdwara"
            | "meeting_house"
            | "mosque"
            | "pagoda"
            | "stupa"
            | "synagogue"
            | "wat"
    )
}

pub use super::actions::{Command, apply, validate};

#[path = "complete_history.rs"]
mod history;
pub use history::*;

#[path = "complete_combat.rs"]
mod combat;
pub use combat::*;

#[path = "complete_economy.rs"]
mod economy;
pub use economy::*;

#[path = "complete_trade.rs"]
mod trade;
pub use trade::*;

#[path = "complete_diplomacy.rs"]
mod diplomacy;
pub use diplomacy::*;

#[path = "complete_people.rs"]
mod people;
pub use people::*;

#[path = "complete_generals.rs"]
mod generals;
pub use generals::*;

#[path = "complete_projects.rs"]
mod projects;
pub use projects::*;

#[path = "complete_espionage.rs"]
mod espionage;
pub use espionage::*;

#[path = "complete_options.rs"]
mod options;
pub(crate) use options::*;
