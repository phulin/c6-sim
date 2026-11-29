//! Publish player sight and remembered map knowledge.
#[cfg(test)]
use crate::model::CivilizationKind;
#[cfg(test)]
use crate::model::LeaderKind;
#[cfg(test)]
use crate::model::PlayerCivilization;
use crate::model::ResourceKind;
use crate::{
    environment::{HistoricMoment, historic_moment},
    geography::{self, GroundSight, river_names, terrain_territories},
    ids::*,
    model::{bookkeeping::PlotBitmap, *},
    research::membership::TechnologyId,
    rules::compiled_resources::{ResourceMask, ResourceRevealRequirements},
    space_race::SpaceRacePhase,
    tactics::PromotionId,
};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
};

mod base_sight;
mod city_state_assault_reveals;
mod coverage;
pub mod intelligence;
mod opening;
mod publication;
mod sharing;
mod stock_sight;
mod unit_sight_events;
pub mod world_rankings;

pub(crate) use opening::discover_opening_geography;
use publication::{ObserverInputs, ObserverPlan, SightRecalculation, route_plots};
pub(crate) use sharing::RelationshipChanges;
use sharing::{Sharing, SharingChanges};
pub(crate) use stock_sight::ShortFootprints;
use unit_sight_events::{UnitSightEvents, collect_moved_unit_sight};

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
        .and_then(|key| rules.resources.get(key))
        .and_then(|r| r.reveal_technology.as_ref())
        .is_some_and(|tech| !player.technologies.contains(tech))
        && !known
            .resource
            .is_some_and(|key| crate::culture::resource_revealed(game, actor, key))
    {
        known.resource = None;
    }
    let newly_discovered = (!player.discovered.contains(&plot)).then_some(plot);
    let circumnavigated = completes_circumnavigation(game, actor, newly_discovered.as_slice());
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
    crate::movement::portals::refresh_knowledge(rules, game, actor);
    if circumnavigated {
        historic_moment(game, actor, HistoricMoment::Circumnavigated);
    }
}

/// Preserve the map knowledge a forced landing grants before later units
/// search for their landings. Normal publication settles current sight and contact.
pub(crate) fn remember_forced_landing(rules: &crate::rules::Ruleset, game: &mut Game, id: UnitId) {
    let Some(sight) = unit_sight(rules, game, id) else {
        return;
    };
    let owner = game.units.get(id).unwrap().owner;
    let mut observed = SightPlots::new(game.board.plots.len());
    observed.reveal_unit(
        SightTerrain {
            ground: GroundSight::new(game).as_ref(),
            short_footprints: None,
        },
        rules,
        game,
        id,
        (sight.source, sight.range),
        None,
    );
    let observed = observed.into_ordered();
    let mut observers = BTreeSet::from([owner]);
    observers.extend(crate::congress::emergency_vision_partners(game, owner));
    observers.extend(permanent_team_vision_partners(game, owner));
    for alliance in crate::diplomacy::alliances_sharing_visibility(game) {
        let (a, b) = (alliance.a, alliance.b);
        if a == owner {
            observers.insert(b);
        } else if b == owner {
            observers.insert(a);
        }
    }

    let requirements = ResourceRevealRequirements::new(rules);
    for actor in observers {
        let player = game.players.get(actor).unwrap();
        let newly_discovered: Vec<_> = observed.difference(&player.discovered).collect();
        let circumnavigated = completes_circumnavigation(game, actor, &newly_discovered);
        let hidden_resources = hidden_resources(&requirements, game, actor, player);
        let player = game.players.get_mut(actor).unwrap();
        player.discovered.bind(game.board.plots.len());
        player.discovered.extend(newly_discovered);
        publish_observed_plots(
            &game.board,
            intelligence::ObservedPlots::Sight(&observed),
            &mut player.known_plots,
            |resource| hidden_resources.contains(*resource),
        );
        record_new_cliff_edges(
            &game.board,
            &observed,
            &SightMembership::default(),
            &mut player.known_cliff_edges,
        );
        if circumnavigated {
            historic_moment(game, actor, HistoricMoment::Circumnavigated);
        }
    }
}

fn hidden_resources(
    requirements: &ResourceRevealRequirements,
    game: &Game,
    actor: PlayerId,
    player: &Player,
) -> ResourceMask {
    let grants = game
        .systems
        .culture
        .people_effects
        .revealed_resources
        .get(&actor)
        .into_iter()
        .flatten()
        .copied()
        .collect();
    requirements.hidden(&player.technologies, grants)
}

fn completes_circumnavigation(game: &Game, actor: PlayerId, newly_discovered: &[PlotId]) -> bool {
    let player = game.players.get(actor).expect("known explorer");
    let width = game.board.width;
    if player.kind != PlayerKind::Major
        || !player.alive
        || player.space_race != SpaceRacePhase::BeforeLaunch
        || newly_discovered.is_empty()
        || player.discovered.len() + newly_discovered.len() < width as usize
        || game
            .systems
            .environment
            .historic_moments
            .get(&actor)
            .is_some_and(crate::environment::Milestones::has_circumnavigated)
    {
        return false;
    }

    // A plot ID encodes its row and horizontal offset column. Probe each column
    // at most once and check the rest of the map only when coverage expands.
    let new_plot_columns: BTreeSet<_> =
        newly_discovered.iter().map(|plot| plot.0 % width).collect();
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
    visible: &SightMembership,
    carrier_ranges: Option<&BTreeMap<UnitId, u32>>,
) -> bool {
    let (_, unit) = target;
    if unit.owner == actor {
        return true;
    }
    visible.contains(&unit.plot) && detects_foreign_unit(rules, game, actor, target, carrier_ranges)
}

/// Check a foreign unit's concealment when current sight of its plot is already established.
pub(crate) fn detects_foreign_unit(
    rules: &crate::rules::Ruleset,
    game: &Game,
    actor: PlayerId,
    (id, unit): (UnitId, &Unit),
    carrier_ranges: Option<&BTreeMap<UnitId, u32>>,
) -> bool {
    foreign_unit_detectable(rules, game, id, unit, || {
        let partners = detector_partners(game, actor);
        let detectors = game
            .units
            .iter()
            .filter(|(_, source)| source.owner == actor || partners.contains(&source.owner));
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
    if unit.kind == UnitKind::Spy {
        return false;
    }
    if !crate::tactics::concealed(rules, game, id) {
        return true;
    }
    // Naval raiders reveal themselves after firing until their next activation.
    if rules
        .units
        .get(unit.kind)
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
        let Some((source, definition)) = SightSource::from_unit(rules, game, detector, own) else {
            return false;
        };
        let distance = game.board.distance(source.plot, plot).unwrap_or(u32::MAX);
        distance <= 1
            || (crate::tactics::reveals_concealed(rules, game, detector)
                && crate::query::unit_sight_range_with_carriers(
                    rules,
                    game,
                    detector,
                    own,
                    definition,
                    carrier_ranges,
                )
                .is_some_and(|range| {
                    UnitSight::from_source(rules, game, detector, source, range).sees_plot(plot)
                }))
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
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

#[derive(Clone, Copy, PartialEq, Eq)]
struct SightSource {
    plot: PlotId,
    line: SightLine,
}

impl SightSource {
    fn from_unit<'r>(
        rules: &'r crate::rules::Ruleset,
        game: &Game,
        id: UnitId,
        unit: &Unit,
    ) -> Option<(Self, Option<&'r crate::rules::UnitDef>)> {
        use crate::rules::{Domain, UnitClass};

        if unit.kind == UnitKind::Spy {
            return None;
        }
        let definition = rules.units.get(unit.kind);
        let source = if let Some(definition) = definition.filter(|def| def.domain == Domain::Air) {
            if definition.class != UnitClass::AirFighter || unit.hp <= 0 {
                return None;
            }
            Self {
                plot: game.systems.air.aircraft.get(&id)?.patrol?,
                line: SightLine::Flying,
            }
        } else {
            Self::surface_at(game, id, unit.plot)
        };
        Some((source, definition))
    }

    fn surface_at(game: &Game, id: UnitId, plot: PlotId) -> Self {
        Self {
            plot,
            line: if crate::tactics::has(game, id, PromotionId::Sentry) {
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
    refresh_visibility_with_passage(rules, game, None, &[]);
}

pub(crate) fn refresh_visibility_with_passage(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    moved_units: &[UnitId],
) {
    game.board.refresh_movement_edges();
    game.bookkeeping.sight_sites = None;
    game.bookkeeping.sight_support_changes = Default::default();
    let mut sites = intelligence::Sites::new(game);
    refresh(
        rules,
        game,
        passage,
        None,
        None,
        moved_units,
        &mut sites,
        true,
        None,
        None,
        None,
    );
}

#[cfg(test)]
pub(crate) fn refresh_visibility_with_sites(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    moved_units: &[UnitId],
    sites: &mut intelligence::Sites,
    resource_reveals: Option<&ResourceRevealRequirements>,
) {
    sites.reconcile_for_publication(game);
    let refresh_all_cliffs = sites.cliff_topology_changed(&game.board);
    refresh(
        rules,
        game,
        passage,
        None,
        None,
        moved_units,
        sites,
        refresh_all_cliffs,
        resource_reveals,
        None,
        None,
    );
}

/// Reuse published sight for observers whose sources are unaffected.
/// The caller supplies every owner whose source geometry could have changed.
pub(crate) fn refresh_visibility_for_owners(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    owners: &BTreeSet<PlayerId>,
    moved_units: &[UnitId],
) {
    if game.bookkeeping.sight_sites.is_some() {
        let managed_relationships = game.bookkeeping.sight_relationship_changes.is_some();
        publish_incremental_with_relationship_changes(
            rules,
            game,
            passage,
            Some(owners),
            moved_units,
            None,
            managed_relationships,
        );
        return;
    }
    // Ownership changes can remove both a city's own sight and shared sight.
    // Without tracked footprints, rebuild before reading live plots through old sight.
    let changed_owners =
        (!std::mem::take(&mut game.bookkeeping.sight_support_changes.city_transferred))
            .then_some(owners);
    let mut sites = intelligence::Sites::new(game);
    refresh(
        rules,
        game,
        passage,
        changed_owners,
        None,
        moved_units,
        &mut sites,
        true,
        None,
        None,
        None,
    );
}

/// Changed entity plots update observers whose own visibility stays fixed.
/// The caller starts from published discovery records and supplies every owner
/// whose sight or home-continent source may have changed. Board geometry,
/// continent assignments, and Natural Wonder placement must be unchanged.
/// Any changes to sight obstructions must be included in the changed plots.
#[cfg(test)]
pub(crate) fn refresh_visibility_for_changes(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    owners: &BTreeSet<PlayerId>,
    changed_entities: &BTreeSet<PlotId>,
    moved_units: &[UnitId],
    sites: &mut intelligence::Sites,
    resource_reveals: Option<&ResourceRevealRequirements>,
) -> bool {
    if !sites.update_units(game, moved_units, changed_entities) {
        return false;
    }
    let refresh_all_cliffs = sites.cliff_topology_changed(&game.board);
    let changed_entities: Vec<_> = changed_entities.iter().copied().collect();
    refresh(
        rules,
        game,
        passage,
        Some(owners),
        Some(&changed_entities),
        moved_units,
        sites,
        refresh_all_cliffs,
        resource_reveals,
        None,
        None,
    );
    true
}

#[derive(Default)]
struct WorldChanges {
    units: Vec<UnitId>,
    cities: Vec<CityId>,
    sight_support: SightSupportChanges,
    districts: Vec<DistrictId>,
    plots: Vec<PlotId>,
    wonder_plots: BTreeSet<PlotId>,
    cliff_edges: BTreeSet<(PlotId, PlotId)>,
    new_owners: BTreeMap<PlayerId, OwnershipChanges>,
    city_sites_changed: bool,
    gift_units: BTreeSet<UnitId>,
    relationships: Option<RelationshipChanges>,
}

#[derive(Clone, Default)]
struct OwnershipChanges {
    units: Vec<UnitId>,
    cities: Vec<CityId>,
    districts: Vec<DistrictId>,
}

fn merge_ownership(
    into: &mut BTreeMap<PlayerId, OwnershipChanges>,
    from: BTreeMap<PlayerId, OwnershipChanges>,
) {
    for (owner, mut changes) in from {
        match into.entry(owner) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(changes);
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                let roster = entry.get_mut();
                roster.units.append(&mut changes.units);
                roster.cities.append(&mut changes.cities);
                roster.districts.append(&mut changes.districts);
            }
        }
    }
}

impl WorldChanges {
    fn merge(&mut self, mut other: Self) {
        self.units.append(&mut other.units);
        self.cities.append(&mut other.cities);
        self.sight_support
            .cities
            .append(&mut other.sight_support.cities);
        self.sight_support
            .naval_sight_owners
            .append(&mut other.sight_support.naval_sight_owners);
        self.sight_support
            .aircraft
            .append(&mut other.sight_support.aircraft);
        self.sight_support
            .resource_disclosures
            .append(&mut other.sight_support.resource_disclosures);
        self.districts.append(&mut other.districts);
        self.plots.append(&mut other.plots);
        self.wonder_plots.append(&mut other.wonder_plots);
        self.cliff_edges.append(&mut other.cliff_edges);
        merge_ownership(&mut self.new_owners, other.new_owners);
        self.city_sites_changed |= other.city_sites_changed;
        self.gift_units.append(&mut other.gift_units);
    }

    fn has_input_changes(&self) -> bool {
        // The untracked city transfer marker belongs to standalone publication.
        !self.units.is_empty()
            || !self.cities.is_empty()
            || !self.districts.is_empty()
            || !self.plots.is_empty()
            || !self.sight_support.cities.is_empty()
            || !self.sight_support.naval_sight_owners.is_empty()
            || !self.sight_support.aircraft.is_empty()
            || !self.sight_support.resource_disclosures.is_empty()
    }

    fn take(game: &mut Game) -> Option<Self> {
        let units = game.units.take_changes();
        let cities = game.cities.take_changes();
        let districts = game.districts.take_changes();
        let plots = game.board.take_plot_changes();
        let sight_support = std::mem::take(&mut game.bookkeeping.sight_support_changes);
        Some(Self {
            units: units?,
            cities: cities?,
            sight_support,
            districts: districts?,
            plots: plots?,
            ..Self::default()
        })
    }
}

/// Cross-store dependencies of public city facts and unit sight sources.
#[derive(Debug, Default)]
pub(crate) struct SightSupportChanges {
    city_transferred: bool,
    cities: BTreeSet<CityId>,
    naval_sight_owners: BTreeSet<PlayerId>,
    aircraft: BTreeSet<UnitId>,
    resource_disclosures: Vec<(PlayerId, ResourceDisclosure)>,
}

#[derive(Debug)]
enum ResourceDisclosure {
    Technology(TechnologyId),
    Resource(ResourceKind),
}

pub(crate) fn technology_disclosure_changed(game: &mut Game, actor: PlayerId, tech: TechnologyId) {
    record_resource_disclosure(game, actor, ResourceDisclosure::Technology(tech));
}

pub(crate) fn resource_disclosure_granted(
    game: &mut Game,
    actor: PlayerId,
    resource: ResourceKind,
) {
    record_resource_disclosure(game, actor, ResourceDisclosure::Resource(resource));
}

fn record_resource_disclosure(game: &mut Game, actor: PlayerId, change: ResourceDisclosure) {
    if game.bookkeeping.sight_relationship_changes.is_some() {
        game.bookkeeping
            .sight_support_changes
            .resource_disclosures
            .push((actor, change));
    }
}

pub(crate) fn city_sight_transferred(game: &mut Game) {
    if game.bookkeeping.sight_sites.is_none() {
        game.bookkeeping.sight_support_changes.city_transferred = true;
    }
}

pub(crate) fn capital_sight_changed(game: &mut Game, cities: impl IntoIterator<Item = CityId>) {
    game.bookkeeping.sight_support_changes.cities.extend(cities);
}

pub(crate) fn urban_defenses_changed(game: &mut Game, actor: PlayerId) {
    game.bookkeeping
        .sight_support_changes
        .cities
        .extend(&game.players.get(actor).unwrap().cities);
}

pub(crate) fn naval_sight_changed(game: &mut Game, actor: PlayerId) {
    game.bookkeeping
        .sight_support_changes
        .naval_sight_owners
        .insert(actor);
}

pub(crate) fn aircraft_sight_changed(
    game: &mut Game,
    aircraft: UnitId,
    carriers: impl IntoIterator<Item = UnitId>,
) {
    let changed = &mut game.bookkeeping.sight_support_changes.aircraft;
    changed.insert(aircraft);
    changed.extend(carriers);
}

pub(crate) fn invalidate_sight_sources(game: &mut Game) {
    if let Some(sites) = &mut game.bookkeeping.sight_sites {
        sites.bases = None;
    }
}

pub(crate) fn city_state_sight_changed(game: &mut Game, owner: PlayerId) {
    if let Some(changes) = &mut game.bookkeeping.sight_relationship_changes
        && game
            .players
            .get(owner)
            .is_some_and(|player| player.kind == PlayerKind::CityState)
    {
        changes.city_states.insert(owner);
    }
}

pub(crate) fn war_sight_changed(game: &mut Game, a: PlayerId, b: PlayerId) {
    if game.bookkeeping.sight_relationship_changes.is_none() {
        return;
    }
    city_state_sight_changed(game, a);
    city_state_sight_changed(game, b);
    if game
        .systems
        .diplomacy
        .alliances
        .get(&Diplomacy::key(a, b))
        .is_some_and(|alliance| alliance.kind == crate::diplomacy::AllianceKind::Military)
    {
        military_sight_changed(game);
    }
}

pub(crate) fn military_sight_changed(game: &mut Game) {
    if let Some(changes) = &mut game.bookkeeping.sight_relationship_changes {
        changes.military = true;
    }
}

pub(crate) fn emergency_sight_changed(game: &mut Game) {
    if let Some(changes) = &mut game.bookkeeping.sight_relationship_changes {
        changes.detectors = true;
    }
}

pub(crate) fn advance_relationship_sight_clock(game: &mut Game) {
    let Some(changes) = &mut game.bookkeeping.sight_relationship_changes else {
        return;
    };
    if let Some(sites) = &game.bookkeeping.sight_sites
        && let Some(sharing) = &sites.sharing
    {
        changes.military |= sharing
            .military_expiration
            .is_some_and(|deadline| deadline <= game.turn);
        changes.detectors |= sharing
            .emergency_expiration
            .is_some_and(|deadline| deadline <= game.turn);
    }
}

pub(crate) fn free_cities_observer_added(game: &mut Game, actor: PlayerId) {
    if let Some(changes) = &mut game.bookkeeping.sight_relationship_changes {
        changes.new_free_cities = Some(actor);
    }
}

pub(crate) fn player_sight_life_changed(game: &mut Game, actor: PlayerId) {
    let Some(changes) = &mut game.bookkeeping.sight_relationship_changes else {
        return;
    };
    let Some(player) = game.players.get(actor) else {
        return;
    };
    changes.military = true;
    changes.detectors = true;
    match player.kind {
        PlayerKind::CityState => {
            changes.city_states.insert(actor);
        }
        PlayerKind::Major => {
            changes.city_states.extend(player.envoys.keys().copied());
            changes
                .city_states
                .extend(player.governors.iter().filter_map(|governor| {
                    if governor.kind != crate::diplomacy::GovernorKind::Amani {
                        return None;
                    }
                    game.cities.get(governor.city?).map(|city| city.owner)
                }));
        }
        _ => {}
    }
}

pub(crate) fn publish_incremental(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    owners: Option<&BTreeSet<PlayerId>>,
    moved_units: &[UnitId],
    resource_reveals: Option<&ResourceRevealRequirements>,
) {
    publish_incremental_with_relationship_changes(
        rules,
        game,
        passage,
        owners,
        moved_units,
        resource_reveals,
        false,
    );
}

/// Publish from the edited entities and terrain recorded by authoritative stores.
pub(crate) fn publish_incremental_with_relationship_changes(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    owners: Option<&BTreeSet<PlayerId>>,
    moved_units: &[UnitId],
    resource_reveals: Option<&ResourceRevealRequirements>,
    managed_relationships: bool,
) {
    publish_incremental_observing_npc(
        rules,
        game,
        passage,
        owners,
        moved_units,
        resource_reveals,
        managed_relationships,
        None,
    );
}

/// Changes in the active NPC's disclosed facts during an observed decision.
pub(crate) struct NpcSightChanges {
    pub(crate) actor: PlayerId,
    pub(crate) plots: Vec<PlotId>,
    pub(crate) charted: bool,
    pub(crate) contacts: bool,
    pub(crate) reset: bool,
}

impl NpcSightChanges {
    pub(crate) fn new(actor: PlayerId) -> Self {
        Self {
            actor,
            plots: Vec::new(),
            charted: false,
            contacts: false,
            reset: false,
        }
    }
}

pub(crate) fn publish_incremental_observing_npc(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    owners: Option<&BTreeSet<PlayerId>>,
    moved_units: &[UnitId],
    resource_reveals: Option<&ResourceRevealRequirements>,
    managed_relationships: bool,
    mut npc: Option<&mut NpcSightChanges>,
) {
    let relationships = std::mem::replace(
        &mut game.bookkeeping.sight_relationship_changes,
        managed_relationships.then(RelationshipChanges::default),
    );
    let previous = game.bookkeeping.sight_sites.take();
    let mut sites =
        previous.unwrap_or_else(|| Box::new(intelligence::Sites::for_decision_session()));
    game.board.refresh_movement_edges();
    let geometry = game.board.geometry();
    if let Some(mut changes) = WorldChanges::take(game).filter(|_| {
        sites.bases.is_some()
            && sites
                .ground_sight()
                .is_some_and(|ground| ground.geometry == geometry)
    }) {
        let had_post_contact = sites.post_contact.is_some();
        if let Some(post_contact) = sites.post_contact.take() {
            changes.merge(*post_contact);
        }
        if managed_relationships {
            changes.relationships = relationships;
        }
        let wonder_changed = sites.record_wonder_changes(game, &mut changes);
        let refresh_all_cliffs = sites.scoped_cliff_changes(&game.board, &mut changes.cliff_edges);
        if changes
            .relationships
            .as_ref()
            .is_some_and(RelationshipChanges::is_empty)
            && !had_post_contact
            && !changes.has_input_changes()
            && passage.is_none()
            && moved_units.is_empty()
            && owners.is_none_or(BTreeSet::is_empty)
            && !wonder_changed
            && !refresh_all_cliffs
            && changes.cliff_edges.is_empty()
            && sites.tracks_plot_changes
            && sites.sharing.is_some()
            && sites.observer_history.visible.is_some()
            && game.systems.environment.volcano_sites.is_some()
            && sites.bases.as_ref().unwrap().people_sources_match(game)
        {
            // The warm observer state has no changed facts to publish. Preserve
            // the hazard index refresh that accompanies discovery preparation.
            crate::environment::prepare_volcano_discovery(game);
            #[cfg(test)]
            {
                sites.idle_publications += 1;
                sites.unit_sample_work = 0;
                sites.observer_history.processed.clear();
                sites.observer_history.untracked_rows_checked = 0;
            }
        } else {
            sites.apply_changes(rules, game, &mut changes);
            let dirty = std::mem::take(&mut changes.plots);
            refresh(
                rules,
                game,
                passage,
                owners,
                Some(&dirty),
                moved_units,
                &mut sites,
                refresh_all_cliffs,
                resource_reveals,
                Some(&mut changes),
                npc.as_deref_mut(),
            );
        }
    } else {
        if let Some(npc) = npc {
            npc.reset = true;
        }
        sites.post_contact = None;
        sites.reconcile_for_publication(game);
        sites.sharing = None;
        let refresh_all_cliffs = sites.cliff_topology_changed(&game.board);
        let mut changes = WorldChanges {
            units: game.units.ids().collect(),
            cities: game.cities.ids().collect(),
            districts: game.districts.ids().collect(),
            city_sites_changed: true,
            ..Default::default()
        };
        sites.record_wonder_changes(game, &mut changes);
        sites.apply_changes(rules, game, &mut changes);
        refresh(
            rules,
            game,
            passage,
            None,
            None,
            moved_units,
            &mut sites,
            refresh_all_cliffs,
            resource_reveals,
            Some(&mut changes),
            None,
        );
    }
    game.bookkeeping.sight_sites = Some(sites);
}

#[derive(Default)]
struct SightInterests {
    rivers: bool,
    volcanoes: BTreeSet<PlotId>,
    deserts: bool,
    water: bool,
}

impl SightInterests {
    fn new(rules: &crate::rules::Ruleset, game: &mut Game) -> Self {
        Self {
            rivers: river_names::has_available_names(rules, game),
            volcanoes: crate::environment::pending_volcanoes(rules, game),
            deserts: terrain_territories::has_pending_territories(game),
            water: geography::has_pending_water(game),
        }
    }

    fn has_discoveries(&self) -> bool {
        self.rivers || self.has_other_discoveries()
    }

    fn has_other_discoveries(&self) -> bool {
        !self.volcanoes.is_empty() || self.deserts || self.water
    }

    fn contains(&self, game: &Game, plot: &PlotId) -> bool {
        self.volcanoes.contains(plot)
            || self.rivers && river_names::pending_at(game, *plot).next().is_some()
            || self.deserts && terrain_territories::pending_at(game, *plot)
            || self.water && geography::pending_water_at(game, *plot)
    }

    fn discover_at(
        &self,
        rules: &crate::rules::Ruleset,
        game: &mut Game,
        actor: PlayerId,
        plot: PlotId,
    ) {
        if self.volcanoes.contains(&plot) {
            crate::environment::discover_volcano(game, actor, plot);
        }
        if self.rivers {
            river_names::discover_at(rules, game, actor, plot);
        }
        if self.deserts {
            terrain_territories::discover_at(game, actor, plot);
        }
        if self.water {
            geography::discover_water_at(game, actor, plot);
        }
    }
}

/// Visibility membership for publication and discovery plots in sight-source order.
struct PublishedSight {
    plots: Shared<SightMembership>,
    additions: Vec<UnitSightAddition>,
}

impl PublishedSight {
    fn has_additions(&self) -> bool {
        !self.additions.is_empty()
    }
}

#[derive(Clone, Copy)]
struct UnitSightAddition {
    unit: UnitId,
    owner: PlayerId,
    plot: PlotId,
}

/// Direct teammates when the stock Teams Share Visibility option is enabled.
fn permanent_team_vision_partners(
    game: &Game,
    actor: PlayerId,
) -> impl Iterator<Item = PlayerId> + '_ {
    let eligible = game.teams_share_visibility
        && game
            .players
            .get(actor)
            .is_some_and(|p| p.alive && p.team.is_some());
    eligible
        .then(|| {
            game.players.iter().filter_map(move |(partner, player)| {
                (player.alive && crate::diplomacy::has_permanent_alliance(game, actor, partner))
                    .then_some(partner)
            })
        })
        .into_iter()
        .flatten()
}

fn detector_partners(game: &Game, actor: PlayerId) -> Vec<PlayerId> {
    let mut partners = crate::congress::emergency_vision_partners(game, actor);
    partners.extend(permanent_team_vision_partners(game, actor));
    partners.sort_unstable();
    partners.dedup();
    partners
}

// Freeze each needed player's independent sight before any contacts are resolved.
fn collect_base_sight(
    rules: &crate::rules::Ruleset,
    game: &Game,
    needed_bases: &BTreeSet<PlayerId>,
    carrier_ranges: &BTreeMap<UnitId, u32>,
    (sites, terrain): (&intelligence::Sites, SightTerrain<'_>),
    excluded_units: &[UnitId],
    sight_interests: Option<&SightInterests>,
) -> Vec<Option<SightPlots>> {
    let Some(last_owner) = needed_bases.last() else {
        return Vec::new();
    };
    // Player IDs index stable store slots, including gaps left by removed players.
    let mut base_sight: Vec<_> = (0..=last_owner.index()).map(|_| None).collect();
    for &owner in needed_bases {
        let mut visible = SightPlots::new(game.board.plots.len());
        let player = game.players.get(owner);
        // All owners collect current sight. Only living majors discover names
        // from unit additions, and only Barbarians consume scout reports.
        let sight_interests = sight_interests.filter(|interests| {
            player.is_some_and(|player| {
                player.kind == PlayerKind::Barbarian
                    || player.alive
                        && player.kind == PlayerKind::Major
                        && interests.has_discoveries()
            })
        });
        let bonuses = std::cell::LazyCell::new(|| {
            player
                .map(|player| crate::civilization::complete::CivilizationSight::new(rules, player))
        });
        for (unit_id, unit) in sites.units_of(game, std::iter::once(owner)) {
            if excluded_units.contains(&unit_id) {
                continue;
            }
            let Some((source, definition)) = SightSource::from_unit(rules, game, unit_id, unit)
            else {
                continue;
            };
            let range = definition
                .and_then(|definition| {
                    let bonuses = (*bonuses)?;
                    Some(crate::query::effective_sight_with_civilization_bonus(
                        rules,
                        game,
                        unit_id,
                        unit,
                        definition,
                        Some(carrier_ranges),
                        bonuses.bonus(unit, unit.embarked),
                    ))
                })
                .unwrap_or(2);
            visible.reveal_unit(
                terrain,
                rules,
                game,
                unit_id,
                (source, range),
                sight_interests,
            );
        }
        base_sight[owner.index()] = Some(visible);
    }
    for (owner, plot) in crate::culture::all_people_sight_sources(game) {
        if let Some(Some(visible)) = base_sight.get_mut(owner.index()) {
            reveal_exploration(
                terrain,
                rules,
                game,
                SightSource {
                    plot,
                    line: SightLine::Ground,
                },
                2,
                visible,
                false,
            );
        }
    }
    for (_, city) in game.cities.iter() {
        if let Some(Some(visible)) = base_sight.get_mut(city.owner.index()) {
            reveal_exploration(
                terrain,
                rules,
                game,
                SightSource {
                    plot: city.plot,
                    line: SightLine::Ground,
                },
                CITY_SIGHT_RANGE,
                visible,
                false,
            );
            for &plot in &city.territory {
                visible.record(plot);
            }
        }
    }
    base_sight
}

fn refresh(
    rules: &crate::rules::Ruleset,
    game: &mut Game,
    passage: Option<&PassageSight>,
    changed_owners: Option<&BTreeSet<PlayerId>>,
    changed_entities: Option<&[PlotId]>,
    moved_units: &[UnitId],
    sites: &mut intelligence::Sites,
    refresh_all_cliffs: bool,
    resource_reveals: Option<&ResourceRevealRequirements>,
    mut world_changes: Option<&mut WorldChanges>,
    mut npc: Option<&mut NpcSightChanges>,
) {
    let plot_count = game.board.plots.len();
    let mut short_sight = game.bookkeeping.short_sight.take();
    let mut cached_bases = sites.bases.take();
    let mut sharing = sites.sharing.take().unwrap_or_default();
    let mut observer_history = std::mem::take(&mut sites.observer_history);
    let ground = sites.ground_sight();
    if let Some(ground) = ground.filter(|_| stock_sight::applies(game, 2)) {
        let changed = changed_entities.filter(|_| sites.tracks_plot_changes);
        ShortFootprints::reconcile(&mut short_sight, rules, game, ground, changed);
    } else {
        short_sight = None;
    }
    let terrain = SightTerrain {
        ground,
        short_footprints: short_sight.as_ref(),
    };
    let carrier_ranges = crate::query::carrier_sight_ranges(rules, game);
    if world_changes.is_some() || sites.tracks_plot_changes && changed_entities.is_some() {
        let (all_units, all_cities);
        let mut moved_sources;
        let plots = changed_entities.unwrap_or_default();
        let changes = if let Some(changes) = world_changes.as_deref() {
            base_sight::Changes {
                units: &changes.units,
                cities: &changes.cities,
                plots,
            }
        } else if cached_bases.is_none() {
            all_units = game.units.ids().collect::<Vec<_>>();
            all_cities = game.cities.ids().collect::<Vec<_>>();
            base_sight::Changes {
                units: &all_units,
                cities: &all_cities,
                plots: &[],
            }
        } else {
            moved_sources = moved_units.to_vec();
            moved_sources.sort_unstable();
            moved_sources.dedup();
            base_sight::Changes {
                units: &moved_sources,
                cities: &[],
                plots,
            }
        };
        cached_bases.get_or_insert_with(Default::default).update(
            rules,
            game,
            terrain,
            &carrier_ranges,
            changes,
        );
    }
    // Freeze sharing alongside the base footprints. Reconcile effects caused by
    // first contacts in the next publication, after the current observers finish.
    let sharing_changes = sharing.reconcile(game, world_changes.as_deref());
    let tracked_observers = world_changes
        .as_deref()
        .is_some_and(|changes| changes.relationships.is_some());
    let remember_untracked_coverage =
        world_changes.is_some() && game.bookkeeping.sight_relationship_changes.is_none();
    if sharing_changes.roster
        && let Some(coverage) = &mut observer_history.untracked_coverage
    {
        coverage.retain(|actor| game.players.contains(actor));
    }
    let moved_owners: BTreeSet<_> = moved_units
        .iter()
        .filter_map(|&unit| game.units.get(unit).map(|unit| unit.owner))
        .chain(passage.map(|passage| passage.actor))
        .collect();
    let managed_bases = cached_bases.as_ref().filter(|_| world_changes.is_some());
    let targeted = managed_bases.is_some()
        && changed_entities.is_some()
        && !refresh_all_cliffs
        && sites.tracks_plot_changes;
    let reveal_requirements = OnceCell::new();
    let requirements = resource_reveals.unwrap_or_else(|| {
        reveal_requirements.get_or_init(|| ResourceRevealRequirements::new(rules))
    });
    let ObserverPlan {
        mut work,
        mut visible_observers,
    } = ObserverPlan::prepare(
        game,
        &mut observer_history,
        ObserverInputs {
            sharing: &sharing,
            sharing_changes,
            managed_bases,
            requirements,
            targeted,
            changed_owners,
            changed_entities,
            world_changes: world_changes.as_deref(),
            moved_owners: &moved_owners,
            passage,
        },
    );
    let recalculating_observers = || {
        work.iter()
            .filter_map(|(id, row)| row.recalculation.as_ref().map(|_| id))
    };
    let mut needed_bases = BTreeSet::new();
    let mut shared_bases = BTreeSet::new();
    for id in recalculating_observers() {
        needed_bases.insert(id);
        for partner in sharing.observers[&id]
            .partners()
            .filter(|&id| game.players.contains(id))
        {
            needed_bases.insert(partner);
            shared_bases.insert(partner);
        }
    }
    // When publication can use the changed-footprint journal, an unchanged
    // source only contributes ordered discoveries during a passage.
    let interests = if tracked_observers
        && let Some(bases) = managed_bases
        && passage.is_none_or(|passage| passage.waypoints.is_empty())
        && !moved_units
            .iter()
            .copied()
            .chain(
                passage
                    .into_iter()
                    .flat_map(|passage| passage.participants.iter().copied()),
            )
            .any(|unit| {
                game.units
                    .get(unit)
                    .and_then(|unit| game.players.get(unit.owner))
                    .is_some_and(|owner| owner.kind == PlayerKind::Major)
            })
        && !bases.has_changed_major_unit_sources(game, &needed_bases)
    {
        crate::environment::prepare_volcano_discovery(game);
        SightInterests::default()
    } else {
        SightInterests::new(rules, game)
    };
    let discoveries = interests.has_discoveries();
    let scout_reports = game
        .systems
        .npc
        .units
        .keys()
        .any(|&unit| crate::npc::observes_unit_sight(game, unit));
    let sight_interests = (discoveries || scout_reports).then_some(&interests);
    let may_track_passage = passage.is_some_and(|p| {
        !p.waypoints.is_empty()
            && (interests.has_other_discoveries()
                || scout_reports
                    && p.participants
                        .iter()
                        .any(|&unit| crate::npc::observes_unit_sight(game, unit))
                || interests.rivers
                    && game.players.get(p.actor).is_some_and(|player| {
                        player.kind == PlayerKind::Major
                            // A stationary scout can contribute final sight during
                            // another Barbarian unit's passage. Keep the exact
                            // geography gate for that scout's existing coverage.
                            || scout_reports
                                && player.kind == PlayerKind::Barbarian
                                && river_names::has_unnamed_land_crossing(game)
                    }))
    });
    let mut base_sight = if let Some(bases) = cached_bases.as_ref() {
        let mut current: Vec<_> = needed_bases
            .last()
            .map_or_else(Vec::new, |last| (0..=last.index()).map(|_| None).collect());
        for &owner in &needed_bases {
            let previous = &game.players.get(owner).unwrap().visible;
            let follows_waypoint =
                passage.is_some_and(|p| p.actor == owner && !p.waypoints.is_empty());
            // A prior published view covered every unchanged own footprint.
            // After a waypoint, stationary sight covers those same footprints,
            // except participants whose final footprints are in moved sight.
            // Without stationary sight, the final scan can report unchanged sources.
            let changed_only = world_changes.is_some()
                && (tracked_observers
                    || observer_history
                        .untracked_coverage
                        .as_ref()
                        .is_some_and(|coverage| coverage.uses_visible(owner, previous)))
                && (!follows_waypoint || may_track_passage);
            current[owner.index()] = Some(PublishedSight {
                plots: bases.plots(owner).clone(),
                additions: bases.additions(
                    game,
                    sites,
                    owner,
                    sight_interests,
                    (!follows_waypoint).then_some(&**previous),
                    changed_only,
                ),
            });
        }
        current
    } else {
        collect_base_sight(
            rules,
            game,
            &needed_bases,
            &carrier_ranges,
            (sites, terrain),
            &[],
            sight_interests,
        )
        .into_iter()
        .enumerate()
        .map(|(owner, sight)| {
            sight.map(|sight| {
                let previous = &game
                    .players
                    .get(PlayerId::from_index(owner))
                    .unwrap()
                    .visible;
                sight.publish_reusing(Some(previous))
            })
        })
        .collect()
    };
    let mut untracked_coverage = observer_history.untracked_coverage.take();
    if remember_untracked_coverage {
        untracked_coverage.get_or_insert_with(Default::default);
    } else {
        untracked_coverage = None;
    }
    let mut waypoint_sight = Vec::new();
    let mut journey_sight = SightMembership::default();
    if passage.is_some() {
        journey_sight.bind(plot_count);
    }
    if let Some(passage) = passage {
        for waypoint in &passage.waypoints {
            let mut known = SightPlots::new(plot_count);
            for (index, &unit) in passage.participants.iter().enumerate() {
                if let Some(sight) = passage.sight_at(rules, game, unit, index, waypoint) {
                    known.reveal_unit(
                        terrain,
                        rules,
                        game,
                        unit,
                        (sight.source, sight.range),
                        sight_interests,
                    );
                }
            }
            let known = known.publish();
            journey_sight.extend(known.plots.iter());
            waypoint_sight.push(known);
        }
    }
    let moved_sight = sight_interests.map(|interests| {
        let passage_units = passage
            .into_iter()
            .flat_map(|p| p.participants.iter().copied());
        collect_moved_unit_sight(
            rules,
            game,
            passage_units.chain(moved_units.iter().copied()),
            terrain,
            &carrier_ranges,
            interests,
        )
    });
    // Stationary coverage only participates when an ordered source can add a plot
    // during the passage or in the actor's final view.
    let tracks_passage = may_track_passage
        && passage.is_some_and(|p| {
            waypoint_sight.iter().any(PublishedSight::has_additions)
                || moved_sight
                    .as_ref()
                    .and_then(|moved| moved.get(&p.actor))
                    .is_some_and(PublishedSight::has_additions)
                || base_sight
                    .get(p.actor.index())
                    .and_then(Option::as_ref)
                    .is_some_and(PublishedSight::has_additions)
        });
    let assault_reveals =
        city_state_assault_reveals::Source::new(rules, game, passage, moved_units).and_then(
            |source| {
                work.get(source.owner)?.recalculation.as_ref()?;
                let observer = source.owner;
                let plots = source.district_additions(rules, game, terrain);
                (!plots.is_empty()).then_some((observer, plots))
            },
        );
    let stationary_sight = (tracks_passage || assault_reveals.is_some()).then(|| {
        let assault_bases;
        let bases = if tracks_passage {
            &needed_bases
        } else {
            let (observer, _) = assault_reveals.as_ref().unwrap();
            assault_bases = std::iter::once(*observer)
                .chain(sharing.observers[observer].partners())
                .collect();
            &assault_bases
        };
        let excluded = passage.map_or(moved_units, |p| &p.participants);
        if let Some(cached) = cached_bases.as_ref() {
            cached.stationary(bases, excluded)
        } else {
            collect_base_sight(
                rules,
                game,
                bases,
                &carrier_ranges,
                (sites, terrain),
                excluded,
                None,
            )
            .into_iter()
            .map(|sight| sight.map(|sight| sight.into_ordered().into()))
            .collect()
        }
    });
    // Suzerainty adds city-center sight outside the shareable base sight.
    let suzerain_sight: BTreeMap<PlayerId, Shared<SightMembership>> = recalculating_observers()
        .filter_map(|id| {
            if world_changes.is_some() && !tracks_passage && assault_reveals.is_none() {
                return None;
            }
            let centers = &sharing.observers[&id].suzerain_cities;
            if centers.is_empty() {
                return None;
            }
            let mut shared = SightPlots::new(plot_count);
            for &(_, center) in centers {
                reveal_exploration(
                    terrain,
                    rules,
                    game,
                    SightSource {
                        plot: center,
                        line: SightLine::Ground,
                    },
                    CITY_SIGHT_RANGE,
                    &mut shared,
                    false,
                );
            }
            Some((id, shared.into_ordered().into()))
        })
        .collect();
    // Replay the owner's aggregate sight. The simulator's separate suzerain
    // grant carries city-center sight, so it cannot identify recipient-only unit reveals.
    let mut assault_reveals = assault_reveals.map(|(observer, mut plots)| {
        let stationary_sight = stationary_sight.as_ref().expect("assault observer sight");
        let shared = suzerain_sight.get(&observer);
        plots.retain(|plot| {
            !shared.is_some_and(|shared| shared.contains(plot))
                && !std::iter::once(observer).chain(sharing.observers[&observer].partners()).any(|id| {
                    matches!(stationary_sight.get(id.index()), Some(Some(base)) if base.contains(plot))
                })
        });
        (observer, plots)
    });
    let sight_events = moved_sight
        .filter(|moved| {
            moved.values().any(PublishedSight::has_additions)
                || waypoint_sight.iter().any(PublishedSight::has_additions)
                || base_sight
                    .iter()
                    .flatten()
                    .any(PublishedSight::has_additions)
        })
        .map(|moved| {
            UnitSightEvents::new(
                game,
                &sharing,
                recalculating_observers().chain(passage.map(|passage| passage.actor)),
                stationary_sight.filter(|_| tracks_passage),
                moved,
            )
        });
    if let Some(events) = &sight_events {
        for owner in events.moved_owners() {
            work.schedule(owner);
        }
    }
    let mut passage_players = BTreeSet::new();
    let mut cliff_sight = None;
    let mut entity_knowledge = std::mem::take(&mut game.systems.entity_knowledge);
    let mut geography_observers = Vec::with_capacity(work.len());
    let mut geography_plots = BTreeMap::new();
    let mut roster_changes = world_changes
        .as_deref_mut()
        .map_or_else(BTreeMap::new, |changes| {
            std::mem::take(&mut changes.new_owners)
        });
    let world_changes = world_changes.as_deref();
    let geography_delta = world_changes.filter(|_| changed_entities.is_some());
    let home_sources: BTreeSet<_> = geography_delta
        .into_iter()
        .flat_map(|changes| {
            changes
                .units
                .iter()
                .filter_map(|&unit| game.units.get(unit).map(|unit| unit.owner))
                .chain(
                    changes
                        .cities
                        .iter()
                        .filter_map(|&city| game.cities.get(city).map(|city| city.owner)),
                )
        })
        .collect();
    let mut scoped_plot_knowledge =
        changed_entities.is_some() && !refresh_all_cliffs && sites.tracks_plot_changes;
    let mut contact_plots = BTreeSet::new();
    for &actor in &home_sources {
        if game
            .systems
            .geography
            .knowledge
            .get(&actor)
            .is_none_or(|state| state.home_continent.is_none())
        {
            work.schedule(actor);
        }
    }
    while let Some((id, observer_work)) = work.pop_first() {
        let Some(observer) = game.players.get(id) else {
            continue;
        };
        #[cfg(test)]
        observer_history.processed.push(id);
        let observer_sharing = &sharing.observers[&id];
        let detects_in_passage =
            passage.is_some_and(|p| id == p.actor || observer_sharing.detectors.contains(&p.actor));
        let recalculation = observer_work.recalculation;
        let recalculate = recalculation.is_some();
        let partners = observer_sharing.partners();
        let passage_for_player =
            passage.filter(|p| id == p.actor || partners.clone().any(|partner| partner == p.actor));
        let recalculated_sight = recalculation.map(|recalculation| {
            // Partners can still need the frozen base after its owner publishes sight.
            let base = &mut base_sight[id.index()];
            let mut visible = if shared_bases.contains(&id) {
                let base = base.as_mut().expect("recalculated sight owner");
                PublishedSight {
                    plots: base.plots.clone(),
                    additions: std::mem::take(&mut base.additions),
                }
            } else {
                base.take().expect("recalculated sight owner")
            };
            let (plots, changes) =
                if let Some(bases) = cached_bases.as_ref().filter(|_| world_changes.is_some()) {
                    let shared = partners
                        .clone()
                        .map(|partner| &**bases.plots(partner))
                        .chain(
                            observer_sharing
                                .suzerain_cities
                                .iter()
                                .filter_map(|&(city, _)| bases.city_center(city)),
                        );
                    let (plots, changes) = match recalculation {
                        SightRecalculation::Full => coverage::publish_full(
                            plot_count,
                            &observer.visible,
                            &visible.plots,
                            shared,
                        ),
                        SightRecalculation::Local(dirty) => {
                            dirty.publish(&observer.visible, &visible.plots, shared)
                        }
                    };
                    (plots, Some(changes))
                } else {
                    let shared = partners.clone().filter_map(|partner| {
                        let source = base_sight.get(partner.index())?.as_ref()?;
                        Some(&*source.plots)
                    });
                    let suzerain = suzerain_sight.get(&id).map(|shared| &**shared);
                    let (plots, _) = coverage::publish_full(
                        plot_count,
                        &observer.visible,
                        &visible.plots,
                        shared.chain(suzerain),
                    );
                    (plots, None)
                };
            if let Some(coverage) = &mut untracked_coverage {
                coverage.remember(id, &plots);
            }
            visible.plots = plots;
            (visible, changes)
        });
        let (new_visible, plot_changes) = recalculated_sight.unzip();
        let plot_changes = plot_changes.flatten();
        let new_visible = new_visible.as_ref();
        let visible = new_visible
            .as_ref()
            .map_or(&*observer.visible, |sight| &*sight.plots);
        let sight_reused = std::ptr::eq(visible, &*observer.visible);
        let glimpsed = passage_for_player.map(|_| {
            passage_players.insert(id);
            let mut observed = visible.clone();
            observed.extend(journey_sight.iter());
            observed
        });
        let observed = glimpsed.as_ref().unwrap_or(visible);
        let major_observer = observer.alive && observer.kind == PlayerKind::Major;
        let discovering_sites = major_observer && discoveries;
        let reporting_scouts = scout_reports && observer.kind == PlayerKind::Barbarian;
        let unit_transitions = sight_events
            .as_ref()
            .filter(|events| {
                (discovering_sites || reporting_scouts)
                    && (recalculate
                        || passage.is_some_and(|p| p.actor == id)
                        || events.has_moved(id))
            })
            .map(|events| {
                let waypoints = if passage.is_some_and(|p| id == p.actor) {
                    &waypoint_sight[..]
                } else {
                    &[]
                };
                events.transitions_for(
                    id,
                    waypoints,
                    new_visible,
                    &suzerain_sight,
                    discovering_sites,
                )
            })
            .unwrap_or_default();
        // A moved detector can change targetability on plots where sight itself
        // remains unchanged. Other observers only need new or changed locations.
        let changed_detector_sharing = observer_work.detector_sharing_changed;
        let moved_detector = world_changes.is_none()
            && changed_owners.is_some_and(|owners| {
                owners.contains(&id)
                    || observer_sharing
                        .detectors
                        .iter()
                        .any(|partner| owners.contains(partner))
            });
        let scoped_sightings = changed_entities.is_some()
            && !moved_detector
            && !changed_detector_sharing
            && passage_for_player.is_none()
            && entity_knowledge.for_player(id).is_some();
        let sees = |plot: &PlotId| {
            visible.contains(plot) || passage_for_player.is_some() && journey_sight.contains(plot)
        };
        let dirty_observed = changed_entities
            .filter(|_| scoped_sightings || scoped_plot_knowledge)
            .map(|changed| {
                let mut dirty = observer_work.plots;
                if targeted {
                    if !sight_reused {
                        dirty.retain(&sees);
                    }
                } else {
                    dirty.extend(changed.iter().chain(&contact_plots).copied().filter(&sees));
                    if let Some(bases) = cached_bases.as_ref().filter(|_| world_changes.is_some()) {
                        dirty.extend(
                            bases
                                .detector_changes()
                                .filter(|(owner, _)| {
                                    *owner == id || observer_sharing.detectors.contains(owner)
                                })
                                .flat_map(|(_, plots)| plots.iter().copied())
                                .filter(&sees),
                        );
                    }
                }
                if !sight_reused || glimpsed.is_some() {
                    if let Some(changes) = &plot_changes {
                        dirty.extend(changes.gained.iter().copied());
                        if glimpsed.is_some() {
                            dirty.extend(
                                journey_sight
                                    .iter()
                                    .filter(|p| !observer.visible.contains(p)),
                            );
                        }
                    } else {
                        dirty.extend(observed.difference(&observer.visible));
                    }
                }
                dirty
            });
        let dirty_visible = dirty_observed.as_ref().filter(|_| scoped_sightings);
        let mut npc = npc.as_deref_mut().filter(|changes| changes.actor == id);
        let (new_contacts, contact_changes) = if recalculate
            || dirty_visible.is_none_or(|dirty| !dirty.is_empty())
            || roster_changes.contains_key(&id)
        {
            intelligence::Observer {
                actor: id,
                visible,
                observed: dirty_visible.map_or(
                    intelligence::ObservedPlots::Sight(observed),
                    intelligence::ObservedPlots::Changed,
                ),
                sight_changed: recalculate,
                lost: plot_changes.as_ref().map(|changes| changes.lost.as_slice()),
                reconcile_roster: changed_entities.is_none(),
                roster_changes: roster_changes.get(&id),
                passage: passage_for_player,
                detector_partners: &observer_sharing.detectors,
                detects_in_passage,
                carrier_ranges: &carrier_ranges,
            }
            .update_tracking(
                rules,
                game,
                sites,
                entity_knowledge.for_player_mut(id),
                npc.is_some(),
            )
        } else {
            (Vec::new(), false)
        };
        // A managed refresh reuses cliff knowledge only after publishing
        // sight in this session. Every previously visible plot was already
        // discovered. A fresh refresh can repair missing discovery history.
        let newly_discovered: Vec<_> = if refresh_all_cliffs {
            observed.difference(&observer.discovered).collect()
        } else if sight_reused && glimpsed.is_none() {
            Vec::new()
        } else if let Some(changes) = &plot_changes {
            changes
                .gained
                .iter()
                .copied()
                .chain(
                    passage_for_player
                        .into_iter()
                        .flat_map(|_| journey_sight.iter()),
                )
                .filter(|plot| !observer.discovered.contains(plot))
                .collect()
        } else {
            observed
                .difference(&observer.visible)
                .filter(|plot| !observer.discovered.contains(plot))
                .collect()
        };
        if let Some(npc) = npc.as_deref_mut() {
            npc.reset |= refresh_all_cliffs
                || passage_for_player.is_some()
                || (!sight_reused && plot_changes.is_none())
                || !new_contacts.is_empty();
            npc.contacts |= contact_changes;
            npc.charted |= !newly_discovered.is_empty();
            if let Some(changes) = &plot_changes {
                npc.plots.extend(&changes.gained);
                npc.plots.extend(&changes.lost);
            }
            if let Some(changes) = world_changes {
                for &(a, b) in &changes.cliff_edges {
                    if visible.contains(&a) && visible.contains(&b) {
                        npc.plots.extend([a, b]);
                    }
                }
            }
        }
        let circumnavigated = major_observer
            && !newly_discovered.is_empty()
            && observed != &*observer.visible
            && completes_circumnavigation(game, id, &newly_discovered);
        let hidden_resources = world_changes
            .and_then(|_| observer_history.hidden_resources(id))
            .unwrap_or_else(|| hidden_resources(requirements, game, id, observer));
        let reveal_changed = observer_work.resources_changed;
        if targeted && let Some(changes) = &plot_changes {
            visible_observers
                .as_mut()
                .unwrap()
                .update(id, &changes.gained, &changes.lost);
        }
        if let Some(player) = game.players.get_mut(id) {
            if !newly_discovered.is_empty() {
                player.discovered.bind(plot_count);
                player.discovered.extend(newly_discovered);
            }
            let visible = new_visible
                .as_ref()
                .map_or(&*player.visible, |sight| &*sight.plots);
            let observed = glimpsed.as_ref().unwrap_or(visible);
            if refresh_all_cliffs || !sight_reused || passage_for_player.is_some() {
                let mut record_cliffs = |plots| {
                    if refresh_all_cliffs {
                        cliff_sight
                            .get_or_insert_with(|| CliffSight::new(&game.board))
                            .record(&game.board, plots, &mut player.known_cliff_edges);
                    } else {
                        record_new_cliff_edges(
                            &game.board,
                            plots,
                            &player.visible,
                            &mut player.known_cliff_edges,
                        );
                    }
                };
                if refresh_all_cliffs || (!sight_reused && plot_changes.is_none()) {
                    record_cliffs(visible);
                }
                if passage_for_player.is_some() {
                    for waypoint in &waypoint_sight {
                        record_cliffs(&waypoint.plots);
                    }
                }
                if !refresh_all_cliffs && let Some(changes) = &plot_changes {
                    record_cliff_edges_from(
                        &game.board,
                        visible,
                        &player.visible,
                        changes.gained.iter().copied(),
                        &mut player.known_cliff_edges,
                    );
                }
            }
            if !refresh_all_cliffs && let Some(changes) = world_changes {
                for &edge in &changes.cliff_edges {
                    if (visible.contains(&edge.0) && visible.contains(&edge.1))
                        || passage_for_player.is_some()
                            && waypoint_sight.iter().any(|waypoint| {
                                waypoint.plots.contains(&edge.0) && waypoint.plots.contains(&edge.1)
                            })
                    {
                        player
                            .known_cliff_edges
                            .insert(edge, game.board.cliff_edges.contains(&edge));
                    }
                }
            }
            // Previously visible plots already hold current facts for an
            // exclusive scoped publication. Include changed tiles and every
            // newly observed tile, including passage-only glimpses.
            let memory_plots = dirty_observed
                .as_ref()
                .filter(|_| scoped_plot_knowledge && !reveal_changed)
                .map_or(
                    intelligence::ObservedPlots::Sight(observed),
                    intelligence::ObservedPlots::Changed,
                );
            if !memory_plots.is_empty() {
                publish_observed_plots_tracking(
                    &game.board,
                    memory_plots,
                    &mut player.known_plots,
                    |resource| hidden_resources.contains(*resource),
                    npc.as_deref_mut(),
                );
            }
            if let Some(visible) = new_visible {
                player.visible = visible.plots.clone();
            }
            player.met.extend(new_contacts.iter().copied());
        }
        if let Some(changes) = geography_delta {
            let mut added = plot_changes.map_or_else(Vec::new, |changes| changes.gained);
            let gained_count = added.len();
            if passage_for_player.is_some() {
                added.extend(journey_sight.iter());
            }
            if !changes.wonder_plots.is_empty() {
                let visible = &*game.players.get(id).unwrap().visible;
                let observed = glimpsed.as_ref().unwrap_or(visible);
                added.extend(
                    changes
                        .wonder_plots
                        .iter()
                        .copied()
                        .filter(|plot| observed.contains(plot)),
                );
            }
            if added.len() != gained_count {
                added.sort_unstable();
                added.dedup();
            }
            let home_pending = home_sources.contains(&id)
                && game
                    .systems
                    .geography
                    .knowledge
                    .get(&id)
                    .is_none_or(|state| state.home_continent.is_none());
            if !added.is_empty() || home_pending {
                geography_observers.push(id);
                geography_plots.insert(id, added);
            }
        } else if changed_entities.is_none() || recalculate || passage_for_player.is_some() {
            geography_observers.push(id);
        }
        if let Some((_, plots)) = assault_reveals.take_if(|(actor, _)| *actor == id) {
            for plot in plots {
                crate::npc::city_state_assault_knowledge::on_plot_revealed(rules, game, id, plot);
            }
        }
        if world_changes.is_none()
            || changed_entities.is_none()
            || !sight_reused
            || dirty_observed
                .as_ref()
                .is_some_and(|plots| !plots.is_empty())
            || passage_for_player.is_some()
        {
            crate::movement::portals::refresh_knowledge(rules, game, id);
        }
        if discovering_sites {
            for addition in unit_transitions
                .iter()
                .filter(|addition| addition.owner == id)
            {
                interests.discover_at(rules, game, id, addition.plot);
            }
        }
        if reporting_scouts {
            for addition in unit_transitions {
                crate::npc::on_unit_sight(game, addition.unit, addition.owner, addition.plot);
            }
        }
        let first_meets = game.systems.diplomacy.first_meet_envoys.len();
        let mut met_major = false;
        for target in new_contacts {
            crate::research_boosts::contact_added(game, id, target);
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
            if world_changes.is_some() {
                if let Some(mut changes) =
                    WorldChanges::take(game).filter(WorldChanges::has_input_changes)
                {
                    sites.apply_changes(rules, game, &mut changes);
                    if targeted {
                        route_plots(
                            &mut work,
                            visible_observers.as_ref().unwrap(),
                            changes.plots.iter().copied(),
                            Some(id),
                        );
                        for (&actor, _) in changes
                            .new_owners
                            .range((std::ops::Bound::Excluded(id), std::ops::Bound::Unbounded))
                        {
                            work.schedule(actor);
                        }
                    } else {
                        contact_plots.extend(&changes.plots);
                    }
                    merge_ownership(&mut roster_changes, changes.new_owners.clone());
                    if let Some(post_contact) = &mut sites.post_contact {
                        post_contact.merge(changes);
                    } else {
                        sites.post_contact = Some(Box::new(changes));
                    }
                }
            } else {
                sites.rebuild_after_contact(game);
                cached_bases = None;
                scoped_plot_knowledge = false;
            }
        }
        if met_major {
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
    game.bookkeeping.short_sight = short_sight;
    sites.bases = cached_bases;
    if world_changes.is_some() {
        if !targeted {
            visible_observers
                .get_or_insert_with(Default::default)
                .rebuild(game);
        }
        observer_history.visible = visible_observers;
    }
    observer_history.untracked_coverage = untracked_coverage;
    observer_history.work = work;
    sites.observer_history = observer_history;
    if world_changes.is_some() {
        sites.sharing = Some(sharing);
    }
    let surveyed_continents = (sites.tracks_plot_changes
        && game.systems.geography.continent_names.len() > 1)
        .then(|| {
            sites
                .surveyed_continents
                .get_or_insert_with(Box::default)
                .as_mut()
        });
    let mut post_contact_units = BTreeSet::new();
    let mut post_contact_cities = Vec::new();
    if let (Some(changes), Some(post_contact)) = (geography_delta, &sites.post_contact) {
        if !post_contact.gift_units.is_empty() {
            post_contact_units.extend(changes.gift_units.iter().chain(&post_contact.gift_units));
        }
        if !post_contact.cities.is_empty() {
            post_contact_cities.extend_from_slice(&changes.cities);
            post_contact_cities.extend_from_slice(&post_contact.cities);
            post_contact_cities.sort_unstable();
            post_contact_cities.dedup();
        }
    }
    crate::geography::refresh_discoveries_with_passage(
        rules,
        game,
        geography_observers,
        passage,
        &passage_players,
        &journey_sight,
        surveyed_continents,
        geography_delta.map(|changes| crate::geography::DiscoveryChanges {
            observed: &geography_plots,
            units: if post_contact_units.is_empty() {
                &changes.gift_units
            } else {
                &post_contact_units
            },
            cities: if post_contact_cities.is_empty() {
                &changes.cities
            } else {
                &post_contact_cities
            },
            wonder_plots: &changes.wonder_plots,
        }),
    );
}

fn publish_observed_plots(
    board: &crate::hex::Board,
    observed: intelligence::ObservedPlots<'_>,
    known_plots: &mut KnownPlots,
    is_hidden: impl Fn(&ResourceKind) -> bool,
) {
    publish_observed_plots_tracking(board, observed, known_plots, is_hidden, None);
}

fn publish_observed_plots_tracking(
    board: &crate::hex::Board,
    observed: intelligence::ObservedPlots<'_>,
    known_plots: &mut KnownPlots,
    is_hidden: impl Fn(&ResourceKind) -> bool,
    changes: Option<&mut NpcSightChanges>,
) {
    let Some((first, last)) = observed.bounds() else {
        return;
    };
    let mut updates = Vec::new();
    let mut check = |plot, remembered: Option<&Plot>| {
        let Some(actual) = board.get(plot) else {
            return;
        };
        let hidden = actual.resource.as_ref().is_some_and(&is_hidden);
        if remembered.is_some_and(|known| known_plot_matches(known, actual, hidden)) {
            return;
        }
        let mut known = actual.clone();
        if hidden {
            known.resource = None;
        }
        updates.push((plot, known));
    };
    // When sight covers much of the remembered map, scan its range in plot
    // order. A small visible area can use lookups to skip distant history.
    if known_plots.len() > observed.len().saturating_mul(2) {
        for plot in observed.iter() {
            check(plot, known_plots.get(&plot));
        }
    } else if let intelligence::ObservedPlots::Sight(_) = observed {
        let mut matched = 0;
        for (&plot, tile) in known_plots.range(first..=last) {
            if observed.contains(&plot) {
                matched += 1;
                check(plot, Some(tile));
            }
        }
        // Newly visible plots and old saves can lack remembered entries.
        if matched != observed.len() {
            for plot in observed.iter() {
                if !known_plots.contains_key(&plot) {
                    check(plot, None);
                }
            }
        }
    } else {
        let mut known = known_plots.range(first..=last);
        let mut next = known.next();
        for plot in observed.iter() {
            while next.is_some_and(|(&id, _)| id < plot) {
                next = known.next();
            }
            check(
                plot,
                next.filter(|&(&id, _)| id == plot).map(|(_, tile)| tile),
            );
        }
    }
    if let Some(changes) = changes {
        changes.charted |= updates.iter().any(|(plot, _)| !known_plots.contains_key(plot));
        changes.plots.extend(updates.iter().map(|&(plot, _)| plot));
    }
    if !updates.is_empty() {
        known_plots.extend(updates);
    }
}

/// Whether remembered knowledge already equals the actual plot, with its resource
/// withheld when hidden.
fn known_plot_matches(known: &Plot, actual: &Plot, hidden: bool) -> bool {
    let Plot {
        terrain,
        hills,
        feature,
        original_vegetation,
        resource,
        river,
        owner,
        city,
        district,
        improvement,
        wonder,
        road,
        route_pillaged,
        appeal,
    } = actual;
    // Sight commonly republishes unchanged terrain. Group the inexpensive
    // comparisons so each field needs no separate short-circuit branch.
    let ground_matches = (*terrain == known.terrain)
        & (*hills == known.hills)
        & (*feature == known.feature)
        & (*river == known.river)
        & (*road == known.road)
        & (*route_pillaged == known.route_pillaged)
        & (*appeal == known.appeal);
    ground_matches
        && *original_vegetation == known.original_vegetation
        && *owner == known.owner
        && *city == known.city
        && *district == known.district
        && improvement == &known.improvement
        && wonder == &known.wonder
        && resource.as_ref().filter(|_| !hidden) == known.resource.as_ref()
}

/// An unchanged shoreline only needs edges with a newly visible endpoint.
fn record_new_cliff_edges(
    board: &crate::hex::Board,
    visible: &SightMembership,
    previous: &SightMembership,
    known: &mut KnownCliffEdges,
) {
    record_cliff_edges_from(
        board,
        visible,
        previous,
        visible.difference(previous),
        known,
    );
}

fn record_cliff_edges_from(
    board: &crate::hex::Board,
    visible: &SightMembership,
    previous: &SightMembership,
    added: impl Iterator<Item = PlotId>,
    known: &mut KnownCliffEdges,
) {
    let geometry = board.geometry();
    let mut changed = Vec::new();
    let mut neighbors = [PlotId(0); 6];
    for a in added {
        for &b in geometry.neighbors_into(a, &mut neighbors) {
            // Two newly visible endpoints would otherwise visit the same edge twice.
            if (a < b || previous.contains(&b)) && visible.contains(&b) {
                let edge = crate::cliffs::edge(a, b);
                if edge.0.index() < board.plots.len() {
                    let cliff = board.cliff_edges.contains(&edge);
                    if known.get(&edge) != Some(&cliff) {
                        changed.push((edge, cliff));
                    }
                }
            }
        }
    }
    if !changed.is_empty() {
        known.extend(changed);
    }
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
        visible: &SightMembership,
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
        visible: &SightMembership,
        mut record: impl FnMut(PlotId, &[(PlotId, bool)]),
    ) {
        let geometry = board.geometry();
        for plot in visible.iter() {
            if let Some(mark) = self.marks.get_mut(plot.index()) {
                *mark |= Self::VISIBLE;
            }
        }
        for a in visible.iter() {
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
    visible: PlotBitmap,
    short_sources: [PlotBitmap; 4],
    plots: Vec<PlotId>,
    additions: Vec<UnitSightAddition>,
}

impl SightPlots {
    fn new(plot_count: usize) -> Self {
        Self {
            visible: PlotBitmap::new(plot_count),
            short_sources: std::array::from_fn(|_| PlotBitmap::new(plot_count)),
            plots: Vec::new(),
            additions: Vec::new(),
        }
    }

    fn contains(&self, plot: PlotId) -> bool {
        self.visible
            .contains(plot)
            .unwrap_or_else(|| self.plots.contains(&plot))
    }

    fn record(&mut self, plot: PlotId) {
        if self.visible.insert(plot) != Some(false) {
            self.plots.push(plot);
        }
    }

    #[inline]
    fn reveal_if(&mut self, plot: PlotId, clear: impl FnOnce() -> bool) {
        if !self.contains(plot) && clear() {
            self.record(plot);
        }
    }

    /// Mark a short stock source before tracing its independent footprint.
    /// Other sources at this origin can differ by range or the Sentry promotion.
    fn new_stock_source(&mut self, center: PlotId, range: u32, ignore_woods: bool) -> bool {
        if !matches!(range, 2 | 3) {
            return true;
        }
        let source = (range - 2 + 2 * u32::from(ignore_woods)) as usize;
        self.short_sources[source].insert(center).unwrap_or(true)
    }

    fn into_ordered(self) -> SightMembership {
        SightMembership::from_bitmap(self.visible, self.plots)
    }

    fn reveal_unit(
        &mut self,
        terrain: SightTerrain<'_>,
        rules: &crate::rules::Ruleset,
        game: &Game,
        unit: UnitId,
        (source, range): (SightSource, u32),
        interests: Option<&SightInterests>,
    ) {
        let first = self.plots.len();
        let scout = interests.is_some() && crate::npc::observes_unit_sight(game, unit);
        let owner = interests
            .and_then(|_| game.units.get(unit))
            .map(|unit| unit.owner);
        let major = interests.is_some_and(SightInterests::has_discoveries)
            && owner
                .and_then(|owner| game.players.get(owner))
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major);
        reveal_exploration(terrain, rules, game, source, range, self, scout || major);
        if (scout || major)
            && let Some(owner) = owner
        {
            self.additions.extend(
                self.plots[first..]
                    .iter()
                    .filter(|plot| {
                        scout || interests.is_some_and(|pending| pending.contains(game, plot))
                    })
                    .map(|&plot| UnitSightAddition { unit, owner, plot }),
            );
        }
    }

    fn publish(self) -> PublishedSight {
        self.publish_reusing(None)
    }

    fn publish_reusing(mut self, previous: Option<&Shared<SightMembership>>) -> PublishedSight {
        let additions = std::mem::take(&mut self.additions);
        let membership = self.into_ordered();
        let plots = previous
            .filter(|previous| ***previous == membership)
            .cloned()
            .unwrap_or_else(|| membership.into());
        PublishedSight { plots, additions }
    }
}

const SHORT_SIGHT_RADIUS: usize = 3;
const SHORT_SIGHT_PLOTS: usize = sight_radius_size(SHORT_SIGHT_RADIUS);

const fn sight_radius_size(radius: usize) -> usize {
    1 + 3 * radius * (radius + 1)
}

// Stock discovery uses the sequence of raw coordinates, including those that
// will be clipped or wrapped at the edge of the board.
const SHORT_SIGHT_RINGS: [(crate::hex::Hex, usize); SHORT_SIGHT_PLOTS] = {
    use crate::hex::Hex;

    let mut target = Hex { q: 0, r: 0 };
    let mut offsets = [(target, 0); SHORT_SIGHT_PLOTS];
    let mut next = 1;
    let mut ring = 1;
    while ring <= SHORT_SIGHT_RADIUS {
        target.r += 1;
        offsets[next] = (target, 0);
        next += 1;
        let mut side = 0;
        while side < Hex::DIRECTIONS.len() {
            let direction = Hex::DIRECTIONS[side];
            let mut step = if side == 0 { 1 } else { 0 };
            while step < ring {
                target.q += direction.q;
                target.r += direction.r;
                offsets[next] = (target, side);
                next += 1;
                step += 1;
            }
            side += 1;
        }
        ring += 1;
    }
    offsets
};

fn visit_sight_rings(radius: u32, mut visit: impl FnMut(crate::hex::Hex, u32, usize)) {
    if radius <= SHORT_SIGHT_RADIUS as u32 {
        for distance in 1..=radius as usize {
            for &(offset, direction) in
                &SHORT_SIGHT_RINGS[sight_radius_size(distance - 1)..sight_radius_size(distance)]
            {
                visit(offset, distance as u32, direction);
            }
        }
        return;
    }
    let mut target = crate::hex::Hex::default();
    for distance in 1..=radius {
        // Start from the last raw coordinate even where a board edge clips it.
        target = target.neighbor(5);
        visit(target, distance, 0);
        for direction in 0..6 {
            let start = u32::from(direction == 0);
            for _ in start..distance {
                target = target.neighbor(direction);
                visit(target, distance, direction);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct SightTerrain<'a> {
    ground: Option<&'a GroundSight>,
    short_footprints: Option<&'a stock_sight::ShortFootprints>,
}

fn reveal_exploration(
    terrain: SightTerrain<'_>,
    rules: &crate::rules::Ruleset,
    game: &Game,
    source: SightSource,
    range: u32,
    visible: &mut SightPlots,
    ordered_rings: bool,
) {
    if !matches!(source.line, SightLine::Flying) && stock_sight::applies(game, range) {
        let ignore_woods = matches!(source.line, SightLine::ThroughWoods);
        if !visible.new_stock_source(source.plot, range, ignore_woods) {
            return;
        }
        if let Some((footprints, ground)) = terrain.short_footprints.zip(terrain.ground)
            && let Some(plots) =
                footprints.get(rules, game, ground, source.plot, range, ignore_woods)
        {
            for &plot in plots {
                visible.record(plot);
            }
        } else {
            stock_sight::reveal(
                rules,
                game,
                source.plot,
                range,
                terrain.ground,
                ignore_woods,
                |plot| visible.record(plot),
            );
        }
    } else {
        reveal_radius(
            terrain.ground,
            &game.board,
            source.plot,
            range,
            source.line,
            visible,
            ordered_rings,
        );
    }
}

fn reveal_radius(
    ground_sight: Option<&GroundSight>,
    board: &crate::hex::Board,
    center: PlotId,
    radius: u32,
    line: SightLine,
    visible: &mut SightPlots,
    ordered_rings: bool,
) {
    if board.get(center).is_none() {
        return;
    }
    let ground_sight = ground_sight.expect("invalid board dimensions");
    let geometry = ground_sight.geometry;
    let Some(hex) = geometry.hex(center) else {
        return;
    };
    // The nearest wrapped image is no farther than this raw coordinate, so
    // the center and adjacent plots can bypass the blocker test.
    let mut visit = |target, adjacent| {
        if let Some(p) = geometry.id_at(target) {
            visible.reveal_if(p, || {
                adjacent
                    || matches!(line, SightLine::Flying)
                    || ground_sight.unobstructed_in_radius(
                        board,
                        (center, hex),
                        (p, target),
                        radius,
                        matches!(line, SightLine::ThroughWoods),
                    )
            });
        }
    };
    if radius <= SHORT_SIGHT_RADIUS as u32 || ordered_rings {
        visit(hex, true);
        visit_sight_rings(radius, |offset, distance, _| {
            visit(
                crate::hex::Hex {
                    q: hex.q + offset.q,
                    r: hex.r + offset.r,
                },
                distance == 1,
            );
        });
    } else {
        let radius = radius as i32;
        for dq in -radius..=radius {
            for dr in (-radius).max(-dq - radius)..=radius.min(-dq + radius) {
                let adjacent = (-1..=1).contains(&dq)
                    && (-1..=1).contains(&dr)
                    && (-1..=1).contains(&(dq + dr));
                visit(
                    crate::hex::Hex {
                        q: hex.q + dq,
                        r: hex.r + dr,
                    },
                    adjacent,
                );
            }
        }
    }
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
    observer: UnitId,
    source: SightSource,
    range: u32,
    reveals_concealed: OnceCell<bool>,
    stock_footprint: OnceCell<Vec<PlotId>>,
}

pub(crate) fn unit_sight<'a>(
    rules: &'a crate::rules::Ruleset,
    game: &'a Game,
    observer: UnitId,
) -> Option<UnitSight<'a>> {
    let unit = game.units.get(observer)?;
    let (source, definition) = SightSource::from_unit(rules, game, observer, unit)?;
    Some(UnitSight::from_source(
        rules,
        game,
        observer,
        source,
        crate::query::unit_sight_range_with_carriers(
            rules, game, observer, unit, definition, None,
        )?,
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
    let definition = rules.units.get(unit.kind)?;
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
        crate::query::unit_sight_range_with_carriers(
            rules,
            game,
            observer,
            unit,
            Some(definition),
            None,
        )?,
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
    let (mut source, definition) = SightSource::from_unit(rules, game, observer, unit)?;
    source.plot = plot;
    Some(UnitSight::from_source(
        rules,
        game,
        observer,
        source,
        crate::query::unit_sight_range_with_embarkation(
            rules, game, observer, unit, definition, embarked,
        )?,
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
            observer,
            source,
            range,
            reveals_concealed: OnceCell::new(),
            stock_footprint: OnceCell::new(),
        }
    }

    fn reveals_concealed(&self) -> bool {
        *self
            .reveals_concealed
            .get_or_init(|| crate::tactics::reveals_concealed(self.rules, self.game, self.observer))
    }

    fn visible_distance(&self, plot: PlotId) -> Option<u32> {
        let distance = self.game.board.distance(self.source.plot, plot)?;
        if distance > self.range {
            return None;
        }
        let line = self.source.line;
        let seen = if distance <= 1 || matches!(line, SightLine::Flying) {
            true
        } else if stock_sight::applies(self.game, self.range) {
            self.stock_footprint
                .get_or_init(|| {
                    let mut footprint = Vec::new();
                    stock_sight::reveal(
                        self.rules,
                        self.game,
                        self.source.plot,
                        self.range,
                        None,
                        matches!(line, SightLine::ThroughWoods),
                        |plot| footprint.push(plot),
                    );
                    footprint
                })
                .contains(&plot)
        } else {
            line.unobstructed(self.game, self.source.plot, plot)
        };
        seen.then_some(distance)
    }

    pub(crate) fn sees_plot(&self, plot: PlotId) -> bool {
        self.visible_distance(plot).is_some()
    }

    /// Attack planning uses the live source's footprint when it covers the
    /// request. Otherwise it projects the unit's sight at the requested range.
    pub(crate) fn sees_plot_from_attack_origin(
        &self,
        from: PlotId,
        to: PlotId,
        distance: u32,
    ) -> bool {
        if from == self.source.plot && distance <= self.range {
            return self.sees_plot(to);
        }
        Self::from_source(
            self.rules,
            self.game,
            self.observer,
            SightSource {
                plot: from,
                line: self.source.line,
            },
            distance,
        )
        .sees_plot(to)
    }

    fn detects_at(&self, plot: PlotId) -> bool {
        self.visible_distance(plot)
            .is_some_and(|distance| distance <= 1 || self.reveals_concealed())
    }

    /// Search within the observer's range before testing line of sight or detection.
    pub(crate) fn any_candidate_span(
        &self,
        bounds: std::ops::RangeInclusive<PlotId>,
        matches: impl FnMut(PlotId, PlotId) -> bool,
    ) -> bool {
        let board = &self.game.board;
        if self.source.plot.index() >= board.plots.len() {
            return false;
        }
        let (first, last) = bounds.into_inner();
        let last = last.min(PlotId((board.plots.len() - 1) as u32));
        board
            .geometry()
            .any_radius_row_span(self.source.plot, self.range, first..=last, matches)
    }

    pub(crate) fn spots(&self, target: UnitId) -> bool {
        self.game
            .units
            .get(target)
            .is_some_and(|unit| self.spots_unit(target, unit))
    }

    pub(crate) fn spots_unit(&self, target: UnitId, unit: &Unit) -> bool {
        if unit.kind == UnitKind::Spy {
            return false;
        }
        let Some(distance) = self.visible_distance(unit.plot) else {
            return false;
        };
        distance <= 1
            || !crate::tactics::concealed(self.rules, self.game, target)
            || self.reveals_concealed()
            || (self
                .rules
                .units
                .get(unit.kind)
                .is_some_and(|d| d.class == crate::rules::UnitClass::NavalRaider)
                && unit.attacks_remaining < crate::tactics::attacks_per_turn(self.game, target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ImprovementKind;
    use crate::player_view::PlayerView;

    pub(super) fn sight_scenario(rules: &crate::rules::Ruleset, city_states: u32) -> Game {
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

    pub(super) fn add_sight_unit(
        game: &mut Game,
        owner: PlayerId,
        plot: PlotId,
        kind: UnitKind,
    ) -> UnitId {
        crate::lifecycle::insert_unit(
            game,
            Unit {
                owner,
                plot,
                kind,
                hp: 100,
                attacks_remaining: 1,
                ..Unit::default()
            },
        )
    }

    mod river_discovery;
    mod volcano_discovery;

    #[test]
    fn warm_managed_visibility_skips_idle_publication_and_tracks_great_person_sight() {
        use crate::culture::{Person, PersonDefId, PersonLocation};

        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let (previous, destination) = (PlotId(3), PlotId(12));
        let on_map = |plot| PersonLocation::OnMap {
            plot,
            movement: crate::MovementPoints::from_whole(4),
            embarked: false,
        };
        game.systems.culture.people.push(Person {
            definition: PersonDefId::LeifErikson,
            owner: actor,
            charges: 1,
            activations: 0,
            location: on_map(previous),
            charge_grants: Default::default(),
        });
        let publish = |game: &mut Game| {
            publish_incremental_with_relationship_changes(
                &rules,
                game,
                None,
                None,
                &[],
                None,
                true,
            );
        };
        let idle = |game: &Game| {
            game.bookkeeping
                .sight_sites
                .as_ref()
                .unwrap()
                .idle_publications
        };
        let visible = |game: &Game, plot| game.players.get(actor).unwrap().visible.contains(&plot);

        publish(&mut game);
        assert!(visible(&game, previous));
        assert!(!visible(&game, destination));
        let before = serde_json::to_vec(&game).unwrap();
        publish(&mut game);
        assert_eq!(idle(&game), 1);
        assert_eq!(serde_json::to_vec(&game).unwrap(), before);

        // Great Person relocation writes neither the unit store nor the board.
        game.systems.culture.people[0].location = on_map(destination);
        let mut full = game.clone();
        refresh_visibility(&rules, &mut full);
        publish(&mut game);
        assert_eq!(idle(&game), 1);
        assert!(!visible(&game, previous));
        assert!(visible(&game, destination));
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&full).unwrap()
        );
        publish(&mut game);
        assert_eq!(idle(&game), 2);
    }

    #[test]
    fn city_only_publication_registers_legacy_volcano_and_unit_sight_names_water() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        game.map_size = MapSize::Duel;
        let actor = PlayerId(0);
        game.players.get_mut(actor).unwrap().civilization =
            Some(PlayerCivilization::Major(CivilizationKind::America));
        let (volcano, lake) = (PlotId(2), PlotId(10));
        game.board.get_mut(volcano).unwrap().terrain = Terrain::Mountain;
        game.board.get_mut(lake).unwrap().terrain = Terrain::Coast;
        game.systems.environment.hazards.clear();
        game.systems
            .environment
            .hazards
            .entry(volcano)
            .or_default()
            .volcano = true;
        game.systems.environment.volcano_sites = Some(Vec::new());
        geography::initialize_water_territories(&mut game);
        crate::lifecycle::insert_city(
            &mut game,
            City {
                owner: actor,
                founder: actor,
                plot: PlotId(1),
                ..City::default()
            },
        );

        let mut expected = game.rng.gameplay.clone();
        publish_incremental_with_relationship_changes(
            &rules,
            &mut game,
            None,
            None,
            &[],
            None,
            true,
        );
        game.systems.environment.volcano_sites = None;
        let mut full = game.clone();
        refresh_visibility(&rules, &mut full);
        publish_incremental_with_relationship_changes(
            &rules,
            &mut game,
            None,
            None,
            &[],
            None,
            true,
        );
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&full).unwrap()
        );
        assert!(game.players.get(actor).unwrap().visible.contains(&volcano));
        let site = game.systems.environment.volcano_sites.as_ref().unwrap()[0];
        assert_eq!(site.plot, volcano);
        assert!(site.discoverer.is_none());
        assert!(geography::pending_water_at(&game, lake));
        assert_eq!(game.rng.gameplay, expected);

        add_sight_unit(&mut game, actor, PlotId(8), UnitKind::Warrior);
        let mut full = game.clone();
        refresh_visibility(&rules, &mut full);
        publish_incremental_with_relationship_changes(
            &rules,
            &mut game,
            None,
            None,
            &[],
            None,
            true,
        );
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&full).unwrap()
        );
        let state = &game.systems.geography.water_territories;
        let name = state.territories[&state.plots[&lake]].name.unwrap();
        assert_eq!(name.discoverer, actor);
        let names = [24, 30, 42, 79, 89, 101, 126, 139, 140, 142, 160, 162, 193];
        let ordinal = names[expected.below(names.len() as u32).unwrap() as usize];
        assert_eq!(name.name_ordinal.ordinal(), ordinal);
        assert_eq!(game.rng.gameplay, expected);
    }

    #[test]
    fn aircraft_reconciliation_and_disclosed_patrol_sight_accept_named_and_bound_units() {
        use crate::{
            air::{self, Base},
            model::Improvement,
            rules::{Ruleset, UnitDef},
        };

        let mut rules = Ruleset::stock();
        let mut stale = sight_scenario(&rules, 0);
        let (actor, rival) = (stale.active_player, PlayerId(1));
        let (airstrip, patrol) = (PlotId(1), PlotId(6));
        stale.board.get_mut(airstrip).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Airstrip,
            pillaged: false,
        });
        let fighter = add_sight_unit(&mut stale, actor, airstrip, UnitKind::Biplane);
        let target = add_sight_unit(&mut stale, rival, PlotId(9), UnitKind::Warrior);
        let hidden = add_sight_unit(&mut stale, rival, PlotId(13), UnitKind::Warrior);
        let mut named: Game = serde_json::from_slice(&serde_json::to_vec(&stale).unwrap()).unwrap();
        let mut rebound = stale.clone();
        rules.units.insert(UnitKind::Archer, UnitDef::default());

        let mut snapshots = Vec::new();
        for game in [&mut named, &mut stale, &mut rebound] {
            assert!(air::reconcile(&rules, game).is_empty());
            let aircraft = game.systems.air.aircraft.get_mut(&fighter).unwrap();
            assert_eq!(aircraft.base, Base::Airstrip(airstrip));
            aircraft.patrol = Some(patrol);
            refresh_visibility(&rules, game);
            let view = PlayerView::new(&rules, game).unwrap();
            let units = &view.entity_knowledge().unwrap().units;
            assert!(units.current(target).is_some());
            assert!(units.current(hidden).is_none());
            snapshots.push(serde_json::to_vec(game).unwrap());
        }
        assert_eq!(snapshots[0], snapshots[1]);
        assert_eq!(snapshots[0], snapshots[2]);
    }

    #[test]
    fn carrier_and_aircraft_changes_visit_only_affected_sources() {
        use crate::air::{self, Aircraft, Base, Command};

        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        game.board = crate::hex::Board::new(24, 1, false, Plot::default());
        let (actor, rival) = (game.active_player, PlayerId(1));
        let (left, right, reserve, patrol) = (PlotId(5), PlotId(12), PlotId(21), PlotId(7));
        let hill = PlotId(22);
        game.board.get_mut(hill).unwrap().hills = true;
        for plot in [left, right, reserve] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        let [first, second, third] = [left, right, reserve]
            .map(|plot| add_sight_unit(&mut game, actor, plot, UnitKind::AircraftCarrier));
        let jet = add_sight_unit(&mut game, actor, left, UnitKind::JetFighter);
        let other = add_sight_unit(&mut game, actor, left, UnitKind::Biplane);
        let reserve_plane = add_sight_unit(&mut game, actor, reserve, UnitKind::Biplane);
        for (id, parent) in [(jet, first), (other, first), (reserve_plane, third)] {
            air::pair_aircraft(
                &mut game,
                id,
                Aircraft {
                    base: Base::Carrier(parent),
                    patrol: None,
                },
            );
        }
        let check = |game: &mut Game, visited| {
            air::validate_state(&rules, game).unwrap();
            let mut oracle = game.clone();
            refresh_visibility(&rules, &mut oracle);
            publish_incremental(&rules, game, None, None, &[], None);
            assert_eq!(
                game.bookkeeping
                    .sight_sites
                    .as_ref()
                    .unwrap()
                    .unit_sample_work,
                visited
            );
            assert_eq!(
                serde_json::to_value(&*game).unwrap(),
                serde_json::to_value(oracle).unwrap()
            );
        };
        let fly = |game: &mut Game, command| {
            game.units.get_mut(jet).unwrap().movement = crate::MovementPoints::ONE;
            let plan = air::prepare_flight(&rules, game, actor, &command).unwrap();
            air::apply_flight(&rules, game, plan);
        };
        let left_edge_visible = |game: &Game| {
            game.players
                .get(actor)
                .unwrap()
                .visible
                .contains(&PlotId(0))
        };
        check(&mut game, 6);
        assert!(left_edge_visible(&game));
        check(&mut game, 0);
        fly(
            &mut game,
            Command::Patrol {
                unit: jet,
                plot: patrol,
            },
        );
        assert_eq!(game.systems.air.aircraft[&jet].patrol, Some(patrol));
        check(&mut game, 2);
        assert!(!left_edge_visible(&game));
        fly(
            &mut game,
            Command::Rebase {
                unit: jet,
                base: Base::Carrier(second),
            },
        );
        assert_eq!(game.units.get(jet).unwrap().plot, right);
        check(&mut game, 2);
        fly(
            &mut game,
            Command::Rebase {
                unit: jet,
                base: Base::Carrier(first),
            },
        );
        check(&mut game, 3);
        assert!(left_edge_visible(&game));

        game.units.get_mut(jet).unwrap().hp = 0;
        check(&mut game, 2);
        assert!(!left_edge_visible(&game));
        game.units.get_mut(jet).unwrap().hp = 100;
        check(&mut game, 2);
        assert!(left_edge_visible(&game));
        assert!(game.board.set_cliff(reserve, hill, true));
        check(&mut game, 0);
        assert_eq!(
            game.players
                .get(actor)
                .unwrap()
                .known_cliff_edges
                .get(&(reserve, hill)),
            Some(&true)
        );
        for id in [first, jet, other] {
            crate::lifecycle::transfer_unit(
                &rules,
                &mut game,
                id,
                rival,
                crate::lifecycle::UnitTransfer::Preserve,
            )
            .unwrap();
        }
        check(&mut game, 3);
        crate::lifecycle::remove_unit(&rules, &mut game, jet);
        check(&mut game, 2);
        crate::lifecycle::remove_unit(&rules, &mut game, first);
        check(&mut game, 2);
    }

    #[test]
    fn player_view_borrows_owned_units_and_publishes_sight_after_movement() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (actor, rival) = (PlayerId(0), PlayerId(1));
        let (start, destination, coast, frontier, hidden) =
            (PlotId(1), PlotId(2), PlotId(3), PlotId(4), PlotId(12));
        game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
        game.board.get_mut(frontier).unwrap().hills = true;
        game.board.get_mut(frontier).unwrap().resource = Some(ResourceKind::Iron);
        assert!(game.board.set_cliff(coast, frontier, true));
        let own_unit = add_sight_unit(&mut game, actor, start, UnitKind::Warrior);
        game.units
            .get_mut(own_unit)
            .unwrap()
            .reset_movement(crate::MovementPoints::from_whole(2));
        let public_unit = add_sight_unit(&mut game, rival, PlotId(0), UnitKind::Warrior);
        let hidden_unit = add_sight_unit(&mut game, rival, hidden, UnitKind::Warrior);
        refresh_visibility(&rules, &mut game);
        let view = PlayerView::new(&rules, &game).unwrap();
        let seen = view.entity_knowledge().unwrap();
        assert!(seen.units.current(public_unit).is_some());
        assert!(seen.units.current(hidden_unit).is_none());
        assert!(std::ptr::eq(
            view.owned_unit(own_unit).unwrap(),
            game.units.get(own_unit).unwrap(),
        ));
        assert!(view.owned_unit(public_unit).is_none());
        assert!(!view.is_visible(frontier));
        assert!(view.move_unit_destinations(own_unit).contains(&destination));
        assert_eq!(
            view.plan_move_to(own_unit, destination),
            Some(vec![destination])
        );
        let before = game.clone();
        let mut simulator = crate::engine::Simulator {
            rules: rules.into(),
            game,
        };
        refresh_visibility_for_owners(
            &simulator.rules,
            &mut simulator.game,
            None,
            &BTreeSet::new(),
            &[],
        );
        simulator
            .execute(
                actor,
                crate::engine::Command::MoveUnit {
                    unit: own_unit,
                    to: destination,
                },
            )
            .unwrap();
        let after = simulator.player_view().unwrap();
        assert_eq!(before.units.get(own_unit).unwrap().plot, start);
        assert_eq!(after.owned_unit(own_unit).unwrap().plot, destination);
        assert!(after.is_visible(frontier));
        assert_eq!(after.known_plot(frontier).unwrap().resource, None);
        assert_eq!(
            simulator
                .game
                .players
                .get(actor)
                .unwrap()
                .known_cliff_edges
                .get(&(coast, frontier)),
            Some(&true)
        );
        assert!(
            after
                .entity_knowledge()
                .unwrap()
                .units
                .current(hidden_unit)
                .is_none()
        );
    }

    #[test]
    fn dense_plot_publication_updates_current_sight_and_repairs_missing_memory() {
        let mut board = crate::hex::Board::new(14, 1, false, Plot::default());
        let (deposit, changed, fogged, missing) = (PlotId(2), PlotId(3), PlotId(5), PlotId(6));
        let mut observed = SightMembership::with_plot_count(board.plots.len());
        observed.extend((1..=11).map(PlotId).filter(|&plot| plot != fogged));
        let mut known: KnownPlots = (0..14)
            .map(PlotId)
            .filter(|&plot| plot != missing)
            .map(|plot| (plot, board.get(plot).unwrap().clone()))
            .collect();
        board.get_mut(deposit).unwrap().resource = Some(ResourceKind::Iron);
        board.get_mut(changed).unwrap().hills = true;
        board.get_mut(fogged).unwrap().hills = true;
        board.get_mut(missing).unwrap().hills = true;

        let observed = intelligence::ObservedPlots::Sight(&observed);
        publish_observed_plots(&board, observed, &mut known, |_| true);
        assert!(known[&deposit].resource.is_none());
        assert!(known[&changed].hills);
        assert!(known[&missing].hills);
        assert!(!known[&fogged].hills);

        publish_observed_plots(&board, observed, &mut known, |_| false);
        assert_eq!(known[&deposit].resource, Some(ResourceKind::Iron));
        let retained = known.clone();
        publish_observed_plots(&board, observed, &mut known, |_| false);
        assert!(std::ptr::eq(&*known, &*retained));
    }

    #[test]
    fn game_snapshot_keeps_named_visibility_fields() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let (first, second, third) = (PlotId(0), PlotId(1), PlotId(2));
        let unit = add_sight_unit(&mut game, actor, first, UnitKind::Warrior);
        let remembered = BTreeMap::from([
            (first, Plot::default()),
            (second, Plot::default()),
            (third, Plot::default()),
        ]);
        let visible = BTreeSet::from([first, second]);
        let cliff_wire = serde_json::json!([[0, 1, true], [1, 2, false]]);
        let player = game.players.get_mut(actor).unwrap();
        player.known_plots = remembered.clone().into();
        player.visible = visible.iter().copied().collect();
        player.known_cliff_edges =
            BTreeMap::from([((second, third), false), ((first, second), true)]).into();
        let remembered_wire = serde_json::to_value(remembered).unwrap();
        let visible_wire = serde_json::to_value(visible).unwrap();
        let unit_wire = serde_json::to_value(game.units.get(unit).unwrap()).unwrap();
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
        refresh_visibility_with_passage(rules, &mut full, passage, &[]);
        refresh_visibility_for_owners(rules, game, passage, &owners, &[]);
        assert_eq!(
            serde_json::to_value(game).unwrap(),
            serde_json::to_value(full).unwrap()
        );
    }

    #[test]
    fn managed_movement_skips_unchanged_relationships() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 1);
        let (actor, city_state) = (PlayerId(0), PlayerId(3));
        let unit = add_sight_unit(&mut game, actor, PlotId(3), UnitKind::Warrior);
        let center = PlotId(14);
        let city = game.cities.insert(City {
            owner: city_state,
            plot: center,
            territory: [center].into(),
            ..Default::default()
        });
        game.players.get_mut(city_state).unwrap().cities.push(city);
        game.board.get_mut(center).unwrap().city = Some(city);
        let players: BTreeSet<_> = game.players.ids().collect();
        for (_, player) in game.players.iter_mut() {
            player.met.extend(&players);
        }

        let check = |game: &mut Game, managed, visible, reconciliations| {
            let mut oracle = game.clone();
            refresh_visibility(&rules, &mut oracle);
            publish_incremental_with_relationship_changes(
                &rules,
                game,
                None,
                None,
                &[],
                None,
                managed,
            );
            let sites = game.bookkeeping.sight_sites.as_ref().unwrap();
            let sharing = sites.sharing.as_ref().unwrap();
            assert_eq!(sharing.suzerainty_reconciliations, reconciliations);
            assert_eq!(sharing.alliance_reconciliations, reconciliations);
            assert_eq!(sharing.detector_reconciliations, reconciliations);
            assert_eq!(
                game.players.get(actor).unwrap().visible.contains(&center),
                visible
            );
            assert_eq!(
                serde_json::to_vec(game).unwrap(),
                serde_json::to_vec(&oracle).unwrap()
            );
        };

        check(&mut game, true, false, 1);
        crate::diplomacy::grant_envoys(&rules, &mut game, actor, city_state, 3);
        check(&mut game, true, true, 1);
        game.units.relocate(unit, PlotId(4)).unwrap();
        check(&mut game, true, true, 1);
        crate::diplomacy::enact_emergency_war(&mut game, actor, city_state);
        check(&mut game, true, false, 1);
        crate::diplomacy::grant_envoys(&rules, &mut game, actor, city_state, 3);
        check(&mut game, true, false, 1);
        crate::diplomacy::peace_after_liberation(&mut game, actor, city_state);
        check(&mut game, true, true, 1);
        game.players
            .get_mut(actor)
            .unwrap()
            .envoys
            .remove(&city_state);
        check(&mut game, false, false, 2);
    }

    #[test]
    fn tracked_sources_match_reconstruction_after_local_and_shared_sight_changes() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 1);
        game.board = crate::hex::Board::new(24, 4, false, Plot::default());
        let (actor, ally, city_state) = (PlayerId(0), PlayerId(1), PlayerId(3));
        let unit = add_sight_unit(&mut game, actor, PlotId(26), UnitKind::Warrior);
        add_sight_unit(&mut game, ally, PlotId(40), UnitKind::Warrior);
        let center = PlotId(36);
        let city = game.cities.insert(City {
            owner: city_state,
            plot: center,
            territory: [center, PlotId(61)].into(),
            ..Default::default()
        });
        game.players.get_mut(city_state).unwrap().cities.push(city);
        game.board.get_mut(center).unwrap().city = Some(city);
        let players: BTreeSet<_> = game.players.ids().collect();
        for (_, player) in game.players.iter_mut() {
            player.met.extend(&players);
        }

        let check = |game: &mut Game| {
            let mut oracle = game.clone();
            refresh_visibility(&rules, &mut oracle);
            publish_incremental(&rules, game, None, None, &[], None);
            assert_eq!(
                serde_json::to_value(game).unwrap(),
                serde_json::to_value(oracle).unwrap()
            );
        };
        check(&mut game);
        game.units.relocate(unit, PlotId(30)).unwrap();
        game.units.relocate(unit, PlotId(31)).unwrap();
        game.board.get_mut(PlotId(32)).unwrap().feature = Some(Feature::Woods);
        game.cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(PlotId(70));
        check(&mut game);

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
        game.players
            .get_mut(actor)
            .unwrap()
            .envoys
            .insert(city_state, 3);
        check(&mut game);
        assert!(game.players.get(actor).unwrap().visible.contains(&center));
        assert!(
            game.players
                .get(actor)
                .unwrap()
                .visible
                .contains(&PlotId(40))
        );
        assert!(
            game.players
                .get(city_state)
                .unwrap()
                .visible
                .contains(&PlotId(70))
        );

        game.units.relocate(unit, PlotId(24)).unwrap();
        check(&mut game);
        assert!(
            game.players
                .get(ally)
                .unwrap()
                .visible
                .contains(&PlotId(24))
        );

        game.diplomacy.relation_mut(actor, city_state).at_war = true;
        check(&mut game);
        assert!(!game.players.get(actor).unwrap().visible.contains(&center));
        game.diplomacy.relation_mut(actor, city_state).at_war = false;
        check(&mut game);
        assert!(game.players.get(actor).unwrap().visible.contains(&center));

        game.players
            .get_mut(ally)
            .unwrap()
            .envoys
            .insert(city_state, 4);
        game.systems.diplomacy.alliances.clear();
        game.units.remove(unit);
        game.players
            .get_mut(actor)
            .unwrap()
            .units
            .retain(|&id| id != unit);
        check(&mut game);
        assert!(game.players.get(actor).unwrap().visible.is_empty());
        assert!(game.players.get(ally).unwrap().visible.contains(&center));

        let mut amani = Governor::new(crate::diplomacy::GovernorKind::Amani);
        amani.city = Some(city);
        amani.established_turn = game.turn + 1;
        game.players.get_mut(actor).unwrap().governors.push(amani);
        check(&mut game);
        assert!(!game.players.get(actor).unwrap().visible.contains(&center));

        game.turn += 1;
        check(&mut game);
        assert!(game.players.get(actor).unwrap().visible.contains(&center));
        assert!(!game.players.get(ally).unwrap().visible.contains(&center));

        game.players
            .get_mut(ally)
            .unwrap()
            .envoys
            .insert(city_state, 5);
        check(&mut game);
        assert!(!game.players.get(actor).unwrap().visible.contains(&center));
        assert!(!game.players.get(ally).unwrap().visible.contains(&center));

        game.players.get_mut(actor).unwrap().governors[0]
            .promotions
            .insert_id(crate::diplomacy::Promotion::Puppeteer);
        check(&mut game);
        assert!(game.players.get(actor).unwrap().visible.contains(&center));

        game.players.get_mut(actor).unwrap().alive = false;
        check(&mut game);
        assert!(!game.players.get(actor).unwrap().visible.contains(&center));
        assert!(game.players.get(ally).unwrap().visible.contains(&center));

        game.players.get_mut(actor).unwrap().alive = true;
        game.players.get_mut(city_state).unwrap().kind = PlayerKind::Major;
        check(&mut game);
        assert!(!game.players.get(actor).unwrap().visible.contains(&center));

        game.players.get_mut(city_state).unwrap().kind = PlayerKind::CityState;
        check(&mut game);
        assert!(game.players.get(actor).unwrap().visible.contains(&center));

        let new_owner = PlayerId(2);
        game.cities.get_mut(city).unwrap().owner = new_owner;
        game.players.get_mut(city_state).unwrap().cities.clear();
        game.players.get_mut(new_owner).unwrap().cities.push(city);
        check(&mut game);
        assert!(!game.players.get(actor).unwrap().visible.contains(&center));
        assert!(
            game.players
                .get(new_owner)
                .unwrap()
                .visible
                .contains(&center)
        );

        let mut restored: Game =
            serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        check(&mut restored);
        assert_eq!(
            serde_json::to_value(restored).unwrap(),
            serde_json::to_value(game).unwrap()
        );
    }

    #[test]
    fn shared_visibility_routes_direct_coalition_and_overlapping_private_centers() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 2);
        game.board = crate::hex::Board::new(129, 1, false, Plot::default());
        let [actor, ally, other, state_a, state_b] = [0, 1, 2, 3, 4].map(PlayerId);
        add_sight_unit(&mut game, actor, PlotId(6), UnitKind::Warrior);
        let moving = add_sight_unit(&mut game, ally, PlotId(32), UnitKind::Warrior);
        add_sight_unit(&mut game, other, PlotId(80), UnitKind::Warrior);
        let city_ids = [(state_a, PlotId(62)), (state_b, PlotId(64))].map(|(owner, plot)| {
            let city = game.cities.insert(City {
                owner,
                plot,
                territory: [plot].into(),
                ..Default::default()
            });
            game.players.get_mut(owner).unwrap().cities.push(city);
            game.board.get_mut(plot).unwrap().city = Some(city);
            game.players.get_mut(actor).unwrap().envoys.insert(owner, 3);
            city
        });
        let players: BTreeSet<_> = game.players.ids().collect();
        for (_, player) in game.players.iter_mut() {
            player.met.extend(&players);
        }
        for (index, (a, b)) in [(actor, ally), (ally, other)].into_iter().enumerate() {
            game.systems.diplomacy.alliances.insert(
                index as u64,
                crate::diplomacy::Alliance {
                    a,
                    b,
                    kind: crate::diplomacy::AllianceKind::Military,
                    experience: 8000,
                    until: game.turn + 15,
                    boost_elapsed: 0,
                },
            );
        }

        let publish = |game: &mut Game, moved_units: &[UnitId]| {
            let mut oracle = game.clone();
            refresh_visibility_with_passage(&rules, &mut oracle, None, moved_units);
            publish_incremental(&rules, game, None, None, moved_units, None);
            for id in [actor, ally, other, state_a, state_b] {
                let actual = &game.players.get(id).unwrap().visible;
                assert_eq!(actual, &oracle.players.get(id).unwrap().visible);
                let observers = game
                    .bookkeeping
                    .sight_sites
                    .as_ref()
                    .unwrap()
                    .observer_history
                    .visible
                    .as_ref()
                    .unwrap();
                for plot in game.board.ids() {
                    assert_eq!(observers.contains(id, plot), actual.contains(&plot));
                }
            }
        };
        let visible = |game: &Game, observer, plot| {
            game.players
                .get(observer)
                .unwrap()
                .visible
                .contains(&PlotId(plot))
        };
        publish(&mut game, &[]);
        assert!(visible(&game, actor, 32));
        assert!(visible(&game, ally, 80));
        assert!(!visible(&game, actor, 80));
        assert!(visible(&game, actor, 63));
        assert!(!visible(&game, ally, 63));

        game.units.relocate(moving, PlotId(36)).unwrap();
        publish(&mut game, &[moving]);
        assert!(visible(&game, actor, 36));
        assert!(visible(&game, other, 36));
        assert!(!visible(&game, actor, 32));

        for (city, next, retained) in [
            (city_ids[0], PlotId(53), true),
            (city_ids[1], PlotId(69), false),
        ] {
            let state = game.cities.get_mut(city).unwrap();
            game.board.get_mut(state.plot).unwrap().city = None;
            state.plot = next;
            state.territory = [next].into();
            game.board.get_mut(next).unwrap().city = Some(city);
            publish(&mut game, &[]);
            assert_eq!(visible(&game, actor, 63), retained);
            assert!(!visible(&game, ally, 63));
        }

        let published = &mut game.players.get_mut(actor).unwrap().visible;
        *published = (**published).clone().into();
        let external = published.clone();
        publish(&mut game, &[]);
        assert!(std::ptr::eq(
            &*external,
            &*game.players.get(actor).unwrap().visible
        ));
    }

    #[test]
    fn scoped_visibility_refreshes_detection_when_shared_sight_is_unchanged() {
        use crate::congress::{Competition, EmergencyKind};
        use crate::diplomacy::{Alliance, AllianceKind};

        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (actor, ally, rival) = (PlayerId(0), PlayerId(1), PlayerId(2));
        add_sight_unit(&mut game, actor, PlotId(2), UnitKind::Warrior);
        add_sight_unit(&mut game, ally, PlotId(5), UnitKind::Warrior);
        let plot = PlotId(4);
        let raider = add_sight_unit(&mut game, rival, plot, UnitKind::Privateer);
        game.units.get_mut(raider).unwrap().attacks_remaining =
            crate::tactics::attacks_per_turn(&game, raider);
        let players: BTreeSet<_> = game.players.ids().collect();
        for (_, player) in game.players.iter_mut() {
            player.met.extend(&players);
        }
        let deadline = game.turn + 3;
        game.systems.diplomacy.alliances.insert(
            1,
            Alliance {
                a: actor,
                b: ally,
                kind: AllianceKind::Military,
                experience: 8000,
                until: deadline + 1,
                boost_elapsed: 0,
            },
        );
        publish_incremental(&rules, &mut game, None, None, &[], None);
        let visible = game.players.get(actor).unwrap().visible.clone();
        assert!(visible.contains(&plot));

        let check = |game: &mut Game, expected: &[PlayerId], detects: bool, managed| {
            let mut oracle = game.clone();
            refresh_visibility(&rules, &mut oracle);
            publish_incremental_with_relationship_changes(
                &rules,
                game,
                None,
                None,
                &[],
                None,
                managed,
            );
            assert_eq!(
                game.bookkeeping
                    .sight_sites
                    .as_ref()
                    .unwrap()
                    .observer_history
                    .processed,
                expected
            );
            assert_eq!(game.players.get(actor).unwrap().visible, visible);
            assert_eq!(
                game.systems
                    .entity_knowledge
                    .for_player(actor)
                    .unwrap()
                    .units
                    .current(raider)
                    .is_some(),
                detects
            );
            assert_eq!(unit_visible(&rules, game, actor, raider), detects);
            assert_eq!(
                serde_json::to_vec(game).unwrap(),
                serde_json::to_vec(&oracle).unwrap()
            );
        };
        check(&mut game, &[], false, false);
        game.systems.congress.competitions.push(Competition {
            kind: EmergencyKind::Military {
                victim: actor,
                aggressor: rival,
                city: CityId(0),
            },
            invited: vec![actor, ally, rival],
            prepared_electorate: true,
            responses: BTreeMap::from([(actor, true), (ally, true), (rival, false)]),
            scores: BTreeMap::new(),
            deadline,
            started: true,
            resolved: false,
            ballots: BTreeMap::new(),
            opens: 0,
            announced: true,
            last_scored_turn: 0,
            away_turns: 0,
            previous_open_borders: BTreeMap::new(),
        });
        check(&mut game, &[actor, ally], true, false);
        game.teams_share_visibility = true;
        game.players.get_mut(actor).unwrap().team = Some(1);
        game.players.get_mut(ally).unwrap().team = Some(1);
        check(&mut game, &[], true, true); // Duplicate sharing via a shared team.
        game.turn = deadline;
        advance_relationship_sight_clock(&mut game);
        check(&mut game, &[], true, true);
        assert_eq!(
            game.bookkeeping
                .sight_sites
                .as_ref()
                .unwrap()
                .sharing
                .as_ref()
                .unwrap()
                .emergency_expiration,
            None
        );
        game.players.get_mut(ally).unwrap().team = None;
        // Returning to raw publication has to reestablish untracked row identities.
        let roster: Vec<_> = game.players.ids().collect();
        check(&mut game, &roster, false, false);
        check(&mut game, &[], false, true);

        game.turn += 1;
        advance_relationship_sight_clock(&mut game);
        publish_incremental_with_relationship_changes(
            &rules,
            &mut game,
            None,
            None,
            &[],
            None,
            true,
        );
        assert!(game.players.get(actor).unwrap().visible.contains(&plot));
        assert!(
            !game
                .players
                .get(actor)
                .unwrap()
                .visible
                .contains(&PlotId(5))
        );
    }

    #[test]
    fn scout_reports_from_unchanged_sight_only_after_an_untracked_barbarian_passage() {
        use crate::npc::{Camp, CampKind, CampTribeName, CampTribeNameVariant, CampUnit, Role};

        let mut rules = crate::rules::Ruleset::stock();
        rules.river_names = Some(Vec::new());
        let mut game = sight_scenario(&rules, 0);
        let victim = PlayerId(0);
        let barbarian = game.players.insert(crate::model::Player {
            kind: PlayerKind::Barbarian,
            alive: true,
            ..Default::default()
        });
        let (home, farm, center) = (PlotId(3), PlotId(6), PlotId(7));
        game.world.camps.insert(home, Camp::default());
        game.systems.npc.camp_history.push(home);
        game.systems.npc.camp_tribe_names.insert(
            0,
            CampTribeName {
                kind: CampKind::Land,
                variant: CampTribeNameVariant::One,
            },
        );
        let scout = add_sight_unit(&mut game, barbarian, PlotId(4), UnitKind::Scout);
        let mover = add_sight_unit(&mut game, barbarian, PlotId(16), UnitKind::Warrior);
        game.systems.npc.units.insert(
            scout,
            CampUnit {
                home,
                role: Role::Guardian,
            },
        );
        let city = crate::lifecycle::insert_city(
            &mut game,
            City {
                owner: victim,
                founder: victim,
                plot: center,
                territory: BTreeSet::from([farm, center]),
                ..Default::default()
            },
        );
        let tile = game.board.get_mut(farm).unwrap();
        tile.owner = Some(victim);
        tile.improvement = Some(crate::model::Improvement {
            kind: ImprovementKind::Farm,
            pillaged: false,
        });
        publish_incremental(&rules, &mut game, None, None, &[], None);
        assert!(game.players.get(barbarian).unwrap().visible.contains(&farm));

        game.systems.npc.units.get_mut(&scout).unwrap().role = Role::Scout { report: None };
        publish_incremental(&rules, &mut game, None, None, &[], None);
        assert_eq!(
            game.systems.npc.units[&scout].role,
            Role::Scout { report: None }
        );
        game.units.relocate(mover, PlotId(14)).unwrap();
        let passage = PassageSight {
            actor: barbarian,
            participants: vec![mover],
            waypoints: vec![crate::query::movement::TransitWaypoint {
                plot: PlotId(15),
                embarked: 0,
            }],
        };
        let report_after_passage = |rules: &crate::rules::Ruleset, mut game: Game| {
            let mut full = game.clone();
            refresh_visibility_with_passage(rules, &mut full, Some(&passage), &[mover]);
            publish_incremental(rules, &mut game, Some(&passage), None, &[mover], None);
            assert_eq!(
                serde_json::to_vec(&game).unwrap(),
                serde_json::to_vec(&full).unwrap()
            );
            assert!(game.systems.geography.river_names.is_empty());
            game.systems.npc.units[&scout].role
        };
        let report = Role::Scout {
            report: Some(crate::npc::RaidTarget { city, plot: center }),
        };
        let mut remote_river = game.clone();
        assert_eq!(report_after_passage(&rules, game), report);

        rules.river_names = Some(vec![river_names::RiverNameDefinition {
            key: "Nile".into(),
            name: "Nile".into(),
            civilizations: Vec::new(),
        }]);
        let (bank, opposite) = (PlotId(9), PlotId(10));
        assert!(remote_river.board.set_river_id(bank, opposite, RiverId(1)));
        assert_eq!(
            report_after_passage(&rules, remote_river.clone()),
            Role::Scout { report: None }
        );
        remote_river.board.get_mut(opposite).unwrap().terrain = crate::model::Terrain::Coast;
        assert_eq!(report_after_passage(&rules, remote_river), report);
    }

    #[test]
    fn ownership_change_clears_only_the_recipients_stale_foreign_record() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (recipient, source, other) = (PlayerId(0), PlayerId(1), PlayerId(2));
        let recipient_unit = add_sight_unit(&mut game, recipient, PlotId(5), UnitKind::Warrior);
        let other_unit = add_sight_unit(&mut game, other, PlotId(7), UnitKind::Warrior);
        let transferred = add_sight_unit(&mut game, source, PlotId(6), UnitKind::Warrior);
        add_sight_unit(&mut game, source, PlotId(17), UnitKind::Warrior);
        publish_incremental(&rules, &mut game, None, None, &[], None);
        let last_seen = |game: &Game, actor| {
            game.systems
                .entity_knowledge
                .for_player(actor)
                .unwrap()
                .units
                .last_seen(transferred)
                .map(|unit| unit.plot)
        };
        assert_eq!(last_seen(&game, recipient), Some(PlotId(6)));
        assert_eq!(last_seen(&game, other), Some(PlotId(6)));

        game.units.relocate(recipient_unit, PlotId(1)).unwrap();
        game.units.relocate(other_unit, PlotId(10)).unwrap();
        publish_incremental(
            &rules,
            &mut game,
            None,
            None,
            &[recipient_unit, other_unit],
            None,
        );
        assert_eq!(last_seen(&game, recipient), Some(PlotId(6)));
        assert_eq!(last_seen(&game, other), Some(PlotId(6)));

        game.units.relocate(transferred, PlotId(17)).unwrap();
        crate::lifecycle::transfer_unit(
            &rules,
            &mut game,
            transferred,
            recipient,
            crate::lifecycle::UnitTransfer::Preserve,
        )
        .unwrap();
        let mut oracle = game.clone();
        refresh_visibility(&rules, &mut oracle);
        publish_incremental(&rules, &mut game, None, None, &[], None);
        assert_eq!(last_seen(&game, recipient), None);
        assert_eq!(last_seen(&game, other), Some(PlotId(6)));
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&oracle).unwrap()
        );
    }

    #[test]
    fn targeted_publication_visits_only_observers_with_work() {
        use crate::research::membership::TechnologyId;

        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (actor, rival, third) = (PlayerId(0), PlayerId(1), PlayerId(2));
        let (mine, rival_plot, third_plot) = (PlotId(1), PlotId(8), PlotId(15));
        add_sight_unit(&mut game, actor, mine, UnitKind::Warrior);
        add_sight_unit(&mut game, rival, rival_plot, UnitKind::Warrior);
        add_sight_unit(&mut game, third, third_plot, UnitKind::Warrior);
        game.board.get_mut(mine).unwrap().resource = Some(ResourceKind::Iron);
        publish_incremental(&rules, &mut game, None, None, &[], None);
        let check = |game: &mut Game, expected: &[PlayerId]| {
            let mut oracle = game.clone();
            refresh_visibility(&rules, &mut oracle);
            publish_incremental(&rules, game, None, None, &[], None);
            let sites = game.bookkeeping.sight_sites.as_ref().unwrap();
            assert_eq!(sites.observer_history.processed, expected);
            assert_eq!(
                serde_json::to_vec(game).unwrap(),
                serde_json::to_vec(&oracle).unwrap()
            );
        };

        check(&mut game, &[]);
        game.board.get_mut(rival_plot).unwrap().road = crate::RouteTier::Ancient;
        check(&mut game, &[rival]);
        let requirement = rules.resources[ResourceKind::Iron]
            .reveal_technology
            .unwrap();
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(TechnologyId::Writing);
        check(&mut game, &[]);
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(requirement);
        check(&mut game, &[actor]);
        assert_eq!(
            game.players.get(actor).unwrap().known_plots[&mine].resource,
            Some(ResourceKind::Iron)
        );
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .remove(&requirement);
        check(&mut game, &[actor]);
        // Disclosure can change with unchanged tiles, visibility, and ownership.
        game.systems
            .culture
            .people_effects
            .revealed_resources
            .entry(actor)
            .or_default()
            .insert(ResourceKind::Iron);
        check(&mut game, &[actor]);
        assert_eq!(
            game.players.get(actor).unwrap().known_plots[&mine].resource,
            Some(ResourceKind::Iron)
        );
        game.systems
            .culture
            .people_effects
            .revealed_resources
            .remove(&actor);
        check(&mut game, &[actor]);
        assert_eq!(
            game.players.get(actor).unwrap().known_plots[&mine].resource,
            None
        );
    }

    #[test]
    fn managed_publication_initializes_runtime_free_cities_without_scanning_observers() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let existing = crate::lifecycle::free_cities_recipient(&game).unwrap().0;
        game.players.remove(existing).unwrap();
        let owner = PlayerId(0);
        let distant = PlayerId(1);
        let center = PlotId(2);
        add_sight_unit(&mut game, distant, PlotId(15), UnitKind::Warrior);
        let city = crate::lifecycle::insert_city(
            &mut game,
            City {
                owner,
                founder: owner,
                plot: center,
                population: 1,
                territory: [center].into(),
                ..City::default()
            },
        );
        let district = game.insert_district(District {
            city,
            kind: DistrictKind::CityCenter,
            plot: center,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        let tile = game.board.get_mut(center).unwrap();
        tile.city = Some(city);
        tile.district = Some(district);
        tile.resource = Some(ResourceKind::Iron);

        let publish = |game: &mut Game| {
            publish_incremental_with_relationship_changes(
                &rules,
                game,
                None,
                None,
                &[],
                None,
                true,
            );
        };
        publish(&mut game);

        let check = |game: &mut Game, processed: &[PlayerId]| {
            let mut oracle = game.clone();
            refresh_visibility(&rules, &mut oracle);
            publish(game);
            let sites = game.bookkeeping.sight_sites.as_ref().unwrap();
            assert_eq!(sites.sharing.as_ref().unwrap().roster_checks, 1);
            assert_eq!(sites.observer_history.untracked_rows_checked, 0);
            assert_eq!(sites.observer_history.processed, processed);
            assert_eq!(
                serde_json::to_vec(game).unwrap(),
                serde_json::to_vec(&oracle).unwrap()
            );
        };
        check(&mut game, &[]);
        crate::lifecycle::FreeCityTransfer::prepare(&rules, &game, city)
            .unwrap()
            .apply(&rules, &mut game);
        let recipient = game.cities.get(city).unwrap().owner;
        assert!(recipient > existing);
        check(&mut game, &[owner, recipient]);
        assert!(
            game.players
                .get(recipient)
                .unwrap()
                .visible
                .contains(&center)
        );
        assert!(
            game.systems
                .entity_knowledge
                .for_player(recipient)
                .is_some()
        );
        assert_eq!(
            game.players.get(recipient).unwrap().known_plots[&center].resource,
            None
        );
        game.board.get_mut(center).unwrap().road = crate::RouteTier::Ancient;
        check(&mut game, &[recipient]);
    }

    #[test]
    fn scoped_publication_settles_transferred_city_sight_before_refreshing_memory() {
        let rules = crate::rules::Ruleset::stock();
        let old_suzerain = PlayerId(0);
        let new_suzerain = PlayerId(1);
        let activating_player = PlayerId(2);
        let center = PlotId(2);
        let reserve = PlotId(12);

        for keeps_city in [false, true] {
            let mut raw = sight_scenario(&rules, 2);
            let (old_owner, new_owner) = {
                let mut city_states = raw
                    .players
                    .iter()
                    .filter_map(|(id, p)| (p.kind == PlayerKind::CityState).then_some(id));
                (city_states.next().unwrap(), city_states.next().unwrap())
            };
            let found_city = |game: &mut Game, owner, plot| {
                let city = crate::lifecycle::insert_city(
                    game,
                    City {
                        owner,
                        founder: owner,
                        plot,
                        population: 1,
                        territory: [plot].into(),
                        ..City::default()
                    },
                );
                let district = game.insert_district(District {
                    city,
                    kind: DistrictKind::CityCenter,
                    plot,
                    ..District::default()
                });
                game.cities.get_mut(city).unwrap().districts.push(district);
                let tile = game.board.get_mut(plot).unwrap();
                tile.city = Some(city);
                tile.district = Some(district);
                city
            };
            let city = found_city(&mut raw, old_owner, center);
            if keeps_city {
                found_city(&mut raw, old_owner, reserve);
            }
            found_city(&mut raw, new_owner, PlotId(16));
            for (suzerain, city_state) in [(old_suzerain, old_owner), (new_suzerain, new_owner)] {
                let player = raw.players.get_mut(suzerain).unwrap();
                player.met.insert(city_state);
                player.envoys.insert(city_state, 3);
                raw.players
                    .get_mut(city_state)
                    .unwrap()
                    .met
                    .insert(suzerain);
            }
            refresh_visibility(&rules, &mut raw);
            for observer in [old_owner, old_suzerain] {
                let player = raw.players.get(observer).unwrap();
                assert!(player.visible.contains(&center));
                assert_eq!(player.known_plots[&center].owner, Some(old_owner));
            }
            let mut managed = raw.clone();
            publish_incremental_with_relationship_changes(
                &rules,
                &mut managed,
                None,
                None,
                &[],
                None,
                true,
            );
            let mut full = raw.clone();
            for game in [&mut raw, &mut managed, &mut full] {
                crate::lifecycle::transfer_city(&rules, game, city, new_owner).unwrap();
                assert_eq!(game.players.get(old_owner).unwrap().alive, keeps_city);
                assert_eq!(game.board.get(center).unwrap().owner, Some(new_owner));
            }

            let scope = BTreeSet::from([activating_player]);
            refresh_visibility(&rules, &mut full);
            for game in [&mut raw, &mut managed] {
                refresh_visibility_for_owners(&rules, game, None, &scope, &[]);
                for observer in [old_owner, old_suzerain] {
                    let player = game.players.get(observer).unwrap();
                    assert!(
                        !player.visible.contains(&center),
                        "{observer:?}, kept city: {keeps_city}"
                    );
                    assert_eq!(player.known_plots[&center].owner, Some(old_owner));
                }
                for observer in [new_owner, new_suzerain] {
                    let player = game.players.get(observer).unwrap();
                    assert!(player.visible.contains(&center));
                    assert_eq!(player.known_plots[&center].owner, Some(new_owner));
                }
                assert_eq!(
                    serde_json::to_vec(game).unwrap(),
                    serde_json::to_vec(&full).unwrap()
                );
            }

            publish_incremental_with_relationship_changes(
                &rules,
                &mut raw,
                None,
                None,
                &[],
                None,
                true,
            );
            assert_eq!(
                serde_json::to_vec(&raw).unwrap(),
                serde_json::to_vec(&managed).unwrap()
            );
        }
    }

    #[test]
    fn untracked_publication_repairs_raw_visibility_knowledge_and_roster_edits() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let observer = PlayerId(0);
        let other = PlayerId(1);
        let plot = PlotId(2);
        add_sight_unit(&mut game, observer, plot, UnitKind::Warrior);
        publish_incremental(&rules, &mut game, None, None, &[], None);

        let player = game.players.get_mut(observer).unwrap();
        player.visible.clear();
        player.visible.insert(PlotId(16));
        game.players.remove(other).unwrap();
        game.systems.entity_knowledge = Default::default();
        let mut oracle = game.clone();
        refresh_visibility(&rules, &mut oracle);

        publish_incremental(&rules, &mut game, None, None, &[], None);
        let sites = game.bookkeeping.sight_sites.as_ref().unwrap();
        let visible = sites.observer_history.visible.as_ref().unwrap();
        assert!(visible.contains(observer, plot));
        assert!(!visible.contains(observer, PlotId(16)));
        assert!(
            !sites
                .sharing
                .as_ref()
                .unwrap()
                .observers
                .contains_key(&other)
        );
        assert_eq!(
            sites.observer_history.untracked_rows_checked,
            game.players.len()
        );
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&oracle).unwrap()
        );
    }

    #[test]
    fn tracked_resource_unlocks_publish_only_for_the_observer_whose_mask_changes() {
        use crate::research::{ResearchKey, ResearchKind};

        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (actor, rival) = (PlayerId(0), PlayerId(1));
        let (fogged, visible) = (PlotId(1), PlotId(8));
        let unit = add_sight_unit(&mut game, actor, fogged, UnitKind::Warrior);
        add_sight_unit(&mut game, rival, visible, UnitKind::Warrior);
        let ore = ResourceKind::Iron;
        for plot in [fogged, visible] {
            game.board.get_mut(plot).unwrap().resource = Some(ore);
        }
        let requirements = ResourceRevealRequirements::new(&rules);
        let publish = |game: &mut Game| {
            publish_incremental_with_relationship_changes(
                &rules,
                game,
                None,
                None,
                &[],
                Some(&requirements),
                true,
            );
        };
        publish(&mut game);
        game.units.relocate(unit, visible).unwrap();
        publish(&mut game);
        let complete = |game: &mut Game, technology| {
            ResearchKind::Technology
                .insert_game_completion(game, actor, &ResearchKey::Technology(technology))
                .unwrap()
        };
        let check = |game: &mut Game, processed: &[PlayerId]| {
            let mut full = game.clone();
            refresh_visibility(&rules, &mut full);
            publish(game);
            let history = &game
                .bookkeeping
                .sight_sites
                .as_ref()
                .unwrap()
                .observer_history;
            assert_eq!(history.processed, processed);
            assert_eq!(
                serde_json::to_vec(game).unwrap(),
                serde_json::to_vec(&full).unwrap()
            );
        };

        assert!(complete(&mut game, TechnologyId::Writing));
        check(&mut game, &[]);
        let reveal = rules.resources[ore].reveal_technology.unwrap();
        assert!(complete(&mut game, reveal));
        check(&mut game, &[actor]);
        assert!(!complete(&mut game, reveal));
        check(&mut game, &[]);

        let player = game.players.get(actor).unwrap();
        assert_eq!(player.known_plots[&visible].resource, Some(ore));
        assert_eq!(player.known_plots[&fogged].resource, None);
        assert_eq!(
            game.players.get(rival).unwrap().known_plots[&visible].resource,
            None
        );
    }

    #[test]
    fn scoped_entity_publication_updates_an_observer_with_unchanged_sight() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (observer, mover) = (PlayerId(0), PlayerId(1));
        add_sight_unit(&mut game, observer, PlotId(3), UnitKind::Warrior);
        let unit = add_sight_unit(&mut game, mover, PlotId(6), UnitKind::Warrior);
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
                &[unit],
                &mut sites,
                None,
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
    fn managed_scoped_plot_changes_refresh_visible_memory_and_keep_fogged_memory() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (actor, rival) = (PlayerId(0), PlayerId(1));
        let (changed, fogged) = (PlotId(3), PlotId(5));
        add_sight_unit(&mut game, actor, changed, UnitKind::Warrior);
        let observer = add_sight_unit(&mut game, rival, fogged, UnitKind::Warrior);
        let (resource, technology) = rules
            .resources
            .iter()
            .find_map(|(key, def)| Some((key, def.reveal_technology.as_ref()?)))
            .unwrap();
        game.board.get_mut(changed).unwrap().resource = Some(resource);
        let mut sites = intelligence::Sites::for_decision_session();
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);
        game.units.get_mut(observer).unwrap().plot = PlotId(1);
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);

        let remembered = game.players.get(rival).unwrap().known_plots.clone();
        assert!(!game.players.get(rival).unwrap().visible.contains(&fogged));
        for plot in [changed, fogged] {
            game.board.get_mut(plot).unwrap().road = crate::RouteTier::Ancient;
        }
        let mut full = game.clone();
        refresh_visibility(&rules, &mut full);
        assert!(refresh_visibility_for_changes(
            &rules,
            &mut game,
            None,
            &BTreeSet::new(),
            &BTreeSet::from([changed, fogged]),
            &[],
            &mut sites,
            None,
        ));
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&full).unwrap()
        );
        let known = &game.players.get(rival).unwrap().known_plots;
        assert_ne!(known[&changed].road, remembered[&changed].road);
        assert_eq!(known[&fogged], remembered[&fogged]);
        assert!(known[&changed].resource.is_none());

        game.players
            .get_mut(rival)
            .unwrap()
            .technologies
            .insert(technology.clone());
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);
        let known = &game.players.get(rival).unwrap().known_plots;
        assert_eq!(known[&changed].resource, Some(resource));
    }

    #[test]
    fn scoped_refresh_reads_current_terrain_and_rebuilds_wonder_geometry_on_full_refresh() {
        use crate::geography::{NaturalWonder, WonderId, WonderInstance};

        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let (start, destination, middle, beyond) = (PlotId(0), PlotId(1), PlotId(2), PlotId(3));
        let unit = add_sight_unit(&mut game, actor, start, UnitKind::Warrior);
        game.systems.geography.wonders.insert(
            WonderId(2),
            WonderInstance {
                kind: NaturalWonder::MountEverest,
                tiles: BTreeSet::from([middle]),
            },
        );
        let mut sites = intelligence::Sites::for_decision_session();
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);
        let move_and_compare = |game: &mut Game, sites: &mut intelligence::Sites, from, to| {
            game.units.get_mut(unit).unwrap().plot = to;
            let mut full = game.clone();
            refresh_visibility(&rules, &mut full);
            assert!(refresh_visibility_for_changes(
                &rules,
                game,
                None,
                &BTreeSet::from([actor]),
                &BTreeSet::from([from, to, middle]),
                &[unit],
                sites,
                None,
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
        let mut full = game.clone();
        refresh_visibility(&rules, &mut full);
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&full).unwrap()
        );
        move_and_compare(&mut game, &mut sites, destination, start);
        move_and_compare(&mut game, &mut sites, start, destination);
        assert!(game.players.get(actor).unwrap().visible.contains(&beyond));

        game.board.get_mut(middle).unwrap().feature = Some(Feature::Woods);
        move_and_compare(&mut game, &mut sites, destination, start);
        move_and_compare(&mut game, &mut sites, start, destination);
        assert!(!game.players.get(actor).unwrap().visible.contains(&beyond));

        // A defensible district changes the origin height without changing terrain.
        let district = game.districts.insert(District {
            kind: DistrictKind::Encampment,
            plot: destination,
            ..District::default()
        });
        game.board.get_mut(destination).unwrap().district = Some(district);
        let mut full = game.clone();
        refresh_visibility(&rules, &mut full);
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&full).unwrap()
        );
        assert!(game.players.get(actor).unwrap().visible.contains(&beyond));
    }

    #[test]
    fn scoped_discovery_sets_a_moved_home_source_without_new_sight() {
        use crate::geography::ContinentId;

        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let (from, to) = (PlotId(1), PlotId(2));
        let continent = ContinentId(0);
        game.systems.geography.continents.insert(to, continent);
        game.systems
            .geography
            .continent_names
            .insert(continent, "Home".into());
        let unit = add_sight_unit(&mut game, actor, from, UnitKind::Spy);
        let mut sites = intelligence::Sites::default();
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);
        assert!(game.players.get(actor).unwrap().visible.is_empty());
        assert_eq!(
            game.systems.geography.knowledge[&actor].home_continent,
            None
        );

        game.units.get_mut(unit).unwrap().plot = to;
        let mut full = game.clone();
        refresh_visibility_with_passage(&rules, &mut full, None, &[unit]);
        assert!(refresh_visibility_for_changes(
            &rules,
            &mut game,
            None,
            &BTreeSet::from([actor]),
            &BTreeSet::from([from, to]),
            &[unit],
            &mut sites,
            None,
        ));
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&full).unwrap()
        );
        assert!(game.players.get(actor).unwrap().visible.is_empty());
        assert_eq!(
            game.systems.geography.knowledge[&actor].home_continent,
            Some(continent)
        );
    }

    #[test]
    fn scoped_geography_preserves_discovery_order_and_retired_memory_during_passage() {
        use crate::geography::{Discovery, NaturalWonder, WonderId, WonderInstance};

        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (actor, ally, rival) = (PlayerId(0), PlayerId(1), PlayerId(2));
        let (from, to, waypoint) = (PlotId(1), PlotId(2), PlotId(9));
        let (retired, discovered) = (WonderId(0), WonderId(1));
        let (retired_plot, discovered_plot) = (PlotId(10), PlotId(8));
        let scout = add_sight_unit(&mut game, actor, retired_plot, UnitKind::Scout);
        add_sight_unit(&mut game, ally, PlotId(0), UnitKind::Warrior);
        add_sight_unit(&mut game, rival, PlotId(17), UnitKind::Warrior);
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
        game.systems.geography.wonders.insert(
            retired,
            WonderInstance {
                kind: NaturalWonder::FountainOfYouth,
                tiles: BTreeSet::from([retired_plot]),
            },
        );
        refresh_visibility(&rules, &mut game);

        game.units.get_mut(scout).unwrap().plot = from;
        crate::geography::remove_wonder(&mut game, retired);
        game.systems.geography.wonders.insert(
            discovered,
            WonderInstance {
                kind: NaturalWonder::ChocolateHills,
                tiles: BTreeSet::from([discovered_plot]),
            },
        );
        let mut sites = intelligence::Sites::for_decision_session();
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);
        let history = game.systems.geography.discoveries.len();
        let experience = game.units.get(scout).unwrap().experience;
        for observer in [actor, ally] {
            assert_eq!(
                crate::geography::known_natural_wonder_at(&game, observer, retired_plot),
                Some((retired, NaturalWonder::FountainOfYouth))
            );
        }

        game.units.get_mut(scout).unwrap().plot = to;
        let passage = PassageSight {
            actor,
            participants: vec![scout],
            waypoints: vec![crate::query::movement::TransitWaypoint {
                plot: waypoint,
                embarked: 0,
            }],
        };
        let mut full = game.clone();
        refresh_visibility_with_passage(&rules, &mut full, Some(&passage), &[scout]);
        assert!(refresh_visibility_for_changes(
            &rules,
            &mut game,
            Some(&passage),
            &BTreeSet::from([actor]),
            &BTreeSet::from([from, to]),
            &[scout],
            &mut sites,
            None,
        ));

        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&full).unwrap()
        );
        assert_eq!(
            &game.systems.geography.discoveries[history..],
            &[
                Discovery::NaturalWonder {
                    player: actor,
                    wonder: discovered,
                    first: true
                },
                Discovery::NaturalWonder {
                    player: ally,
                    wonder: discovered,
                    first: false
                },
            ],
        );
        assert!(game.units.get(scout).unwrap().experience > experience);
        for observer in [actor, ally] {
            assert_eq!(
                crate::geography::known_natural_wonder_at(&game, observer, retired_plot),
                None
            );
            assert!(
                !game
                    .players
                    .get(observer)
                    .unwrap()
                    .visible
                    .contains(&discovered_plot)
            );
            assert!(
                game.players
                    .get(observer)
                    .unwrap()
                    .known_plots
                    .contains_key(&discovered_plot)
            );
            assert_eq!(
                crate::geography::known_natural_wonder_at(&game, observer, discovered_plot),
                Some((discovered, NaturalWonder::ChocolateHills))
            );
        }
        assert_eq!(
            crate::geography::known_natural_wonder_at(&game, rival, discovered_plot),
            None
        );
    }

    #[test]
    fn fogged_entities_survive_snapshot_and_forget_only_when_reobserved() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let mut sites = intelligence::Sites::default();
        let refresh = |game: &mut Game, sites: &mut intelligence::Sites| {
            let mut full = game.clone();
            refresh_visibility(&rules, &mut full);
            refresh_visibility_with_sites(&rules, game, None, &[], sites, None);
            assert_eq!(
                serde_json::to_vec(game).unwrap(),
                serde_json::to_vec(&full).unwrap()
            );
        };
        let (observer, rival) = (PlayerId(0), PlayerId(1));
        let plot = PlotId(4);
        let watcher = add_sight_unit(&mut game, observer, PlotId(2), UnitKind::Warrior);
        let unit = add_sight_unit(&mut game, rival, plot, UnitKind::Warrior);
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
            kind: DistrictKind::Campus,
            plot: district_plot,
            construction: crate::production::ConstructionStatus::Placed,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        game.board.get_mut(district_plot).unwrap().district = Some(district);
        refresh(&mut game, &mut sites);
        let seen = PlayerView::new(&rules, &game)
            .unwrap()
            .entity_knowledge()
            .unwrap();
        assert_eq!(seen.units.current(unit).unwrap().plot, plot);
        assert_eq!(seen.cities.current(city).unwrap().population, 3);
        assert_eq!(
            seen.districts.current(district).unwrap().construction,
            crate::production::ConstructionStatus::Placed
        );
        game.units.get_mut(watcher).unwrap().plot = PlotId(12);
        refresh(&mut game, &mut sites);
        let before_hidden_changes = PlayerView::new(&rules, &game)
            .unwrap()
            .entity_knowledge()
            .unwrap()
            .clone();
        let encoded = serde_json::to_vec(&game).unwrap();
        let mut baseline = serde_json::from_slice::<Game>(&encoded).unwrap();
        assert_eq!(
            PlayerView::new(&rules, &baseline)
                .unwrap()
                .entity_knowledge(),
            Some(&before_hidden_changes)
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
        let mut baseline_sites = intelligence::Sites::new(&baseline);
        for (world, index) in [
            (&mut game, &mut sites),
            (&mut baseline, &mut baseline_sites),
        ] {
            refresh(world, index);
            let view = PlayerView::new(&rules, world).unwrap();
            assert_eq!(view.entity_knowledge(), Some(&before_hidden_changes));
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

        for (world, index) in [
            (&mut game, &mut sites),
            (&mut baseline, &mut baseline_sites),
        ] {
            world.units.get_mut(watcher).unwrap().plot = PlotId(2);
            refresh(world, index);
        }
        let known = PlayerView::new(&rules, &game)
            .unwrap()
            .entity_knowledge()
            .unwrap();
        assert!(known.units.last_seen(unit).is_none());
        assert!(known.cities.last_seen(city).is_none());
        assert!(known.districts.last_seen(district).is_none());
        let current = PlayerView::new(&rules, &baseline)
            .unwrap()
            .entity_knowledge()
            .unwrap();
        assert_eq!(current.units.current(unit).unwrap().hp, 9);
        assert_eq!(current.cities.current(city).unwrap().population, 7);
        assert!(current.districts.current(district).unwrap().pillaged);
        assert_eq!(
            current.districts.current(district).unwrap().construction,
            crate::production::ConstructionStatus::Complete
        );
    }

    #[test]
    fn published_and_waypoint_sight_keep_unlisted_units_and_embarked_bonuses() {
        let rules = crate::rules::Ruleset::stock();
        for wrap in [false, true] {
            let mut game = sight_scenario(&rules, 0);
            game.board = crate::hex::Board::new(18, 1, wrap, Plot::default());
            let owner = PlayerId(0);
            let player = game.players.get_mut(owner).unwrap();
            player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Phoenicia));
            player.leader = Some(LeaderKind::Dido);

            let unlisted = add_sight_unit(&mut game, owner, PlotId(0), UnitKind::GreatScientist);
            refresh_visibility(&rules, &mut game);
            let visible = &game.players.get(owner).unwrap().visible;
            assert!(visible.contains(&PlotId(2)));
            assert!(!visible.contains(&PlotId(3)));
            assert_eq!(visible.contains(&PlotId(17)), wrap);
            assert!(unit_sight(&rules, &game, unlisted).is_none());

            let origin = PlotId(8);
            let settler = add_sight_unit(&mut game, owner, origin, UnitKind::Settler);
            let base = rules.units.get(UnitKind::Settler).unwrap().sight;
            assert_eq!(unit_sight(&rules, &game, settler).unwrap().range, base);
            let sight = unit_sight_at(&rules, &game, settler, PlotId(9), true).unwrap();
            assert_eq!(sight.range, base + 2);
            assert_eq!(sight.source.plot, PlotId(9));
            game.units.get_mut(settler).unwrap().embarked = true;
            assert_eq!(unit_sight(&rules, &game, settler).unwrap().range, base + 2);
            refresh_visibility(&rules, &mut game);
            let visible = &game.players.get(owner).unwrap().visible;
            assert!(visible.contains(&PlotId(origin.0 + base + 2)));
            assert!(!visible.contains(&PlotId(origin.0 + base + 3)));
            assert_eq!(
                unit_sight_at(&rules, &game, settler, origin, false)
                    .unwrap()
                    .range,
                base
            );
        }
    }

    #[test]
    fn sight_candidate_spans_match_wrapped_and_unwrapped_range() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        for wrap in [false, true] {
            game.board = crate::hex::Board::new(8, 9, wrap, Plot::default());
            for from in game.board.ids() {
                for range in [0, 1, 2, 3, u32::MAX] {
                    let sight = UnitSight::from_source(
                        &rules,
                        &game,
                        UnitId(0),
                        SightSource {
                            plot: from,
                            line: SightLine::Flying,
                        },
                        range,
                    );
                    let bounds = PlotId(9)..=PlotId(u32::MAX);
                    let expected: Vec<_> = game
                        .board
                        .ids()
                        .filter(|&plot| {
                            bounds.contains(&plot)
                                && game.board.distance(from, plot).unwrap() <= range
                        })
                        .collect();
                    let mut actual = Vec::new();
                    assert!(!sight.any_candidate_span(bounds.clone(), |first, last| {
                        actual.extend((first.0..=last.0).map(PlotId));
                        false
                    }));
                    assert_eq!(actual, expected);
                    if let Some(&target) = expected.first() {
                        let mut spans = 0;
                        assert!(sight.any_candidate_span(bounds, |first, last| {
                            spans += 1;
                            (first..=last).contains(&target)
                        }));
                        assert_eq!(spans, 1);
                    }
                }
            }
        }
    }

    #[test]
    fn sight_checks_detection_only_for_distant_concealment() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let owner = PlayerId(0);
        let rival = PlayerId(1);
        let warrior = add_sight_unit(&mut game, owner, PlotId(2), UnitKind::Warrior);
        let scout = add_sight_unit(&mut game, owner, PlotId(6), UnitKind::Scout);
        let near = add_sight_unit(&mut game, rival, PlotId(3), UnitKind::Warrior);
        let ordinary = add_sight_unit(&mut game, rival, PlotId(0), UnitKind::Warrior);
        let hidden = add_sight_unit(&mut game, rival, PlotId(4), UnitKind::Warrior);
        for id in [near, hidden] {
            game.units
                .get_mut(id)
                .unwrap()
                .promotions
                .insert_id(PromotionId::Camouflage);
        }
        let sight = unit_sight(&rules, &game, warrior).unwrap();
        assert!(sight.spots(near));
        assert!(sight.spots(ordinary));
        assert!(sight.reveals_concealed.get().is_none());
        assert!(!sight.spots(hidden));
        assert_eq!(sight.reveals_concealed.get(), Some(&false));

        game.board.get_mut(PlotId(5)).unwrap().feature = Some(Feature::Woods);
        let sight = unit_sight(&rules, &game, scout).unwrap();
        assert!(!sight.spots(hidden));
        assert!(sight.reveals_concealed.get().is_none());

        game.units
            .get_mut(scout)
            .unwrap()
            .promotions
            .insert_id(PromotionId::Sentry);
        let sight = unit_sight(&rules, &game, scout).unwrap();
        assert!(sight.spots(hidden));
        assert_eq!(sight.reveals_concealed.get(), Some(&true));
        assert!(sight.detects_at(PlotId(4)));
    }

    #[test]
    fn concealed_units_require_detection_and_foreign_spies_never_publish() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (observer, rival) = (PlayerId(0), PlayerId(1));
        add_sight_unit(&mut game, observer, PlotId(2), UnitKind::Warrior);
        let plot = PlotId(4);
        let raider = add_sight_unit(&mut game, rival, plot, UnitKind::Privateer);
        let spy = add_sight_unit(&mut game, rival, PlotId(3), UnitKind::Spy);
        let full_attacks = crate::tactics::attacks_per_turn(&game, raider);
        game.units.get_mut(raider).unwrap().attacks_remaining = full_attacks;
        refresh_visibility(&rules, &mut game);
        let view = PlayerView::new(&rules, &game).unwrap();
        let seen = view.entity_knowledge().unwrap();
        assert!(seen.units.last_seen(raider).is_none());
        assert!(seen.units.last_seen(spy).is_none());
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
            add_sight_unit(world, observer, PlotId(3), UnitKind::Warrior);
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
        let visible = add_sight_unit(&mut game, city_state, PlotId(3), UnitKind::Warrior);
        let hidden = add_sight_unit(&mut game, city_state, PlotId(10), UnitKind::Warrior);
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
        let unit = add_sight_unit(&mut game, actor, PlotId(1), UnitKind::Warrior);
        let ally_unit = add_sight_unit(&mut game, ally, PlotId(0), UnitKind::Warrior);
        let rival_unit = add_sight_unit(&mut game, rival, PlotId(15), UnitKind::Warrior);
        let concealed = add_sight_unit(&mut game, city_state, PlotId(7), UnitKind::Warrior);
        game.units
            .get_mut(concealed)
            .unwrap()
            .promotions
            .insert_id(PromotionId::Camouflage);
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
        let center = PlotId(10);
        crate::lifecycle::insert_city(
            &mut game,
            City {
                owner: city_state,
                founder: city_state,
                plot: center,
                territory: BTreeSet::from([center]),
                ..Default::default()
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
        publish_incremental(&rules, &mut game, None, None, &[], None);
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
        let mut oracle = game.clone();
        refresh_visibility_with_passage(&rules, &mut oracle, Some(&passage), &[unit]);
        publish_incremental(&rules, &mut game, Some(&passage), None, &[unit], None);
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&oracle).unwrap()
        );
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

        assert!(!game.players.get(actor).unwrap().visible.contains(&center));
        assert_eq!(crate::diplomacy::suzerain(&game, city_state), Some(actor));
        refresh_visibility(&rules, &mut oracle);
        publish_incremental(&rules, &mut game, None, None, &[], None);
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&oracle).unwrap()
        );
        assert!(game.players.get(actor).unwrap().visible.contains(&center));
        assert!(!game.players.get(ally).unwrap().visible.contains(&center));
    }

    #[test]
    fn first_contact_carries_expelled_levy_sight_to_the_next_publication() {
        use crate::{
            diplomacy::{self, Command::LevyArmy},
            research::membership::CivicId,
        };

        let rules = crate::rules::Ruleset::stock();
        let (actor, controller, city_state) = (PlayerId(0), PlayerId(1), PlayerId(3));
        let (center, border, old_sight) = (PlotId(8), PlotId(15), PlotId(17));
        for managed in [false, true] {
            let mut game = sight_scenario(&rules, 1);
            let scout = add_sight_unit(&mut game, actor, PlotId(1), UnitKind::Scout);
            add_sight_unit(&mut game, controller, PlotId(2), UnitKind::Warrior);
            let city = crate::lifecycle::insert_city(
                &mut game,
                City {
                    owner: city_state,
                    founder: city_state,
                    plot: center,
                    population: 1,
                    territory: BTreeSet::from([center, border]),
                    ..Default::default()
                },
            );
            game.board.get_mut(center).unwrap().city = Some(city);
            let levy = add_sight_unit(&mut game, city_state, border, UnitKind::Warrior);
            for (major, count) in [(actor, 2), (controller, 3)] {
                let player = game.players.get_mut(major).unwrap();
                player.envoys.insert(city_state, count);
                player.civics.insert(CivicId::EarlyEmpire);
            }
            // The controller's contact is already recorded, but the first-contact
            // award remains available for the scout to tip the Envoy count into a tie.
            for (a, b) in [(controller, city_state), (city_state, controller)] {
                game.players.get_mut(a).unwrap().met.insert(b);
            }
            let price = diplomacy::levy_price(&rules, &game, controller, city_state);
            game.players
                .get_mut(controller)
                .unwrap()
                .gold
                .set_cents(price + 1);
            diplomacy::apply_checked(&rules, &mut game, controller, LevyArmy { city_state })
                .unwrap();
            assert_eq!(game.units.get(levy).unwrap().owner, controller);
            let sees =
                |game: &Game, owner, plot| game.players.get(owner).unwrap().visible.contains(&plot);
            let known_levy = |game: &Game| {
                game.systems
                    .entity_knowledge
                    .for_player(city_state)
                    .unwrap()
                    .units
                    .last_seen(levy)
                    .is_some()
            };
            let publish = |game: &mut Game, moved_units: &[UnitId]| {
                publish_incremental_with_relationship_changes(
                    &rules,
                    game,
                    None,
                    None,
                    moved_units,
                    None,
                    managed,
                );
            };
            publish(&mut game, &[]);
            assert_eq!(diplomacy::suzerain(&game, city_state), Some(controller));
            assert!(!game.players.get(actor).unwrap().met.contains(&city_state));
            assert!(sees(&game, controller, old_sight));
            assert!(!sees(&game, city_state, old_sight));
            assert!(known_levy(&game));

            game.units.relocate(scout, PlotId(6)).unwrap();
            let mut raw = game.clone();
            refresh_visibility(&rules, &mut raw);
            publish(&mut game, &[scout]);
            assert_eq!(
                game.systems.diplomacy.first_meet_envoys.get(&city_state),
                Some(&actor)
            );
            assert_eq!(diplomacy::suzerain(&game, city_state), None);
            let returned = game.units.get(levy).unwrap();
            assert_eq!(returned.owner, city_state);
            assert_ne!(returned.plot, border);
            assert_eq!(game.board.get(returned.plot).unwrap().owner, None);
            assert!(game.systems.diplomacy.levies[0].returned);
            let carried = game
                .bookkeeping
                .sight_sites
                .as_ref()
                .unwrap()
                .post_contact
                .as_ref()
                .unwrap();
            assert!(carried.units.contains(&levy));
            assert!(sees(&game, controller, old_sight));
            assert!(!known_levy(&game));
            assert_eq!(
                serde_json::to_vec(&game).unwrap(),
                serde_json::to_vec(&raw).unwrap()
            );

            refresh_visibility(&rules, &mut raw);
            publish(&mut game, &[]);
            assert!(!sees(&game, controller, old_sight));
            assert!(
                game.bookkeeping
                    .sight_sites
                    .as_ref()
                    .unwrap()
                    .post_contact
                    .is_none()
            );
            assert_eq!(
                serde_json::to_vec(&game).unwrap(),
                serde_json::to_vec(&raw).unwrap()
            );
        }
    }

    #[test]
    fn incremental_knowledge_updates_visible_board_and_keeps_fogged_snapshots() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let unit = add_sight_unit(&mut game, actor, PlotId(1), UnitKind::Warrior);
        refresh_visibility(&rules, &mut game);
        game.units.get_mut(unit).unwrap().plot = PlotId(6);
        check_incremental_sight(&rules, &mut game, None, BTreeSet::from([actor]));
        for plot in [PlotId(1), PlotId(6)] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.improvement = Some(Improvement {
                kind: ImprovementKind::Farm,
                pillaged: false,
            });
            tile.road = crate::RouteTier::Ancient;
        }
        check_incremental_sight(&rules, &mut game, None, BTreeSet::new());
        let plots = &game.players.get(actor).unwrap().known_plots;
        assert_eq!(
            plots[&PlotId(6)].improvement.as_ref().unwrap().kind,
            ImprovementKind::Farm
        );
        assert_eq!(plots[&PlotId(6)].road, crate::RouteTier::Ancient);
        assert!(plots[&PlotId(1)].improvement.is_none());
        assert_eq!(plots[&PlotId(1)].road, crate::RouteTier::None);
    }

    #[test]
    fn compiled_resource_revelations_match_full_publication_and_preserve_fogged_memory() {
        let mut rules = crate::rules::Ruleset::stock();
        let ore = ResourceKind::Iron;
        let technology = rules.resources[ore].reveal_technology.clone().unwrap();
        rules.resources.remove(ResourceKind::Cosmetics);
        let mut game = sight_scenario(&rules, 0);
        let (actor, rival) = (PlayerId(0), PlayerId(1));
        let (mine, distant, unknown) = (PlotId(1), PlotId(6), PlotId(2));
        let unit = add_sight_unit(&mut game, actor, mine, UnitKind::Warrior);
        add_sight_unit(&mut game, rival, mine, UnitKind::Warrior);
        for plot in [mine, distant] {
            game.board.get_mut(plot).unwrap().resource = Some(ore);
        }
        game.board.get_mut(unknown).unwrap().resource = Some(ResourceKind::Cosmetics);
        game.players
            .get_mut(rival)
            .unwrap()
            .technologies
            .insert(technology);

        let requirements = ResourceRevealRequirements::new(&rules);
        let mut sites = intelligence::Sites::default();
        let full_publication = |game: &Game, moved: &[UnitId]| {
            let mut full = game.clone();
            refresh_visibility_with_passage(&rules, &mut full, None, moved);
            serde_json::to_vec(&full).unwrap()
        };
        let expected = full_publication(&game, &[]);
        refresh_visibility_with_sites(
            &rules,
            &mut game,
            None,
            &[],
            &mut sites,
            Some(&requirements),
        );
        assert_eq!(serde_json::to_vec(&game).unwrap(), expected);
        let own_plots = &game.players.get(actor).unwrap().known_plots;
        assert_eq!(own_plots[&mine].resource, None);
        assert_eq!(own_plots[&unknown].resource, Some(ResourceKind::Cosmetics));
        assert_eq!(
            game.players.get(rival).unwrap().known_plots[&mine].resource,
            Some(ore)
        );

        game.board.get_mut(mine).unwrap().road = crate::RouteTier::Ancient;
        let expected = full_publication(&game, &[]);
        assert!(refresh_visibility_for_changes(
            &rules,
            &mut game,
            None,
            &BTreeSet::new(),
            &BTreeSet::from([mine]),
            &[],
            &mut sites,
            Some(&requirements),
        ));
        assert_eq!(serde_json::to_vec(&game).unwrap(), expected);
        let known_mine = &game.players.get(actor).unwrap().known_plots[&mine];
        assert_eq!(known_mine.resource, None);
        assert_eq!(known_mine.road, crate::RouteTier::Ancient);

        game.units.get_mut(unit).unwrap().plot = distant;
        game.systems
            .culture
            .people_effects
            .revealed_resources
            .entry(actor)
            .or_default()
            .insert(ore.into());
        let expected = full_publication(&game, &[unit]);
        assert!(refresh_visibility_for_changes(
            &rules,
            &mut game,
            None,
            &BTreeSet::from([actor]),
            &BTreeSet::from([mine, distant]),
            &[unit],
            &mut sites,
            Some(&requirements),
        ));
        assert_eq!(serde_json::to_vec(&game).unwrap(), expected);
        let player = game.players.get(actor).unwrap();
        let own_plots = &player.known_plots;
        assert!(!player.visible.contains(&mine));
        assert_eq!(own_plots[&distant].resource, Some(ore));
        assert_eq!(own_plots[&mine].resource, None);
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
        let unit = add_sight_unit(&mut game, actor, unit_plot, UnitKind::Scout);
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
            .insert_id(PromotionId::Spyglass);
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
        add_sight_unit(&mut game, actor, PlotId(3), UnitKind::Warrior);
        refresh_visibility(&rules, &mut game);
        assert!(game.bookkeeping.short_sight.is_some());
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
    fn borrowed_rosters_and_movement_facts_preserve_order_and_disclosure() {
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
            kind: DistrictKind::CityCenter,
            plot: center,
            ..District::default()
        });
        let campus = game.districts.insert(District {
            city,
            kind: DistrictKind::Campus,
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
        let add_unit = |game: &mut Game, kind: UnitKind| {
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
        let shown = add_unit(&mut game, UnitKind::Warrior);
        add_unit(&mut game, UnitKind::Spy);
        game.board.clear_rivers();
        game.systems.geography.river_names.clear();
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

        let rankings = crate::player_view::PlayerView::new(&rules, &game)
            .unwrap()
            .world_rankings()
            .unwrap();
        assert_eq!(
            rankings.civilizations.keys().copied().collect::<Vec<_>>(),
            [actor],
            "visible owners without contact stay outside World Rankings"
        );

        for sparse in [false, true] {
            if sparse {
                let known = &mut game.players.get_mut(actor).unwrap().known_plots;
                known.extend((3..10).map(|id| (PlotId(id), Plot::default())));
            }
            let view = PlayerView::new(&rules, &game).unwrap();
            let facts = view.movement_facts();
            assert_eq!(
                view.owned_districts().map(|(id, _)| id).collect::<Vec<_>>(),
                [campus, center_district]
            );
            assert_eq!(
                view.owned_units().map(|(id, _)| id).collect::<Vec<_>>(),
                own_units.iter().rev().copied().collect::<Vec<_>>()
            );
            assert!(view.known_player(border_owner).is_none());
            assert!(view.known_player(hidden_rival).is_none());
            for &unit in &own_units {
                assert!(facts.capabilities(&rules, unit).is_some());
            }
            assert!(facts.river(center, remembered));
            assert!(!facts.river(remembered, frontier));
            assert!(facts.embark_facility(center));
            assert!(!facts.embark_facility(remembered));
            assert!(
                facts.units_at_with_publication(&rules, frontier, false, |unit| unit.id == shown)
            );
            assert!(
                !facts.units_at_with_publication(&rules, frontier, false, |unit| {
                    *unit.kind == UnitKind::Spy
                })
            );
            assert!(view.is_visible(center));
            assert!(!view.is_visible(remembered));
            assert_eq!(view.known_plot(center).unwrap().owner, Some(border_owner));
            assert_eq!(
                view.known_plot(remembered).unwrap().owner,
                Some(hidden_rival)
            );
        }
    }

    #[test]
    fn ordered_unit_sight_visits_native_row_major_tiles_with_wrapping_and_clipping() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let cases: [(u32, u32, bool, u32, &[u32]); 5] = [
            (
                10,
                55,
                false,
                2,
                &[
                    55, 66, 56, 46, 45, 54, 65, 75, 76, 67, 57, 47, 36, 35, 34, 44, 53, 64, 74,
                ],
            ),
            (10, 0, false, 2, &[0, 10, 1, 20, 21, 11, 2]),
            (10, 0, true, 2, &[0, 10, 1, 9, 19, 20, 21, 11, 2, 8, 18, 29]),
            (1, 5, true, 2, &[5, 6, 4, 7, 3]),
            (
                2,
                7,
                true,
                3,
                &[7, 8, 6, 4, 5, 9, 11, 10, 2, 3, 13, 12, 1, 0],
            ),
        ];
        for (width, center, wrap_x, radius, expected) in cases {
            game.board = crate::hex::Board::new(width, 8, wrap_x, Plot::default());
            let ground = GroundSight::new(&game);
            let mut sight = SightPlots::new(game.board.plots.len());
            reveal_radius(
                ground.as_ref(),
                &game.board,
                PlotId(center),
                radius,
                SightLine::Ground,
                &mut sight,
                true,
            );
            assert_eq!(
                sight.plots.iter().map(|plot| plot.0).collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[test]
    fn short_sight_keeps_range_and_blockers_on_wrapped_and_clipped_boards() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        for (width, wrap_x) in [(8, false), (8, true), (3, true)] {
            game.board = crate::hex::Board::new(width, 7, wrap_x, Plot::default());
            for (index, plot) in game.board.plots.iter_mut().enumerate() {
                plot.feature = (index % 4 == 1).then_some(Feature::Woods);
                plot.hills = index % 5 == 2;
                if index % 9 == 3 {
                    plot.terrain = Terrain::Mountain;
                }
            }
            let ground = GroundSight::rebuild(&game, None, true);
            for center in [PlotId(0), PlotId(width * 3), PlotId(width * 7 - 1)] {
                for radius in 0..=3 {
                    for line in [
                        SightLine::Ground,
                        SightLine::ThroughWoods,
                        SightLine::Flying,
                    ] {
                        let mut sight = SightPlots::new(game.board.plots.len());
                        reveal_radius(
                            ground.as_ref(),
                            &game.board,
                            center,
                            radius,
                            line,
                            &mut sight,
                            false,
                        );
                        let expected = game
                            .board
                            .ids()
                            .filter(|&plot| {
                                let distance = game.board.distance(center, plot).unwrap();
                                distance <= radius
                                    && (distance <= 1 || line.unobstructed(&game, center, plot))
                            })
                            .collect();
                        assert_eq!(sight.into_ordered(), expected);
                    }
                }
            }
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
            SightMembership::from([first, second, out_of_bounds])
        );
    }

    #[test]
    fn coincident_stock_sources_keep_independent_range_and_sentry_marks() {
        let center = PlotId(1);
        let mut sight = SightPlots::new(4);
        assert!(sight.new_stock_source(center, 2, false));
        assert!(!sight.contains(center));
        sight.record(center);
        for (range, sentry) in [(2, false), (3, false), (2, true), (3, true)] {
            assert_eq!(
                sight.new_stock_source(center, range, sentry),
                range != 2 || sentry
            );
            assert!(!sight.new_stock_source(center, range, sentry));
            assert!(sight.contains(center));
        }
        let mut independent = SightPlots::new(4);
        assert!(independent.new_stock_source(center, 2, false));
        assert_eq!(sight.plots, [center]);
    }

    #[test]
    fn matching_publication_reuses_membership_and_keeps_new_source_order() {
        let (first, second, third) = (PlotId(0), PlotId(1), PlotId(2));
        let previous = Shared::from([first, second]);
        let mut sight = SightPlots::new(3);
        for plot in [second, first] {
            sight.record(plot);
            sight.additions.push(UnitSightAddition {
                unit: UnitId(0),
                owner: PlayerId(0),
                plot,
            });
        }
        let published = sight.publish_reusing(Some(&previous));
        assert!(std::ptr::eq(&*published.plots, &*previous));
        assert_eq!(
            published
                .additions
                .iter()
                .map(|entry| entry.plot)
                .collect::<Vec<_>>(),
            [second, first]
        );

        let mut changed = SightPlots::new(3);
        changed.record(second);
        changed.record(third);
        let published = changed.publish_reusing(Some(&previous));
        assert_eq!(*published.plots, SightMembership::from([second, third]));
    }

    #[test]
    fn base_and_stationary_sight_preserve_player_slots() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 1);
        let first = PlayerId(0);
        let removed = PlayerId(1);
        let later = PlayerId(2);
        game.players.remove(removed).unwrap();
        let origin = PlotId(2);
        let distant = PlotId(14);
        let moving = add_sight_unit(&mut game, first, origin, UnitKind::Warrior);
        add_sight_unit(&mut game, later, distant, UnitKind::Warrior);
        let sites = intelligence::Sites::new(&game);
        let owners = BTreeSet::from([first, later]);
        let carriers = BTreeMap::new();
        let terrain = SightTerrain {
            ground: sites.ground_sight(),
            short_footprints: None,
        };
        let base = collect_base_sight(
            &rules,
            &game,
            &owners,
            &carriers,
            (&sites, terrain),
            &[],
            None,
        );
        let stationary = collect_base_sight(
            &rules,
            &game,
            &owners,
            &carriers,
            (&sites, terrain),
            &[moving],
            None,
        );

        assert!(base[removed.index()].is_none());
        assert!(stationary[removed.index()].is_none());
        assert!(base[first.index()].as_ref().unwrap().contains(origin));
        assert!(!stationary[first.index()].as_ref().unwrap().contains(origin));
        assert!(
            stationary[later.index()]
                .as_ref()
                .unwrap()
                .contains(distant)
        );
    }

    #[test]
    fn cliff_sight_records_every_visible_edge_on_small_boards() {
        for (width, wrap_x) in [(1, true), (2, true), (3, true), (5, true), (5, false)] {
            let board = crate::hex::Board::new(width, 4, wrap_x, Plot::default());
            let mut cliff_sight = CliffSight::new(&board);
            for hidden_remainder in 0..4 {
                let visible: SightMembership = board
                    .ids()
                    .filter(|plot| plot.0 % 4 != hidden_remainder)
                    .collect();
                let expected = visible
                    .iter()
                    .flat_map(|a| board.neighbors(a).into_iter().map(move |b| (a, b)))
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
    fn cliff_sight_records_new_edges_only_when_both_ends_are_visible() {
        let (west, ridge, east) = (PlotId(0), PlotId(1), PlotId(2));
        let mut board = crate::hex::Board::new(4, 2, false, Plot::default());
        board.get_mut(ridge).unwrap().hills = true;
        board.get_mut(east).unwrap().terrain = Terrain::Coast;
        assert!(board.set_cliff(ridge, east, true));

        let previous = SightMembership::from([west, ridge]);
        let mut known = Shared::default();
        CliffSight::new(&board).record(&board, &previous, &mut known);
        let snapshot = known.clone();
        record_new_cliff_edges(
            &board,
            &SightMembership::from([east]),
            &previous,
            &mut known,
        );
        assert_eq!(snapshot, known);

        let visible = SightMembership::from([ridge, east]);
        record_new_cliff_edges(&board, &visible, &previous, &mut known);
        assert_eq!(
            *known,
            BTreeMap::from([((west, ridge), false), ((ridge, east), true)])
        );
        assert_eq!(*snapshot, BTreeMap::from([((west, ridge), false)]));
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
            &SightMembership::from([origin, east, across_seam]),
            &mut known,
        );
        assert_eq!(known.get(&(origin, east)), Some(&false));
        assert_eq!(known.get(&(origin, below)), Some(&false));
        assert_eq!(known.get(&(origin, across_seam)), Some(&false));

        cliff_sight.record(&board, &SightMembership::from([origin, below]), &mut known);
        assert_eq!(known.get(&(origin, below)), Some(&true));
    }

    #[test]
    fn incremental_sight_updates_obstructions_from_changed_natural_wonder_footprints() {
        use crate::geography::{NaturalWonder, WonderId, WonderInstance, remove_wonder};

        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let (origin, obstruction, target) = (PlotId(1), PlotId(2), PlotId(3));
        let (lower, higher) = (WonderId(0), WonderId(1));
        add_sight_unit(&mut game, actor, origin, UnitKind::Warrior);
        let check_sight = |game: &mut Game, expected| {
            let mut oracle = game.clone();
            refresh_visibility(&rules, &mut oracle);
            publish_incremental(&rules, game, None, None, &[], None);
            assert_eq!(
                game.players.get(actor).unwrap().visible.contains(&target),
                expected,
            );
            assert_eq!(
                serde_json::to_vec(game).unwrap(),
                serde_json::to_vec(&oracle).unwrap(),
            );
        };

        check_sight(&mut game, true);
        game.systems.geography.wonders.insert(
            higher,
            WonderInstance {
                kind: NaturalWonder::Matterhorn,
                tiles: BTreeSet::from([obstruction]),
            },
        );
        check_sight(&mut game, false);
        game.systems.geography.wonders.insert(
            lower,
            WonderInstance {
                kind: NaturalWonder::FountainOfYouth,
                tiles: BTreeSet::from([obstruction]),
            },
        );
        check_sight(&mut game, true);
        remove_wonder(&mut game, lower);
        check_sight(&mut game, false);
        remove_wonder(&mut game, higher);
        check_sight(&mut game, true);
    }

    #[test]
    fn scoped_cliff_publication_refreshes_topology_and_repairs_unseeded_knowledge() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (observer, fogged) = (PlayerId(0), PlayerId(1));
        let (west, ridge, east) = (PlotId(1), PlotId(2), PlotId(3));
        for coast in [west, east] {
            game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
        }
        game.board.get_mut(ridge).unwrap().hills = true;
        assert!(game.board.set_cliff(west, ridge, true));
        add_sight_unit(&mut game, observer, ridge, UnitKind::Warrior);
        add_sight_unit(&mut game, fogged, PlotId(12), UnitKind::Warrior);
        game.players
            .get_mut(fogged)
            .unwrap()
            .known_cliff_edges
            .extend([((west, ridge), true), ((ridge, east), false)]);

        let mut sites = intelligence::Sites::default();
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);
        let check_scoped = |game: &mut Game, sites: &mut intelligence::Sites| {
            let mut full = game.clone();
            refresh_visibility(&rules, &mut full);
            assert!(refresh_visibility_for_changes(
                &rules,
                game,
                None,
                &BTreeSet::new(),
                &BTreeSet::from([ridge]),
                &[],
                sites,
                None,
            ));
            assert_eq!(
                serde_json::to_vec(game).unwrap(),
                serde_json::to_vec(&full).unwrap()
            );
        };
        check_scoped(&mut game, &mut sites);

        assert!(game.board.set_cliff(west, ridge, false));
        assert!(game.board.set_cliff(ridge, east, true));
        check_scoped(&mut game, &mut sites);
        let active = &game.players.get(observer).unwrap().known_cliff_edges;
        assert_eq!(active.get(&(west, ridge)), Some(&false));
        assert_eq!(active.get(&(ridge, east)), Some(&true));
        let memories = &game.players.get(fogged).unwrap().known_cliff_edges;
        assert_eq!(memories.get(&(west, ridge)), Some(&true));
        assert_eq!(memories.get(&(ridge, east)), Some(&false));

        let mut loaded: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        loaded
            .players
            .get_mut(observer)
            .unwrap()
            .known_cliff_edges
            .clear();
        let mut fresh_sites = intelligence::Sites::new(&loaded);
        check_scoped(&mut loaded, &mut fresh_sites);
        assert_eq!(
            serde_json::to_vec(&loaded).unwrap(),
            serde_json::to_vec(&game).unwrap()
        );
    }

    #[test]
    fn first_managed_refresh_discovers_a_previously_visible_plot_missing_from_history() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let plot = PlotId(1);
        add_sight_unit(&mut game, actor, plot, UnitKind::Warrior);
        refresh_visibility(&rules, &mut game);

        // Older snapshots may have visible plots absent from the discovery set.
        let player = game.players.get_mut(actor).unwrap();
        let visible = player.visible.clone();
        assert!(player.discovered.remove(&plot));
        let mut sites = intelligence::Sites::default();
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);

        let player = game.players.get(actor).unwrap();
        assert!(std::ptr::eq(&*visible, &*player.visible));
        assert!(player.discovered.contains(&plot));
    }

    #[test]
    fn managed_full_cliff_publication_refreshes_edges_after_geometry_changes() {
        let rules = crate::rules::Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let (west, east) = (PlotId(0), PlotId(17));
        add_sight_unit(&mut game, actor, west, UnitKind::Warrior);
        add_sight_unit(&mut game, actor, east, UnitKind::Warrior);
        let mut sites = intelligence::Sites::default();
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);
        let player = game.players.get(actor).unwrap();
        assert!(player.visible.contains(&west) && player.visible.contains(&east));
        assert_eq!(player.known_cliff_edges.get(&(west, east)), None);

        game.board.wrap_x = true;
        refresh_visibility_with_sites(&rules, &mut game, None, &[], &mut sites, None);
        let player = game.players.get(actor).unwrap();
        assert_eq!(player.known_cliff_edges.get(&(west, east)), Some(&false));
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
        cliff_sight.record(
            &board,
            &SightMembership::from([west, center, east]),
            &mut known,
        );
        assert_eq!(
            *known,
            BTreeMap::from([
                ((west, center), false),
                ((west, east), true),
                ((center, east), false)
            ])
        );

        let mut other_known = Shared::default();
        cliff_sight.record(&board, &SightMembership::from([west]), &mut other_known);
        assert!(other_known.is_empty());

        assert!(board.set_cliff(west, east, false));
        let mut cliff_sight = CliffSight::new(&board);
        cliff_sight.record(&board, &SightMembership::from([east]), &mut known);
        assert_eq!(known.get(&(west, east)), Some(&true));
        cliff_sight.record(&board, &SightMembership::from([west, east]), &mut known);
        assert_eq!(known.get(&(west, east)), Some(&false));
    }
}
