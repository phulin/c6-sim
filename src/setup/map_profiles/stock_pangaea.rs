pub(super) mod boundary_relief;
mod cliffs;
mod coastal_lowlands;
mod continent_features;
pub(super) mod continents;
mod features;
mod floodplains;
mod lakes;
mod land_bonuses;
mod land_luxuries;
mod land_strategics;
mod natural_wonders;
pub(super) mod rivers;
mod sea_bonuses;
mod sea_luxuries;

use super::{SeaLevel, StockGeography, StockMap, largest_landmass};
use crate::{
    geography::{
        ContinentId, ContinentStamp, NaturalWonder, WonderId, WonderInstance,
        chokepoints::RegionAnalysis, lake_from_water_knowledge, map_regions::Partition,
        wonder_allows_generated_resource,
    },
    hex::{Board, Hex},
    ids::{Id, PlotId},
    model::{MapSize, ResourceKind, Terrain},
    query::is_water,
    rng::Rng,
    setup::{
        GameConfig, Rainfall, Temperature, WorldAge,
        resource_options::stock_budgets::{SeaResourceSlots, StockResourceBudgets},
    },
};
use std::collections::{BTreeMap, BTreeSet};

// The stock plate lookup uses an integer Map Size against named keys and falls back to four.
const RIDGE_PLATES: usize = 4;

struct MapOptions {
    temperature: Temperature,
    world_age: u8,
    water_percent: u8,
}

impl MapOptions {
    fn resolve(config: &GameConfig, rng: &mut Rng) -> Self {
        let temperature = match config.temperature {
            Temperature::Random => [Temperature::Hot, Temperature::Standard, Temperature::Cold]
                [rng.native_below(3) as usize],
            value => value,
        };
        let world_age = match config.world_age {
            WorldAge::Old => 2,
            WorldAge::Standard => 3,
            WorldAge::New => 5,
            WorldAge::Random => 2 + rng.native_below(4) as u8,
        };
        let water_percent = match config.sea_level {
            SeaLevel::Low => 53,
            SeaLevel::Standard => 58,
            SeaLevel::High => 63,
            SeaLevel::Random => 54 + rng.native_below(10) as u8,
        };
        Self {
            temperature,
            world_age,
            water_percent,
        }
    }
}

fn accepted_land(board: &Board, rng: &mut Rng, water_percent: u8) -> Vec<bool> {
    let (width, height) = (board.width as usize, board.height as usize);
    loop {
        let land = land_candidate::<RIDGE_PLATES>(rng, width, height, water_percent);
        let largest = largest_landmass(board, &land);
        let land_count = land.iter().filter(|&&is_land| is_land).count();
        let largest_count = largest.iter().filter(|&&is_land| is_land).count();
        if largest_count * 100 >= land_count * 84 {
            return land;
        }
    }
}

pub(super) fn generate(
    board: &mut Board,
    config: &GameConfig,
    wonder_pool: Option<&BTreeSet<NaturalWonder>>,
    rng: &mut Rng,
) -> StockMap {
    let options = MapOptions::resolve(config, rng);
    let (mut land, biomes) = generate_base_terrain_with_biomes(board, rng, &options);
    let is_duel = config.map_size == MapSize::Duel;
    let mut region_analysis = is_duel.then(|| RegionAnalysis::begin(board));
    let continent_stamps = if is_duel {
        vec![stamp_duel_continent(board, rng)]
    } else {
        continents::stamp(board, config.map_size, rng)
    };
    let volcanoes = if is_duel {
        place_duel_volcanoes(board, &land, options.world_age, rng)
    } else {
        boundary_relief::place(board, &biomes, &continent_stamps, options.world_age, rng)
    };
    if let Some(analysis) = &mut region_analysis {
        analysis.refresh_areas(board);
    }
    let geography = is_duel.then(|| {
        let base_hills = board
            .plots
            .iter()
            .map(|tile| tile.hills)
            .collect::<Vec<_>>();
        rivers::generate(board, rng);
        // Pangaea rounds 1.5 times the Duel continent count up.
        let shoreline = generate_shoreline(
            board,
            &base_hills,
            &volcanoes,
            2,
            config.rainfall,
            region_analysis,
            rng,
        );
        let natural_wonders =
            place_natural_wonders(board, &biomes, &volcanoes, wonder_pool, 2, rng);
        let geography = finish_geography(
            board,
            &continent_stamps,
            &volcanoes,
            shoreline,
            natural_wonders,
            rng,
        );
        for (tile, is_land) in board.plots.iter().zip(&mut land) {
            *is_land = !crate::query::is_water(tile);
        }
        geography
    });
    StockMap {
        land,
        temperature: options.temperature,
        continent_stamps,
        volcanoes,
        geography,
    }
}

pub(super) fn place_natural_wonders(
    board: &mut Board,
    biomes: &[Terrain],
    volcanoes: &[PlotId],
    wonder_pool: Option<&BTreeSet<NaturalWonder>>,
    quota: usize,
    rng: &mut Rng,
) -> Option<BTreeMap<WonderId, WonderInstance>> {
    wonder_pool
        .is_none_or(natural_wonders::supports_pool)
        .then(|| {
            natural_wonders::place(board, biomes, volcanoes, wonder_pool, quota, rng)
                .into_iter()
                .enumerate()
                .map(|(index, placement)| {
                    (
                        WonderId(index as u32),
                        WonderInstance {
                            kind: placement.kind,
                            tiles: placement.tiles.into_iter().collect(),
                        },
                    )
                })
                .collect()
        })
}

pub(super) fn place_resources(
    board: &mut Board,
    config: &GameConfig,
    stamps: &[ContinentStamp],
    wonders: &BTreeMap<WonderId, WonderInstance>,
    rng: &mut Rng,
) {
    let starts = BTreeSet::new();
    let slots = SeaResourceSlots::for_map(config.map_profile, config.map_size)
        .expect("sea resource slots for supported stock map");
    let budgets = StockResourceBudgets::new(
        config.resources,
        config.map_profile,
        config.start_position,
        rng,
    );
    land_luxuries::place(board, stamps, wonders, &starts, &budgets, rng);
    sea_luxuries::place(board, wonders, &starts, &budgets, slots, rng);
    land_strategics::place(board, stamps, wonders, &starts, &budgets, rng);
    sea_luxuries::place_strategics(board, wonders, &starts, &budgets, slots, rng);
    land_bonuses::place(board, wonders, &starts, &budgets, rng);
    sea_bonuses::place(board, wonders, &starts, &budgets, rng);
    sea_bonuses::remove_duplicates(board);
}

/// Starting deposits use the same resource and feature eligibility as map generation.
pub(in crate::setup) fn can_place_start_resource(
    board: &Board,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    plot: PlotId,
    kind: &ResourceKind,
) -> bool {
    let Some(tile) = board.get(plot) else {
        return false;
    };
    tile.resource.is_none()
        && tile.city.is_none()
        && tile.wonder.is_none()
        && wonder_allows_generated_resource(wonders, board, plot)
        && match *kind {
            ResourceKind::Horses | ResourceKind::Iron => land_strategics::accepts(kind, tile),
            ResourceKind::Crabs | ResourceKind::Fish => sea_bonuses::accepts(kind, tile),
            _ => land_bonuses::accepts_kind(kind, tile),
        }
}

// Stage tests retain placement order without allocating a trace during setup.
#[cfg(test)]
type ResourcePlacements = Vec<(PlotId, crate::model::ResourceKind)>;
#[cfg(not(test))]
#[derive(Default)]
struct ResourcePlacements {}

fn record_resource_placement(
    _placements: &mut ResourcePlacements,
    _plot: PlotId,
    _kind: &crate::model::ResourceKind,
) {
    #[cfg(test)]
    _placements.push((_plot, _kind.clone()));
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct GeneratedFeatures {
    ice_melt_phases: BTreeMap<PlotId, u8>,
    rainfall: Rainfall,
    // Feature-free passable land counted when the vegetation pass first visits it.
    eligible_land: usize,
}

pub(super) struct Shoreline {
    features: GeneratedFeatures,
    map_regions: Option<Partition>,
}

pub(super) fn generate_shoreline(
    board: &mut Board,
    base_hills: &[bool],
    volcanoes: &[PlotId],
    large_lake_limit: usize,
    rainfall: Rainfall,
    mut region_analysis: Option<RegionAnalysis>,
    rng: &mut Rng,
) -> Shoreline {
    // Lakes cannot carve river plots, and feature placement preserves the
    // water/land distinction, so these river flags cover all shoreline passes.
    let rivers = river_plots(board);
    let previous_landmass = cliffs::landmass_sizes(board);
    let carved_lakes = lakes::place(board, volcanoes, &rivers, large_lake_limit, rng);
    if carved_lakes && let Some(analysis) = &mut region_analysis {
        analysis.refresh_areas(board);
    }
    let eligible_areas = cliffs::cache_area_eligibility(board, &previous_landmass);
    let landmass = if carved_lakes {
        cliffs::landmass_sizes(board)
    } else {
        previous_landmass
    };
    let saltwater = cliffs::saltwater_plots(board, &landmass);
    let features = features::generate(board, rainfall, &rivers, &saltwater, rng);
    let map_regions = region_analysis.map(|analysis| analysis.finish(board));
    cliffs::generate(board, base_hills, &eligible_areas, &rivers, &saltwater);
    Shoreline {
        features,
        map_regions,
    }
}

fn river_plots(board: &Board) -> Vec<bool> {
    let mut rivers = vec![false; board.plots.len()];
    for &(a, b) in board.river_edges.iter() {
        rivers[a.index()] = true;
        rivers[b.index()] = true;
    }
    let geometry = board.geometry();
    for &edge in board.native_river_flags() {
        if edge.opposite_in(geometry).is_none() && !is_water(&board.plots[edge.owner.index()]) {
            rivers[edge.owner.index()] = true;
        }
    }
    rivers
}

pub(super) fn finish_geography(
    board: &mut Board,
    continent_stamps: &[ContinentStamp],
    volcanoes: &[PlotId],
    shoreline: Shoreline,
    natural_wonders: Option<BTreeMap<WonderId, WonderInstance>>,
    rng: &mut Rng,
) -> StockGeography {
    let Shoreline {
        features,
        map_regions,
    } = shoreline;
    let coastal_lowlands = natural_wonders.as_ref().map(|wonders| {
        continent_features::place(
            board,
            continent_stamps,
            volcanoes,
            wonders
                .values()
                .flat_map(|wonder| wonder.tiles.iter().copied()),
            features.rainfall,
            features.eligible_land,
            rng,
        );
        coastal_lowlands::place(board, volcanoes, wonders)
    });
    StockGeography {
        ice_melt_phases: features.ice_melt_phases,
        natural_wonders,
        coastal_lowlands,
        map_regions,
    }
}

#[cfg(test)]
fn generate_base_terrain(board: &mut Board, rng: &mut Rng, options: &MapOptions) -> Vec<bool> {
    generate_base_terrain_with_biomes(board, rng, options).0
}

fn generate_base_terrain_with_biomes(
    board: &mut Board,
    rng: &mut Rng,
    options: &MapOptions,
) -> (Vec<bool>, Vec<Terrain>) {
    let land = accepted_land(board, rng, options.water_percent);
    let settings = ReliefSettings::PANGAEA;
    let relief = base_relief(board, &land, options.world_age, rng, settings);
    // The pole direction is rolled even though the continent never shifts.
    rng.native_below(2);
    let terrain = apply_base_terrain(board, &land, options.temperature, rng, relief, settings);
    (land, terrain)
}

pub(super) fn apply_base_terrain(
    board: &mut Board,
    land: &[bool],
    temperature: Temperature,
    rng: &mut Rng,
    mut relief: Vec<Relief>,
    settings: ReliefSettings,
) -> Vec<Terrain> {
    let desert = map_height_field(rng);
    let plains = map_height_field(rng);
    let variation = map_height_field(rng);
    let terrain = classify_terrain(
        board,
        land,
        TerrainBands::for_temperature(temperature),
        &desert,
        &plains,
        &variation,
    );
    let mut coast = initial_coast(board, land);
    if settings.lower_mountains_on_coast {
        lower_mountains_on_coast(board, &coast, &mut relief);
    }
    for _ in 0..3 {
        expand_coast(board, land, &mut coast, rng);
    }

    for (index, plot) in board.plots.iter_mut().enumerate() {
        plot.terrain = if coast[index] {
            Terrain::Coast
        } else if relief[index] == Relief::Mountain {
            Terrain::Mountain
        } else {
            terrain[index]
        };
        plot.hills = relief[index] == Relief::Hills;
    }
    terrain
}

// The index in this collection is the native continent ID.
const CONTINENT_NAMES: [&str; 43] = [
    "Africa",
    "Amasia",
    "America",
    "Antarctica",
    "Arctica",
    "Asia",
    "Asiamerica",
    "Atlantica",
    "Atlantis",
    "Australia",
    "Avalonia",
    "Azania",
    "Baltica",
    "Cimmeria",
    "Columbia",
    "Congo Craton",
    "Euramerica",
    "Europe",
    "Gondwana",
    "Kalaharia",
    "Kazakhstania",
    "Kernorland",
    "Kumari Kandam",
    "Laurasia",
    "Laurentia",
    "Lemuria",
    "Mu",
    "Nena",
    "North America",
    "Novopangaea",
    "Nuna",
    "Oceania",
    "Pangaea",
    "Pangaea Ultima",
    "Pannotia",
    "Rodinia",
    "Siberia",
    "South America",
    "Terra Australis",
    "Ur",
    "Vaalbara",
    "Vendian",
    "Zealandia",
];

fn shuffled_continent_names(rng: &mut Rng) -> [(ContinentId, &'static str); CONTINENT_NAMES.len()] {
    let mut ids: [_; CONTINENT_NAMES.len()] = std::array::from_fn(|index| index);
    for index in 0..ids.len() {
        let offset = rng.native_below((ids.len() - index) as u16) as usize;
        ids.swap(index, index + offset);
    }
    ids.map(|id| (ContinentId(id as u32), CONTINENT_NAMES[id]))
}

fn stamp_duel_continent(board: &Board, rng: &mut Rng) -> ContinentStamp {
    let (id, name) = shuffled_continent_names(rng)[0];
    // Duel has a single continent and therefore no boundary terrain to change.
    let is_water = |plot| Some(crate::query::is_water(board.get(plot).unwrap()));
    let geometry = board.geometry();
    let plots = board
        .ids()
        .filter(|&plot| {
            is_water(plot) == Some(false)
                || lake_from_water_knowledge(geometry, plot, is_water) == Some(true)
        })
        .collect();
    ContinentStamp { id, name, plots }
}

fn volcano_candidates(board: &Board) -> Vec<PlotId> {
    let mut neighbors = [PlotId(0); 6];
    let is_mountain = |id| board.get(id).unwrap().terrain == Terrain::Mountain;
    columns(board.width as usize, board.height as usize)
        .map(|(_, _, index)| PlotId(index as u32))
        .filter(|&plot| {
            is_mountain(plot)
                && matches!(
                    board
                        .neighbors_into(plot, &mut neighbors)
                        .iter()
                        .filter(|&&id| is_mountain(id))
                        .count(),
                    0 | 2 | 3
                )
        })
        .collect()
}

fn shuffle_volcano_candidates(mut candidates: Vec<PlotId>, rng: &mut Rng) -> Vec<PlotId> {
    (0..candidates.len())
        .map(|_| {
            let index = rng.native_below(candidates.len() as u16) as usize;
            candidates.remove(index)
        })
        .collect()
}

fn place_duel_volcanoes(board: &Board, land: &[bool], age: u8, rng: &mut Rng) -> Vec<PlotId> {
    // The fresh board has no volcanoes when scanning candidates.
    let order = shuffle_volcano_candidates(volcano_candidates(board), rng);
    let land_count = land.iter().filter(|&&is_land| is_land).count();
    let target = land_count.div_ceil(50 * usize::from(8 - age));
    let mut volcanoes = Vec::new();
    for plot in order {
        if volcanoes.len() >= target {
            break;
        }
        if volcanoes
            .iter()
            .all(|&other| board.distance(plot, other).unwrap() > 4)
        {
            volcanoes.push(plot);
        }
    }
    volcanoes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Relief {
    Water,
    Flat,
    Hills,
    Mountain,
}

#[derive(Clone, Copy)]
pub(super) struct ReliefSettings {
    ridge_height_weight: u32,
    mountain_percent: u8,
    foothill_percent: u8,
    lower_mountains_on_coast: bool,
}

impl ReliefSettings {
    const PANGAEA: Self = Self {
        ridge_height_weight: 1,
        mountain_percent: 93,
        foothill_percent: 87,
        lower_mountains_on_coast: true,
    };

    pub(super) const CONTINENTS: Self = Self {
        ridge_height_weight: 5,
        mountain_percent: 92,
        foothill_percent: 86,
        lower_mountains_on_coast: false,
    };
}

pub(super) fn base_relief(
    board: &Board,
    land: &[bool],
    age: u8,
    rng: &mut Rng,
    settings: ReliefSettings,
) -> Vec<Relief> {
    let (hills, mountains) = relief_fields(rng, age, settings);
    let mut relief = classify_relief(
        land,
        board.width as usize,
        board.height as usize,
        age,
        &hills,
        &mountains,
        settings,
    );
    lower_coastal_peaks(board, land, &mut relief, rng);
    relief
}

fn map_height_field(rng: &mut Rng) -> HeightField {
    HeightField::generate(rng, 7, 6, 3, Boundary::WrapX)
}

fn relief_fields(rng: &mut Rng, age: u8, settings: ReliefSettings) -> (HeightField, HeightField) {
    let plate_count = match age {
        2 => 13,
        3 => 18,
        _ => 27,
    };
    let mut hills = map_height_field(rng);
    let mut mountains = map_height_field(rng);
    hills.apply_weighted_ridges(rng, plate_count, settings.ridge_height_weight);
    mountains.apply_weighted_ridges(rng, plate_count, settings.ridge_height_weight);
    (hills, mountains)
}

pub(super) fn columns(width: usize, height: usize) -> impl Iterator<Item = (usize, usize, usize)> {
    (0..width).flat_map(move |x| (0..height).map(move |y| (x, y, y * width + x)))
}

fn classify_relief(
    land: &[bool],
    width: usize,
    height: usize,
    age: u8,
    hills: &HeightField,
    mountains: &HeightField,
    settings: ReliefSettings,
) -> Vec<Relief> {
    let hill_bands =
        [28 - age, 28 + age, 72 - age, 72 + age].map(|percent| hills.height_from_percent(percent));
    let mountain_min = mountains.height_from_percent(settings.mountain_percent - age);
    let foothill_min = mountains.height_from_percent(settings.foothill_percent - 2 * age);
    let pass_min = hills.height_from_percent(settings.foothill_percent - 2 * age);
    let mut relief: Vec<_> = land
        .iter()
        .map(|&land| if land { Relief::Flat } else { Relief::Water })
        .collect();
    // Stock relief generation addresses this array from one, although the
    // land mask was written from zero. The extra slot beyond the board is water.
    relief.push(Relief::Water);
    for (x, y, i) in columns(width, height) {
        let plot = &mut relief[i + 1];
        if *plot == Relief::Water {
            continue;
        }
        let hill = hills.sample(x, y, width, height);
        let peak = mountains.sample(x, y, width, height);
        *plot = if peak >= mountain_min {
            if hill >= pass_min {
                Relief::Hills
            } else {
                Relief::Mountain
            }
        } else if peak >= foothill_min
            || (hill_bands[0]..=hill_bands[1]).contains(&hill)
            || (hill_bands[2]..=hill_bands[3]).contains(&hill)
        {
            Relief::Hills
        } else {
            Relief::Flat
        };
    }
    relief.pop();
    relief
}

fn lower_coastal_peaks(board: &Board, land: &[bool], relief: &mut [Relief], rng: &mut Rng) {
    let (width, height) = (board.width as usize, board.height as usize);
    let mut buffer = [PlotId(0); 6];
    for (_, _, i) in columns(width, height) {
        if i + 1 < relief.len()
            && relief[i + 1] == Relief::Mountain
            && board
                .neighbors_into(PlotId(i as u32), &mut buffer)
                .iter()
                .any(|id| !land[id.0 as usize])
            && rng.native_below(10) < 9
        {
            relief[i + 1] = Relief::Hills;
        }
    }
}

struct TerrainBands {
    snow: f64,
    tundra: f64,
    grass: f64,
    desert_latitude: std::ops::Range<f64>,
    desert_percent: u8,
    plains_percent: u8,
}

impl TerrainBands {
    fn for_temperature(temperature: Temperature) -> Self {
        let (snow, tundra, grass, desert_end, desert_percent, plains_percent) = match temperature {
            Temperature::Hot => (0.85, 0.75, 0.05, 0.60, 59, 44),
            Temperature::Standard => (0.80, 0.65, 0.10, 0.50, 75, 50),
            Temperature::Cold => (0.80, 0.50, 0.05, 0.40, 91, 44),
            Temperature::Random => unreachable!("temperature was resolved before land generation"),
        };
        Self {
            snow,
            tundra,
            grass,
            desert_latitude: 0.20..desert_end,
            desert_percent,
            plains_percent,
        }
    }
}

fn initial_coast(board: &Board, land: &[bool]) -> Vec<bool> {
    let mut buffer = [PlotId(0); 6];
    board
        .ids()
        .map(|id| {
            !land[id.0 as usize]
                && board
                    .neighbors_into(id, &mut buffer)
                    .iter()
                    .any(|n| land[n.0 as usize])
        })
        .collect()
}

fn expand_coast(board: &Board, land: &[bool], coast: &mut [bool], rng: &mut Rng) {
    let (width, height) = (board.width as usize, board.height as usize);
    let mut buffer = [PlotId(0); 6];
    let promoted: Vec<_> = columns(width, height)
        .map(|(_, _, i)| i)
        .filter(|&i| {
            !land[i]
                && !coast[i]
                && board
                    .neighbors_into(PlotId(i as u32), &mut buffer)
                    .iter()
                    .any(|id| coast[id.0 as usize])
                && rng.native_below(4) == 0
        })
        .collect();
    for i in promoted {
        coast[i] = true;
    }
}

fn classify_terrain(
    board: &Board,
    land: &[bool],
    bands: TerrainBands,
    desert: &HeightField,
    plains: &HeightField,
    variation: &HeightField,
) -> Vec<Terrain> {
    let (width, height) = (board.width as usize, board.height as usize);
    let desert_heights =
        desert.height_from_percent(bands.desert_percent)..=desert.height_from_percent(100);
    let plains_heights =
        plains.height_from_percent(bands.plains_percent)..=plains.height_from_percent(100);
    let midline = height as f64 / 2.0;
    let mut terrain = vec![Terrain::Ocean; land.len()];
    for (x, y, i) in columns(width, height) {
        if !land[i] {
            continue;
        }
        let variation = f64::from(variation.sample(x, y, width, height));
        let latitude =
            (((midline - y as f64).abs() / midline) + (128.0 - variation) / 1275.0).clamp(0.0, 1.0);
        terrain[i] = if latitude >= bands.snow {
            Terrain::Snow
        } else if latitude >= bands.tundra {
            Terrain::Tundra
        } else if latitude < bands.grass {
            Terrain::Grassland
        } else if bands.desert_latitude.contains(&latitude)
            && desert_heights.contains(&desert.sample(x, y, width, height))
        {
            Terrain::Desert
        } else if plains_heights.contains(&plains.sample(x, y, width, height)) {
            Terrain::Plains
        } else {
            Terrain::Grassland
        };
    }
    terrain
}

fn lower_mountains_on_coast(board: &Board, coast: &[bool], relief: &mut [Relief]) {
    let mut buffer = [PlotId(0); 6];
    for id in board.ids() {
        let plot = &mut relief[id.0 as usize];
        if *plot == Relief::Mountain
            && board
                .neighbors_into(id, &mut buffer)
                .iter()
                .any(|n| coast[n.0 as usize])
        {
            *plot = Relief::Hills;
        }
    }
}

fn land_candidate<const N: usize>(
    rng: &mut Rng,
    width: usize,
    height: usize,
    water_percent: u8,
) -> Vec<bool> {
    let (continent_grain, rift_grain) = roll_grains(rng);
    let field = continent_height_field(rng, continent_grain, rift_grain, N);
    field.land_mask(width, height, water_percent)
}

pub(super) fn continent_height_field(
    rng: &mut Rng,
    continent_grain: u32,
    rift_grain: u32,
    ridge_plates: usize,
) -> HeightField {
    let mut field = generate_continent_field(rng, 6, 5, continent_grain, rift_grain);
    let seeds = ridge_seeds(
        rng,
        field.x_extent as u16,
        field.y_extent as u16,
        ridge_plates,
    );
    field.apply_ridges(&seeds);
    field
}

fn roll_grains(rng: &mut Rng) -> (u32, u32) {
    let continent_grain = if rng.native_below(7) < 4 { 1 } else { 2 };
    let rift_grain = rng.native_below(3);
    (continent_grain, rift_grain)
}

fn generate_rift(
    rng: &mut Rng,
    x_exponent: u32,
    y_exponent: u32,
    grain: u32,
) -> Option<HeightField> {
    (grain != 0).then(|| HeightField::generate(rng, x_exponent, y_exponent, grain, Boundary::Open))
}

fn generate_continent_field(
    rng: &mut Rng,
    x_exponent: u32,
    y_exponent: u32,
    continent_grain: u32,
    rift_grain: u32,
) -> HeightField {
    let rift = generate_rift(rng, x_exponent, y_exponent, rift_grain);
    let mut continent = HeightField::generate(
        rng,
        x_exponent,
        y_exponent,
        continent_grain,
        Boundary::Polar,
    );
    if let Some(rift) = rift {
        continent.apply_tectonic_rift(&rift);
    }
    continent
}

fn axial(x: i32, y: i32) -> Hex {
    Hex { q: x - y / 2, r: y }
}

struct RidgeSeed {
    position: Hex,
    bias: i32,
    heading: usize,
    strength: i32,
}

impl RidgeSeed {
    fn weighted_distance(&self, point: Hex, rng: &mut Rng) -> u32 {
        let dq = self.position.q - point.q;
        let dr = self.position.r - point.r;
        // Both positions are in the height lattice. The hex distance is the
        // largest absolute delta across its three cube coordinates.
        let distance =
            dq.abs().max(dr.abs()).max((dq + dr).abs()) + self.bias + rng.native_below(3) as i32;
        let offset = if self.strength == 0 {
            0
        } else {
            match ridge_heading(dq, dr) {
                Some(heading) if heading == self.heading => -self.strength,
                Some(heading) if heading == (self.heading + 3) % 6 => self.strength,
                _ => 0,
            }
        };
        (distance + offset).max(1) as u32
    }
}

fn ridge_heading(dq: i32, dr: i32) -> Option<usize> {
    const Y: f64 = f64::from_bits(0x3febb67a0f9096bc);
    let dx = f64::from(dq);
    let dy = f64::from(dr);
    // Heading 5 repeats heading 3, and equal positive dots favor the first
    // heading. Only one diagonal can compete with the horizontal heading.
    if dr >= 0 {
        let diagonal = dx * 0.5 + dy * Y;
        if diagonal >= dx.abs() {
            (diagonal > 0.0).then_some(0)
        } else {
            Some(if dq >= 0 { 1 } else { 4 })
        }
    } else if dq >= 0 {
        Some(if dx * 0.5 + dy * -Y > dx { 2 } else { 1 })
    } else {
        Some(if dx * -0.5 + dy * -Y >= -dx { 3 } else { 4 })
    }
}

fn ridge_seeds(rng: &mut Rng, width: u16, height: u16, count: usize) -> Vec<RidgeSeed> {
    let mut seeds: Vec<RidgeSeed> = Vec::with_capacity(count);
    for _ in 0..count {
        let y = rng.native_below(height) as i32;
        let x = rng.native_below(width) as i32;
        let mut position = axial(x, y);
        let bias = if rng.native_below(7) < 3 {
            0
        } else {
            rng.native_below(7) as i32 - 3
        };
        let heading = rng.native_below(6) as usize;
        let strength = if rng.native_below(8) < 4 {
            0
        } else {
            rng.native_below(8) as i32 - 4
        };

        while seeds
            .iter()
            .any(|prior| position.distance(prior.position) <= 6)
        {
            // Retried coordinates are already axial.
            position = Hex {
                q: rng.native_below(width) as i32,
                r: rng.native_below(height) as i32,
            };
        }
        seeds.push(RidgeSeed {
            position,
            bias,
            heading,
            strength,
        });
    }
    seeds
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Boundary {
    Open,
    Polar,
    WrapX,
}

pub(super) struct HeightField {
    x_extent: usize,
    y_extent: usize,
    heights: Vec<u8>,
}

impl HeightField {
    fn new(x_exponent: u32, y_exponent: u32) -> Self {
        let x_extent = 1 << x_exponent;
        let y_extent = 1 << y_exponent;
        Self {
            x_extent,
            y_extent,
            heights: vec![0; (x_extent + 1) * (y_extent + 1)],
        }
    }

    fn generate(
        rng: &mut Rng,
        x_exponent: u32,
        y_exponent: u32,
        grain: u32,
        boundary: Boundary,
    ) -> Self {
        let mut field = Self::new(x_exponent, y_exponent);
        let mut step = 1 << x_exponent.min(y_exponent).saturating_sub(grain);
        // The zero-filled edges already satisfy the boundary on the first pass.
        field.seed_coarse(rng, step, boundary);
        let mut bound = 256;
        while step > 1 {
            step /= 2;
            bound /= 2;
            match boundary {
                Boundary::Polar => field.clear_edges(),
                Boundary::WrapX => field.copy_wrapped_column(),
                Boundary::Open => {}
            }
            field.refine(rng, step, bound, boundary);
        }
        field
    }

    fn index(&self, x: usize, y: usize) -> usize {
        x * (self.y_extent + 1) + y
    }

    fn height(&self, x: usize, y: usize) -> i32 {
        i32::from(self.heights[self.index(x, y)])
    }

    fn set_height(&mut self, x: usize, y: usize, height: u8) {
        let index = self.index(x, y);
        self.heights[index] = height;
    }

    fn clear_edges(&mut self) {
        for x in 0..=self.x_extent {
            self.set_height(x, 0, 0);
            self.set_height(x, self.y_extent, 0);
        }
        for y in 0..=self.y_extent {
            self.set_height(0, y, 0);
            self.set_height(self.x_extent, y, 0);
        }
    }

    fn copy_wrapped_column(&mut self) {
        let width = self.y_extent + 1;
        self.heights.copy_within(0..width, self.x_extent * width);
    }

    fn active_columns(&self, boundary: Boundary) -> std::ops::Range<usize> {
        0..self.x_extent + usize::from(boundary != Boundary::WrapX)
    }

    fn seed_coarse(&mut self, rng: &mut Rng, step: usize, boundary: Boundary) {
        for x in self.active_columns(boundary).step_by(step) {
            for y in (0..=self.y_extent).step_by(step) {
                self.set_height(x, y, rng.native_below(256) as u8);
            }
        }
    }

    fn refine(&mut self, rng: &mut Rng, step: usize, bound: u16, boundary: Boundary) {
        let prior_step = 2 * step;
        for x in self.active_columns(boundary).step_by(step) {
            for y in (0..=self.y_extent).step_by(step) {
                // Only the previous lattice contributes to the average.
                let average = match (x.is_multiple_of(prior_step), y.is_multiple_of(prior_step)) {
                    (true, true) => continue,
                    (true, false) => (self.height(x, y - step) + self.height(x, y + step)) / 2,
                    (false, true) => (self.height(x - step, y) + self.height(x + step, y)) / 2,
                    (false, false) => {
                        (self.height(x - step, y - step)
                            + self.height(x - step, y + step)
                            + self.height(x + step, y - step)
                            + self.height(x + step, y + step))
                            / 4
                    }
                };
                let height = average + rng.native_below(bound) as i32 - i32::from(bound / 2);
                self.set_height(x, y, height.clamp(0, 255) as u8);
            }
        }
    }

    fn apply_tectonic_rift(&mut self, rift: &Self) {
        assert!(self.x_extent >= 16);
        assert_eq!(
            (self.x_extent, self.y_extent),
            (rift.x_extent, rift.y_extent)
        );

        let extent = self.x_extent as i32;
        let rift_column = 3 * (self.x_extent / 4);
        for y in 0..=self.y_extent {
            let center = (rift.height(rift_column, y) - 128) * extent / 1024;
            for distance in 0..16 {
                for x in [center + distance, center - distance] {
                    let x = x.rem_euclid(extent) as usize;
                    self.set_height(x, y, (self.height(x, y) * distance / 16) as u8);
                }
            }
            self.set_height(self.x_extent, y, self.height(0, y) as u8);
        }
    }

    pub(super) fn sample(&self, x: usize, y: usize, width: usize, height: usize) -> u8 {
        if x >= width || y >= height {
            return 0;
        }

        let x_scaled = x * (1000 * self.x_extent / width);
        let y_scaled = y * (1000 * self.y_extent / height);
        let i = (x_scaled / 1000).min(self.x_extent - 1);
        let j = (y_scaled / 1000).min(self.y_extent - 1);
        let x_fraction = (x_scaled - 1000 * i) as i32;
        let y_fraction = (y_scaled - 1000 * j) as i32;

        let lower = (1000 - x_fraction) * self.height(i, j) + x_fraction * self.height(i + 1, j);
        let upper =
            (1000 - x_fraction) * self.height(i, j + 1) + x_fraction * self.height(i + 1, j + 1);
        let height = (lower * (1000 - y_fraction) + upper * y_fraction) / 1_000_000;
        height.clamp(0, 255) as u8
    }

    pub(super) fn height_from_percent(&self, percent: u8) -> u8 {
        match percent {
            0 => return 0,
            100.. => return 255,
            _ => {}
        }

        let mut frequencies = [0; 256];
        for x in 0..self.x_extent {
            for y in 0..self.y_extent {
                frequencies[self.height(x, y) as usize] += 1;
            }
        }

        let area = self.x_extent * self.y_extent;
        let mut below = 0;
        for (height, frequency) in frequencies.into_iter().take(254).enumerate() {
            below += frequency;
            // `below` is the count strictly below the next possible threshold.
            if 100 * below / area > usize::from(percent) {
                return height as u8;
            }
        }
        254
    }

    fn apply_ridges(&mut self, seeds: &[RidgeSeed]) {
        self.blend_ridges(seeds, 1, 2, |seed, point| point.distance(seed.position));
    }

    fn apply_weighted_ridges(&mut self, rng: &mut Rng, count: usize, height_weight: u32) {
        let seeds = ridge_seeds(rng, self.x_extent as u16, self.y_extent as u16, count);
        self.blend_ridges(&seeds, 10, height_weight, |seed, point| {
            seed.weighted_distance(point, rng)
        });
    }

    fn blend_ridges(
        &mut self,
        seeds: &[RidgeSeed],
        ridge_weight: u32,
        height_weight: u32,
        mut distance_to: impl FnMut(&RidgeSeed, Hex) -> u32,
    ) {
        for x in 0..self.x_extent {
            for y in 0..self.y_extent {
                let point = axial(x as i32, y as i32);
                let (mut nearest, mut second) = (u32::MAX, u32::MAX);
                for seed in seeds {
                    let distance = distance_to(seed, point);
                    if distance < nearest {
                        second = nearest;
                        nearest = distance;
                    } else if distance < second {
                        second = distance;
                    }
                }
                let ridge = 255 * nearest / second;
                let height = (ridge_weight * ridge + height_weight * self.height(x, y) as u32)
                    / (ridge_weight + height_weight);
                self.set_height(x, y, height as u8);
            }
        }
    }

    fn land_mask(&self, width: usize, height: usize, water_percent: u8) -> Vec<bool> {
        let threshold = self.height_from_percent(water_percent);
        let mut land = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                land.push(self.sample(x, y, width, height) > threshold);
            }
        }
        land
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Plot, setup::MapProfile};

    const DUEL_WIDTH: usize = 44;
    const DUEL_HEIGHT: usize = 26;

    fn generate_continent(rng: &mut Rng, x_exponent: u32, y_exponent: u32) -> HeightField {
        let (continent_grain, rift_grain) = roll_grains(rng);
        generate_continent_field(rng, x_exponent, y_exponent, continent_grain, rift_grain)
    }

    fn height_checksums(
        width: usize,
        height: usize,
        at: impl Fn(usize, usize) -> u8,
    ) -> (u32, u32) {
        let mut hash = 0x811c9dc5_u32;
        let mut sum = 0;
        for y in 0..height {
            for x in 0..width {
                let height = u32::from(at(x, y));
                hash = (hash ^ height).wrapping_mul(0x01000193);
                sum += height;
            }
        }
        (hash, sum)
    }

    fn lattice_checksums(field: &HeightField) -> (u32, u32) {
        height_checksums(field.x_extent + 1, field.y_extent + 1, |x, y| {
            field.height(x, y) as u8
        })
    }

    fn duel_map_rand_after_options() -> Rng {
        let mut rng = Rng::stock_gameplay(917431);
        assert_eq!(rng.native_below(7), 3);
        assert_eq!(rng.state, 0x8869d324);
        assert_eq!(rng.native_below(3), 2);
        assert_eq!(rng.state, 0xc53c0e8d);
        rng
    }

    #[test]
    fn ridge_heading_matches_the_ordered_dot_scan() {
        fn ordered_dot_scan(dq: i32, dr: i32) -> Option<usize> {
            const Y: f64 = f64::from_bits(0x3febb67a0f9096bc);
            let mut best = None;
            let mut best_dot = 0.0;
            for (heading, (x, y)) in [
                (0.5, Y),
                (1.0, 0.0),
                (0.5, -Y),
                (-0.5, -Y),
                (-1.0, 0.0),
                (-0.5, -Y),
            ]
            .into_iter()
            .enumerate()
            {
                let dot = f64::from(dq) * x + f64::from(dr) * y;
                if dot > best_dot {
                    best = Some(heading);
                    best_dot = dot;
                }
            }
            best
        }

        // The 128-by-64 lattice permits q in -31..=127, including retried
        // seed coordinates which enter the lattice already in axial form.
        for dq in -158..=158 {
            for dr in -63..=63 {
                assert_eq!(
                    ridge_heading(dq, dr),
                    ordered_dot_scan(dq, dr),
                    "{dq}, {dr}"
                );
            }
        }

        // These scaled deltas put each diagonal exactly on its axis boundary.
        for (dq, dr, heading) in [
            (34_641, 20_000, 0),
            (-11_547, 20_000, 0),
            (34_641, -20_000, 1),
            (-34_641, -20_000, 3),
        ] {
            assert_eq!(ordered_dot_scan(dq, dr), Some(heading));
            assert_eq!(ridge_heading(dq, dr), Some(heading));
        }
    }

    #[test]
    fn stock_pangaea_resolves_random_options_once_in_map_rand_order() {
        let config = GameConfig {
            temperature: Temperature::Random,
            world_age: WorldAge::Random,
            sea_level: SeaLevel::Random,
            ..GameConfig::default()
        };
        let mut rng = Rng::stock_gameplay(917431);
        let options = MapOptions::resolve(&config, &mut rng);
        assert_eq!(options.temperature, Temperature::Standard);
        assert_eq!(options.world_age, 5);
        assert_eq!(options.water_percent, 57);
        assert_eq!(rng.state, 0x550f5842);
    }

    #[test]
    fn duel_relief_fields_match_stock_map_rand_and_heights() {
        let mut rng = Rng::stock_gameplay(0x5033f3f5);
        let mut hills = HeightField::generate(&mut rng, 7, 6, 3, Boundary::WrapX);
        assert_eq!(rng.state, 0x2d42e775);
        assert_eq!(
            height_checksums(128, 64, |x, y| hills.height(x, y) as u8).0,
            0xdf871fd1
        );
        let mut mountains = HeightField::generate(&mut rng, 7, 6, 3, Boundary::WrapX);
        assert_eq!(rng.state, 0x8950daf5);
        assert_eq!(
            height_checksums(128, 64, |x, y| mountains.height(x, y) as u8).0,
            0x38209b2e
        );

        for (field, state, active_checksum, sampled_checksum) in [
            (&mut hills, 0x196f3e67, 0xc26a3374, 0x2d59c33c),
            (&mut mountains, 0xfd483bb8, 0x135e63ab, 0xa553d3bc),
        ] {
            field.apply_weighted_ridges(&mut rng, 18, ReliefSettings::PANGAEA.ridge_height_weight);
            assert_eq!(rng.state, state);
            assert_eq!(
                height_checksums(128, 64, |x, y| field.height(x, y) as u8).0,
                active_checksum
            );
            assert_eq!(
                height_checksums(44, 26, |x, y| field.sample(x, y, 44, 26)).0,
                sampled_checksum
            );
        }
    }

    #[test]
    fn duel_relief_classification_and_coastal_lowering_match_stock() {
        let board = Board::new(44, 26, true, Plot::default());
        let mut rng = Rng::stock_gameplay(917431);
        let land = accepted_land(&board, &mut rng, 58);
        assert_eq!(rng.state, 0x5033f3f5);
        let settings = ReliefSettings::PANGAEA;
        let (hills, mountains) = relief_fields(&mut rng, 3, settings);
        let mut relief = classify_relief(&land, 44, 26, 3, &hills, &mountains, settings);
        let checksum =
            |relief: &[Relief]| height_checksums(44, 26, |x, y| relief[y * 44 + x] as u8).0;
        let counts = |relief: &[Relief]| {
            std::array::from_fn(|i| relief.iter().filter(|&&p| p as usize == i).count())
        };
        assert_eq!(counts(&relief), [684, 341, 100, 19]);
        assert_eq!(checksum(&relief), 0xec141d37);

        lower_coastal_peaks(&board, &land, &mut relief, &mut rng);
        assert_eq!(rng.state, 0xa3ccba82);
        assert_eq!(counts(&relief), [684, 341, 104, 15]);
        assert_eq!(checksum(&relief), 0x0a76028d);
    }

    #[test]
    fn duel_terrain_and_coast_match_stock() {
        let board = Board::new(44, 26, true, Plot::default());
        let mut rng = Rng::stock_gameplay(917431);
        let land = accepted_land(&board, &mut rng, 58);
        let mut rng = Rng::stock_gameplay(0x618b3593);
        let desert = map_height_field(&mut rng);
        assert_eq!(rng.state, 0x3352c513);
        let plains = map_height_field(&mut rng);
        assert_eq!(rng.state, 0x4e115493);
        let variation = map_height_field(&mut rng);
        assert_eq!(rng.state, 0xcfc6e413);
        for (field, checksum) in [
            (&desert, 0x68b4534a),
            (&plains, 0x8376c946),
            (&variation, 0xb4ea662a),
        ] {
            assert_eq!(
                height_checksums(44, 26, |x, y| field.sample(x, y, 44, 26)).0,
                checksum
            );
        }

        let mut terrain = classify_terrain(
            &board,
            &land,
            TerrainBands::for_temperature(Temperature::Standard),
            &desert,
            &plains,
            &variation,
        );
        let mut coast = initial_coast(&board, &land);
        let count_coast = |coast: &[bool]| coast.iter().filter(|&&is_coast| is_coast).count();
        assert_eq!(count_coast(&coast), 137);
        for total in [165, 206, 246] {
            expand_coast(&board, &land, &mut coast, &mut rng);
            assert_eq!(count_coast(&coast), total);
        }
        assert_eq!(rng.state, 0xd51c4464);
        assert_eq!(
            height_checksums(44, 26, |x, y| u8::from(coast[y * 44 + x])),
            (0x6c9d14ab, 246)
        );
        for (terrain, is_coast) in terrain.iter_mut().zip(coast) {
            if is_coast {
                *terrain = Terrain::Coast;
            }
        }
        let counts = std::array::from_fn::<_, 7, _>(|i| {
            terrain.iter().filter(|&&p| p as usize == i).count()
        });
        assert_eq!(counts, [235, 109, 31, 42, 43, 246, 438]);
        assert_eq!(
            height_checksums(44, 26, |x, y| terrain[y * 44 + x] as u8).0,
            0xaa650ab6
        );
    }

    #[test]
    fn duel_rift_passes_match_stock_map_rand() {
        let mut rng = duel_map_rand_after_options();
        let mut field = HeightField::new(6, 5);

        field.seed_coarse(&mut rng, 8, Boundary::Open);
        assert_eq!(rng.state, 0x020f32c6);
        assert_eq!(
            [0, 8, 16, 24, 32].map(|y| field.height(0, y)),
            [85, 233, 208, 39, 134]
        );
        assert_eq!(field.height(8, 0), 186);

        field.refine(&mut rng, 4, 128, Boundary::Open);
        assert_eq!(rng.state, 0xf8817eca);
        assert_eq!(field.height(0, 4), 101);
        assert_eq!(field.height(0, 12), 255);
        assert_eq!(field.height(4, 0), 136);
        assert_eq!(field.height(4, 4), 218);
        assert_eq!(field.height(64, 28), 127);

        field.refine(&mut rng, 2, 64, Boundary::Open);
        assert_eq!(rng.state, 0x6f432b52);
        assert_eq!(field.height(0, 2), 100);

        field.refine(&mut rng, 1, 32, Boundary::Open);
        assert_eq!(rng.state, 0xb5071662);
        assert_eq!(field.height(0, 1), 81);
    }

    #[test]
    fn duel_rift_generation_matches_stock_final_state() {
        let mut rng = Rng::stock_gameplay(917431);
        let (continent_grain, rift_grain) = roll_grains(&mut rng);
        assert_eq!((continent_grain, rift_grain), (1, 2));
        let field = generate_rift(&mut rng, 6, 5, rift_grain).unwrap();
        assert_eq!(field.heights.len(), 65 * 33);
        assert_eq!(field.height(0, 1), 81);
        assert_eq!(field.height(64, 28), 127);
        assert_eq!(rng.state, 0xb5071662);
    }

    #[test]
    fn zero_rift_grain_skips_the_rift_field() {
        let mut rng = Rng::stock_gameplay(3);
        let (continent_grain, rift_grain) = roll_grains(&mut rng);
        assert_eq!((continent_grain, rift_grain), (2, 0));
        assert!(generate_rift(&mut rng, 6, 5, rift_grain).is_none());
        assert_eq!(rng.state, 0x1bc3e5b9);
        let direct = HeightField::generate(&mut rng, 6, 5, continent_grain, Boundary::Polar);

        let mut combined_rng = Rng::stock_gameplay(3);
        let field = generate_continent(&mut combined_rng, 6, 5);
        assert_eq!(combined_rng.state, rng.state);
        assert_eq!(field.heights, direct.heights);
    }

    #[test]
    fn duel_continent_passes_match_stock_map_rand_and_heights() {
        let mut rng = Rng::stock_gameplay(0xb5071662);
        let mut field = HeightField::new(6, 5);
        field.seed_coarse(&mut rng, 16, Boundary::Polar);
        assert_eq!(rng.state, 0x36edff9d);
        for (step, bound, state) in [
            (8, 128, 0x0fafd427),
            (4, 64, 0x302ba7db),
            (2, 32, 0x4b01c9c3),
            (1, 16, 0x287f3793),
        ] {
            field.clear_edges();
            field.refine(&mut rng, step, bound, Boundary::Polar);
            assert_eq!(rng.state, state);
        }
        assert_eq!(lattice_checksums(&field), (0x2906e696, 84897));
    }

    #[test]
    fn duel_rifted_continent_matches_stock_heights_without_extra_draws() {
        let mut rng = Rng::stock_gameplay(917431);
        let field = generate_continent(&mut rng, 6, 5);
        assert_eq!(rng.state, 0x287f3793);
        assert_eq!(lattice_checksums(&field), (0xf59efe1b, 76876));
        assert_eq!(field.height(8, 8), 5);
        assert_eq!(field.height(15, 17), 57);
        assert_eq!(field.height(16, 16), 56);
        assert_eq!(field.height(32, 16), 224);
        assert_eq!(field.height(48, 16), 13);
        assert_eq!(field.height(63, 16), 2);
        for y in 0..=field.y_extent {
            assert_eq!(field.height(0, y), field.height(field.x_extent, y));
        }
    }

    #[test]
    fn duel_sampled_heights_match_stock_bilinear_projection() {
        let mut rng = Rng::stock_gameplay(917431);
        let field = generate_continent(&mut rng, 6, 5);
        let sample = |x, y| field.sample(x, y, 44, 26);

        assert_eq!(height_checksums(44, 26, sample), (0xf1d45acb, 42458));
        assert_eq!(sample(5, 8), 11);
        assert_eq!(sample(11, 13), 56);
        assert_eq!(sample(22, 13), 223);
        assert_eq!(sample(33, 13), 13);
        assert_eq!(sample(43, 13), 2);
        assert_eq!(sample(44, 13), 0);
        assert_eq!(sample(22, 26), 0);
        assert_eq!(rng.state, 0x287f3793);
    }

    #[test]
    fn percent_threshold_uses_active_lattice_and_truncated_strict_fraction() {
        let mut field = HeightField::new(2, 2);
        for x in 0..field.x_extent {
            for y in 0..field.y_extent {
                field.set_height(x, y, 140);
            }
        }
        field.set_height(0, 0, 5);
        field.set_height(1, 0, 80);

        assert_eq!(field.height_from_percent(0), 0);
        assert_eq!(field.height_from_percent(5), 5);
        assert_eq!(field.height_from_percent(6), 80);
        assert_eq!(field.height_from_percent(11), 80);
        assert_eq!(field.height_from_percent(12), 140);
        assert_eq!(field.height_from_percent(99), 140);
        assert_eq!(field.height_from_percent(100), 255);
        assert_eq!(field.height_from_percent(u8::MAX), 255);
    }

    #[test]
    fn three_plate_ridges_match_stock_ridge_builder() {
        let mut rng = Rng::stock_gameplay(917431);
        let mut field = generate_continent(&mut rng, 6, 5);
        let seeds = ridge_seeds(&mut rng, 64, 32, 3);
        assert_eq!(
            seeds
                .iter()
                .map(|seed| (seed.position.q, seed.position.r))
                .collect::<Vec<_>>(),
            [(30, 9), (46, 9), (9, 0)]
        );
        assert_eq!(rng.state, 0x7b37a100);
        field.apply_ridges(&seeds);

        assert_eq!(lattice_checksums(&field).0, 0x65542229);
        assert_eq!(
            height_checksums(64, 32, |x, y| field.height(x, y) as u8).0,
            0x19bc8200
        );
        assert_eq!(field.height_from_percent(58), 78);
        assert_eq!(
            height_checksums(44, 26, |x, y| field.sample(x, y, 44, 26)).0,
            0x6e226628
        );
        let land = field.land_mask(44, 26, 58);
        assert_eq!(
            height_checksums(44, 26, |x, y| u8::from(land[y * 44 + x])),
            (0x8fa99266, 453)
        );

        let mut first_attempt_rng = Rng::stock_gameplay(917431);
        assert_eq!(
            land_candidate::<3>(&mut first_attempt_rng, DUEL_WIDTH, DUEL_HEIGHT, 58),
            land
        );
        assert_eq!(first_attempt_rng.state, rng.state);
    }

    #[test]
    fn ridge_seed_retries_use_axial_coordinates_and_two_draws() {
        let mut rng = Rng::stock_gameplay(5);
        let seeds = ridge_seeds(&mut rng, 64, 32, 3);

        // The third seed rejects (47, 11) and (32, 15) before accepting (23, 9).
        assert_eq!(
            seeds
                .iter()
                .map(|seed| (seed.position.q, seed.position.r))
                .collect::<Vec<_>>(),
            [(36, 9), (51, 8), (23, 9)]
        );
        assert_eq!(rng.state, 0x4e6fbed6);
    }

    #[test]
    fn duel_pangaea_applies_stock_coast_and_skips_custom_maps() {
        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: DUEL_WIDTH as u32,
            height: DUEL_HEIGHT as u32,
            seed: 591945,
            map_seed: Some(917431),
            ..GameConfig::default()
        };
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let empty_wonders = BTreeSet::new();
        let StockMap { land, .. } =
            super::super::generate_stock_map(&mut board, &config, Some(&empty_wonders)).unwrap();

        let mut candidate_rng = Rng::stock_gameplay(917431);
        let candidate = land_candidate::<4>(&mut candidate_rng, DUEL_WIDTH, DUEL_HEIGHT, 58);
        assert_eq!(candidate_rng.state, 0x5033f3f5);

        // The accepted base landmask precedes the six inland lakes.
        assert_eq!(
            height_checksums(DUEL_WIDTH, DUEL_HEIGHT, |x, y| {
                u8::from(candidate[y * DUEL_WIDTH + x])
            }),
            (0x7d306085, 460)
        );
        let largest = largest_landmass(&board, &candidate);
        assert_eq!(largest.into_iter().filter(|&is_land| is_land).count(), 460);
        assert_eq!(
            land.iter()
                .zip(&candidate)
                .filter(|(is_land, was_land)| is_land != was_land)
                .count(),
            18
        );
        assert_eq!(land.iter().filter(|&&is_land| is_land).count(), 442);

        let coast = height_checksums(44, 26, |x, y| {
            u8::from(board.plots[y * 44 + x].terrain == Terrain::Coast)
        });
        assert_eq!(coast.1, 264);
        assert!(
            board
                .plots
                .iter()
                .any(|plot| plot.terrain == Terrain::Mountain)
        );
        assert!(board.plots.iter().any(|plot| plot.hills));
        assert!(
            board
                .plots
                .iter()
                .zip(&land)
                .all(|(plot, &land)| land != crate::query::is_water(plot))
        );

        let mut custom_size = Board::new(config.width - 1, config.height, true, Plot::default());
        assert!(super::super::generate_stock_map(&mut custom_size, &config, None).is_none());
        assert!(
            custom_size
                .plots
                .iter()
                .all(|plot| *plot == Plot::default())
        );
    }

    #[test]
    fn duel_pangaea_stamp_and_volcanoes_match_map_rand_at_add_rivers() {
        let config = GameConfig {
            map_seed: Some(917431),
            ..GameConfig::default()
        };
        let mut board = Board::new(44, 26, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let options = MapOptions::resolve(&config, &mut rng);
        let land = generate_base_terrain(&mut board, &mut rng, &options);
        assert_eq!(rng.state, 0xd51c4464);

        let stamp = stamp_duel_continent(&board, &mut rng);
        assert_eq!(stamp.id, ContinentId(27));
        assert_eq!(stamp.name, "Nena");
        let expected_land: Vec<_> = board.ids().filter(|id| land[id.0 as usize]).collect();
        assert_eq!(stamp.plots, expected_land);
        assert_eq!(stamp.plots.len(), 460);
        assert_eq!(rng.state, 0xe16a00eb);

        let candidates = volcano_candidates(&board);
        assert_eq!(candidates, [627, 584, 366, 410, 367, 771].map(PlotId));
        assert_eq!(
            shuffle_volcano_candidates(candidates, &mut rng.clone()),
            [410, 367, 771, 366, 584, 627].map(PlotId)
        );
        assert_eq!(
            place_duel_volcanoes(&board, &land, options.world_age, &mut rng),
            [PlotId(410), PlotId(771)]
        );
        assert_eq!(rng.state, 0x837dde1d);
    }

    #[test]
    fn duel_continent_stamp_includes_small_wrapped_water_bodies() {
        let mut board = Board::new(20, 1, true, Plot::default());
        for id in (4..14).chain(18..20).chain(0..2).map(PlotId) {
            board.get_mut(id).unwrap().terrain = Terrain::Coast;
        }
        let stamp = stamp_duel_continent(&board, &mut Rng::stock_gameplay(10));
        assert_eq!(
            stamp.plots,
            (0..4).chain(14..20).map(PlotId).collect::<Vec<_>>()
        );
    }

    #[test]
    fn opening_keeps_native_coast_and_places_vegetation_on_stock_pangaea() {
        use crate::{
            model::Feature,
            setup::{Rainfall, new_game},
        };

        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591945,
            map_seed: Some(917431),
            rainfall: Rainfall::Wet,
            major_players: 2,
            city_states: 0,
            natural_wonder_pool: Some(Vec::new()),
            ..GameConfig::default()
        };
        let rules = crate::content::stock_ruleset();
        let game = new_game(&rules, config.clone()).unwrap();
        rivers::tests::assert_fixture_rivers(&game.board);
        let coast = |board: &Board| {
            height_checksums(44, 26, |x, y| {
                u8::from(board.plots[y * 44 + x].terrain == Terrain::Coast)
            })
        };
        assert_eq!(coast(&game.board).1, 264);
        let geography = &game.systems.geography;
        let nena = ContinentId(27);
        assert_eq!(geography.continent_names, [(nena, "Nena".into())].into());
        assert_eq!(geography.continents.len(), 460);
        let mut lake_tiles = 0;
        for id in game.board.ids() {
            let tile = game.board.get(id).unwrap();
            let is_lake = crate::geography::is_lake(&game, id);
            lake_tiles += usize::from(is_lake);
            let expected = (!crate::query::is_water(tile) || is_lake).then_some(nena);
            assert_eq!(geography.continents.get(&id).copied(), expected);
        }
        assert_eq!(lake_tiles, 18);
        let volcanoes: Vec<_> = game
            .systems
            .environment
            .volcano_sites
            .as_ref()
            .unwrap()
            .iter()
            .map(|site| site.plot)
            .collect();
        assert_eq!(volcanoes, [PlotId(410), PlotId(771)]);
        let hazards = &game.systems.environment.hazards;
        for id in game.board.ids() {
            assert_eq!(hazards[&id].volcano, volcanoes.contains(&id));
        }
        for id in volcanoes {
            assert_eq!(game.board.get(id).unwrap().terrain, Terrain::Mountain);
        }
        for feature in [
            Feature::Woods,
            Feature::Rainforest,
            Feature::Marsh,
            Feature::Ice,
            Feature::Reef,
        ] {
            assert!(
                game.board
                    .plots
                    .iter()
                    .any(|plot| plot.feature == Some(feature))
            );
        }

        let custom = new_game(
            &rules,
            GameConfig {
                width: 45,
                ..config
            },
        )
        .unwrap();
        assert_eq!(custom.board.width, 45);
        for id in custom.board.ids() {
            if custom.board.get(id).unwrap().terrain == Terrain::Coast {
                assert!(
                    custom
                        .board
                        .neighbors(id)
                        .iter()
                        .any(|&n| { !crate::query::is_water(custom.board.get(n).unwrap()) })
                );
            }
        }
    }

    #[test]
    fn generated_ice_melt_schedule_survives_snapshot_and_first_climate_phase() {
        use crate::{Simulator, environment, model::Feature};
        use std::sync::Arc;

        let rules = Arc::new(crate::content::stock_ruleset());
        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591945,
            map_seed: Some(917431),
            major_players: 2,
            city_states: 0,
            natural_wonder_pool: Some(Vec::new()),
            ..GameConfig::default()
        };
        let game = crate::setup::new_game(&rules, config.clone()).unwrap();
        let mut before_setup = Board::new(config.width, config.height, true, Plot::default());
        let generated =
            super::super::generate_stock_map(&mut before_setup, &config, Some(&BTreeSet::new()))
                .unwrap();
        let phases = generated.geography.unwrap().ice_melt_phases;

        assert_eq!(game.systems.environment.ice_melt_phases, phases);
        assert!(phases.values().any(|&phase| phase == 1));
        let ice = |board: &Board| {
            board
                .ids()
                .filter(|&plot| board.get(plot).unwrap().feature == Some(Feature::Ice))
                .collect::<Vec<_>>()
        };
        assert_eq!(ice(&game.board), ice(&before_setup));

        for phases in [phases, Default::default()] {
            let mut game = game.clone();
            environment::set_generated_ice_melt_phases(&mut game, phases.clone());
            let initial = ice(&game.board);
            let snapshot = Simulator::new(rules.clone(), game)
                .unwrap()
                .snapshot_json()
                .unwrap();
            let mut resumed = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
            assert_eq!(resumed.game.systems.environment.ice_melt_phases, phases);

            let actor = resumed.game.active_player;
            let threshold = resumed.game.map_size.co2_per_climate_point() * 2;
            resumed
                .game
                .systems
                .environment
                .emissions
                .insert(actor, threshold);
            resumed.game.turn += 1;
            environment::on_round(&rules, &mut resumed.game);

            assert_eq!(resumed.game.systems.environment.climate_phase, 1);
            let expected: Vec<_> = initial
                .into_iter()
                .filter(|plot| phases.get(plot) != Some(&1))
                .collect();
            assert_eq!(ice(&resumed.game.board), expected);
        }
    }

    #[test]
    fn generated_lake_wonder_preserves_the_duel_continent_stamp() {
        let rules = crate::content::stock_ruleset();
        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591945,
            map_seed: Some(917431),
            major_players: 2,
            city_states: 0,
            natural_wonder_pool: Some(vec!["crater_lake".into()]),
            ..GameConfig::default()
        };
        let game = crate::setup::new_game(&rules, config).unwrap();
        let wonder = game.systems.geography.wonders.values().next().unwrap();
        assert_eq!(wonder.kind, crate::geography::NaturalWonder::CraterLake);
        for &id in &wonder.tiles {
            assert_eq!(game.board.get(id).unwrap().terrain, Terrain::Coast);
            assert_eq!(
                crate::geography::continent(&game, id),
                Some(ContinentId(27))
            );
        }
    }

    #[test]
    fn standard_pangaea_projects_the_landmask_to_its_stock_dimensions() {
        let config = GameConfig {
            map_size: MapSize::Standard,
            map_profile: MapProfile::Pangaea,
            width: 84,
            height: 54,
            seed: (9 << 32) | 917431,
            ..GameConfig::default()
        };
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let StockMap {
            land, geography, ..
        } = super::super::generate_stock_map(&mut board, &config, None).unwrap();

        assert!(geography.is_none());
        // Independently computed by projecting the verified lattice onto the Standard grid.
        assert_eq!(
            height_checksums(84, 54, |x, y| u8::from(land[y * 84 + x])),
            (0x212631f6, 1835)
        );
    }
}
