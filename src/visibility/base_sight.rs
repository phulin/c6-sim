//! Independent sight contributions and their overlapping coverage.
use super::*;
use std::borrow::Cow;

type Plots = Shared<SightMembership>;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Footprint {
    source: SightSource,
    range: u32,
}

impl Footprint {
    fn unit(
        rules: &crate::rules::Ruleset,
        game: &Game,
        id: UnitId,
        carrier_ranges: &BTreeMap<UnitId, u32>,
    ) -> Option<(PlayerId, Self)> {
        let unit = game.units.get(id)?;
        let (source, definition) = SightSource::from_unit(rules, game, id, unit)?;
        let range = crate::query::unit_sight_range_with_carriers(
            rules,
            game,
            id,
            unit,
            definition,
            Some(carrier_ranges),
        )
        .unwrap_or(2);
        Some((unit.owner, Self { source, range }))
    }

    fn ground(plot: PlotId, range: u32) -> Self {
        Self {
            source: SightSource {
                plot,
                line: SightLine::Ground,
            },
            range,
        }
    }

    fn plots(
        self,
        rules: &crate::rules::Ruleset,
        game: &Game,
        terrain: SightTerrain<'_>,
    ) -> Box<[PlotId]> {
        if let Some((cache, ground)) = terrain.short_footprints.zip(terrain.ground)
            && !matches!(self.source.line, SightLine::Flying)
            && stock_sight::applies(game, self.range)
            && let Some(plots) = cache.get(
                rules,
                game,
                ground,
                self.source.plot,
                self.range,
                matches!(self.source.line, SightLine::ThroughWoods),
            )
        {
            return plots.into();
        }
        let mut sight = SightPlots::new(game.board.plots.len());
        reveal_exploration(
            terrain,
            rules,
            game,
            self.source,
            self.range,
            &mut sight,
            true,
        );
        sight.plots.into_boxed_slice()
    }

    fn affected(self, game: &Game, obstructions: &[PlotId]) -> bool {
        !matches!(self.source.line, SightLine::Flying)
            && obstructions.iter().any(|&plot| {
                game.board
                    .distance(self.source.plot, plot)
                    .is_some_and(|d| d <= self.range)
            })
    }
}

struct UnitSource {
    owner: PlayerId,
    footprint: Footprint,
    plots: Box<[PlotId]>,
    reveals_concealed: bool,
}

struct CitySource {
    center: UnitSource,
    shared_center: SightMembership,
    territory: BTreeSet<PlotId>,
}

pub(super) struct Changes<'a> {
    pub(super) units: &'a [UnitId],
    pub(super) cities: &'a [CityId],
    pub(super) plots: &'a [PlotId],
}

#[derive(Default)]
pub(super) struct Bases {
    units: BTreeMap<UnitId, UnitSource>,
    cities: BTreeMap<CityId, CitySource>,
    people: BTreeMap<(PlayerId, PlotId), Box<[PlotId]>>,
    owners: OwnerBases,
    obstructions: Vec<u8>,
    changed_obstructions: Vec<PlotId>,
    detector_changes: BTreeMap<PlayerId, BTreeSet<PlotId>>,
    changed_city_centers: Vec<(CityId, Vec<PlotId>)>,
    changed_unit_footprints: Vec<(PlayerId, UnitId)>,
}

#[derive(Default)]
struct OwnerBases {
    // Owners without any sources share a board-bound empty membership.
    empty: Plots,
    coverage: BTreeMap<PlayerId, OwnerCoverage>,
    // Record owners once when their first raw crossing arrives. After finishing
    // the pass, this holds just the owners with sorted, nonempty deltas.
    changed: Vec<PlayerId>,
}

impl OwnerBases {
    fn update(
        &mut self,
        owner: PlayerId,
        plot_count: usize,
        plots: impl IntoIterator<Item = PlotId>,
        add: bool,
    ) {
        let coverage = if add {
            self.coverage
                .entry(owner)
                .or_insert_with(|| OwnerCoverage::new(plot_count, self.empty.clone()))
        } else {
            self.coverage.get_mut(&owner).expect("present sight owner")
        };
        let first_change = coverage.touched.is_empty();
        coverage.update(plots, add);
        if first_change && !coverage.touched.is_empty() {
            self.changed.push(owner);
        }
    }

    fn clear_changes(&mut self) {
        for owner in self.changed.drain(..) {
            let coverage = self.coverage.get_mut(&owner).expect("changed sight owner");
            coverage.touched.clear();
        }
    }

    fn finish_changes(&mut self) {
        self.changed.retain(|owner| {
            let coverage = self.coverage.get_mut(owner).expect("changed sight owner");
            coverage.finish_changes()
        });
        self.changed.sort_unstable();
    }
}

struct OwnerCoverage {
    counts: Vec<usize>,
    outside_board: BTreeMap<PlotId, usize>,
    plots: Plots,
    touched: Vec<PlotId>,
}

impl OwnerCoverage {
    fn new(plot_count: usize, plots: Plots) -> Self {
        Self {
            counts: vec![0; plot_count],
            outside_board: BTreeMap::new(),
            plots,
            touched: Vec::new(),
        }
    }

    fn update(&mut self, plots: impl IntoIterator<Item = PlotId>, add: bool) {
        for plot in plots {
            let (count, on_board) = match self.counts.get_mut(plot.index()) {
                Some(count) => (count, true),
                None => (self.outside_board.entry(plot).or_default(), false),
            };
            if add {
                if *count == 0 {
                    self.touched.push(plot);
                }
                *count += 1;
            } else {
                *count = count.checked_sub(1).expect("present sight source");
                if *count == 0 {
                    self.touched.push(plot);
                    if !on_board {
                        self.outside_board.remove(&plot);
                    }
                }
            }
        }
    }

    fn count_at(&self, plot: PlotId) -> usize {
        self.counts
            .get(plot.index())
            .or_else(|| self.outside_board.get(&plot))
            .copied()
            .unwrap_or(0)
    }

    fn finish_changes(&mut self) -> bool {
        coverage::retain_sight_crossings(&mut self.touched);
        if self.touched.is_empty() {
            return false;
        }
        let count_at = |plot: PlotId| {
            self.counts
                .get(plot.index())
                .or_else(|| self.outside_board.get(&plot))
                .copied()
                .unwrap_or(0)
        };
        let plots: &mut SightMembership = &mut self.plots;
        if plots.is_empty() {
            plots.bind(self.counts.len());
        }
        for &plot in &self.touched {
            if count_at(plot) != 0 {
                plots.insert(plot);
            } else {
                plots.remove(&plot);
            }
        }
        true
    }
}

impl Bases {
    pub(super) fn plots(&self, owner: PlayerId) -> &Plots {
        self.owners
            .coverage
            .get(&owner)
            .map_or(&self.owners.empty, |coverage| &coverage.plots)
    }

    pub(super) fn stationary(
        &self,
        owners: &BTreeSet<PlayerId>,
        excluded: &[UnitId],
    ) -> Vec<Option<Plots>> {
        let Some(last) = owners.last() else {
            return Vec::new();
        };
        let mut stationary = vec![None; last.index() + 1];
        let mut removed: BTreeMap<PlayerId, BTreeMap<PlotId, usize>> = BTreeMap::new();
        let excluded: BTreeSet<_> = excluded.iter().copied().collect();
        for id in excluded {
            let Some(source) = self.units.get(&id) else {
                continue;
            };
            if owners.contains(&source.owner) {
                let counts = removed.entry(source.owner).or_default();
                for &plot in source.plots.iter() {
                    *counts.entry(plot).or_default() += 1;
                }
            }
        }
        for &owner in owners {
            let mut plots = self.plots(owner).clone();
            if let Some((coverage, removed)) =
                self.owners.coverage.get(&owner).zip(removed.remove(&owner))
            {
                for (plot, count) in removed {
                    if coverage.count_at(plot) == count {
                        plots.remove(&plot);
                    }
                }
            }
            stationary[owner.index()] = Some(plots);
        }
        stationary
    }

    pub(super) fn city_center(&self, city: CityId) -> Option<&SightMembership> {
        self.cities.get(&city).map(|source| &source.shared_center)
    }

    pub(super) fn owner_crossings(&self) -> impl Iterator<Item = (PlayerId, &[PlotId])> + '_ {
        self.owners
            .changed
            .iter()
            .map(|&owner| (owner, self.owners.coverage[&owner].touched.as_slice()))
    }

    pub(super) fn city_center_crossings(&self) -> impl Iterator<Item = (CityId, &[PlotId])> + '_ {
        self.changed_city_centers
            .iter()
            .map(|(city, plots)| (*city, plots.as_slice()))
    }

    pub(super) fn detector_changes(
        &self,
    ) -> impl Iterator<Item = (PlayerId, &BTreeSet<PlotId>)> + '_ {
        self.detector_changes.iter().map(|(&id, plots)| (id, plots))
    }

    fn note_detector(
        changed: &mut BTreeMap<PlayerId, BTreeSet<PlotId>>,
        game: &Game,
        source: &UnitSource,
    ) {
        let affected = changed.entry(source.owner).or_default();
        affected.insert(source.footprint.source.plot);
        let mut neighbors = [PlotId(0); 6];
        affected.extend(
            game.board
                .neighbors_into(source.footprint.source.plot, &mut neighbors),
        );
        if source.reveals_concealed {
            affected.extend(source.plots.iter().copied());
        }
    }

    pub(super) fn has_changed_major_unit_sources(
        &self,
        game: &Game,
        needed: &BTreeSet<PlayerId>,
    ) -> bool {
        self.changed_unit_footprints.iter().any(|&(owner, _)| {
            needed.contains(&owner)
                && game
                    .players
                    .get(owner)
                    .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
        })
    }

    pub(super) fn additions(
        &self,
        game: &Game,
        sites: &intelligence::Sites,
        owner: PlayerId,
        interests: Option<&SightInterests>,
        previous: Option<&SightMembership>,
        changed_only: bool,
    ) -> Vec<UnitSightAddition> {
        let Some(interests) = interests else {
            return Vec::new();
        };
        let Some(player) = game.players.get(owner) else {
            return Vec::new();
        };
        let major = player.alive && player.kind == PlayerKind::Major && interests.has_discoveries();
        if !major && player.kind != PlayerKind::Barbarian {
            return Vec::new();
        }
        let mut seen = PlotBitmap::new(game.board.plots.len());
        let mut additions = Vec::new();
        let mut add_footprint = |unit| {
            let Some(source) = self.units.get(&unit) else {
                return;
            };
            let scout = crate::npc::observes_unit_sight(game, unit);
            for &plot in source.plots.iter() {
                if !previous.is_some_and(|plots| plots.contains(&plot))
                    && seen.insert(plot) != Some(false)
                    && (scout || major && interests.contains(game, &plot))
                {
                    additions.push(UnitSightAddition { unit, owner, plot });
                }
            }
        };
        if changed_only {
            for &(source_owner, unit) in &self.changed_unit_footprints {
                if source_owner == owner {
                    add_footprint(unit);
                }
            }
        } else {
            for (unit, _) in sites.units_of(game, std::iter::once(owner)) {
                add_footprint(unit);
            }
        }
        additions
    }

    pub(super) fn people_sources_match(&self, game: &Game) -> bool {
        // Great People live outside the unit journal. An exact sequence match
        // proves the same sources without allocating. Reconcile any other order
        // or repeated source through the normal footprint update.
        self.people
            .keys()
            .copied()
            .eq(crate::culture::all_people_sight_sources(game))
    }

    pub(super) fn update(
        &mut self,
        rules: &crate::rules::Ruleset,
        game: &Game,
        terrain: SightTerrain<'_>,
        carrier_ranges: &BTreeMap<UnitId, u32>,
        changes: Changes<'_>,
    ) {
        self.detector_changes.clear();
        self.changed_city_centers.clear();
        self.changed_unit_footprints.clear();
        let plot_count = game.board.plots.len();
        self.owners.clear_changes();
        if !self.owners.empty.covers(plot_count) {
            self.owners.empty = SightMembership::with_plot_count(plot_count).into();
        }
        let obstructions = &mut self.changed_obstructions;
        obstructions.clear();
        if self.obstructions.is_empty() {
            self.obstructions = game
                .board
                .ids()
                .map(|plot| stock_sight::obstruction_facts(rules, game, terrain.ground, plot))
                .collect();
        } else {
            for &plot in changes.plots {
                let Some(prior) = self.obstructions.get_mut(plot.index()) else {
                    continue;
                };
                let next = stock_sight::obstruction_facts(rules, game, terrain.ground, plot);
                if next != *prior {
                    *prior = next;
                    obstructions.push(plot);
                }
            }
        }
        let mut units = Cow::Borrowed(changes.units);
        let mut cities = Cow::Borrowed(changes.cities);
        if !obstructions.is_empty() {
            let units = units.to_mut();
            units.extend(self.units.iter().filter_map(|(&id, source)| {
                source.footprint.affected(game, obstructions).then_some(id)
            }));
            units.sort_unstable();
            units.dedup();
            let cities = cities.to_mut();
            cities.extend(self.cities.iter().filter_map(|(&id, source)| {
                source
                    .center
                    .footprint
                    .affected(game, obstructions)
                    .then_some(id)
            }));
            cities.sort_unstable();
            cities.dedup();
        }
        for &id in units.iter() {
            let next = Footprint::unit(rules, game, id, carrier_ranges);
            let reveals_concealed = crate::tactics::reveals_concealed(rules, game, id);
            if self.units.get(&id).is_some_and(|prior| {
                next == Some((prior.owner, prior.footprint))
                    && reveals_concealed == prior.reveals_concealed
                    && !prior.footprint.affected(game, obstructions)
            }) {
                continue;
            }
            let prior = self.units.remove(&id);
            if let Some(prior) = &prior {
                Self::note_detector(&mut self.detector_changes, game, prior);
                self.owners
                    .update(prior.owner, plot_count, prior.plots.iter().copied(), false);
            }
            if let Some((owner, footprint)) = next {
                let plots = footprint.plots(rules, game, terrain);
                if prior
                    .as_ref()
                    .is_none_or(|prior| prior.owner != owner || prior.plots != plots)
                {
                    self.changed_unit_footprints.push((owner, id));
                }
                self.owners
                    .update(owner, plot_count, plots.iter().copied(), true);
                let source = UnitSource {
                    owner,
                    footprint,
                    plots,
                    reveals_concealed,
                };
                Self::note_detector(&mut self.detector_changes, game, &source);
                self.units.insert(id, source);
            }
        }
        for &id in cities.iter() {
            let next = game.cities.get(id);
            if let Some(prior) = self.cities.get_mut(&id)
                && let Some(city) = next
                && city.owner == prior.center.owner
                && city.plot == prior.center.footprint.source.plot
                && !prior.center.footprint.affected(game, obstructions)
            {
                if city.territory != prior.territory {
                    self.owners.update(
                        city.owner,
                        plot_count,
                        prior.territory.difference(&city.territory).copied(),
                        false,
                    );
                    self.owners.update(
                        city.owner,
                        plot_count,
                        city.territory.difference(&prior.territory).copied(),
                        true,
                    );
                    prior.territory.clone_from(&city.territory);
                }
                continue;
            }
            let prior = self.cities.remove(&id);
            if let Some(prior) = &prior {
                self.owners.update(
                    prior.center.owner,
                    plot_count,
                    prior
                        .center
                        .plots
                        .iter()
                        .copied()
                        .chain(prior.territory.iter().copied()),
                    false,
                );
            }
            let replacement = next.map(|city| {
                let owner = city.owner;
                let footprint = Footprint::ground(city.plot, CITY_SIGHT_RANGE);
                let plots = footprint.plots(rules, game, terrain);
                self.owners.update(
                    owner,
                    plot_count,
                    plots.iter().copied().chain(city.territory.iter().copied()),
                    true,
                );
                let mut shared_center = SightMembership::with_plot_count(plot_count);
                shared_center.extend(plots.iter().copied());
                CitySource {
                    center: UnitSource {
                        owner,
                        footprint,
                        plots,
                        reveals_concealed: false,
                    },
                    shared_center,
                    territory: city.territory.clone(),
                }
            });
            let mut crossings = Vec::new();
            for (source, other) in [(&prior, &replacement), (&replacement, &prior)] {
                if let Some(source) = source {
                    crossings.extend(source.center.plots.iter().copied().filter(|plot| {
                        other
                            .as_ref()
                            .is_none_or(|other| !other.shared_center.contains(plot))
                    }));
                }
            }
            if !crossings.is_empty() {
                crossings.sort_unstable();
                self.changed_city_centers.push((id, crossings));
            }
            if let Some(replacement) = replacement {
                self.cities.insert(id, replacement);
            }
        }
        let people: BTreeSet<_> = crate::culture::all_people_sight_sources(game).collect();
        self.people.retain(|&(owner, plot), plots| {
            let footprint = Footprint::ground(plot, 2);
            if people.contains(&(owner, plot)) && !footprint.affected(game, obstructions) {
                return true;
            }
            self.owners
                .update(owner, plot_count, plots.iter().copied(), false);
            false
        });
        for (owner, plot) in people {
            self.people.entry((owner, plot)).or_insert_with(|| {
                let plots = Footprint::ground(plot, 2).plots(rules, game, terrain);
                self.owners
                    .update(owner, plot_count, plots.iter().copied(), true);
                plots
            });
        }
        self.owners.finish_changes();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_deltas_are_ordered_and_exclude_canceled_count_changes() {
        let [gained, kept, lost] = [1, 5, u32::MAX].map(PlotId);
        let owner = PlayerId(1);
        let mut bases = Bases::default();
        let earlier = PlayerId(0);
        let unchanged = PlayerId(2);
        bases.owners.update(owner, 8, [lost, kept], true);
        bases.owners.update(unchanged, 8, [kept], true);
        bases.owners.finish_changes();
        let initial = bases.plots(owner).clone();
        let unchanged_view = bases.plots(unchanged).clone();
        bases.owners.clear_changes();

        bases.owners.update(owner, 8, [lost, kept], false);
        bases.owners.update(owner, 8, [gained, kept, gained], true);
        bases.owners.update(owner, 8, [gained], false);
        bases.owners.update(earlier, 8, [kept], true);
        bases.owners.update(unchanged, 8, [kept], false);
        bases.owners.update(unchanged, 8, [kept], true);
        bases.owners.finish_changes();

        assert_eq!(
            bases
                .owner_crossings()
                .map(|(owner, _)| owner)
                .collect::<Vec<_>>(),
            [earlier, owner]
        );
        assert!(std::ptr::eq(&**bases.plots(unchanged), &*unchanged_view));
        assert_eq!(
            bases.owner_crossings().find(|&(id, _)| id == owner),
            Some((owner, &[gained, lost][..]))
        );
        assert_eq!(*initial, SightMembership::from([kept, lost]));
        assert_eq!(**bases.plots(owner), SightMembership::from([gained, kept]));
    }

    #[test]
    fn owners_keep_empty_snapshots_and_publish_last_source_withdrawal() {
        let mut bases = Bases::default();
        let owner = PlayerId(u32::MAX);
        let absent = PlayerId(2);
        let plot = PlotId(u32::MAX);
        let empty = bases.plots(owner).clone();
        assert!(std::ptr::eq(&**bases.plots(absent), &*empty));
        assert!(bases.owners.coverage.is_empty());

        bases.owners.update(owner, 8, [plot], true);
        bases.owners.finish_changes();
        let visible = bases.plots(owner).clone();
        assert_eq!(*visible, SightMembership::from([plot]));
        assert_eq!(bases.owner_crossings().next(), Some((owner, &[plot][..])));
        assert!(std::ptr::eq(&**bases.plots(absent), &*empty));

        bases.owners.clear_changes();
        bases.owners.update(owner, 8, [plot], false);
        bases.owners.finish_changes();
        let withdrawn = bases.plots(owner).clone();
        assert!(withdrawn.is_empty());
        assert_eq!(bases.owner_crossings().next(), Some((owner, &[plot][..])));

        bases.owners.clear_changes();
        bases.owners.finish_changes();
        assert!(bases.owner_crossings().next().is_none());
        assert!(std::ptr::eq(&**bases.plots(owner), &*withdrawn));
        assert_eq!(*visible, SightMembership::from([plot]));
    }
}
