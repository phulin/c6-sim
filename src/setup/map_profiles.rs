use super::{GameConfig, Temperature};
#[cfg(test)]
use crate::model::CivilizationKind;
#[cfg(test)]
use crate::model::LeaderKind;
#[cfg(test)]
use crate::model::UnitKind;
use crate::{
    geography::{ContinentStamp, NaturalWonder, WonderId, WonderInstance, map_regions::Partition},
    hex::Board,
    ids::PlotId,
    model::MapSize,
    rng::Rng,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    str::FromStr,
};

mod stock_continents;
mod stock_pangaea;

pub(super) use stock_pangaea::can_place_start_resource;

/// Landmass generation for a new game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MapProfile {
    #[default]
    Continents,
    ContinentsAndIslands,
    Pangaea,
    IslandPlates,
    Fractal,
    SplinteredFractal,
    Terra,
    InlandSea,
    Lakes,
    SevenSeas,
    SmallContinents,
    Primordial,
    TiltedAxis,
}

impl FromStr for MapProfile {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "continents" => Ok(Self::Continents),
            "continents-and-islands" => Ok(Self::ContinentsAndIslands),
            "pangaea" => Ok(Self::Pangaea),
            "island-plates" => Ok(Self::IslandPlates),
            "fractal" => Ok(Self::Fractal),
            "splintered-fractal" => Ok(Self::SplinteredFractal),
            "terra" => Ok(Self::Terra),
            "inland-sea" => Ok(Self::InlandSea),
            "lakes" => Ok(Self::Lakes),
            "seven-seas" => Ok(Self::SevenSeas),
            "small-continents" => Ok(Self::SmallContinents),
            "primordial" => Ok(Self::Primordial),
            "tilted-axis" => Ok(Self::TiltedAxis),
            _ => Err(
                "map profile must be continents, continents-and-islands, pangaea, island-plates, fractal, splintered-fractal, terra, inland-sea, lakes, seven-seas, small-continents, primordial, or tilted-axis",
            ),
        }
    }
}

/// Controls the initial proportions of land and water during map generation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SeaLevel {
    Low,
    #[default]
    Standard,
    High,
    Random,
}

impl SeaLevel {
    pub(super) fn is_standard(&self) -> bool {
        *self == Self::Standard
    }

    fn land_adjustment(self, rng: &Rng) -> i32 {
        match self {
            Self::Low => 1,
            Self::Standard => 0,
            Self::High => -1,
            Self::Random => [1, 0, -1][Rng::new(!rng.state).below(3).unwrap() as usize],
        }
    }
}

impl FromStr for SeaLevel {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "low" => Ok(Self::Low),
            "standard" => Ok(Self::Standard),
            "high" => Ok(Self::High),
            "random" => Ok(Self::Random),
            _ => Err("sea level must be low, standard, high, or random"),
        }
    }
}

pub(super) struct StockMap {
    pub land: Vec<bool>,
    pub temperature: Temperature,
    pub continent_stamps: Vec<ContinentStamp>,
    pub volcanoes: Vec<PlotId>,
    pub geography: Option<StockGeography>,
}

pub(super) struct StockGeography {
    pub ice_melt_phases: BTreeMap<PlotId, u8>,
    pub natural_wonders: Option<BTreeMap<WonderId, WonderInstance>>,
    pub coastal_lowlands: Option<BTreeMap<PlotId, u8>>,
    pub map_regions: Option<Partition>,
}

fn has_stock_dimensions(board: &Board, size: MapSize) -> bool {
    let dimensions = match size {
        MapSize::Duel => (44, 26),
        MapSize::Tiny => (60, 38),
        MapSize::Small => (74, 46),
        MapSize::Standard => (84, 54),
        MapSize::Large => (96, 60),
        MapSize::Huge => (106, 66),
    };
    board.wrap_x && (board.width, board.height) == dimensions
}

fn generate_stock_geography(
    board: &mut Board,
    config: &GameConfig,
    wonder_pool: Option<&BTreeSet<NaturalWonder>>,
    rng: &mut Rng,
) -> Option<StockMap> {
    if !has_stock_dimensions(board, config.map_size) {
        return None;
    }
    match config.map_profile {
        MapProfile::Pangaea => Some(stock_pangaea::generate(board, config, wonder_pool, rng)),
        MapProfile::Continents => Some(stock_continents::generate(board, config, wonder_pool, rng)),
        _ => None,
    }
}

#[cfg(test)]
fn generate_stock_map(
    board: &mut Board,
    config: &GameConfig,
    wonder_pool: Option<&BTreeSet<NaturalWonder>>,
) -> Option<StockMap> {
    let mut rng = Rng::stock_gameplay(config.map_seed.unwrap_or(config.seed));
    generate_stock_geography(board, config, wonder_pool, &mut rng)
}

pub(super) fn generate_stock_map_with_resources(
    board: &mut Board,
    config: &GameConfig,
    wonder_pool: Option<&BTreeSet<NaturalWonder>>,
    rng: &mut Rng,
) -> Option<(StockMap, bool)> {
    let map = generate_stock_geography(board, config, wonder_pool, rng)?;
    let mut resources_placed = false;
    if matches!(
        (config.map_profile, config.map_size),
        (MapProfile::Pangaea, MapSize::Duel) | (MapProfile::Continents, MapSize::Standard)
    ) && let Some(wonders) = map
        .geography
        .as_ref()
        .and_then(|geography| geography.natural_wonders.as_ref())
    {
        stock_pangaea::place_resources(board, config, &map.continent_stamps, wonders, rng);
        resources_placed = true;
    }
    Some((map, resources_placed))
}

pub(super) fn generate_land_mask(board: &Board, rng: &mut Rng, config: &GameConfig) -> Vec<bool> {
    let adjustment = config.sea_level.land_adjustment(rng);
    match config.map_profile {
        MapProfile::Continents => continents(board.width, board.height, rng, adjustment),
        MapProfile::ContinentsAndIslands => continents_and_islands(board, rng, adjustment),
        MapProfile::Pangaea => pangaea(board, rng, adjustment),
        MapProfile::IslandPlates => island_plates(board, rng, adjustment),
        MapProfile::Fractal | MapProfile::SplinteredFractal => fractal(
            board,
            rng,
            adjustment,
            config.map_profile == MapProfile::SplinteredFractal,
        ),
        MapProfile::Terra => terra(board, rng, adjustment),
        MapProfile::InlandSea => inland_sea(board, rng),
        MapProfile::Lakes => lakes(board, rng, adjustment),
        MapProfile::SevenSeas => seven_seas(board, rng, adjustment),
        MapProfile::SmallContinents => small_continents(board, rng, adjustment),
        MapProfile::Primordial => primordial(board, rng, adjustment),
        MapProfile::TiltedAxis => tilted_axis(board, rng, adjustment),
    }
}

fn inland_sea(board: &Board, rng: &mut Rng) -> Vec<bool> {
    let (width, height) = (board.width, board.height);
    let center_x = width / 2 - width / 24 + rng.below((width / 12).max(1)).unwrap();
    let center_y = height / 2 - height / 24 + rng.below((height / 12).max(1)).unwrap();
    let radius_x = width * (30 + rng.below(6).unwrap()) / 100;
    let radius_y = height * (28 + rng.below(8).unwrap()) / 100;
    let x_inset = (width / 7).max(2);
    let y_inset = (height / 7).max(2);
    let shore_variation = (width / 20).max(2);
    let mut land = vec![true; board.plots.len()];

    let squared_x = u64::from(radius_x).pow(2);
    let squared_y = u64::from(radius_y).pow(2);
    for y in (center_y - radius_y).max(y_inset)..=(center_y + radius_y).min(height - y_inset - 1) {
        // An elliptic row span with independent shoreline variation on each
        // side. Every span includes the center column to keep the basin connected.
        let dy = u64::from(y.abs_diff(center_y));
        let half_width = ((squared_x * (squared_y - dy * dy)).isqrt() / u64::from(radius_y)) as u32;
        let half_width = half_width.max(1);
        let west = center_x
            .saturating_sub(half_width + rng.below(shore_variation).unwrap())
            .max(x_inset);
        let east =
            (center_x + half_width + rng.below(shore_variation).unwrap()).min(width - x_inset - 1);
        let row = y * width;
        land[(row + west) as usize..=(row + east) as usize].fill(false);
    }
    land
}

pub(super) fn largest_landmass(board: &Board, land: &[bool]) -> Vec<bool> {
    let mut unseen = land.to_vec();
    let mut largest = Vec::new();
    for start in board.ids() {
        if !std::mem::take(&mut unseen[start.0 as usize]) {
            continue;
        }
        let mut frontier = vec![start];
        let mut component = Vec::new();
        while let Some(plot) = frontier.pop() {
            component.push(plot);
            for neighbor in board.neighbors(plot) {
                if std::mem::take(&mut unseen[neighbor.0 as usize]) {
                    frontier.push(neighbor);
                }
            }
        }
        // The first component in plot order wins a size tie.
        if component.len() > largest.len() {
            largest = component;
        }
    }
    let mut mainland = vec![false; land.len()];
    for plot in largest {
        mainland[plot.0 as usize] = true;
    }
    mainland
}

fn continents(width: u32, height: u32, rng: &mut Rng, adjustment: i32) -> Vec<bool> {
    let chance = 57_u32.saturating_add_signed(4 * adjustment);
    let mut land: Vec<bool> = (0..width * height)
        .map(|_| rng.below(100).unwrap() < chance)
        .collect();
    // Smooth nearby samples to form coherent continents rather than independent tiles.
    for _ in 0..3 {
        let old = land.clone();
        for y in 0..height {
            for x in 0..width {
                let mut count = 0;
                let mut samples = 0;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx >= 0 && ny >= 0 && nx < width as i32 && ny < height as i32 {
                            samples += 1;
                            count += i32::from(old[(ny as u32 * width + nx as u32) as usize]);
                        }
                    }
                }
                land[(y * width + x) as usize] = count * 2 >= samples;
            }
        }
    }
    land
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tile {
    Outside,
    Frontier,
    Inside,
}

struct GrowthTargets {
    standard: u32,
    selected: u32,
}

impl GrowthTargets {
    fn new(area: u32, percent: u32, adjustment: i32) -> Self {
        Self {
            standard: area * percent / 100,
            selected: area * percent.saturating_add_signed(10 * adjustment) / 100,
        }
    }
}

/// Interpolated random heights. On wrapping boards the last column blends
/// back into the first. Odd rows sample half a tile farther east.
struct ValueNoise {
    column_cells: u32,
    columns: u32,
    rows: u32,
    heights: Vec<i32>,
}

impl ValueNoise {
    const SCALE: i32 = 1024;

    fn new(board: &Board, cells: u32, rng: &mut Rng) -> Self {
        let short_side = board.width.min(board.height);
        let column_cells = (cells * board.width / short_side).min(board.width / 2);
        let columns = column_cells + u32::from(!board.wrap_x);
        let rows = (cells * board.height / short_side).min(board.height / 2);
        let heights = (0..columns * (rows + 1))
            .map(|_| rng.below(16_384).unwrap() as i32 - 8192)
            .collect();
        Self {
            column_cells,
            columns,
            rows,
            heights,
        }
    }

    fn sample(&self, board: &Board, x: u32, y: u32) -> i32 {
        let (left, x_weight) = Self::axis(2 * x + (y & 1), self.column_cells, 2 * board.width);
        let (top, y_weight) = Self::axis(y, self.rows, board.height);
        let right = (left + 1) % self.columns;
        let height = |x, y| self.heights[(y * self.columns + x) as usize];
        let north = Self::blend(height(left, top), height(right, top), x_weight);
        let south = Self::blend(height(left, top + 1), height(right, top + 1), x_weight);
        Self::blend(north, south, y_weight)
    }

    fn axis(position: u32, cells: u32, span: u32) -> (u32, i32) {
        let scaled = u64::from(position) * u64::from(cells);
        let span = u64::from(span);
        let t = ((scaled % span) * Self::SCALE as u64 / span) as i32;
        let weight = (t * t / Self::SCALE) * (3 * Self::SCALE - 2 * t) / Self::SCALE;
        ((scaled / span) as u32, weight)
    }

    fn blend(left: i32, right: i32, weight: i32) -> i32 {
        left + (right - left) * weight / Self::SCALE
    }
}

fn fractal(board: &Board, rng: &mut Rng, adjustment: i32, splintered: bool) -> Vec<bool> {
    let grain = 2 + rng.below(4).unwrap();
    let coarse = ValueNoise::new(board, grain, rng);
    let middle = ValueNoise::new(board, 2 * grain, rng);
    let fine = ValueNoise::new(board, 4 * grain, rng);
    let standard = if splintered { 55 } else { 54 };
    land_at_waterline(board, standard, adjustment, |x, y| {
        let coarse = coarse.sample(board, x, y);
        let middle = middle.sample(board, x, y);
        let fine = fine.sample(board, x, y);
        if splintered {
            // Follow winding ridges near the middle field's zero contour.
            // Coarse and fine heights break up the ridges and vary their width.
            3 * coarse - 5 * middle.abs() + 2 * fine
        } else {
            4 * coarse + 4 * middle + fine
        }
    })
}

fn primordial(board: &Board, rng: &mut Rng, adjustment: i32) -> Vec<bool> {
    let continent_grain = 2 + rng.below(3).unwrap();
    let island_grain = 5 + rng.below(5).unwrap();
    let standard = 51 + rng.below(9).unwrap();
    let continents = ValueNoise::new(board, continent_grain, rng);
    let shelves = ValueNoise::new(board, 2 * continent_grain, rng);
    let summits = ValueNoise::new(board, island_grain, rng);
    land_at_waterline(board, standard, adjustment, |x, y| {
        let continent = continents.sample(board, x, y);
        let shelf = shelves.sample(board, x, y);
        let summit = summits.sample(board, x, y);
        let mainland_height = 5 * continent + 3 * shelf;
        // Smaller peaks can break the surface in shallow seas while leaving
        // the broad landmasses and the deeper water between them intact.
        let island_height = 2 * continent + shelf + 6 * summit - 24_000;
        mainland_height.max(island_height)
    })
}

/// The map is a bounded projection. Distances are in percent of each
/// half-axis, with the hex centers offset half a tile on odd rows.
pub(super) fn polar_radius(width: u32, height: u32, x: u32, y: u32) -> u64 {
    let dx =
        u64::from((4 * x + 2 * (y & 1) + 1).abs_diff(2 * width)) * 100 / (2 * u64::from(width));
    let dy = u64::from((2 * y + 1).abs_diff(height)) * 100 / u64::from(height);
    (dx * dx + dy * dy).isqrt()
}

fn tilted_axis(board: &Board, rng: &mut Rng, adjustment: i32) -> Vec<bool> {
    let grain = 2 + rng.below(2).unwrap();
    let standard = 47 + rng.below(7).unwrap();
    let continents = ValueNoise::new(board, grain, rng);
    let shelves = ValueNoise::new(board, 2 * grain, rng);
    let shores = ValueNoise::new(board, 4 * grain, rng);
    land_at_waterline(board, standard, adjustment, |x, y| {
        let radius = polar_radius(board.width, board.height, x, y);
        if radius <= 22 {
            return i32::MIN;
        }
        // Depress the floor of the polar sea and its shelf. The broad heights
        // form continents around that basin, while finer relief creates islands.
        let polar_sea = 700 * 40_u64.saturating_sub(radius) as i32;
        5 * continents.sample(board, x, y)
            + 3 * shelves.sample(board, x, y)
            + 2 * shores.sample(board, x, y)
            - polar_sea
    })
}

fn land_at_waterline(
    board: &Board,
    standard_percent: u32,
    adjustment: i32,
    height: impl Fn(u32, u32) -> i32,
) -> Vec<bool> {
    let mut ranked: Vec<_> = board
        .ids()
        .map(|plot| (height(plot.0 % board.width, plot.0 / board.width), plot))
        .collect();
    let area = board.width * board.height;
    let targets = GrowthTargets::new(area, standard_percent, adjustment);
    let cutoff = (area - targets.selected) as usize;
    // Raise or lower the waterline on the same landscape at every Sea Level.
    ranked.select_nth_unstable(cutoff);
    let mut land = vec![false; board.plots.len()];
    for &(_, plot) in &ranked[cutoff..] {
        land[plot.0 as usize] = true;
    }
    land
}

fn grow_region(
    board: &Board,
    tiles: &mut [Tile],
    rng: &mut Rng,
    core: &[PlotId],
    targets: GrowthTargets,
    contains: impl Fn(PlotId) -> bool,
) {
    let mut frontier = Vec::new();
    let queue_neighbors = |from, tiles: &mut [Tile], frontier: &mut Vec<PlotId>| {
        for neighbor in board.neighbors(from) {
            let tile = &mut tiles[neighbor.0 as usize];
            if *tile == Tile::Outside && contains(neighbor) {
                *tile = Tile::Frontier;
                frontier.push(neighbor);
            }
        }
    };

    for &plot in core {
        tiles[plot.0 as usize] = Tile::Inside;
    }
    for &plot in core {
        queue_neighbors(plot, tiles, &mut frontier);
    }
    // Keep the Standard roll sequence so later region centers and sizes stay fixed.
    // A larger footprint extends that growth with a copy of the map stream.
    let mut extra = None;
    for size in core.len() as u32..targets.standard.max(targets.selected) {
        let growth_rng = if size < targets.standard {
            &mut *rng
        } else {
            extra.get_or_insert_with(|| rng.clone())
        };
        let Some(index) = growth_rng.below(frontier.len() as u32) else {
            break;
        };
        let plot = frontier.swap_remove(index as usize);
        if size < targets.selected {
            tiles[plot.0 as usize] = Tile::Inside;
        }
        queue_neighbors(plot, tiles, &mut frontier);
    }
}

// Reserve an interior with room for a start before growing a large landmass.
fn interior_core(board: &Board, center: PlotId) -> Vec<PlotId> {
    let mut core = board.neighbors(center);
    core.insert(0, center);
    core
}

fn pangaea(board: &Board, rng: &mut Rng, adjustment: i32) -> Vec<bool> {
    let (width, height) = (board.width, board.height);
    let mut tiles = vec![Tile::Outside; board.plots.len()];
    let y = height / 4 + rng.below(height / 2).unwrap();
    let x = rng.below(width).unwrap();
    let targets = GrowthTargets::new(width * height, 56 + rng.below(8).unwrap(), adjustment);
    let rows = 1..height - 1;
    grow_region(
        board,
        &mut tiles,
        rng,
        &interior_core(board, PlotId(y * width + x)),
        targets,
        |p| rows.contains(&(p.0 / width)),
    );
    tiles.into_iter().map(|tile| tile == Tile::Inside).collect()
}

fn partition(length: u32, parts: u32) -> impl Iterator<Item = Range<u32>> {
    let (base, extra) = (length / parts, length % parts);
    (0..parts).map(move |i| {
        let start = i * base + i.min(extra);
        start..start + base + u32::from(i < extra)
    })
}

fn lakes(board: &Board, rng: &mut Rng, land_adjustment: i32) -> Vec<bool> {
    let (width, height) = (board.width, board.height);
    let column_count = (width / 12).max(2);
    let band_count = (height / 11).max(1);
    let small_basin_parity = rng.below(2).unwrap() as usize;
    let mut tiles = vec![Tile::Outside; board.plots.len()];
    for (band, rows) in partition(height, band_count).enumerate() {
        // A dry row between bands and a dry column between basins keep the
        // main landmass connected, including at each band's wrap seam.
        let rows = rows.start.max(1)..rows.end - 1;
        let shift = rng.below(width).unwrap();
        for (sector, cols) in partition(width, column_count).enumerate() {
            let cols = cols.start..cols.end - 1;
            let w = cols.end - cols.start;
            let h = rows.end - rows.start;
            let x = cols.start + rng.below(w).unwrap();
            let y = rows.start + rng.below(h).unwrap();
            let center = PlotId(y * width + (x + shift) % width);
            let (standard, step) = if (band + sector) % 2 == small_basin_parity {
                // Even at High Sea Level, these basins stay within the
                // simulator's nine-tile limit for freshwater lakes.
                (4 + rng.below(4).unwrap(), 2)
            } else {
                let area = w * h;
                (area * (32 + rng.below(14).unwrap()) / 100, area / 8)
            };
            let targets = GrowthTargets {
                standard,
                selected: standard.saturating_add_signed(-(step as i32) * land_adjustment),
            };
            grow_region(board, &mut tiles, rng, &[center], targets, |p| {
                rows.contains(&(p.0 / width))
                    && cols.contains(&((p.0 % width + width - shift) % width))
            });
        }
    }
    tiles.into_iter().map(|tile| tile != Tile::Inside).collect()
}

// Round off isolated specks and tips. Simultaneous, one-way changes preserve
// nested Sea Level footprints and leave the continuous separators intact.
fn smooth_shores(board: &Board, land: Vec<bool>, fill_with_land: bool) -> Vec<bool> {
    let geometry = board.geometry();
    let mut neighbors = [PlotId(0); 6];
    board
        .ids()
        .map(|plot| {
            let is_land = land[plot.0 as usize];
            if is_land == fill_with_land {
                return is_land;
            }
            let adjacent = geometry.neighbors_into(plot, &mut neighbors);
            if adjacent.len() == 6
                && adjacent
                    .iter()
                    .filter(|p| land[p.0 as usize] == fill_with_land)
                    .count()
                    >= 5
            {
                fill_with_land
            } else {
                is_land
            }
        })
        .collect()
}

fn seven_seas(board: &Board, rng: &mut Rng, land_adjustment: i32) -> Vec<bool> {
    let (width, height) = (board.width, board.height);
    let columns = (width / 15 + 1).clamp(2, 4);
    let bands = (height / 12).clamp(1, 2);
    // On the shortest boards, leave a complete start ring on at least one
    // side even if High Sea Level fills both available basin footprints.
    let north_inset = if height == 8 {
        1 + 2 * rng.below(2).unwrap()
    } else {
        2
    };
    let mut tiles = vec![Tile::Outside; board.plots.len()];
    for rows in partition(height - 3, bands) {
        // Land between bands, between sectors and at the poles connects the
        // shores, even when a basin crosses the horizontal wrap seam.
        let rows = rows.start + north_inset..rows.end + north_inset - 1;
        let shift = rng.below(width).unwrap();
        for mut cols in partition(width, columns) {
            cols.end -= 1;
            let (w, h) = (cols.end - cols.start, rows.end - rows.start);
            let x = cols.start + w / 4 + rng.below(w - 2 * (w / 4)).unwrap();
            let y = rows.start + h / 4 + rng.below(h - 2 * (h / 4)).unwrap();
            let center = PlotId(y * width + (x + shift) % width);
            let area = w * h;
            // There are at least twelve eligible tiles per sector. Keep each
            // sea above the nine-tile freshwater limit even at Low Sea Level.
            let standard = (area * (42 + rng.below(13).unwrap()) / 100).max(11);
            let step = (area / 10).max(1) as i32;
            let targets = GrowthTargets {
                standard,
                selected: standard
                    .saturating_add_signed(-step * land_adjustment)
                    .max(10),
            };
            grow_region(board, &mut tiles, rng, &[center], targets, |p| {
                rows.contains(&(p.0 / width))
                    && cols.contains(&((p.0 % width + width - shift) % width))
            });
        }
    }
    let land = tiles.into_iter().map(|tile| tile != Tile::Inside).collect();
    smooth_shores(board, land, false)
}

fn small_continents(board: &Board, rng: &mut Rng, adjustment: i32) -> Vec<bool> {
    let (width, height) = (board.width, board.height);
    let mut tiles = vec![Tile::Outside; board.plots.len()];
    let bands = if height >= 20 && width >= 22 { 2 } else { 1 };
    let regions_per_band = if bands == 2 {
        (width / 16).clamp(2, 3)
    } else {
        (width / 11).clamp(2, 5)
    };
    let seaway = (height / 12).clamp(1, 3);
    for mut rows in partition(height - 1, bands) {
        rows.start += 1;
        rows.end -= seaway - 1;
        let shift = rng.below(width).unwrap();
        let plot_at = |x, y| PlotId(y * width + (x + shift) % width);
        let contains = |p: PlotId, cols: &Range<u32>| {
            cols.contains(&((p.0 % width + width - shift) % width)) && rows.contains(&(p.0 / width))
        };
        for mut cols in partition(width, regions_per_band) {
            // Leave an ocean channel between sectors. A separate water column
            // divides each mainland and its offshore island when there is room.
            cols.end -= ((cols.end - cols.start) / 7).clamp(1, 4);
            let span = cols.end - cols.start;
            let island = if span >= 9 {
                let island_width = (span / 4).min(6);
                if rng.below(2).unwrap() == 0 {
                    let island = cols.start..cols.start + island_width;
                    cols.start = island.end + 1;
                    Some(island)
                } else {
                    let island = cols.end - island_width..cols.end;
                    cols.end = island.start - 1;
                    Some(island)
                }
            } else {
                None
            };
            let h = rows.end - rows.start;
            let w = cols.end - cols.start;
            let x = cols.start + 1 + rng.below(w - 2).unwrap();
            let y = rows.start + 1 + rng.below(h - 2).unwrap();
            let targets = GrowthTargets::new(w * h, 74 + rng.below(13).unwrap(), adjustment);
            grow_region(
                board,
                &mut tiles,
                rng,
                &interior_core(board, plot_at(x, y)),
                targets,
                |p| contains(p, &cols),
            );
            if let Some(cols) = island {
                let w = cols.end - cols.start;
                let x = cols.start + rng.below(w).unwrap();
                let y = rows.start + rng.below(h).unwrap();
                let targets = GrowthTargets::new(w * h, 25 + rng.below(21).unwrap(), adjustment);
                grow_region(board, &mut tiles, rng, &[plot_at(x, y)], targets, |p| {
                    contains(p, &cols)
                });
            }
        }
    }
    let land = tiles.into_iter().map(|tile| tile == Tile::Inside).collect();
    smooth_shores(board, land, true)
}

fn continents_and_islands(board: &Board, rng: &mut Rng, adjustment: i32) -> Vec<bool> {
    let (width, height) = (board.width, board.height);
    let mut tiles = vec![Tile::Outside; board.plots.len()];
    let shift = rng.below(width).unwrap();
    let north_first = rng.below(2).unwrap() as usize;
    let mainland_count = (width / 18).clamp(2, 4);
    let mainland_height = height - (height / 3).max(3);
    let plot_at = |x, y| PlotId(y * width + (x + shift) % width);
    let contains = |p: PlotId, cols: &Range<u32>, rows: &Range<u32>| {
        cols.contains(&((p.0 % width + width - shift) % width)) && rows.contains(&(p.0 / width))
    };
    for (index, mut cols) in partition(width, mainland_count).enumerate() {
        // Reserve a channel after each sector, including across the wrap seam.
        cols.end -= ((cols.end - cols.start) / 6).clamp(1, 4);
        let mainland_width = cols.end - cols.start;
        let inset = rng.below((height / 10).max(1)).unwrap();
        // Stagger the mainlands north and south. Each faces a shelf across a water row.
        let (mainland, shelf) = if index % 2 == north_first {
            (
                inset..inset + mainland_height,
                inset + mainland_height + 1..height,
            )
        } else {
            (
                height - inset - mainland_height..height - inset,
                0..height - inset - mainland_height - 1,
            )
        };
        let x = cols.start + 1 + rng.below(mainland_width - 2).unwrap();
        let y = mainland.start + 1 + rng.below(mainland_height - 2).unwrap();
        let targets = GrowthTargets::new(
            mainland_width * mainland_height,
            72 + rng.below(12).unwrap(),
            adjustment,
        );
        grow_region(
            board,
            &mut tiles,
            rng,
            &interior_core(board, plot_at(x, y)),
            targets,
            |p| contains(p, &cols, &mainland),
        );

        let shelf_height = shelf.end - shelf.start;
        for rows in partition(shelf_height, (shelf_height / 9).max(1)) {
            let rows = shelf.start + rows.start..shelf.start + rows.end - 1;
            for island_cols in partition(mainland_width, (mainland_width / 5).max(1)) {
                let island_cols = cols.start + island_cols.start..cols.start + island_cols.end - 1;
                let w = island_cols.end - island_cols.start;
                let h = rows.end - rows.start;
                let x = island_cols.start + rng.below(w).unwrap();
                let y = rows.start + rng.below(h).unwrap();
                let targets = GrowthTargets::new(w * h, 27 + rng.below(30).unwrap(), adjustment);
                grow_region(board, &mut tiles, rng, &[plot_at(x, y)], targets, |p| {
                    contains(p, &island_cols, &rows)
                });
            }
        }
    }
    tiles.into_iter().map(|tile| tile == Tile::Inside).collect()
}

fn terra(board: &Board, rng: &mut Rng, adjustment: i32) -> Vec<bool> {
    let (width, height) = (board.width, board.height);
    let mut tiles = vec![Tile::Outside; board.plots.len()];
    let shift = rng.below(width).unwrap();
    // Two seaways keep the landmasses separate even with horizontal wrap.
    let channel_width = (width / 12).clamp(1, 4);
    let land_width = width - 2 * channel_width;
    let mainland_width = (2 * land_width).div_ceil(3);
    let rows = 1..height - 1;
    for (cols, is_mainland) in [
        (0..mainland_width, true),
        (mainland_width + channel_width..width - channel_width, false),
    ] {
        let span = cols.end - cols.start;
        let y = height / 4 + rng.below(height / 2).unwrap();
        let (x, density) = if is_mainland {
            (cols.start + 1 + rng.below(span - 2).unwrap(), 80)
        } else {
            (cols.start + rng.below(span).unwrap(), 74)
        };
        let center = PlotId(y * width + (x + shift) % width);
        let core = if is_mainland {
            interior_core(board, center)
        } else {
            vec![center]
        };
        let targets = GrowthTargets::new(
            span * (rows.end - rows.start),
            density + rng.below(9).unwrap(),
            adjustment,
        );
        grow_region(board, &mut tiles, rng, &core, targets, |p| {
            cols.contains(&((p.0 % width + width - shift) % width)) && rows.contains(&(p.0 / width))
        });
    }
    tiles.into_iter().map(|tile| tile == Tile::Inside).collect()
}

fn island_plates(board: &Board, rng: &mut Rng, adjustment: i32) -> Vec<bool> {
    let (width, height) = (board.width, board.height);
    let mut tiles = vec![Tile::Outside; board.plots.len()];
    // Setup requires width and height of at least eight. After reserving
    // channels each region is at least 3 by 7, enough for the core ring.
    let chain_count = (height / 9).max(1);
    let islands_per_chain = (width / 9).max(2);
    for mut rows in partition(height, chain_count) {
        let shift = rng.below(width).unwrap();
        // One water row between chains, one water column between islands.
        rows.end -= 1;
        for mut cols in partition(width, islands_per_chain) {
            cols.end -= 1;
            let (w, h) = (cols.end - cols.start, rows.end - rows.start);
            let x = cols.start + 1 + rng.below(w - 2).unwrap();
            let y = rows.start + 1 + rng.below(h - 2).unwrap();
            let center = PlotId(y * width + (x + shift) % width);
            let targets = GrowthTargets::new(w * h, 45 + rng.below(44).unwrap(), adjustment);
            grow_region(
                board,
                &mut tiles,
                rng,
                &interior_core(board, center),
                targets,
                |p| {
                    rows.contains(&(p.0 / width))
                        && cols.contains(&((p.0 % width + width - shift) % width))
                },
            );
        }
    }
    tiles.into_iter().map(|tile| tile == Tile::Inside).collect()
}

#[cfg(test)]
mod stock_resources_tests {
    use super::*;
    use crate::{
        civilization::CivilizationSelection,
        ids::PlayerId,
        model::{Plot, ResourceKind},
        setup::{Rainfall, StartPosition, new_game, new_game_with_roster, stock_tribal_villages},
    };

    fn wet_duel_config() -> GameConfig {
        GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591945,
            map_seed: Some(917431),
            rainfall: Rainfall::Wet,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        }
    }

    fn standard_continents_config() -> GameConfig {
        GameConfig {
            map_size: MapSize::Standard,
            map_profile: MapProfile::Continents,
            width: 84,
            height: 54,
            seed: 591941,
            map_seed: Some(917431),
            major_players: 8,
            city_states: 12,
            ..GameConfig::default()
        }
    }

    fn deposits(board: &Board) -> impl Iterator<Item = (PlotId, &ResourceKind)> {
        board
            .ids()
            .filter_map(|id| Some((id, board.get(id)?.resource.as_ref()?)))
    }

    fn deposit_hash(board: &Board) -> u64 {
        deposits(board)
            .flat_map(|(plot, kind)| {
                plot.0
                    .to_le_bytes()
                    .into_iter()
                    .chain(b"RESOURCE_".iter().copied())
                    .chain(kind.as_str().bytes().map(|byte| byte.to_ascii_uppercase()))
                    .chain([0])
            })
            .fold(0xcbf29ce484222325, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            })
    }

    #[test]
    fn wet_duel_stock_resource_board_matches_start_position_handoff() {
        let config = wet_duel_config();
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let mut map_rand = Rng::stock_gameplay(config.map_seed.unwrap());
        generate_stock_geography(&mut board, &config, None, &mut map_rand).unwrap();

        // Count draws by advancing the stock recurrence from the common map seed.
        let mut expected_rng = Rng::stock_gameplay(config.map_seed.unwrap());
        for _ in 0..343499 {
            expected_rng.next_u64();
        }
        assert_eq!(map_rand, expected_rng);
        assert_eq!(map_rand.state, 0xa41ea0da);

        for (start_position, draws, state, count, hash) in [
            (
                StartPosition::Balanced,
                345786,
                0xd05d8115,
                156,
                0x9d66e9b60ebe7daf,
            ),
            (
                StartPosition::Standard,
                345814,
                0x3b2f5739,
                155,
                0x22e6837f7f850a2c,
            ),
        ] {
            let config = GameConfig {
                start_position,
                ..config.clone()
            };
            let mut board = Board::new(config.width, config.height, true, Plot::default());
            let mut map_rand = Rng::stock_gameplay(config.map_seed.unwrap());
            let (_, stock_resources) =
                generate_stock_map_with_resources(&mut board, &config, None, &mut map_rand)
                    .unwrap();
            assert!(stock_resources);
            let mut expected_rng = expected_rng.clone();
            for _ in 343499..draws {
                expected_rng.next_u64();
            }
            assert_eq!(map_rand, expected_rng, "{start_position:?}");
            assert_eq!(map_rand.state, state, "{start_position:?}");
            assert_eq!(deposits(&board).count(), count, "{start_position:?}");
            assert_eq!(deposit_hash(&board), hash, "{start_position:?}");
        }
    }

    #[test]
    fn normal_duel_stock_resource_board_matches_start_position_handoff() {
        for (start_position, draws, hash) in [
            (StartPosition::Standard, 345_911, 0x45a77f8d27f0dd2c),
            (StartPosition::Balanced, 345_927, 0x21741c4c16f5cf24),
        ] {
            let config = GameConfig {
                seed: 591_941,
                rainfall: Rainfall::Standard,
                start_position,
                ..wet_duel_config()
            };
            let mut board = Board::new(config.width, config.height, true, Plot::default());
            let mut map_rand = Rng::stock_gameplay(config.map_seed.unwrap());
            let (_, stock_resources) =
                generate_stock_map_with_resources(&mut board, &config, None, &mut map_rand)
                    .unwrap();
            assert!(stock_resources);
            let mut expected_rng = Rng::stock_gameplay(config.map_seed.unwrap());
            for _ in 0..draws {
                expected_rng.next_u64();
            }
            assert_eq!(
                map_rand, expected_rng,
                "{start_position:?} after {draws} draws"
            );
            assert_eq!(deposits(&board).count(), 158, "{start_position:?}");
            assert_eq!(deposit_hash(&board), hash, "{start_position:?}");
        }
    }

    #[test]
    fn wet_duel_stock_opening_reaches_the_live_village_handoff() {
        let rules = crate::content::stock_ruleset();
        let roster = [
            CivilizationSelection {
                civilization: CivilizationKind::America,
                leader: LeaderKind::TeddyRoosevelt,
            },
            CivilizationSelection {
                civilization: CivilizationKind::Japan,
                leader: LeaderKind::HojoTokimune,
            },
        ];
        let config = wet_duel_config();
        let without_villages = new_game_with_roster(&rules, config.clone(), &roster).unwrap();
        assert!(without_villages.systems.npc.villages.is_empty());
        assert_eq!(without_villages.rng.map, Rng::stock_gameplay(0x59cb51fb));

        let config = GameConfig {
            tribal_villages: true,
            ..config
        };
        let expected_villages = [622, 491, 1021, 982, 943, 904, 206, 826, 921].map(PlotId);
        let game = new_game_with_roster(&rules, config.clone(), &roster).unwrap();
        let starts = [PlotId(677), PlotId(741)];
        for game in [&without_villages, &game] {
            assert_eq!(
                game.systems.culture.people_effects.starting_plots,
                BTreeMap::from([(PlayerId(0), starts[0]), (PlayerId(1), starts[1])])
            );
            let unit_positions: BTreeMap<_, _> = game
                .units
                .iter()
                .map(|(_, unit)| {
                    assert_eq!(unit.movement, crate::MovementPoints::from_whole(2));
                    ((unit.owner, unit.kind), unit.plot)
                })
                .collect();
            assert_eq!(
                unit_positions,
                BTreeMap::from([
                    ((PlayerId(0), UnitKind::Settler), starts[0]),
                    ((PlayerId(0), UnitKind::Warrior), PlotId(676)),
                    ((PlayerId(1), UnitKind::Settler), starts[1]),
                    ((PlayerId(1), UnitKind::Warrior), PlotId(740)),
                ])
            );
            assert_eq!(deposits(&game.board).count(), 155);
            assert_eq!(deposit_hash(&game.board), 0x0fb62b18ed18c347);
            assert!(game.board.get(PlotId(677)).unwrap().resource.is_none());
            assert_eq!(
                game.board.get(PlotId(721)).unwrap().resource,
                Some(ResourceKind::Stone)
            );
        }
        assert_eq!(game.systems.npc.villages, BTreeSet::from(expected_villages));
        let mut order_rng = without_villages.rng.map.clone();
        let volcanoes: Vec<_> = game
            .systems
            .environment
            .hazards
            .iter()
            .filter_map(|(&plot, hazard)| hazard.volcano.then_some(plot))
            .collect();
        assert_eq!(
            stock_tribal_villages::place(
                &without_villages.board,
                &without_villages.systems.geography.wonders,
                &volcanoes,
                &starts,
                &mut order_rng,
            ),
            expected_villages
        );
        let mut expected_rng = Rng::stock_gameplay(config.map_seed.unwrap());
        for _ in 0..345_836 {
            expected_rng.next_u64();
        }
        assert_eq!(expected_rng.state, 0xbc10afeb);
        assert_eq!(game.rng.map, expected_rng);
        assert_eq!(game.rng.map, order_rng);
        assert_eq!(game.rng.gameplay, without_villages.rng.gameplay);
        assert_eq!(game.rng.policy, without_villages.rng.policy);
    }

    #[test]
    fn wet_duel_stock_opening_and_first_city_match_the_native_decision() {
        use crate::{
            Command, Simulator,
            geography::WaterRole,
            model::{City, Phase, Treasury},
            query,
        };
        use std::sync::Arc;

        let rules = Arc::new(crate::content::stock_ruleset());
        let roster = [
            CivilizationSelection {
                civilization: CivilizationKind::America,
                leader: LeaderKind::TeddyRoosevelt,
            },
            CivilizationSelection {
                civilization: CivilizationKind::Japan,
                leader: LeaderKind::HojoTokimune,
            },
        ];
        let game = new_game_with_roster(
            &rules,
            GameConfig {
                barbarians: true,
                tribal_villages: true,
                ..wet_duel_config()
            },
            &roster,
        )
        .unwrap();
        let (america, japan) = (PlayerId(0), PlayerId(1));
        assert_eq!(game.active_player, america);
        assert_eq!(game.phase, Phase::Decisions);
        for actor in [america, japan] {
            let research = &game.players.get(actor).unwrap().civic_research;
            assert_eq!(
                research.selected,
                Some(crate::research::ResearchKey::Civic(
                    crate::research::membership::CivicId::CodeOfLaws
                ))
            );
            assert_eq!(
                research.invested_work(&crate::research::ResearchKey::Civic(
                    crate::research::membership::CivicId::CodeOfLaws
                )),
                crate::research::ResearchWork::default()
            );
        }
        let geography = &game.systems.geography;
        assert_eq!(
            geography
                .river_names
                .iter()
                .map(|(id, name)| (
                    id.0,
                    name.discoverer,
                    name.stock_name_ordinal().unwrap().ordinal()
                ))
                .collect::<Vec<_>>(),
            [(1, america, 118), (2, america, 43), (5, america, 35)]
        );
        assert_eq!(
            geography
                .terrain_territories
                .deserts
                .iter()
                .filter_map(|(id, territory)| territory.name.map(|name| (
                    id.0,
                    name.discoverer,
                    name.name_ordinal.ordinal()
                )))
                .collect::<Vec<_>>(),
            [(PlotId(717), america, 14)]
        );
        let waters = &geography.water_territories;
        let named_water: Vec<_> = waters
            .territories
            .iter()
            .filter_map(|(&id, territory)| territory.name.map(|name| (id, territory, name)))
            .collect();
        let [(ocean, territory, name)] = named_water.as_slice() else {
            panic!("expected one named Ocean, got {named_water:?}");
        };
        assert_eq!(ocean.0, PlotId(0));
        assert_eq!(
            (territory.role, territory.measured_size),
            (WaterRole::Ocean, 660)
        );
        assert_eq!((name.discoverer, name.name_ordinal.ordinal()), (japan, 4));
        let opening_sight = [
            (
                america,
                &[
                    544, 545, 546, 547, 587, 588, 589, 590, 591, 631, 632, 633, 634, 635, 636, 674,
                    675, 676, 677, 678, 679, 680, 719, 720, 721, 722, 723, 724, 763, 764, 765, 766,
                    767, 808, 809, 810, 811,
                ][..],
            ),
            (
                japan,
                &[
                    609, 610, 653, 654, 655, 694, 695, 696, 697, 698, 699, 738, 739, 740, 741, 742,
                    743, 744, 782, 783, 784, 785, 786, 787, 827, 828, 829, 871, 872,
                ][..],
            ),
        ];
        for (id, expected) in opening_sight {
            let player = game.players.get(id).unwrap();
            let expected = expected
                .iter()
                .copied()
                .map(PlotId)
                .collect::<crate::model::SightMembership>();
            assert_eq!(&*player.visible, &expected, "current sight for {id:?}");
            assert_eq!(&player.discovered, &expected, "explored plots for {id:?}");
            assert_eq!(
                player
                    .visible
                    .iter()
                    .filter(|plot| waters.plots.get(plot) == Some(ocean))
                    .count(),
                if id == japan { 16 } else { 0 }
            );
            assert!(player.met.is_empty());
        }
        assert_eq!(game.rng.map, Rng::stock_gameplay(0xbc10afeb));
        assert_eq!(game.rng.gameplay, Rng::stock_gameplay(0xa12c7558));

        let settler = game
            .units
            .iter()
            .find_map(|(id, unit)| {
                (unit.owner == america && unit.kind == UnitKind::Settler).then_some(id)
            })
            .unwrap();
        let mut sim = Simulator::new(rules.clone(), game).unwrap();
        let opening_rng = sim.game.rng.clone();
        let snapshot = sim.snapshot_json().unwrap();
        let saved = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
        assert_eq!(
            saved.game.systems.geography.water_territories,
            sim.game.systems.geography.water_territories
        );
        assert_eq!(
            saved.game.systems.geography.terrain_territories,
            sim.game.systems.geography.terrain_territories
        );
        assert_eq!(saved.game.rng, opening_rng);

        sim.execute(
            america,
            Command::FoundCity {
                settler,
                name: "Washington".into(),
            },
        )
        .unwrap();
        let player = sim.game.players.get(america).unwrap();
        assert_eq!(player.gold, Treasury::from_stock_q8(10 * 256));
        let city_id = player.capital.unwrap();
        let city = sim.game.cities.get(city_id).unwrap();
        assert_eq!((city.name.as_str(), city.plot), ("Washington", PlotId(677)));
        assert_eq!(
            (city.population, city.hp, city.loyalty_units()),
            (1, 200, City::MAX_LOYALTY_UNITS)
        );
        assert_eq!(
            city.territory,
            [633, 634, 676, 677, 678, 721, 722].map(PlotId).into()
        );
        assert_eq!(city.worked_plots, [678].map(PlotId).into());
        assert_eq!(query::housing(&rules, &sim.game, city_id), 6);
        assert_eq!(crate::city_economy::amenity_demand(city.population), 1);
        assert_eq!(query::amenities(&rules, &sim.game, city_id), 1);
        let facts = query::city_yield_facts(&rules, &sim.game, city_id).unwrap();
        assert_eq!((facts.yields.food, facts.yields.production), (300, 600));
        assert_eq!(
            (
                facts.stock_gold_q8,
                facts.stock_science_q8,
                facts.stock_culture_q8,
                facts.stock_faith_q8
            ),
            (5 * 256, 640, 332, 0)
        );
        assert_eq!(sim.game.rng, opening_rng);
    }

    #[test]
    fn standard_continents_stock_resource_board_matches_start_position_handoff() {
        use crate::rules::ResourceClass;

        let config = standard_continents_config();
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let mut map_rand = Rng::stock_gameplay(config.map_seed.unwrap());
        let (_, stock_resources) =
            generate_stock_map_with_resources(&mut board, &config, None, &mut map_rand).unwrap();
        assert!(stock_resources);

        let mut expected_rng = Rng::stock_gameplay(config.map_seed.unwrap());
        for _ in 0..371224 {
            expected_rng.next_u64();
        }
        assert_eq!(map_rand, expected_rng);
        assert_eq!(map_rand.state, 0x0a8c179f);
        assert_eq!(deposit_hash(&board), 0x136bdfcad1439212);

        let rules = crate::content::stock_ruleset();
        let mut counts = [0; 3];
        for (_, kind) in deposits(&board) {
            let index = match rules.resources[*kind].class {
                ResourceClass::Bonus => 0,
                ResourceClass::Luxury => 1,
                ResourceClass::Strategic => 2,
            };
            counts[index] += 1;
        }
        assert_eq!(counts, [300, 98, 92]);
    }

    #[test]
    fn unsupported_stock_wonder_pools_keep_approximate_deposits() {
        let rules = crate::content::stock_ruleset();
        let pool = BTreeSet::from([NaturalWonder::FountainOfYouth]);
        for mut config in [wet_duel_config(), standard_continents_config()] {
            config.natural_wonder_pool = Some(vec!["fountain_of_youth".into()]);
            let profile = config.map_profile;
            let mut board = Board::new(config.width, config.height, true, Plot::default());
            let mut map_rand = Rng::stock_gameplay(config.map_seed.unwrap());
            let (_, stock_resources) =
                generate_stock_map_with_resources(&mut board, &config, Some(&pool), &mut map_rand)
                    .unwrap();
            assert!(!stock_resources, "{profile:?}");
            assert_eq!(deposits(&board).count(), 0, "{profile:?}");
            let game = new_game(&rules, config).unwrap();
            assert!(deposits(&game.board).next().is_some(), "{profile:?}");
        }
    }
}
