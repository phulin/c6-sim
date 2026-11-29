use super::{
    BuildingKind, BuildingStatus, CityId, DistrictId, DistrictKind, Game, Id, PlayerId, PlotId,
    Ruleset, UnitId, UnitStore, shared::Shared,
};
use crate::{
    civilization::is_building,
    environment::RegionalYieldSource,
    geography::{NaturalWonder, WonderId, WonderInstance},
    hex::{Board, HexGeometry},
    production::{district_completed, district_operational},
    query::construction::site::ObservedConstructionPlots,
    store::StoreRevision,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    marker::PhantomData,
    sync::{OnceLock, RwLock},
};

#[derive(Clone, Debug, Default)]
pub(crate) struct Bitmap<I> {
    words: Vec<u64>,
    len: usize,
    ids: PhantomData<I>,
}

pub(crate) type PlotBitmap = Bitmap<PlotId>;

#[derive(Debug)]
pub(crate) struct NaturalWonderOccupancy {
    plots: Box<[(PlotId, (WonderId, NaturalWonder))]>,
}

impl NaturalWonderOccupancy {
    pub(crate) fn new(wonders: &BTreeMap<WonderId, WonderInstance>) -> Self {
        let mut plots = Vec::new();
        for (&id, wonder) in wonders {
            plots.extend(wonder.tiles.iter().map(|&plot| (plot, (id, wonder.kind))));
        }
        // Preserve the first matching WonderId when fixture sites overlap.
        plots.sort_unstable_by_key(|&(plot, (id, _))| (plot, id));
        plots.dedup_by_key(|(plot, _)| *plot);
        Self {
            plots: plots.into_boxed_slice(),
        }
    }

    pub(crate) fn at(&self, plot: PlotId) -> Option<(WonderId, NaturalWonder)> {
        let index = self.plots.binary_search_by_key(&plot, |site| site.0).ok()?;
        Some(self.plots[index].1)
    }
}

impl<I: Id> Bitmap<I> {
    pub(crate) fn new(len: usize) -> Self {
        Self {
            words: vec![0; len.div_ceil(64)],
            len,
            ids: PhantomData,
        }
    }

    #[inline]
    pub(crate) fn contains(&self, id: I) -> Option<bool> {
        let index = id.index();
        (index < self.len).then(|| self.words[index / 64] & (1 << (index % 64)) != 0)
    }

    /// Set the bit and return whether it was newly set, or no value outside the domain.
    #[inline]
    pub(crate) fn insert(&mut self, id: I) -> Option<bool> {
        let index = id.index();
        (index < self.len).then(|| {
            let word = &mut self.words[index / 64];
            let bit = 1 << (index % 64);
            let added = *word & bit == 0;
            *word |= bit;
            added
        })
    }

    pub(crate) fn clear(&mut self) {
        self.words.fill(0);
    }

    pub(crate) fn resize(&mut self, len: usize) {
        self.words.resize(len.div_ceil(64), 0);
        let remainder = len % 64;
        if len < self.len && remainder != 0 {
            *self.words.last_mut().unwrap() &= (1 << remainder) - 1;
        }
        self.len = len;
    }

    pub(crate) fn ids(&self) -> impl Iterator<Item = I> + '_ {
        self.words
            .iter()
            .copied()
            .enumerate()
            .filter(|&(_, word)| word != 0)
            .flat_map(|(index, mut bits)| {
                std::iter::from_fn(move || {
                    if bits == 0 {
                        return None;
                    }
                    let bit = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    Some(I::from_index(index * 64 + bit))
                })
            })
    }
}

#[derive(Clone, Copy)]
pub(super) enum BuildingMembership {
    Installed,
    Operating,
}

#[derive(Debug)]
struct CityBuildingMasks {
    districts: Vec<DistrictId>,
    installed: Bitmap<BuildingKind>,
    operating: Bitmap<BuildingKind>,
}

#[derive(Debug)]
struct BuildingMasks {
    inputs: [StoreRevision; 2],
    cities: Vec<Option<CityBuildingMasks>>,
}

impl BuildingMasks {
    fn inputs(game: &Game) -> [StoreRevision; 2] {
        [game.cities.revision(), game.districts.revision()]
    }

    fn new(game: &Game, inputs: [StoreRevision; 2]) -> Self {
        let cities = game
            .cities
            .slots()
            .map(|data| {
                let data = data?;
                let mut masks = CityBuildingMasks {
                    districts: data.districts.clone(),
                    installed: Bitmap::new(BuildingKind::ALL.len()),
                    operating: Bitmap::new(BuildingKind::ALL.len()),
                };
                for district in data
                    .districts
                    .iter()
                    .filter_map(|&id| game.districts.get(id))
                {
                    let operational = district_operational(district);
                    for (kind, status) in district.buildings.entries() {
                        masks.installed.insert(kind);
                        if operational && status == BuildingStatus::Intact {
                            masks.operating.insert(kind);
                        }
                    }
                }
                Some(masks)
            })
            .collect();
        Self { inputs, cities }
    }

    fn matches_inputs(&self, game: &Game, city: CityId, inputs: [StoreRevision; 2]) -> bool {
        let [cities, districts] = inputs;
        if self.inputs[1] != districts {
            return false;
        }
        // Most city edits change stocks or yields. Only this city's district
        // membership affects its masks when the districts themselves are unchanged.
        self.inputs[0] == cities
            || self
                .cities
                .get(city.index())
                .and_then(Option::as_ref)
                .map(|state| state.districts.as_slice())
                == game
                    .cities
                    .get(city)
                    .map(|state| state.districts.as_slice())
    }

    fn contains(
        &self,
        rules: &Ruleset,
        city: CityId,
        kind: BuildingKind,
        membership: BuildingMembership,
    ) -> bool {
        let Some(Some(masks)) = self.cities.get(city.index()) else {
            return false;
        };
        let mask = match membership {
            BuildingMembership::Installed => &masks.installed,
            BuildingMembership::Operating => &masks.operating,
        };
        (mask.contains(kind) == Some(true) && is_building(rules, kind, kind))
            || mask
                .ids()
                .any(|actual| actual != kind && is_building(rules, actual, kind))
    }
}

/// Operating districts by exact building kind, sampled at publication boundaries.
/// Rules queries choose which kinds to combine, so the index can serve any Ruleset.
#[derive(Debug, Default)]
pub(crate) struct OperatingBuildingDistricts {
    cities: BTreeMap<CityId, (PlayerId, Vec<DistrictId>)>,
    districts: BTreeMap<DistrictId, (PlayerId, u128)>,
    by_owner:
        BTreeMap<PlayerId, crate::rules::stock_kinds::KindMap<BuildingKind, BTreeSet<DistrictId>>>,
}

const _: () = assert!(BuildingKind::ALL.len() <= u128::BITS as usize);

impl OperatingBuildingDistricts {
    pub(crate) fn refresh(game: &mut Game) -> Vec<(PlayerId, BuildingKind)> {
        let city_changes = game.cities.take_building_changes();
        let district_changes = game.districts.take_building_changes();
        let previous = game.bookkeeping.operating_building_districts.as_ref();
        let (mut cities, mut districts) = match (previous, city_changes, district_changes) {
            (Some(_), Some(cities), Some(districts)) => (cities, districts),
            _ => (
                game.cities
                    .ids()
                    .chain(
                        previous
                            .into_iter()
                            .flat_map(|index| index.cities.keys().copied()),
                    )
                    .collect(),
                game.districts
                    .ids()
                    .chain(
                        previous
                            .into_iter()
                            .flat_map(|index| index.districts.keys().copied()),
                    )
                    .collect(),
            ),
        };
        if previous.is_some() && cities.is_empty() && districts.is_empty() {
            return Vec::new();
        }
        let mut index = game
            .bookkeeping
            .operating_building_districts
            .take()
            .unwrap_or_default();
        cities.sort_unstable();
        cities.dedup();
        for id in cities {
            let current = game.cities.get(id);
            let previous = index.cities.get(&id);
            if previous.map(|(owner, ids)| (*owner, ids.as_slice()))
                == current.map(|city| (city.owner, city.districts.as_slice()))
            {
                continue;
            }
            if let Some((_, ids)) = index.cities.remove(&id) {
                districts.extend(ids);
            }
            if let Some(city) = current
                && game
                    .players
                    .get(city.owner)
                    .is_some_and(|owner| owner.cities.contains(&id))
            {
                districts.extend_from_slice(&city.districts);
                index
                    .cities
                    .insert(id, (city.owner, city.districts.clone()));
            }
        }
        districts.sort_unstable();
        districts.dedup();
        let mut changed = Vec::new();
        for id in districts {
            let current = game.districts.get(id).and_then(|district| {
                if district.buildings.is_empty() {
                    return None;
                }
                let &(owner, ref ids) = index.cities.get(&district.city)?;
                if !ids.contains(&id) {
                    return None;
                }
                let kinds = district
                    .operating_buildings()
                    .fold(0_u128, |mask, kind| mask | 1 << kind.index());
                (kinds != 0).then_some((owner, kinds))
            });
            let previous = index.districts.get(&id).copied();
            if previous == current {
                continue;
            }
            if let Some((owner, kinds)) = previous {
                let kept = current
                    .filter(|&(other, _)| owner == other)
                    .map_or(0, |(_, kinds)| kinds);
                let buildings = index.by_owner.get_mut(&owner).expect("indexed owner");
                for kind in Self::kinds(kinds & !kept) {
                    buildings
                        .get_mut(kind)
                        .expect("indexed building")
                        .remove(&id);
                    changed.push((owner, kind));
                }
            }
            if let Some((owner, kinds)) = current {
                let kept = previous
                    .filter(|&(other, _)| owner == other)
                    .map_or(0, |(_, kinds)| kinds);
                let buildings = index.by_owner.entry(owner).or_default();
                for kind in Self::kinds(kinds & !kept) {
                    buildings.get_or_insert_with(kind, BTreeSet::new).insert(id);
                    changed.push((owner, kind));
                }
                index.districts.insert(id, (owner, kinds));
            } else {
                index.districts.remove(&id);
            }
        }
        game.bookkeeping.operating_building_districts = Some(index);
        changed
    }

    fn kinds(mut mask: u128) -> impl Iterator<Item = BuildingKind> {
        std::iter::from_fn(move || {
            if mask == 0 {
                return None;
            }
            let index = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            Some(BuildingKind::ALL[index])
        })
    }

    /// Count each district once even if it contains more than one requested kind.
    pub(crate) fn count(&self, owner: PlayerId, kinds: &[BuildingKind]) -> u32 {
        let Some(buildings) = self.by_owner.get(&owner) else {
            return 0;
        };
        let mut total = 0;
        for (index, &kind) in kinds.iter().enumerate() {
            let Some(districts) = buildings.get(kind) else {
                continue;
            };
            total += if total == 0 {
                districts.len()
            } else {
                districts
                    .iter()
                    .filter(|id| {
                        !kinds[..index].iter().any(|&kind| {
                            buildings
                                .get(kind)
                                .is_some_and(|previous| previous.contains(id))
                        })
                    })
                    .count()
            };
        }
        total as u32
    }

    pub(crate) fn districts<'a>(
        &'a self,
        owner: PlayerId,
        kinds: &'a [BuildingKind],
    ) -> impl Iterator<Item = DistrictId> + 'a {
        let buildings = self.by_owner.get(&owner);
        kinds.iter().flat_map(move |&kind| {
            buildings
                .and_then(|map| map.get(kind))
                .into_iter()
                .flatten()
                .copied()
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) enum DistrictMembership {
    /// All live district records, including sites under construction.
    Placed,
    Completed,
    Operating,
}

#[derive(Clone, Debug, Default)]
struct DistrictPlots {
    placed: Vec<PlotId>,
    completed: Vec<PlotId>,
    operating: Vec<PlotId>,
}

impl DistrictPlots {
    fn insert(&mut self, plot: PlotId, completed: bool, operating: bool) {
        self.placed.push(plot);
        if completed {
            self.completed.push(plot);
        }
        if operating {
            self.operating.push(plot);
        }
    }

    fn sort(&mut self) {
        for sites in [&mut self.placed, &mut self.completed, &mut self.operating] {
            sites.sort_unstable();
            sites.dedup();
        }
    }

    fn get(&self, membership: DistrictMembership) -> &[PlotId] {
        match membership {
            DistrictMembership::Placed => &self.placed,
            DistrictMembership::Completed => &self.completed,
            DistrictMembership::Operating => &self.operating,
        }
    }
}

type DistrictsByKind = BTreeMap<DistrictKind, DistrictPlots>;

#[derive(Debug)]
struct DistrictIndex {
    // Kind membership uses the DistrictStore. Plot::district provides the
    // direct occupancy lookup, and City::districts keeps city append order.
    by_kind: DistrictsByKind,
    by_owner: BTreeMap<PlayerId, DistrictsByKind>,
    regional_yield_sources: BTreeMap<PlayerId, Shared<Vec<RegionalYieldSource>>>,
    city_owners: BTreeMap<CityId, Option<PlayerId>>,
}

impl DistrictIndex {
    fn new(game: &Game) -> Self {
        let mut by_kind = DistrictsByKind::new();
        let mut by_owner = BTreeMap::<_, DistrictsByKind>::new();
        let mut regional_yield_sources = BTreeMap::<_, Vec<_>>::new();
        let mut city_owners = BTreeMap::new();
        for (_, district) in game.districts.iter() {
            let completed = district_completed(district);
            let operating = district_operational(district);
            by_kind
                .entry(district.kind)
                .or_default()
                .insert(district.plot, completed, operating);
            let owner = city_owners
                .entry(district.city)
                .or_insert_with(|| game.cities.get(district.city).map(|city| city.owner));
            if let Some(owner) = *owner {
                by_owner
                    .entry(owner)
                    .or_default()
                    .entry(district.kind)
                    .or_default()
                    .insert(district.plot, completed, operating);
                if let Some(source) = RegionalYieldSource::from_district(district) {
                    regional_yield_sources
                        .entry(owner)
                        .or_default()
                        .push(source);
                }
            }
        }
        for plots in by_kind
            .values_mut()
            .chain(by_owner.values_mut().flat_map(BTreeMap::values_mut))
        {
            plots.sort();
        }
        Self {
            by_kind,
            by_owner,
            regional_yield_sources: regional_yield_sources
                .into_iter()
                .map(|(owner, sources)| (owner, sources.into()))
                .collect(),
            city_owners,
        }
    }

    fn kinds(&self, owner: Option<PlayerId>) -> Option<&DistrictsByKind> {
        match owner {
            Some(owner) => self.by_owner.get(&owner),
            None => Some(&self.by_kind),
        }
    }
}

#[derive(Clone, Debug)]
struct DistrictIndexCache {
    districts: StoreRevision,
    cities: StoreRevision,
    index: Shared<DistrictIndex>,
}

impl DistrictIndexCache {
    fn new(game: &Game, districts: StoreRevision, cities: StoreRevision) -> Self {
        Self {
            districts,
            cities,
            index: DistrictIndex::new(game).into(),
        }
    }

    fn refresh(&mut self, game: &Game, districts: StoreRevision, cities: Option<StoreRevision>) {
        // Routine city yields and stock updates leave its owner unchanged.
        if self.districts != districts
            || (cities.is_some_and(|cities| self.cities != cities)
                && self
                    .index
                    .city_owners
                    .iter()
                    .any(|(&id, &owner)| owner != game.cities.get(id).map(|city| city.owner)))
        {
            *self = Self::new(
                game,
                districts,
                cities.unwrap_or_else(|| game.cities.revision()),
            );
        } else if let Some(cities) = cities {
            self.cities = cities;
        }
    }
}

#[derive(Clone, Debug)]
struct ConstructionPlotCache {
    inputs: ConstructionPlotInputs,
    cities: BTreeMap<CityId, Shared<ObservedConstructionPlots>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConstructionPlotInputs {
    cities: StoreRevision,
    players: StoreRevision,
    geometry: HexGeometry,
    plots: usize,
}

impl ConstructionPlotInputs {
    fn new(game: &Game) -> Option<Self> {
        Some(Self {
            cities: game.cities.revision(),
            players: game.players.revision(),
            geometry: HexGeometry::new(game.board.width, game.board.height, game.board.wrap_x)?,
            plots: game.board.plots.len(),
        })
    }
}

impl ConstructionPlotCache {
    fn new(inputs: ConstructionPlotInputs) -> Self {
        Self {
            inputs,
            cities: BTreeMap::new(),
        }
    }

    fn add(&mut self, game: &Game, city: CityId) -> Option<Shared<ObservedConstructionPlots>> {
        let data = game.cities.get(city)?;
        let actor = game.players.get(data.owner)?;
        Some(
            self.cities
                .entry(city)
                .or_insert_with(|| {
                    ObservedConstructionPlots::new(
                        self.inputs.plots,
                        self.inputs.geometry,
                        data,
                        actor,
                    )
                    .into()
                })
                .clone(),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CityWorkPlotsInputs {
    cities: StoreRevision,
    geometry: HexGeometry,
    plots: usize,
}

impl CityWorkPlotsInputs {
    fn new(game: &Game) -> Option<Self> {
        Some(Self {
            cities: game.cities.revision(),
            geometry: HexGeometry::new(game.board.width, game.board.height, game.board.wrap_x)?,
            plots: game.board.plots.len(),
        })
    }
}

#[derive(Clone, Debug)]
struct CityWorkPlots {
    inputs: CityWorkPlotsInputs,
    cities: BTreeMap<CityId, Shared<PlotBitmap>>,
}

impl CityWorkPlots {
    fn new(inputs: CityWorkPlotsInputs) -> Self {
        Self {
            inputs,
            cities: BTreeMap::new(),
        }
    }

    fn add(&mut self, city: CityId, state: &super::City) -> Shared<PlotBitmap> {
        let inputs = self.inputs;
        self.cities
            .entry(city)
            .or_insert_with(|| {
                let mut plots = PlotBitmap::new(inputs.plots);
                if state.plot.index() < inputs.plots {
                    for &plot in &state.territory {
                        if plot.index() < inputs.plots
                            && inputs
                                .geometry
                                .distance(state.plot, plot)
                                .is_some_and(|d| d <= 3)
                        {
                            plots.insert(plot);
                        }
                    }
                }
                plots.into()
            })
            .clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RiverBankInputs {
    revisions: [StoreRevision; 2],
    geometry: HexGeometry,
    plots: usize,
}

impl RiverBankInputs {
    fn new(board: &Board) -> Option<Self> {
        Some(Self {
            revisions: board.river_edge_revisions(),
            geometry: HexGeometry::new(board.width, board.height, board.wrap_x)?,
            plots: board.plots.len(),
        })
    }
}

#[derive(Debug)]
struct RiverBanks {
    inputs: RiverBankInputs,
    shared: PlotBitmap,
    border: PlotBitmap,
}

impl RiverBanks {
    fn new(board: &Board, inputs: RiverBankInputs) -> Self {
        let mut shared = PlotBitmap::new(inputs.plots);
        let mut border = PlotBitmap::new(inputs.plots);
        for &(a, b) in &board.river_edges {
            shared.insert(a);
            shared.insert(b);
        }
        for &edge in board.native_river_flags() {
            if edge.opposite_in(inputs.geometry).is_none() {
                border.insert(edge.owner);
            }
        }
        Self {
            inputs,
            shared,
            border,
        }
    }

    fn contains(&self, board: &Board, plot: PlotId) -> bool {
        self.shared.contains(plot).map_or_else(
            || board.has_river(plot),
            |shared| {
                shared
                    || self.border.contains(plot) == Some(true)
                        && board
                            .get(plot)
                            .is_some_and(|tile| !crate::query::is_water(tile))
            },
        )
    }
}

#[derive(Debug, Default)]
pub struct GameBookkeeping {
    buildings: RwLock<Option<Shared<BuildingMasks>>>,
    pub(super) operating_building_districts: Option<OperatingBuildingDistricts>,
    districts: RwLock<Option<DistrictIndexCache>>,
    construction_plots: RwLock<Option<ConstructionPlotCache>>,
    city_work_plots: RwLock<Option<CityWorkPlots>>,
    river_banks: RwLock<Option<Shared<RiverBanks>>>,
    pub(crate) observed_plots: PlotBitmap,
    pub(crate) short_sight: Option<crate::visibility::ShortFootprints>,
    pub(crate) sight_coverage: crate::visibility::SightCoverage,
    pub(crate) sight_sites: Option<Box<crate::visibility::intelligence::Sites>>,
}

impl Clone for GameBookkeeping {
    fn clone(&self) -> Self {
        Self {
            buildings: RwLock::new(self.buildings.read().unwrap().clone()),
            operating_building_districts: None,
            districts: RwLock::new(self.districts.read().unwrap().clone()),
            construction_plots: RwLock::new(self.construction_plots.read().unwrap().clone()),
            city_work_plots: RwLock::new(self.city_work_plots.read().unwrap().clone()),
            river_banks: RwLock::new(self.river_banks.read().unwrap().clone()),
            observed_plots: PlotBitmap::default(),
            short_sight: None,
            sight_coverage: Default::default(),
            sight_sites: None,
        }
    }
}

impl GameBookkeeping {
    pub(super) fn rebuild(game: &mut Game) {
        let buildings = BuildingMasks::new(game, BuildingMasks::inputs(game));
        *game.bookkeeping.buildings.get_mut().unwrap() = Some(buildings.into());
        *game.bookkeeping.districts.get_mut().unwrap() = Some(DistrictIndexCache::new(
            game,
            game.districts.revision(),
            game.cities.revision(),
        ));
        *game.bookkeeping.construction_plots.get_mut().unwrap() = ConstructionPlotInputs::new(game)
            .map(|inputs| {
                let mut construction = ConstructionPlotCache::new(inputs);
                for city in game.cities.ids() {
                    construction.add(game, city);
                }
                construction
            });
        *game.bookkeeping.river_banks.get_mut().unwrap() = RiverBankInputs::new(&game.board)
            .map(|inputs| RiverBanks::new(&game.board, inputs).into());
        *game.bookkeeping.city_work_plots.get_mut().unwrap() =
            CityWorkPlotsInputs::new(game).map(|inputs| {
                let mut plots = CityWorkPlots::new(inputs);
                for (city, state) in game.cities.iter() {
                    plots.add(city, state);
                }
                plots
            });
        game.bookkeeping
            .observed_plots
            .resize(game.board.plots.len());
    }

    /// Claims within work range. Callers still check current plot ownership and use.
    pub(crate) fn city_work_plots(
        &self,
        game: &Game,
        city: CityId,
        state: &super::City,
    ) -> Option<Shared<PlotBitmap>> {
        let inputs = CityWorkPlotsInputs::new(game)?;
        let current = self.city_work_plots.read().unwrap();
        if let Some(plots) = current
            .as_ref()
            .filter(|cache| cache.inputs == inputs)
            .and_then(|cache| cache.cities.get(&city))
        {
            return Some(plots.clone());
        }
        drop(current);
        let mut current = self.city_work_plots.write().unwrap();
        let cache = current.get_or_insert_with(|| CityWorkPlots::new(inputs));
        if cache.inputs != inputs {
            *cache = CityWorkPlots::new(inputs);
        }
        Some(cache.add(city, state))
    }

    pub(super) fn plot_has_river(&self, board: &Board, plot: PlotId) -> bool {
        let Some(inputs) = RiverBankInputs::new(board) else {
            return board.has_river(plot);
        };
        let current = self.river_banks.read().unwrap();
        if let Some(banks) = current.as_ref().filter(|banks| banks.inputs == inputs) {
            return banks.contains(board, plot);
        }
        drop(current);
        let mut current = self.river_banks.write().unwrap();
        let banks = current.get_or_insert_with(|| RiverBanks::new(board, inputs).into());
        if banks.inputs != inputs {
            *banks = RiverBanks::new(board, inputs).into();
        }
        banks.contains(board, plot)
    }

    pub(crate) fn construction_plots(
        &self,
        game: &Game,
        city: CityId,
    ) -> Option<Shared<ObservedConstructionPlots>> {
        let inputs = ConstructionPlotInputs::new(game)?;
        let current = self.construction_plots.read().unwrap();
        if let Some(plots) = current
            .as_ref()
            .filter(|cache| cache.inputs == inputs)
            .and_then(|cache| cache.cities.get(&city))
        {
            return Some(plots.clone());
        }
        drop(current);
        let mut current = self.construction_plots.write().unwrap();
        let cache = current.get_or_insert_with(|| ConstructionPlotCache::new(inputs));
        if cache.inputs != inputs {
            *cache = ConstructionPlotCache::new(inputs);
        }
        cache.add(game, city)
    }

    pub(super) fn contains_building(
        &self,
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        kind: BuildingKind,
        membership: BuildingMembership,
    ) -> bool {
        let inputs = BuildingMasks::inputs(game);
        let current = self.buildings.read().unwrap();
        if let Some(buildings) = current
            .as_ref()
            .filter(|masks| masks.matches_inputs(game, city, inputs))
        {
            return buildings.contains(rules, city, kind, membership);
        }
        drop(current);
        let mut current = self.buildings.write().unwrap();
        let buildings = current.get_or_insert_with(|| BuildingMasks::new(game, inputs).into());
        if !buildings.matches_inputs(game, city, inputs) {
            *buildings = BuildingMasks::new(game, inputs).into();
        }
        buildings.contains(rules, city, kind, membership)
    }

    fn with_districts<T>(
        &self,
        game: &Game,
        owner: Option<PlayerId>,
        query: impl FnOnce(&DistrictIndex) -> T,
    ) -> T {
        let districts = game.districts.revision();
        let cities = owner.map(|_| game.cities.revision());
        let current = self.districts.read().unwrap();
        if let Some(cache) = current.as_ref().filter(|cache| {
            cache.districts == districts && cities.is_none_or(|revision| cache.cities == revision)
        }) {
            return query(&cache.index);
        }
        drop(current);
        let mut current = self.districts.write().unwrap();
        let cache = current.get_or_insert_with(|| {
            DistrictIndexCache::new(
                game,
                districts,
                cities.unwrap_or_else(|| game.cities.revision()),
            )
        });
        cache.refresh(game, districts, cities);
        query(&cache.index)
    }

    pub(crate) fn any_district_plot(
        &self,
        game: &Game,
        owner: Option<PlayerId>,
        kind: DistrictKind,
        membership: DistrictMembership,
        matches: impl FnMut(PlotId) -> bool,
    ) -> bool {
        self.with_districts(game, owner, |index| {
            index
                .kinds(owner)
                .and_then(|kinds| kinds.get(&kind))
                .is_some_and(|plots| plots.get(membership).iter().copied().any(matches))
        })
    }

    pub(crate) fn any_matching_district_plot(
        &self,
        game: &Game,
        owner: Option<PlayerId>,
        membership: DistrictMembership,
        mut kind_matches: impl FnMut(DistrictKind) -> bool,
        mut plot_matches: impl FnMut(PlotId) -> bool,
    ) -> bool {
        self.with_districts(game, owner, |index| {
            index.kinds(owner).is_some_and(|kinds| {
                kinds.iter().any(|(&kind, plots)| {
                    let plots = plots.get(membership);
                    !plots.is_empty()
                        && kind_matches(kind)
                        && plots.iter().copied().any(&mut plot_matches)
                })
            })
        })
    }

    pub(crate) fn regional_yield_sources(
        &self,
        game: &Game,
        owner: PlayerId,
    ) -> Option<Shared<Vec<RegionalYieldSource>>> {
        self.with_districts(game, Some(owner), |index| {
            index.regional_yield_sources.get(&owner).cloned()
        })
    }
}

pub(crate) type UnitsByPlot = BTreeMap<PlotId, Shared<Vec<UnitId>>>;

/// A bit for each occupied neighbor in geometry order. Multiple residents of
/// the same source plot share the bit. Unit eligibility is evaluated by movement.
#[derive(Clone, Debug)]
struct NearbyUnitSources {
    geometry: HexGeometry,
    masks: Shared<Vec<u8>>,
}

impl NearbyUnitSources {
    fn new(geometry: HexGeometry, plots: &UnitsByPlot) -> Self {
        let mut sources = Self {
            geometry,
            masks: vec![0; geometry.plot_count()].into(),
        };
        for &source in plots.keys() {
            sources.set(source, true);
        }
        sources
    }

    fn set(&mut self, source: PlotId, occupied: bool) {
        let mut nearby = [PlotId(0); 6];
        let mut reverse = [PlotId(0); 6];
        let masks = self.masks.as_mut_slice();
        for &target in self.geometry.neighbors_into(source, &mut nearby) {
            let index = self
                .geometry
                .neighbors_into(target, &mut reverse)
                .iter()
                .position(|&plot| plot == source)
                .expect("adjacent plots must be reciprocal");
            let mask = &mut masks[target.index()];
            let bit = 1 << index;
            if occupied {
                *mask |= bit;
            } else {
                *mask &= !bit;
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
struct PresenceIndex {
    plots: Shared<UnitsByPlot>,
    nearby: Option<NearbyUnitSources>,
    kind_edits: bool,
}

impl PresenceIndex {
    fn insert(&mut self, id: UnitId, plot: PlotId) {
        let ids = self.plots.entry(plot).or_default();
        if let Err(index) = ids.binary_search(&id) {
            if ids.is_empty()
                && let Some(nearby) = &mut self.nearby
            {
                nearby.set(plot, true);
            }
            ids.insert(index, id);
        }
    }

    fn remove(&mut self, id: UnitId, plot: PlotId) {
        if let Some(ids) = self.plots.get_mut(&plot)
            && let Ok(index) = ids.binary_search(&id)
        {
            ids.remove(index);
            if ids.is_empty() {
                self.plots.remove(&plot);
                if let Some(nearby) = &mut self.nearby {
                    nearby.set(plot, false);
                }
            }
        }
    }
}

/// Placed unit IDs in stable ID order. The index is derived from the unit store.
#[derive(Clone, Debug, Default)]
pub(super) struct UnitPresence {
    index: PresenceIndex,
    // Raw mutable borrows can move or retype units after returning from UnitStore.
    // Reconcile the touched IDs before their plot or registered-kind lookup.
    pending: Vec<(UnitId, PlotId)>,
    refreshed: OnceLock<PresenceIndex>,
}

impl UnitPresence {
    pub(super) fn record_mutable_borrow(&mut self, id: UnitId, previous_plot: PlotId) {
        self.adopt_refreshed();
        self.pending.push((id, previous_plot));
    }

    pub(super) fn adopt_refreshed(&mut self) {
        if let Some(index) = self.refreshed.take() {
            self.index = index;
            self.pending.clear();
        }
    }

    fn repair(&self, current: impl Fn(UnitId) -> (PlotId, bool)) -> PresenceIndex {
        let mut index = self.index.clone();
        for &(id, before) in &self.pending {
            let (after, kind_edited) = current(id);
            index.kind_edits |= kind_edited;
            if before != after {
                index.remove(id, before);
                index.insert(id, after);
            }
        }
        index
    }

    pub(super) fn synchronize(&mut self, current: impl Fn(UnitId) -> (PlotId, bool)) -> bool {
        self.adopt_refreshed();
        if !self.pending.is_empty() {
            self.index = self.repair(current);
            self.pending.clear();
        }
        self.index.kind_edits
    }

    pub(super) fn clear_kind_edits(&mut self) {
        self.index.kind_edits = false;
    }

    pub(super) fn rebuild_nearby(&mut self, geometry: HexGeometry) {
        self.index.nearby = Some(NearbyUnitSources::new(geometry, &self.index.plots));
    }

    fn index(&self, units: &UnitStore) -> &PresenceIndex {
        if self.pending.is_empty() {
            &self.index
        } else {
            self.refreshed
                .get_or_init(|| self.repair(|id| units.store.get(id).unwrap().plot_and_kind_edit()))
        }
    }

    pub(super) fn has_kind_edits(&self, units: &UnitStore) -> bool {
        self.index(units).kind_edits
    }

    pub(super) fn plots(&self, units: &UnitStore) -> &UnitsByPlot {
        &self.index(units).plots
    }

    pub(super) fn adjacent_occupied_mask(
        &self,
        units: &UnitStore,
        geometry: HexGeometry,
        plot: PlotId,
    ) -> u8 {
        // An authored game may replace the board or construct a standalone store.
        // In either case movement can still use its ordinary per-plot index.
        self.index(units)
            .nearby
            .as_ref()
            .filter(|index| index.geometry == geometry)
            .map_or(u8::MAX, |index| {
                index.masks.get(plot.index()).copied().unwrap_or(0)
            })
    }

    pub(super) fn insert(&mut self, id: UnitId, plot: PlotId) {
        self.index.insert(id, plot);
    }

    pub(super) fn remove(&mut self, id: UnitId, plot: PlotId) {
        self.index.remove(id, plot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{City, District, PlayerId, Unit, UnplacedUnit, UnplacedUnitReadiness},
        ordinary_content::has_building,
        production::ConstructionStatus,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn plot_bitmap_distinguishes_unset_and_out_of_bounds_plots() {
        let mut bits = PlotBitmap::new(65);
        assert_eq!(bits.insert(PlotId(63)), Some(true));
        assert_eq!(bits.insert(PlotId(64)), Some(true));
        assert_eq!(bits.insert(PlotId(64)), Some(false));
        assert_eq!(bits.contains(PlotId(62)), Some(false));
        assert_eq!(bits.contains(PlotId(63)), Some(true));
        assert_eq!(bits.contains(PlotId(64)), Some(true));
        assert_eq!(bits.contains(PlotId(65)), None);
        assert_eq!(bits.insert(PlotId(u32::MAX)), None);
        bits.resize(64);
        bits.resize(65);
        assert_eq!(bits.contains(PlotId(63)), Some(true));
        assert_eq!(bits.contains(PlotId(64)), Some(false));
        bits.clear();
        assert_eq!(bits.contains(PlotId(63)), Some(false));
        assert_eq!(bits.contains(PlotId(64)), Some(false));
    }

    #[test]
    fn city_work_plots_follow_claims_owner_geometry_and_loads() {
        use crate::{model::Plot, query::workable_plots};

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let owner = game.active_player;
        game.board = Board::new(8, 3, false, Plot::default());
        let [center, near, far, seam, next] = [0, 2, 4, 7, 8].map(PlotId);
        let city = game.cities.insert(City {
            owner,
            plot: center,
            territory: [center, near, far, seam, PlotId(u32::MAX)]
                .into_iter()
                .collect(),
            ..City::default()
        });
        for plot in [center, near, far, seam, next] {
            game.board.plots[plot.index()].owner = Some(owner);
        }
        assert_eq!(workable_plots(&game, city), [center, near]);

        let mut branch = game.clone();
        branch.board.wrap_x = true;
        assert_eq!(workable_plots(&branch, city), [center, near, seam]);
        branch.board.plots[near.index()].owner = None;
        assert_eq!(workable_plots(&branch, city), [center, seam]);
        let state = branch.cities.get_mut(city).unwrap();
        state.territory.remove(&seam);
        state.territory.insert(next);
        assert_eq!(workable_plots(&branch, city), [center, next]);
        assert_eq!(workable_plots(&game, city), [center, near]);

        let saved = serde_json::to_value(&branch).unwrap();
        assert!(saved.get("bookkeeping").is_none());
        let mut loaded: Game = serde_json::from_value(saved.clone()).unwrap();
        assert!(
            loaded
                .bookkeeping
                .city_work_plots
                .read()
                .unwrap()
                .as_ref()
                .unwrap()
                .cities
                .contains_key(&city)
        );
        assert_eq!(workable_plots(&loaded, city), [center, next]);
        assert_eq!(serde_json::to_value(&loaded).unwrap(), saved);
        loaded.cities.remove(city);
        assert!(workable_plots(&loaded, city).is_empty());
    }

    #[test]
    fn river_bank_masks_follow_raw_edits_clones_and_loads() {
        use crate::{
            hex::{OwnedRiverEdge, RiverFlow, RiverSide},
            ids::RiverId,
            model::{Plot, Terrain},
        };

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(5, 3, false, Plot::default());
        let (a, b, c, border) = (PlotId(0), PlotId(1), PlotId(2), PlotId(4));
        assert!(!game.plot_has_river(a));
        assert!(game.board.set_river(a, b, true));
        assert!(game.plot_has_river(a));
        assert!(game.plot_has_river(b));
        assert!(!game.plot_has_river(c));

        let mut branch = game.clone();
        // Fixtures can edit physical edges directly without refreshing Plot::river.
        branch.board.river_edges.remove(&(a, b));
        branch.board.river_edges.insert((b, c));
        assert!(!branch.plot_has_river(a));
        assert!(branch.plot_has_river(b));
        assert!(branch.plot_has_river(c));
        assert!(game.plot_has_river(a));
        assert!(!game.plot_has_river(c));

        let edge = OwnedRiverEdge {
            owner: border,
            side: RiverSide::East,
        };
        branch
            .board
            .register_native_river_edge(edge, RiverFlow::North, RiverId(0));
        assert!(branch.plot_has_river(border));
        branch.board.plots[border.index()].terrain = Terrain::Coast;
        assert!(!branch.plot_has_river(border));
        branch.board.get_mut(border).unwrap().terrain = Terrain::Grassland;
        assert!(branch.plot_has_river(border));
        branch.board.wrap_x = true;
        assert!(!branch.plot_has_river(border));
        branch.board.wrap_x = false;
        assert!(branch.plot_has_river(border));

        let saved = serde_json::to_value(&branch).unwrap();
        assert_eq!(saved["board"]["river_edges"], serde_json::json!([[1, 2]]));
        assert!(saved["board"].get("native_river_revision").is_none());
        assert!(saved.get("bookkeeping").is_none());
        let mut loaded: Game = serde_json::from_value(saved.clone()).unwrap();
        assert!(loaded.bookkeeping.river_banks.read().unwrap().is_some());
        assert_eq!(serde_json::to_value(&loaded).unwrap(), saved);
        for plot in loaded.board.ids() {
            assert_eq!(loaded.plot_has_river(plot), loaded.board.has_river(plot));
        }
        loaded.board.clear_native_river_flags_at(border);
        assert!(!loaded.plot_has_river(border));
        assert!(loaded.plot_has_river(b));
        loaded.board.clear_rivers();
        assert!(!loaded.plot_has_river(b));
    }

    #[test]
    fn city_building_masks_follow_membership_damage_and_snapshot_rebuild() {
        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let city = game.cities.insert(City::default());
        let district = game.districts.insert(District {
            city,
            buildings: [BuildingKind::Sukiennice].into_iter().collect(),
            construction: ConstructionStatus::Placed,
            ..Default::default()
        });
        let stock_market =
            |rules: &Ruleset, game: &Game| has_building(rules, game, city, BuildingKind::Market);
        let installed_market = |rules: &Ruleset, game: &Game| {
            game.city_has_installed_building(rules, city, BuildingKind::Market)
        };

        assert!(!installed_market(&rules, &game));
        game.cities.get_mut(city).unwrap().districts.push(district);
        assert!(installed_market(&rules, &game));
        assert!(!stock_market(&rules, &game));
        let before = game.bookkeeping.buildings.read().unwrap().clone().unwrap();
        game.cities.get_mut(city).unwrap().hp = 100;
        assert!(installed_market(&rules, &game));
        let after = game.bookkeeping.buildings.read().unwrap().clone().unwrap();
        assert!(std::ptr::eq(&*before, &*after));

        let mut branch = game.clone();
        branch.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
        assert!(stock_market(&rules, &branch));
        assert!(!stock_market(&rules, &game));
        let live = branch.districts.get_mut(district).unwrap();
        live.buildings.set_pillaged(BuildingKind::Sukiennice, true);
        assert!(!stock_market(&rules, &branch));
        let live = branch.districts.get_mut(district).unwrap();
        live.buildings.set_pillaged(BuildingKind::Sukiennice, false);
        live.set_pillaged(true);
        assert!(!stock_market(&rules, &branch));
        assert!(installed_market(&rules, &branch));
        branch
            .districts
            .get_mut(district)
            .unwrap()
            .set_pillaged(false);

        let saved = serde_json::to_string(&branch).unwrap();
        assert!(!saved.contains("\"bookkeeping\"") && !saved.contains("\"revision\""));
        let mut restored: Game = serde_json::from_str(&saved).unwrap();
        assert_eq!(serde_json::to_string(&restored).unwrap(), saved);
        assert!(stock_market(&rules, &restored));
        rules
            .unique_content
            .buildings
            .remove(BuildingKind::Sukiennice);
        assert!(!stock_market(&rules, &restored));
        assert!(has_building(
            &rules,
            &restored,
            city,
            BuildingKind::Sukiennice
        ));
        restored.districts = Default::default();
        assert!(!has_building(
            &rules,
            &restored,
            city,
            BuildingKind::Sukiennice
        ));
    }

    #[test]
    fn district_plot_membership_tracks_construction_damage_capture_and_load() {
        use DistrictKind::{HolySite, Lavra};
        use DistrictMembership::{Completed, Operating, Placed};

        let mut game = new_game(&Ruleset::stock(), GameConfig::default()).unwrap();
        let a = PlayerId(0);
        let b = PlayerId(1);
        let city = game.cities.insert(City {
            owner: a,
            ..Default::default()
        });
        let first_plot = PlotId(10);
        let second_plot = PlotId(20);
        let placed = game.insert_district(District {
            city,
            kind: Lavra,
            plot: second_plot,
            construction: ConstructionStatus::Placed,
            ..Default::default()
        });
        let completed = game.insert_district(District {
            city,
            kind: Lavra,
            plot: first_plot,
            pillaged: true,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts = vec![placed, completed];
        game.board.get_mut(first_plot).unwrap().district = Some(completed);
        game.board.get_mut(second_plot).unwrap().district = Some(placed);

        let plots = |game: &Game, owner, kind, membership| {
            let mut sites = Vec::new();
            assert!(
                !game
                    .bookkeeping
                    .any_district_plot(game, owner, kind, membership, |plot| {
                        sites.push(plot);
                        false
                    })
            );
            sites
        };
        assert_eq!(
            plots(&game, Some(a), Lavra, Placed),
            [first_plot, second_plot]
        );
        assert_eq!(plots(&game, None, Lavra, Completed), [first_plot]);
        assert!(plots(&game, Some(a), Lavra, Operating).is_empty());
        assert!(plots(&game, None, HolySite, Placed).is_empty());

        let mut branch = game.clone();
        branch.districts.get_mut(placed).unwrap().construction = ConstructionStatus::Complete;
        branch
            .districts
            .get_mut(completed)
            .unwrap()
            .set_pillaged(false);
        assert_eq!(
            plots(&branch, Some(a), Lavra, Operating),
            [first_plot, second_plot]
        );
        assert!(plots(&game, Some(a), Lavra, Operating).is_empty());

        let before = branch
            .bookkeeping
            .districts
            .read()
            .unwrap()
            .clone()
            .unwrap();
        branch.cities.get_mut(city).unwrap().hp = 100;
        assert_eq!(
            plots(&branch, Some(a), Lavra, Operating),
            [first_plot, second_plot]
        );
        let after = branch
            .bookkeeping
            .districts
            .read()
            .unwrap()
            .clone()
            .unwrap();
        assert!(std::ptr::eq(&*before.index, &*after.index));

        let sites = branch.release_city_district_slots(city);
        branch.cities.get_mut(city).unwrap().owner = b;
        branch.restore_city_district_slots(city, sites);
        assert_eq!(
            plots(&branch, None, Lavra, Operating),
            [first_plot, second_plot]
        );
        assert!(plots(&branch, Some(a), Lavra, Placed).is_empty());
        assert_eq!(
            plots(&branch, Some(b), Lavra, Operating),
            [first_plot, second_plot]
        );
        branch.districts.get_mut(completed).unwrap().kind = HolySite;
        assert_eq!(plots(&branch, None, HolySite, Operating), [first_plot]);
        assert_eq!(plots(&branch, Some(b), Lavra, Operating), [second_plot]);
        branch.remove_district(placed).unwrap();
        branch
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .retain(|&id| id != placed);
        branch.board.get_mut(second_plot).unwrap().district = None;
        assert!(plots(&branch, Some(b), Lavra, Placed).is_empty());

        let saved = serde_json::to_string(&branch).unwrap();
        assert!(!saved.contains("\"bookkeeping\""));
        let mut restored: Game = serde_json::from_str(&saved).unwrap();
        assert_eq!(serde_json::to_string(&restored).unwrap(), saved);
        assert_eq!(plots(&restored, Some(b), HolySite, Operating), [first_plot]);
        restored.cities.remove(city).unwrap();
        assert!(plots(&restored, Some(b), HolySite, Operating).is_empty());
        assert_eq!(plots(&restored, None, HolySite, Operating), [first_plot]);
        restored.districts = Default::default();
        assert!(plots(&restored, None, HolySite, Placed).is_empty());
    }

    #[test]
    fn nearby_unit_sources_track_overlapping_placements_and_rebuild_on_load() {
        let mut game = new_game(&Ruleset::stock(), GameConfig::default()).unwrap();
        game.board = Board::new(2, 3, true, Default::default());
        game.units = UnitStore::new();
        game.rebuild_bookkeeping();
        let geometry = game.board.geometry();
        let [first, second, third, opposite] = [0, 1, 2, 5].map(PlotId);
        let add = |game: &mut Game, plot| {
            game.units.insert(Unit {
                plot,
                ..Default::default()
            })
        };
        let a = add(&mut game, first);
        let b = add(&mut game, first);
        let c = add(&mut game, second);
        let verify =
            |game: &Game| {
                for plot in game.board.ids() {
                    let expected = geometry.neighbors(plot).iter().enumerate().fold(
                        0,
                        |mask, (index, source)| {
                            let occupied = game.units.iter().any(|(_, unit)| unit.plot == *source);
                            mask | (u8::from(occupied) << index)
                        },
                    );
                    assert_eq!(game.units.adjacent_occupied_mask(geometry, plot), expected);
                }
            };
        verify(&game);

        let mut branch = game.clone();
        branch.units.remove(a).unwrap();
        verify(&branch);
        branch.units.get_mut(b).unwrap().plot = third;
        branch.units.get_mut(b).unwrap().plot = opposite;
        branch.units.relocate(c, third).unwrap();
        verify(&branch);
        branch.units.remove(c).unwrap();
        verify(&branch);
        verify(&game);

        let saved = serde_json::to_string(&branch).unwrap();
        assert!(!saved.contains("\"nearby\""));
        let restored: Game = serde_json::from_str(&saved).unwrap();
        verify(&restored);
        assert_eq!(serde_json::to_string(&restored).unwrap(), saved);

        branch.board.wrap_x = false;
        assert_eq!(
            branch
                .units
                .adjacent_occupied_mask(branch.board.geometry(), first),
            u8::MAX
        );
    }

    #[test]
    fn unit_presence_tracks_public_edits_and_structural_changes_and_survives_load() {
        let mut units = UnitStore::new();
        let [first, second, third] = [10, 20, 30].map(PlotId);
        let a = units.insert(Unit {
            plot: first,
            ..Default::default()
        });
        let b = units.insert(Unit {
            plot: first,
            ..Default::default()
        });
        let reserved = units.insert_unplaced(UnplacedUnit {
            owner: PlayerId(0),
            ..Default::default()
        });
        let ids_at =
            |units: &UnitStore, plot| units.units_at(plot).map(|(id, _)| id).collect::<Vec<_>>();

        assert_eq!(ids_at(&units, first), [a, b]);
        units.get_mut(a).unwrap().plot = second;
        units.get_mut(a).unwrap().plot = third;
        units.get_mut(b).unwrap().plot = second;
        assert!(ids_at(&units, first).is_empty());
        assert_eq!(ids_at(&units, second), [b]);
        assert_eq!(ids_at(&units, third), [a]);

        let mut fork = units.clone();
        let mut both = fork.iter_mut();
        let (_, a_mut) = both.next().unwrap();
        let (_, b_mut) = both.next().unwrap();
        a_mut.plot = first;
        b_mut.plot = first;
        drop(both);
        assert_eq!(ids_at(&fork, first), [a, b]);
        assert_eq!(ids_at(&units, second), [b]);

        units.relocate(b, third).unwrap();
        units.place_unplaced_aircraft(
            reserved,
            third,
            UnplacedUnitReadiness {
                movement: crate::MovementPoints::ZERO,
                attacks_remaining: 0,
            },
        );
        assert_eq!(ids_at(&units, third), [a, b, reserved]);
        assert_eq!(units.ids_at_plot_in_entry_order(third), [a, b, reserved]);
        units.place(a, third).unwrap();
        assert_eq!(units.ids_at_plot_in_entry_order(third), [b, reserved, a]);
        units.remove(b).unwrap();
        let saved = serde_json::to_value(&units).unwrap();
        assert!(saved.get("presence").is_none());
        let restored: UnitStore = serde_json::from_value(saved).unwrap();
        assert_eq!(ids_at(&restored, third), [a, reserved]);
        assert_eq!(restored.ids_at_plot_in_entry_order(third), [reserved, a]);
    }
}
