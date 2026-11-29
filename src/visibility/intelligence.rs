//! Published sightings of foreign entities. Owned entities use the observer's roster.
use super::{PassageSight, detects_concealed_at, foreign_unit_detectable};
use crate::{
    ids::*,
    model::{City, DistrictKind, Game, Shared, SightMembership, Unit, UnitKind, UnitPlotRoster},
    production::ConstructionStatus,
    rules::{Ruleset, UnitClass},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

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
            kind: unit.kind,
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
        track_current: bool,
    ) -> bool
    where
        T: PartialEq,
    {
        let mut changed = false;
        if observer.sight_changed {
            let fallback;
            let lost = if let Some(lost) = observer.lost {
                lost
            } else {
                fallback = self
                    .current_by_plot
                    .keys()
                    .filter(|plot| !observer.visible.contains(plot))
                    .copied()
                    .collect::<Vec<_>>();
                &fallback
            };
            for plot in lost {
                if let Some(ids) = self.current_by_plot.remove(plot) {
                    changed |= track_current;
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
            changed |= track_current && self.current.contains(&id);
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
            let old = self.records.insert(id, record);
            if track_current {
                let was_current = self.current.contains(&id);
                changed |=
                    was_current != current || current && old.as_ref() != self.records.get(&id);
            }
            let old_plot = old.as_ref().map(&position);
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
        changed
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
        let carrier_ranges = crate::query::carrier_sight_ranges(rules, game);
        Observer {
            actor,
            visible: &player.visible,
            observed: ObservedPlots::Sight(&player.visible),
            sight_changed: false,
            lost: None,
            reconcile_roster: false,
            roster_changes: None,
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
    pub(super) bases: Option<super::base_sight::Bases>,
    /// Mutations applied to this index during contact, carried to the next sight refresh.
    pub(super) post_contact: Option<Box<super::WorldChanges>>,
    pub(super) sharing: Option<super::Sharing>,
    wonder_revision: Option<crate::store::StoreRevision>,
    wonder_footprints:
        BTreeMap<crate::geography::WonderId, (crate::geography::NaturalWonder, BTreeSet<PlotId>)>,
    #[cfg(test)]
    pub(super) idle_publications: usize,
    #[cfg(test)]
    pub(crate) player_support_work: (usize, usize),
    #[cfg(test)]
    pub(super) unit_sample_work: usize,
    pub(super) observer_history: super::publication::ObserverHistory,
    unit_placements: BTreeMap<UnitId, UnitPlacement>,
    unit_samples: BTreeMap<UnitId, (PublicUnit, bool)>,
    detector_owners: BTreeMap<PlayerId, BTreeSet<UnitId>>,
    cities: BTreeMap<PlotId, Vec<CityId>>,
    city_sites: BTreeMap<CityId, (PlayerId, PlotId)>,
    city_samples: BTreeMap<CityId, PublicCity>,
    districts: BTreeMap<PlotId, Vec<DistrictId>>,
    district_sites: BTreeMap<DistrictId, PlotId>,
    district_owners: BTreeMap<DistrictId, PlayerId>,
    ground_sight: Option<crate::geography::GroundSight>,
    published_cliffs: Option<PublishedCliffTopology>,
    pub(super) surveyed_continents: Option<Box<crate::geography::SurveyedContinentSight>>,
    pub(super) tracks_plot_changes: bool,
}

impl std::fmt::Debug for Sites {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Sites").finish_non_exhaustive()
    }
}

struct PublishedCliffTopology {
    geometry: (u32, u32, bool),
    plot_count: usize,
    edges: Shared<BTreeSet<(PlotId, PlotId)>>,
}

#[derive(PartialEq, Eq)]
struct UnitPlacement {
    plot: PlotId,
    owner: PlayerId,
    kind: UnitKind,
}

impl UnitPlacement {
    fn detector_owner(&self) -> Option<PlayerId> {
        (self.kind != UnitKind::Spy).then_some(self.owner)
    }
}

impl From<&Unit> for UnitPlacement {
    fn from(unit: &Unit) -> Self {
        Self {
            plot: unit.plot,
            owner: unit.owner,
            kind: unit.kind,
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

fn update_site<I: Copy + Ord>(
    sites: &mut BTreeMap<PlotId, Vec<I>>,
    id: I,
    previous: Option<PlotId>,
    next: Option<PlotId>,
) {
    if let Some(plot) = previous
        && let std::collections::btree_map::Entry::Occupied(mut entry) = sites.entry(plot)
    {
        let ids = entry.get_mut();
        if let Ok(index) = ids.binary_search(&id) {
            ids.remove(index);
        }
        if ids.is_empty() {
            entry.remove();
        }
    }
    if let Some(plot) = next {
        let ids = sites.entry(plot).or_default();
        if let Err(index) = ids.binary_search(&id) {
            ids.insert(index, id);
        }
    }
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
        result.city_sites = game
            .cities
            .iter()
            .map(|(id, city)| (id, (city.owner, city.plot)))
            .collect();
        result.district_sites = game
            .districts
            .iter()
            .map(|(id, district)| (id, district.plot))
            .collect();
        result.cities = index_site_plots(game.cities.iter().map(|(id, city)| (id, city.plot)));
        result.districts = index_site_plots(
            game.districts
                .iter()
                .map(|(id, district)| (id, district.plot)),
        );
        result
    }

    pub(super) fn record_wonder_changes(
        &mut self,
        game: &Game,
        changes: &mut super::WorldChanges,
    ) -> bool {
        let wonders = &game.systems.geography.wonders;
        let revision = wonders.revision();
        if self.wonder_revision != Some(revision) {
            self.wonder_revision = Some(revision);
            let wonders: BTreeMap<_, _> = wonders
                .iter()
                .map(|(&id, wonder)| (id, (wonder.kind, wonder.tiles.clone())))
                .collect();
            for (id, (_, plots)) in wonders.iter().chain(&self.wonder_footprints) {
                if wonders.get(id) != self.wonder_footprints.get(id) {
                    changes.plots.extend(plots);
                    changes.wonder_plots.extend(plots);
                }
            }
            if let Some(ground) = &mut self.ground_sight {
                ground.update_wonder_obstructions(game, &changes.wonder_plots);
            }
            self.wonder_footprints = wonders;
            true
        } else {
            false
        }
    }

    pub(super) fn apply_changes(
        &mut self,
        rules: &Ruleset,
        game: &Game,
        changes: &mut super::WorldChanges,
    ) {
        let cities = std::mem::take(&mut changes.sight_support.cities);
        let naval_sight_owners = std::mem::take(&mut changes.sight_support.naval_sight_owners);
        #[cfg(test)]
        {
            self.player_support_work.0 += cities.len();
            self.player_support_work.1 += naval_sight_owners.len();
        }
        changes.cities.extend(cities);
        for owner in naval_sight_owners {
            // The previous index covers unchanged ships. New and transferred
            // ships already arrive through the unit store's mutation log.
            changes
                .units
                .extend(
                    self.units_of(game, std::iter::once(owner))
                        .filter_map(|(id, unit)| {
                            (unit.owner == owner
                                && rules
                                    .units
                                    .get(unit.kind)
                                    .is_some_and(|def| def.domain == crate::rules::Domain::Sea))
                            .then_some(id)
                        }),
                );
        }
        let mut aircraft_sources = std::mem::take(&mut changes.sight_support.aircraft);
        let aircraft = &game.systems.air.aircraft;
        if !aircraft.is_empty() {
            // Placed aircraft can also affect a carrier when their HP, ownership
            // or promotion changes without changing their operational record.
            aircraft_sources.extend(
                changes
                    .units
                    .iter()
                    .filter_map(|id| aircraft.get(id)?.onboard_carrier()),
            );
        }
        changes.units.extend(aircraft_sources);
        // The mutation log can contain several writes to the same entity.
        changes.units.sort_unstable();
        changes.units.dedup();
        #[cfg(test)]
        {
            self.unit_sample_work = changes.units.len();
        }
        let dirty = &mut changes.plots;
        for &id in &changes.units {
            let next = game.units.get(id);
            let sample = next.filter(|unit| unit.kind != UnitKind::Spy).map(|unit| {
                (
                    PublicUnit::new(rules, game, id, unit),
                    foreign_unit_detectable(rules, game, id, unit, || false),
                )
            });
            if self.unit_samples.get(&id) != sample.as_ref() {
                dirty.extend(self.unit_samples.get(&id).map(|(unit, _)| unit.plot));
                dirty.extend(sample.as_ref().map(|(unit, _)| unit.plot));
                if let Some(sample) = sample {
                    self.unit_samples.insert(id, sample);
                } else {
                    self.unit_samples.remove(&id);
                }
            }
            let next = next.map(UnitPlacement::from);
            let entry = self.unit_placements.entry(id);
            let previous = match &entry {
                Entry::Occupied(entry) => Some(entry.get()),
                Entry::Vacant(_) => None,
            };
            if previous == next.as_ref() {
                continue;
            }
            if previous.map(|unit| (unit.plot, unit.kind))
                != next.as_ref().map(|unit| (unit.plot, unit.kind))
            {
                changes.gift_units.insert(id);
            }
            if let Some(unit) = &next
                && previous.is_none_or(|previous| previous.owner != unit.owner)
            {
                changes
                    .new_owners
                    .entry(unit.owner)
                    .or_default()
                    .units
                    .push(id);
            }
            let previous_detector = previous.and_then(UnitPlacement::detector_owner);
            let next_detector = next.as_ref().and_then(UnitPlacement::detector_owner);
            if previous_detector != next_detector {
                if let Some(owner) = previous_detector {
                    remove_from_bucket(&mut self.detector_owners, owner, id);
                }
                if let Some(owner) = next_detector {
                    self.detector_owners.entry(owner).or_default().insert(id);
                }
            }
            match (entry, next) {
                (Entry::Occupied(mut entry), Some(next)) => {
                    *entry.get_mut() = next;
                }
                (Entry::Occupied(entry), None) => {
                    entry.remove();
                }
                (Entry::Vacant(entry), Some(next)) => {
                    entry.insert(next);
                }
                (Entry::Vacant(_), None) => {}
            }
        }
        for &id in &changes.districts {
            if let Some(district) = game.districts.get(id) {
                changes.cities.push(district.city);
            }
        }
        changes.cities.sort_unstable();
        changes.cities.dedup();
        for &id in &changes.cities {
            let city = game.cities.get(id);
            let next = city.map(|city| (city.owner, city.plot));
            let previous = self.city_sites.get(&id).copied();
            let sample = city.map(|city| PublicCity::new(rules, game, id, city));
            if self.city_samples.get(&id) != sample.as_ref() {
                dirty.extend(previous.map(|(_, plot)| plot));
                dirty.extend(next.map(|(_, plot)| plot));
                if let Some(sample) = sample {
                    self.city_samples.insert(id, sample);
                } else {
                    self.city_samples.remove(&id);
                }
            }
            if let Some((owner, _)) = next
                && previous.is_none_or(|(prior, _)| prior != owner)
            {
                changes.new_owners.entry(owner).or_default().cities.push(id);
            }
            if next != previous {
                changes.city_sites_changed = true;
                update_site(
                    &mut self.cities,
                    id,
                    previous.map(|(_, plot)| plot),
                    next.map(|(_, plot)| plot),
                );
                if let Some(next) = next {
                    self.city_sites.insert(id, next);
                } else {
                    self.city_sites.remove(&id);
                }
                for &district in game
                    .cities
                    .get(id)
                    .into_iter()
                    .flat_map(|city| &city.districts)
                {
                    changes.districts.push(district);
                }
            }
        }
        changes.districts.sort_unstable();
        changes.districts.dedup();
        for &id in &changes.districts {
            let next = game.districts.get(id);
            let previous = self.district_sites.get(&id).copied();
            let plot = next.map(|district| district.plot);
            dirty.extend(previous);
            dirty.extend(plot);
            if let Some(owner) = next
                .and_then(|district| game.cities.get(district.city))
                .map(|city| city.owner)
            {
                if self.district_owners.insert(id, owner) != Some(owner) {
                    changes
                        .new_owners
                        .entry(owner)
                        .or_default()
                        .districts
                        .push(id);
                }
            } else {
                self.district_owners.remove(&id);
            }
            if previous != plot {
                update_site(&mut self.districts, id, previous, plot);
                if let Some(plot) = plot {
                    self.district_sites.insert(id, plot);
                } else {
                    self.district_sites.remove(&id);
                }
            }
        }
        dirty.sort_unstable();
        dirty.dedup();
    }

    pub(super) fn reconcile_for_publication(&mut self, game: &Game) {
        self.bases = None;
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
            if previous.kind != UnitKind::Spy {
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
        self.city_sites = game
            .cities
            .iter()
            .map(|(id, city)| (id, (city.owner, city.plot)))
            .collect();
        self.district_sites = game
            .districts
            .iter()
            .map(|(id, district)| (id, district.plot))
            .collect();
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
        let placement = UnitPlacement::from(unit);
        if placement.kind != UnitKind::Spy {
            self.detector_owners
                .entry(unit.owner)
                .or_default()
                .insert(id);
        }
        self.unit_placements.insert(id, placement);
    }

    pub(super) fn ground_sight(&self) -> Option<&crate::geography::GroundSight> {
        self.ground_sight.as_ref()
    }

    /// Prior sight establishes edge facts only for the same published topology.
    pub(super) fn cliff_topology_changed(&mut self, board: &crate::hex::Board) -> bool {
        let geometry = (board.width, board.height, board.wrap_x);
        let plot_count = board.plots.len();
        if let Some(published) = self.published_cliffs.as_mut()
            && published.geometry == geometry
            && published.plot_count == plot_count
        {
            if std::ptr::eq(&*published.edges, &*board.cliff_edges) {
                return false;
            }
            let changed = published.edges != board.cliff_edges;
            published.edges.clone_from(&board.cliff_edges);
            return changed;
        }
        self.published_cliffs = Some(PublishedCliffTopology {
            geometry,
            plot_count,
            edges: board.cliff_edges.clone(),
        });
        true
    }

    pub(super) fn scoped_cliff_changes(
        &mut self,
        board: &crate::hex::Board,
        changed: &mut BTreeSet<(PlotId, PlotId)>,
    ) -> bool {
        let geometry = (board.width, board.height, board.wrap_x);
        if let Some(previous) = self.published_cliffs.as_mut()
            && previous.geometry == geometry
            && previous.plot_count == board.plots.len()
        {
            // The published snapshot shares the edge set until a direct board
            // edit or replacement gives the board separate storage.
            if !std::ptr::eq(&*previous.edges, &*board.cliff_edges) {
                changed.extend(
                    previous
                        .edges
                        .symmetric_difference(&board.cliff_edges)
                        .copied(),
                );
                previous.edges.clone_from(&board.cliff_edges);
            }
            false
        } else {
            self.cliff_topology_changed(board);
            true
        }
    }

    #[cfg(test)]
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
                || (placement.kind == UnitKind::Spy) != (unit.kind == UnitKind::Spy)
                || !changed_plots.contains(&placement.plot)
                || !changed_plots.contains(&unit.plot)
            {
                return false;
            }
            placement.plot = unit.plot;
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

/// Full published membership or the dirty plots selected by targeted publication.
#[derive(Clone, Copy)]
pub(super) enum ObservedPlots<'a> {
    Sight(&'a SightMembership),
    Changed(&'a BTreeSet<PlotId>),
}

impl<'a> ObservedPlots<'a> {
    pub(super) fn contains(&self, plot: &PlotId) -> bool {
        match self {
            Self::Sight(plots) => plots.contains(plot),
            Self::Changed(plots) => plots.contains(plot),
        }
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Sight(plots) => plots.len(),
            Self::Changed(plots) => plots.len(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(super) fn bounds(&self) -> Option<(PlotId, PlotId)> {
        match self {
            Self::Sight(plots) => plots.first().zip(plots.last()),
            Self::Changed(plots) => plots.first().copied().zip(plots.last().copied()),
        }
    }

    pub(super) fn iter(self) -> impl Iterator<Item = PlotId> + 'a {
        let (sight, changed) = match self {
            Self::Sight(plots) => (Some(plots.iter()), None),
            Self::Changed(plots) => (None, Some(plots.iter().copied())),
        };
        sight
            .into_iter()
            .flatten()
            .chain(changed.into_iter().flatten())
    }

    fn visit<T>(&self, sites: &BTreeMap<PlotId, T>, mut visit: impl FnMut(PlotId, &T)) {
        // Both paths visit the intersection in plot order.
        let scan_limit = self.len().saturating_mul(8);
        if sites.len() < scan_limit {
            let mut assess = |(&plot, facts): (&PlotId, &T)| {
                if self.contains(&plot) {
                    visit(plot, facts);
                }
            };
            if sites.len() > 16 {
                if let Some((first, last)) = self.bounds() {
                    sites.range(first..=last).for_each(assess);
                }
            } else {
                sites.iter().for_each(&mut assess);
            }
        } else {
            for plot in self.iter() {
                if let Some(facts) = sites.get(&plot) {
                    visit(plot, facts);
                }
            }
        }
    }

    fn visit_units(&self, sites: &UnitPlotRoster, mut visit: impl FnMut(PlotId, &[UnitId])) {
        if sites.len() < self.len().saturating_mul(8) {
            let bounds = if sites.len() > 16 {
                self.bounds()
            } else {
                sites.bounds()
            };
            if let Some((first, last)) = bounds {
                for (plot, ids) in sites.range(first, last) {
                    if self.contains(&plot) {
                        visit(plot, ids);
                    }
                }
            }
        } else {
            for plot in self.iter() {
                if let Some(ids) = sites.get(plot) {
                    visit(plot, ids);
                }
            }
        }
    }
}

pub(super) struct Observer<'a> {
    pub actor: PlayerId,
    pub visible: &'a SightMembership,
    /// Known plots reviewed during this publication, including transient sight.
    pub observed: ObservedPlots<'a>,
    pub sight_changed: bool,
    pub lost: Option<&'a [PlotId]>,
    pub reconcile_roster: bool,
    pub roster_changes: Option<&'a super::OwnershipChanges>,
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
        self.update_tracking(rules, game, sites, known, false).0
    }

    pub(super) fn update_tracking(
        &self,
        rules: &Ruleset,
        game: &Game,
        sites: &Sites,
        known: &mut PlayerEntityKnowledge,
        track_current: bool,
    ) -> (Vec<PlayerId>, bool) {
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
        self.observed
            .visit_units(game.units.units_by_plot(), |plot, ids| {
                for &id in ids.iter() {
                    let Some(unit) = game.units.get(id).filter(|u| {
                        u.plot == plot && u.owner != self.actor && u.kind != UnitKind::Spy
                    }) else {
                        continue;
                    };
                    let detected =
                        foreign_unit_detectable(rules, game, id, unit, || detected_at(plot));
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
        if let Some(changes) = self.roster_changes {
            for &id in &changes.units {
                if game
                    .units
                    .get(id)
                    .is_some_and(|unit| unit.owner == self.actor)
                {
                    known.units.forget(id, |unit| unit.plot);
                }
            }
            for &id in &changes.cities {
                if game
                    .cities
                    .get(id)
                    .is_some_and(|city| city.owner == self.actor)
                {
                    known.cities.forget(id, |city| city.plot);
                }
            }
            for &id in &changes.districts {
                if game
                    .districts
                    .get(id)
                    .and_then(|district| game.cities.get(district.city))
                    .is_some_and(|city| city.owner == self.actor)
                {
                    known.districts.forget(id, |district| district.plot);
                }
            }
        }
        let units_changed = known.units.update(
            self,
            units,
            |unit| unit.plot,
            |unit| {
                // A formerly spotted unit can conceal itself again. Whether the old
                // position was searched is determined by public kind and available detectors.
                let can_conceal = rules.units.get(unit.kind).is_some_and(|definition| {
                    matches!(definition.class, UnitClass::NavalRaider | UnitClass::Recon)
                }) || unit.kind == UnitKind::WarriorMonk;
                can_conceal
                    && !detected_at(unit.plot)
                    && !self.passage_detects_at(rules, game, unit.plot)
            },
            track_current,
        );
        let cities_changed =
            known
                .cities
                .update(self, cities, |city| city.plot, |_| false, track_current);
        let districts_changed = known.districts.update(
            self,
            districts,
            |district| district.plot,
            |_| false,
            track_current,
        );
        (
            new_contacts,
            units_changed || cities_changed || districts_changed,
        )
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
    let carrier_ranges = crate::query::carrier_sight_ranges(rules, game);
    for (actor, player) in game.players.iter() {
        Observer {
            actor,
            visible: &player.visible,
            observed: ObservedPlots::Sight(&player.visible),
            sight_changed: false,
            lost: None,
            reconcile_roster: false,
            roster_changes: None,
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
    use super::super::{
        WorldChanges,
        tests::{add_sight_unit, sight_scenario},
    };
    use super::*;
    use crate::{hex::Board, model::Plot};

    #[test]
    fn detector_membership_tracks_ownership_and_spy_changes_after_movement() {
        let rules = Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let rival = PlayerId(1);
        let (from, to) = (PlotId(1), PlotId(2));
        let unit = add_sight_unit(&mut game, actor, from, UnitKind::Warrior);
        let mut sites = Sites::new(&game);
        let apply = |sites: &mut Sites, game: &Game| {
            let mut changes = WorldChanges {
                units: vec![unit],
                ..WorldChanges::default()
            };
            sites.apply_changes(&rules, game, &mut changes);
            changes
        };
        apply(&mut sites, &game);

        game.units.relocate(unit, to).unwrap();
        let changes = apply(&mut sites, &game);
        assert_eq!(changes.gift_units, BTreeSet::from([unit]));
        assert_eq!(changes.plots, [from, to]);
        assert!(changes.new_owners.is_empty());
        assert_eq!(sites.detector_owners[&actor], BTreeSet::from([unit]));

        game.units.get_mut(unit).unwrap().owner = rival;
        let changes = apply(&mut sites, &game);
        assert!(changes.gift_units.is_empty());
        assert_eq!(changes.new_owners[&rival].units, [unit]);
        assert!(!sites.detector_owners.contains_key(&actor));
        assert_eq!(sites.detector_owners[&rival], BTreeSet::from([unit]));

        game.units.get_mut(unit).unwrap().kind = UnitKind::Spy;
        apply(&mut sites, &game);
        assert!(sites.detector_owners.is_empty());
        game.units.get_mut(unit).unwrap().kind = UnitKind::Warrior;
        apply(&mut sites, &game);
        assert_eq!(sites.detector_owners[&rival], BTreeSet::from([unit]));

        game.units.remove(unit);
        apply(&mut sites, &game);
        assert!(sites.detector_owners.is_empty());
    }

    #[test]
    fn capital_and_steel_publish_public_city_facts_at_the_next_barrier() {
        use crate::{
            model::City,
            research::{ResearchKey, membership::TechnologyId},
        };

        let rules = Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (actor, observer) = (PlayerId(0), PlayerId(1));
        let add_city = |game: &mut Game, plot| {
            crate::lifecycle::insert_city(
                game,
                City {
                    owner: actor,
                    founder: actor,
                    plot,
                    population: 1,
                    territory: BTreeSet::from([plot]),
                    ..City::default()
                },
            )
        };
        let old = add_city(&mut game, PlotId(4));
        crate::capital::city_founded(&mut game, actor, old);
        let new = add_city(&mut game, PlotId(8));
        let other = add_city(&mut game, PlotId(13));
        for plot in [PlotId(4), PlotId(8), PlotId(13)] {
            add_sight_unit(&mut game, observer, plot, UnitKind::Warrior);
        }
        let publish = |game: &mut Game| {
            super::super::publish_incremental_with_relationship_changes(
                &rules,
                game,
                None,
                None,
                &[],
                None,
                true,
            );
        };
        let facts = |game: &Game, city| {
            game.systems
                .entity_knowledge
                .for_player(observer)
                .unwrap()
                .cities
                .current(city)
                .unwrap()
                .clone()
        };
        publish(&mut game);
        assert!(facts(&game, old).capital);
        assert!(facts(&game, old).protected_capital);
        assert_eq!(facts(&game, old).walls, 0);

        crate::capital::move_capital(&mut game, actor, new);
        super::super::refresh_visibility_for_owners(
            &rules,
            &mut game,
            None,
            &BTreeSet::from([observer]),
            &[],
        );
        assert!(!facts(&game, old).capital);
        assert!(!facts(&game, old).protected_capital);
        assert!(facts(&game, new).capital);
        assert!(facts(&game, new).protected_capital);
        assert_eq!(
            game.bookkeeping
                .sight_sites
                .as_ref()
                .unwrap()
                .player_support_work,
            (2, 0)
        );

        assert!(
            crate::engine::grant_research(
                &rules,
                &mut game,
                actor,
                &ResearchKey::Technology(TechnologyId::Steel),
                false,
            )
            .unwrap()
        );
        let mut full = game.clone();
        super::super::refresh_visibility(&rules, &mut full);
        publish(&mut game);
        assert_eq!(game.systems.entity_knowledge, full.systems.entity_knowledge);
        for city in [old, new, other] {
            assert_eq!(facts(&game, city).walls, 400);
        }
        assert_eq!(
            game.bookkeeping
                .sight_sites
                .as_ref()
                .unwrap()
                .player_support_work,
            (5, 0)
        );

        let mut reloaded: Game =
            serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        publish(&mut reloaded);
        assert_eq!(
            reloaded.systems.entity_knowledge,
            game.systems.entity_knowledge
        );
        assert_eq!(
            reloaded
                .bookkeeping
                .sight_sites
                .as_ref()
                .unwrap()
                .player_support_work,
            (0, 0)
        );
    }

    #[test]
    fn great_admiral_activation_publishes_only_eligible_naval_sight_sources() {
        use crate::{
            culture::{Person, PersonActivation, PersonDefId, PersonLocation, Target},
            model::Terrain,
        };

        let rules = Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let (actor, rival) = (PlayerId(0), PlayerId(1));
        let (station, probe) = (PlotId(4), PlotId(7));
        for plot in [
            PlotId(1),
            PlotId(2),
            station,
            PlotId(5),
            PlotId(6),
            probe,
            PlotId(14),
        ] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        let naval = add_sight_unit(&mut game, actor, station, UnitKind::Galley);
        let land = add_sight_unit(&mut game, actor, PlotId(0), UnitKind::Warrior);
        let embarked = add_sight_unit(&mut game, actor, PlotId(1), UnitKind::Warrior);
        game.units.get_mut(embarked).unwrap().embarked = true;
        add_sight_unit(&mut game, rival, PlotId(14), UnitKind::Galley);
        game.systems.culture.people.push(Person {
            definition: PersonDefId::LeifErikson,
            owner: actor,
            charges: 1,
            activations: 0,
            location: PersonLocation::OnMap {
                embarked: false,
                plot: station,
                movement: crate::MovementPoints::from_whole(4),
            },
            charge_grants: Default::default(),
        });
        let publish = |game: &mut Game| {
            super::super::publish_incremental_with_relationship_changes(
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
        assert!(!game.players.get(actor).unwrap().visible.contains(&probe));
        let range = |game: &Game, unit| crate::query::unit_sight_range(&rules, game, unit).unwrap();
        let prior = (
            range(&game, naval),
            range(&game, land),
            range(&game, embarked),
        );
        PersonActivation::prepare(&rules, &game, actor, 0, &Target::Plot(station))
            .unwrap()
            .apply(&rules, &mut game);
        let mut full = game.clone();
        super::super::refresh_visibility(&rules, &mut full);
        publish(&mut game);
        assert!(game.players.get(actor).unwrap().visible.contains(&probe));
        assert_eq!(
            game.players.get(actor).unwrap().visible,
            full.players.get(actor).unwrap().visible
        );
        assert_eq!(
            game.players.get(rival).unwrap().visible,
            full.players.get(rival).unwrap().visible
        );
        assert_eq!(game.systems.entity_knowledge, full.systems.entity_knowledge);
        assert_eq!(
            (
                range(&game, naval),
                range(&game, land),
                range(&game, embarked)
            ),
            (prior.0 + 1, prior.1, prior.2)
        );
        assert_eq!(
            game.bookkeeping
                .sight_sites
                .as_ref()
                .unwrap()
                .player_support_work,
            (0, 1)
        );
    }

    #[test]
    fn merged_world_changes_publish_each_city_and_plot_in_id_order() {
        use crate::model::{City, District};

        let rules = Ruleset::stock();
        let mut game = sight_scenario(&rules, 0);
        let actor = PlayerId(0);
        let (unit_from, first_center, district_plot, second_center, unit_to) =
            (PlotId(1), PlotId(3), PlotId(5), PlotId(7), PlotId(9));
        let unit = add_sight_unit(&mut game, actor, unit_from, UnitKind::Warrior);
        let mut sites = Sites::new(&game);
        assert!(WorldChanges::take(&mut game).is_none());
        let mut initial = WorldChanges::take(&mut game).unwrap();
        initial.units.push(unit);
        sites.apply_changes(&rules, &game, &mut initial);

        let first = game.cities.insert(City {
            owner: actor,
            plot: first_center,
            ..City::default()
        });
        let second = game.cities.insert(City {
            owner: actor,
            plot: second_center,
            ..City::default()
        });
        let district = game.districts.insert(District {
            city: first,
            plot: district_plot,
            ..District::default()
        });
        game.cities.get_mut(first).unwrap().districts.push(district);
        game.board.get_mut(second_center).unwrap().city = Some(second);
        game.board.get_mut(first_center).unwrap().city = Some(first);
        game.units.relocate(unit, unit_to).unwrap();
        let pending = WorldChanges::take(&mut game).unwrap();

        game.cities.get_mut(second).unwrap().population = 2;
        game.cities.get_mut(first).unwrap().population = 2;
        game.board.get_mut(district_plot).unwrap().district = Some(district);
        game.board.get_mut(first_center).unwrap().city = Some(first);
        game.units.relocate(unit, first_center).unwrap();
        game.units.relocate(unit, unit_to).unwrap();
        let mut changes = WorldChanges::take(&mut game).unwrap();
        changes.merge(pending);
        sites.apply_changes(&rules, &game, &mut changes);

        assert_eq!(changes.units, [unit]);
        assert_eq!(changes.cities, [first, second]);
        assert_eq!(changes.new_owners[&actor].cities, [first, second]);
        assert_eq!(changes.districts, [district]);
        assert_eq!(
            changes.plots,
            [
                unit_from,
                first_center,
                district_plot,
                second_center,
                unit_to
            ]
        );
    }

    #[test]
    fn scoped_cliff_changes_follow_direct_edits_and_replacements() {
        let west = (PlotId(0), PlotId(1));
        let east = (PlotId(1), PlotId(2));
        let mut board = Board::new(3, 1, false, Plot::default());
        board.cliff_edges.insert(west);
        let mut sites = Sites::default();
        let mut changed = BTreeSet::new();
        assert!(sites.scoped_cliff_changes(&board, &mut changed));
        assert!(!sites.scoped_cliff_changes(&board, &mut changed));
        assert!(changed.is_empty());

        let prior = board.clone();
        let old_save = serde_json::to_value(&prior).unwrap();
        assert_eq!(old_save["cliff_edges"], serde_json::json!([[0, 1]]));
        board.cliff_edges.insert(east);
        assert!(!sites.scoped_cliff_changes(&board, &mut changed));
        assert_eq!(std::mem::take(&mut changed), BTreeSet::from([east]));

        board.cliff_edges.remove(&west);
        assert!(!sites.scoped_cliff_changes(&board, &mut changed));
        assert_eq!(std::mem::take(&mut changed), BTreeSet::from([west]));
        assert_eq!(*prior.cliff_edges, BTreeSet::from([west]));

        let loaded: Board = serde_json::from_value(old_save).unwrap();
        board.cliff_edges = loaded.cliff_edges;
        assert!(!sites.scoped_cliff_changes(&board, &mut changed));
        assert_eq!(std::mem::take(&mut changed), BTreeSet::from([west, east]));

        board.cliff_edges = [west].into();
        assert!(!sites.cliff_topology_changed(&board));
        assert!(std::ptr::eq(
            &*sites.published_cliffs.as_ref().unwrap().edges,
            &*board.cliff_edges,
        ));

        board.wrap_x = true;
        assert!(sites.scoped_cliff_changes(&board, &mut changed));
        board.plots.push(Plot::default());
        assert!(sites.scoped_cliff_changes(&board, &mut changed));
        assert!(!sites.scoped_cliff_changes(&board, &mut changed));
        assert!(changed.is_empty());
    }

    #[test]
    fn reconciling_valid_cliffs_preserves_published_storage() {
        let (hill, coast) = (PlotId(0), PlotId(1));
        let mut board = Board::new(2, 1, false, Plot::default());
        board.get_mut(hill).unwrap().hills = true;
        board.get_mut(coast).unwrap().terrain = crate::model::Terrain::Coast;
        assert!(board.set_cliff(hill, coast, true));
        let edges = board.cliff_edges.clone();

        assert!(board.set_cliff(hill, coast, true));
        crate::cliffs::reconcile(&mut board);
        assert!(std::ptr::eq(&*edges, &*board.cliff_edges));

        board.get_mut(coast).unwrap().terrain = crate::model::Terrain::Grassland;
        crate::cliffs::reconcile(&mut board);
        assert!(board.cliff_edges.is_empty());
        assert_eq!(*edges, BTreeSet::from([(hill, coast)]));
    }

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
            kind: UnitKind::Builder,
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
}
