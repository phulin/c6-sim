//! Publicly documented geography with independent deterministic map geometry and LOS.
use crate::civilization::is_district;
use crate::model::CivilizationKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::model::LeaderKind;
use crate::research::membership::CivicId;
mod catalog;
pub(crate) mod chokepoint_circumcircle;
pub(crate) mod chokepoint_edge_selection;
pub(crate) mod chokepoint_graph;
mod chokepoint_mesh;
pub(crate) mod chokepoints;
pub mod map_areas;
pub mod map_regions;
pub(crate) mod region_partition;
pub mod river_names;
pub mod terrain_territories;
mod water;
mod water_territories;
use crate::{
    hex::{Board, Hex, HexGeometry},
    ids::*,
    model::*,
    ordinary_content::{BIOSPHERE_APPEAL_PER_NEIGHBOR, BIOSPHERE_KEY, stock_flat_wonder_appeal},
    query,
    rules::{Domain, Ruleset},
    yields::Yields,
};
pub use catalog::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque, btree_map},
    ops::{Deref, DerefMut},
    sync::OnceLock,
};
pub use water::is_lake;
pub(crate) use water::lake_from_water_knowledge;
pub use water::{
    NamedWater, StockWaterNameOrdinal, Territories as WaterTerritories, WaterRole, WaterTerritory,
    WaterTerritoryId,
};
pub(crate) use water::{
    discover_water_at, has_pending_water, initialize_water_territories, pending_water_at,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ContinentId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WonderId(pub u32);
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WonderInstance {
    pub kind: NaturalWonder,
    pub tiles: BTreeSet<PlotId>,
}

/// Active Natural Wonders and their derived plot lookup.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NaturalWonderMap {
    instances: BTreeMap<WonderId, WonderInstance>,
    #[serde(skip)]
    occupancy: OnceLock<Shared<bookkeeping::NaturalWonderOccupancy>>,
    #[serde(skip)]
    revision: crate::store::StoreRevisionState,
}

impl From<BTreeMap<WonderId, WonderInstance>> for NaturalWonderMap {
    fn from(instances: BTreeMap<WonderId, WonderInstance>) -> Self {
        Self {
            instances,
            occupancy: OnceLock::new(),
            revision: Default::default(),
        }
    }
}

impl Deref for NaturalWonderMap {
    type Target = BTreeMap<WonderId, WonderInstance>;

    fn deref(&self) -> &Self::Target {
        &self.instances
    }
}

impl DerefMut for NaturalWonderMap {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // A mutable borrow can replace an instance or edit its footprint or kind.
        self.occupancy.take();
        self.revision.invalidate();
        &mut self.instances
    }
}

impl<'a> IntoIterator for &'a NaturalWonderMap {
    type Item = (&'a WonderId, &'a WonderInstance);
    type IntoIter = btree_map::Iter<'a, WonderId, WonderInstance>;

    fn into_iter(self) -> Self::IntoIter {
        self.instances.iter()
    }
}

impl NaturalWonderMap {
    pub(crate) fn revision(&self) -> crate::store::StoreRevision {
        self.revision.current()
    }

    fn occupancy(&self) -> &bookkeeping::NaturalWonderOccupancy {
        self.occupancy
            .get_or_init(|| bookkeeping::NaturalWonderOccupancy::new(&self.instances).into())
    }

    pub(crate) fn at(&self, plot: PlotId) -> Option<(WonderId, NaturalWonder)> {
        self.occupancy().at(plot)
    }

    pub(crate) fn last_at(&self, plot: PlotId) -> Option<(WonderId, NaturalWonder)> {
        self.occupancy().last_at(plot)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RetiredWonder {
    pub instance: WonderInstance,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub remembered: BTreeMap<PlayerId, BTreeSet<PlotId>>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Knowledge {
    pub continents: BTreeSet<ContinentId>,
    pub wonders: BTreeSet<WonderId>,
    pub home_continent: Option<ContinentId>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Discovery {
    Continent {
        player: PlayerId,
        continent: ContinentId,
        foreign: bool,
    },
    NaturalWonder {
        player: PlayerId,
        wonder: WonderId,
        first: bool,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Gift {
    SpearOfFionn,
    AlpineTraining,
    EverestTraining,
    WaterOfLife,
    MysteriousCurrents,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FjordVisit {
    pub wonder: WonderId,
    pub kind: UnitKind,
}

mod fjord_visit_keys {
    use super::{BTreeMap, BTreeSet, FjordVisit, UnitId, WonderId};
    use serde::{Deserialize, Deserializer, Serializer, de::Error, ser::SerializeMap};

    pub(super) fn serialize<S: Serializer>(
        visits: &BTreeMap<UnitId, BTreeSet<FjordVisit>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(visits.len()))?;
        for (unit, keys) in visits {
            // Legacy saves order the decimal wonder ID and unit key as one string.
            let keys: BTreeSet<_> = keys
                .iter()
                .map(|visit| format!("{}:{}", visit.wonder.0, visit.kind))
                .collect();
            map.serialize_entry(unit, &keys)?;
        }
        map.end()
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<UnitId, BTreeSet<FjordVisit>>, D::Error> {
        let visits = BTreeMap::<UnitId, BTreeSet<String>>::deserialize(deserializer)?;
        visits
            .into_iter()
            .map(|(unit, keys)| {
                let visits = keys
                    .into_iter()
                    .map(|key| {
                        let invalid = || D::Error::custom(format!("invalid Lysefjord visit {key}"));
                        let (id, kind) = key.split_once(':').ok_or_else(invalid)?;
                        let number: u32 = id.parse().map_err(|_| invalid())?;
                        if number.to_string() != id {
                            return Err(invalid());
                        }
                        Ok(FjordVisit {
                            wonder: WonderId(number),
                            kind: kind.parse().map_err(D::Error::custom)?,
                        })
                    })
                    .collect::<Result<_, _>>()?;
                Ok((unit, visits))
            })
            .collect()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub initialized: bool,
    #[serde(default)]
    pub pamukkale_amenities: BTreeMap<CityId, i32>,
    #[serde(default)]
    pub foreign_airfields_built: BTreeSet<PlayerId>,
    pub continents: BTreeMap<PlotId, ContinentId>,
    pub continent_names: BTreeMap<ContinentId, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub river_names: BTreeMap<RiverId, river_names::NamedRiver>,
    #[serde(default, skip_serializing_if = "terrain_territories::State::is_empty")]
    pub terrain_territories: terrain_territories::State,
    #[serde(default, skip_serializing_if = "water::Territories::is_empty")]
    pub water_territories: WaterTerritories,
    /// The authoritative setup partition, when supplied by map analysis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_regions: Option<map_regions::Partition>,
    pub wonders: NaturalWonderMap,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub retired_wonders: BTreeMap<WonderId, RetiredWonder>,
    pub knowledge: BTreeMap<PlayerId, Knowledge>,
    /// Continent recorded when a player acquires their first current city.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub city_home_continents: BTreeMap<PlayerId, Option<ContinentId>>,
    pub first_discoverers: BTreeMap<WonderId, PlayerId>,
    pub discoveries: Vec<Discovery>,
    pub unit_gifts: BTreeMap<UnitId, BTreeSet<Gift>>,
    /// Once-per-unit, once-per-fjord promotion grants for each unit type.
    #[serde(with = "fjord_visit_keys")]
    pub fjord_visits: BTreeMap<UnitId, BTreeSet<FjordVisit>>,
}
pub fn natural_wonder_at(game: &Game, plot: PlotId) -> Option<(WonderId, NaturalWonder)> {
    game.systems.geography.wonders.at(plot)
}

pub(crate) fn wonder_on_plot(
    wonders: &BTreeMap<WonderId, WonderInstance>,
    plot: PlotId,
) -> Option<(WonderId, NaturalWonder)> {
    wonders
        .iter()
        .find(|(_, w)| w.tiles.contains(&plot))
        .map(|(id, w)| (*id, w.kind))
}
/// Published Natural Wonder identity, including remembered sites under fog.
pub(crate) fn known_natural_wonder_at(
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
) -> Option<(WonderId, NaturalWonder)> {
    let player = game.players.get(actor)?;
    if !player.discovered.contains(&plot) {
        return None;
    }
    let geography = &game.systems.geography;
    let known = &geography.knowledge.get(&actor)?.wonders;
    natural_wonder_at(game, plot)
        .filter(|(id, _)| known.contains(id))
        .or_else(|| {
            if player.visible.contains(&plot) {
                return None;
            }
            geography
                .retired_wonders
                .iter()
                .rev()
                .find_map(|(&id, retired)| {
                    retired
                        .remembered
                        .get(&actor)
                        .is_some_and(|plots| plots.contains(&plot))
                        .then_some((id, retired.instance.kind))
                })
        })
}

/// Remove the active linked footprint and retain discovery records and fog memory.
pub(crate) fn remove_wonder(game: &mut Game, id: WonderId) {
    let geography = &mut game.systems.geography;
    let Some(instance) = geography.wonders.remove(&id) else {
        return;
    };
    if instance.kind == NaturalWonder::Pamukkale {
        geography.pamukkale_amenities.clear();
    }
    let remembered = geography
        .knowledge
        .iter()
        .filter_map(|(&actor, knowledge)| {
            if !knowledge.wonders.contains(&id) {
                return None;
            }
            let player = game.players.get(actor)?;
            let plots: BTreeSet<_> = instance
                .tiles
                .iter()
                .filter(|plot| player.discovered.contains(plot))
                .copied()
                .collect();
            (!plots.is_empty()).then_some((actor, plots))
        })
        .collect();
    geography.retired_wonders.insert(
        id,
        RetiredWonder {
            instance,
            remembered,
        },
    );
}

pub(crate) use bookkeeping::NaturalWonderYieldSources;

#[derive(Clone, Copy)]
pub(crate) struct PlotWonders {
    pub(crate) kind: Option<NaturalWonder>,
    pub(crate) yields: Yields,
}

pub(crate) fn wonder_yield_sources(game: &Game) -> Shared<NaturalWonderYieldSources> {
    game.systems
        .geography
        .wonders
        .occupancy()
        .yield_sources(&game.board)
}

impl NaturalWonderYieldSources {
    pub(crate) fn at(&self, game: &Game, plot: PlotId, tile: &Plot) -> Option<PlotWonders> {
        let (kind, adjacent) = self.sources_at(plot)?;
        let mut yields = intrinsic_wonder_yields(game, kind);
        for &(_, source, count) in adjacent {
            add_adjacent_wonder_yields(&mut yields, source, count, || tile);
        }
        Some(PlotWonders { kind, yields })
    }
}

fn water(t: Terrain) -> bool {
    matches!(t, Terrain::Coast | Terrain::Ocean)
}
pub fn continent(game: &Game, plot: PlotId) -> Option<ContinentId> {
    game.systems.geography.continents.get(&plot).copied()
}
/// Explicit footprint placement preserves existing map sites and development.
pub fn place_wonder(
    game: &mut Game,
    kind: NaturalWonder,
    tiles: BTreeSet<PlotId>,
) -> Result<WonderId, String> {
    let d = definition(kind);
    if tiles.len() != d.shape.offsets().len() {
        return Err("wrong natural wonder footprint size".into());
    }
    if game
        .systems
        .geography
        .wonders
        .values()
        .any(|w| w.kind == kind)
    {
        return Err("natural wonder already exists".into());
    }
    if !footprint_valid(&game.board, &tiles, d.shape) {
        return Err("invalid natural wonder footprint geometry".into());
    }
    for p in &tiles {
        let t = game.board.get(*p).ok_or("natural wonder outside board")?;
        if t.city.is_some()
            || t.district.is_some()
            || t.wonder.is_some()
            || t.improvement.is_some()
            || t.resource.is_some()
            || t.owner.is_some()
            || game.units.iter().any(|(_, u)| u.plot == *p)
            || natural_wonder_at(game, *p).is_some()
            || game.world.camps.contains_key(p)
            || game.systems.npc.villages.contains(p)
        {
            return Err("natural wonder footprint occupied".into());
        }
        let valid = match d.habitat {
            Habitat::Land => !water(t.terrain),
            Habitat::Desert => t.terrain == Terrain::Desert,
            Habitat::Tundra => matches!(t.terrain, Terrain::Tundra | Terrain::Snow),
            Habitat::Coast => t.terrain == Terrain::Coast && query::is_navigable_water(t),
            Habitat::Ocean => t.terrain == Terrain::Ocean && query::is_navigable_water(t),
            Habitat::CoastalLand => {
                !water(t.terrain)
                    && game
                        .board
                        .neighbors(*p)
                        .iter()
                        .any(|n| water(game.board.get(*n).unwrap().terrain))
            }
            Habitat::InlandLake => {
                !water(t.terrain)
                    && !game
                        .board
                        .neighbors(*p)
                        .iter()
                        .any(|n| water(game.board.get(*n).unwrap().terrain))
            }
        };
        if !valid {
            return Err("natural wonder habitat mismatch".into());
        }
    }
    let geography = &game.systems.geography;
    let high_id = geography
        .wonders
        .keys()
        .next_back()
        .max(geography.retired_wonders.keys().next_back());
    let id = match high_id {
        Some(id) => WonderId(id.0.checked_add(1).ok_or("natural wonder IDs exhausted")?),
        None => WonderId(0),
    };
    for p in &tiles {
        if !d.passable || d.habitat == Habitat::InlandLake {
            crate::movement::portals::remove_entrance(game, *p);
        }
        if d.habitat == Habitat::InlandLake {
            game.board.clear_native_river_flags_at(*p);
        }
        let t = game.board.get_mut(*p).unwrap();
        crate::vegetation::remove(t);
        // A wonder is a feature identity; retain its underlying terrain for beliefs and civ traits.
        if d.habitat == Habitat::InlandLake {
            t.terrain = Terrain::Coast;
        }
    }
    crate::cliffs::reconcile(&mut game.board);
    if d.habitat == Habitat::InlandLake {
        for p in &tiles {
            game.systems.geography.continents.remove(p);
        }
    }
    game.systems
        .geography
        .wonders
        .insert(id, WonderInstance { kind, tiles });
    Ok(id)
}
fn rotated((q, r): (i32, i32), turn: u32) -> (i32, i32) {
    let (mut q, mut r) = (q, r);
    for _ in 0..turn {
        (q, r) = (-r, q + r);
    }
    (q, r)
}
fn footprint(
    board: &Board,
    anchor: PlotId,
    shape: Shape,
    rotation: u32,
) -> Option<BTreeSet<PlotId>> {
    let h = board.hex(anchor)?;
    let tiles: Option<BTreeSet<_>> = shape
        .offsets()
        .iter()
        .map(|&v| {
            let (q, r) = rotated(v, rotation);
            board.id_at(Hex {
                q: h.q + q,
                r: h.r + r,
            })
        })
        .collect();
    tiles.filter(|v| v.len() == shape.offsets().len())
}
fn footprint_valid(board: &Board, tiles: &BTreeSet<PlotId>, shape: Shape) -> bool {
    tiles
        .iter()
        .any(|p| (0..6).any(|r| footprint(board, *p, shape, r).as_ref() == Some(tiles)))
}

pub(crate) fn resolve_wonder_pool(keys: &[String]) -> Result<BTreeSet<NaturalWonder>, String> {
    let mut pool = BTreeSet::new();
    for key in keys {
        let def = natural_wonder_defs()
            .iter()
            .find(|def| def.key == key)
            .ok_or_else(|| format!("unknown natural wonder key {key:?}"))?;
        if !pool.insert(def.kind) {
            return Err(format!("duplicate natural wonder key {key:?}"));
        }
    }
    Ok(pool)
}

/// Independent map script: land components, split large landmasses by two seeded Voronoi regions.
pub fn initialize(rules: &Ruleset, game: &mut Game) {
    initialize_preserving(rules, game, &BTreeSet::new(), None);
}

/// Setup reserves its balanced starting patches from generated wonder footprints.
/// Explicit placement remains available independently of these transient reservations.
pub(crate) fn initialize_preserving(
    rules: &Ruleset,
    game: &mut Game,
    reserved: &BTreeSet<PlotId>,
    wonder_pool: Option<&BTreeSet<NaturalWonder>>,
) {
    initialize_with_continent_stamps(rules, game, reserved, wonder_pool, None);
}

pub(crate) struct ContinentStamp {
    pub id: ContinentId,
    pub name: &'static str,
    pub plots: Vec<PlotId>,
}

fn generate_continents(game: &mut Game) {
    let mut remaining: BTreeSet<_> = game
        .board
        .ids()
        .filter(|p| !water(game.board.get(*p).unwrap().terrain))
        .collect();
    let mut next = 0;
    while let Some(start) = remaining.first().copied() {
        let mut component = Vec::new();
        let mut queue = VecDeque::from([start]);
        remaining.remove(&start);
        while let Some(p) = queue.pop_front() {
            component.push(p);
            for n in game.board.neighbors(p) {
                if remaining.remove(&n) {
                    queue.push_back(n)
                }
            }
        }
        component.sort();
        let seeds = if component.len() >= 80 {
            let i = game.rng.map.below(component.len() as u32).unwrap() as usize;
            let a = component[i];
            let b = *component
                .iter()
                .max_by_key(|p| game.board.distance(a, **p))
                .unwrap();
            vec![a, b]
        } else {
            vec![start]
        };
        for p in component {
            let region = seeds
                .iter()
                .enumerate()
                .min_by_key(|(i, s)| (game.board.distance(p, **s), *i))
                .unwrap()
                .0 as u32;
            game.systems
                .geography
                .continents
                .insert(p, ContinentId(next + region));
        }
        for i in 0..seeds.len() {
            let id = ContinentId(next + i as u32);
            game.systems
                .geography
                .continent_names
                .insert(id, format!("Continent {}", id.0 + 1));
        }
        next += seeds.len() as u32;
    }
}

pub(crate) fn initialize_with_continent_stamps(
    _rules: &Ruleset,
    game: &mut Game,
    reserved: &BTreeSet<PlotId>,
    wonder_pool: Option<&BTreeSet<NaturalWonder>>,
    continent_stamps: Option<Vec<ContinentStamp>>,
) {
    if game.systems.geography.initialized {
        return;
    }
    game.systems.geography.initialized = true;
    if continent_stamps.is_none() {
        generate_continents(game);
    }
    let count = (game.board.plots.len() / 180).clamp(1, 7);
    let mut available: Vec<_> = natural_wonder_defs()
        .iter()
        .filter(|def| wonder_pool.is_none_or(|pool| pool.contains(&def.kind)))
        .collect();
    let mut placed = 0;
    while placed < count && !available.is_empty() {
        let i = game.rng.map.below(available.len() as u32).unwrap() as usize;
        let d = available.remove(i);
        let offset = game.rng.map.below(game.board.plots.len() as u32).unwrap();
        for step in 0..game.board.plots.len() as u32 {
            let anchor = PlotId((offset + step) % game.board.plots.len() as u32);
            if let Some(v) = footprint(&game.board, anchor, d.shape, 0) {
                if v.iter().any(|p| reserved.contains(p)) {
                    continue;
                }
                if v.iter().any(|p| {
                    game.systems.geography.wonders.values().any(|w| {
                        w.tiles
                            .iter()
                            .any(|n| game.board.distance(*p, *n).is_some_and(|d| d < 4))
                    })
                }) {
                    continue;
                }
                if place_wonder(game, d.kind, v).is_ok() {
                    placed += 1;
                    break;
                }
            }
        }
    }
    if let Some(stamps) = continent_stamps {
        // Keep the original continent on plots converted to lakes during generation.
        let geography = &mut game.systems.geography;
        for stamp in stamps {
            geography
                .continents
                .extend(stamp.plots.into_iter().map(|plot| (plot, stamp.id)));
            geography
                .continent_names
                .insert(stamp.id, stamp.name.into());
        }
    }
    {
        let city_states: Vec<_> = game
            .players
            .iter()
            .filter(|(_, player)| player.kind == PlayerKind::CityState)
            .filter_map(|(_, player)| player.capital)
            .collect();
        for city in city_states {
            record_city_home_continent(game, city);
        }
    }
}
pub fn passable(game: &Game, plot: PlotId) -> bool {
    natural_wonder_at(game, plot).is_none_or(|(_, kind)| definition(kind).passable)
}

pub(crate) fn stock_coastal_land(game: &Game, center: PlotId) -> bool {
    game.board
        .get(center)
        .is_some_and(|tile| !query::is_water(tile))
        && game.board.neighbors(center).into_iter().any(|plot| {
            game.board.get(plot).is_some_and(query::is_navigable_water)
                && passable(game, plot)
                && !is_lake(game, plot)
        })
}

pub(crate) fn wonder_passable(wonders: &BTreeMap<WonderId, WonderInstance>, plot: PlotId) -> bool {
    wonder_on_plot(wonders, plot).is_none_or(|(_, kind)| definition(kind).passable)
}

pub(crate) fn wonder_allows_generated_resource(
    wonders: &NaturalWonderMap,
    board: &Board,
    plot: PlotId,
) -> bool {
    let occupancy = wonders.occupancy();
    occupancy.at(plot).is_none()
        && occupancy
            .torres_del_paine_plots()
            .all(|tile| board.distance(plot, tile) != Some(1))
}
pub fn freshwater(game: &Game, plot: PlotId) -> bool {
    game.board
        .neighbors(plot)
        .into_iter()
        .chain([plot])
        .any(|p| natural_wonder_at(game, p).is_some_and(|(_, k)| definition(k).freshwater))
}
/// A freshwater oasis source supplies its own plot and adjacent plots.
pub(crate) fn oasis_freshwater(game: &Game, plot: PlotId) -> bool {
    game.board
        .neighbors(plot)
        .into_iter()
        .chain([plot])
        .any(|id| {
            game.board
                .get(id)
                .is_some_and(|p| p.feature == Some(Feature::Oasis))
        })
}

/// Freshwater comes from a river, oasis, freshwater natural wonder, or lake.
pub fn has_freshwater(game: &Game, plot: PlotId) -> bool {
    if game.board.get(plot).is_some_and(|p| p.river)
        || freshwater(game, plot)
        || oasis_freshwater(game, plot)
    {
        return true;
    }
    game.board
        .neighbors(plot)
        .into_iter()
        .chain([plot])
        .any(|id| is_lake(game, id))
}

fn adjacent_instances(
    game: &Game,
    plot: PlotId,
) -> impl Iterator<Item = (WonderId, &WonderInstance, usize)> {
    let wonders = game
        .systems
        .geography
        .wonders
        .iter()
        .map(|(&id, wonder)| (id, wonder));
    adjacent_instances_from(&game.board, plot, wonders)
}

fn adjacent_instances_from<'a>(
    board: &Board,
    plot: PlotId,
    wonders: impl Iterator<Item = (WonderId, &'a WonderInstance)> + 'a,
) -> impl Iterator<Item = (WonderId, &'a WonderInstance, usize)> + 'a {
    let mut neighbors = [PlotId(0); 6];
    let count = board.neighbors_into(plot, &mut neighbors).len();
    wonders.filter_map(move |source| adjacent_instance(&neighbors[..count], source))
}

fn adjacent_instance<'a>(
    neighbors: &[PlotId],
    (id, wonder): (WonderId, &'a WonderInstance),
) -> Option<(WonderId, &'a WonderInstance, usize)> {
    let n = neighbors
        .iter()
        .filter(|p| wonder.tiles.contains(p))
        .count();
    (n > 0).then_some((id, wonder, n))
}

pub fn tile_yields(_rules: &Ruleset, game: &Game, plot: PlotId) -> Yields {
    tile_yields_with_wonder(
        game,
        plot,
        natural_wonder_at(game, plot).map(|(_, kind)| kind),
    )
}

pub(crate) fn tile_yields_with_wonder(
    game: &Game,
    plot: PlotId,
    on_plot: Option<NaturalWonder>,
) -> Yields {
    tile_yields_from_wonders(game, plot, on_plot, adjacent_instances(game, plot))
}

fn tile_yields_from_wonders<'a>(
    game: &Game,
    plot: PlotId,
    on_plot: Option<NaturalWonder>,
    adjacent: impl Iterator<Item = (WonderId, &'a WonderInstance, usize)>,
) -> Yields {
    let mut y = intrinsic_wonder_yields(game, on_plot);
    for (_, w, n) in adjacent {
        if !w.tiles.contains(&plot) {
            add_adjacent_wonder_yields(&mut y, w.kind, n, || game.board.get(plot).unwrap());
        }
    }
    y
}

fn intrinsic_wonder_yields(game: &Game, on_plot: Option<NaturalWonder>) -> Yields {
    let mut y = on_plot.map_or(Yields::ZERO, |kind| definition(kind).yields);
    if on_plot == Some(NaturalWonder::EyeOfTheSahara) && game.world.era as u8 >= Era::Atomic as u8 {
        y.production += 100;
        y.science += 300;
    }
    y
}

fn add_adjacent_wonder_yields<'a>(
    y: &mut Yields,
    kind: NaturalWonder,
    count: usize,
    tile: impl FnOnce() -> &'a Plot,
) {
    *y += definition(kind)
        .adjacent_yields
        .scale_percent(count as i32 * 100);
    if kind == NaturalWonder::TorresDelPaine {
        let t = tile();
        let (base_food, base_prod) = match t.terrain {
            Terrain::Grassland => (2, 0),
            Terrain::Plains => (1, 1),
            Terrain::Tundra => (1, 0),
            Terrain::Coast | Terrain::Ocean => (1, 0),
            _ => (0, 0),
        };
        y.food += base_food * 100;
        if t.terrain == Terrain::Coast {
            y.gold += 100;
        }
        y.production += (base_prod + i32::from(t.hills)) * 100;
    }
}
/// Public natural-wonder-only adjacency contribution in the standard profile.
pub fn district_adjacency(game: &Game, plot: PlotId, kind: DistrictKind) -> i32 {
    use crate::rules::DistrictAdjacencySource;
    let wonders: Vec<_> = adjacent_instances(game, plot).collect();
    crate::standard_rules::district_adjacency_rules(kind)
        .into_iter()
        .filter_map(|rule| {
            let required = match rule.source {
                DistrictAdjacencySource::NaturalWonder => None,
                DistrictAdjacencySource::NaturalWonderKind(kind) => Some(kind),
                _ => return None,
            };
            let matches: i32 = wonders
                .iter()
                .filter(|(_, wonder, _)| required.is_none_or(|kind| wonder.kind == kind))
                .map(|(_, _, n)| *n as i32)
                .sum();
            Some(matches / i32::from(rule.per.get()) * rule.percent)
        })
        .sum()
}

/// A natural wonder can qualify for Mountain adjacency separately from its wonder identity.
pub(crate) fn natural_wonder_mountain_adjacency(kind: NaturalWonder) -> bool {
    matches!(
        kind,
        NaturalWonder::MountEverest | NaturalWonder::MountKilimanjaro
    )
}
pub fn production_bonus(game: &Game, plot: PlotId) -> i32 {
    if adjacent_instances(game, plot).any(|(_, w, _)| w.kind == NaturalWonder::IkKil) {
        50
    } else {
        0
    }
}
pub fn trade_gold_bonus(game: &Game, origin: CityId) -> i32 {
    game.cities.get(origin).map_or(0, |c| {
        if c.territory
            .iter()
            .any(|p| natural_wonder_at(game, *p).is_some_and(|(_, k)| k == NaturalWonder::Paititi))
        {
            400
        } else {
            0
        }
    })
}
fn current_city_amenities(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let own = game.systems.geography.wonders.values().any(|w| {
        w.kind == NaturalWonder::Pamukkale && w.tiles.iter().any(|p| c.territory.contains(p))
    });
    if !own {
        return 0;
    }
    1 + i32::from(
        c.districts
            .iter()
            .filter_map(|d| game.districts.get(*d))
            .any(|d| {
                d.kind == DistrictKind::EntertainmentComplex
                    && adjacent_instances(game, d.plot)
                        .any(|(_, w, _)| w.kind == NaturalWonder::Pamukkale)
            }),
    )
}
pub fn city_amenities(game: &Game, city: CityId) -> i32 {
    current_city_amenities(game, city).max(
        game.systems
            .geography
            .pamukkale_amenities
            .get(&city)
            .copied()
            .unwrap_or(0),
    )
}
pub fn refresh_city_effects(game: &mut Game) {
    refresh_city_effects_for(game, None);
}

fn refresh_city_effects_for(game: &mut Game, changed: Option<&[CityId]>) {
    if game
        .systems
        .geography
        .wonders
        .values()
        .any(|wonder| wonder.kind == NaturalWonder::Pamukkale)
    {
        let cities: Vec<_> =
            changed.map_or_else(|| game.cities.ids().collect(), |changed| changed.to_vec());
        for id in cities {
            let amenities = current_city_amenities(game, id);
            if amenities > 0 {
                let stored = game
                    .systems
                    .geography
                    .pamukkale_amenities
                    .entry(id)
                    .or_default();
                *stored = (*stored).max(amenities);
            }
        }
    }
    if let Some(changed) = changed {
        for &id in changed {
            if !game.cities.contains(id) {
                game.systems.geography.pamukkale_amenities.remove(&id);
            }
        }
    } else {
        game.systems
            .geography
            .pamukkale_amenities
            .retain(|id, _| game.cities.contains(*id));
    }
}

/// Source hills and endpoint elevation matter; ray tie handling accepts either straight hex ray.
/// This independent geometric model is deterministic and is not a reconstruction of native LOS.
pub fn line_of_sight(game: &Game, from: PlotId, to: PlotId) -> bool {
    line_of_sight_with_woods(game, from, to, false)
}
/// Actor-known rays require current endpoint and intervening tile facts. Remembered
/// terrain may have changed (for example woods), so stale tiles remain unconfirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    Clear,
    Blocked,
    Unconfirmed,
}

#[derive(Clone, Copy, Default)]
struct SightOptions {
    ignore_woods: bool,
    elevated_source: bool,
}

pub fn actor_line_of_sight(game: &Game, actor: PlayerId, from: PlotId, to: PlotId) -> Sight {
    actor_line_of_sight_from(game, actor, from, to, false)
}

pub(crate) fn actor_line_of_sight_from(
    game: &Game,
    actor: PlayerId,
    from: PlotId,
    to: PlotId,
    elevated_source: bool,
) -> Sight {
    sight_with_facts(
        game.board.width,
        game.board.height,
        game.board.wrap_x,
        from,
        to,
        SightOptions {
            elevated_source,
            ..Default::default()
        },
        |p| {
            let player = game.players.get(actor)?;
            if !player.visible.contains(&p) {
                return None;
            }
            let tile = player.known_plots.get(&p)?;
            let mountain = game
                .systems
                .geography
                .knowledge
                .get(&actor)
                .is_some_and(|knowledge| {
                    game.systems.geography.wonders.iter().any(|(id, w)| {
                        knowledge.wonders.contains(id)
                            && w.tiles.contains(&p)
                            && definition(w.kind).mountain
                    })
                });
            Some((tile, mountain))
        },
    )
}

pub fn line_of_sight_with_woods(game: &Game, from: PlotId, to: PlotId, ignore_woods: bool) -> bool {
    sight_with_facts(
        game.board.width,
        game.board.height,
        game.board.wrap_x,
        from,
        to,
        SightOptions {
            ignore_woods,
            ..Default::default()
        },
        |p| {
            Some((
                game.board.get(p)?,
                natural_wonder_at(game, p).is_some_and(|(_, k)| definition(k).mountain),
            ))
        },
    ) == Sight::Clear
}

/// Board geometry and natural wonder obstructions shared across sight refreshes.
pub(crate) struct GroundSight {
    pub(crate) geometry: HexGeometry,
    wrap_width: Option<i32>,
    mountain_wonders: Vec<bool>,
    short_rays: Vec<ShortSightRays>,
}

impl GroundSight {
    pub(crate) fn is_mountain_wonder(&self, plot: PlotId) -> bool {
        self.mountain_wonders
            .get(plot.index())
            .copied()
            .unwrap_or(false)
    }

    pub(crate) fn new(game: &Game) -> Option<Self> {
        let board = &game.board;
        let geometry = HexGeometry::new(board.width, board.height, board.wrap_x)?;
        let wonders = &game.systems.geography.wonders;
        let mut mountain_wonders = if wonders.is_empty() {
            Vec::new()
        } else {
            vec![false; board.plots.len()]
        };
        // Write in reverse ID order so the first match in natural_wonder_at wins overlaps.
        for wonder in wonders.values().rev() {
            let mountain = definition(wonder.kind).mountain;
            for &plot in &wonder.tiles {
                if let Some(mark) = mountain_wonders.get_mut(plot.index()) {
                    *mark = mountain;
                }
            }
        }
        Some(Self {
            geometry,
            wrap_width: board.wrap_x.then_some(board.width as i32),
            mountain_wonders,
            short_rays: Vec::new(),
        })
    }

    pub(crate) fn rebuild(
        game: &Game,
        previous: Option<Self>,
        prepare_short_rays: bool,
    ) -> Option<Self> {
        let mut ground = Self::new(game)?;
        if let Some(previous) = previous
            && previous.geometry == ground.geometry
        {
            ground.short_rays = previous.short_rays;
        }
        if prepare_short_rays
            && ground.short_rays.is_empty()
            && ground.wrap_width.is_none_or(|width| width > 4)
        {
            ground.short_rays = compile_short_sight_rays(ground.geometry, game.board.plots.len());
        }
        Some(ground)
    }

    pub(crate) fn update_wonder_obstructions(&mut self, game: &Game, plots: &BTreeSet<PlotId>) {
        for &plot in plots {
            if plot.index() >= self.geometry.plot_count() {
                continue;
            }
            let mountain =
                natural_wonder_at(game, plot).is_some_and(|(_, kind)| definition(kind).mountain);
            if mountain && self.mountain_wonders.is_empty() {
                self.mountain_wonders
                    .resize(self.geometry.plot_count(), false);
            }
            if let Some(obstruction) = self.mountain_wonders.get_mut(plot.index()) {
                *obstruction = mountain;
            }
        }
    }

    pub(crate) fn unobstructed_in_radius(
        &self,
        board: &Board,
        from: (PlotId, Hex),
        to: (PlotId, Hex),
        radius: u32,
        ignore_woods: bool,
    ) -> bool {
        let facts = |p: PlotId| {
            let tile = board.get(p)?;
            let mountain = self.is_mountain_wonder(p);
            Some((tile, mountain))
        };
        // This image is within the radius. On a wide map, every other wrapped
        // image has a horizontal displacement greater than the radius.
        let options = SightOptions {
            ignore_woods,
            ..Default::default()
        };
        let sight = if self
            .wrap_width
            .is_none_or(|width| width as u32 > radius.saturating_mul(2))
        {
            if let Some(rays) = self.short_rays.get(from.0.index())
                && let Some(index) = short_sight_index(from.1, to.1)
                && let Some(midpoints) = rays.get(index)
            {
                let (Some(source), Some(target)) = (facts(from.0), facts(to.0)) else {
                    return false;
                };
                let (eye, endpoint) = sight_heights(source, target, false);
                return midpoints.iter().any(|&plot| {
                    facts(plot).is_some_and(|(tile, mountain)| {
                        2 * sight_obstruction(tile, mountain, ignore_woods) < eye + endpoint
                    })
                });
            }
            sight_between_hexes(self.geometry, from, to, options, facts)
        } else {
            sight_on_geometry(self.geometry, self.wrap_width, from.0, to.0, options, facts)
        };
        sight == Sight::Clear
    }
}

#[allow(clippy::too_many_arguments)]
fn sight_with_facts<'a>(
    width: u32,
    height: u32,
    wrap_x: bool,
    from: PlotId,
    to: PlotId,
    options: SightOptions,
    facts: impl Fn(PlotId) -> Option<(&'a Plot, bool)>,
) -> Sight {
    let Some(geometry) = HexGeometry::new(width, height, wrap_x) else {
        return Sight::Blocked;
    };
    sight_on_geometry(
        geometry,
        wrap_x.then_some(width as i32),
        from,
        to,
        options,
        facts,
    )
}

fn sight_on_geometry<'a>(
    geometry: HexGeometry,
    wrap_width: Option<i32>,
    from: PlotId,
    to: PlotId,
    options: SightOptions,
    facts: impl Fn(PlotId) -> Option<(&'a Plot, bool)>,
) -> Sight {
    let Some(a) = geometry.hex(from) else {
        return Sight::Blocked;
    };
    let Some(mut b) = geometry.hex(to) else {
        return Sight::Blocked;
    };
    if let Some(width) = wrap_width {
        b = [
            b,
            Hex {
                q: b.q + width,
                r: b.r,
            },
            Hex {
                q: b.q - width,
                r: b.r,
            },
        ]
        .into_iter()
        .min_by_key(|h| a.distance(*h))
        .unwrap();
    }
    sight_between_hexes(geometry, (from, a), (to, b), options, facts)
}

const SIGHT_EPSILON: f64 = 0.000001;

type ShortSightRays = [[PlotId; 2]; SHORT_SIGHT_OFFSETS.len()];

const SHORT_SIGHT_OFFSETS: [(i32, i32); 12] = [
    (-2, 0),
    (-2, 1),
    (-2, 2),
    (-1, -1),
    (-1, 2),
    (0, -2),
    (0, 2),
    (1, -2),
    (1, 1),
    (2, -2),
    (2, -1),
    (2, 0),
];

const SHORT_SIGHT_INDEX: [u8; 25] = {
    let mut result = [u8::MAX; 25];
    let mut i = 0;
    while i < SHORT_SIGHT_OFFSETS.len() {
        let (dq, dr) = SHORT_SIGHT_OFFSETS[i];
        result[((dq + 2) * 5 + dr + 2) as usize] = i as u8;
        i += 1;
    }
    result
};

fn short_sight_index(from: Hex, to: Hex) -> Option<usize> {
    let q = (to.q - from.q + 2) as usize;
    let r = (to.r - from.r + 2) as usize;
    (q < 5 && r < 5).then(|| usize::from(SHORT_SIGHT_INDEX[q * 5 + r]))
}

fn compile_short_sight_rays(geometry: HexGeometry, plot_count: usize) -> Vec<ShortSightRays> {
    let off_board = PlotId(u32::MAX);
    (0..plot_count.min(geometry.plot_count()))
        .map(|origin| {
            let from = geometry.hex(PlotId(origin as u32)).unwrap();
            SHORT_SIGHT_OFFSETS.map(|(dq, dr)| {
                if dq % 2 == 0 && dr % 2 == 0 {
                    let midpoint = Hex {
                        q: from.q + dq / 2,
                        r: from.r + dr / 2,
                    };
                    return [geometry.id_at(midpoint).unwrap_or(off_board), off_board];
                }
                // Equal cube-rounding errors depend on the absolute coordinates.
                let q = f64::from(from.q) + f64::from(dq) * 0.5;
                let r = f64::from(from.r) + f64::from(dr) * 0.5;
                let first = geometry.id_at(round_sight_hex(q - SIGHT_EPSILON, r - SIGHT_EPSILON));
                let second = geometry.id_at(round_sight_hex(q + SIGHT_EPSILON, r + SIGHT_EPSILON));
                [
                    first.unwrap_or(off_board),
                    second
                        .filter(|second| Some(*second) != first)
                        .unwrap_or(off_board),
                ]
            })
        })
        .collect()
}

fn sight_between_hexes<'a>(
    geometry: HexGeometry,
    (from, a): (PlotId, Hex),
    (to, b): (PlotId, Hex),
    options: SightOptions,
    facts: impl Fn(PlotId) -> Option<(&'a Plot, bool)>,
) -> Sight {
    let steps = a.distance(b);
    if steps < 2 {
        return Sight::Clear;
    }
    let (Some((source, source_mountain)), Some((target, target_mountain))) =
        (facts(from), facts(to))
    else {
        return Sight::Unconfirmed;
    };
    let (eye, endpoint) = sight_heights(
        (source, source_mountain),
        (target, target_mountain),
        options.elevated_source,
    );
    if steps == 2 {
        let midpoint_sight = |midpoint| {
            let Some(p) = geometry.id_at(midpoint) else {
                return Sight::Blocked;
            };
            let Some((tile, mountain)) = facts(p) else {
                return Sight::Unconfirmed;
            };
            if 2 * sight_obstruction(tile, mountain, options.ignore_woods) < eye + endpoint {
                Sight::Clear
            } else {
                Sight::Blocked
            }
        };
        let dq = b.q - a.q;
        let dr = b.r - a.r;
        if dq % 2 == 0 && dr % 2 == 0 {
            // An integer midpoint rounds to the same hex for both perturbations.
            return midpoint_sight(Hex {
                q: a.q + dq / 2,
                r: a.r + dr / 2,
            });
        }
        let q = f64::from(a.q) + f64::from(dq) * 0.5;
        let r = f64::from(a.r) + f64::from(dr) * 0.5;
        let first = midpoint_sight(round_sight_hex(q - SIGHT_EPSILON, r - SIGHT_EPSILON));
        if first == Sight::Clear {
            return first;
        }
        let second = midpoint_sight(round_sight_hex(q + SIGHT_EPSILON, r + SIGHT_EPSILON));
        return match (first, second) {
            (_, Sight::Clear) => Sight::Clear,
            (Sight::Unconfirmed, _) | (_, Sight::Unconfirmed) => Sight::Unconfirmed,
            _ => Sight::Blocked,
        };
    }
    if steps == 3 {
        let [first, second] = three_step_midpoints(a, b);
        let midpoint_sight = |midpoint, t| {
            let Some(plot) = geometry.id_at(midpoint) else {
                return Sight::Blocked;
            };
            let Some((tile, mountain)) = facts(plot) else {
                return Sight::Unconfirmed;
            };
            if f64::from(sight_obstruction(tile, mountain, options.ignore_woods))
                < f64::from(eye) * (1.0 - t) + f64::from(endpoint) * t
            {
                Sight::Clear
            } else {
                Sight::Blocked
            }
        };
        let first = midpoint_sight(first, 1.0 / 3.0);
        if first == Sight::Blocked {
            return Sight::Blocked;
        }
        return match (first, midpoint_sight(second, 2.0 / 3.0)) {
            (_, Sight::Blocked) => Sight::Blocked,
            (Sight::Unconfirmed, _) | (_, Sight::Unconfirmed) => Sight::Unconfirmed,
            _ => Sight::Clear,
        };
    }
    let mut uncertain = false;
    for epsilon in [-SIGHT_EPSILON, SIGHT_EPSILON] {
        let mut ray_unknown = false;
        let clear = (1..steps).all(|i| {
            let t = f64::from(i) / f64::from(steps);
            let q = f64::from(a.q) + (f64::from(b.q - a.q)) * t + epsilon;
            let r = f64::from(a.r) + (f64::from(b.r - a.r)) * t + epsilon;
            let Some(p) = geometry.id_at(round_sight_hex(q, r)) else {
                return false;
            };
            let Some((tile, mountain)) = facts(p) else {
                ray_unknown = true;
                return true;
            };
            f64::from(sight_obstruction(tile, mountain, options.ignore_woods))
                < f64::from(eye) * (1.0 - t) + f64::from(endpoint) * t
        });
        if clear && !ray_unknown {
            return Sight::Clear;
        }
        uncertain |= clear && ray_unknown;
    }
    if uncertain {
        Sight::Unconfirmed
    } else {
        Sight::Blocked
    }
}

fn three_step_midpoints(a: Hex, b: Hex) -> [Hex; 2] {
    // A distance-three ray has an integral cube coordinate at each third.
    // The other coordinates are integral or round in opposite directions,
    // so both perturbations choose the same hex at each third.
    let round_third = |delta: i32| (delta + delta.signum()) / 3;
    let q = round_third(b.q - a.q);
    let r = round_third(b.r - a.r);
    [
        Hex {
            q: a.q + q,
            r: a.r + r,
        },
        Hex {
            q: b.q - q,
            r: b.r - r,
        },
    ]
}

fn round_sight_hex(q: f64, r: f64) -> Hex {
    let s = -q - r;
    let (mut rq, mut rr, rs) = (q.round(), r.round(), s.round());
    let (dq, dr, ds) = ((rq - q).abs(), (rr - r).abs(), (rs - s).abs());
    if dq > dr && dq > ds {
        rq = -rr - rs;
    } else if dr > ds {
        rr = -rq - rs;
    }
    Hex {
        q: rq as i32,
        r: rr as i32,
    }
}

fn sight_heights(
    (source, source_mountain): (&Plot, bool),
    (target, target_mountain): (&Plot, bool),
    elevated_source: bool,
) -> (i32, i32) {
    let eye = if elevated_source
        || source.hills
        || source.terrain == Terrain::Mountain
        || source_mountain
    {
        4
    } else {
        1
    };
    let endpoint = if target.terrain == Terrain::Mountain || target_mountain {
        4
    } else if target.hills {
        2
    } else {
        1
    };
    (eye, endpoint)
}

fn sight_obstruction(tile: &Plot, mountain_wonder: bool, ignore_woods: bool) -> i32 {
    if tile.terrain == Terrain::Mountain || mountain_wonder {
        4
    } else {
        i32::from(tile.hills) * 2
            + i32::from(
                !ignore_woods && matches!(tile.feature, Some(Feature::Woods | Feature::Rainforest)),
            ) * 2
    }
}

fn fixed_base_appeal(game: &Game, plot: PlotId, tile: &Plot) -> Option<i32> {
    if natural_wonder_at(game, plot).is_some() {
        Some(5)
    } else if tile.terrain == Terrain::Mountain {
        Some(4)
    } else {
        None
    }
}

fn marsh_appeal_feature(feature: Option<Feature>) -> bool {
    matches!(feature, Some(Feature::Marsh | Feature::Rainforest))
}

pub(crate) fn marsh_adjacent_appeal_sources(game: &Game, plot: PlotId, tile: &Plot) -> i32 {
    if fixed_base_appeal(game, plot, tile).is_some() {
        return 0;
    }
    let mut neighbor_ids = [PlotId(0); 6];
    game.board
        .neighbors_into(plot, &mut neighbor_ids)
        .iter()
        .filter(|&&n| {
            marsh_appeal_feature(game.board.get(n).unwrap().feature)
                && natural_wonder_at(game, n).is_none()
        })
        .count() as i32
}

/// Alias for the stock Appeal calculation used by the other plot queries.
pub fn appeal(_rules: &Ruleset, game: &Game, plot: PlotId) -> i16 {
    appeal_value(game, plot)
}

/// Pure Appeal calculation. `Plot.appeal` is an explicit external/local modifier.
/// The adjacent district modifiers are keyed by stock district type.
pub fn appeal_value(game: &Game, plot: PlotId) -> i16 {
    let Some(p) = game.board.get(plot) else {
        return 0;
    };
    let fixed = fixed_base_appeal(game, plot, p);
    let mut neighbor_ids = [PlotId(0); 6];
    let neighbors = game.board.neighbors_into(plot, &mut neighbor_ids);
    let mut score = i32::from(p.appeal) + fixed.unwrap_or(0);
    let mut marsh_appeal_sources = 0;
    if fixed.is_none() {
        score += i32::from(p.river);
        for &n in neighbors {
            let t = game.board.get(n).unwrap();
            // Coast terrain represents both Coast and Lake tiles.
            score += i32::from(t.terrain == Terrain::Coast);
            score -= i32::from(game.world.camps.contains_key(&n));
            let natural_wonder = natural_wonder_at(game, n);
            // Model Forestry Management as a property of the source tile, including across borders.
            score += i32::from(
                crate::diplomacy::forestry_management_source_city(
                    game,
                    n,
                    t,
                    natural_wonder.is_some(),
                )
                .is_some(),
            );
            if let Some((_, k)) = natural_wonder {
                score += i32::from(definition(k).adjacent_appeal);
                continue;
            }
            if t.terrain == Terrain::Mountain {
                score += 1
            }
            score += match t.feature {
                Some(Feature::Woods | Feature::Oasis) => 1,
                feature if marsh_appeal_feature(feature) => {
                    marsh_appeal_sources += 1;
                    -1
                }
                Some(Feature::Floodplains) => -1,
                Some(feature) if feature.is_fire_affected() => -1,
                _ => 0,
            };
            let district = t.district.and_then(|id| game.districts.get(id));
            score -= i32::from(
                t.improvement.as_ref().is_some_and(|i| i.pillaged)
                    || district.is_some_and(|d| d.pillaged),
            );
            if let Some(i) = &t.improvement {
                score += match i.kind {
                    ImprovementKind::Mine
                    | ImprovementKind::Quarry
                    | ImprovementKind::OilWell
                    | ImprovementKind::OffshoreOilRig
                    | ImprovementKind::Airstrip => -1,
                    _ if i.pillaged => 0,
                    ImprovementKind::CityPark => 2,
                    ImprovementKind::Sphinx => 2,
                    ImprovementKind::GolfCourse => 1,
                    ImprovementKind::Pairidaeza
                    | ImprovementKind::Chateau
                    | ImprovementKind::NazcaLine => 1,
                    ImprovementKind::RockHewnChurch => 1,
                    ImprovementKind::IceHockeyRink => 2,
                    _ => 0,
                };
            }
            if t.wonder.is_some() {
                score += 1
            }
            if let Some(d) = district {
                score += match d.kind {
                    DistrictKind::HolySite
                    | DistrictKind::Lavra
                    | DistrictKind::TheaterSquare
                    | DistrictKind::Acropolis
                    | DistrictKind::EntertainmentComplex
                    | DistrictKind::StreetCarnival
                    | DistrictKind::Hippodrome
                    | DistrictKind::WaterPark
                    | DistrictKind::Copacabana
                    | DistrictKind::Preserve
                    | DistrictKind::Dam
                    | DistrictKind::Canal => 1,
                    DistrictKind::IndustrialZone
                    | DistrictKind::Hansa
                    | DistrictKind::Oppidum
                    | DistrictKind::Encampment
                    | DistrictKind::Ikanda
                    | DistrictKind::Thanh
                    | DistrictKind::Aerodrome
                    | DistrictKind::Spaceport => -1,
                    _ => 0,
                };
            }
        }
    }
    if let Some(owner) = p.owner.and_then(|o| game.players.get(o)) {
        // Biosphère benefits the owner's receiving tiles, including at borders.
        // The stock bonus offsets each ordinary Marsh or Rainforest penalty.
        if marsh_appeal_sources > 0
            && game
                .world
                .operational_wonder(BIOSPHERE_KEY)
                .and_then(|city| game.cities.get(city))
                .is_some_and(|c| Some(c.owner) == p.owner)
        {
            score += marsh_appeal_sources * BIOSPHERE_APPEAL_PER_NEIGHBOR;
        }
        if fixed.is_none() && owner.major_civilization() == Some(CivilizationKind::Brazil) {
            score += 2 * neighbors
                .iter()
                .filter(|n| {
                    game.board
                        .get(**n)
                        .is_some_and(|t| t.feature == Some(Feature::Rainforest))
                })
                .count() as i32;
        }
        if fixed.is_none() && owner.leader == Some(LeaderKind::PtolemaicCleopatra) {
            score += 2 * neighbors
                .iter()
                .filter(|n| {
                    game.board
                        .get(**n)
                        .is_some_and(|t| t.feature == Some(Feature::Floodplains))
                })
                .count() as i32;
        }
        if crate::vegetation::old_growth(p)
            && (owner.civics.contains(&CivicId::Conservation)
                || owner.major_civilization() == Some(CivilizationKind::Vietnam)
                    && owner.civics.contains(&CivicId::MedievalFaires))
        {
            score += 1;
        }
        if matches!(
            owner.leader,
            Some(LeaderKind::TeddyRoosevelt | LeaderKind::RoughRiderTeddy)
        ) && game.systems.culture.parks.iter().any(|park| {
            game.cities
                .get(park.city)
                .is_some_and(|c| c.territory.contains(&plot))
        }) {
            score += 1;
        }
        score += stock_flat_wonder_appeal(game, plot, p);
    }
    score.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}
fn has_gift(game: &Game, unit: UnitId, gift: Gift) -> bool {
    game.systems
        .geography
        .unit_gifts
        .get(&unit)
        .is_some_and(|g| g.contains(&gift))
}
pub fn ignores_hills(game: &Game, unit: UnitId) -> bool {
    game.systems
        .geography
        .unit_gifts
        .get(&unit)
        .is_some_and(|gifts| {
            gifts.contains(&Gift::AlpineTraining) || gifts.contains(&Gift::EverestTraining)
        })
}
pub fn combat_bonus(game: &Game, unit: UnitId) -> i32 {
    i32::from(has_gift(game, unit, Gift::SpearOfFionn)) * 5
        + i32::from(
            has_gift(game, unit, Gift::AlpineTraining)
                && game
                    .units
                    .get(unit)
                    .and_then(|u| game.board.get(u.plot))
                    .is_some_and(|p| p.hills),
        ) * 3
}
pub fn movement_bonus(game: &Game, unit: UnitId) -> i32 {
    i32::from(has_gift(game, unit, Gift::MysteriousCurrents))
}
pub fn healing_bonus(game: &Game, unit: UnitId) -> i32 {
    let Some(u) = game.units.get(unit) else {
        return 0;
    };
    if near_dead_sea(game, u.plot) {
        100
    } else {
        i32::from(has_gift(game, unit, Gift::WaterOfLife)) * 10
    }
}

pub(crate) fn round_healing_bonus(game: &Game, unit: UnitId, domain: crate::rules::Domain) -> i32 {
    let Some(unit_plot) = game.units.get(unit).map(|unit| unit.plot) else {
        return 0;
    };
    round_terrain_healing_bonus(game, unit_plot, domain)
        + i32::from(has_gift(game, unit, Gift::WaterOfLife)) * 10
}

pub(crate) fn round_terrain_healing_bonus(
    game: &Game,
    plot: PlotId,
    domain: crate::rules::Domain,
) -> i32 {
    i32::from(domain == crate::rules::Domain::Land && near_dead_sea(game, plot)) * 100
}

fn near_dead_sea(game: &Game, plot: PlotId) -> bool {
    adjacent_instances(game, plot).any(|(_, wonder, _)| wonder.kind == NaturalWonder::DeadSea)
}
pub fn defense_bonus(game: &Game, plot: PlotId) -> i32 {
    natural_wonder_at(game, plot).map_or(0, |(_, k)| match k {
        NaturalWonder::HaLongBay => 10,
        NaturalWonder::Gobustan | NaturalWonder::ChocolateHills => 3,
        NaturalWonder::Pantanal | NaturalWonder::UbsunurHollow => -2,
        _ => 0,
    })
}
pub fn terrain_movement_cost(game: &Game, plot: PlotId) -> i32 {
    crate::query::movement::wonder_surcharge(natural_wonder_at(game, plot).map(|(_, kind)| kind))
}
/// Grants permanent wonder abilities and unlocks Lysefjord promotion choices on entry.
pub fn unit_moved(rules: &Ruleset, game: &mut Game, unit: UnitId) {
    if let Some(plot) = game.units.get(unit).map(|u| u.plot) {
        let sources = UnitGiftSources::new(game);
        grant_unit_abilities(rules, game, unit, plot, true, &sources);
    }
}

/// Waypoints have no occupancy and cannot trigger entry displacement.
pub(crate) fn unit_passed_through(rules: &Ruleset, game: &mut Game, unit: UnitId, plot: PlotId) {
    let sources = UnitGiftSources::new(game);
    grant_unit_abilities(rules, game, unit, plot, false, &sources);
}

fn adjacent_unit_gift(def: &crate::rules::UnitDef, wonder: NaturalWonder) -> Option<Gift> {
    let land_combat = def.domain == Domain::Land && def.melee > 0;
    match wonder {
        NaturalWonder::GiantsCauseway if land_combat => Some(Gift::SpearOfFionn),
        NaturalWonder::Matterhorn if land_combat => Some(Gift::AlpineTraining),
        NaturalWonder::MountEverest if def.class == crate::rules::UnitClass::Religious => {
            Some(Gift::EverestTraining)
        }
        _ => None,
    }
}

pub(crate) fn entry_hill_discount(
    definition: &crate::rules::UnitDef,
    adjacent: impl IntoIterator<Item = NaturalWonder>,
) -> bool {
    adjacent.into_iter().any(|wonder| {
        matches!(
            adjacent_unit_gift(definition, wonder),
            Some(Gift::AlpineTraining | Gift::EverestTraining)
        )
    })
}

pub(crate) fn truth_entry_hill_discount(
    game: &Game,
    definition: &crate::rules::UnitDef,
    plot: PlotId,
) -> bool {
    entry_hill_discount(
        definition,
        adjacent_instances(game, plot).map(|(_, w, _)| w.kind),
    )
}

pub(crate) fn entry_displaces(wonder: NaturalWonder) -> bool {
    wonder == NaturalWonder::BermudaTriangle
}

fn grant_lysefjord_promotion(rules: &Ruleset, game: &mut Game, unit: UnitId, wonder: WonderId) {
    let Some(ship) = game.units.get(unit) else {
        return;
    };
    let visit = FjordVisit {
        wonder,
        kind: ship.kind,
    };
    if game
        .systems
        .geography
        .fjord_visits
        .entry(unit)
        .or_default()
        .insert(visit)
    {
        // Model the free level with a promotion credit, preserving earned XP.
        let _ = crate::tactics::grant_free_promotion(rules, game, unit, 1);
    }
}

/// A ship trained or purchased in a city with an adjacent Harbor receives the
/// promotion even when it deploys from an alternate tile.
pub(crate) fn grant_lysefjord_training_promotions(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    city: CityId,
) {
    let Some(city) = game.cities.get(city) else {
        return;
    };
    let fjords: BTreeSet<_> = city
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| {
            crate::production::district_operational(d)
                && is_district(rules, d.kind, DistrictKind::Harbor)
        })
        .flat_map(|d| adjacent_instances(game, d.plot))
        .filter_map(|(id, wonder, _)| (wonder.kind == NaturalWonder::Lysefjord).then_some(id))
        .collect();
    for id in fjords {
        grant_lysefjord_promotion(rules, game, unit, id);
    }
}

#[derive(Default)]
struct UnitGiftSources {
    adjacent: Vec<(WonderId, NaturalWonder)>,
    fountain: bool,
    bermuda: bool,
}

impl UnitGiftSources {
    fn new(game: &Game) -> Self {
        let mut sources = Self::default();
        for (&id, wonder) in &game.systems.geography.wonders {
            match wonder.kind {
                NaturalWonder::GiantsCauseway
                | NaturalWonder::Matterhorn
                | NaturalWonder::MountEverest
                | NaturalWonder::Lysefjord => sources.adjacent.push((id, wonder.kind)),
                NaturalWonder::FountainOfYouth => sources.fountain = true,
                NaturalWonder::BermudaTriangle => sources.bermuda = true,
                _ => {}
            }
        }
        sources
    }
}

fn grant_unit_abilities(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    plot: PlotId,
    entered: bool,
    sources: &UnitGiftSources,
) {
    let Some(u) = game.units.get(unit) else {
        return;
    };
    let Some(def) = rules.units.get(u.kind) else {
        return;
    };
    let land_combat = def.domain == Domain::Land && def.melee > 0;
    let naval = def.domain == Domain::Sea && def.melee > 0;
    let mut gifts = Vec::new();
    let mut neighbors = [PlotId(0); 6];
    let mut neighbor_count = None;
    for &(id, kind) in &sources.adjacent {
        let gift = adjacent_unit_gift(def, kind);
        let promotion = naval && kind == NaturalWonder::Lysefjord;
        if gift.is_none() && !promotion {
            continue;
        }
        let count = *neighbor_count
            .get_or_insert_with(|| game.board.neighbors_into(plot, &mut neighbors).len());
        let tiles = &game.systems.geography.wonders[&id].tiles;
        if neighbors[..count].iter().any(|p| tiles.contains(p)) {
            gifts.extend(gift);
            if promotion {
                grant_lysefjord_promotion(rules, game, unit, id);
            }
        }
    }
    if (land_combat && sources.fountain || entered && sources.bermuda)
        && let Some((_, k)) = natural_wonder_at(game, plot)
    {
        match k {
            NaturalWonder::FountainOfYouth if land_combat => gifts.push(Gift::WaterOfLife),
            k if entered && entry_displaces(k) => {
                if naval {
                    gifts.push(Gift::MysteriousCurrents)
                }
                let mut candidates: Vec<_> = game
                    .board
                    .ids()
                    .filter(|p| {
                        game.board
                            .get(*p)
                            .is_some_and(|t| t.terrain == Terrain::Ocean)
                            && natural_wonder_at(game, *p).is_none()
                            && !game.units.iter().any(|(_, u)| u.plot == *p)
                    })
                    .collect();
                // Destination distribution is this simulator's explicit approximation; gameplay RNG only.
                candidates.sort_by_key(|p| {
                    (
                        std::cmp::Reverse(game.board.distance(plot, *p).unwrap_or(0)),
                        *p,
                    )
                });
                let far = candidates.len().div_ceil(4);
                if far > 0 {
                    let n = game.rng.gameplay.below(far as u32).unwrap();
                    crate::tactics::detach_unit(rules, game, unit);
                    game.units
                        .relocate(unit, candidates[n as usize])
                        .unwrap()
                        .mark_activity();
                }
            }
            _ => {}
        }
    }
    game.systems
        .geography
        .unit_gifts
        .entry(unit)
        .or_default()
        .extend(gifts);
}
pub fn refresh_discoveries(rules: &Ruleset, game: &mut Game) {
    let observers = game.players.ids().collect();
    refresh_discoveries_with_passage(
        rules,
        game,
        observers,
        None,
        &BTreeSet::new(),
        &SightMembership::default(),
        None,
        None,
    );
}

/// The satellite charts every Natural Wonder in stable ID order.
pub(crate) fn discover_satellite_wonders(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let wonders: Vec<_> = game.systems.geography.wonders.keys().copied().collect();
    for id in wonders {
        register_natural_wonder_discovery(rules, game, actor, id);
    }
}

fn register_natural_wonder_discovery(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    id: WonderId,
) -> bool {
    let geography = &mut game.systems.geography;
    if !geography
        .knowledge
        .entry(actor)
        .or_default()
        .wonders
        .insert(id)
    {
        return false;
    }
    let major = game
        .players
        .get(actor)
        .is_some_and(|p| p.kind == PlayerKind::Major);
    let first = major && !geography.first_discoverers.contains_key(&id);
    if major {
        geography.first_discoverers.entry(id).or_insert(actor);
    }
    geography.discoveries.push(Discovery::NaturalWonder {
        player: actor,
        wonder: id,
        first,
    });
    if major {
        let kind = geography.wonders[&id].kind;
        crate::environment::historic_moment(
            game,
            actor,
            crate::environment::HistoricMoment::NaturalWonder { key: kind },
        );
    }
    crate::diplomacy::on_natural_wonder_discovered(rules, game, actor);
    crate::research_boosts::record(
        game,
        actor,
        crate::research_boosts::Event::Occurred(
            crate::research_boosts::Historical::NaturalWonderDiscovered,
        ),
    );
    true
}

fn visible_continents<'a>(
    continents: &'a BTreeMap<PlotId, ContinentId>,
    plots: &'a SightMembership,
) -> impl Iterator<Item = ContinentId> + 'a {
    let mut mapped = continents.range(plots.first().unwrap_or(PlotId(0))..);
    let mut next = mapped.next();
    plots.iter().filter_map(move |plot| {
        // Sweep nearby entries in order and seek past gaps between sight regions.
        if next.is_some_and(|(&ahead, _)| plot.0.saturating_sub(ahead.0) > 16) {
            mapped = continents.range(plot..);
            next = mapped.next();
        }
        while next.is_some_and(|(&ahead, _)| ahead < plot) {
            next = mapped.next();
        }
        next.filter(|&(&ahead, _)| ahead == plot).map(|(_, &id)| id)
    })
}

/// Sight already checked against the continent stamps in an exclusive decision
/// session. The stamps are assigned during map setup.
pub(crate) type SurveyedContinentSight = BTreeMap<PlayerId, Shared<SightMembership>>;

pub(crate) struct DiscoveryChanges<'a> {
    /// Newly observed plots in ascending order with duplicates removed.
    pub(crate) observed: &'a BTreeMap<PlayerId, Vec<PlotId>>,
    pub(crate) units: &'a BTreeSet<UnitId>,
    pub(crate) cities: &'a [CityId],
    pub(crate) wonder_plots: &'a BTreeSet<PlotId>,
}

pub(crate) fn refresh_discoveries_with_passage(
    rules: &Ruleset,
    game: &mut Game,
    observers: Vec<PlayerId>,
    passage: Option<&crate::visibility::PassageSight>,
    passage_players: &BTreeSet<PlayerId>,
    journey_sight: &SightMembership,
    mut surveyed: Option<&mut SurveyedContinentSight>,
    changes: Option<DiscoveryChanges<'_>>,
) {
    let sources = UnitGiftSources::new(game);
    if let Some(changes) = &changes {
        settle_geographic_effects(rules, game, changes, &sources);
    } else {
        refresh_city_effects(game);
        let has_passive_gifts = sources.fountain || !sources.adjacent.is_empty();
        if has_passive_gifts {
            let units: Vec<_> = game.units.ids().collect();
            for unit in units {
                let plot = game.units.get(unit).unwrap().plot;
                grant_unit_abilities(rules, game, unit, plot, false, &sources);
            }
        }
        game.systems
            .geography
            .unit_gifts
            .retain(|id, _| game.units.contains(*id));
        game.systems
            .geography
            .fjord_visits
            .retain(|id, _| game.units.contains(*id));
        let gifts = &mut game.systems.geography.unit_gifts;
        // Undefined fixture units have no gift record.
        if !has_passive_gifts && gifts.len() != game.units.len() {
            for (id, unit) in game.units.iter() {
                if rules.units.get(unit.kind).is_some() {
                    gifts.entry(id).or_default();
                }
            }
        }
    }
    for actor in observers {
        let p = game.players.get(actor).unwrap();
        let major = p.kind == PlayerKind::Major;
        let journey = passage_players.contains(&actor).then_some(journey_sight);
        let added = changes
            .as_ref()
            .and_then(|changes| changes.observed.get(&actor));
        let geography = &mut game.systems.geography;
        for retired in geography.retired_wonders.values_mut() {
            if let std::collections::btree_map::Entry::Occupied(mut remembered) =
                retired.remembered.entry(actor)
            {
                remembered.get_mut().retain(|plot| {
                    if let Some(added) = added {
                        added.binary_search(plot).is_err()
                    } else {
                        !p.visible.contains(plot)
                            && !journey.is_some_and(|plots| plots.contains(plot))
                    }
                });
                if remembered.get().is_empty() {
                    remembered.remove();
                }
            }
        }
        let knowledge = geography.knowledge.entry(actor).or_default();
        if knowledge.home_continent.is_none() {
            let home_plot = p
                .capital
                .and_then(|c| game.cities.get(c))
                .map(|c| c.plot)
                .or_else(|| {
                    game.units
                        .iter()
                        .find(|(_, unit)| unit.owner == actor)
                        .map(|(_, unit)| unit.plot)
                });
            knowledge.home_continent =
                home_plot.and_then(|plot| geography.continents.get(&plot).copied());
        }
        let needs_home = knowledge.home_continent.is_none();
        let mut new_continents = BTreeSet::new();
        // Valid geography names every mapped continent and every known continent.
        let remaining = geography
            .continent_names
            .len()
            .saturating_sub(knowledge.continents.len());
        if needs_home || remaining > 0 {
            let mut first_seen = None;
            // An ocean start can still need the lowest visible continent as
            // home. A journey also checks its observed plots in full.
            let previous = surveyed
                .as_deref()
                .filter(|_| !needs_home && journey.is_none())
                .and_then(|surveyed| surveyed.get(&actor));
            let same_sight =
                previous.is_some_and(|previous| std::ptr::eq(&**previous, &*p.visible));
            let mut discover = |id| {
                if needs_home && first_seen.is_none_or(|first| id < first) {
                    first_seen = Some(id);
                }
                !knowledge.continents.contains(&id)
                    && new_continents.insert(id)
                    && !needs_home
                    && new_continents.len() == remaining
            };
            if let Some(added) = added.filter(|_| !needs_home) {
                added
                    .iter()
                    .filter_map(|plot| geography.continents.get(plot).copied())
                    .any(&mut discover);
            } else if let Some(previous) = previous {
                if !same_sight {
                    p.visible
                        .difference(previous)
                        .filter_map(|plot| geography.continents.get(&plot).copied())
                        .any(discover);
                }
            } else {
                std::iter::once(&*p.visible)
                    .chain(journey)
                    .flat_map(|plots| visible_continents(&geography.continents, plots))
                    .any(&mut discover);
            }
            // Ocean starts may first see a continent without standing on land.
            knowledge.home_continent = knowledge.home_continent.or(first_seen);
            // Only remember a complete survey. A scan can stop as soon as
            // it accounts for every remaining continent.
            if !same_sight
                && knowledge.home_continent.is_some()
                && new_continents.len() < remaining
                && let Some(surveyed) = surveyed.as_deref_mut()
            {
                surveyed.insert(actor, p.visible.clone());
            }
        }
        let home = knowledge.home_continent;
        for id in new_continents {
            game.systems
                .geography
                .knowledge
                .get_mut(&actor)
                .unwrap()
                .continents
                .insert(id);
            let foreign = home.is_some_and(|h| h != id);
            if major {
                crate::environment::historic_moment(
                    game,
                    actor,
                    crate::environment::HistoricMoment::Continent { id },
                );
            }
            game.systems
                .geography
                .discoveries
                .push(Discovery::Continent {
                    player: actor,
                    continent: id,
                    foreign,
                });
            if foreign {
                crate::research_boosts::record(
                    game,
                    actor,
                    crate::research_boosts::Event::Occurred(
                        crate::research_boosts::Historical::ContinentDiscovered,
                    ),
                );
            }
        }
        let visible = &game.players.get(actor).unwrap().visible;
        let geography = &game.systems.geography;
        let known = &geography.knowledge[&actor].wonders;
        let seen: BTreeSet<_> = if let Some(added) = added {
            added
                .iter()
                .filter_map(|&plot| geography.wonders.at(plot).map(|(id, _)| id))
                .filter(|id| !known.contains(id))
                .collect()
        } else {
            geography
                .wonders
                .iter()
                .filter(|(id, wonder)| {
                    !known.contains(id)
                        && wonder.tiles.iter().any(|p| {
                            visible.contains(p) || journey.is_some_and(|plots| plots.contains(p))
                        })
                })
                .map(|(&id, _)| id)
                .collect()
        };
        for id in seen {
            if !register_natural_wonder_discovery(rules, game, actor, id) {
                continue;
            }
            let tiles = &game.systems.geography.wonders[&id].tiles;
            let explorer = game
                .units
                .iter()
                .filter(|(_, u)| {
                    u.owner == actor
                        && rules
                            .units
                            .get(u.kind)
                            .is_some_and(|d| d.class == crate::rules::UnitClass::Recon)
                })
                .find(|(unit, u)| {
                    let sees = |from| {
                        tiles.iter().any(|p| {
                            game.board
                                .distance(from, *p)
                                .is_some_and(|d| d <= rules.units[u.kind].sight)
                                && line_of_sight(game, from, *p)
                        })
                    };
                    sees(u.plot)
                        || passage.is_some_and(|passage| {
                            passage.actor == actor
                                && passage.participants.contains(unit)
                                && passage.waypoints.iter().any(|waypoint| sees(waypoint.plot))
                        })
                })
                .map(|(id, _)| id);
            if let Some(unit) = explorer {
                crate::tactics::award_recon_discovery_experience(
                    rules,
                    game,
                    unit,
                    crate::modifier::recipient::ReconDiscovery::NaturalWonder,
                );
            }
        }
    }
}
fn settle_geographic_effects(
    rules: &Ruleset,
    game: &mut Game,
    changes: &DiscoveryChanges<'_>,
    sources: &UnitGiftSources,
) {
    // Wonder edits can affect a city without editing the city's territory.
    refresh_city_effects_for(
        game,
        changes.wonder_plots.is_empty().then_some(changes.cities),
    );
    let mut units = changes.units.clone();
    for &plot in changes.wonder_plots {
        units.extend(game.units.units_at(plot).map(|(unit, _)| unit));
        for neighbor in game.board.neighbors(plot) {
            units.extend(game.units.units_at(neighbor).map(|(unit, _)| unit));
        }
    }
    for unit in units {
        if let Some(state) = game.units.get(unit) {
            grant_unit_abilities(rules, game, unit, state.plot, false, sources);
        } else {
            game.systems.geography.unit_gifts.remove(&unit);
            game.systems.geography.fjord_visits.remove(&unit);
        }
    }
}

pub fn turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    refresh_city_effects(game);
    let zhangye = game.systems.geography.wonders.values().any(|w| {
        w.kind == NaturalWonder::ZhangyeDanxia
            && w.tiles
                .iter()
                .any(|p| game.board.get(*p).is_some_and(|t| t.owner == Some(actor)))
    });
    if zhangye {
        for class in [
            crate::culture::Class::General,
            crate::culture::Class::Merchant,
        ] {
            crate::culture::earn_person_points(rules, game, actor, class, 200);
        }
    }
    let units: Vec<_> = game
        .units
        .iter()
        .filter(|(_, u)| u.owner == actor)
        .map(|(id, _)| id)
        .collect();
    let sources = UnitGiftSources::new(game);
    for id in units {
        let plot = game.units.get(id).unwrap().plot;
        grant_unit_abilities(rules, game, id, plot, false, &sources);
    }
    game.systems
        .geography
        .unit_gifts
        .retain(|id, _| game.units.get(*id).is_some());
    game.systems
        .geography
        .fjord_visits
        .retain(|id, _| game.units.get(*id).is_some());
}
pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    river_names::validate(rules, game)?;
    terrain_territories::validate(rules, game)?;
    water::validate_territories(rules, game)?;
    let s = &game.systems.geography;
    if let Some(regions) = &s.map_regions {
        regions.validate(&game.board)?;
    }
    let mut plots = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    for (p, c) in &s.continents {
        if game.board.get(*p).is_none() || !s.continent_names.contains_key(c) {
            return Err("invalid continent identity".into());
        }
    }
    for w in s.wonders.values() {
        let d = definition(w.kind);
        if !kinds.insert(w.kind)
            || w.tiles.len() != d.shape.offsets().len()
            || !footprint_valid(&game.board, &w.tiles, d.shape)
        {
            return Err("invalid natural wonder instance".into());
        }
        for p in &w.tiles {
            if game
                .board
                .get(*p)
                .is_none_or(|tile| tile.feature == Some(Feature::Ice))
                || !plots.insert(*p)
            {
                return Err("overlapping/outside natural wonder".into());
            }
        }
    }
    let exists = |id: &WonderId| s.wonders.contains_key(id) || s.retired_wonders.contains_key(id);
    for (id, retired) in &s.retired_wonders {
        let definition = definition(retired.instance.kind);
        if s.wonders.contains_key(id)
            || retired.instance.tiles.len() != definition.shape.offsets().len()
            || !footprint_valid(&game.board, &retired.instance.tiles, definition.shape)
            || retired.remembered.iter().any(|(actor, plots)| {
                plots.is_empty()
                    || !plots.is_subset(&retired.instance.tiles)
                    || game
                        .players
                        .get(*actor)
                        .is_none_or(|p| !plots.iter().all(|plot| p.discovered.contains(plot)))
                    || s.knowledge
                        .get(actor)
                        .is_none_or(|knowledge| !knowledge.wonders.contains(id))
            })
        {
            return Err("invalid retired Natural Wonder".into());
        }
    }
    for (p, k) in &s.knowledge {
        if game.players.get(*p).is_none()
            || k.continents
                .iter()
                .any(|c| !s.continent_names.contains_key(c))
            || k.wonders.iter().any(|w| !exists(w))
            || k.home_continent
                .is_some_and(|c| !s.continent_names.contains_key(&c))
        {
            return Err("invalid geography knowledge".into());
        }
    }
    if s.city_home_continents.iter().any(|(player, continent)| {
        !game.players.contains(*player)
            || continent.is_some_and(|id| !s.continent_names.contains_key(&id))
    }) {
        return Err("invalid city home continent".into());
    }
    if s.foreign_airfields_built
        .iter()
        .any(|p| game.players.get(*p).is_none())
    {
        return Err("orphan airfield construction history".into());
    }
    if s.first_discoverers
        .iter()
        .any(|(w, p)| !exists(w) || game.players.get(*p).is_none())
        || s.unit_gifts.keys().any(|u| game.units.get(*u).is_none())
        || s.fjord_visits.keys().any(|u| game.units.get(*u).is_none())
        || s.pamukkale_amenities
            .iter()
            .any(|(c, n)| game.cities.get(*c).is_none() || !(1..=2).contains(n))
    {
        return Err("orphan geography effect reference".into());
    }
    if s.fjord_visits.values().flatten().any(|visit| {
        s.wonders
            .get(&visit.wonder)
            .or_else(|| s.retired_wonders.get(&visit.wonder).map(|w| &w.instance))
            .is_none_or(|wonder| wonder.kind != NaturalWonder::Lysefjord)
    }) {
        return Err("invalid Lysefjord visit wonder".into());
    }
    Ok(())
}
/// Public qualitative volcano differences mapped to explicit simulator quantities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolcanoProfile {
    /// Volcanic natural wonders stay active between eruptions.
    pub active: bool,
    pub fertility_food: i32,
    pub fertility_production: i32,
    pub population_loss: u32,
    pub eruption_weight: u32,
    pub district_damage: bool,
    pub minimum_severity: u32,
    pub maximum_severity: u32,
}
pub fn volcano_profile(game: &Game, plot: PlotId) -> Option<VolcanoProfile> {
    natural_wonder_at(game, plot).and_then(|(_, kind)| VolcanoProfile::for_wonder(kind))
}

impl VolcanoProfile {
    pub(crate) fn for_wonder(kind: NaturalWonder) -> Option<Self> {
        match kind {
            NaturalWonder::MountVesuvius => Some(VolcanoProfile {
                active: true,
                fertility_food: 200,
                fertility_production: 200,
                population_loss: 3,
                eruption_weight: 3,
                district_damage: false,
                minimum_severity: 3,
                maximum_severity: 3,
            }),
            NaturalWonder::Eyjafjallajokull => Some(VolcanoProfile {
                active: true,
                fertility_food: 100,
                fertility_production: 100,
                population_loss: 1,
                eruption_weight: 1,
                district_damage: true,
                minimum_severity: 2,
                maximum_severity: 3,
            }),
            NaturalWonder::MountKilimanjaro => Some(VolcanoProfile {
                active: true,
                fertility_food: 100,
                fertility_production: 0,
                population_loss: 1,
                eruption_weight: 1,
                district_damage: false,
                minimum_severity: 1,
                maximum_severity: 2,
            }),
            _ => None,
        }
    }
}

pub fn combat_bonus_at(game: &Game, unit: UnitId, plot: PlotId) -> i32 {
    i32::from(has_gift(game, unit, Gift::SpearOfFionn)) * 5
        + i32::from(
            has_gift(game, unit, Gift::AlpineTraining)
                && game.board.get(plot).is_some_and(|p| p.hills),
        ) * 3
}
/// Formation creation preserves the surviving formation's permanent wonder gifts.
pub fn merge_unit_effects(game: &mut Game, survivor: UnitId, consumed: UnitId) {
    if let Some(gifts) = game.systems.geography.unit_gifts.remove(&consumed) {
        game.systems
            .geography
            .unit_gifts
            .entry(survivor)
            .or_default()
            .extend(gifts);
    }
    // The surviving unit's own visit identity controls whether the formation may revisit Lysefjord.
    game.systems.geography.fjord_visits.remove(&consumed);
}
/// The first capital's continent survives conquest, relocation, and razing.
pub fn original_capital_continent(game: &Game, actor: PlayerId) -> Option<ContinentId> {
    let player = game.players.get(actor)?;
    player
        .capital_identity
        .map(|identity| identity.first_founded_plot)
        .or_else(|| {
            player
                .capital
                .and_then(|id| game.cities.get(id))
                .map(|c| c.plot)
        })
        .and_then(|plot| continent(game, plot))
        .or_else(|| {
            game.systems
                .geography
                .knowledge
                .get(&actor)
                .and_then(|k| k.home_continent)
        })
}

pub(crate) fn city_home_continent(game: &Game, actor: PlayerId) -> Option<ContinentId> {
    if let Some(&home) = game.systems.geography.city_home_continents.get(&actor) {
        return home;
    }
    // Older snapshots retain the first founded plot but have no city-home record.
    let plot = game
        .players
        .get(actor)?
        .capital_identity?
        .first_founded_plot;
    continent(game, plot)
}

pub(crate) fn record_city_home_continent(game: &mut Game, city: CityId) {
    let Some(state) = game.cities.get(city) else {
        return;
    };
    let actor = state.owner;
    if game.players.get(actor).unwrap().cities.as_slice() == [city] {
        let home = continent(game, state.plot);
        game.systems
            .geography
            .city_home_continents
            .insert(actor, home);
    }
}

pub(crate) fn current_capital_continent(game: &Game, actor: PlayerId) -> Option<ContinentId> {
    let city = game.cities.get(game.players.get(actor)?.capital?)?;
    continent(game, city.plot)
}
fn district_family(rules: &Ruleset, kind: DistrictKind) -> DistrictKind {
    rules
        .unique_districts
        .get(kind)
        .and_then(|d| d.replaces)
        .unwrap_or(kind)
}
pub fn on_event(rules: &Ruleset, game: &mut Game, event: &crate::engine::GameEvent) {
    use crate::engine::GameEvent;
    let (actor, plot) = match event {
        GameEvent::CityFounded { city, .. } => {
            record_city_home_continent(game, *city);
            return;
        }
        // Rapid Deployment records actual construction events.
        GameEvent::ProductionCompleted {
            actor,
            city,
            item: Production::District { kind, plot, .. },
            ..
        } if district_family(rules, *kind) == DistrictKind::Aerodrome
            && game.cities.get(*city).is_some_and(|c| c.owner == *actor)
            && game.districts.iter().any(|(_, d)| {
                d.city == *city
                    && d.plot == *plot
                    && district_family(rules, d.kind) == DistrictKind::Aerodrome
            }) =>
        {
            (*actor, *plot)
        }
        GameEvent::ImprovementBuilt { actor, plot, kind }
            if rules.improvement_base(*kind) == ImprovementKind::Airstrip
                && game
                    .board
                    .get(*plot)
                    .and_then(|p| p.improvement.as_ref())
                    .is_some_and(|i| {
                        rules.improvement_base(i.kind) == ImprovementKind::Airstrip
                    }) =>
        {
            (*actor, *plot)
        }
        _ => return,
    };
    if let Some(home) = original_capital_continent(game, actor)
        && continent(game, plot).is_some_and(|id| id != home)
        && game.systems.geography.foreign_airfields_built.insert(actor)
    {
        crate::research_boosts::mark(game, actor, crate::research_boosts::Source::ForeignAirfield);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::{GameConfig, new_game};

    #[test]
    fn setup_wonder_lookups_preserve_overlap_order_and_resource_adjacency() {
        let board = Board::new(8, 4, true, Plot::default());
        let shared = PlotId(0);
        let adjacent_across_seam = PlotId(7);
        let distant = PlotId(16);
        let mut wonders: NaturalWonderMap = BTreeMap::from([
            (
                WonderId(3),
                WonderInstance {
                    kind: NaturalWonder::Yosemite,
                    tiles: [shared].into(),
                },
            ),
            (
                WonderId(2),
                WonderInstance {
                    kind: NaturalWonder::TorresDelPaine,
                    tiles: [shared].into(),
                },
            ),
            (
                WonderId(1),
                WonderInstance {
                    kind: NaturalWonder::MountEverest,
                    tiles: [shared].into(),
                },
            ),
        ])
        .into();

        assert_eq!(
            wonders.at(shared),
            Some((WonderId(1), NaturalWonder::MountEverest))
        );
        assert_eq!(
            wonders.last_at(shared),
            Some((WonderId(3), NaturalWonder::Yosemite))
        );
        assert!(wonders.last_at(adjacent_across_seam).is_none());
        assert!(!wonder_allows_generated_resource(&wonders, &board, shared));
        assert!(!wonder_allows_generated_resource(
            &wonders,
            &board,
            adjacent_across_seam,
        ));
        assert!(wonder_allows_generated_resource(&wonders, &board, distant));

        wonders.remove(&WonderId(2));
        assert!(wonder_allows_generated_resource(
            &wonders,
            &board,
            adjacent_across_seam,
        ));
    }

    #[test]
    fn wonder_yield_sources_match_direct_yields_on_overlapping_wrapped_footprints() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        for (width, wrap) in [(1, true), (2, true), (9, true), (9, false)] {
            game.board = Board::new(width, 12, wrap, Plot::default());
            game.world.era = Era::Atomic;
            let center = PlotId(6 * width);
            let adjacent = game.board.neighbors(center);
            let a = adjacent[0];
            let b = if wrap && width > 2 {
                PlotId(center.0 + width - 1)
            } else {
                adjacent[1]
            };
            assert!(adjacent.contains(&b));
            let tile = game.board.get_mut(center).unwrap();
            tile.terrain = Terrain::Coast;
            tile.hills = true;

            let mut wonders = BTreeMap::new();
            for (id, kind, tiles) in [
                (8, NaturalWonder::TorresDelPaine, [a, b]),
                (7, NaturalWonder::TorresDelPaine, [a, b]),
                (5, NaturalWonder::Yosemite, [center, b]),
                (4, NaturalWonder::Paititi, [a, b]),
                (1, NaturalWonder::EyeOfTheSahara, [center, a]),
                (0, NaturalWonder::Uluru, [a, b]),
            ] {
                wonders.insert(
                    WonderId(id),
                    WonderInstance {
                        kind,
                        tiles: tiles.into(),
                    },
                );
            }
            let fringe = PlotId(0);
            assert_eq!(game.board.distance(center, fringe), Some(6));
            wonders.insert(
                WonderId(9),
                WonderInstance {
                    kind: NaturalWonder::MountKilimanjaro,
                    tiles: [fringe].into(),
                },
            );
            game.systems.geography.wonders = wonders.into();
            assert_eq!(
                natural_wonder_at(&game, a),
                Some((WonderId(0), NaturalWonder::Uluru))
            );
            remove_wonder(&mut game, WonderId(0));
            assert_eq!(
                natural_wonder_at(&game, a),
                Some((WonderId(1), NaturalWonder::EyeOfTheSahara))
            );

            let geometry = game.board.geometry();
            let city = City {
                territory: [center, a, PlotId(width - 1)].into(),
                ..City::default()
            };
            let wonders = wonder_yield_sources(&game);

            let expected = Yields {
                food: 200,
                production: 500,
                gold: 800,
                science: 400,
                culture: 400,
                faith: 0,
            };
            assert_eq!(
                wonders
                    .at(&game, center, game.board.get(center).unwrap())
                    .unwrap()
                    .yields,
                expected
            );
            for &plot in &city.territory {
                assert_eq!(
                    wonders
                        .at(&game, plot, game.board.get(plot).unwrap())
                        .map_or(Yields::ZERO, |wonder| wonder.yields),
                    tile_yields(&rules, &game, plot),
                );
            }
            for plot in (0..width * game.board.height).map(PlotId) {
                match geometry.distance(center, plot).unwrap() {
                    distance @ 0..=6 => {
                        assert_eq!(
                            wonders.kind_at(plot),
                            natural_wonder_at(&game, plot).map(|(_, kind)| kind),
                        );
                        if distance <= 5 {
                            assert_eq!(
                                wonders
                                    .at(&game, plot, game.board.get(plot).unwrap())
                                    .map_or(Yields::ZERO, |wonder| wonder.yields),
                                tile_yields(&rules, &game, plot),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn wonder_yield_sources_track_topology_and_keep_live_yields() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(4, 3, true, Plot::default());
        let recipient = PlotId(4);
        let seam = PlotId(7);
        let sparse = PlotId(u32::MAX);
        let eye = WonderId(8);
        let torres = WonderId(u32::MAX);
        game.systems.geography.wonders = BTreeMap::from([
            (
                eye,
                WonderInstance {
                    kind: NaturalWonder::EyeOfTheSahara,
                    tiles: [recipient, sparse].into(),
                },
            ),
            (
                torres,
                WonderInstance {
                    kind: NaturalWonder::TorresDelPaine,
                    tiles: [seam].into(),
                },
            ),
        ])
        .into();
        let sources = wonder_yield_sources(&game);
        assert_eq!(sources.kind_at(sparse), Some(NaturalWonder::EyeOfTheSahara));
        assert_eq!(
            sources.sources_at(recipient).unwrap().1,
            &[(torres, NaturalWonder::TorresDelPaine, 1)]
        );

        let yields = |game: &Game, sources: &NaturalWonderYieldSources| {
            sources
                .at(game, recipient, game.board.get(recipient).unwrap())
                .unwrap()
                .yields
        };
        let ancient = yields(&game, &sources);
        game.world.era = Era::Atomic;
        let tile = game.board.get_mut(recipient).unwrap();
        tile.terrain = Terrain::Coast;
        tile.hills = true;
        let unchanged = wonder_yield_sources(&game);
        assert!(std::ptr::eq(&*sources, &*unchanged));
        assert_eq!(yields(&game, &unchanged).science, ancient.science + 300);
        assert_eq!(yields(&game, &unchanged).gold, ancient.gold + 100);
        assert_eq!(
            yields(&game, &unchanged),
            tile_yields(&rules, &game, recipient)
        );

        let mut edited = game.clone();
        edited.board.wrap_x = false;
        let unwrapped = wonder_yield_sources(&edited);
        assert!(unwrapped.sources_at(recipient).unwrap().1.is_empty());
        assert_eq!(sources.sources_at(recipient).unwrap().1.len(), 1);

        edited.board.wrap_x = true;
        edited.board.height = 1;
        assert!(
            wonder_yield_sources(&edited)
                .sources_at(recipient)
                .unwrap()
                .1
                .is_empty()
        );
        edited.board.height = 3;
        edited.board.width = 2;
        assert!(
            wonder_yield_sources(&edited)
                .sources_at(recipient)
                .unwrap()
                .1
                .is_empty()
        );
        edited.board.width = 4;
        assert_eq!(
            wonder_yield_sources(&edited)
                .sources_at(recipient)
                .unwrap()
                .1
                .len(),
            1
        );

        // Only a source with physical storage emits. Its targets are geometry IDs.
        edited.board.plots = vec![Plot::default(); 5].into();
        let shortened = wonder_yield_sources(&edited);
        assert_eq!(shortened.kind_at(seam), Some(NaturalWonder::TorresDelPaine));
        assert!(shortened.sources_at(recipient).unwrap().1.is_empty());
        assert_ne!(
            yields(&edited, &shortened),
            tile_yields(&rules, &edited, recipient)
        );

        let wonders = &mut edited.systems.geography.wonders;
        wonders.get_mut(&torres).unwrap().tiles = [PlotId(0)].into();
        wonders.get_mut(&eye).unwrap().kind = NaturalWonder::Yosemite;
        let changed = wonder_yield_sources(&edited);
        assert_eq!(changed.kind_at(seam), None);
        assert_eq!(changed.kind_at(recipient), Some(NaturalWonder::Yosemite));
        assert_eq!(changed.sources_at(recipient).unwrap().1.len(), 1);
        // The map remains a transparent ID-to-instance map in saves.
        let saved = serde_json::to_value(&edited.systems.geography.wonders).unwrap();
        assert_eq!(saved.as_object().unwrap().len(), 2);
        edited.systems.geography.wonders = serde_json::from_value(saved).unwrap();
        let loaded = wonder_yield_sources(&edited);
        assert_eq!(yields(&edited, &changed), yields(&edited, &loaded));
        edited.systems.geography.wonders = NaturalWonderMap::default();
        assert!(
            wonder_yield_sources(&edited)
                .sources_at(recipient)
                .is_none()
        );
    }

    #[test]
    fn compiled_short_sight_uses_absolute_coordinates_for_cube_rounding() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(8, 4, true, Plot::default());
        game.systems.geography.wonders.clear();
        let geometry = game.board.geometry();
        for q in [-1, 0] {
            let p = geometry.id_at(Hex { q, r: 1 }).unwrap();
            game.board.get_mut(p).unwrap().feature = Some(Feature::Woods);
        }
        let ground = GroundSight::rebuild(&game, None, true).unwrap();

        // The first origin's perturbations both select the wooded midpoint.
        // The translated ray has a second midpoint on clear terrain.
        for (q, expected) in [(0, false), (1, true)] {
            let from = Hex { q, r: 1 };
            let to = Hex { q: q - 1, r: 0 };
            let from = (geometry.id_at(from).unwrap(), from);
            let to = (geometry.id_at(to).unwrap(), to);
            assert_eq!(line_of_sight(&game, from.0, to.0), expected);
            assert_eq!(
                ground.unobstructed_in_radius(&game.board, from, to, 2, false),
                expected
            );
            assert!(ground.unobstructed_in_radius(&game.board, from, to, 2, true));
        }
    }

    #[test]
    fn three_step_midpoints_match_both_rounded_rays() {
        for a in [
            Hex { q: 0, r: 0 },
            Hex { q: 2, r: 7 },
            Hex { q: -17, r: 31 },
            Hex { q: 4, r: -18 },
            Hex {
                q: i32::MIN + 3,
                r: i32::MAX - 3,
            },
        ] {
            for dq in -3i32..=3 {
                for dr in -3i32..=3 {
                    if dq.abs().max(dr.abs()).max((dq + dr).abs()) != 3 {
                        continue;
                    }
                    let b = Hex {
                        q: a.q + dq,
                        r: a.r + dr,
                    };
                    for epsilon in [-SIGHT_EPSILON, SIGHT_EPSILON] {
                        let reference = [1.0 / 3.0, 2.0 / 3.0].map(|t| {
                            round_sight_hex(
                                f64::from(a.q) + f64::from(dq) * t + epsilon,
                                f64::from(a.r) + f64::from(dr) * t + epsilon,
                            )
                        });
                        assert_eq!(three_step_midpoints(a, b), reference, "{a:?} to {b:?}");
                    }
                }
            }
        }
    }
}
