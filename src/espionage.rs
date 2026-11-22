//! Approximate espionage with external mission, escape and promotion decisions.
mod additional_effects;
mod assessment;
mod context;
mod experience;
mod mechanics;
mod options;
use additional_effects::*;
use context::*;
pub(crate) use experience::initialize;
use experience::*;
use mechanics::*;
mod travel;
mod turns;
use crate::{ids::*, model::*, rules::*};
pub(crate) use options::Borrowed as Choices;
pub use options::action_options;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use travel::{Journey, TravelMode, TravelQuote};
pub use turns::{on_player_turn, on_round, reconcile, success_probability, validate_state};
pub(crate) use turns::{
    settle_closing_spies, settle_opening_siphons, settle_siphoned_city_gold, unit_removed,
};
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub spies: BTreeMap<UnitId, Spy>,
    sources: BTreeMap<PlayerId, BTreeMap<CityId, Sources>>,
    pursuit: BTreeMap<UnitId, Pursuit>,
    // Both Siphon Funds stores use whole Gold.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    siphon_estimates: BTreeMap<UnitId, i64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    siphon_debt: BTreeMap<CityId, SiphonDebt>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum Pursuit {
    // Keep reading the scalar counterspy ID used by older saves.
    Counterspy(UnitId),
    Loot {
        counterspy: Option<UnitId>,
        reward: Loot,
    },
}

impl Pursuit {
    fn counterspy(&self) -> Option<UnitId> {
        match self {
            Self::Counterspy(id) => Some(*id),
            Self::Loot { counterspy, .. } => *counterspy,
        }
    }

    fn retain_counterspy(&mut self, keep: impl Fn(UnitId) -> bool) -> bool {
        match self {
            Self::Counterspy(id) => keep(*id),
            Self::Loot { counterspy, .. } => {
                *counterspy = counterspy.filter(|&id| keep(id));
                true
            }
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct SiphonDebt {
    owner: PlayerId,
    gold: i64,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Sources {
    host: PlayerId,
    until: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Spy {
    pub owner: PlayerId,
    pub level: u8,
    pub promotions: BTreeSet<Promotion>,
    pub promotion_pending: bool,
    // Compatibility with snapshots that stored the source duration per agent.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sources_until: u32,
    #[serde(default)]
    pub promotion_offers: BTreeSet<Promotion>,
    pub status: MissionState,
    pub intel: Vec<DistrictIntel>,
}
fn is_zero(n: &u32) -> bool {
    *n == 0
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DistrictIntel {
    pub district: DistrictId,
    pub kind: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MissionState {
    Home,
    Traveling {
        city: CityId,
        owner: PlayerId,
        due: u32,
        /// The journey is absent for escape returns and older saved relocations.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        journey: Option<Journey>,
    },
    Establishing {
        city: CityId,
        owner: PlayerId,
        journey: Journey,
        due: u32,
    },
    Ready {
        city: CityId,
        owner: PlayerId,
    },
    Active {
        city: CityId,
        owner: PlayerId,
        mission: Mission,
        district: Option<DistrictId>,
        due: u32,
    },
    EscapeChoice {
        city: CityId,
        captor: PlayerId,
    },
    Captured {
        captor: PlayerId,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Mission {
    GainSources,
    ListeningPost,
    Counterspy,
    SiphonFunds,
    StealTechBoost,
    GreatWorkHeist,
    DisruptRocketry,
    BreachDam,
    SabotageProduction,
    RecruitPartisans,
    FomentUnrest,
    NeutralizeGovernor,
    FabricateScandal,
}
#[derive(Clone, Copy, Debug)]
pub struct MissionDef {
    pub mission: Mission,
    pub duration: u32,
    /// Success percentage for a Recruit without modifiers, or 100 for a guaranteed mission.
    pub base_success: u8,
    pub district: Option<&'static str>,
}
pub const MISSIONS: [MissionDef; 13] = [
    MissionDef {
        mission: Mission::GainSources,
        duration: 8,
        base_success: 100,
        district: None,
    },
    MissionDef {
        mission: Mission::ListeningPost,
        duration: 8,
        base_success: 100,
        district: None,
    },
    MissionDef {
        mission: Mission::Counterspy,
        duration: 16,
        base_success: 100,
        district: None,
    },
    MissionDef {
        mission: Mission::SiphonFunds,
        duration: 8,
        base_success: 50,
        district: Some("commercial_hub"),
    },
    MissionDef {
        mission: Mission::StealTechBoost,
        duration: 8,
        base_success: 37,
        district: Some("campus"),
    },
    MissionDef {
        mission: Mission::GreatWorkHeist,
        duration: 8,
        base_success: 25,
        district: Some("theater_square"),
    },
    MissionDef {
        mission: Mission::DisruptRocketry,
        duration: 8,
        base_success: 25,
        district: Some("spaceport"),
    },
    MissionDef {
        mission: Mission::BreachDam,
        duration: 8,
        base_success: 25,
        district: Some("dam"),
    },
    MissionDef {
        mission: Mission::SabotageProduction,
        duration: 8,
        base_success: 37,
        district: Some("industrial_zone"),
    },
    MissionDef {
        mission: Mission::RecruitPartisans,
        duration: 8,
        base_success: 16,
        district: Some("neighborhood"),
    },
    MissionDef {
        mission: Mission::FomentUnrest,
        duration: 8,
        base_success: 50,
        district: None,
    },
    MissionDef {
        mission: Mission::NeutralizeGovernor,
        duration: 8,
        base_success: 37,
        district: None,
    },
    MissionDef {
        mission: Mission::FabricateScandal,
        duration: 16,
        base_success: 50,
        district: None,
    },
];
pub fn mission_def(m: Mission) -> &'static MissionDef {
    MISSIONS.iter().find(|d| d.mission == m).unwrap()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Promotion {
    AceDriver,
    CatBurglar,
    ConArtist,
    Demolitions,
    Disguise,
    GuerillaLeader,
    RocketScientist,
    Seduction,
    Technologist,
    Quartermaster,
    CovertAction,
    LicenseToKill,
    Linguist,
    Polygraph,
    SatchelCharges,
    SmearCampaign,
    Surveillance,
}
pub const PROMOTIONS: [Promotion; 17] = [
    Promotion::AceDriver,
    Promotion::CatBurglar,
    Promotion::ConArtist,
    Promotion::Demolitions,
    Promotion::Disguise,
    Promotion::GuerillaLeader,
    Promotion::RocketScientist,
    Promotion::Seduction,
    Promotion::Technologist,
    Promotion::Quartermaster,
    Promotion::CovertAction,
    Promotion::LicenseToKill,
    Promotion::Linguist,
    Promotion::Polygraph,
    Promotion::SatchelCharges,
    Promotion::SmearCampaign,
    Promotion::Surveillance,
];
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EscapeRoute {
    Foot,
    Vehicle,
    Boat,
    Air,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Travel {
        spy: UnitId,
        city: CityId,
    },
    Start {
        spy: UnitId,
        mission: Mission,
        district: Option<DistrictId>,
    },
    Recall {
        spy: UnitId,
    },
    Escape {
        spy: UnitId,
        route: EscapeRoute,
    },
    Promote {
        spy: UnitId,
        promotion: Promotion,
    },
    Release {
        spy: UnitId,
    },
}
impl Command {
    pub(crate) fn spy(&self) -> UnitId {
        match *self {
            Self::Travel { spy, .. }
            | Self::Start { spy, .. }
            | Self::Recall { spy }
            | Self::Escape { spy, .. }
            | Self::Promote { spy, .. }
            | Self::Release { spy } => spy,
        }
    }
}

pub fn install_rules(rules: &mut Ruleset) {
    rules.units.insert(
        "spy".into(),
        UnitDef {
            worker: Default::default(),
            name: "Spy".into(),
            era: Era::Renaissance,
            class: UnitClass::Civilian,
            cost: 22500,
            maintenance: 400,
            movement: 1,
            sight: 0,
            requirements: Requirements {
                civic: Some("diplomatic_service".into()),
                ..Requirements::default()
            },
            ..UnitDef::default()
        },
    );
}
pub fn capacity(game: &Game, actor: PlayerId) -> usize {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    if !p.alive || p.kind != PlayerKind::Major {
        return 0;
    }
    ["diplomatic_service", "nationalism", "ideology", "cold_war"]
        .iter()
        .filter(|k| p.civics.contains(**k))
        .count()
        + usize::from(p.technologies.contains("computers"))
        + crate::civilization::complete::spy_capacity_bonus(game, actor)
        + usize::from(game.districts.iter().any(|(_, d)| {
            crate::production::district_operational(d)
                && game.cities.get(d.city).is_some_and(|c| c.owner == actor)
                && d.building_operational("intelligence_agency")
        }))
}
pub fn can_produce_spy(game: &Game, actor: PlayerId) -> bool {
    let living = game
        .units
        .iter()
        .filter(|(_, u)| u.owner == actor && u.kind == "spy")
        .count();
    let queued = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == actor && c.production == Some(Production::Unit("spy".into())))
        .count();
    living + queued < capacity(game, actor)
}
pub fn is_covert_unit(game: &Game, unit: UnitId) -> bool {
    game.units.get(unit).is_some_and(|u| u.kind == "spy")
}
pub fn is_deployed(game: &Game, unit: UnitId) -> bool {
    is_covert_unit(game, unit)
}
fn completed_commercial_hub(rules: &Ruleset, district: &District) -> bool {
    crate::production::district_completed(district)
        && crate::civilization::is_kind(
            rules,
            crate::civilization::ContentKind::District,
            &district.kind,
            "commercial_hub",
        )
}

fn own_spy(game: &Game, actor: PlayerId, id: UnitId) -> bool {
    game.units
        .get(id)
        .is_some_and(|u| u.kind == "spy" && u.owner == actor)
}
fn allowed_host(game: &Game, actor: PlayerId, host: PlayerId) -> bool {
    game.players.get(host).is_some_and(|p| {
        p.alive
            && match p.kind {
                PlayerKind::Major => !game
                    .diplomacy
                    .relation(actor, host)
                    .is_some_and(|r| r.alliance),
                PlayerKind::CityState => !crate::systems::is_at_war(game, actor, host),
                _ => false,
            }
    })
}

fn host_allows_mission(
    actor: PlayerId,
    owner: PlayerId,
    kind: PlayerKind,
    mission: Mission,
) -> bool {
    match kind {
        PlayerKind::Major if actor == owner => mission == Mission::Counterspy,
        PlayerKind::Major => !matches!(mission, Mission::Counterspy | Mission::FabricateScandal),
        PlayerKind::CityState => mission == Mission::FabricateScandal,
        _ => false,
    }
}

fn holds_prisoner(actor: PlayerId, spy: &Spy) -> bool {
    matches!(spy.status, MissionState::Captured { captor } if captor == actor)
}

fn can_recall(spy: &Spy) -> bool {
    !matches!(
        spy.status,
        MissionState::Captured { .. } | MissionState::EscapeChoice { .. }
    )
}

fn knows_escape_route(spy: &Spy, route: EscapeRoute) -> bool {
    route
        .district()
        .is_none_or(|kind| spy.intel.iter().any(|d| d.kind == kind))
}

fn location(s: &MissionState) -> Option<(CityId, PlayerId)> {
    match *s {
        MissionState::Ready { city, owner }
        | MissionState::Traveling { city, owner, .. }
        | MissionState::Establishing { city, owner, .. }
        | MissionState::Active { city, owner, .. } => Some((city, owner)),
        _ => None,
    }
}
pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    prepare(rules, game, actor, cmd).map(|_| ())
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<Plan, String> {
    if !game
        .players
        .get(actor)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
    {
        return Err("living major civilization required".into());
    }
    if let Command::Release { spy } = cmd {
        return if game
            .systems
            .espionage
            .spies
            .get(spy)
            .is_some_and(|s| holds_prisoner(actor, s))
        {
            Ok(Plan::Decision(cmd.clone()))
        } else {
            Err("not your prisoner".into())
        };
    }
    let id = cmd.spy();
    if !own_spy(game, actor, id) {
        return Err("owned spy required".into());
    }
    let s = game.systems.espionage.spies.get(&id);
    match cmd {
        Command::Travel { city, .. } => {
            return travel::prepare(game, actor, id, s, *city);
        }
        Command::Start {
            mission, district, ..
        } => {
            let (city, owner) =
                assessment::Assessment::truth(game, actor, id).start(*mission, *district)?;
            if *mission == Mission::SiphonFunds {
                let target = district
                    .and_then(|id| game.districts.get(id))
                    .filter(|d| d.city == city && completed_commercial_hub(rules, d))
                    .ok_or("completed Commercial Hub required")?;
                if crate::air::fallout_at(game, target.plot) {
                    return Err("Siphon Funds target has Fallout".into());
                }
            }
            let duration = mission_duration(rules, game, s.unwrap(), *mission, owner);
            return Ok(Plan::Start {
                spy: id,
                city,
                owner,
                mission: *mission,
                district: *district,
                due: game.turn.saturating_add(duration),
            });
        }
        Command::Recall { .. } => {
            if !s.is_some_and(can_recall) {
                return Err("spy cannot recall".into());
            }
        }
        Command::Escape { route, .. } => {
            let s = s.ok_or("spy not deployed")?;
            let MissionState::EscapeChoice { .. } = s.status else {
                return Err("no pending escape".into());
            };
            if !knows_escape_route(s, *route) {
                return Err("escape route requires a reconnoitered transport district".into());
            }
        }
        Command::Promote { promotion, .. } => {
            if s.is_none_or(|s| {
                !travel::idle(Some(s))
                    || !promotion_choices(s, all_promotions(rules, game, actor))
                        .any(|p| p == *promotion)
            }) {
                return Err("promotion unavailable".into());
            }
        }
        Command::Release { .. } => unreachable!(),
    }
    Ok(Plan::Decision(cmd.clone()))
}
fn fresh(owner: PlayerId) -> Spy {
    Spy {
        owner,
        level: 0,
        promotions: BTreeSet::new(),
        promotion_pending: false,
        sources_until: 0,
        promotion_offers: BTreeSet::new(),
        status: MissionState::Home,
        intel: vec![],
    }
}
pub(crate) fn return_home(game: &mut Game, spy: UnitId) {
    let s = game.systems.espionage.spies.get_mut(&spy).unwrap();
    s.status = MissionState::Home;
    s.intel.clear();
    s.sources_until = 0;
    game.systems.espionage.pursuit.remove(&spy);
    game.systems.espionage.siphon_estimates.remove(&spy);
}

/// Prepared against the current game and consumed immediately by the engine.
/// Only mission commitments need payloads; other decisions retain their command.
pub(crate) enum Plan {
    Travel {
        spy: UnitId,
        city: CityId,
        owner: PlayerId,
        journey: Journey,
        due: u32,
    },
    Start {
        spy: UnitId,
        city: CityId,
        owner: PlayerId,
        mission: Mission,
        district: Option<DistrictId>,
        due: u32,
    },
    Decision(Command),
}

pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    let plan = prepare(rules, game, actor, &cmd).expect("espionage command must be validated");
    apply_plan(rules, game, actor, plan)
}

pub(crate) fn apply_plan(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plan: Plan,
) -> Vec<String> {
    match plan {
        Plan::Travel {
            spy,
            city,
            owner,
            journey,
            due,
        } => {
            game.units.get_mut(spy).unwrap().resume_attention();
            initialize(game, spy, actor);
            return_home(game, spy);
            game.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::Traveling {
                city,
                owner,
                due,
                journey: Some(journey),
            };
        }
        Plan::Start {
            spy,
            city,
            owner,
            mission,
            district,
            due,
        } => {
            game.units.get_mut(spy).unwrap().resume_attention();
            game.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::Active {
                city,
                owner,
                mission,
                district,
                due,
            };
        }
        Plan::Decision(cmd) => apply_decision(rules, game, actor, cmd),
    }
    vec!["espionage decision applied".into()]
}

fn apply_decision(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) {
    match cmd {
        Command::Travel { .. } | Command::Start { .. } => {
            unreachable!("mission commitment requires plan")
        }
        Command::Recall { spy } => {
            game.units.get_mut(spy).unwrap().resume_attention();
            return_home(game, spy);
        }
        // Release targets a foreign prisoner, rather than ordering an owned unit.
        Command::Release { spy } => return_home(game, spy),
        Command::Promote { spy, promotion } => {
            game.units.get_mut(spy).unwrap().resume_attention();
            select_promotion(game, spy, promotion);
        }
        Command::Escape { spy, route } => {
            game.units.get_mut(spy).unwrap().resume_attention();
            let s = &game.systems.espionage.spies[&spy];
            let MissionState::EscapeChoice { city, captor } = s.status else {
                unreachable!()
            };
            let chance = route.escape_probability(s);
            let roll = game.rng.gameplay.below(100).unwrap();
            if roll < chance {
                if let Some(Pursuit::Loot { reward, .. }) =
                    game.systems.espionage.pursuit.remove(&spy)
                {
                    let promoted = matches!(reward, Loot::Gold(gold) if gold > 0);
                    reward.deliver(rules, game, actor, city, captor);
                    if promoted {
                        award_experience(game, spy);
                    }
                }
                let city = game.players.get(actor).unwrap().capital;
                let due = game.turn.saturating_add(duration(
                    route.turns(),
                    crate::environment::speed_percent(game),
                ));
                return_home(game, spy);
                if let Some(city) = city {
                    game.systems.espionage.spies.get_mut(&spy).unwrap().status =
                        MissionState::Traveling {
                            city,
                            owner: actor,
                            due,
                            journey: None,
                        };
                }
            } else {
                capture_or_kill(rules, game, spy, captor, roll >= 95);
            }
        }
    }
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let mut out = vec![];
    for (id, u) in game
        .units
        .iter()
        .filter(|(_, u)| u.owner == actor && u.kind == "spy")
    {
        let _ = u;
        out.extend(travel::legal_destinations(game, actor, id));
        out.push(Command::Recall { spy: id });
        for route in [
            EscapeRoute::Foot,
            EscapeRoute::Vehicle,
            EscapeRoute::Boat,
            EscapeRoute::Air,
        ] {
            out.push(Command::Escape { spy: id, route });
        }
        for promotion in PROMOTIONS {
            out.push(Command::Promote { spy: id, promotion });
        }
        if let Some(s) = game.systems.espionage.spies.get(&id) {
            for d in MISSIONS {
                out.push(Command::Start {
                    spy: id,
                    mission: d.mission,
                    district: None,
                });
                for intel in &s.intel {
                    out.push(Command::Start {
                        spy: id,
                        mission: d.mission,
                        district: Some(intel.district),
                    });
                }
            }
        }
    }
    for &spy in game.systems.espionage.spies.keys() {
        out.push(Command::Release { spy });
    }
    out.retain(|c| matches!(c, Command::Travel { .. }) || validate(rules, game, actor, c).is_ok());
    out
}
pub fn diplomatic_visibility(game: &Game, observer: PlayerId, target: PlayerId) -> i32 {
    game.systems.espionage.spies.values().filter_map(|s| {
        (s.owner == observer && matches!(s.status, MissionState::Active { owner, mission: Mission::ListeningPost, due, .. } if owner == target && due > game.turn))
            .then_some(if s.level >= 2 { 2 } else { 1 })
    }).max().unwrap_or(0)
}
/// Policy projection: only owned agents and prisoners held by the observer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Observation {
    pub agents: BTreeMap<UnitId, Spy>,
    pub prisoners: BTreeMap<UnitId, PlayerId>,
    pub capacity: usize,
    #[serde(default)]
    pub unrestricted_promotions: bool,
    #[serde(default)]
    pub prohibited_missions: BTreeSet<Mission>,
    #[serde(default)]
    pub barred_hosts: BTreeSet<PlayerId>,
    /// Current destination quotes for owned spies that can relocate now.
    #[serde(default)]
    pub travel_quotes: BTreeMap<UnitId, BTreeMap<CityId, TravelQuote>>,
    /// Current start-time estimates for established owned agents, by mission.
    /// Active due dates remain authoritative and are never recomputed.
    #[serde(default)]
    pub mission_turns: BTreeMap<UnitId, BTreeMap<Mission, u32>>,
}
pub fn observe(rules: &Ruleset, game: &Game, actor: PlayerId) -> Observation {
    let barred_hosts = game
        .players
        .get(actor)
        .into_iter()
        .flat_map(|p| p.met.iter().copied())
        .filter(|&host| !allowed_host(game, actor, host))
        .collect();
    Observation {
        travel_quotes: travel::observe(game, actor),
        mission_turns: game
            .systems
            .espionage
            .spies
            .iter()
            .filter(|(_, spy)| spy.owner == actor)
            .filter_map(|(&id, spy)| {
                let MissionState::Ready { owner, .. } = spy.status else {
                    return None;
                };
                Some((
                    id,
                    MISSIONS
                        .into_iter()
                        .filter(|d| {
                            host_allows_mission(
                                actor,
                                owner,
                                game.players
                                    .get(owner)
                                    .map_or(PlayerKind::Major, |p| p.kind),
                                d.mission,
                            )
                        })
                        .map(|d| {
                            (
                                d.mission,
                                mission_duration(rules, game, spy, d.mission, owner),
                            )
                        })
                        .collect(),
                ))
            })
            .collect(),
        agents: game
            .systems
            .espionage
            .spies
            .iter()
            .filter(|(_, s)| s.owner == actor)
            .map(|(&id, s)| {
                let mut s = s.clone();
                if let Some((city, _)) = location(&s.status)
                    && let Some(source) = game
                        .systems
                        .espionage
                        .sources
                        .get(&actor)
                        .and_then(|cities| cities.get(&city))
                {
                    s.sources_until = source.until;
                }
                (id, s)
            })
            .collect(),
        prisoners: game
            .systems
            .espionage
            .spies
            .iter()
            .filter(|(_, s)| holds_prisoner(actor, s))
            .map(|(&id, s)| (id, s.owner))
            .collect(),
        capacity: capacity(game, actor),
        unrestricted_promotions: all_promotions(rules, game, actor),
        prohibited_missions: MISSIONS
            .into_iter()
            .map(|d| d.mission)
            .filter(|&mission| !crate::congress::mission_allowed(game, mission))
            .collect(),
        barred_hosts,
    }
}
/// Rechecking production must not count the selected city's own queued agent twice.
pub fn can_produce_spy_in_city(game: &Game, actor: PlayerId, city: CityId) -> bool {
    let living = game
        .units
        .iter()
        .filter(|(_, u)| u.owner == actor && u.kind == "spy")
        .count();
    let queued_elsewhere = game
        .cities
        .iter()
        .filter(|(id, c)| {
            *id != city && c.owner == actor && c.production == Some(Production::Unit("spy".into()))
        })
        .count();
    living + queued_elsewhere < capacity(game, actor)
}
