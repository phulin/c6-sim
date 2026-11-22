//! Player knowledge snapshots. Observing a game never reads RNG or reveals hidden truth.
pub use crate::engine::workers::Facts as WorkerFacts;
use crate::{
    environment::{CIRCUMNAVIGATION_KEY, HistoricMoment, historic_moment},
    geography::GroundSight,
    ids::*,
    model::*,
    rules::compiled_units::CompiledUnits,
    space_race::{ExpeditionDestination, SpaceRacePhase, expedition_destination},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub mod intelligence;
pub mod world_rankings;

/// Public foreign-city facts. Private city state exists only for owned entities.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CityView {
    pub owner: PlayerId,
    pub founder: PlayerId,
    pub name: String,
    pub plot: PlotId,
    pub population: u32,
    pub hp: i32,
    pub walls: i32,
    /// Whether this city is its current owner's seat.
    pub capital: bool,
    /// Whether this city has a protected capital claim.
    pub protected_capital: bool,
    pub owned: Option<City>,
}
impl CityView {
    fn new(
        rules: &crate::rules::Ruleset,
        game: &Game,
        id: CityId,
        city: &City,
        observer: PlayerId,
    ) -> Self {
        Self {
            owner: city.owner,
            founder: city.founder,
            name: city.name.clone(),
            plot: city.plot,
            population: city.population,
            hp: city.hp,
            walls: crate::fortifications::city_remaining(rules, game, id),
            capital: crate::capital::is_current(game, id),
            protected_capital: crate::capital::is_protected(game, id),
            owned: (city.owner == observer).then(|| city.clone()),
        }
    }
}
/// Visible military identity and health; movement, orders, charges and religion are private.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnitView {
    pub owner: PlayerId,
    pub kind: String,
    pub plot: PlotId,
    pub hp: i32,
    pub embarked: bool,
    /// Visible deployment, without exposing the aircraft home base or orders.
    #[serde(default)]
    pub patrolling: bool,
    /// Whether this visible aircraft is grounded at an intact Aerodrome or Airstrip.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grounded_at_airfield: bool,
    pub owned: Option<Shared<Unit>>,
}
impl UnitView {
    pub fn from_unit(unit: &Unit, observer: PlayerId) -> Self {
        Self::new(unit, (unit.owner == observer).then(|| unit.clone().into()))
    }

    fn from_shared_unit(unit: &Shared<Unit>, observer: PlayerId) -> Self {
        Self::new(unit, (unit.owner == observer).then(|| unit.clone()))
    }

    fn new(unit: &Unit, owned: Option<Shared<Unit>>) -> Self {
        Self {
            owner: unit.owner,
            kind: unit.kind.to_string(),
            plot: unit.plot,
            hp: unit.hp,
            embarked: unit.embarked,
            patrolling: false,
            grounded_at_airfield: false,
            owned,
        }
    }
}
/// Facts about a met player that are public or directly describe the observer's access.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KnownPlayerView {
    pub name: String,
    pub kind: PlayerKind,
    pub alive: bool,
    pub at_war: bool,
    pub open_borders: bool,
}

/// Borrowed public facts about a disclosed player and the actor's access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnownPlayer<'a> {
    pub name: &'a str,
    pub kind: PlayerKind,
    pub alive: bool,
    pub at_war: bool,
    /// Whether the actor can enter this player's territory under Open Borders.
    pub open_borders: bool,
}

impl From<KnownPlayer<'_>> for KnownPlayerView {
    fn from(player: KnownPlayer<'_>) -> Self {
        Self {
            name: player.name.to_owned(),
            kind: player.kind,
            alive: player.alive,
            at_war: player.at_war,
            open_borders: player.open_borders,
        }
    }
}

/// Project one contact after the caller has checked that its identity is disclosed.
pub(crate) fn known_player<'a>(
    rules: &crate::rules::Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: PlayerId,
) -> Option<KnownPlayer<'a>> {
    let player = game.players.get(id)?;
    Some(KnownPlayer {
        name: &player.name,
        kind: player.kind,
        alive: player.alive,
        at_war: crate::query::at_war(game, actor, id),
        open_borders: crate::diplomacy::has_open_borders(rules, game, id, actor),
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Observation {
    #[serde(default)]
    pub worker: Option<WorkerFacts>,
    /// Found City permission only for owned founding units at their current plots.
    /// This bounded UI fact may depend on hidden spacing obstructions; it does
    /// not reveal another city's identity, location, owner or other state.
    #[serde(default)]
    pub founding: BTreeMap<UnitId, crate::founding::Assessment>,
    pub domains: DomainViews,
    #[serde(default)]
    pub construction: Option<crate::query::construction::ConstructionFacts>,
    #[serde(default)]
    pub owned_districts: Vec<(DistrictId, District)>,
    #[serde(default)]
    pub known_players: BTreeMap<PlayerId, KnownPlayerView>,
    #[serde(default)]
    #[serde(with = "crate::cliffs::knowledge_serde")]
    pub known_cliff_edges: KnownCliffEdges,
    pub cliff_harbors: BTreeSet<PlotId>,
    pub known_river_edges: BTreeSet<(PlotId, PlotId)>,
    #[serde(default)]
    pub unit_movement: BTreeMap<UnitId, crate::query::MovementCapabilities>,
    #[serde(default)]
    pub embark_facilities: BTreeSet<PlotId>,
    #[serde(default)]
    pub movement_cost_profiles: BTreeMap<UnitId, crate::query::movement::MovementCostProfile>,
    /// Zone of Control facts of currently visible foreign units.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub zone_of_control_facts: BTreeMap<UnitId, crate::query::movement::ZoneOfControlFact>,
    #[serde(default)]
    pub owned_unit_stats: BTreeMap<UnitId, crate::query::UnitStats>,
    #[serde(default)]
    pub upgrade_facts: BTreeMap<UnitId, crate::unit_economy::UpgradeFacts>,
    /// Owned units whose visible local site is free of work restrictions.
    /// Capability, charge, resource, technology and city checks remain evaluator inputs.
    #[serde(default)]
    pub harvest_work: Option<BTreeSet<UnitId>>,
    #[serde(default)]
    pub pending_obligations: Vec<crate::engine::Obligation>,
    #[serde(default)]
    pub congress_ballots: Vec<crate::congress::BallotOptions>,
    /// Bounded primitive choices derived only from own state and visible local facts.
    #[serde(default)]
    pub action_choices: Option<Vec<crate::engine::Command>>,
    pub player_id: PlayerId,
    /// Own private state. Remembered plots and current sight are in the top-level fields.
    pub player: Player,
    /// Own active expedition's rate under the currently delivered city power.
    #[serde(default)]
    pub expedition_speed: Option<u32>,
    /// Own launched expedition's destination in hundredths of a light-year.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expedition_destination_hundredths: Option<ExpeditionDestination>,
    pub turn: u32,
    /// Public match settings shared by every player.
    #[serde(default, skip_serializing_if = "VictoryConditions::all_enabled")]
    pub victory_conditions: VictoryConditions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<crate::setup::DifficultySettings>,
    /// Game Speed percentage if it differs from Standard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_speed_percent: Option<u32>,
    /// The first absolute round without player decisions due to the match limit, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_limit: Option<u32>,
    pub width: u32,
    pub height: u32,
    pub wrap_x: bool,
    pub known_tiles: Shared<BTreeMap<PlotId, Plot>>,
    pub visible: Shared<BTreeSet<PlotId>>,
    /// Published foreign entity sightings for this player. Only current
    /// sightings describe live occupants. Last-seen records can outlast sight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_knowledge: Option<Shared<intelligence::PlayerEntityKnowledge>>,
    pub cities: Vec<(CityId, CityView)>,
    pub units: Vec<(UnitId, UnitView)>,
    /// Current civilian slots used by standalone Great People.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub great_person_occupants: Vec<crate::query::GreatPersonOccupant>,
    /// Only the observer's city assignments and growth counters.
    pub city_economy: crate::city_economy::State,
    /// Own aircraft/arsenal and currently visible fallout.
    pub air: crate::air::State,
    pub espionage: crate::espionage::Observation,
    pub geography: crate::geography::Observation,
}

/// Each domain exposes its own redacted view. Rules-dependent views are populated
/// by `observe_with_rules`; `None` explicitly means the view was not requested.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DomainViews {
    #[serde(default)]
    pub research_layout: Option<crate::research::layout::View>,
    #[serde(default)]
    pub research_trees: Option<crate::research::planning::View>,
    /// Derived current Appeal only for visible owned plots; absent means unassessed.
    #[serde(default)]
    pub derived_appeal: Option<BTreeMap<PlotId, i16>>,
    /// Owned Builders whose current visible site permits planting work. Park membership
    /// is allowed; this reveals no hidden resource or occupant identities.
    #[serde(default)]
    pub planting_sites: Option<BTreeSet<UnitId>>,
    /// Current Purchase button permissions, bounded to actor-known local lots
    /// adjacent to owned city territory. No hidden obstruction details are exposed.
    #[serde(default)]
    pub tile_purchases:
        Option<BTreeMap<CityId, BTreeMap<PlotId, crate::city_economy::PurchaseAssessment>>>,
    /// Current Swap choices for the observer's own cities, indexed by receiving city and plot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_swaps: Option<BTreeMap<CityId, BTreeMap<PlotId, CityId>>>,

    /// Current UI permission for actor-known air bases. None means not assessed.
    /// It reveals access/free-slot eligibility, never hidden occupant identities.
    #[serde(default)]
    pub air_rebase: Option<BTreeMap<UnitId, Vec<crate::air::Base>>>,
    /// Defense restrictions on visible landings near owned operational Airports.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub airlift_landing_restrictions: BTreeMap<PlotId, crate::air::AirliftLandingRestriction>,
    pub ordinary_content: Option<crate::ordinary_content::PolicyLoadoutView>,
    pub civilization: Option<crate::civilization::complete::Observation>,
    pub congress: Option<crate::congress::PublicView>,
    pub trade: Option<crate::trade::Observation>,
    pub religion: Option<crate::religion::Observation>,
    pub tactics: Option<crate::tactics::Observation>,
    pub npc: Option<crate::npc::Observation>,
    pub culture: Option<crate::culture::CultureObservation>,
    /// Public victory progress in full major-player observations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_rankings: Option<world_rankings::WorldRankings>,
    pub people: Option<crate::culture::PeopleObservation>,
    pub diplomacy: Option<crate::diplomacy::Observation>,
    pub environment: Option<crate::environment::EnvironmentObservation>,
    pub rock_bands: Option<crate::rock_bands::State>,
}

/// Knowledge gained by an attempted step, with strategic resources still redacted.
pub(crate) fn reveal_attempted_plot(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plot: PlotId,
) {
    let Some(mut known) = game.board.get(plot).cloned() else {
        return;
    };
    let Some(player) = game.players.get(actor) else {
        return;
    };
    if known
        .resource
        .as_ref()
        .and_then(|key| rules.resources.get(key))
        .and_then(|r| r.reveal_technology.as_ref())
        .is_some_and(|tech| !player.technologies.contains(tech))
        && !known
            .resource
            .as_ref()
            .is_some_and(|key| crate::culture::resource_revealed(game, actor, key))
    {
        known.resource = None;
    }
    let circumnavigated = completes_circumnavigation(game, actor, std::iter::once(plot));
    let player = game.players.get_mut(actor).unwrap();
    player.discovered.insert(plot);
    player.visible.insert(plot);
    player.known_plots.insert(plot, known);
    for next in game.board.neighbors(plot) {
        if player.visible.contains(&next) {
            let edge = crate::cliffs::edge(plot, next);
            player
                .known_cliff_edges
                .insert(edge, game.board.has_cliff(plot, next));
        }
    }
    if circumnavigated {
        historic_moment(game, actor, HistoricMoment::Circumnavigated);
    }
}

fn completes_circumnavigation(
    game: &Game,
    actor: PlayerId,
    revealed: impl ExactSizeIterator<Item = PlotId>,
) -> bool {
    let player = game.players.get(actor).expect("known explorer");
    let width = game.board.width;
    if player.kind != PlayerKind::Major
        || !player.alive
        || player.space_race != SpaceRacePhase::BeforeLaunch
        || player.discovered.len() + revealed.len() < width as usize
        || game
            .systems
            .environment
            .historic_moments
            .get(&actor)
            .is_some_and(|moments| moments.contains(CIRCUMNAVIGATION_KEY))
    {
        return false;
    }

    // A plot ID encodes its row and horizontal offset column. Probe each column
    // at most once and check the rest of the map only when coverage expands.
    let new_plot_columns: BTreeSet<_> = revealed
        .filter(|plot| !player.discovered.contains(plot))
        .map(|plot| plot.0 % width)
        .collect();
    let previously_charted = |column| {
        (0..game.board.height).any(|row| player.discovered.contains(&PlotId(row * width + column)))
    };
    new_plot_columns
        .iter()
        .any(|&column| !previously_charted(column))
        && (0..width).all(|column| new_plot_columns.contains(&column) || previously_charted(column))
}

/// Add satellite terrain without granting line of sight or updating stale intelligence.
pub(crate) fn reveal_explored_map(game: &mut Game, actor: PlayerId) {
    let player = game.players.get_mut(actor).expect("known satellite owner");
    for (index, plot) in game.board.plots.iter().enumerate() {
        let id = PlotId(index as u32);
        player.discovered.insert(id);
        player.known_plots.entry(id).or_insert_with(|| Plot {
            terrain: plot.terrain,
            hills: plot.hills,
            feature: plot.feature,
            river: plot.river,
            ..Plot::default()
        });
    }
}

/// Canonical foreign-unit visibility, shared by observations and target legality.
pub fn unit_visible(
    rules: &crate::rules::Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
) -> bool {
    let Some(player) = game.players.get(actor) else {
        return false;
    };
    let Some(unit) = game.units.get(id) else {
        return false;
    };
    unit_visible_in(rules, game, actor, (id, unit), &player.visible, None)
}
fn unit_visible_in(
    rules: &crate::rules::Ruleset,
    game: &Game,
    actor: PlayerId,
    target: (UnitId, &Unit),
    visible: &BTreeSet<PlotId>,
    carrier_ranges: Option<&BTreeMap<UnitId, u32>>,
) -> bool {
    let (id, unit) = target;
    if unit.owner == actor {
        return true;
    }
    visible.contains(&unit.plot)
        && foreign_unit_detectable(rules, game, id, unit, || {
            let emergency = crate::congress::emergency_vision_partners(game, actor);
            let detectors = game
                .units
                .iter()
                .filter(|(_, source)| source.owner == actor || emergency.contains(&source.owner));
            detects_concealed_at(rules, game, unit.plot, carrier_ranges, detectors)
        })
}

fn foreign_unit_detectable(
    rules: &crate::rules::Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    detected: impl FnOnce() -> bool,
) -> bool {
    if unit.kind == "spy" {
        return false;
    }
    if !crate::tactics::concealed(rules, game, id) {
        return true;
    }
    // Naval raiders reveal themselves after firing until their next activation.
    if rules
        .units
        .get(unit.kind.as_str())
        .is_some_and(|d| d.class == crate::rules::UnitClass::NavalRaider)
        && unit.attacks_remaining < crate::tactics::attacks_per_turn(game, id)
    {
        return true;
    }
    detected()
}

fn detects_concealed_at<'a>(
    rules: &crate::rules::Ruleset,
    game: &Game,
    plot: PlotId,
    carrier_ranges: Option<&BTreeMap<UnitId, u32>>,
    mut detectors: impl Iterator<Item = (UnitId, &'a Unit)>,
) -> bool {
    detectors.any(|(detector, own)| {
        let Some(source) = SightSource::from_unit(rules, game, detector, own) else {
            return false;
        };
        let distance = game.board.distance(source.plot, plot).unwrap_or(u32::MAX);
        distance <= 1
            || (crate::tactics::reveals_concealed(rules, game, detector)
                && crate::query::unit_sight_range_with_carriers(
                    rules,
                    game,
                    detector,
                    carrier_ranges,
                )
                .is_some_and(|range| distance <= range)
                && source.line.unobstructed(game, source.plot, plot))
    })
}

#[derive(Clone, Copy)]
enum SightLine {
    Ground,
    ThroughWoods,
    Flying,
}

impl SightLine {
    fn unobstructed(self, game: &Game, from: PlotId, to: PlotId) -> bool {
        matches!(self, Self::Flying)
            || crate::geography::line_of_sight_with_woods(
                game,
                from,
                to,
                matches!(self, Self::ThroughWoods),
            )
    }
}

struct SightSource {
    plot: PlotId,
    line: SightLine,
}

impl SightSource {
    fn from_unit(
        rules: &crate::rules::Ruleset,
        game: &Game,
        id: UnitId,
        unit: &Unit,
    ) -> Option<Self> {
        use crate::rules::{Domain, UnitClass};

        if unit.kind == "spy" {
            return None;
        }
        if let Some(definition) = rules.units.get(unit.kind.as_str())
            && definition.domain == Domain::Air
        {
            if definition.class != UnitClass::AirFighter || unit.hp <= 0 {
                return None;
            }
            return Some(Self {
                plot: game.systems.air.aircraft.get(&id)?.patrol?,
                line: SightLine::Flying,
            });
        }
        Some(Self::surface_at(game, id, unit.plot))
    }

    fn surface_at(game: &Game, id: UnitId, plot: PlotId) -> Self {
        Self {
            plot,
            line: if crate::tactics::has(game, id, "sentry") {
                SightLine::ThroughWoods
            } else {
                SightLine::Ground
            },
        }
    }
}

const CITY_SIGHT_RANGE: u32 = 3;

/// Sight sampled at waypoints that a prepared journey cleared.
pub(crate) struct PassageSight {
    pub actor: PlayerId,
    pub participants: Vec<UnitId>,
    pub waypoints: Vec<crate::query::movement::TransitWaypoint>,
}

impl PassageSight {
    pub(crate) fn sights<'a>(
        &'a self,
        rules: &'a crate::rules::Ruleset,
        game: &'a Game,
        id: UnitId,
    ) -> impl Iterator<Item = UnitSight<'a>> {
        let index = self.participants.iter().position(|&member| member == id);
        self.waypoints
            .iter()
            .filter_map(move |waypoint| self.sight_at(rules, game, id, index?, waypoint))
    }

    fn sight_at<'a>(
        &self,
        rules: &'a crate::rules::Ruleset,
        game: &'a Game,
        id: UnitId,
        index: usize,
        waypoint: &crate::query::movement::TransitWaypoint,
    ) -> Option<UnitSight<'a>> {
        unit_sight_at(
            rules,
            game,
            id,
            waypoint.plot,
            waypoint.embarked & (1 << index) != 0,
        )
    }
}

/// Refresh unit, city and shared sight using the simulator's terrain rules.
pub fn refresh_visibility(rules: &crate::rules::Ruleset, game: &mut Game) {
    refresh_visibility_with_passage(rules, game, None);
}

pub(crate) fn refresh_visibility_with_passage(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
) {
    let mut sites = intelligence::Sites::new(game);
    refresh(rules, game, passage, None, None, &mut sites);
}

pub(crate) fn refresh_visibility_with_sites(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    sites: &mut intelligence::Sites,
) {
    *sites = intelligence::Sites::new(game);
    refresh(rules, game, passage, None, None, sites);
}

/// Reuse published sight for observers whose sources are unaffected.
/// The caller supplies every owner whose source geometry could have changed.
pub(crate) fn refresh_visibility_for_owners(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    owners: &BTreeSet<PlayerId>,
) {
    let mut sites = intelligence::Sites::new(game);
    refresh(rules, game, passage, Some(owners), None, &mut sites);
}

/// Changed entity plots update observers whose own visibility stays fixed.
/// The caller also ensures board geometry and natural wonder placement are unchanged.
pub(crate) fn refresh_visibility_for_changes(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    owners: &BTreeSet<PlayerId>,
    changed_entities: &BTreeSet<PlotId>,
    moved_units: &BTreeSet<UnitId>,
    sites: &mut intelligence::Sites,
) -> bool {
    if !sites.update_units(game, moved_units, changed_entities) {
        return false;
    }
    refresh(
        rules,
        game,
        passage,
        Some(owners),
        Some(changed_entities),
        sites,
    );
    true
}

struct PlayerSight {
    actor: PlayerId,
    emergency_partners: Vec<PlayerId>,
    military_partners: Vec<PlayerId>,
    recalculate: bool,
}

impl PlayerSight {
    fn partners(&self) -> impl Iterator<Item = PlayerId> + Clone + '_ {
        self.emergency_partners
            .iter()
            .chain(&self.military_partners)
            .copied()
    }
}

fn suzerain_for_sight(game: &Game, city_state: PlayerId) -> Option<PlayerId> {
    let player = game.players.get(city_state)?;
    if player.kind != PlayerKind::CityState || !player.alive {
        return None;
    }
    crate::diplomacy::suzerain(game, city_state)
        .filter(|&actor| !crate::systems::is_at_war(game, actor, city_state))
}

// Freeze each needed player's independent sight before any contacts are resolved.
fn collect_base_sight(
    rules: &crate::rules::Ruleset,
    game: &Game,
    needed_bases: BTreeSet<PlayerId>,
    ground_sight: Option<&GroundSight>,
    carrier_ranges: &BTreeMap<UnitId, u32>,
    sites: &intelligence::Sites,
) -> BTreeMap<PlayerId, BTreeSet<PlotId>> {
    if needed_bases.is_empty() {
        return BTreeMap::new();
    }
    let mut base_sight: BTreeMap<_, _> = needed_bases
        .iter()
        .copied()
        .map(|id| (id, SightPlots::new(game.board.plots.len())))
        .collect();
    for (unit_id, unit) in sites.units_of(game, needed_bases.iter().copied()) {
        let visible = base_sight.get_mut(&unit.owner).expect("active sight owner");
        let Some(source) = SightSource::from_unit(rules, game, unit_id, unit) else {
            continue;
        };
        let range = crate::query::unit_sight_range_with_carriers(
            rules,
            game,
            unit_id,
            Some(carrier_ranges),
        )
        .unwrap_or(2);
        reveal_radius(
            ground_sight,
            &game.board,
            source.plot,
            range,
            source.line,
            visible,
        );
    }
    for (owner, plot) in crate::culture::all_people_sight_sources(game) {
        if let Some(visible) = base_sight.get_mut(&owner) {
            reveal_radius(
                ground_sight,
                &game.board,
                plot,
                2,
                SightLine::Ground,
                visible,
            );
        }
    }
    for (_, city) in game.cities.iter() {
        if let Some(visible) = base_sight.get_mut(&city.owner) {
            reveal_radius(
                ground_sight,
                &game.board,
                city.plot,
                CITY_SIGHT_RANGE,
                SightLine::Ground,
                visible,
            );
            for &plot in &city.territory {
                visible.record(plot);
            }
        }
    }
    base_sight
        .into_iter()
        .map(|(id, sight)| (id, sight.into_ordered()))
        .collect()
}

fn refresh(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    changed_owners: Option<&BTreeSet<PlayerId>>,
    changed_entities: Option<&BTreeSet<PlotId>>,
    sites: &mut intelligence::Sites,
) {
    let mut encountered_major = false;
    let plot_count = game.board.plots.len();
    let mut military_partners = BTreeMap::<_, Vec<_>>::new();
    for (a, b) in crate::diplomacy::alliances_sharing_visibility(game) {
        military_partners.entry(a).or_default().push(b);
        military_partners.entry(b).or_default().push(a);
    }
    // Include a dirty city-state even when its last city was removed.
    let mut suzerains: BTreeMap<_, _> = changed_owners
        .into_iter()
        .flatten()
        .map(|&owner| (owner, suzerain_for_sight(game, owner)))
        .collect();
    let affected_suzerains: BTreeSet<_> = suzerains.values().flatten().copied().collect();
    let mut suzerain_sources = BTreeMap::<_, Vec<_>>::new();
    for (_, city) in game.cities.iter() {
        if let Some(actor) = *suzerains
            .entry(city.owner)
            .or_insert_with(|| suzerain_for_sight(game, city.owner))
        {
            suzerain_sources.entry(actor).or_default().push(city.plot);
        }
    }

    let observers: Vec<_> = game
        .players
        .ids()
        .map(|actor| {
            let emergency_partners = crate::congress::emergency_vision_partners(game, actor);
            let military_partners = military_partners.remove(&actor).unwrap_or_default();
            let recalculate = changed_owners.is_none_or(|owners| {
                owners.contains(&actor)
                    || emergency_partners
                        .iter()
                        .chain(&military_partners)
                        .any(|partner| owners.contains(partner))
                    || affected_suzerains.contains(&actor)
            });
            PlayerSight {
                actor,
                emergency_partners,
                military_partners,
                recalculate,
            }
        })
        .collect();
    let needed_bases: BTreeSet<_> = observers
        .iter()
        .filter(|observer| observer.recalculate)
        .flat_map(|observer| std::iter::once(observer.actor).chain(observer.partners()))
        .filter(|id| game.players.get(*id).is_some())
        .collect();
    let ground_sight = sites.ground_sight();
    let carrier_ranges = crate::query::carrier_sight_ranges(rules, game);
    let base_sight = collect_base_sight(
        rules,
        game,
        needed_bases,
        ground_sight,
        &carrier_ranges,
        sites,
    );
    let mut waypoint_sight = Vec::new();
    let mut journey_sight = BTreeSet::new();
    if let Some(passage) = passage {
        for waypoint in &passage.waypoints {
            let mut known = SightPlots::new(plot_count);
            for (index, &unit) in passage.participants.iter().enumerate() {
                if let Some(sight) = passage.sight_at(rules, game, unit, index, waypoint) {
                    reveal_radius(
                        ground_sight,
                        &game.board,
                        sight.source.plot,
                        sight.range,
                        sight.source.line,
                        &mut known,
                    );
                }
            }
            let known = known.into_ordered();
            journey_sight.extend(known.iter().copied());
            waypoint_sight.push(known);
        }
    }
    let mut passage_players = BTreeSet::new();
    let mut cliff_sight = CliffSight::new(&game.board);
    let mut entity_knowledge = std::mem::take(&mut game.systems.entity_knowledge);
    for sight in observers {
        let id = sight.actor;
        let detects_in_passage =
            passage.is_some_and(|p| id == p.actor || sight.emergency_partners.contains(&p.actor));
        let partners = sight.partners();
        let passage_for_player =
            passage.filter(|p| id == p.actor || partners.clone().any(|partner| partner == p.actor));
        let new_visible = sight.recalculate.then(|| {
            let mut visible = base_sight[&id].clone();
            for partner in partners {
                if let Some(sight) = base_sight.get(&partner) {
                    visible.extend(sight.iter().copied());
                }
            }
            // Suzerainty adds city-center sight outside the shareable base sight.
            if let Some(centers) = suzerain_sources.get(&id) {
                let mut shared = SightPlots::new(plot_count);
                for plot in visible {
                    shared.record(plot);
                }
                for &center in centers {
                    reveal_radius(
                        sites.ground_sight(),
                        &game.board,
                        center,
                        CITY_SIGHT_RANGE,
                        SightLine::Ground,
                        &mut shared,
                    );
                }
                visible = shared.into_ordered();
            }
            visible
        });
        let observer = game.players.get(id).unwrap();
        let visible = new_visible.as_ref().unwrap_or(&observer.visible);
        let glimpsed = passage_for_player.map(|_| {
            passage_players.insert(id);
            visible
                .union(&journey_sight)
                .copied()
                .collect::<BTreeSet<_>>()
        });
        let observed = glimpsed.as_ref().unwrap_or(visible);
        let major_observer = observer.alive && observer.kind == PlayerKind::Major;
        // A moved detector can change targetability on plots where sight itself
        // remains unchanged. Other observers only need new or changed locations.
        let moved_detector = changed_owners.is_some_and(|owners| {
            owners.contains(&id)
                || sight
                    .emergency_partners
                    .iter()
                    .any(|partner| owners.contains(partner))
        });
        let dirty_visible = changed_entities
            .filter(|_| !moved_detector && passage_for_player.is_none())
            .filter(|_| entity_knowledge.for_player(id).is_some())
            .map(|changed| {
                let mut dirty: BTreeSet<_> = observed.intersection(changed).copied().collect();
                if sight.recalculate {
                    dirty.extend(visible.difference(&observer.visible).copied());
                }
                dirty
            });
        let assessed = dirty_visible.as_ref().unwrap_or(observed);
        let new_contacts =
            if sight.recalculate || dirty_visible.as_ref().is_none_or(|dirty| !dirty.is_empty()) {
                intelligence::Observer {
                    actor: id,
                    visible,
                    observed: assessed,
                    sight_changed: sight.recalculate,
                    reconcile_roster: changed_entities.is_none(),
                    passage: passage_for_player,
                    emergency_partners: &sight.emergency_partners,
                    detects_in_passage,
                    carrier_ranges: &carrier_ranges,
                }
                .update(rules, game, sites, entity_knowledge.for_player_mut(id))
            } else {
                Vec::new()
            };
        let circumnavigated = major_observer
            && observed != &*observer.visible
            && completes_circumnavigation(game, id, observed.iter().copied());
        if let Some(player) = game.players.get_mut(id) {
            let visible = new_visible.as_ref().unwrap_or(&player.visible);
            let observed = glimpsed.as_ref().unwrap_or(visible);
            cliff_sight.record(&game.board, visible, &mut player.known_cliff_edges);
            if passage_for_player.is_some() {
                for sight in &waypoint_sight {
                    cliff_sight.record(&game.board, sight, &mut player.known_cliff_edges);
                }
            }
            player.discovered.extend(observed.iter().copied());
            let revealed = game
                .systems
                .culture
                .people_effects
                .revealed_resources
                .get(&id);
            for &plot in observed {
                let Some(actual) = game.board.get(plot) else {
                    continue;
                };
                let hidden = actual.resource.as_ref().is_some_and(|resource| {
                    rules
                        .resources
                        .get(resource)
                        .and_then(|r| r.reveal_technology.as_ref())
                        .is_some_and(|tech| !player.technologies.contains(tech))
                        && !revealed.is_some_and(|resources| resources.contains(resource))
                });
                // Most visible plots are unchanged; skip cloning their remembered copy.
                if let Some(known) = player.known_plots.get(&plot)
                    && known_plot_matches(known, actual, hidden)
                {
                    continue;
                }
                let mut known = actual.clone();
                if hidden {
                    known.resource = None;
                }
                player.known_plots.insert(plot, known);
            }
            if let Some(visible) = new_visible {
                player.visible = visible.into();
            }
            player.met.extend(new_contacts.iter().copied());
        }
        if !new_contacts.is_empty() {
            crate::research_boosts::mark(game, id, crate::research_boosts::Source::Contacts);
        }
        let first_meets = game.systems.diplomacy.first_meet_envoys.len();
        let mut met_major = false;
        for target in new_contacts {
            crate::diplomacy::on_players_met(rules, game, id, target);
            if major_observer
                && game
                    .players
                    .get(target)
                    .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
            {
                historic_moment(game, id, HistoricMoment::MetCivilization { player: target });
                met_major = true;
            }
        }
        // A first encounter can change suzerainty and its associated holdings.
        if game.systems.diplomacy.first_meet_envoys.len() > first_meets {
            *sites = intelligence::Sites::new(game);
        }
        if met_major {
            encountered_major = true;
            let met = &game.players.get(id).unwrap().met;
            if game.players.iter().all(|(rival, p)| {
                rival == id || !p.alive || p.kind != PlayerKind::Major || met.contains(&rival)
            }) {
                historic_moment(game, id, HistoricMoment::MetAllCivilizations);
            }
        }
        if circumnavigated {
            historic_moment(game, id, HistoricMoment::Circumnavigated);
        }
    }
    game.systems.entity_knowledge = entity_knowledge;
    if encountered_major {
        crate::culture::settle_dominance(game);
    }
    crate::geography::refresh_discoveries_with_passage(
        rules,
        game,
        passage,
        &passage_players,
        &journey_sight,
    );
}

/// Whether remembered knowledge already equals the actual plot, with its resource
/// withheld when hidden.
fn known_plot_matches(known: &Plot, actual: &Plot, hidden: bool) -> bool {
    if !hidden {
        return known == actual;
    }
    known.resource.is_none()
        && Plot {
            resource: None,
            ..actual.clone()
        } == *known
}

/// Physical cliff sources and temporary sight marks for one refresh.
struct CliffSight {
    marks: Vec<u8>,
}

impl CliffSight {
    const CLIFF_START: u8 = 1;
    const VISIBLE: u8 = 2;

    fn new(board: &crate::hex::Board) -> Self {
        let mut marks = vec![0; board.plots.len()];
        for &(start, _) in &board.cliff_edges {
            if let Some(mark) = marks.get_mut(start.index()) {
                *mark = Self::CLIFF_START;
            }
        }
        Self { marks }
    }

    fn record(
        &mut self,
        board: &crate::hex::Board,
        visible: &BTreeSet<PlotId>,
        known: &mut KnownCliffEdges,
    ) {
        let Some(unique) = known.unique_mut() else {
            // While a snapshot is retained, detach only if an observed edge changed.
            let mut changed = Vec::new();
            self.visit_visible_edges(board, visible, |a, neighbors| {
                for &(b, cliff) in neighbors {
                    let edge = (a, b);
                    if known.get(&edge) != Some(&cliff) {
                        changed.push((edge, cliff));
                    }
                }
            });
            if !changed.is_empty() {
                known.extend(changed);
            }
            return;
        };
        let known = unique;
        // Walking both sorted sequences is cheaper when a large part of the known map
        // is visible. Sparse views use point updates to avoid traversing distant history.
        if known.is_empty() || known.len() > visible.len().saturating_mul(8) {
            self.visit_visible_edges(board, visible, |a, neighbors| {
                for &(b, cliff) in neighbors {
                    known.insert((a, b), cliff);
                }
            });
            return;
        }

        let mut remembered = known.iter_mut();
        let mut next = remembered.next();
        let mut newly_seen = Vec::new();
        self.visit_visible_edges(board, visible, |a, neighbors| {
            for &(b, cliff) in neighbors {
                let edge = (a, b);
                while next.as_ref().is_some_and(|entry| *entry.0 < edge) {
                    next = remembered.next();
                }
                if let Some((_, value)) = next.as_mut().filter(|entry| *entry.0 == edge) {
                    **value = cliff;
                    next = remembered.next();
                } else {
                    newly_seen.push((edge, cliff));
                }
            }
        });
        known.extend(newly_seen);
    }

    fn visit_visible_edges(
        &mut self,
        board: &crate::hex::Board,
        visible: &BTreeSet<PlotId>,
        mut record: impl FnMut(PlotId, &[(PlotId, bool)]),
    ) {
        let geometry = board.geometry();
        for &plot in visible {
            if let Some(mark) = self.marks.get_mut(plot.index()) {
                *mark |= Self::VISIBLE;
            }
        }
        for &a in visible {
            let Some(mark) = self.marks.get_mut(a.index()) else {
                continue;
            };
            *mark &= !Self::VISIBLE;
            let cliff_start = *mark & Self::CLIFF_START != 0;
            let mut neighbors = [(a, false); 4];
            let mut count = 0;
            geometry.visit_forward_neighbors(a, |b| {
                if self
                    .marks
                    .get(b.index())
                    .map_or_else(|| visible.contains(&b), |mark| mark & Self::VISIBLE != 0)
                {
                    neighbors[count] = (b, cliff_start && board.cliff_edges.contains(&(a, b)));
                    count += 1;
                }
            });
            if count != 0 {
                record(a, &neighbors[..count]);
            }
        }
    }
}

/// Temporary radius membership with only the visited plots to sort for publication.
struct SightPlots {
    marks: Vec<bool>,
    plots: Vec<PlotId>,
}

impl SightPlots {
    fn new(plot_count: usize) -> Self {
        Self {
            marks: vec![false; plot_count],
            plots: Vec::new(),
        }
    }

    fn contains(&self, plot: PlotId) -> bool {
        self.marks
            .get(plot.index())
            .copied()
            .unwrap_or_else(|| self.plots.contains(&plot))
    }

    fn record(&mut self, plot: PlotId) {
        if let Some(mark) = self.marks.get_mut(plot.index()) {
            if *mark {
                return;
            }
            *mark = true;
        }
        self.plots.push(plot);
    }

    fn into_ordered(self) -> BTreeSet<PlotId> {
        self.plots.into_iter().collect()
    }
}

fn reveal_radius(
    ground_sight: Option<&GroundSight>,
    board: &crate::hex::Board,
    center: PlotId,
    radius: u32,
    line: SightLine,
    visible: &mut SightPlots,
) {
    if board.get(center).is_none() {
        return;
    }
    let ground_sight = ground_sight.expect("invalid board dimensions");
    let geometry = ground_sight.geometry;
    let Some(hex) = geometry.hex(center) else {
        return;
    };
    let offset = radius as i32;
    for dq in -offset..=offset {
        for dr in (-offset).max(-dq - offset)..=offset.min(-dq + offset) {
            let target = crate::hex::Hex {
                q: hex.q + dq,
                r: hex.r + dr,
            };
            if let Some(p) = geometry.id_at(target)
                && !visible.contains(p)
                && (matches!(line, SightLine::Flying)
                    || ground_sight.unobstructed_in_radius(
                        board,
                        (center, hex),
                        (p, target),
                        radius,
                        matches!(line, SightLine::ThroughWoods),
                    ))
            {
                visible.record(p);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObservationMode {
    Basic,
    Movement,
    Decision(crate::policy::DecisionInputMode),
}

pub fn observe(
    rules: &crate::rules::Ruleset,
    game: &Game,
    player_id: PlayerId,
) -> Result<Observation, String> {
    let mut view = observe_base(rules, game, player_id, ObservationMode::Basic, None)?;
    view.expedition_speed = crate::space_race::expedition_speed(rules, game, player_id);
    Ok(view)
}

fn observe_base(
    rules: &crate::rules::Ruleset,
    game: &Game,
    player_id: PlayerId,
    mode: ObservationMode,
    unit_types: Option<&CompiledUnits<'_>>,
) -> Result<Observation, String> {
    let mut player = game.players.get(player_id).ok_or("unknown player")?.clone();
    let include_policy_facts = mode != ObservationMode::Movement;
    let include_borrowed =
        mode != ObservationMode::Decision(crate::policy::DecisionInputMode::StockOptional);
    if include_policy_facts {
        let mut governors = std::mem::take(&mut player.governors);
        crate::diplomacy::filter_observed_governor_history(&mut governors, &player);
        player.governors = governors;
        player.resources.retain(|key, _| {
            !rules
                .resources
                .get(key)
                .is_some_and(|resource| resource.class == crate::rules::ResourceClass::Luxury)
        });
        player
            .resources
            .extend(crate::resources::luxury_availability(
                rules, game, player_id,
            ));
    }
    let mut cities = Vec::new();
    let mut owned_districts = Vec::new();
    for (id, city) in game.cities.iter() {
        if city.owner == player_id {
            owned_districts.extend(city.districts.iter().filter_map(|&district_id| {
                let district = game.districts.get(district_id)?;
                (district.city == id).then(|| (district_id, district.clone()))
            }));
        } else if !player.visible.contains(&city.plot) {
            continue;
        }
        cities.push((id, CityView::new(rules, game, id, city, player_id)));
    }
    owned_districts.sort_unstable_by_key(|(id, _)| *id);
    let (city_economy, air, espionage, founding) = if include_policy_facts {
        let city_economy = if include_borrowed {
            let mut city_economy = game.systems.city_economy.clone();
            city_economy
                .cities
                .retain(|id, _| game.cities.get(*id).is_some_and(|c| c.owner == player_id));
            city_economy
        } else {
            Default::default()
        };
        let air = if include_borrowed {
            let mut air = game.systems.air.clone();
            air.aircraft
                .retain(|id, _| game.units.get(*id).is_some_and(|u| u.owner == player_id));
            air.arsenals.retain(|id, _| *id == player_id);
            air.fallout.retain(|id, _| player.visible.contains(id));
            air
        } else {
            Default::default()
        };
        let espionage = if include_borrowed {
            crate::espionage::observe(rules, game, player_id)
        } else {
            Default::default()
        };
        let founding = if include_borrowed {
            player
                .units
                .iter()
                .filter_map(|&id| {
                    crate::founding::assess(rules, game, player_id, id).map(|fact| (id, fact))
                })
                .collect()
        } else {
            BTreeMap::new()
        };
        (city_economy, air, espionage, founding)
    } else {
        Default::default()
    };
    let great_person_occupants =
        crate::query::great_person_occupants(game, |plot| player.visible.contains(&plot)).collect();
    let expedition_destination_hundredths =
        matches!(player.space_race, SpaceRacePhase::Expedition(_))
            .then(|| expedition_destination(game));
    let mut view = Observation {
        domains: DomainViews::default(),
        construction: None,
        owned_districts,
        known_players: player
            .met
            .iter()
            .filter_map(|&id| {
                known_player(rules, game, player_id, id).map(|contact| (id, contact.into()))
            })
            .collect(),
        known_cliff_edges: player.known_cliff_edges.clone(),
        cliff_harbors: crate::cliffs::own_harbors(game, player_id),
        known_river_edges: known_river_edges(game, &player.known_plots),
        founding,
        unit_movement: BTreeMap::new(),
        embark_facilities: BTreeSet::new(),
        movement_cost_profiles: BTreeMap::new(),
        zone_of_control_facts: BTreeMap::new(),
        owned_unit_stats: BTreeMap::new(),
        upgrade_facts: BTreeMap::new(),
        worker: None,
        harvest_work: None,
        pending_obligations: Vec::new(),
        congress_ballots: Vec::new(),
        action_choices: None,
        player_id,
        turn: game.turn,
        victory_conditions: game.world.victory_conditions.clone(),
        difficulty: game.world.difficulty,
        game_speed_percent: Some(crate::environment::speed_percent(game))
            .filter(|&speed| speed != 100),
        turn_limit: game
            .world
            .finite_turn_limit()
            .map(std::num::NonZeroU32::get),
        width: game.board.width,
        height: game.board.height,
        wrap_x: game.board.wrap_x,
        known_tiles: std::mem::take(&mut player.known_plots),
        visible: std::mem::take(&mut player.visible),
        player,
        expedition_speed: None,
        expedition_destination_hundredths,
        entity_knowledge: if include_policy_facts && include_borrowed {
            game.systems
                .entity_knowledge
                .shared_for_player(player_id)
                .cloned()
        } else {
            None
        },
        cities,
        units: Vec::new(),
        great_person_occupants,
        city_economy,
        air,
        espionage,
        geography: if include_policy_facts {
            crate::geography::observe(game, player_id)
        } else {
            crate::geography::Observation {
                wonders: crate::geography::observed_wonders(game, player_id),
                ..Default::default()
            }
        },
    };
    if mode == ObservationMode::Basic {
        view.units
            .extend(view.player.units.iter().filter_map(|&id| {
                let unit = game.units.shared(id)?;
                (unit.owner == player_id).then(|| (id, UnitView::from_shared_unit(unit, player_id)))
            }));
        view.units.sort_unstable_by_key(|(id, _)| *id);
    } else {
        populate_movement_facts(rules, game, player_id, &mut view, mode, unit_types);
    }
    Ok(view)
}

fn known_river_edges(
    game: &Game,
    known_tiles: &BTreeMap<PlotId, Plot>,
) -> BTreeSet<(PlotId, PlotId)> {
    let Some((&first, _)) = known_tiles.first_key_value() else {
        return BTreeSet::new();
    };
    let (&last, _) = known_tiles
        .last_key_value()
        .expect("nonempty plot knowledge");
    game.board
        .river_edges
        .range((first, PlotId(0))..=(last, PlotId(u32::MAX)))
        .filter(|(a, b)| known_tiles.contains_key(a) && known_tiles.contains_key(b))
        .copied()
        .collect()
}

fn populate_movement_facts(
    rules: &crate::rules::Ruleset,
    game: &Game,
    actor: PlayerId,
    view: &mut Observation,
    mode: ObservationMode,
    unit_types: Option<&CompiledUnits<'_>>,
) {
    let definition = |kind: &UnitKind| match unit_types {
        Some(unit_types) => unit_types.definition_for(kind),
        None => rules.units.get(kind.as_str()),
    };
    let archaeology_access =
        crate::ordinary_content::archaeologist_open_borders(rules, game, actor);
    let own_religions = view
        .player
        .units
        .iter()
        .filter_map(|&id| {
            let unit = game.units.get(id)?;
            (definition(&unit.kind)?.class == crate::rules::UnitClass::Religious)
                .then_some(unit.religion)
                .flatten()
        })
        .collect();
    for (id, unit) in game.units.iter_shared() {
        if !unit_visible_in(rules, game, actor, (id, unit), &view.visible, None) {
            continue;
        }
        let mut observed = UnitView::from_shared_unit(unit, actor);
        if let Some(aircraft) = game.systems.air.aircraft.get(&id) {
            observed.patrolling = aircraft.patrol.is_some();
            observed.grounded_at_airfield =
                !observed.patrolling && crate::air::grounded_at_airfield(rules, game, id, unit);
        }
        view.units.push((id, observed));
        if unit.owner == actor {
            if let Some(definition) = definition(&unit.kind)
                && let Some(capabilities) = crate::query::movement_capabilities_for_unit(
                    rules,
                    game,
                    id,
                    unit,
                    definition,
                    archaeology_access,
                )
            {
                view.unit_movement.insert(id, capabilities);
            }
            if let Some(profile) = crate::query::movement::cost_profile(rules, game, id) {
                view.movement_cost_profiles.insert(id, profile);
            }
            if let Some(stats) = crate::query::unit_stats(rules, game, id) {
                view.owned_unit_stats.insert(id, stats);
            }
            if let ObservationMode::Decision(decision) = mode
                && decision != crate::policy::DecisionInputMode::StockOptional
            {
                view.upgrade_facts
                    .insert(id, crate::unit_economy::adapter::upgrade_facts(game, id));
            }
        } else if let Some(fact) = definition(&unit.kind).and_then(|definition| {
            crate::query::movement::ZoneOfControlFact::from_unit(definition, unit, &own_religions)
        }) {
            view.zone_of_control_facts.insert(id, fact);
        }
    }
    let mut visible_owners: BTreeSet<_> = view
        .units
        .iter()
        .map(|(_, u)| u.owner)
        .chain(view.great_person_occupants.iter().map(|p| p.owner))
        .chain(view.cities.iter().map(|(_, c)| c.owner))
        .filter(|id| *id != actor)
        .collect();
    // Walk dense coverage in order and use point lookups when most knowledge is out of sight.
    let mut remembered = (view.visible.len().saturating_mul(2) >= view.known_tiles.len())
        .then(|| view.known_tiles.iter().peekable());
    for &plot in &view.visible {
        let known = if let Some(remembered) = &mut remembered {
            while remembered.next_if(|&(&id, _)| id < plot).is_some() {}
            remembered
                .next_if(|&(&id, _)| id == plot)
                .map(|(_, tile)| tile)
        } else {
            view.known_tiles.get(&plot)
        };
        // Only visible borders disclose their remembered owner and current access.
        if let Some(owner) = known.and_then(|tile| tile.owner).filter(|&id| id != actor) {
            visible_owners.insert(owner);
        }
        if game
            .board
            .get(plot)
            .is_some_and(|tile| crate::query::movement::embark_facility(game, tile))
        {
            view.embark_facilities.insert(plot);
        }
    }
    for id in visible_owners {
        if let std::collections::btree_map::Entry::Vacant(entry) = view.known_players.entry(id)
            && let Some(contact) = known_player(rules, game, actor, id)
        {
            entry.insert(contact.into());
        }
    }
}

/// Uses the same disclosed movement facts as a policy frame without computing
/// quotes, construction choices, research plans or intelligence operations.
pub(crate) fn observe_movement(
    rules: &crate::rules::Ruleset,
    game: &Game,
    actor: PlayerId,
) -> Result<Observation, String> {
    let mut view = observe_base(rules, game, actor, ObservationMode::Movement, None)?;
    view.construction = Some(crate::query::construction::ConstructionFacts {
        wonder_sites: crate::query::construction::observe_wonder_sites(game, actor),
        ..Default::default()
    });
    view.domains.congress = Some(crate::congress::observe_movement(game, actor));
    view.domains.trade = Some(crate::trade::observe_routes(rules, game, actor));
    view.domains.tactics = Some(crate::tactics::observe_movement(rules, game, actor));
    view.domains.npc = Some(crate::npc::observe_movement(game, actor));
    Ok(view)
}

/// Full external-policy view, assembled only through each domain's visibility contract.
pub fn observe_with_rules(
    rules: &crate::rules::Ruleset,
    game: &Game,
    actor: PlayerId,
) -> Result<Observation, String> {
    observe_decision(
        rules,
        game,
        actor,
        crate::policy::DecisionInputMode::Full,
        None,
    )
}

pub(crate) fn observe_decision(
    rules: &crate::rules::Ruleset,
    game: &Game,
    actor: PlayerId,
    mode: crate::policy::DecisionInputMode,
    indexes: Option<&crate::policy::DecisionIndexes<'_, '_>>,
) -> Result<Observation, String> {
    use crate::policy::DecisionInputMode;

    let full_observation = mode == DecisionInputMode::Full;
    let include_borrowed = mode != DecisionInputMode::StockOptional;
    let mut view = observe_base(
        rules,
        game,
        actor,
        ObservationMode::Decision(mode),
        indexes.map(|indexes| indexes.unit_types),
    )?;
    let compiled = indexes.map(|indexes| indexes.research);
    let air_access = crate::air::BaseAccessIndex::new(rules, game, actor);
    if include_borrowed {
        // Both WMD and environmental radiation share the same visible cleanup facts.
        for (&plot, hazard) in &game.systems.environment.hazards {
            if view.visible.contains(&plot) && hazard.fallout_until > game.turn {
                view.air
                    .fallout
                    .entry(plot)
                    .and_modify(|until| *until = (*until).max(hazard.fallout_until))
                    .or_insert(hazard.fallout_until);
            }
        }
    }
    view.construction = Some(match mode {
        DecisionInputMode::Full => crate::query::construction::observe_facts_with_air_access(
            rules,
            game,
            actor,
            &air_access,
        ),
        DecisionInputMode::Managed => crate::query::construction::observe_decision_facts(
            rules,
            game,
            &air_access,
            &view,
            indexes.map(|indexes| &indexes.construction),
        ),
        DecisionInputMode::StockOptional => {
            optional_construction_facts(rules, game, actor, &air_access)
        }
    });
    view.pending_obligations = crate::engine::observed_obligations(rules, game, actor);
    let environment = crate::environment::observation(rules, game, actor);
    if include_borrowed {
        view.congress_ballots = crate::congress::ballot_options(rules, game, actor);
        view.expedition_speed =
            crate::space_race::expedition_speed_with_power(game, actor, |city| {
                environment
                    .power
                    .get(&city)
                    .is_some_and(|power| power.supplied >= power.demand)
            });
        view.harvest_work = Some(crate::engine::observed_harvest_work(game, actor));
    }
    view.worker = Some(crate::engine::workers::observe(
        rules,
        game,
        &view,
        include_borrowed,
    ));
    let culture = crate::culture::observation_with_rules(rules, game, actor);
    let world_rankings = if full_observation {
        world_rankings::observe(rules, game, actor, &culture)
    } else {
        None
    };
    view.domains = DomainViews {
        research_layout: full_observation
            .then(|| crate::research::layout::observe(rules, game, &view.player)),
        research_trees: include_borrowed.then(|| match compiled {
            Some(graph) => graph.observe(game, &view.player),
            None => crate::research::planning::observe(rules, game, &view.player),
        }),
        derived_appeal: Some(
            view.visible
                .iter()
                .copied()
                .filter(|id| game.board.get(*id).is_some_and(|p| p.owner == Some(actor)))
                .map(|id| (id, crate::geography::appeal_value(game, id)))
                .collect(),
        ),
        planting_sites: Some(
            view.units
                .iter()
                .filter(|(_, u)| u.owned.as_ref().is_some_and(|u| u.kind == "builder"))
                .filter(|(id, _)| crate::vegetation::planting_ready_site(game, actor, *id))
                .map(|(id, _)| *id)
                .collect(),
        ),
        tile_purchases: include_borrowed
            .then(|| crate::city_economy::purchase_permissions(rules, game, &view)),
        tile_swaps: include_borrowed.then(|| crate::city_economy::swap_permissions(game, actor)),
        air_rebase: include_borrowed
            .then(|| crate::air::rebase_permissions(rules, game, &view, &air_access)),
        airlift_landing_restrictions: if include_borrowed {
            crate::air::observe_airlift_restrictions(rules, game, &view)
        } else {
            Default::default()
        },
        ordinary_content: if view.player.kind == PlayerKind::Major {
            Some(crate::ordinary_content::policy_loadout(rules, game, actor)?)
        } else {
            None
        },
        civilization: Some(crate::civilization::complete::observe(game, actor)),
        congress: Some(crate::congress::observe(rules, game, actor)),
        trade: Some(if include_borrowed {
            crate::trade::observe(rules, game, actor)
        } else {
            crate::trade::observe_routes(rules, game, actor)
        }),
        religion: include_borrowed
            .then(|| crate::religion::observe(rules, game, actor))
            .flatten(),
        tactics: Some(crate::tactics::observe_with_borrowed_orders(
            rules,
            game,
            actor,
            include_borrowed,
        )),
        npc: Some(if include_borrowed {
            crate::npc::observe(game, actor)
        } else {
            crate::npc::observe_movement(game, actor)
        }),
        culture: Some(culture),
        world_rankings,
        people: Some(crate::culture::observe_people(game, actor)),
        diplomacy: if include_borrowed {
            Some(crate::diplomacy::observe_with_rules(rules, game, actor))
        } else {
            crate::diplomacy::observe_paradrop_territory(rules, game, &view)
        },
        environment: Some(environment),
        rock_bands: Some(crate::rock_bands::observation(rules, game, actor)),
    };
    view.action_choices = Some(crate::engine::observed_primitive_choices(
        rules,
        game,
        &view,
        include_borrowed,
    ));
    Ok(view)
}

fn optional_construction_facts(
    rules: &crate::rules::Ruleset,
    game: &Game,
    actor: PlayerId,
    air_access: &crate::air::BaseAccessIndex<'_>,
) -> crate::query::construction::ConstructionFacts {
    use crate::query::construction::{
        CityConstructionFacts, ConstructionFacts, observe_wonder_sites,
    };

    let mut facts = ConstructionFacts {
        wonder_sites: observe_wonder_sites(game, actor),
        ..Default::default()
    };
    // Culture commands can deploy these units outside ordinary acquisition.
    if ["naturalist", "rock_band"].into_iter().any(|key| {
        rules
            .units
            .get(key)
            .is_some_and(|unit| unit.domain == crate::rules::Domain::Air)
    }) {
        for (city, _) in game.cities.iter().filter(|(_, city)| city.owner == actor) {
            let air_deployment_plots = crate::air::recruitment_slots(
                rules,
                game,
                city,
                |base| crate::air::occupancy(game, base),
                Some(air_access),
            )
            .map(|(_, plot)| plot)
            .collect();
            facts.cities.insert(
                city,
                CityConstructionFacts {
                    air_deployment_plots,
                    ..Default::default()
                },
            );
        }
    }
    facts
}

/// Sight permitted to a single observer, including that observer's concealment detection.
pub fn unit_spots(
    rules: &crate::rules::Ruleset,
    game: &Game,
    observer: UnitId,
    target: UnitId,
) -> bool {
    unit_sight(rules, game, observer).is_some_and(|sight| sight.spots(target))
}

/// Immutable sight facts shared by the targets of one observer at a decision boundary.
pub(crate) struct UnitSight<'a> {
    rules: &'a crate::rules::Ruleset,
    game: &'a Game,
    source: SightSource,
    range: u32,
    reveals_concealed: bool,
}

pub(crate) fn unit_sight<'a>(
    rules: &'a crate::rules::Ruleset,
    game: &'a Game,
    observer: UnitId,
) -> Option<UnitSight<'a>> {
    let unit = game.units.get(observer)?;
    Some(UnitSight::from_source(
        rules,
        game,
        observer,
        SightSource::from_unit(rules, game, observer, unit)?,
        crate::query::unit_sight_range(rules, game, observer)?,
    ))
}

/// Local Alert geometry only. Based aircraft are not ordinary sight sources.
pub(crate) fn based_aircraft_alert_sight<'a>(
    rules: &'a crate::rules::Ruleset,
    game: &'a Game,
    observer: UnitId,
) -> Option<UnitSight<'a>> {
    use crate::rules::Domain;

    let unit = game.units.get(observer)?;
    let definition = rules.units.get(unit.kind.as_str())?;
    let aircraft = game.systems.air.aircraft.get(&observer)?;
    if definition.domain != Domain::Air
        || !definition.can_alert
        || unit.hp <= 0
        || aircraft.patrol.is_some()
    {
        return None;
    }
    let (owner, plot, _) = crate::air::base_info(rules, game, aircraft.base)?;
    if owner.is_some_and(|owner| owner != unit.owner) {
        return None;
    }
    Some(UnitSight::from_source(
        rules,
        game,
        observer,
        SightSource::surface_at(game, observer, plot),
        crate::query::unit_sight_range(rules, game, observer)?,
    ))
}

fn unit_sight_at<'a>(
    rules: &'a crate::rules::Ruleset,
    game: &'a Game,
    observer: UnitId,
    plot: PlotId,
    embarked: bool,
) -> Option<UnitSight<'a>> {
    let unit = game.units.get(observer)?;
    let mut source = SightSource::from_unit(rules, game, observer, unit)?;
    source.plot = plot;
    Some(UnitSight::from_source(
        rules,
        game,
        observer,
        source,
        crate::query::unit_sight_range_with_embarkation(rules, game, observer, embarked)?,
    ))
}

impl<'a> UnitSight<'a> {
    fn from_source(
        rules: &'a crate::rules::Ruleset,
        game: &'a Game,
        observer: UnitId,
        source: SightSource,
        range: u32,
    ) -> Self {
        Self {
            rules,
            game,
            source,
            range,
            reveals_concealed: crate::tactics::reveals_concealed(rules, game, observer),
        }
    }

    fn visible_distance(&self, plot: PlotId) -> Option<u32> {
        let distance = self.game.board.distance(self.source.plot, plot)?;
        (distance <= self.range
            && self
                .source
                .line
                .unobstructed(self.game, self.source.plot, plot))
        .then_some(distance)
    }

    pub(crate) fn sees_plot(&self, plot: PlotId) -> bool {
        self.visible_distance(plot).is_some()
    }

    fn detects_at(&self, plot: PlotId) -> bool {
        self.visible_distance(plot)
            .is_some_and(|distance| distance <= 1 || self.reveals_concealed)
    }

    pub(crate) fn spots(&self, target: UnitId) -> bool {
        let Some(unit) = self
            .game
            .units
            .get(target)
            .filter(|unit| unit.kind != "spy")
        else {
            return false;
        };
        let Some(distance) = self.visible_distance(unit.plot) else {
            return false;
        };
        !crate::tactics::concealed(self.rules, self.game, target)
            || distance <= 1
            || self.reveals_concealed
            || (self
                .rules
                .units
                .get(unit.kind.as_str())
                .is_some_and(|d| d.class == crate::rules::UnitClass::NavalRaider)
                && unit.attacks_remaining < crate::tactics::attacks_per_turn(self.game, target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sight_scenario(rules: &crate::rules::Ruleset, city_states: u32) -> Game {
        let mut game = crate::setup::new_game(
            rules,
            crate::setup::GameConfig {
                major_players: 3,
                city_states,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        game.board = crate::hex::Board::new(18, 1, false, Plot::default());
        game.units = Default::default();
        game.cities = Default::default();
        game.districts = Default::default();
        game.systems.geography = Default::default();
        game.systems.entity_knowledge = Default::default();
        game.systems.diplomacy.first_meet_envoys.clear();
        game.flow.pending_events.clear();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.cities.clear();
            player.capital = None;
            player.met.clear();
            player.envoys.clear();
            player.visible.clear();
            player.discovered.clear();
            player.known_plots.clear();
            player.known_cliff_edges.clear();
        }
        game
    }

    fn add_sight_unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: &str) -> UnitId {
        crate::lifecycle::insert_unit(
            game,
            Unit {
                owner,
                plot,
                kind: kind.into(),
                hp: 100,
                ..Unit::default()
            },
        )
    }

    #[test]
    fn observations_share_game_state_and_survive_execution() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (actor, rival) = (PlayerId(0), PlayerId(1));
        let (start, destination, coast, frontier, hidden) =
            (PlotId(1), PlotId(2), PlotId(3), PlotId(4), PlotId(12));
        game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
        game.board.get_mut(frontier).unwrap().hills = true;
        game.board.get_mut(frontier).unwrap().resource = Some("iron".into());
        assert!(game.board.set_cliff(coast, frontier, true));
        let own_unit = add_sight_unit(&mut game, actor, start, "warrior");
        game.units
            .get_mut(own_unit)
            .unwrap()
            .reset_movement(crate::MovementPoints::from_whole(2));
        let public_unit = add_sight_unit(&mut game, rival, PlotId(0), "warrior");
        let hidden_unit = add_sight_unit(&mut game, rival, hidden, "warrior");
        refresh_visibility(&rules, &mut game);
        let player = game.players.get(actor).unwrap();
        let before = observe_with_rules(&rules, &game, actor).unwrap();
        let basic = observe(&rules, &game, actor).unwrap();
        let movement = observe_movement(&rules, &game, actor).unwrap();
        for view in [&before, &basic, &movement] {
            let owned = view.units.iter().find(|(id, _)| *id == own_unit).unwrap();
            assert!(std::ptr::eq(
                owned.1.owned.as_deref().unwrap(),
                game.units.get(own_unit).unwrap(),
            ));
            assert!(std::ptr::eq(&*view.known_tiles, &*player.known_plots));
            assert!(std::ptr::eq(
                &*view.known_cliff_edges,
                &*player.known_cliff_edges
            ));
            assert!(std::ptr::eq(&*view.visible, &*player.visible));
            assert!(view.player.known_plots.is_empty());
            assert!(view.player.visible.is_empty());
            assert!(std::ptr::eq(
                &*view.known_cliff_edges,
                &*view.player.known_cliff_edges
            ));
            assert!(!view.visible.contains(&frontier));
            assert!(view.units.iter().all(|(id, _)| *id != hidden_unit));
        }
        assert!(
            before
                .units
                .iter()
                .any(|(id, unit)| *id == public_unit && unit.owned.is_none())
        );
        let serialized = serde_json::to_string(&before).unwrap();
        let mut simulator = crate::engine::Simulator {
            rules: rules.into(),
            game,
        };
        refresh_visibility_for_owners(
            &simulator.rules,
            &mut simulator.game,
            None,
            &BTreeSet::new(),
        );
        let player = simulator.game.players.get(actor).unwrap();
        assert!(std::ptr::eq(&*before.known_tiles, &*player.known_plots));
        assert!(std::ptr::eq(
            &*before.known_cliff_edges,
            &*player.known_cliff_edges
        ));
        simulator
            .execute(
                actor,
                crate::engine::Command::MoveUnit {
                    unit: own_unit,
                    to: destination,
                },
            )
            .unwrap();
        let after = observe_with_rules(&simulator.rules, &simulator.game, actor).unwrap();
        assert_eq!(serde_json::to_string(&before).unwrap(), serialized);
        assert_eq!(before.units[0].1.owned.as_ref().unwrap().plot, start);
        assert_eq!(after.units[0].1.owned.as_ref().unwrap().plot, destination);
        assert!(after.visible.contains(&frontier));
        assert_eq!(after.known_tiles[&frontier].resource, None);
        assert_eq!(after.known_cliff_edges.get(&(coast, frontier)), Some(&true));
        assert!(after.units.iter().all(|(id, _)| *id != hidden_unit));
    }

    #[test]
    fn shared_observation_and_game_keep_named_wire_fields() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let (first, second, third) = (PlotId(0), PlotId(1), PlotId(2));
        let unit = add_sight_unit(&mut game, actor, first, "warrior");
        let remembered = BTreeMap::from([
            (first, Plot::default()),
            (second, Plot::default()),
            (third, Plot::default()),
        ]);
        let visible = BTreeSet::from([first, second]);
        let cliff_wire = serde_json::json!([[0, 1, true], [1, 2, false]]);
        let player = game.players.get_mut(actor).unwrap();
        player.known_plots = remembered.clone().into();
        player.visible = visible.clone().into();
        player.known_cliff_edges =
            BTreeMap::from([((second, third), false), ((first, second), true)]).into();
        let remembered_wire = serde_json::to_value(remembered).unwrap();
        let visible_wire = serde_json::to_value(visible).unwrap();
        let unit_wire = serde_json::to_value(game.units.get(unit).unwrap()).unwrap();
        let view = observe(&rules, &game, actor).unwrap();
        let view_wire = serde_json::to_value(&view).unwrap();
        assert_eq!(view_wire["known_tiles"], remembered_wire);
        assert_eq!(view_wire["visible"], visible_wire);
        assert_eq!(view_wire["known_cliff_edges"], cliff_wire);
        assert_eq!(view_wire["player"]["known_plots"], serde_json::json!({}));
        assert_eq!(view_wire["player"]["visible"], serde_json::json!([]));
        assert_eq!(view_wire["player"]["known_cliff_edges"], cliff_wire);
        assert_eq!(view_wire["units"][0][1]["owned"], unit_wire);
        let game_wire = serde_json::to_value(&game).unwrap();
        assert_eq!(game_wire["units"]["slots"][0], unit_wire);
        assert_eq!(
            game_wire["players"]["slots"][0]["known_plots"],
            remembered_wire
        );
        assert_eq!(game_wire["players"]["slots"][0]["visible"], visible_wire);
        assert_eq!(
            game_wire["players"]["slots"][0]["known_cliff_edges"],
            cliff_wire
        );
        let decoded = serde_json::from_value::<Observation>(view_wire).unwrap();
        assert_eq!(
            serde_json::to_string(&decoded).unwrap(),
            serde_json::to_string(&view).unwrap()
        );
        let decoded = serde_json::from_value::<Game>(game_wire).unwrap();
        assert_eq!(
            serde_json::to_string(&decoded).unwrap(),
            serde_json::to_string(&game).unwrap()
        );
    }

    fn check_incremental_sight(
        rules: &crate::rules::Ruleset,
        game: &mut Game,
        passage: Option<&PassageSight>,
        owners: BTreeSet<PlayerId>,
    ) {
        let mut full = game.clone();
        refresh_visibility_with_passage(rules, &mut full, passage);
        refresh_visibility_for_owners(rules, game, passage, &owners);
        assert_eq!(
            serde_json::to_value(game).unwrap(),
            serde_json::to_value(full).unwrap()
        );
    }

    #[test]
    fn scoped_entity_publication_updates_an_observer_with_unchanged_sight() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (observer, mover) = (PlayerId(0), PlayerId(1));
        add_sight_unit(&mut game, observer, PlotId(3), "warrior");
        let unit = add_sight_unit(&mut game, mover, PlotId(6), "warrior");
        refresh_visibility(&rules, &mut game);
        let mut sites = intelligence::Sites::new(&game);
        let initial_sight = game.players.get(observer).unwrap().visible.clone();
        assert!(!initial_sight.contains(&PlotId(6)));
        assert!(initial_sight.contains(&PlotId(5)));

        for (from, to) in [(PlotId(6), PlotId(5)), (PlotId(5), PlotId(6))] {
            game.units.get_mut(unit).unwrap().plot = to;
            let mut full = game.clone();
            refresh_visibility(&rules, &mut full);
            assert!(refresh_visibility_for_changes(
                &rules,
                &mut game,
                None,
                &BTreeSet::from([mover]),
                &BTreeSet::from([from, to]),
                &BTreeSet::from([unit]),
                &mut sites,
            ));
            assert_eq!(game.systems.entity_knowledge, full.systems.entity_knowledge);
            let observer_state = game.players.get(observer).unwrap();
            assert_eq!(observer_state.visible, initial_sight);
            assert!(observer_state.met.contains(&mover));
            let known = game.systems.entity_knowledge.for_player(observer).unwrap();
            assert_eq!(known.current_units_at(from).count(), 0);
            if initial_sight.contains(&to) {
                assert_eq!(known.current_units_at(to).next().unwrap().0, unit);
                let saved = serde_json::to_string(&game).unwrap();
                assert!(!saved.contains("records_by_plot"));
                assert!(!saved.contains("current_by_plot"));
                let loaded: Game = serde_json::from_str(&saved).unwrap();
                assert_eq!(
                    loaded.systems.entity_knowledge,
                    game.systems.entity_knowledge
                );
            } else {
                assert!(known.units.last_seen(unit).is_none());
                assert!(known.current_units_at(to).next().is_none());
            }
        }
    }

    #[test]
    fn scoped_refresh_reads_current_terrain_and_rebuilds_wonder_geometry_on_full_refresh() {
        use crate::geography::{NaturalWonder, WonderId, WonderInstance};

        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let (start, destination, middle, beyond) = (PlotId(0), PlotId(1), PlotId(2), PlotId(3));
        let unit = add_sight_unit(&mut game, actor, start, "warrior");
        game.systems.geography.wonders.insert(
            WonderId(2),
            WonderInstance {
                kind: NaturalWonder::MountEverest,
                tiles: BTreeSet::from([middle]),
            },
        );
        let mut sites = intelligence::Sites::default();
        refresh_visibility_with_sites(&rules, &mut game, None, &mut sites);
        let move_and_compare = |game: &mut Game, sites: &mut intelligence::Sites, from, to| {
            game.units.get_mut(unit).unwrap().plot = to;
            let mut full = game.clone();
            refresh_visibility(&rules, &mut full);
            assert!(refresh_visibility_for_changes(
                &rules,
                game,
                None,
                &BTreeSet::from([actor]),
                &BTreeSet::from([from, to]),
                &BTreeSet::from([unit]),
                sites,
            ));
            assert_eq!(
                serde_json::to_vec(game).unwrap(),
                serde_json::to_vec(&full).unwrap()
            );
        };
        move_and_compare(&mut game, &mut sites, start, destination);
        assert!(!game.players.get(actor).unwrap().visible.contains(&beyond));

        // A new lower-ID wonder on the same tile takes precedence on this ray.
        game.systems.geography.wonders.insert(
            WonderId(1),
            WonderInstance {
                kind: NaturalWonder::FountainOfYouth,
                tiles: BTreeSet::from([middle]),
            },
        );
        refresh_visibility_with_sites(&rules, &mut game, None, &mut sites);
        move_and_compare(&mut game, &mut sites, destination, start);
        move_and_compare(&mut game, &mut sites, start, destination);
        assert!(game.players.get(actor).unwrap().visible.contains(&beyond));

        game.board.get_mut(middle).unwrap().feature = Some(Feature::Woods);
        move_and_compare(&mut game, &mut sites, destination, start);
        move_and_compare(&mut game, &mut sites, start, destination);
        assert!(!game.players.get(actor).unwrap().visible.contains(&beyond));
    }

    #[test]
    fn fogged_entities_survive_snapshot_and_forget_only_when_reobserved() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (observer, rival) = (PlayerId(0), PlayerId(1));
        let plot = PlotId(4);
        let watcher = add_sight_unit(&mut game, observer, PlotId(2), "warrior");
        let unit = add_sight_unit(&mut game, rival, plot, "warrior");
        let city = crate::lifecycle::insert_city(
            &mut game,
            City {
                owner: rival,
                founder: rival,
                name: "Observed City".into(),
                plot,
                population: 3,
                ..City::default()
            },
        );
        game.board.get_mut(plot).unwrap().city = Some(city);
        let district_plot = PlotId(3);
        let district = game.insert_district(District {
            city,
            kind: "campus".into(),
            plot: district_plot,
            construction: crate::production::ConstructionStatus::Placed,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        game.board.get_mut(district_plot).unwrap().district = Some(district);
        refresh_visibility(&rules, &mut game);
        let exported = |world: &Game| {
            let observation = observe_with_rules(&rules, world, observer).unwrap();
            serde_json::from_slice::<Observation>(&serde_json::to_vec(&observation).unwrap())
                .unwrap()
        };
        let observation = exported(&game);
        let seen = observation.entity_knowledge.unwrap();
        assert_eq!(seen.units.current(unit).unwrap().plot, plot);
        assert_eq!(seen.cities.current(city).unwrap().population, 3);
        assert_eq!(
            seen.districts.current(district).unwrap().construction,
            crate::production::ConstructionStatus::Placed
        );
        assert_eq!(
            observe(&rules, &game, observer).unwrap().entity_knowledge,
            Some(seen)
        );
        assert!(
            observe_movement(&rules, &game, observer)
                .unwrap()
                .entity_knowledge
                .is_none()
        );
        assert!(
            observe_decision(
                &rules,
                &game,
                observer,
                crate::policy::DecisionInputMode::StockOptional,
                None,
            )
            .unwrap()
            .entity_knowledge
            .is_none()
        );

        game.units.get_mut(watcher).unwrap().plot = PlotId(12);
        refresh_visibility(&rules, &mut game);
        let before_hidden_changes = exported(&game).entity_knowledge.unwrap();
        let encoded = serde_json::to_vec(&game).unwrap();
        let mut baseline = serde_json::from_slice::<Game>(&encoded).unwrap();
        assert_eq!(
            exported(&baseline).entity_knowledge.as_deref(),
            Some(&*before_hidden_changes)
        );
        crate::lifecycle::remove_unit(&rules, &mut game, unit);
        game.cities.remove(city);
        game.players.get_mut(rival).unwrap().cities.clear();
        game.players.get_mut(rival).unwrap().capital = None;
        game.districts.remove(district);
        game.board.get_mut(plot).unwrap().city = None;
        game.board.get_mut(district_plot).unwrap().district = None;
        baseline.units.get_mut(unit).unwrap().hp = 9;
        baseline.cities.get_mut(city).unwrap().population = 7;
        let improved = baseline.districts.get_mut(district).unwrap();
        improved.pillaged = true;
        improved.construction = crate::production::ConstructionStatus::Complete;
        for world in [&mut game, &mut baseline] {
            refresh_visibility(&rules, world);
            let observation = exported(world);
            assert_eq!(
                observation.entity_knowledge.as_deref(),
                Some(&*before_hidden_changes)
            );
            assert!(!observation.units.iter().any(|(id, _)| *id == unit));
            assert!(!observation.cities.iter().any(|(id, _)| *id == city));
        }
        let known = before_hidden_changes;
        assert!(known.units.current(unit).is_none());
        assert!(known.cities.current(city).is_none());
        assert!(known.districts.current(district).is_none());
        assert_eq!(known.units.last_seen(unit).unwrap().hp, 100);
        assert_eq!(known.cities.last_seen(city).unwrap().population, 3);
        assert!(!known.districts.last_seen(district).unwrap().pillaged);
        assert_eq!(
            known.districts.last_seen(district).unwrap().construction,
            crate::production::ConstructionStatus::Placed
        );

        for world in [&mut game, &mut baseline] {
            world.units.get_mut(watcher).unwrap().plot = PlotId(2);
            refresh_visibility(&rules, world);
        }
        let known = exported(&game).entity_knowledge.unwrap();
        assert!(known.units.last_seen(unit).is_none());
        assert!(known.cities.last_seen(city).is_none());
        assert!(known.districts.last_seen(district).is_none());
        let current = exported(&baseline).entity_knowledge.unwrap();
        assert_eq!(current.units.current(unit).unwrap().hp, 9);
        assert_eq!(current.cities.current(city).unwrap().population, 7);
        assert!(current.districts.current(district).unwrap().pillaged);
        assert_eq!(
            current.districts.current(district).unwrap().construction,
            crate::production::ConstructionStatus::Complete
        );
    }

    #[test]
    fn concealed_units_require_detection_and_foreign_spies_never_publish() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (observer, rival) = (PlayerId(0), PlayerId(1));
        add_sight_unit(&mut game, observer, PlotId(2), "warrior");
        let plot = PlotId(4);
        let raider = add_sight_unit(&mut game, rival, plot, "privateer");
        let spy = add_sight_unit(&mut game, rival, PlotId(3), "spy");
        let full_attacks = crate::tactics::attacks_per_turn(&game, raider);
        game.units.get_mut(raider).unwrap().attacks_remaining = full_attacks;
        refresh_visibility(&rules, &mut game);
        let observation = observe_with_rules(&rules, &game, observer).unwrap();
        let seen = observation.entity_knowledge.unwrap();
        assert!(seen.units.last_seen(raider).is_none());
        assert!(seen.units.last_seen(spy).is_none());
        assert!(
            observation
                .units
                .iter()
                .all(|(id, _)| *id != raider && *id != spy)
        );
        assert!(game.players.get(observer).unwrap().visible.contains(&plot));

        game.units.get_mut(raider).unwrap().attacks_remaining = full_attacks - 1;
        refresh_visibility(&rules, &mut game);
        assert!(unit_visible(&rules, &game, observer, raider));
        let known = game.systems.entity_knowledge.for_player(observer).unwrap();
        assert_eq!(known.current_units_at(plot).next().unwrap().0, raider);

        let mut departed = game.clone();
        departed.units.get_mut(raider).unwrap().plot = PlotId(10);
        game.units.get_mut(raider).unwrap().attacks_remaining = full_attacks;
        for world in [&mut game, &mut departed] {
            refresh_visibility(&rules, world);
        }
        let known = game.systems.entity_knowledge.for_player(observer).unwrap();
        assert_eq!(
            known,
            departed
                .systems
                .entity_knowledge
                .for_player(observer)
                .unwrap()
        );
        assert!(known.current_units_at(plot).next().is_none());
        assert_eq!(known.units.last_seen(raider).unwrap().plot, plot);

        for world in [&mut game, &mut departed] {
            add_sight_unit(world, observer, PlotId(3), "warrior");
            refresh_visibility(&rules, world);
        }
        let known = game.systems.entity_knowledge.for_player(observer).unwrap();
        assert_eq!(known.current_units_at(plot).next().unwrap().0, raider);
        assert!(known.units.last_seen(spy).is_none());
        assert!(
            departed
                .systems
                .entity_knowledge
                .for_player(observer)
                .unwrap()
                .units
                .last_seen(raider)
                .is_none()
        );
    }

    #[test]
    fn bootstrap_uses_published_sight_without_awarding_contact() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 1);
        let (observer, city_state) = (PlayerId(0), PlayerId(3));
        let visible = add_sight_unit(&mut game, city_state, PlotId(3), "warrior");
        let hidden = add_sight_unit(&mut game, city_state, PlotId(10), "warrior");
        game.players
            .get_mut(observer)
            .unwrap()
            .visible
            .insert(PlotId(3));
        let previous = serde_json::to_value(&game).unwrap();
        intelligence::bootstrap(&rules, &mut game);
        let known = game.systems.entity_knowledge.for_player(observer).unwrap();
        assert!(known.units.current(visible).is_some());
        assert!(known.units.last_seen(hidden).is_none());
        let mut after = serde_json::to_value(&game).unwrap();
        after["systems"]
            .as_object_mut()
            .unwrap()
            .remove("entity_knowledge");
        assert_eq!(after, previous);
    }

    #[test]
    fn incremental_movement_preserves_passage_memory_contacts_and_discoveries() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 1);
        let (actor, ally, rival, city_state) = (PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3));
        let unit = add_sight_unit(&mut game, actor, PlotId(1), "warrior");
        let ally_unit = add_sight_unit(&mut game, ally, PlotId(0), "warrior");
        let rival_unit = add_sight_unit(&mut game, rival, PlotId(15), "warrior");
        let concealed = add_sight_unit(&mut game, city_state, PlotId(7), "warrior");
        game.units
            .get_mut(concealed)
            .unwrap()
            .promotions
            .insert("camouflage".into());
        game.players
            .get_mut(actor)
            .unwrap()
            .envoys
            .insert(city_state, 2);
        game.diplomacy.relation_mut(actor, rival).at_war = true;
        game.systems.diplomacy.alliances.insert(
            1,
            crate::diplomacy::Alliance {
                a: actor,
                b: ally,
                kind: crate::diplomacy::AllianceKind::Military,
                experience: 8000,
                until: game.turn + 5,
                boost_elapsed: 0,
            },
        );
        let home = crate::geography::ContinentId(0);
        let foreign = crate::geography::ContinentId(1);
        game.systems
            .geography
            .continent_names
            .extend([(home, "Home".into()), (foreign, "Foreign".into())]);
        game.systems.geography.continents.extend([
            (PlotId(0), home),
            (PlotId(1), home),
            (PlotId(7), foreign),
            (PlotId(15), home),
        ]);
        refresh_visibility(&rules, &mut game);
        assert!(!game.players.get(actor).unwrap().met.contains(&city_state));
        assert!(!game.players.get(rival).unwrap().met.contains(&actor));
        assert!(
            !game
                .players
                .get(ally)
                .unwrap()
                .discovered
                .contains(&PlotId(7))
        );
        // Moving past a city-state can meet it without ending in range. An
        // unaffected rival also sees the newcomer on its previously visible tile.
        game.units.get_mut(unit).unwrap().plot = PlotId(14);
        let passage = PassageSight {
            actor,
            participants: vec![unit],
            waypoints: vec![crate::query::movement::TransitWaypoint {
                plot: PlotId(7),
                embarked: 0,
            }],
        };
        check_incremental_sight(&rules, &mut game, Some(&passage), BTreeSet::from([actor]));
        let player = game.players.get(actor).unwrap();
        assert!(player.met.contains(&city_state));
        assert_eq!(game.systems.diplomacy.first_meet_envoys[&city_state], actor);
        assert!(game.flow.pending_events.iter().any(|event| matches!(
            event,
            crate::engine::GameEvent::WarDeclared { actor, target }
                if *actor == city_state && *target == rival
        )));
        assert!(game.players.get(rival).unwrap().met.contains(&actor));
        assert!(unit_visible(&rules, &game, rival, unit));
        assert!(unit_visible(&rules, &game, actor, rival_unit));
        assert!(unit_visible(&rules, &game, actor, ally_unit));
        assert!(player.known_plots.contains_key(&PlotId(7)));
        assert!(!player.visible.contains(&PlotId(7)));
        let partner = game.players.get(ally).unwrap();
        assert!(partner.known_plots.contains_key(&PlotId(7)));
        assert!(!partner.visible.contains(&PlotId(7)));
        assert!(!partner.met.contains(&city_state));
        assert!(partner.visible.contains(&PlotId(14)));
        let actor_known = game.systems.entity_knowledge.for_player(actor).unwrap();
        assert!(actor_known.units.current(concealed).is_none());
        assert_eq!(
            actor_known.units.last_seen(concealed).unwrap().plot,
            PlotId(7)
        );
        let ally_known = game.systems.entity_knowledge.for_player(ally).unwrap();
        assert!(ally_known.units.last_seen(concealed).is_none());
        assert!(
            game.systems.geography.knowledge[&actor]
                .continents
                .contains(&foreign)
        );
    }

    #[test]
    fn incremental_knowledge_updates_visible_board_and_keeps_fogged_snapshots() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let unit = add_sight_unit(&mut game, actor, PlotId(1), "warrior");
        refresh_visibility(&rules, &mut game);
        game.units.get_mut(unit).unwrap().plot = PlotId(6);
        check_incremental_sight(&rules, &mut game, None, BTreeSet::from([actor]));
        for plot in [PlotId(1), PlotId(6)] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.improvement = Some(Improvement {
                kind: "farm".into(),
                pillaged: false,
            });
            tile.road = crate::RouteTier::Ancient;
        }
        check_incremental_sight(&rules, &mut game, None, BTreeSet::new());
        let plots = &game.players.get(actor).unwrap().known_plots;
        assert_eq!(plots[&PlotId(6)].improvement.as_ref().unwrap().kind, "farm");
        assert_eq!(plots[&PlotId(6)].road, crate::RouteTier::Ancient);
        assert!(plots[&PlotId(1)].improvement.is_none());
        assert_eq!(plots[&PlotId(1)].road, crate::RouteTier::None);
    }

    #[test]
    fn incremental_sight_follows_city_and_unit_additions_and_removals() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 1);
        let (actor, city_state) = (PlayerId(0), PlayerId(3));
        game.players
            .get_mut(actor)
            .unwrap()
            .envoys
            .insert(city_state, 3);
        game.systems
            .diplomacy
            .first_meet_envoys
            .insert(city_state, actor);
        refresh_visibility(&rules, &mut game);
        let city_plot = PlotId(6);
        let unit_plot = PlotId(15);
        let territory = PlotId(11);
        let city = crate::lifecycle::insert_city(
            &mut game,
            City {
                owner: city_state,
                founder: city_state,
                plot: city_plot,
                population: 1,
                territory: BTreeSet::from([city_plot, territory]),
                ..City::default()
            },
        );
        game.board.get_mut(city_plot).unwrap().city = Some(city);
        let unit = add_sight_unit(&mut game, actor, unit_plot, "scout");
        check_incremental_sight(&rules, &mut game, None, BTreeSet::from([actor, city_state]));
        let player = game.players.get(actor).unwrap();
        assert!(player.visible.contains(&city_plot));
        assert!(player.visible.contains(&unit_plot));
        assert!(!player.visible.contains(&territory));
        assert!(
            game.players
                .get(city_state)
                .unwrap()
                .visible
                .contains(&territory)
        );

        let range = crate::query::unit_sight_range(&rules, &game, unit).unwrap();
        let beyond = PlotId(unit_plot.0 - range - 1);
        assert!(!player.visible.contains(&beyond));
        game.units
            .get_mut(unit)
            .unwrap()
            .promotions
            .insert("spyglass".into());
        check_incremental_sight(&rules, &mut game, None, BTreeSet::from([actor]));
        assert!(game.players.get(actor).unwrap().visible.contains(&beyond));

        game.cities.remove(city);
        game.players.get_mut(city_state).unwrap().cities.clear();
        game.players.get_mut(city_state).unwrap().capital = None;
        game.board.get_mut(city_plot).unwrap().city = None;
        crate::lifecycle::remove_unit(&rules, &mut game, unit);
        check_incremental_sight(&rules, &mut game, None, BTreeSet::from([actor, city_state]));
        let player = game.players.get(actor).unwrap();
        assert!(player.visible.is_empty());
        assert!(player.discovered.contains(&city_plot));
        assert!(player.discovered.contains(&unit_plot));
    }

    #[test]
    fn full_sight_repairs_external_geometry_and_visibility() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        add_sight_unit(&mut game, actor, PlotId(3), "warrior");
        refresh_visibility(&rules, &mut game);
        let out_of_range = PlotId(17);
        let formerly_visible = PlotId(5);
        let player = game.players.get_mut(actor).unwrap();
        assert!(player.visible.contains(&formerly_visible));
        player.visible.insert(out_of_range);
        game.board.get_mut(PlotId(4)).unwrap().terrain = Terrain::Mountain;
        refresh_visibility(&rules, &mut game);
        let player = game.players.get(actor).unwrap();
        assert!(!player.visible.contains(&formerly_visible));
        assert!(!player.visible.contains(&out_of_range));
        assert!(player.discovered.contains(&formerly_visible));
    }

    #[test]
    fn observation_modes_preserve_unit_and_district_order_and_disclosure() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = crate::setup::new_game(
            &rules,
            crate::setup::GameConfig {
                major_players: 4,
                city_states: 0,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        let actor = game.active_player;
        let (rival, hidden_rival, border_owner) = (PlayerId(1), PlayerId(2), PlayerId(3));
        let (center, remembered, frontier) = (PlotId(0), PlotId(1), PlotId(2));
        let city = crate::lifecycle::insert_city(
            &mut game,
            City {
                owner: actor,
                founder: actor,
                plot: center,
                population: 1,
                territory: BTreeSet::from([center, frontier]),
                ..City::default()
            },
        );
        let center_district = game.districts.insert(District {
            city,
            kind: "city_center".into(),
            plot: center,
            ..District::default()
        });
        let campus = game.districts.insert(District {
            city,
            kind: "campus".into(),
            plot: frontier,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts = vec![campus, center_district];
        game.board.get_mut(center).unwrap().city = Some(city);
        game.board.get_mut(center).unwrap().district = Some(center_district);
        game.board.get_mut(frontier).unwrap().district = Some(campus);

        for (_, unit) in game.units.iter_mut() {
            unit.plot = remembered;
        }
        let add_unit = |game: &mut Game, kind: &str| {
            crate::lifecycle::insert_unit(
                game,
                Unit {
                    owner: rival,
                    kind: kind.into(),
                    plot: frontier,
                    hp: 100,
                    ..Unit::default()
                },
            )
        };
        let shown = add_unit(&mut game, "warrior");
        add_unit(&mut game, "spy");
        game.board.river_edges.clear();
        assert!(game.board.set_river(center, remembered, true));
        assert!(game.board.set_river(remembered, frontier, true));
        let player = game.players.get_mut(actor).unwrap();
        let own_units = player.units.clone();
        player.units.reverse();
        player.met.clear();
        player.visible = [center, frontier].into();
        player.known_plots = BTreeMap::from([
            (
                center,
                Plot {
                    owner: Some(border_owner),
                    ..Plot::default()
                },
            ),
            (
                remembered,
                Plot {
                    owner: Some(hidden_rival),
                    ..Plot::default()
                },
            ),
        ])
        .into();

        let basic = observe(&rules, &game, actor).unwrap();
        assert!(basic.domains.world_rankings.is_none());
        assert_eq!(
            basic.units.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            own_units
        );
        assert!(basic.unit_movement.is_empty());

        for sparse in [false, true] {
            if sparse {
                let known = &mut game.players.get_mut(actor).unwrap().known_plots;
                known.extend((3..10).map(|id| (PlotId(id), Plot::default())));
            }
            let movement = observe_movement(&rules, &game, actor).unwrap();
            let full = observe_with_rules(&rules, &game, actor).unwrap();
            let expected_units: Vec<_> = own_units.iter().copied().chain([shown]).collect();
            for view in [&basic, &movement, &full] {
                assert_eq!(
                    view.owned_districts
                        .iter()
                        .map(|(id, _)| *id)
                        .collect::<Vec<_>>(),
                    [center_district, campus]
                );
                assert_eq!(
                    view.known_river_edges,
                    BTreeSet::from([(center, remembered)])
                );
            }
            for view in [&movement, &full] {
                assert_eq!(
                    view.units.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
                    expected_units
                );
                assert_eq!(
                    view.unit_movement.keys().copied().collect::<Vec<_>>(),
                    own_units
                );
                assert_eq!(view.embark_facilities, BTreeSet::from([center]));
                assert_eq!(view.known_tiles[&center].owner, Some(border_owner));
                assert!(view.known_players.contains_key(&border_owner));
                assert!(!view.known_players.contains_key(&hidden_rival));
            }
            assert!(movement.upgrade_facts.is_empty());
            assert!(movement.domains.world_rankings.is_none());
            assert_eq!(
                full.domains
                    .world_rankings
                    .as_ref()
                    .unwrap()
                    .civilizations
                    .keys()
                    .copied()
                    .collect::<Vec<_>>(),
                [actor],
                "visible owners without contact stay outside World Rankings"
            );
            assert_eq!(
                full.upgrade_facts.keys().copied().collect::<Vec<_>>(),
                own_units
            );
        }
    }

    #[test]
    fn sight_plots_stage_each_dense_plot_once_and_keep_out_of_bounds_plots() {
        let (first, second, out_of_bounds) = (PlotId(0), PlotId(1), PlotId(5));
        let mut sight = SightPlots::new(2);
        for plot in [second, second, out_of_bounds, first, second] {
            sight.record(plot);
        }

        assert_eq!(sight.plots, [second, out_of_bounds, first]);
        assert!(sight.contains(out_of_bounds));
        assert_eq!(
            sight.into_ordered(),
            BTreeSet::from([first, second, out_of_bounds])
        );
    }

    #[test]
    fn cliff_sight_records_every_visible_edge_on_small_boards() {
        for (width, wrap_x) in [(1, true), (2, true), (3, true), (5, true), (5, false)] {
            let board = crate::hex::Board::new(width, 4, wrap_x, Plot::default());
            let mut cliff_sight = CliffSight::new(&board);
            for hidden_remainder in 0..4 {
                let visible: BTreeSet<_> = board
                    .ids()
                    .filter(|plot| plot.0 % 4 != hidden_remainder)
                    .collect();
                let expected = visible
                    .iter()
                    .flat_map(|&a| board.neighbors(a).into_iter().map(move |b| (a, b)))
                    .filter(|&(a, b)| a < b && visible.contains(&b))
                    .map(|edge| (edge, false))
                    .collect();
                let mut known = Shared::default();
                cliff_sight.record(&board, &visible, &mut known);
                assert_eq!(*known, expected);
            }
        }
    }

    #[test]
    fn cliff_sight_merges_missing_and_stale_facts_around_hidden_edges() {
        let (origin, east, below, across_seam) = (PlotId(0), PlotId(1), PlotId(3), PlotId(5));
        let mut board = crate::hex::Board::new(3, 2, true, Plot::default());
        board.get_mut(origin).unwrap().hills = true;
        board.get_mut(below).unwrap().terrain = Terrain::Coast;
        assert!(board.set_cliff(origin, below, true));

        let mut known = BTreeMap::from([((origin, east), true), ((origin, below), false)]).into();
        let mut cliff_sight = CliffSight::new(&board);
        cliff_sight.record(
            &board,
            &BTreeSet::from([origin, east, across_seam]),
            &mut known,
        );
        assert_eq!(known.get(&(origin, east)), Some(&false));
        assert_eq!(known.get(&(origin, below)), Some(&false));
        assert_eq!(known.get(&(origin, across_seam)), Some(&false));

        cliff_sight.record(&board, &BTreeSet::from([origin, below]), &mut known);
        assert_eq!(known.get(&(origin, below)), Some(&true));
    }

    #[test]
    fn wrapped_cliff_knowledge_updates_only_when_both_endpoints_are_visible() {
        let (west, center, east) = (PlotId(0), PlotId(1), PlotId(2));
        let mut board = crate::hex::Board::new(3, 1, true, Plot::default());
        board.get_mut(west).unwrap().hills = true;
        board.get_mut(east).unwrap().terrain = Terrain::Coast;
        assert!(board.set_cliff(west, east, true));

        let mut cliff_sight = CliffSight::new(&board);
        let mut known = Shared::default();
        cliff_sight.record(&board, &BTreeSet::from([west, center, east]), &mut known);
        assert_eq!(
            *known,
            BTreeMap::from([
                ((west, center), false),
                ((west, east), true),
                ((center, east), false)
            ])
        );

        let mut other_known = Shared::default();
        cliff_sight.record(&board, &BTreeSet::from([west]), &mut other_known);
        assert!(other_known.is_empty());

        assert!(board.set_cliff(west, east, false));
        let mut cliff_sight = CliffSight::new(&board);
        cliff_sight.record(&board, &BTreeSet::from([east]), &mut known);
        assert_eq!(known.get(&(west, east)), Some(&true));
        cliff_sight.record(&board, &BTreeSet::from([west, east]), &mut known);
        assert_eq!(known.get(&(west, east)), Some(&false));
    }
}
