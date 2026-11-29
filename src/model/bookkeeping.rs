use super::{
    BuildingKind, CityId, DistrictId, DistrictKind, Game, Id, PlayerId, PlotId, UnitId,
    UnitPlotRoster, UnitStore, shared::Shared,
};
use crate::{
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
    has_torres_del_paine: bool,
    yield_sources: RwLock<Option<Shared<NaturalWonderYieldSources>>>,
}

impl NaturalWonderOccupancy {
    pub(crate) fn new(wonders: &BTreeMap<WonderId, WonderInstance>) -> Self {
        let mut plots = Vec::new();
        for (&id, wonder) in wonders {
            plots.extend(wonder.tiles.iter().map(|&plot| (plot, (id, wonder.kind))));
        }
        // Point lookups use the first WonderId, while adjacency uses every footprint.
        plots.sort_unstable_by_key(|&(plot, (id, _))| (plot, id));
        let has_torres_del_paine = plots
            .iter()
            .any(|&(_, (_, kind))| kind == NaturalWonder::TorresDelPaine);
        Self {
            plots: plots.into_boxed_slice(),
            has_torres_del_paine,
            yield_sources: RwLock::default(),
        }
    }

    pub(crate) fn at(&self, plot: PlotId) -> Option<(WonderId, NaturalWonder)> {
        let mut index = self.plots.binary_search_by_key(&plot, |site| site.0).ok()?;
        while index > 0 && self.plots[index - 1].0 == plot {
            index -= 1;
        }
        Some(self.plots[index].1)
    }

    // Some generation passes historically replaced earlier kinds on an overlapping plot.
    pub(crate) fn last_at(&self, plot: PlotId) -> Option<(WonderId, NaturalWonder)> {
        let end = self.plots.partition_point(|site| site.0 <= plot);
        let &(id, wonder) = self.plots.get(end.checked_sub(1)?)?;
        (id == plot).then_some(wonder)
    }

    pub(crate) fn torres_del_paine_plots(&self) -> impl Iterator<Item = PlotId> + '_ {
        let plots = if self.has_torres_del_paine {
            &self.plots[..]
        } else {
            &[]
        };
        plots.iter().filter_map(|&(plot, (_, kind))| {
            (kind == NaturalWonder::TorresDelPaine).then_some(plot)
        })
    }

    pub(crate) fn yield_sources(&self, board: &Board) -> Shared<NaturalWonderYieldSources> {
        // Board geometry is publicly mutable and an occupancy can be shared by clones.
        let geometry = (board.width, board.height, board.wrap_x, board.plots.len());
        let sources = self.yield_sources.read().unwrap();
        if let Some(sources) = sources
            .as_ref()
            .filter(|sources| sources.geometry == geometry)
        {
            return sources.clone();
        }
        drop(sources);
        let mut sources = self.yield_sources.write().unwrap();
        let current = sources.get_or_insert_with(|| self.collect_yield_sources(board, geometry));
        if current.geometry != geometry {
            *current = self.collect_yield_sources(board, geometry);
        }
        current.clone()
    }

    fn collect_yield_sources(
        &self,
        board: &Board,
        geometry: (u32, u32, bool, usize),
    ) -> Shared<NaturalWonderYieldSources> {
        use crate::{geography::definition, yields::Yields};

        let mut effects = Vec::new();
        let mut neighbors = [PlotId(0); 6];
        for &(site, (id, kind)) in &self.plots {
            effects.push((site, id, kind, true));
            if kind == NaturalWonder::TorresDelPaine
                || definition(kind).adjacent_yields != Yields::ZERO
            {
                // Keep every emitted edge, including aliases on a narrow wrapped board.
                effects.extend(
                    board
                        .neighbors_into(site, &mut neighbors)
                        .iter()
                        .map(|&plot| (plot, id, kind, false)),
                );
            }
        }
        effects.sort_unstable_by_key(|&(plot, id, _, _)| (plot, id));
        let mut plots = Vec::new();
        let mut adjacent = Vec::new();
        for effects in effects.chunk_by(|a, b| a.0 == b.0) {
            let start = adjacent.len();
            let mut on_site = None;
            for instance in effects.chunk_by(|a, b| a.1 == b.1) {
                let (_, id, kind, _) = instance[0];
                if instance.iter().any(|&(_, _, _, on_site)| on_site) {
                    on_site.get_or_insert((id, kind));
                } else {
                    adjacent.push((id, kind, instance.len()));
                }
            }
            plots.push((effects[0].0, on_site, start..adjacent.len()));
        }
        let overflow_start = plots.partition_point(|&(plot, _, _)| plot.0 < WONDER_DIRECTORY_PLOTS);
        let mut pages = Vec::<PlotWonderPage>::new();
        for (index, &(plot, _, _)) in plots[..overflow_start].iter().enumerate() {
            let page = (plot.0 / u64::BITS) as usize;
            if pages.len() <= page {
                pages.resize_with(page + 1, PlotWonderPage::default);
            }
            let page = &mut pages[page];
            if page.occupied == 0 {
                page.first = index;
            }
            page.occupied |= 1 << (plot.0 % u64::BITS);
        }
        NaturalWonderYieldSources {
            geometry,
            pages: pages.into_boxed_slice(),
            overflow_start,
            plots: plots.into_boxed_slice(),
            adjacent: adjacent.into_boxed_slice(),
        }
        .into()
    }
}

// The directory covers stock board IDs. Larger IDs still use the sparse rows.
const WONDER_DIRECTORY_PLOTS: u32 = 8192;

#[derive(Debug, Default)]
struct PlotWonderPage {
    occupied: u64,
    first: usize,
}

type PlotWonderSources = (
    PlotId,
    Option<(WonderId, NaturalWonder)>,
    std::ops::Range<usize>,
);

/// Geometry-dependent incidences shared by city yield and border queries.
#[derive(Debug)]
pub(crate) struct NaturalWonderYieldSources {
    geometry: (u32, u32, bool, usize),
    pages: Box<[PlotWonderPage]>,
    overflow_start: usize,
    plots: Box<[PlotWonderSources]>,
    adjacent: Box<[(WonderId, NaturalWonder, usize)]>,
}

impl NaturalWonderYieldSources {
    #[inline]
    fn plot(&self, plot: PlotId) -> Option<&PlotWonderSources> {
        if plot.0 >= WONDER_DIRECTORY_PLOTS {
            let overflow = &self.plots[self.overflow_start..];
            let index = overflow.binary_search_by_key(&plot, |site| site.0).ok()?;
            return Some(&overflow[index]);
        }
        let page = self.pages.get((plot.0 / u64::BITS) as usize)?;
        let bit = 1 << (plot.0 % u64::BITS);
        if page.occupied & bit == 0 {
            return None;
        }
        let rank = (page.occupied & (bit - 1)).count_ones() as usize;
        Some(&self.plots[page.first + rank])
    }

    pub(crate) fn kind_at(&self, plot: PlotId) -> Option<NaturalWonder> {
        self.plot(plot)?.1.map(|(_, kind)| kind)
    }

    pub(crate) fn sources_at(
        &self,
        plot: PlotId,
    ) -> Option<(Option<NaturalWonder>, &[(WonderId, NaturalWonder, usize)])> {
        let (_, on_site, adjacent) = self.plot(plot)?;
        Some((
            on_site.map(|(_, kind)| kind),
            &self.adjacent[adjacent.clone()],
        ))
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

    #[inline]
    pub(crate) fn remove(&mut self, id: I) -> Option<bool> {
        let index = id.index();
        (index < self.len).then(|| {
            let word = &mut self.words[index / 64];
            let bit = 1 << (index % 64);
            let removed = *word & bit != 0;
            *word &= !bit;
            removed
        })
    }

    pub(crate) fn domain_len(&self) -> usize {
        self.len
    }

    pub(crate) fn words(&self) -> &[u64] {
        &self.words
    }

    pub(crate) fn replace_word(&mut self, index: usize, bits: u64) {
        self.words[index] = bits;
        if index + 1 == self.words.len() {
            self.clear_padding();
        }
    }

    pub(crate) fn union_from(&mut self, other: &Self) {
        for (word, &incoming) in self.words.iter_mut().zip(other.words()) {
            *word |= incoming;
        }
        if other.len > self.len {
            self.clear_padding();
        }
    }

    pub(crate) fn invert(&mut self) {
        for word in &mut self.words {
            *word = !*word;
        }
        self.clear_padding();
    }

    fn clear_padding(&mut self) {
        let remainder = self.len % 64;
        if remainder != 0 {
            *self.words.last_mut().unwrap() &= (1 << remainder) - 1;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.words.fill(0);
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

/// Nonempty exact-kind lists packed in kind order. An intersection with
/// `present` skips all absent aliases before touching the district lists.
#[derive(Debug, Default)]
struct OperatingBuildingKinds {
    present: u128,
    districts: Vec<Vec<DistrictId>>,
}

impl OperatingBuildingKinds {
    fn position(&self, bit: u128) -> usize {
        (self.present & (bit - 1)).count_ones() as usize
    }

    fn ids(&self, kind: BuildingKind) -> &[DistrictId] {
        &self.districts[self.position(kind.membership_bit())]
    }

    fn insert(&mut self, kind: BuildingKind, id: DistrictId) {
        let bit = kind.membership_bit();
        let position = self.position(bit);
        if self.present & bit == 0 {
            self.present |= bit;
            self.districts.insert(position, vec![id]);
        } else {
            let ids = &mut self.districts[position];
            let index = ids.binary_search(&id).expect_err("new operating district");
            ids.insert(index, id);
        }
    }

    fn remove(&mut self, kind: BuildingKind, id: DistrictId) {
        let bit = kind.membership_bit();
        let position = self.position(bit);
        let ids = &mut self.districts[position];
        let index = ids.binary_search(&id).expect("indexed district");
        ids.remove(index);
        if ids.is_empty() {
            self.present &= !bit;
            self.districts.remove(position);
        }
    }
}

/// Operating districts by exact building kind, sampled at publication boundaries.
/// Rules queries choose which kinds to combine, so the index can serve any Ruleset.
#[derive(Debug, Default)]
pub(crate) struct OperatingBuildingDistricts {
    cities: BTreeMap<CityId, (PlayerId, Vec<DistrictId>)>,
    districts: Vec<Option<(PlayerId, u128)>>,
    by_owner: Vec<OperatingBuildingKinds>,
    changed_cities: Vec<CityId>,
    changed_districts: Vec<DistrictId>,
}

impl OperatingBuildingDistricts {
    pub(crate) fn refresh(game: &mut Game) -> Vec<(PlayerId, BuildingKind)> {
        let had_index = game.bookkeeping.operating_building_districts.is_some();
        let index = game
            .bookkeeping
            .operating_building_districts
            .get_or_insert_with(Self::default);
        let cities_tracked = game.cities.copy_building_changes(&mut index.changed_cities);
        let districts_tracked = game
            .districts
            .copy_building_changes(&mut index.changed_districts);
        if !had_index || !cities_tracked || !districts_tracked {
            index.changed_cities.clear();
            index
                .changed_cities
                .extend(game.cities.ids().chain(index.cities.keys().copied()));
            index.changed_districts.clear();
            let indexed_districts = index
                .districts
                .iter()
                .enumerate()
                .filter_map(|(slot, entry)| entry.as_ref().map(|_| DistrictId::from_index(slot)));
            index
                .changed_districts
                .extend(game.districts.ids().chain(indexed_districts));
        }
        index.changed_cities.sort_unstable();
        index.changed_cities.dedup();
        for &id in &index.changed_cities {
            let current = game.cities.get(id);
            let previous = index.cities.get(&id);
            if previous.map(|(owner, ids)| (*owner, ids.as_slice()))
                == current.map(|city| (city.owner, city.districts.as_slice()))
            {
                continue;
            }
            if let Some((_, ids)) = index.cities.remove(&id) {
                index.changed_districts.extend(ids);
            }
            if let Some(city) = current
                && game
                    .players
                    .get(city.owner)
                    .is_some_and(|owner| owner.cities.contains(&id))
            {
                index.changed_districts.extend_from_slice(&city.districts);
                index
                    .cities
                    .insert(id, (city.owner, city.districts.clone()));
            }
        }
        index.changed_districts.sort_unstable();
        index.changed_districts.dedup();
        let mut changed = Vec::new();
        for &id in &index.changed_districts {
            let current = game.districts.get(id).and_then(|district| {
                if district.buildings.is_empty() {
                    return None;
                }
                let &(owner, ref ids) = index.cities.get(&district.city)?;
                if !ids.contains(&id) {
                    return None;
                }
                let kinds = if district_operational(district) {
                    district.buildings.membership_mask(false)
                } else {
                    0
                };
                (kinds != 0).then_some((owner, kinds))
            });
            let previous = index.districts.get(id.index()).copied().flatten();
            if previous == current {
                continue;
            }
            if let Some((owner, kinds)) = previous {
                let kept = current
                    .filter(|&(other, _)| owner == other)
                    .map_or(0, |(_, kinds)| kinds);
                let buildings = &mut index.by_owner[owner.index()];
                for kind in BuildingKind::in_membership_mask(kinds & !kept) {
                    buildings.remove(kind, id);
                    changed.push((owner, kind));
                }
            }
            if let Some((owner, kinds)) = current {
                let kept = previous
                    .filter(|&(other, _)| owner == other)
                    .map_or(0, |(_, kinds)| kinds);
                if index.by_owner.len() <= owner.index() {
                    index
                        .by_owner
                        .resize_with(owner.index() + 1, Default::default);
                }
                let buildings = &mut index.by_owner[owner.index()];
                for kind in BuildingKind::in_membership_mask(kinds & !kept) {
                    buildings.insert(kind, id);
                    changed.push((owner, kind));
                }
            }
            if index.districts.len() <= id.index() {
                index.districts.resize(id.index() + 1, None);
            }
            index.districts[id.index()] = current;
        }
        changed
    }

    /// Count each district once even if it contains more than one requested kind.
    pub(crate) fn count(&self, owner: PlayerId, family: u128) -> u32 {
        let Some(buildings) = self.by_owner.get(owner.index()) else {
            return 0;
        };
        let mut kinds = BuildingKind::in_membership_mask(buildings.present & family);
        let Some(first) = kinds.next() else {
            return 0;
        };
        let mut total = buildings.ids(first).len();
        let mut seen = first.membership_bit();
        for kind in kinds {
            total += buildings
                .ids(kind)
                .iter()
                .filter(|id| {
                    let (_, membership) = self.districts[id.index()].expect("indexed district");
                    membership & seen == 0
                })
                .count();
            seen |= kind.membership_bit();
        }
        total as u32
    }

    /// Visit each exact kind in order, with the district IDs for that kind in order.
    pub(crate) fn districts(
        &self,
        owner: PlayerId,
        family: u128,
    ) -> impl Iterator<Item = DistrictId> + '_ {
        self.by_owner
            .get(owner.index())
            .into_iter()
            .flat_map(move |buildings| {
                BuildingKind::in_membership_mask(buildings.present & family)
                    .flat_map(move |kind| buildings.ids(kind).iter().copied())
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
pub(crate) struct IntactBuildingSite {
    pub(crate) city: CityId,
    pub(crate) plot: PlotId,
    pub(crate) buildings: u128,
}

#[derive(Debug)]
struct DistrictIndex {
    // Kind membership uses the DistrictStore. Plot::district provides the
    // direct occupancy lookup, and City::districts keeps city append order.
    by_kind: DistrictsByKind,
    by_owner: BTreeMap<PlayerId, DistrictsByKind>,
    // Keep physical DistrictId order and resolve the source city's owner at use.
    intact_building_sites: Vec<IntactBuildingSite>,
    regional_yield_sources: BTreeMap<PlayerId, Shared<Vec<RegionalYieldSource>>>,
    city_owners: BTreeMap<CityId, Option<PlayerId>>,
}

impl DistrictIndex {
    fn new(game: &Game) -> Self {
        let mut by_kind = DistrictsByKind::new();
        let mut by_owner = BTreeMap::<_, DistrictsByKind>::new();
        let mut intact_building_sites = Vec::new();
        let mut regional_yield_sources = BTreeMap::<_, Vec<_>>::new();
        let mut city_owners = BTreeMap::new();
        for (_, district) in game.districts.iter() {
            let completed = district_completed(district);
            let operating = district_operational(district);
            let buildings = district.buildings.membership_mask(false);
            if completed && buildings != 0 {
                intact_building_sites.push(IntactBuildingSite {
                    city: district.city,
                    plot: district.plot,
                    buildings,
                });
            }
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
            intact_building_sites,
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
    pub(super) operating_building_districts: Option<OperatingBuildingDistricts>,
    pub(crate) exploring_units: BTreeSet<UnitId>,
    districts: RwLock<Option<DistrictIndexCache>>,
    construction_plots: RwLock<Option<ConstructionPlotCache>>,
    river_banks: RwLock<Option<Shared<RiverBanks>>>,
    pub(crate) dirty_outposts: BTreeSet<PlotId>,
    pub(crate) short_sight: Option<crate::visibility::ShortFootprints>,
    pub(crate) sight_relationship_changes: Option<crate::visibility::RelationshipChanges>,
    pub(crate) sight_support_changes: crate::visibility::SightSupportChanges,
    pub(crate) sight_sites: Option<Box<crate::visibility::intelligence::Sites>>,
}

impl Clone for GameBookkeeping {
    fn clone(&self) -> Self {
        Self {
            operating_building_districts: None,
            exploring_units: self.exploring_units.clone(),
            districts: RwLock::new(self.districts.read().unwrap().clone()),
            construction_plots: RwLock::new(self.construction_plots.read().unwrap().clone()),
            river_banks: RwLock::new(self.river_banks.read().unwrap().clone()),
            dirty_outposts: BTreeSet::new(),
            short_sight: None,
            sight_relationship_changes: None,
            sight_support_changes: Default::default(),
            sight_sites: None,
        }
    }
}

impl GameBookkeeping {
    pub(super) fn rebuild(game: &mut Game) {
        game.bookkeeping.exploring_units = crate::unit_orders::exploring_units(game);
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

    pub(crate) fn for_each_intact_building_site(
        &self,
        game: &Game,
        visit: impl FnMut(&IntactBuildingSite),
    ) {
        self.with_districts(game, None, |index| {
            index.intact_building_sites.iter().for_each(visit);
        });
    }
}

/// A bit for each occupied neighbor in geometry order. Multiple residents of
/// the same source plot share the bit. Unit eligibility is evaluated by movement.
#[derive(Clone, Debug)]
struct NearbyUnitSources {
    geometry: HexGeometry,
    masks: Shared<Vec<u8>>,
}

impl NearbyUnitSources {
    fn new(geometry: HexGeometry, plots: &UnitPlotRoster) -> Self {
        let mut sources = Self {
            geometry,
            masks: vec![0; geometry.plot_count()].into(),
        };
        if let Some((first, last)) = plots.bounds() {
            for (source, _) in plots.range(first, last) {
                sources.set(source, true);
            }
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
    plots: Shared<UnitPlotRoster>,
    nearby: Option<NearbyUnitSources>,
    kind_edits: bool,
}

impl PresenceIndex {
    fn insert(&mut self, id: UnitId, plot: PlotId) {
        if self.plots.insert(plot, id)
            && let Some(nearby) = &mut self.nearby
        {
            nearby.set(plot, true);
        }
    }

    fn remove(&mut self, id: UnitId, plot: PlotId) {
        if self.plots.remove(plot, id)
            && let Some(nearby) = &mut self.nearby
        {
            nearby.set(plot, false);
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
        if let Some(index) = self.refreshed.get() {
            return index.kind_edits;
        }
        self.index.kind_edits
            || self
                .pending
                .iter()
                .any(|&(id, _)| units.store.get(id).unwrap().plot_and_kind_edit().1)
    }

    pub(super) fn plots(&self, units: &UnitStore) -> &UnitPlotRoster {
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
        rules::Ruleset,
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
        assert_eq!(bits.remove(PlotId(64)), Some(true));
        assert_eq!(bits.remove(PlotId(64)), Some(false));
        assert_eq!(bits.remove(PlotId(65)), None);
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
        assert_eq!(workable_plots(&loaded, city), [center, next]);
        assert_eq!(serde_json::to_value(&loaded).unwrap(), saved);
        loaded.board.height = 1;
        assert_eq!(workable_plots(&loaded, city), [center]);
        loaded.board.height = 3;
        loaded.board.plots = vec![loaded.board.plots[0].clone()].into();
        assert_eq!(workable_plots(&loaded, city), [center]);
        loaded.cities.get_mut(city).unwrap().plot = next;
        assert!(workable_plots(&loaded, city).is_empty());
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
    fn building_inventory_round_trips_legacy_statuses_and_repair_metadata() {
        use crate::model::{BuildingInventory, BuildingStatus};

        let saved =
            r#"{"granary":"Pillaged","monument":"Intact","sukiennice":{"repair_baseline":18}}"#;
        let mut inventory: BuildingInventory = serde_json::from_str(saved).unwrap();
        assert_eq!(serde_json::to_string(&inventory).unwrap(), saved);
        assert_eq!(
            inventory.installed().collect::<Vec<_>>(),
            [
                BuildingKind::Granary,
                BuildingKind::Monument,
                BuildingKind::Sukiennice
            ]
        );
        assert_eq!(
            inventory.unpillaged().collect::<Vec<_>>(),
            [BuildingKind::Monument]
        );
        assert_eq!(
            inventory.pillaged().collect::<Vec<_>>(),
            [BuildingKind::Granary, BuildingKind::Sukiennice]
        );

        inventory.install(BuildingKind::Sukiennice);
        inventory.set_pillaged(BuildingKind::Sukiennice, true);
        assert_eq!(
            inventory.repair_baseline(BuildingKind::Sukiennice),
            Some(18)
        );
        assert!(inventory.pillage_all());
        assert!(!inventory.pillage_all());
        assert_eq!(
            inventory.repair_baseline(BuildingKind::Sukiennice),
            Some(18)
        );
        inventory.set_pillaged(BuildingKind::Sukiennice, false);
        assert_eq!(inventory.repair_baseline(BuildingKind::Sukiennice), None);
        inventory.set_repair_baseline(BuildingKind::Sukiennice, 20);
        inventory.rekey(&[(BuildingKind::Sukiennice, BuildingKind::Granary)].into());
        assert_eq!(
            inventory.status(BuildingKind::Granary),
            Some(BuildingStatus::Pillaged)
        );
        assert_eq!(inventory.repair_baseline(BuildingKind::Granary), Some(20));
        assert_eq!(inventory.status(BuildingKind::Sukiennice), None);
        inventory.remove(BuildingKind::Granary);
        inventory.install(BuildingKind::Granary);
        assert!(inventory.is_unpillaged(BuildingKind::Granary));
        assert_eq!(inventory.repair_baseline(BuildingKind::Granary), None);
    }

    #[test]
    fn city_building_membership_follows_damage_and_snapshot_rebuild() {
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
        game.cities.get_mut(city).unwrap().hp = 100;
        assert!(installed_market(&rules, &game));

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
        restored.cities.get_mut(city).unwrap().districts.clear();
        assert!(!stock_market(&rules, &restored));
        restored
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .push(district);
        assert!(stock_market(&rules, &restored));

        rules
            .unique_content
            .buildings
            .get_mut(BuildingKind::Sukiennice)
            .unwrap()
            .replaces = Some(BuildingKind::Sukiennice);
        assert!(!stock_market(&rules, &restored));
        assert!(!has_building(
            &rules,
            &restored,
            city,
            BuildingKind::Sukiennice
        ));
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
        let [first, second, third] = [63, 64, u32::MAX].map(PlotId);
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
