//! Public-description civilization rules. Numeric values use the simulator's standard-speed economy.
//! Deterministic choices of free research boosts are simulator choices, not external policy decisions.
use super::{
    Ability, ContentKind,
    traits::{Trait, has},
};
use crate::model::DistrictKind;
use crate::rules::{CivilizationKind, LeaderKind};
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
fn identity(g: &Game, actor: PlayerId) -> Option<(Option<CivilizationKind>, Option<LeaderKind>)> {
    g.players
        .get(actor)
        .map(|p| (p.major_civilization(), p.leader))
}
fn owns(r: &Ruleset, g: &Game, actor: PlayerId, t: Trait) -> bool {
    g.players.get(actor).is_some_and(|p| has(r, p, t))
}
pub fn install(r: &mut Ruleset) {
    install_projects(r);
    use Trait::*;
    for (id, ability) in [
        (CivilizationKind::Arabia, LastProphet),
        (CivilizationKind::Aztec, FiveSuns),
        (CivilizationKind::Babylon, EnumaAnuEnlil),
        (CivilizationKind::Byzantium, Taxis),
        (CivilizationKind::Canada, FourFacesPeace),
        (CivilizationKind::Cree, Nihithaw),
        (CivilizationKind::England, WorkshopWorld),
        (CivilizationKind::Ethiopia, AksumiteLegacy),
        (CivilizationKind::Gaul, Hallstatt),
        (CivilizationKind::GranColombia, EjercitoPatriota),
        (CivilizationKind::Hungary, PearlDanube),
        (CivilizationKind::India, Dharma),
        (CivilizationKind::Khmer, GrandBarays),
        (CivilizationKind::Kongo, Nkisi),
        (CivilizationKind::Macedon, HellenisticFusion),
        (CivilizationKind::Mapuche, Toqui),
        (CivilizationKind::Mongolia, Ortoo),
        (CivilizationKind::Norway, Knarr),
        (CivilizationKind::Nubia, TaSeti),
        (CivilizationKind::Ottoman, GreatTurkishBombard),
        (CivilizationKind::Persia, Satrapies),
        (CivilizationKind::Phoenicia, MediterraneanColonies),
        (CivilizationKind::Portugal, CasaIndia),
        (CivilizationKind::Rome, RoadsRome),
        (CivilizationKind::Russia, MotherRussia),
        (CivilizationKind::Scotland, ScottishEnlightenment),
        (CivilizationKind::Scythia, PeopleSteppe),
        (CivilizationKind::Spain, TreasureFleet),
        (CivilizationKind::Sumeria, EpicQuest),
        (CivilizationKind::Sweden, NobelPrize),
        (CivilizationKind::Zulu, Isibongo),
    ] {
        if let Some(c) = r.civilizations.get_mut(id) {
            c.abilities.push(Ability::Rule(ability));
        }
    }
    for (id, ability) in [
        (LeaderKind::RoughRiderTeddy, RoughRider),
        (LeaderKind::AbrahamLincoln, Emancipation),
        (LeaderKind::Saladin, Righteousness),
        (LeaderKind::SultanSaladin, Victorious),
        (LeaderKind::JohnCurtin, CitadelCivilization),
        (LeaderKind::Montezuma, GiftsTlatoani),
        (LeaderKind::Hammurabi, NinuIluSirum),
        (LeaderKind::PedroIi, Magnanimous),
        (LeaderKind::BasilIi, Porphyrogennetos),
        (LeaderKind::Theodora, Metanoia),
        (LeaderKind::QinShiHuang, MandateHeaven),
        (LeaderKind::QinUnifier, ThirtySixStratagems),
        (LeaderKind::WuZetian, Entrapment),
        (LeaderKind::Poundmaker, FavorableTerms),
        (LeaderKind::Cleopatra, MediterraneanBride),
        (LeaderKind::PtolemaicCleopatra, ArrivalHapi),
        (LeaderKind::RamsesIi, AbuSimbel),
        (LeaderKind::Victoria, PaxBritannica),
        (LeaderKind::ElizabethI, DrakeLegacy),
        (LeaderKind::Eleanor, CourtLove),
        (LeaderKind::MenelikIi, CouncilMinisters),
        (LeaderKind::CatherineDeMedici, FlyingSquadron),
        (LeaderKind::MagnificentCatherine, Magnificences),
        (LeaderKind::Ambiorix, KingEburones),
        (LeaderKind::LudwigIi, SwanKing),
        (LeaderKind::SimonBolivar, CampanaAdmirable),
        (LeaderKind::Pericles, SurroundedGlory),
        (LeaderKind::Gorgo, Thermopylae),
        (LeaderKind::MatthiasCorvinus, RavenKing),
        (LeaderKind::Gandhi, Satyagraha),
        (LeaderKind::Chandragupta, Arthashastra),
        (LeaderKind::HojoTokimune, DivineWind),
        (LeaderKind::Tokugawa, Bakuhan),
        (LeaderKind::JayavarmanVii, MonasteriesKing),
        (LeaderKind::MvembaANzinga, ReligiousConvert),
        (LeaderKind::NzingaMbande, NdongoMatamba),
        (LeaderKind::Seondeok, Hwarang),
        (LeaderKind::Sejong, Hangul),
        (LeaderKind::Alexander, WorldsEnd),
        (LeaderKind::SundiataKeita, Sogolon),
        (LeaderKind::Lautaro, SwiftHawk),
        (LeaderKind::GenghisKhan, MongolHorde),
        (LeaderKind::Wilhelmina, RadioOranje),
        (LeaderKind::HaraldHardrada, ThunderboltNorth),
        (LeaderKind::VarangianHarald, VarangianGuard),
        (LeaderKind::Amanitore, KandakeMeroe),
        (LeaderKind::Suleiman, GrandVizier),
        (LeaderKind::SuleimanMuhtesem, Magnificent),
        (LeaderKind::Cyrus, FallBabylon),
        (LeaderKind::NaderShah, SwordPersia),
        (LeaderKind::Dido, FounderCarthage),
        (LeaderKind::Jadwiga, LithuanianUnion),
        (LeaderKind::JoaoIii, PortaCerco),
        (LeaderKind::JuliusCaesar, VeniVidiVici),
        (LeaderKind::RobertTheBruce, Bannockburn),
        (LeaderKind::Tomyris, KillerCyrus),
        (LeaderKind::PhilipIi, ElEscorial),
        (LeaderKind::Gilgamesh, Enkidu),
        (LeaderKind::Kristina, MinervaNorth),
        (LeaderKind::BaTrieu, DriveAggressors),
        (LeaderKind::Shaka, Amabutho),
    ] {
        if let Some(l) = r.leaders.get_mut(id) {
            l.abilities.push(Ability::Rule(ability));
        }
    }
    // Apply with the Court of Love and Enkidu consumer implementations.
    for (id, prefix) in [
        (LeaderKind::Eleanor, "Court of Love:"),
        (LeaderKind::Gilgamesh, "Adventures of Enkidu:"),
    ] {
        if let Some(l) = r.leaders.get_mut(id) {
            l.unsupported.retain(|gap| !gap.starts_with(prefix));
        }
    }
    // These descriptions predate the installed project and explicit rush consumers.
    if let Some(l) = r.leaders.get_mut(LeaderKind::Yongle) {
        l.unsupported.retain(|gap| !gap.starts_with("Lijia:"));
    }
    if let Some(l) = r.leaders.get_mut(LeaderKind::QinShiHuang) {
        l.unsupported
            .retain(|gap| gap != "The First Emperor: Builder wonder-rush action unsupported");
    }
    // These base-ability clauses now have conquest, recurring-city and reward consumers.
    // Keep the separate unique-infrastructure limitations in each definition.
    for (id, description) in [
        (
            CivilizationKind::Zulu,
            "Isibongo: garrison loyalty and conquest corps/army upgrades",
        ),
        (
            CivilizationKind::Ottoman,
            "Great Turkish Bombard: siege strength and conquest population/amenity/loyalty effects unsupported",
        ),
        (
            CivilizationKind::Canada,
            "Four Faces of Peace: surprise-war restrictions; diplomatic favor and competition bonuses",
        ),
    ] {
        if let Some(c) = r.civilizations.get_mut(id) {
            c.unsupported.retain(|gap| gap != description);
        }
    }
    if let Some(c) = r.civilizations.get_mut(CivilizationKind::Poland) {
        c.unsupported
            .retain(|gap| !gap.starts_with("Golden Liberty:"));
    }
    if let Some(l) = r.leaders.get_mut(LeaderKind::Jadwiga) {
        l.unsupported
            .retain(|gap| !gap.starts_with("Lithuanian Union:"));
    }
}

fn reward(r: &Ruleset, g: &mut Game, actor: PlayerId, value: Yields) {
    if let Some(p) = g.players.get_mut(actor) {
        p.add_generated_gold_saturating(value.gold);
        p.add_generated_faith(value.faith);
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
fn family(r: &Ruleset, kind: DistrictKind) -> DistrictKind {
    r.unique_districts
        .get(kind)
        .and_then(|u| u.replaces)
        .unwrap_or(kind)
}
fn city_building(g: &Game, c: &City, kind: crate::model::BuildingKind) -> bool {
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
        if p.technologies
            .contains(&crate::research::membership::TechnologyId::Steel)
        {
            700
        } else if p
            .technologies
            .contains(&crate::research::membership::TechnologyId::MetalCasting)
        {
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
        {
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

fn is_worship(kind: crate::model::BuildingKind) -> bool {
    crate::religion::is_worship_building(kind)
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
