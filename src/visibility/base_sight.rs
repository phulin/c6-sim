//! Independent sight contributions and their overlapping coverage.
use super::*;

type Plots = Shared<BTreeSet<PlotId>>;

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

    fn affected(self, game: &Game, obstructions: &BTreeSet<PlotId>) -> bool {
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
    shared_center: Plots,
    territory: BTreeSet<PlotId>,
}

#[derive(Default)]
pub(super) struct Changes {
    pub(super) units: BTreeSet<UnitId>,
    pub(super) cities: BTreeSet<CityId>,
    pub(super) obstructions: BTreeSet<PlotId>,
}

#[derive(Default)]
pub(super) struct Bases {
    units: BTreeMap<UnitId, UnitSource>,
    cities: BTreeMap<CityId, CitySource>,
    people: BTreeMap<(PlayerId, PlotId), Box<[PlotId]>>,
    owners: BTreeMap<PlayerId, OwnerCoverage>,
    obstructions: Vec<u8>,
    detector_changes: BTreeMap<PlayerId, BTreeSet<PlotId>>,
    changed_city_centers: BTreeSet<CityId>,
    changed_unit_footprints: Vec<(PlayerId, UnitId)>,
}

struct OwnerCoverage {
    counts: Vec<usize>,
    outside_board: BTreeMap<PlotId, usize>,
    plots: Plots,
    previous: Option<Plots>,
    touched: Vec<PlotId>,
}

impl OwnerCoverage {
    fn new(plot_count: usize) -> Self {
        Self {
            counts: vec![0; plot_count],
            outside_board: BTreeMap::new(),
            plots: Plots::default(),
            previous: None,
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

    fn finish_changes(&mut self) {
        coverage::retain_sight_crossings(&mut self.touched);
        let count_at = |plot: PlotId| {
            self.counts
                .get(plot.index())
                .or_else(|| self.outside_board.get(&plot))
                .copied()
                .unwrap_or(0)
        };
        if !self.touched.is_empty() {
            self.previous = Some(self.plots.clone());
            let plots: &mut BTreeSet<_> = &mut self.plots;
            for &plot in &self.touched {
                if count_at(plot) != 0 {
                    plots.insert(plot);
                } else {
                    plots.remove(&plot);
                }
            }
        } else {
            self.previous = None;
        }
    }
}

impl Bases {
    pub(super) fn plots(&self, owner: PlayerId) -> Plots {
        self.owners
            .get(&owner)
            .map_or_else(Plots::default, |coverage| coverage.plots.clone())
    }

    pub(super) fn membership(
        &self,
        owner: PlayerId,
        visible: &BTreeSet<PlotId>,
    ) -> Option<&[usize]> {
        let coverage = self.owners.get(&owner)?;
        std::ptr::eq(&*coverage.plots, visible).then_some(&coverage.counts)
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
            let mut plots = self.plots(owner);
            if let Some((coverage, removed)) = self.owners.get(&owner).zip(removed.remove(&owner)) {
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

    pub(super) fn city_center(&self, city: CityId) -> Option<Plots> {
        self.cities
            .get(&city)
            .map(|source| source.shared_center.clone())
    }

    pub(super) fn changed_owners(&self) -> impl Iterator<Item = PlayerId> + '_ {
        self.owners
            .iter()
            .filter_map(|(&id, coverage)| (!coverage.touched.is_empty()).then_some(id))
    }

    pub(super) fn changed_city_centers(&self) -> impl Iterator<Item = CityId> + '_ {
        self.changed_city_centers.iter().copied()
    }

    pub(super) fn touched(&self, owner: PlayerId, previous: &Plots) -> Option<&[PlotId]> {
        let coverage = self.owners.get(&owner)?;
        coverage
            .previous
            .as_ref()
            .is_some_and(|plots| std::ptr::eq(&**plots, &**previous))
            .then_some(coverage.touched.as_slice())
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

    pub(super) fn additions(
        &self,
        game: &Game,
        sites: &intelligence::Sites,
        owner: PlayerId,
        interests: Option<&SightInterests>,
        previous: Option<&BTreeSet<PlotId>>,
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

    pub(super) fn update(
        &mut self,
        rules: &crate::rules::Ruleset,
        game: &Game,
        terrain: SightTerrain<'_>,
        carrier_ranges: &BTreeMap<UnitId, u32>,
        mut changes: Changes,
    ) {
        self.detector_changes.clear();
        self.changed_city_centers.clear();
        self.changed_unit_footprints.clear();
        let plot_count = game.board.plots.len();
        let new_coverage = || OwnerCoverage::new(plot_count);
        for owner in game.players.ids() {
            self.owners.entry(owner).or_insert_with(new_coverage);
        }
        for coverage in self.owners.values_mut() {
            coverage.touched.clear();
        }
        if self.obstructions.is_empty() {
            self.obstructions = game
                .board
                .ids()
                .map(|plot| stock_sight::obstruction_facts(rules, game, terrain.ground, plot))
                .collect();
            changes.obstructions.clear();
        } else {
            changes.obstructions.retain(|&plot| {
                let Some(prior) = self.obstructions.get_mut(plot.index()) else {
                    return false;
                };
                let next = stock_sight::obstruction_facts(rules, game, terrain.ground, plot);
                let changed = next != *prior;
                *prior = next;
                changed
            });
        }
        if !changes.obstructions.is_empty() {
            changes
                .units
                .extend(self.units.iter().filter_map(|(&id, source)| {
                    source
                        .footprint
                        .affected(game, &changes.obstructions)
                        .then_some(id)
                }));
            changes
                .cities
                .extend(self.cities.iter().filter_map(|(&id, source)| {
                    source
                        .center
                        .footprint
                        .affected(game, &changes.obstructions)
                        .then_some(id)
                }));
        }
        for id in changes.units {
            let next = Footprint::unit(rules, game, id, carrier_ranges);
            let reveals_concealed = crate::tactics::reveals_concealed(rules, game, id);
            if self.units.get(&id).is_some_and(|prior| {
                next == Some((prior.owner, prior.footprint))
                    && reveals_concealed == prior.reveals_concealed
                    && !prior.footprint.affected(game, &changes.obstructions)
            }) {
                continue;
            }
            let prior = self.units.remove(&id);
            if let Some(prior) = &prior {
                Self::note_detector(&mut self.detector_changes, game, prior);
                self.owners
                    .entry(prior.owner)
                    .or_insert_with(new_coverage)
                    .update(prior.plots.iter().copied(), false);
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
                    .entry(owner)
                    .or_insert_with(new_coverage)
                    .update(plots.iter().copied(), true);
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
        for id in changes.cities {
            let next = game.cities.get(id);
            if let Some(prior) = self.cities.get_mut(&id)
                && let Some(city) = next
                && city.owner == prior.center.owner
                && city.plot == prior.center.footprint.source.plot
                && !prior.center.footprint.affected(game, &changes.obstructions)
            {
                if city.territory != prior.territory {
                    let coverage = self.owners.entry(city.owner).or_insert_with(new_coverage);
                    coverage.update(prior.territory.difference(&city.territory).copied(), false);
                    coverage.update(city.territory.difference(&prior.territory).copied(), true);
                    prior.territory.clone_from(&city.territory);
                }
                continue;
            }
            self.changed_city_centers.insert(id);
            if let Some(prior) = self.cities.remove(&id) {
                self.owners
                    .entry(prior.center.owner)
                    .or_insert_with(new_coverage)
                    .update(
                        prior.center.plots.iter().copied().chain(prior.territory),
                        false,
                    );
            }
            if let Some(city) = next {
                let owner = city.owner;
                let footprint = Footprint::ground(city.plot, CITY_SIGHT_RANGE);
                let plots = footprint.plots(rules, game, terrain);
                self.owners
                    .entry(owner)
                    .or_insert_with(new_coverage)
                    .update(
                        plots.iter().copied().chain(city.territory.iter().copied()),
                        true,
                    );
                let center = UnitSource {
                    owner,
                    footprint,
                    plots,
                    reveals_concealed: false,
                };
                let shared_center = center.plots.iter().copied().collect();
                self.cities.insert(
                    id,
                    CitySource {
                        center,
                        shared_center,
                        territory: city.territory.clone(),
                    },
                );
            }
        }
        let people: BTreeSet<_> = crate::culture::all_people_sight_sources(game).collect();
        self.people.retain(|&(owner, plot), plots| {
            let footprint = Footprint::ground(plot, 2);
            if people.contains(&(owner, plot)) && !footprint.affected(game, &changes.obstructions) {
                return true;
            }
            self.owners
                .entry(owner)
                .or_insert_with(new_coverage)
                .update(plots.iter().copied(), false);
            false
        });
        for (owner, plot) in people {
            self.people.entry((owner, plot)).or_insert_with(|| {
                let plots = Footprint::ground(plot, 2).plots(rules, game, terrain);
                self.owners
                    .entry(owner)
                    .or_insert_with(new_coverage)
                    .update(plots.iter().copied(), true);
                plots
            });
        }
        for coverage in self.owners.values_mut() {
            coverage.finish_changes();
        }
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
        let mut coverage = OwnerCoverage::new(8);
        coverage.update([lost, kept], true);
        coverage.finish_changes();
        let initial = coverage.plots.clone();
        coverage.touched.clear();

        coverage.update([lost, kept], false);
        coverage.update([gained, kept, gained], true);
        coverage.update([gained], false);
        coverage.finish_changes();
        bases.owners.insert(owner, coverage);

        assert_eq!(bases.changed_owners().collect::<Vec<_>>(), [owner]);
        assert_eq!(bases.touched(owner, &initial), Some(&[gained, lost][..]));
        assert_eq!(*initial, BTreeSet::from([kept, lost]));
        assert_eq!(*bases.plots(owner), BTreeSet::from([gained, kept]));
    }
}
