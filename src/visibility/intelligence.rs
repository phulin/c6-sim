//! Published sightings of foreign entities. Owned entities use the observer's roster.
use super::{PassageSight, detects_concealed_at, foreign_unit_detectable};
use crate::{
    ids::*,
    model::{City, DistrictKind, Game, Shared, Unit, UnitKind},
    production::ConstructionStatus,
    rules::{Ruleset, UnitClass},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicUnit {
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub plot: PlotId,
    pub hp: i32,
    pub embarked: bool,
    pub patrolling: bool,
    pub grounded_at_airfield: bool,
}

impl PublicUnit {
    pub(super) fn new(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> Self {
        let aircraft = game.systems.air.aircraft.get(&id);
        let patrolling = aircraft.is_some_and(|aircraft| aircraft.patrol.is_some());
        Self {
            owner: unit.owner,
            kind: unit.kind.clone(),
            plot: unit.plot,
            hp: unit.hp,
            embarked: unit.embarked,
            patrolling,
            grounded_at_airfield: aircraft.is_some()
                && !patrolling
                && crate::air::grounded_at_airfield(rules, game, id, unit),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicCity {
    pub owner: PlayerId,
    pub founder: PlayerId,
    pub name: String,
    pub plot: PlotId,
    pub population: u32,
    pub hp: i32,
    pub walls: i32,
    pub capital: bool,
    pub protected_capital: bool,
}

impl PublicCity {
    pub(super) fn new(rules: &Ruleset, game: &Game, id: CityId, city: &City) -> Self {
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
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicDistrict {
    pub owner: PlayerId,
    pub kind: DistrictKind,
    pub plot: PlotId,
    pub construction: ConstructionStatus,
    pub pillaged: bool,
}

/// One redacted record per sighting. The current IDs distinguish live observation
/// from historical facts that cannot be used to locate or target a live entity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sightings<I: Ord, T> {
    records: BTreeMap<I, T>,
    current: BTreeSet<I>,
    #[serde(skip)]
    records_by_plot: BTreeMap<PlotId, BTreeSet<I>>,
    #[serde(skip)]
    current_by_plot: BTreeMap<PlotId, BTreeSet<I>>,
}

impl<I: Ord, T> Default for Sightings<I, T> {
    fn default() -> Self {
        Self {
            records: BTreeMap::new(),
            current: BTreeSet::new(),
            records_by_plot: BTreeMap::new(),
            current_by_plot: BTreeMap::new(),
        }
    }
}

impl<I: Copy + Ord, T> Sightings<I, T> {
    pub fn current(&self, id: I) -> Option<&T> {
        if self.current.contains(&id) {
            self.records.get(&id)
        } else {
            None
        }
    }

    pub fn last_seen(&self, id: I) -> Option<&T> {
        self.records.get(&id)
    }

    pub fn current_entries(&self) -> impl Iterator<Item = (I, &T)> {
        self.current
            .iter()
            .filter_map(|&id| self.records.get(&id).map(|facts| (id, facts)))
    }

    pub fn last_seen_entries(&self) -> impl Iterator<Item = (I, &T)> {
        self.records.iter().map(|(&id, facts)| (id, facts))
    }

    fn current_at(&self, plot: PlotId) -> impl Iterator<Item = (I, &T)> {
        self.current_by_plot
            .get(&plot)
            .into_iter()
            .flatten()
            .filter_map(|&id| self.records.get(&id).map(|record| (id, record)))
    }

    pub(crate) fn current_in_plots(
        &self,
        start: PlotId,
        end: PlotId,
    ) -> impl Iterator<Item = (I, &T)> {
        self.current_by_plot
            .range(start..=end)
            .flat_map(|(_, ids)| ids)
            .filter_map(|&id| self.records.get(&id).map(|record| (id, record)))
    }

    fn rebuild_indexes(&mut self, position: impl Fn(&T) -> PlotId) {
        for (&id, record) in &self.records {
            let plot = position(record);
            self.records_by_plot.entry(plot).or_default().insert(id);
            if self.current.contains(&id) {
                self.current_by_plot.entry(plot).or_default().insert(id);
            }
        }
    }

    fn forget(&mut self, id: I, position: impl Fn(&T) -> PlotId) {
        if let Some(record) = self.records.remove(&id) {
            let plot = position(&record);
            remove_from_bucket(&mut self.records_by_plot, plot, id);
            self.clear_current(id, plot);
        }
    }

    fn clear_current(&mut self, id: I, plot: PlotId) {
        if self.current.remove(&id) {
            remove_from_bucket(&mut self.current_by_plot, plot, id);
        }
    }

    fn update(
        &mut self,
        observer: &Observer<'_>,
        found: Vec<(I, (T, bool))>,
        position: impl Fn(&T) -> PlotId,
        mut could_remain_undetected: impl FnMut(&T) -> bool,
    ) {
        if observer.sight_changed {
            let lost: Vec<_> = self
                .current_by_plot
                .keys()
                .filter(|plot| !observer.visible.contains(plot))
                .copied()
                .collect();
            for plot in lost {
                if let Some(ids) = self.current_by_plot.remove(&plot) {
                    for id in ids {
                        self.current.remove(&id);
                    }
                }
            }
        }
        let mut absent = Vec::new();
        observer.observed.visit(&self.records_by_plot, |plot, ids| {
            absent.extend(
                ids.iter()
                    .filter(|&id| found.binary_search_by_key(id, |&(id, _)| id).is_err())
                    .map(|&id| (plot, id)),
            );
        });
        for (plot, id) in absent {
            if self
                .records
                .get(&id)
                .is_some_and(&mut could_remain_undetected)
            {
                self.clear_current(id, plot);
            } else {
                self.forget(id, &position);
            }
        }
        for (id, (record, current)) in found {
            let plot = position(&record);
            let old_plot = self.records.insert(id, record).as_ref().map(&position);
            if let Some(old_plot) = old_plot.filter(|&old_plot| old_plot != plot) {
                remove_from_bucket(&mut self.records_by_plot, old_plot, id);
                self.clear_current(id, old_plot);
            }
            if old_plot != Some(plot) {
                self.records_by_plot.entry(plot).or_default().insert(id);
            }
            if current {
                if self.current.insert(id) {
                    self.current_by_plot.entry(plot).or_default().insert(id);
                }
            } else {
                self.clear_current(id, plot);
            }
        }
    }
}

fn remove_from_bucket<K: Copy + Ord, I: Ord>(
    buckets: &mut BTreeMap<K, BTreeSet<I>>,
    key: K,
    id: I,
) {
    if let std::collections::btree_map::Entry::Occupied(mut bucket) = buckets.entry(key) {
        bucket.get_mut().remove(&id);
        if bucket.get().is_empty() {
            bucket.remove();
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedPlayerEntityKnowledge")]
pub struct PlayerEntityKnowledge {
    pub units: Sightings<UnitId, PublicUnit>,
    pub cities: Sightings<CityId, PublicCity>,
    pub districts: Sightings<DistrictId, PublicDistrict>,
}

impl PlayerEntityKnowledge {
    /// Recreate current disclosures from the actor's existing sight, without
    /// publishing encounters or modifying remembered sightings.
    pub(crate) fn local(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<Self> {
        let player = game.players.get(actor)?;
        let mut known = Self::default();
        if player.visible.is_empty() {
            return Some(known);
        }
        let sites = Sites::new(game);
        let mut observed_marks = ObservedPlotMarks::new(game.board.plots.len());
        let carrier_ranges = crate::query::carrier_sight_ranges(rules, game);
        Observer {
            actor,
            visible: &player.visible,
            observed: observed_marks.observe(&player.visible),
            sight_changed: false,
            reconcile_roster: false,
            passage: None,
            detector_partners: &super::detector_partners(game, actor),
            detects_in_passage: false,
            carrier_ranges: &carrier_ranges,
        }
        .update(rules, game, &sites, &mut known);
        Some(known)
    }

    pub fn current_units_at(&self, plot: PlotId) -> impl Iterator<Item = (UnitId, &PublicUnit)> {
        self.units.current_at(plot)
    }

    pub fn current_cities_at(&self, plot: PlotId) -> impl Iterator<Item = (CityId, &PublicCity)> {
        self.cities.current_at(plot)
    }

    pub fn current_districts_at(
        &self,
        plot: PlotId,
    ) -> impl Iterator<Item = (DistrictId, &PublicDistrict)> {
        self.districts.current_at(plot)
    }
}

#[derive(Deserialize)]
struct SavedPlayerEntityKnowledge {
    units: Sightings<UnitId, PublicUnit>,
    cities: Sightings<CityId, PublicCity>,
    districts: Sightings<DistrictId, PublicDistrict>,
}

impl From<SavedPlayerEntityKnowledge> for PlayerEntityKnowledge {
    fn from(saved: SavedPlayerEntityKnowledge) -> Self {
        let mut known = Self {
            units: saved.units,
            cities: saved.cities,
            districts: saved.districts,
        };
        known.units.rebuild_indexes(|unit| unit.plot);
        known.cities.rebuild_indexes(|city| city.plot);
        known.districts.rebuild_indexes(|district| district.plot);
        known
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntityKnowledge(BTreeMap<PlayerId, Shared<PlayerEntityKnowledge>>);

impl EntityKnowledge {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn for_player(&self, actor: PlayerId) -> Option<&PlayerEntityKnowledge> {
        self.shared_for_player(actor).map(|known| &**known)
    }

    pub(crate) fn correct_current_embarkation(&mut self, repaired: &[(UnitId, PlotId, bool)]) {
        for known in self.0.values_mut() {
            for &(id, plot, embarked) in repaired {
                if known
                    .units
                    .current(id)
                    .is_some_and(|unit| unit.plot == plot && unit.embarked != embarked)
                {
                    known.units.records.get_mut(&id).unwrap().embarked = embarked;
                }
            }
        }
    }

    pub(super) fn shared_for_player(
        &self,
        actor: PlayerId,
    ) -> Option<&Shared<PlayerEntityKnowledge>> {
        self.0.get(&actor)
    }

    pub(super) fn for_player_mut(&mut self, actor: PlayerId) -> &mut PlayerEntityKnowledge {
        self.0.entry(actor).or_default()
    }
}

/// Runtime location index maintained across exclusive decision publication.
/// Entity facts are sampled after each observer's sight has been calculated.
#[derive(Default)]
pub(crate) struct Sites {
    units: BTreeMap<PlotId, BTreeSet<UnitId>>,
    unit_placements: BTreeMap<UnitId, UnitPlacement>,
    detector_owners: BTreeMap<PlayerId, BTreeSet<UnitId>>,
    cities: BTreeMap<PlotId, Vec<CityId>>,
    districts: BTreeMap<PlotId, Vec<DistrictId>>,
    ground_sight: Option<crate::geography::GroundSight>,
    short_footprints: Option<super::stock_sight::ShortFootprints>,
    published_cliffs: Option<PublishedCliffTopology>,
    pub(super) surveyed_continents: Option<Box<crate::geography::SurveyedContinentSight>>,
    pub(super) tracks_plot_changes: bool,
}

struct PublishedCliffTopology {
    geometry: (u32, u32, bool),
    plot_count: usize,
    edges: BTreeSet<(PlotId, PlotId)>,
}

#[derive(PartialEq, Eq)]
struct UnitPlacement {
    plot: PlotId,
    owner: PlayerId,
    spy: bool,
}

impl From<&Unit> for UnitPlacement {
    fn from(unit: &Unit) -> Self {
        Self {
            plot: unit.plot,
            owner: unit.owner,
            spy: unit.kind == "spy",
        }
    }
}

fn index_site_plots<I>(entities: impl Iterator<Item = (I, PlotId)>) -> BTreeMap<PlotId, Vec<I>> {
    let mut sites = BTreeMap::<_, Vec<_>>::new();
    for (id, plot) in entities {
        sites.entry(plot).or_default().push(id);
    }
    sites
}

fn site_plots_match<I: Copy>(
    sites: &BTreeMap<PlotId, Vec<I>>,
    count: usize,
    live_plot: impl Fn(I) -> Option<PlotId>,
) -> bool {
    let mut matching = 0;
    for (&plot, ids) in sites {
        if ids.iter().any(|&id| live_plot(id) != Some(plot)) {
            return false;
        }
        matching += ids.len();
    }
    matching == count
}

impl Sites {
    /// The decision publisher establishes current plot knowledge before accepting
    /// scoped inputs. The raw refresh helpers accept separately edited maps.
    pub(crate) fn for_decision_session() -> Self {
        Self {
            tracks_plot_changes: true,
            ..Self::default()
        }
    }

    pub(super) fn new(game: &Game) -> Self {
        Self::index_sites(game, crate::geography::GroundSight::new(game))
    }

    fn index_sites(game: &Game, ground_sight: Option<crate::geography::GroundSight>) -> Self {
        let mut result = Self {
            ground_sight,
            ..Self::default()
        };
        for (id, unit) in game.units.iter() {
            result.add_unit(id, unit);
        }
        result.cities = index_site_plots(game.cities.iter().map(|(id, city)| (id, city.plot)));
        result.districts = index_site_plots(
            game.districts
                .iter()
                .map(|(id, district)| (id, district.plot)),
        );
        result
    }

    pub(super) fn reconcile_for_publication(&mut self, game: &Game) {
        self.ground_sight =
            crate::geography::GroundSight::rebuild(game, self.ground_sight.take(), true);
        // An activation commonly changes visible facts such as unit HP without
        // changing placement. Keep the index for unchanged spatial memberships;
        // each observer still reads live facts from the authoritative stores.
        self.unit_placements.retain(|&id, previous| {
            if game
                .units
                .get(id)
                .is_some_and(|unit| *previous == UnitPlacement::from(unit))
            {
                return true;
            }
            remove_from_bucket(&mut self.units, previous.plot, id);
            if !previous.spy {
                remove_from_bucket(&mut self.detector_owners, previous.owner, id);
            }
            false
        });
        if self.unit_placements.len() != game.units.len() {
            for (id, unit) in game.units.iter() {
                if !self.unit_placements.contains_key(&id) {
                    self.add_unit(id, unit);
                }
            }
        }
        if !site_plots_match(&self.cities, game.cities.len(), |id| {
            game.cities.get(id).map(|city| city.plot)
        }) {
            self.cities = index_site_plots(game.cities.iter().map(|(id, city)| (id, city.plot)));
        }
        if !site_plots_match(&self.districts, game.districts.len(), |id| {
            game.districts.get(id).map(|district| district.plot)
        }) {
            self.districts = index_site_plots(
                game.districts
                    .iter()
                    .map(|(id, district)| (id, district.plot)),
            );
        }
    }

    pub(super) fn rebuild_after_contact(&mut self, game: &Game) {
        let tracks_plot_changes = self.tracks_plot_changes;
        *self = Self::index_sites(
            game,
            crate::geography::GroundSight::rebuild(game, self.ground_sight.take(), false),
        );
        self.tracks_plot_changes = tracks_plot_changes;
    }

    fn add_unit(&mut self, id: UnitId, unit: &Unit) {
        self.units.entry(unit.plot).or_default().insert(id);
        let placement = UnitPlacement::from(unit);
        if !placement.spy {
            self.detector_owners
                .entry(unit.owner)
                .or_default()
                .insert(id);
        }
        self.unit_placements.insert(id, placement);
    }

    /// Truth-only admission check for scoped movement publication.
    pub(crate) fn has_hostile_unit_at(&self, game: &Game, actor: PlayerId, plot: PlotId) -> bool {
        self.units
            .get(&plot)
            .into_iter()
            .flatten()
            .any(|id| crate::systems::is_at_war(game, actor, self.unit_placements[id].owner))
    }

    pub(super) fn prepare_short_footprints(
        &mut self,
        rules: &Ruleset,
        game: &Game,
        changed: Option<&BTreeSet<PlotId>>,
    ) {
        if self.tracks_plot_changes
            && super::stock_sight::applies(game, 2)
            && let Some(ground) = &self.ground_sight
        {
            super::stock_sight::ShortFootprints::reconcile(
                &mut self.short_footprints,
                rules,
                game,
                ground,
                changed,
            );
        }
    }

    pub(super) fn sight_terrain(&self) -> super::SightTerrain<'_> {
        super::SightTerrain {
            ground: self.ground_sight.as_ref(),
            short_footprints: self.short_footprints.as_ref(),
        }
    }

    /// Prior sight establishes edge facts only for the same published topology.
    pub(super) fn cliff_topology_changed(&mut self, board: &crate::hex::Board) -> bool {
        let geometry = (board.width, board.height, board.wrap_x);
        let plot_count = board.plots.len();
        if self.published_cliffs.as_ref().is_some_and(|published| {
            published.geometry == geometry
                && published.plot_count == plot_count
                && published.edges == board.cliff_edges
        }) {
            return false;
        }
        self.published_cliffs = Some(PublishedCliffTopology {
            geometry,
            plot_count,
            edges: board.cliff_edges.clone(),
        });
        true
    }

    pub(super) fn update_units(
        &mut self,
        game: &Game,
        moves: &[UnitId],
        changed_plots: &BTreeSet<PlotId>,
    ) -> bool {
        for &id in moves {
            let Some(unit) = game.units.get(id) else {
                return false;
            };
            let Some(placement) = self.unit_placements.get_mut(&id) else {
                return false;
            };
            if placement.owner != unit.owner
                || placement.spy != (unit.kind == "spy")
                || !changed_plots.contains(&placement.plot)
                || !changed_plots.contains(&unit.plot)
            {
                return false;
            }
            if placement.plot != unit.plot {
                remove_from_bucket(&mut self.units, placement.plot, id);
                self.units.entry(unit.plot).or_default().insert(id);
                placement.plot = unit.plot;
            }
        }
        true
    }

    pub(super) fn units_of<'a>(
        &'a self,
        game: &'a Game,
        owners: impl Iterator<Item = PlayerId> + 'a,
    ) -> impl Iterator<Item = (UnitId, &'a Unit)> {
        owners
            .flat_map(|owner| self.detector_owners.get(&owner).into_iter().flatten())
            .filter_map(|&id| game.units.get(id).map(|unit| (id, unit)))
    }
}

/// Scratch membership shared across observers during one publication.
pub(super) struct ObservedPlotMarks {
    marks: Vec<u8>,
    generation: u8,
}

impl ObservedPlotMarks {
    pub(super) fn new(plot_count: usize) -> Self {
        Self {
            marks: vec![0; plot_count],
            generation: 0,
        }
    }

    pub(super) fn observe<'plots, 'marks>(
        &'marks mut self,
        plots: &'plots BTreeSet<PlotId>,
    ) -> ObservedPlots<'plots, 'marks> {
        // Scoped updates can assess only a handful of plots.
        let marks = if plots.len() <= 8 {
            &[]
        } else {
            if self.generation == u8::MAX {
                self.marks.fill(0);
                self.generation = 0;
            }
            self.generation += 1;
            for plot in plots {
                if let Some(mark) = self.marks.get_mut(plot.index()) {
                    *mark = self.generation;
                }
            }
            self.marks.as_slice()
        };
        ObservedPlots {
            plots,
            membership: PlotMembership {
                marks,
                generation: self.generation,
            },
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PlotMembership<'a> {
    marks: &'a [u8],
    generation: u8,
}

impl PlotMembership<'_> {
    pub(super) fn contains(&self, plot: PlotId) -> Option<bool> {
        self.marks
            .get(plot.index())
            .map(|&mark| mark == self.generation)
    }
}

pub(super) struct ObservedPlots<'plots, 'marks> {
    plots: &'plots BTreeSet<PlotId>,
    membership: PlotMembership<'marks>,
}

impl<'marks> ObservedPlots<'_, 'marks> {
    pub(super) fn dense_membership(&self) -> Option<PlotMembership<'marks>> {
        (!self.membership.marks.is_empty()).then_some(self.membership)
    }

    fn visit<T>(&self, sites: &BTreeMap<PlotId, T>, mut visit: impl FnMut(PlotId, &T)) {
        // Both paths visit the intersection in plot order. Dense membership makes
        // scanning sites cheaper unless the assessed plot set is much smaller.
        let scan_limit = if self.membership.marks.is_empty() {
            self.plots.len()
        } else {
            self.plots.len().saturating_mul(8)
        };
        if sites.len() < scan_limit {
            let mut assess = |(&plot, facts): (&PlotId, &T)| {
                // The ordered set also holds any plot IDs outside the board.
                let observed = self
                    .membership
                    .contains(plot)
                    .unwrap_or_else(|| self.plots.contains(&plot));
                if observed {
                    visit(plot, facts);
                }
            };
            if sites.len() > 16 {
                if let Some((&first, &last)) = self.plots.first().zip(self.plots.last()) {
                    sites.range(first..=last).for_each(assess);
                }
            } else {
                sites.iter().for_each(&mut assess);
            }
        } else {
            for &plot in self.plots {
                if let Some(facts) = sites.get(&plot) {
                    visit(plot, facts);
                }
            }
        }
    }
}

pub(super) struct Observer<'a> {
    pub actor: PlayerId,
    pub visible: &'a BTreeSet<PlotId>,
    /// Known plots reviewed during this publication, including transient sight.
    pub observed: ObservedPlots<'a, 'a>,
    pub sight_changed: bool,
    pub reconcile_roster: bool,
    pub passage: Option<&'a PassageSight>,
    pub detector_partners: &'a [PlayerId],
    pub detects_in_passage: bool,
    pub carrier_ranges: &'a BTreeMap<UnitId, u32>,
}

impl Observer<'_> {
    pub(super) fn update(
        &self,
        rules: &Ruleset,
        game: &Game,
        sites: &Sites,
        known: &mut PlayerEntityKnowledge,
    ) -> Vec<PlayerId> {
        let player = game.players.get(self.actor).expect("known observer");
        let detected_at = |plot| {
            let owners = std::iter::once(self.actor).chain(self.detector_partners.iter().copied());
            detects_concealed_at(
                rules,
                game,
                plot,
                Some(self.carrier_ranges),
                sites.units_of(game, owners),
            )
        };
        let mut units = Vec::new();
        let mut cities = Vec::new();
        let mut districts = Vec::new();
        // An assessment outside a movement passage is confined to current sight.
        let currently_visible = |plot| self.passage.is_none() || self.visible.contains(&plot);
        self.observed.visit(&sites.units, |plot, ids| {
            for &id in ids {
                let Some(unit) = game
                    .units
                    .get(id)
                    .filter(|u| u.plot == plot && u.owner != self.actor && u.kind != "spy")
                else {
                    continue;
                };
                let detected = foreign_unit_detectable(rules, game, id, unit, || detected_at(plot));
                if detected || self.passage_spots(rules, game, id) {
                    let current = detected && currently_visible(plot);
                    units.push((id, (PublicUnit::new(rules, game, id, unit), current)));
                }
            }
        });
        self.observed.visit(&sites.cities, |plot, ids| {
            let current = currently_visible(plot);
            for &id in ids {
                if let Some(city) = game
                    .cities
                    .get(id)
                    .filter(|c| c.plot == plot && c.owner != self.actor)
                {
                    cities.push((id, (PublicCity::new(rules, game, id, city), current)));
                }
            }
        });
        self.observed.visit(&sites.districts, |plot, ids| {
            let current = currently_visible(plot);
            for &id in ids {
                let Some(district) = game.districts.get(id).filter(|d| d.plot == plot) else {
                    continue;
                };
                let Some(owner) = game
                    .cities
                    .get(district.city)
                    .map(|city| city.owner)
                    .filter(|&owner| owner != self.actor)
                else {
                    continue;
                };
                let facts = PublicDistrict {
                    owner,
                    kind: district.kind.clone(),
                    plot,
                    construction: district.construction,
                    pillaged: district.pillaged,
                };
                districts.push((id, (facts, current)));
            }
        });
        // Unit encounters precede city encounters, each in stable entity ID order.
        units.sort_unstable_by_key(|&(id, _)| id);
        cities.sort_unstable_by_key(|&(id, _)| id);
        districts.sort_unstable_by_key(|&(id, _)| id);
        let mut encountered = BTreeSet::new();
        let new_contacts = units
            .iter()
            .map(|(_, (unit, _))| unit.owner)
            .chain(cities.iter().map(|(_, (city, _))| city.owner))
            .filter(|target| !player.met.contains(target) && encountered.insert(*target))
            .collect();
        if self.reconcile_roster {
            for &id in &player.units {
                known.units.forget(id, |unit| unit.plot);
            }
            for &id in &player.cities {
                known.cities.forget(id, |city| city.plot);
                if let Some(city) = game.cities.get(id) {
                    for &district in &city.districts {
                        known.districts.forget(district, |district| district.plot);
                    }
                }
            }
        }
        known.units.update(
            self,
            units,
            |unit| unit.plot,
            |unit| {
                // A formerly spotted unit can conceal itself again. Whether the old
                // position was searched is determined by public kind and available detectors.
                let can_conceal = rules
                    .units
                    .get(unit.kind.as_str())
                    .is_some_and(|definition| {
                        matches!(definition.class, UnitClass::NavalRaider | UnitClass::Recon)
                    })
                    || unit.kind == "warrior_monk";
                can_conceal
                    && !detected_at(unit.plot)
                    && !self.passage_detects_at(rules, game, unit.plot)
            },
        );
        known
            .cities
            .update(self, cities, |city| city.plot, |_| false);
        known
            .districts
            .update(self, districts, |district| district.plot, |_| false);
        new_contacts
    }

    fn passage_spots(&self, rules: &Ruleset, game: &Game, target: UnitId) -> bool {
        self.detects_in_passage
            && self.passage.is_some_and(|passage| {
                passage.participants.iter().any(|&detector| {
                    passage
                        .sights(rules, game, detector)
                        .any(|sight| sight.spots(target))
                })
            })
    }

    fn passage_detects_at(&self, rules: &Ruleset, game: &Game, plot: PlotId) -> bool {
        self.detects_in_passage
            && self.passage.is_some_and(|passage| {
                passage.participants.iter().any(|&detector| {
                    passage
                        .sights(rules, game, detector)
                        .any(|sight| sight.detects_at(plot))
                })
            })
    }
}

/// Initialize snapshots predating entity knowledge using already published sight.
/// This neither recomputes sight nor runs encounter, discovery or history effects.
pub(crate) fn bootstrap(rules: &Ruleset, game: &mut Game) {
    if !game.systems.entity_knowledge.is_empty() {
        return;
    }
    let mut entities = EntityKnowledge::default();
    let sites = Sites::new(game);
    let mut observed_marks = ObservedPlotMarks::new(game.board.plots.len());
    let carrier_ranges = crate::query::carrier_sight_ranges(rules, game);
    for (actor, player) in game.players.iter() {
        Observer {
            actor,
            visible: &player.visible,
            observed: observed_marks.observe(&player.visible),
            sight_changed: false,
            reconcile_roster: false,
            passage: None,
            detector_partners: &super::detector_partners(game, actor),
            detects_in_passage: false,
            carrier_ranges: &carrier_ranges,
        }
        .update(rules, game, &sites, entities.for_player_mut(actor));
    }
    game.systems.entity_knowledge = entities;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrected_embarkation_changes_only_matching_current_sightings() {
        let mut knowledge = EntityKnowledge::default();
        let actor = PlayerId(0);
        let plot = PlotId(2);
        let current = UnitId(0);
        let historical = UnitId(1);
        let different_plot = UnitId(2);
        let public = |plot| PublicUnit {
            owner: PlayerId(1),
            kind: "builder".into(),
            plot,
            embarked: true,
            hp: 100,
            patrolling: false,
            grounded_at_airfield: false,
        };
        let units = &mut knowledge.for_player_mut(actor).units;
        units.current.extend([current, different_plot]);
        units.records.extend([
            (current, public(plot)),
            (historical, public(plot)),
            (different_plot, public(PlotId(3))),
        ]);
        knowledge.correct_current_embarkation(&[
            (current, plot, false),
            (historical, plot, false),
            (different_plot, plot, false),
        ]);
        let units = &knowledge.for_player(actor).unwrap().units;
        assert!(!units.current(current).unwrap().embarked);
        assert!(units.last_seen(historical).unwrap().embarked);
        assert!(units.current(different_plot).unwrap().embarked);
    }

    #[test]
    fn observed_site_traversal_intersects_in_plot_order_from_either_side() {
        let mut sites: BTreeMap<_, _> = [
            (PlotId(7), vec![1, 0]),
            (PlotId(2), vec![4]),
            (PlotId(4), vec![3]),
        ]
        .into_iter()
        .collect();
        let mut marks = ObservedPlotMarks::new(5);
        for plots in [
            [7, 2].as_slice(),
            [7, 1, 2, 3, 5, 8].as_slice(),
            [7, 1, 2, 3, 5, 8, 9, 10, 11].as_slice(),
        ] {
            let observed = plots.iter().copied().map(PlotId).collect();
            let mut results = Vec::new();
            marks.observe(&observed).visit(&sites, |plot, ids| {
                results.push((plot, ids.clone()));
            });
            assert_eq!(results, [(PlotId(2), vec![4]), (PlotId(7), vec![1, 0])]);
        }
        sites.extend((15..35).map(|plot| (PlotId(plot), vec![plot])));
        let observed = (7..=15).map(PlotId).collect();
        let mut marks = ObservedPlotMarks::new(14);
        let mut results = Vec::new();
        marks
            .observe(&observed)
            .visit(&sites, |plot, _| results.push(plot));
        assert_eq!(results, [PlotId(7), PlotId(15)]);
    }

    #[test]
    fn reused_observed_marks_expire_before_generation_wraps() {
        let mut marks = ObservedPlotMarks::new(16);
        let first = (0..9).map(PlotId).collect();
        let next = (1..10).map(PlotId).collect();
        let sites = [(PlotId(0), ()), (PlotId(9), ())].into();
        let mut visited = Vec::new();

        marks
            .observe(&first)
            .visit(&sites, |plot, _| visited.push(plot));
        assert_eq!(visited, [PlotId(0)]);
        for _ in 0..u8::MAX {
            visited.clear();
            marks
                .observe(&next)
                .visit(&sites, |plot, _| visited.push(plot));
            assert_eq!(visited, [PlotId(9)]);
        }
    }

    #[test]
    fn sparse_stale_sightings_keep_fogged_records_and_plot_order() {
        let mut known = Sightings::default();
        let initial_plots = [PlotId(2), PlotId(4), PlotId(8)].into();
        let carrier_ranges = BTreeMap::new();
        let mut initial_marks = ObservedPlotMarks::new(7);
        let observer = Observer {
            actor: PlayerId(0),
            visible: &initial_plots,
            observed: initial_marks.observe(&initial_plots),
            sight_changed: false,
            reconcile_roster: false,
            passage: None,
            detector_partners: &[],
            detects_in_passage: false,
            carrier_ranges: &carrier_ranges,
        };
        let record = |id, plot| (id, ((id, PlotId(plot)), true));
        let position = |&(_, plot): &(u32, PlotId)| plot;
        known.update(
            &observer,
            [
                record(1, 4),
                record(2, 2),
                record(3, 4),
                record(4, 8),
                record(5, 2),
            ]
            .into(),
            position,
            |_| false,
        );

        let observed = (1..8).chain(9..11).map(PlotId).collect();
        let mut marks = ObservedPlotMarks::new(7);
        let observer = Observer {
            visible: &observed,
            observed: marks.observe(&observed),
            sight_changed: true,
            ..observer
        };
        let mut assessed = Vec::new();
        known.update(&observer, [record(5, 6)].into(), position, |&(id, _)| {
            assessed.push(id);
            id == 1
        });

        assert_eq!(assessed, [2, 1, 3]);
        assert_eq!(known.last_seen(1), Some(&(1, PlotId(4))));
        assert!(known.current(1).is_none());
        assert!(known.last_seen(2).is_none());
        assert!(known.last_seen(3).is_none());
        assert_eq!(known.last_seen(4), Some(&(4, PlotId(8))));
        assert!(known.current(4).is_none());
        assert_eq!(known.current(5), Some(&(5, PlotId(6))));
        assert_eq!(known.current_at(PlotId(6)).count(), 1);
        assert_eq!(known.current_at(PlotId(2)).count(), 0);
        known.update(&observer, vec![record(5, 6)], position, |_| true);
        assert_eq!(known.current_at(PlotId(6)).count(), 1);
    }
}
