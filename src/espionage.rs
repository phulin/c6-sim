//! Approximate espionage with external mission, escape and promotion decisions.
use crate::model::DistrictKind;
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
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use travel::{Journey, TravelMode, TravelQuote, TravelQuoteCertainty};
pub use turns::{on_player_turn, on_round, reconcile, success_probability, validate_state};
pub(crate) use turns::{
    settle_closing_spies, settle_opening_deployments, settle_opening_operations,
    settle_siphoned_city_gold, stock_alliance_type_changed, stock_city_transferred,
    stock_player_defeated, stock_stationed_spy_positions, unit_removed,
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
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    stock_experience: BTreeMap<UnitId, u32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    stock_promotion_selections: BTreeMap<PlayerId, BTreeMap<Promotion, u32>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    stock_escape_plots: BTreeMap<UnitId, PlotId>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    stock_deployment_order: Vec<UnitId>,
    // A lost custody record can still consume its home player's Spy capacity.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    stock_spies_without_return: Vec<StockSpyWithoutReturn>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StockSpyWithoutReturn {
    source: UnitId,
    unit: Unit,
    spy: Spy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    experience: Option<u32>,
}

impl State {
    fn forget_stock_deployment(&mut self, id: UnitId) {
        self.stock_deployment_order.retain(|&spy| spy != id);
    }

    pub(crate) fn owned_spy(&self, actor: PlayerId, id: UnitId) -> Option<&Spy> {
        self.spies.get(&id).filter(|spy| spy.owner == actor)
    }

    pub(crate) fn owned_spy_sources_until(&self, actor: PlayerId, id: UnitId) -> Option<u32> {
        let spy = self.owned_spy(actor, id)?;
        let network =
            location(&spy.status).and_then(|(city, _)| self.sources.get(&actor)?.get(&city));
        Some(network.map_or(spy.sources_until, |source| source.until))
    }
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
    pub promotion_offers: Vec<Promotion>,
    pub status: MissionState,
    pub intel: Vec<DistrictIntel>,
}
fn is_zero(n: &u32) -> bool {
    *n == 0
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DistrictIntel {
    pub district: DistrictId,
    pub kind: DistrictKind,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MissionState {
    Home,
    Traveling {
        city: CityId,
        owner: PlayerId,
        due: u32,
        /// Authored escape returns and older saved relocations omit the journey.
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
    pub district: Option<DistrictKind>,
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
        district: Some(DistrictKind::CommercialHub),
    },
    MissionDef {
        mission: Mission::StealTechBoost,
        duration: 8,
        base_success: 37,
        district: Some(DistrictKind::Campus),
    },
    MissionDef {
        mission: Mission::GreatWorkHeist,
        duration: 8,
        base_success: 25,
        district: Some(DistrictKind::TheaterSquare),
    },
    MissionDef {
        mission: Mission::DisruptRocketry,
        duration: 8,
        base_success: 25,
        district: Some(DistrictKind::Spaceport),
    },
    MissionDef {
        mission: Mission::BreachDam,
        duration: 8,
        base_success: 25,
        district: Some(DistrictKind::Dam),
    },
    MissionDef {
        mission: Mission::SabotageProduction,
        duration: 8,
        base_success: 37,
        district: Some(DistrictKind::IndustrialZone),
    },
    MissionDef {
        mission: Mission::RecruitPartisans,
        duration: 8,
        base_success: 16,
        district: Some(DistrictKind::Neighborhood),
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
fn owned_spy_count(game: &Game, actor: PlayerId) -> usize {
    game.units
        .unplaced_units_in_slot_order(actor)
        .filter(|(_, unit)| unit.kind == "spy")
        .count()
        + game
            .units
            .iter()
            .filter(|(_, u)| u.owner == actor && u.kind == "spy")
            .count()
        + game
            .systems
            .espionage
            .stock_spies_without_return
            .iter()
            .filter(|record| record.spy.owner == actor)
            .count()
}

pub fn can_produce_spy(game: &Game, actor: PlayerId) -> bool {
    let queued = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == actor && c.production == Some(Production::Unit("spy".into())))
        .count();
    owned_spy_count(game, actor) + queued < capacity(game, actor)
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
            district.kind.as_str(),
            DistrictKind::CommercialHub.as_str(),
        )
}

fn own_spy(game: &Game, actor: PlayerId, id: UnitId) -> bool {
    game.units
        .get(id)
        .is_some_and(|u| u.kind == "spy" && u.owner == actor)
}
fn owned_unplaced_spy(game: &Game, actor: PlayerId, id: UnitId) -> bool {
    game.units
        .unplaced(id)
        .is_some_and(|unit| unit.kind == "spy" && unit.owner == actor)
}

fn valid_spy_registration(game: &Game, spy: &Spy, id: UnitId) -> bool {
    own_spy(game, spy.owner, id)
        || (matches!(spy.status, MissionState::Home) && owned_unplaced_spy(game, spy.owner, id))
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

pub(crate) fn staged_mission_turns(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    mission: Mission,
) -> Option<u32> {
    let spy = game.systems.espionage.owned_spy(actor, id)?;
    let MissionState::Ready { owner, .. } = spy.status else {
        return None;
    };
    if owner != actor && !game.players.get(actor)?.met.contains(&owner) {
        return None;
    }
    let kind = game.players.get(owner)?.kind;
    host_allows_mission(actor, owner, kind, mission)
        .then(|| mission_duration(rules, game, spy, mission, owner))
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
        if !owned_unplaced_spy(game, actor, id) {
            return Err("owned spy required".into());
        }
        if !matches!(cmd, Command::Promote { .. }) {
            return Err("Spy requires placement for this order".into());
        }
    }
    let s = game.systems.espionage.spies.get(&id);
    match cmd {
        Command::Travel { city, .. } => {
            return travel::prepare(rules, game, actor, id, s, *city);
        }
        Command::Start {
            mission, district, ..
        } => {
            let (city, owner) =
                assessment::Assessment::truth(rules, game, actor, id).start(*mission, *district)?;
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
            assessment::Assessment::truth(rules, game, actor, id).escape(*route)?;
        }
        Command::Promote { promotion, .. } => {
            if s.is_none_or(|s| {
                !travel::idle(Some(s))
                    || !promotion_choices(rules, game, id, s).any(|p| p == *promotion)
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
        promotion_offers: Vec::new(),
        status: MissionState::Home,
        intel: vec![],
    }
}

pub(crate) fn award_promotion_experience(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    id: UnitId,
) {
    // Older saves can still have an owner slot for a Spy that is off the map.
    if game
        .systems
        .espionage
        .owned_spy(actor, id)
        .is_some_and(|spy| off_map_status(&spy.status))
    {
        return;
    }
    initialize(rules, game, id, actor);
    award_experience(rules, game, id);
}

pub(crate) fn acquired_promotion_count(game: &Game, spy: UnitId) -> u8 {
    game.systems
        .espionage
        .spies
        .get(&spy)
        .map_or(0, |record| record.promotions.len() as u8)
}

pub(crate) fn return_home(game: &mut Game, spy: UnitId) {
    let s = game.systems.espionage.spies.get_mut(&spy).unwrap();
    let released_owner = (game.ruleset_id == crate::content::STOCK_RULESET_ID
        && matches!(s.status, MissionState::Captured { .. }))
    .then_some(s.owner);
    s.status = MissionState::Home;
    s.intel.clear();
    s.sources_until = 0;
    game.systems.espionage.pursuit.remove(&spy);
    game.systems.espionage.siphon_estimates.remove(&spy);
    game.systems.espionage.stock_escape_plots.remove(&spy);
    game.systems.espionage.forget_stock_deployment(spy);
    if released_owner.is_some() {
        let spy_state = game.systems.espionage.spies.get_mut(&spy).unwrap();
        spy_state.promotion_pending = false;
        spy_state.promotion_offers.clear();
        game.systems.espionage.stock_experience.remove(&spy);
        restore_stock_selections(game, spy);
    }
    if let Some(owner) = released_owner
        && let Some(capital) = game
            .players
            .get(owner)
            .and_then(|player| player.capital)
            .and_then(|capital| game.cities.get(capital))
            .filter(|city| city.owner == owner)
    {
        let _ = game.units.relocate(spy, capital.plot);
    }
    game.units.reattach_owner_slot(spy);
}

pub(crate) fn release_prisoner(game: &mut Game, spy: UnitId) {
    let state = &mut game.systems.espionage;
    if state
        .spies
        .get(&spy)
        .is_some_and(|agent| matches!(agent.status, MissionState::Captured { .. }))
    {
        state
            .stock_spies_without_return
            .retain(|record| record.source != spy);
        return_home(game, spy);
    }
}

fn off_map_status(status: &MissionState) -> bool {
    matches!(
        status,
        MissionState::Traveling { .. } | MissionState::Captured { .. }
    )
}

fn stock_deployment(spy: &Spy) -> Option<(CityId, PlayerId, u32)> {
    match spy.status {
        MissionState::Traveling {
            city,
            owner,
            due,
            journey: Some(Journey::StockDeployment),
        } => Some((city, owner, due)),
        // Older stock snapshots omitted the journey for a return to the Spy's owner.
        MissionState::Traveling {
            city,
            owner,
            due,
            journey: None,
        } if owner == spy.owner => Some((city, owner, due)),
        _ => None,
    }
}

pub(crate) fn restore_legacy_detached_spies(rules: &Ruleset, game: &mut Game) {
    if travel::stock(rules) {
        let off_map = game
            .systems
            .espionage
            .spies
            .iter()
            .filter_map(|(&id, spy)| off_map_status(&spy.status).then_some(id));
        game.units.restore_legacy_detached_units(off_map);
    }
}

fn register_off_map(game: &mut Game, spy: UnitId) -> Option<PlayerId> {
    if game.ruleset_id != crate::content::STOCK_RULESET_ID
        || game
            .units
            .detached_owner_units()
            .is_some_and(|ids| ids.contains(&spy))
    {
        return None;
    }
    let owner = game.units.get(spy)?.owner;
    let facts = crate::lifecycle::held_unit_facts(game, spy);
    game.units.detach_owner_slot(spy, Some(facts));
    let state = &mut game.systems.espionage;
    if stock_deployment(&state.spies[&spy]).is_some() {
        state.stock_deployment_order.push(spy);
    }
    Some(owner)
}

fn send_off_map(rules: &Ruleset, game: &mut Game, spy: UnitId) {
    if let Some(owner) = register_off_map(game, spy) {
        crate::engine::defeat::settle_stock_after_unit_loss(rules, game, owner);
    }
}

/// Covert agents occupy their mission site while stationed in a city.
pub(crate) fn deployed_plot(game: &Game, id: UnitId) -> Option<PlotId> {
    let city = match game.systems.espionage.spies.get(&id)?.status {
        MissionState::Active { city, district, .. } => {
            if let Some(district) = district.and_then(|id| game.districts.get(id)) {
                return Some(district.plot);
            }
            city
        }
        MissionState::EscapeChoice { city, .. } => {
            if let Some(&plot) = game.systems.espionage.stock_escape_plots.get(&id) {
                return Some(plot);
            }
            city
        }
        MissionState::Ready { city, .. } | MissionState::Establishing { city, .. } => city,
        _ => return None,
    };
    game.cities.get(city).map(|city| city.plot)
}

/// Abort an active operation after its plot is lost to rising seas.
pub(crate) fn abort_submerged_operation(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    plot: PlotId,
) {
    if !game.units.contains(id) || !game.systems.espionage.spies.contains_key(&id) {
        return;
    }
    let tile_owner = game.board.get(plot).and_then(|tile| tile.owner);
    let host = game
        .cities
        .iter()
        .find(|(_, city)| tile_owner == Some(city.owner) && city.territory.contains(&plot));
    let Some((city, host)) = host else {
        crate::lifecycle::remove_unit(rules, game, id);
        return;
    };
    let (owner, center) = (host.owner, host.plot);
    return_home(game, id);
    game.systems.espionage.spies.get_mut(&id).unwrap().status = MissionState::Ready { city, owner };
    if let Some(unit) = game.units.relocate(id, center) {
        unit.embarked = false;
        unit.resume_attention();
    }
}

pub(crate) fn evacuate_to_capital(game: &mut Game, id: UnitId) {
    let owner = game.systems.espionage.spies[&id].owner;
    return_home(game, id);
    if let Some(city) = game.players.get(owner).and_then(|player| player.capital) {
        let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
        game.systems.espionage.spies.get_mut(&id).unwrap().status = MissionState::Traveling {
            city,
            owner,
            due: game.turn.saturating_add(1),
            journey: stock.then_some(Journey::StockDeployment),
        };
        register_off_map(game, id);
    }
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
            initialize(rules, game, spy, actor);
            return_home(game, spy);
            game.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::Traveling {
                city,
                owner,
                due,
                journey: Some(journey),
            };
            send_off_map(rules, game, spy);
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
        Command::Release { spy } => release_prisoner(game, spy),
        Command::Promote { spy, promotion } => {
            let finish_moves = travel::stock(rules)
                && crate::civilization::complete::promotion_ends_movement(
                    rules,
                    game.players.get(actor).unwrap(),
                );
            if let Some(unit) = game.units.get_mut(spy) {
                unit.resume_attention();
                if finish_moves {
                    unit.movement = crate::MovementPoints::ZERO;
                }
            } else if finish_moves {
                game.units
                    .unplaced_mut(spy)
                    .unwrap()
                    .readiness
                    .as_mut()
                    .unwrap()
                    .movement = crate::MovementPoints::ZERO;
            }
            select_promotion(rules, game, spy, promotion);
        }
        Command::Escape { spy, route } => {
            game.units.get_mut(spy).unwrap().resume_attention();
            let s = &game.systems.espionage.spies[&spy];
            let MissionState::EscapeChoice { city, captor } = s.status else {
                unreachable!()
            };
            if travel::stock(rules) {
                resolve_stock_escape(rules, game, spy, actor, city, captor, route);
                return;
            }
            let chance = route.escape_probability(s);
            let roll = game.rng.gameplay.below(100).unwrap();
            if roll < chance {
                if let Some(Pursuit::Loot { reward, .. }) =
                    game.systems.espionage.pursuit.remove(&spy)
                {
                    let promoted = matches!(reward, Loot::Gold(gold) if gold > 0);
                    reward.deliver(rules, game, actor, city, captor);
                    if promoted {
                        award_experience(rules, game, spy);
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

fn resolve_stock_escape(
    rules: &Ruleset,
    game: &mut Game,
    spy: UnitId,
    actor: PlayerId,
    city: CityId,
    captor: PlayerId,
    route: EscapeRoute,
) {
    match stock_escape_outcome(rules, game, spy, city, route) {
        EscapeOutcome::Killed => capture_or_kill(rules, game, spy, captor, true),
        EscapeOutcome::Captured => capture_or_kill(rules, game, spy, captor, false),
        EscapeOutcome::Escaped => {
            if let Some(Pursuit::Loot { reward, .. }) = game.systems.espionage.pursuit.remove(&spy)
                && reward.deliver(rules, game, actor, city, captor)
            {
                award_experience(rules, game, spy);
            }
            let Some(capital) = game
                .players
                .get(actor)
                .and_then(|p| p.capital)
                .filter(|&id| {
                    game.cities
                        .get(id)
                        .is_some_and(|capital| capital.owner == actor)
                })
            else {
                crate::lifecycle::remove_unit_with_delayed_owner_slot(rules, game, spy);
                return;
            };
            return_home(game, spy);
            game.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::Traveling {
                city: capital,
                owner: actor,
                due: game.turn.saturating_add(route.turns()),
                journey: Some(Journey::StockDeployment),
            };
            send_off_map(rules, game, spy);
        }
    }
}
pub fn diplomatic_visibility(game: &Game, observer: PlayerId, target: PlayerId) -> i32 {
    game.systems.espionage.spies.values().filter_map(|s| {
        (s.owner == observer && matches!(s.status, MissionState::Active { owner, mission: Mission::ListeningPost, due, .. } if owner == target && due > game.turn))
            .then_some(if s.level >= 2 { 2 } else { 1 })
    }).max().unwrap_or(0)
}
/// Rechecking production must not count the selected city's own queued agent twice.
pub fn can_produce_spy_in_city(game: &Game, actor: PlayerId, city: CityId) -> bool {
    let queued_elsewhere = game
        .cities
        .iter()
        .filter(|(id, c)| {
            *id != city && c.owner == actor && c.production == Some(Production::Unit("spy".into()))
        })
        .count();
    owned_spy_count(game, actor) + queued_elsewhere < capacity(game, actor)
}
