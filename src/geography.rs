//! Publicly documented geography with independent deterministic map geometry and LOS.
use crate::model::DistrictKind;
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
use std::collections::{BTreeMap, BTreeSet, VecDeque};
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
    pub wonders: BTreeMap<WonderId, WonderInstance>,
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
    pub fjord_visits: BTreeMap<UnitId, BTreeSet<String>>,
}
pub fn natural_wonder_at(game: &Game, plot: PlotId) -> Option<(WonderId, NaturalWonder)> {
    wonder_on_plot(&game.systems.geography.wonders, plot)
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
                .intersection(&player.discovered)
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

/// Natural wonders that can contribute plot yields within a city's territory.
pub(crate) struct CityPlotWonders<'a> {
    sources: Vec<(WonderId, &'a WonderInstance)>,
}

impl<'a> CityPlotWonders<'a> {
    pub(crate) fn new(game: &'a Game, city: &City) -> Self {
        let sources = city
            .territory
            .first()
            .zip(city.territory.last())
            .map_or_else(Vec::new, |(first, last)| {
                // Odd-row offsets admit a change of one row and at most one wrapped row's
                // worth of columns. The interval includes every territory plot and neighbor.
                let neighbor_offset = game.board.width.saturating_mul(2).saturating_sub(1);
                let range = PlotId(first.0.saturating_sub(neighbor_offset))
                    ..=PlotId(last.0.saturating_add(neighbor_offset));
                game.systems
                    .geography
                    .wonders
                    .iter()
                    .filter(|(_, wonder)| wonder.tiles.range(range.clone()).next().is_some())
                    .map(|(&id, wonder)| (id, wonder))
                    .collect()
            });
        Self { sources }
    }

    pub(crate) fn kind_at(&self, plot: PlotId) -> Option<NaturalWonder> {
        self.sources
            .iter()
            .find_map(|(_, wonder)| wonder.tiles.contains(&plot).then_some(wonder.kind))
    }

    pub(crate) fn tile_yields(
        &self,
        game: &Game,
        plot: PlotId,
        on_plot: Option<NaturalWonder>,
    ) -> Yields {
        if self.sources.is_empty() {
            return Yields::ZERO;
        }
        let adjacent = adjacent_instances_from(&game.board, plot, self.sources.iter().copied());
        tile_yields_from_wonders(game, plot, on_plot, adjacent)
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
    rules: &Ruleset,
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
    if rules.id == crate::content::STOCK_RULESET_ID {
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
    wonder_passable(&game.systems.geography.wonders, plot)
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
    wonders: &BTreeMap<WonderId, WonderInstance>,
    board: &Board,
    plot: PlotId,
) -> bool {
    wonders.values().all(|wonder| {
        !wonder.tiles.contains(&plot)
            && (wonder.kind != NaturalWonder::TorresDelPaine
                || wonder
                    .tiles
                    .iter()
                    .all(|&tile| board.distance(plot, tile) != Some(1)))
    })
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
    wonders.filter_map(move |(id, wonder)| {
        let n = neighbors[..count]
            .iter()
            .filter(|p| wonder.tiles.contains(p))
            .count();
        (n > 0).then_some((id, wonder, n))
    })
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
    let mut y = on_plot.map_or(Yields::ZERO, |kind| definition(kind).yields);
    if on_plot == Some(NaturalWonder::EyeOfTheSahara) && game.world.era as u8 >= Era::Atomic as u8 {
        y.production += 100;
        y.science += 300;
    }
    for (_, w, n) in adjacent {
        if w.tiles.contains(&plot) {
            continue;
        }
        y += definition(w.kind)
            .adjacent_yields
            .scale_percent(n as i32 * 100);
        if w.kind == NaturalWonder::TorresDelPaine {
            let t = game.board.get(plot).unwrap();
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
    y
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
    if game
        .systems
        .geography
        .wonders
        .values()
        .any(|wonder| wonder.kind == NaturalWonder::Pamukkale)
    {
        let rewards: Vec<_> = game
            .cities
            .ids()
            .map(|c| (c, current_city_amenities(game, c)))
            .collect();
        for (c, n) in rewards {
            if n > 0 {
                let stored = game
                    .systems
                    .geography
                    .pamukkale_amenities
                    .entry(c)
                    .or_default();
                *stored = (*stored).max(n);
            }
        }
    }
    game.systems
        .geography
        .pamukkale_amenities
        .retain(|id, _| game.cities.get(*id).is_some());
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
                score += match i.kind.as_str() {
                    "mine" | "quarry" | "oil_well" | "offshore_oil_rig" | "airstrip" => -1,
                    _ if i.pillaged => 0,
                    "city_park" => 2,
                    "sphinx" => 2,
                    "golf_course" => 1,
                    "pairidaeza" | "chateau" | "nazca_line" => 1,
                    "rock_hewn_church" => 1,
                    "ice_hockey_rink" => 2,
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
        if fixed.is_none() && owner.civilization == "brazil" {
            score += 2 * neighbors
                .iter()
                .filter(|n| {
                    game.board
                        .get(**n)
                        .is_some_and(|t| t.feature == Some(Feature::Rainforest))
                })
                .count() as i32;
        }
        if fixed.is_none()
            && (owner.leader == "cleopatra_ptolemaic" || owner.leader == "ptolemaic_cleopatra")
        {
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
            && (owner.civics.contains("conservation")
                || owner.civilization == "vietnam" && owner.civics.contains("medieval_faires"))
        {
            score += 1;
        }
        if matches!(
            owner.leader.as_str(),
            "teddy_roosevelt" | "rough_rider_teddy"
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
    has_gift(game, unit, Gift::AlpineTraining) || has_gift(game, unit, Gift::EverestTraining)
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
    let visit = format!("{}:{}", wonder.0, ship.kind);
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
    use crate::civilization::{ContentKind, is_kind};

    let Some(city) = game.cities.get(city) else {
        return;
    };
    let fjords: BTreeSet<_> = city
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| {
            crate::production::district_operational(d)
                && is_kind(
                    rules,
                    ContentKind::District,
                    d.kind.as_str(),
                    DistrictKind::Harbor.as_str(),
                )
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
    let Some(def) = rules.units.get_kind(&u.kind) else {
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
        &BTreeSet::new(),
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
            crate::environment::HistoricMoment::NaturalWonder {
                key: definition(kind).key.into(),
            },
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
    plots: &'a BTreeSet<PlotId>,
) -> impl Iterator<Item = ContinentId> + 'a {
    let mut mapped = continents.range(plots.first().copied().unwrap_or(PlotId(0))..);
    let mut next = mapped.next();
    plots.iter().filter_map(move |&plot| {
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
pub(crate) type SurveyedContinentSight = BTreeMap<PlayerId, Shared<BTreeSet<PlotId>>>;

pub(crate) fn refresh_discoveries_with_passage(
    rules: &Ruleset,
    game: &mut Game,
    observers: Vec<PlayerId>,
    passage: Option<&crate::visibility::PassageSight>,
    passage_players: &BTreeSet<PlayerId>,
    journey_sight: &BTreeSet<PlotId>,
    mut surveyed: Option<&mut SurveyedContinentSight>,
) {
    refresh_city_effects(game);
    let sources = UnitGiftSources::new(game);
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
        .retain(|id, _| game.units.get(*id).is_some());
    game.systems
        .geography
        .fjord_visits
        .retain(|id, _| game.units.get(*id).is_some());
    let gifts = &mut game.systems.geography.unit_gifts;
    // Units with a rules definition get an empty entry even without a source.
    // Compare counts after pruning because a removal can coincide with a new unit.
    if !has_passive_gifts && gifts.len() != game.units.len() {
        for (id, unit) in game.units.iter() {
            if let std::collections::btree_map::Entry::Vacant(entry) = gifts.entry(id)
                && rules.units.get_kind(&unit.kind).is_some()
            {
                entry.insert(BTreeSet::new());
            }
        }
    }
    for actor in observers {
        let p = game.players.get(actor).unwrap();
        let major = p.kind == PlayerKind::Major;
        let journey = passage_players.contains(&actor).then_some(journey_sight);
        let geography = &mut game.systems.geography;
        for retired in geography.retired_wonders.values_mut() {
            if let std::collections::btree_map::Entry::Occupied(mut remembered) =
                retired.remembered.entry(actor)
            {
                remembered.get_mut().retain(|plot| {
                    !p.visible.contains(plot) && !journey.is_some_and(|plots| plots.contains(plot))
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
                        .find(|(_, u)| u.owner == actor)
                        .map(|(_, u)| u.plot)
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
            if let Some(previous) = previous {
                if !same_sight {
                    p.visible
                        .difference(previous)
                        .filter_map(|plot| geography.continents.get(plot).copied())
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
                    crate::environment::HistoricMoment::Continent { id: id.0 },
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
        let seen: Vec<_> = geography
            .wonders
            .iter()
            .filter(|(id, w)| {
                !known.contains(id)
                    && w.tiles.iter().any(|p| {
                        visible.contains(p) || journey.is_some_and(|plots| plots.contains(p))
                    })
            })
            .map(|(&id, _)| id)
            .collect();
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
                            .get(u.kind.as_str())
                            .is_some_and(|d| d.class == crate::rules::UnitClass::Recon)
                })
                .find(|(unit, u)| {
                    let sees = |from| {
                        tiles.iter().any(|p| {
                            game.board
                                .distance(from, *p)
                                .is_some_and(|d| d <= rules.units[u.kind.as_str()].sight)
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
                    crate::tactics::ReconDiscovery::NaturalWonder,
                );
            }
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
                        .is_none_or(|p| !plots.is_subset(&p.discovered))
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
fn family<'a>(rules: &'a Ruleset, key: &'a str) -> &'a str {
    rules
        .unique_content
        .get(key)
        .and_then(|d| d.replaces.as_deref())
        .unwrap_or(key)
}
pub fn on_event(rules: &Ruleset, game: &mut Game, event: &crate::engine::GameEvent) {
    use crate::engine::GameEvent;
    let (actor, plot) = match event {
        GameEvent::CityFounded { city, .. } if rules.id == crate::content::STOCK_RULESET_ID => {
            record_city_home_continent(game, *city);
            return;
        }
        // Rapid Deployment records actual construction events.
        GameEvent::ProductionCompleted {
            actor,
            city,
            item: Production::District { kind, plot, .. },
            ..
        } if DistrictKind::from_key(family(rules, kind.as_str()))
            == Some(DistrictKind::Aerodrome)
            && game.cities.get(*city).is_some_and(|c| c.owner == *actor)
            && game.districts.iter().any(|(_, d)| {
                d.city == *city
                    && d.plot == *plot
                    && DistrictKind::from_key(family(rules, d.kind.as_str()))
                        == Some(DistrictKind::Aerodrome)
            }) =>
        {
            (*actor, *plot)
        }
        GameEvent::ImprovementBuilt { actor, plot, kind }
            if family(rules, kind) == "airstrip"
                && game
                    .board
                    .get(*plot)
                    .and_then(|p| p.improvement.as_ref())
                    .is_some_and(|i| family(rules, &i.kind) == "airstrip") =>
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
    fn visible_continents_match_pointwise_lookup_in_each_sight_set() {
        let continents: BTreeMap<_, _> = (2..250)
            .filter(|plot| plot % 3 != 0)
            .map(|plot| (PlotId(plot), ContinentId((plot / 5) % 7)))
            .collect();
        let visible = (8..40)
            .chain([101, 106, 190, 192, 193, 250, u32::MAX])
            .map(PlotId)
            .collect::<BTreeSet<_>>();
        let journey = [0, 6, 7, 8, 9, 72, 101, 192, 195, 249, 250]
            .map(PlotId)
            .into_iter()
            .collect::<BTreeSet<_>>();
        let actual: Vec<_> = visible_continents(&continents, &visible)
            .chain(visible_continents(&continents, &journey))
            .collect();
        let pointwise: Vec<_> = visible
            .iter()
            .chain(&journey)
            .filter_map(|plot| continents.get(plot).copied())
            .collect();
        assert_eq!(actual, pointwise);
        assert!(
            visible_continents(&continents, &BTreeSet::new())
                .next()
                .is_none()
        );
        assert!(
            visible_continents(&BTreeMap::new(), &visible)
                .next()
                .is_none()
        );
    }

    #[test]
    fn surveyed_sight_preserves_home_journey_and_new_continent_discoveries() {
        let rules = Ruleset::stock();
        let mut managed = new_game(&rules, GameConfig::default()).unwrap();
        let actor = managed.active_player;
        managed.units = UnitStore::new();
        managed.cities = Default::default();
        for (_, player) in managed.players.iter_mut() {
            player.units.clear();
            player.cities.clear();
            player.capital = None;
        }
        managed.systems.geography = State {
            continents: BTreeMap::from([
                (PlotId(1), ContinentId(2)),
                (PlotId(2), ContinentId(1)),
                (PlotId(3), ContinentId(3)),
                (PlotId(4), ContinentId(4)),
                (PlotId(5), ContinentId(5)),
            ]),
            continent_names: (1..=5)
                .map(|id| (ContinentId(id), id.to_string()))
                .collect(),
            ..State::default()
        };
        let mut oracle = managed.clone();
        let mut surveyed = SurveyedContinentSight::new();
        for (visible, journey) in [
            (&[1, 2][..], &[][..]),
            (&[1, 2, 4][..], &[][..]),
            (&[1, 2, 4][..], &[][..]),
            (&[2, 4][..], &[3][..]),
            (&[2, 4, 5][..], &[][..]),
        ] {
            let plots: BTreeSet<_> = visible.iter().copied().map(PlotId).collect();
            let passage_players = if journey.is_empty() {
                BTreeSet::new()
            } else {
                BTreeSet::from([actor])
            };
            let journey = journey.iter().copied().map(PlotId).collect();
            for (game, cache) in [(&mut managed, Some(&mut surveyed)), (&mut oracle, None)] {
                let player = game.players.get_mut(actor).unwrap();
                if *player.visible != plots {
                    player.visible = plots.clone().into();
                }
                refresh_discoveries_with_passage(
                    &rules,
                    game,
                    vec![actor],
                    None,
                    &passage_players,
                    &journey,
                    cache,
                );
            }
            assert_eq!(
                serde_json::to_vec(&managed).unwrap(),
                serde_json::to_vec(&oracle).unwrap()
            );
        }
        let knowledge = &managed.systems.geography.knowledge[&actor];
        assert_eq!(knowledge.home_continent, Some(ContinentId(1)));
        assert_eq!(knowledge.continents.len(), 5);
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
    fn compiled_short_sight_matches_direct_rays_on_clipped_and_wrapped_maps() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.systems.geography.wonders = [(
            WonderId(0),
            WonderInstance {
                kind: NaturalWonder::MountEverest,
                tiles: [PlotId(4)].into(),
            },
        )]
        .into();
        for width in [1, 2, 3, 4, 5, 8, 37] {
            for wrap_x in [false, true] {
                game.board = Board::new(width, 7, wrap_x, Plot::default());
                let geometry = game.board.geometry();
                for (i, tile) in game.board.plots.iter_mut().enumerate() {
                    if i % 7 == 0 {
                        tile.terrain = Terrain::Mountain;
                    }
                    tile.hills = i % 3 == 0;
                    tile.feature = match i % 4 {
                        0 => Some(Feature::Woods),
                        1 => Some(Feature::Rainforest),
                        _ => None,
                    };
                }
                let ground = GroundSight::rebuild(&game, None, true).unwrap();
                assert_eq!(ground.short_rays.is_empty(), wrap_x && width <= 4);
                for from in game.board.ids() {
                    let a = geometry.hex(from).unwrap();
                    for radius in [2, 3, 5] {
                        for dq in -radius..=radius {
                            for dr in (-radius).max(-dq - radius)..=radius.min(-dq + radius) {
                                let b = Hex {
                                    q: a.q + dq,
                                    r: a.r + dr,
                                };
                                let Some(to) = geometry.id_at(b) else {
                                    continue;
                                };
                                for ignore_woods in [false, true] {
                                    assert_eq!(
                                        ground.unobstructed_in_radius(
                                            &game.board,
                                            (from, a),
                                            (to, b),
                                            radius as u32,
                                            ignore_woods,
                                        ),
                                        line_of_sight_with_woods(&game, from, to, ignore_woods),
                                        "width {width}, wrap {wrap_x}, radius {radius}, from {a:?}, to {b:?}",
                                    );
                                }
                            }
                        }
                    }
                }
            }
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

    #[test]
    fn three_step_sight_keeps_wrapped_obstructions_and_unconfirmed_facts() {
        let mut board = Board::new(8, 6, true, Plot::default());
        let geometry = board.geometry();
        let a = Hex { q: -1, r: 3 };
        let b = Hex { q: -3, r: 2 };
        let from = geometry.id_at(a).unwrap();
        let to = geometry.id_at(b).unwrap();
        let [first, second] =
            three_step_midpoints(a, b).map(|midpoint| geometry.id_at(midpoint).unwrap());
        let sight = |board: &Board, hidden, options| {
            sight_between_hexes(geometry, (from, a), (to, b), options, |plot| {
                (hidden != Some(plot)).then(|| (board.get(plot).unwrap(), false))
            })
        };
        let ground = SightOptions::default();
        assert_eq!(sight(&board, None, ground), Sight::Clear);
        assert_eq!(sight(&board, Some(first), ground), Sight::Unconfirmed);

        board.get_mut(second).unwrap().feature = Some(Feature::Woods);
        assert_eq!(sight(&board, Some(first), ground), Sight::Blocked);
        assert_eq!(
            sight(
                &board,
                Some(first),
                SightOptions {
                    ignore_woods: true,
                    ..ground
                },
            ),
            Sight::Unconfirmed
        );

        let elevated = SightOptions {
            elevated_source: true,
            ..ground
        };
        assert_eq!(sight(&board, None, elevated), Sight::Blocked);
        board.get_mut(to).unwrap().hills = true;
        assert_eq!(sight(&board, None, elevated), Sight::Clear);
    }

    #[test]
    fn city_plot_wonders_include_neighbors_across_wrap_and_keep_wonder_order() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(8, 4, true, Plot::default());
        game.systems.environment.hazards.clear();
        game.world.era = Era::Atomic;
        let plot = PlotId(15);
        let owner = game.active_player;
        game.board.get_mut(plot).unwrap().owner = Some(owner);
        let city = game.cities.insert(City {
            owner,
            plot,
            territory: [plot].into(),
            ..City::default()
        });
        game.systems.geography.wonders = [
            (WonderId(9), NaturalWonder::MountRoraima, PlotId(31)),
            (WonderId(3), NaturalWonder::TorresDelPaine, PlotId(0)),
            (WonderId(1), NaturalWonder::EyeOfTheSahara, plot),
        ]
        .into_iter()
        .map(|(id, kind, tile)| {
            (
                id,
                WonderInstance {
                    kind,
                    tiles: [tile].into(),
                },
            )
        })
        .collect();

        let check = |game: &Game, expected: Yields| {
            let city_ref = game.cities.get(city).unwrap();
            let sources = CityPlotWonders::new(game, city_ref);
            let on_plot = sources.kind_at(plot);
            assert_eq!(on_plot, natural_wonder_at(game, plot).map(|(_, kind)| kind));
            assert_eq!(sources.tile_yields(game, plot, on_plot), expected);
            assert_eq!(
                crate::query::worked_plot_yields_for_city(&rules, game, city, city_ref, None)(plot),
                crate::query::worked_plot_yields(&rules, game, city, plot),
            );
        };
        let bonus = Yields {
            food: 200,
            ..Yields::ZERO
        };
        check(
            &game,
            definition(NaturalWonder::EyeOfTheSahara).yields
                + Yields {
                    production: 100,
                    science: 300,
                    ..bonus
                },
        );
        game.systems.geography.wonders.remove(&WonderId(1));
        check(&game, bonus);
        game.systems.geography.wonders.remove(&WonderId(3));
        check(&game, Yields::ZERO);
    }

    #[test]
    fn streamed_wonder_neighbors_keep_wrapped_counts_and_wonder_order() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(2, 3, true, Plot::default());
        let source = PlotId(0);
        game.board.get_mut(source).unwrap().hills = true;
        game.systems.geography.wonders = [
            (
                WonderId(9),
                WonderInstance {
                    kind: NaturalWonder::MountRoraima,
                    tiles: [PlotId(1), PlotId(2), PlotId(4)].into(),
                },
            ),
            (
                WonderId(2),
                WonderInstance {
                    kind: NaturalWonder::TorresDelPaine,
                    tiles: [PlotId(3), PlotId(5)].into(),
                },
            ),
        ]
        .into();

        assert_eq!(
            adjacent_instances(&game, source)
                .map(|(id, _, count)| (id, count))
                .collect::<Vec<_>>(),
            [(WonderId(2), 1), (WonderId(9), 2)]
        );
        let yields = tile_yields(&rules, &game, source);
        assert_eq!(
            (yields.food, yields.production, yields.science),
            (200, 100, 200)
        );
        assert_eq!(
            district_adjacency(&game, source, DistrictKind::HolySite),
            600
        );
    }
}
