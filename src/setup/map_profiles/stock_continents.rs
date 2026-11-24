use super::{
    SeaLevel, StockMap, largest_landmass,
    stock_pangaea::{
        Relief, ReliefSettings, Shoreline, apply_base_terrain, base_relief, boundary_relief,
        columns, continent_height_field, continents, finish_geography, generate_shoreline,
        place_natural_wonders, rivers,
    },
};
use crate::{
    geography::{ContinentStamp, NaturalWonder, chokepoints::RegionAnalysis},
    hex::Board,
    ids::PlotId,
    model::{MapSize, Terrain},
    query::is_water,
    rng::Rng,
    setup::{GameConfig, Temperature, WorldAge},
};
use std::collections::BTreeSet;

// The stock plate lookup falls back to four for each stock Continents map size.
const RIDGE_PLATES: usize = 4;

pub(super) struct LandStage {
    pub(super) land: Vec<bool>,
    pub(super) temperature: Temperature,
    world_age: u8,
}

pub(super) struct RiverStage {
    pub(super) land: LandStage,
    pub(super) continent_stamps: Vec<ContinentStamp>,
    pub(super) volcanoes: Vec<PlotId>,
    base_hills: Vec<bool>,
    biomes: Vec<Terrain>,
    region_analysis: Option<RegionAnalysis>,
}

pub(super) fn generate(
    board: &mut Board,
    config: &GameConfig,
    wonder_pool: Option<&BTreeSet<NaturalWonder>>,
    rng: &mut Rng,
) -> StockMap {
    let (stage, shoreline) = generate_through_shoreline(board, config, rng);
    let natural_wonders = if config.map_size == MapSize::Standard {
        place_natural_wonders(board, &stage.biomes, &stage.volcanoes, wonder_pool, 5, rng)
    } else {
        None
    };
    let geography = finish_geography(
        board,
        &stage.continent_stamps,
        &stage.volcanoes,
        shoreline,
        natural_wonders,
        rng,
    );
    StockMap {
        land: board.plots.iter().map(|tile| !is_water(tile)).collect(),
        temperature: stage.land.temperature,
        continent_stamps: stage.continent_stamps,
        volcanoes: stage.volcanoes,
        geography: Some(geography),
    }
}

fn generate_through_shoreline(
    board: &mut Board,
    config: &GameConfig,
    rng: &mut Rng,
) -> (RiverStage, Shoreline) {
    let mut stage = generate_through_rivers(board, rng, config);
    let shoreline = generate_shoreline(
        board,
        &stage.base_hills,
        &stage.volcanoes,
        continents::continent_count(config.map_size),
        config.rainfall,
        stage.region_analysis.take(),
        rng,
    );
    (stage, shoreline)
}

pub(super) fn generate_through_rivers(
    board: &mut Board,
    rng: &mut Rng,
    config: &GameConfig,
) -> RiverStage {
    let (land, biomes) = generate_base_terrain(board, rng, config);
    let base_hills = board.plots.iter().map(|tile| tile.hills).collect();
    let mut region_analysis =
        (config.map_size == MapSize::Standard).then(|| RegionAnalysis::begin(board));
    let continent_stamps = continents::stamp(board, config.map_size, rng);
    let volcanoes = boundary_relief::place(board, &biomes, &continent_stamps, land.world_age, rng);
    if let Some(analysis) = &mut region_analysis {
        analysis.refresh_areas(board);
    }
    rivers::generate(board, rng);
    RiverStage {
        land,
        continent_stamps,
        volcanoes,
        base_hills,
        biomes,
        region_analysis,
    }
}

fn generate_base_terrain(
    board: &mut Board,
    rng: &mut Rng,
    config: &GameConfig,
) -> (LandStage, Vec<Terrain>) {
    let stage = generate_land(board, rng, config);
    let settings = ReliefSettings::CONTINENTS;
    let mut relief = base_relief(board, &stage.land, stage.world_age, rng, settings);
    add_lonely_mountains(board, &mut relief, rng, stage.world_age);
    let biomes = apply_base_terrain(board, &stage.land, stage.temperature, rng, relief, settings);
    (stage, biomes)
}

fn add_lonely_mountains(board: &Board, relief: &mut [Relief], rng: &mut Rng, world_age: u8) {
    let mut land = 0_usize;
    let mut mountains = 0;
    let mut candidates = Vec::new();
    for (_, _, index) in columns(board.width as usize, board.height as usize) {
        match relief[index] {
            Relief::Water => continue,
            Relief::Mountain => mountains += 1,
            Relief::Flat | Relief::Hills => candidates.push(PlotId(index as u32)),
        }
        land += 1;
    }
    let target = (land / (8 + usize::from(world_age) * 3)).saturating_sub(mountains);

    // Stock shuffling removes entries in order and exhausts the list before
    // checking eligibility, including a draw for the last entry.
    let mut shuffled = Vec::with_capacity(candidates.len());
    while !candidates.is_empty() {
        let index = rng.native_below(candidates.len() as u16) as usize;
        shuffled.push(candidates.remove(index));
    }

    let mut added = 0;
    let mut neighbors = [PlotId(0); 6];
    for id in shuffled {
        let adjacent = board.neighbors_into(id, &mut neighbors);
        if adjacent.len() == 6
            && adjacent
                .iter()
                .all(|neighbor| matches!(relief[neighbor.0 as usize], Relief::Flat | Relief::Hills))
        {
            relief[id.0 as usize] = Relief::Mountain;
            added += 1;
            if added > target {
                break;
            }
        }
    }
}

fn generate_land(board: &Board, rng: &mut Rng, config: &GameConfig) -> LandStage {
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
        SeaLevel::Low => 57,
        SeaLevel::Standard => 62,
        SeaLevel::High => 66,
        SeaLevel::Random => 58 + rng.native_below(9) as u8,
    };
    LandStage {
        land: accepted_land(board, rng, water_percent),
        temperature,
        world_age,
    }
}

fn accepted_land(board: &Board, rng: &mut Rng, water_percent: u8) -> Vec<bool> {
    let width = board.width as usize;
    let height = board.height as usize;
    loop {
        let initial = classify_land(rng, width, height, water_percent);
        let mut land = shift_land(&initial, width, height);
        carve_center_rift(&mut land, rng, width, height);

        // The acceptance check measures the original terrain. Every attempt
        // also consumes all draws used to shift and carve its returned mask.
        let land_count = initial.iter().filter(|&&is_land| is_land).count();
        let largest_count = largest_landmass(board, &initial)
            .iter()
            .filter(|&&is_land| is_land)
            .count();
        if 100 * largest_count <= 64 * land_count {
            return land;
        }
    }
}

fn classify_land(rng: &mut Rng, width: usize, height: usize, water_percent: u8) -> Vec<bool> {
    let continent_grain = if rng.native_below(7) < 4 { 2 } else { 1 };
    let rift_grain = rng.native_below(3);
    let field = continent_height_field(rng, continent_grain, rift_grain, RIDGE_PLATES);
    let threshold = field.height_from_percent(water_percent);
    let pole = height / 13;
    let shoulder = height / 26;
    let mut land = vec![false; width * height];
    for x in 0..width {
        for y in pole + 1..height - pole - 1 {
            if field.sample(x, y, width, height) < threshold {
                continue;
            }
            land[y * width + x] = if y <= pole + shoulder {
                rng.native_below((y - pole + 1) as u16) == 0
            } else if y >= height - pole - shoulder - 1 {
                rng.native_below((height - y - pole) as u16) == 0
            } else {
                true
            };
        }
    }
    land
}

fn shift_land(land: &[bool], width: usize, height: usize) -> Vec<bool> {
    let mut columns = vec![0; width];
    let mut rows = vec![0; height];
    for (index, is_land) in land[1..].iter().copied().chain([true]).enumerate() {
        // The stock count uses one-based indices on the flat zero-based mask.
        // The missing final entry also contributes to the count.
        if is_land {
            columns[index % width] += 1;
            rows[index / width] += 1;
        }
    }

    let shift_x = minimum_window(&columns, width / 10);
    let shift_y = minimum_window(&rows, height / 15);
    let mut shifted = Vec::with_capacity(land.len());
    for y in 0..height {
        let source_row = ((y + shift_y) % height) * width;
        for x in 0..width {
            shifted.push(land[source_row + (x + shift_x) % width]);
        }
    }
    shifted
}

fn minimum_window(counts: &[usize], radius: usize) -> usize {
    let len = counts.len();
    let mut sum: usize = (len - radius..len + radius + 1)
        .map(|index| counts[index % len])
        .sum();
    let mut minimum = sum;
    let mut shift = 0;
    for index in 1..len {
        sum += counts[(index + radius) % len];
        sum -= counts[(index + len - radius - 1) % len];
        if sum < minimum {
            shift = index;
            minimum = sum;
        }
    }
    shift
}

#[derive(Clone, Copy)]
enum RiftDirection {
    Primary,
    Secondary,
    Horizontal,
}

impl RiftDirection {
    fn segment_length(self, height: usize, rng: &mut Rng) -> usize {
        let divisor = match self {
            Self::Primary => 8,
            Self::Secondary => 11,
            Self::Horizontal => 14,
        };
        rng.native_below(((height / divisor).max(1) + 1) as u16) as usize
    }

    fn next(self, height: usize, y: usize, at_boundary: bool, rng: &mut Rng) -> Self {
        if at_boundary {
            return Self::Secondary;
        }
        match self {
            Self::Primary if rng.native_below(2) == 1 && 100 * y > 28 * height => Self::Horizontal,
            Self::Primary => Self::Secondary,
            Self::Secondary if rng.native_below(4) == 2 => Self::Horizontal,
            Self::Horizontal if rng.native_below(3) == 1 => Self::Secondary,
            Self::Secondary | Self::Horizontal => Self::Primary,
        }
    }
}

#[derive(Clone, Copy)]
struct RiftBanks {
    west: usize,
    east: usize,
}

impl RiftBanks {
    fn around(x: usize) -> Self {
        Self {
            west: x - 1,
            east: x + 1,
        }
    }
}

fn carve_center_rift(land: &mut Vec<bool>, rng: &mut Rng, width: usize, height: usize) {
    let eastward = rng.native_below(2) == 0;
    let middle = width / 2;
    let inset = height / 8;
    let (mut x, boundary) = if eastward {
        (middle - inset, middle + inset)
    } else {
        (middle + inset, middle - inset)
    };
    let mut y = 0;
    let mut banks = vec![RiftBanks::around(x); height + 1];
    let mut direction = RiftDirection::Primary;

    // Rift coordinates use a one-based index into the shifted mask. The last
    // indexed entry lies just beyond the map and is discarded after the drift.
    land.push(false);
    land[x + 1] = false;
    while y < height - 1 {
        let length = direction.segment_length(height, rng);
        let at_boundary = if eastward {
            x >= boundary
        } else {
            x <= boundary
        };
        let next = direction.next(height, y, at_boundary, rng);
        for _ in 0..length {
            match direction {
                RiftDirection::Horizontal => {
                    if eastward {
                        x += 1;
                        banks[y].east = x + 1;
                    } else {
                        x -= 1;
                        banks[y].west = x - 1;
                    }
                }
                RiftDirection::Primary | RiftDirection::Secondary => {
                    let northeast = matches!(direction, RiftDirection::Primary) == eastward;
                    x = x + y % 2 - usize::from(!northeast);
                    y += 1;
                    banks[y] = RiftBanks::around(x);
                }
            }
            land[y * width + x + 1] = false;
            if y == height - 1 {
                break;
            }
        }
        direction = next;
    }
    banks[height] = RiftBanks::around(x);
    drift_land(land, width, height, &banks, eastward);
    land.pop();
}

fn drift_land(land: &mut [bool], width: usize, height: usize, banks: &[RiftBanks], eastward: bool) {
    let (west_dy, east_dy) = if eastward { (2, -2) } else { (-2, 2) };
    for (west, dy) in [(true, west_dy), (false, east_dy)] {
        for step in 0..height - 2 {
            let y = if dy > 0 { height - 3 - step } else { step + 2 };
            let target_y = y.checked_add_signed(dy).unwrap();
            let row_banks = banks[y + 1];
            let (columns, dx) = if west {
                (3..=row_banks.west, -3)
            } else {
                (row_banks.east..=width - 4, 3)
            };
            for x in columns {
                let target_x = x.checked_add_signed(dx).unwrap();
                land[target_y * width + target_x + 1] = land[y * width + x + 1];
            }
        }
    }

    let (west_rows, east_rows) = if eastward {
        (0..2, height - 2..height)
    } else {
        (height - 2..height, 0..2)
    };
    for y in west_rows {
        let row = y * width + 1;
        land[row..=row + banks[y + 1].west].fill(false);
    }
    for y in east_rows {
        let row = y * width + 1;
        land[row + banks[y + 1].east..row + width].fill(false);
    }
    for y in 2..height - 2 {
        let west_source_y = y.checked_add_signed(-west_dy).unwrap();
        let east_source_y = y.checked_add_signed(-east_dy).unwrap();
        let west = banks[west_source_y + 1].west - 2;
        let east = banks[east_source_y + 1].east + 2;
        for x in west..=east {
            land[y * width + x + 1] = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geography::{WonderId, WonderInstance, natural_wonder_at},
        hex::{RiverFlow, RiverRegistration},
        model::{Feature, Plot},
    };
    use std::collections::BTreeMap;

    fn hash(codes: impl Iterator<Item = u8>) -> u32 {
        codes.fold(0x811c9dc5_u32, |hash, code| {
            (hash ^ u32::from(code)).wrapping_mul(0x01000193)
        })
    }

    fn fingerprint(land: &[bool]) -> (usize, u32) {
        let count = land.iter().filter(|&&is_land| is_land).count();
        let hash = hash(land.iter().copied().map(u8::from));
        (count, hash)
    }

    #[test]
    fn standard_land_stage_matches_stock_attempts_and_center_rift() {
        let config = GameConfig {
            map_size: MapSize::Standard,
            width: 84,
            height: 54,
            ..GameConfig::default()
        };
        let board = Board::new(config.width, config.height, true, Plot::default());
        let mut rng = Rng::stock_gameplay(917431);

        for (count, largest_count, hash, state) in [
            (1586, 1575, 0xe3fd9eef, 0xb14867aa),
            (1428, 1422, 0x96b8db43, 0x429886e9),
            (1639, 1629, 0x47731292, 0xc293a25c),
            (1592, 876, 0x157fa16d, 0x09ca7749),
        ] {
            let initial = classify_land(&mut rng, 84, 54, 62);
            let largest = largest_landmass(&board, &initial);
            assert_eq!(fingerprint(&initial), (count, hash));
            assert_eq!(
                largest.iter().filter(|&&is_land| is_land).count(),
                largest_count
            );

            let mut shifted = shift_land(&initial, 84, 54);
            carve_center_rift(&mut shifted, &mut rng, 84, 54);
            assert_eq!(rng.state, state);
        }

        let mut rng = Rng::stock_gameplay(917431);
        let stage = generate_land(&board, &mut rng, &config);

        assert_eq!(stage.temperature, Temperature::Standard);
        assert_eq!(stage.world_age, 3);
        assert_eq!(fingerprint(&stage.land), (1553, 0xcb891372));
        assert_eq!(rng.state, 0x09ca7749);
    }

    #[test]
    fn duel_land_stage_matches_independent_reconstruction() {
        let config = GameConfig {
            map_size: MapSize::Duel,
            width: 44,
            height: 26,
            ..GameConfig::default()
        };
        let board = Board::new(config.width, config.height, true, Plot::default());
        let mut rng = Rng::stock_gameplay(917431);

        let stage = generate_land(&board, &mut rng, &config);

        assert_eq!(fingerprint(&stage.land), (373, 0x163ea684));
        assert_eq!(rng.state, 0xb76f8e8c);
    }

    #[test]
    fn standard_base_terrain_matches_stock_biomes_relief_and_coast() {
        let config = GameConfig {
            width: 84,
            height: 54,
            ..GameConfig::default()
        };
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let mut rng = Rng::stock_gameplay(917431);

        let (stage, biomes) = generate_base_terrain(&mut board, &mut rng, &config);

        let terrain_land = board
            .plots
            .iter()
            .map(|plot| !matches!(plot.terrain, Terrain::Ocean | Terrain::Coast));
        assert!(terrain_land.eq(stage.land));
        assert_eq!(rng.state, 0x6f460a76);
        assert_eq!(
            hash(board.plots.iter().map(|plot| {
                let terrain = plot.terrain as u8;
                terrain + 8 * u8::from(plot.hills)
            })),
            0xb4a3c398,
        );
        let mut coast = 0;
        let mut ocean = 0;
        let mut counts = [[0; 3]; 5];
        let native_codes = board
            .plots
            .iter()
            .zip(biomes)
            .map(|(plot, biome)| match plot.terrain {
                Terrain::Coast => {
                    coast += 1;
                    15
                }
                Terrain::Ocean => {
                    ocean += 1;
                    16
                }
                _ => {
                    let biome = match biome {
                        Terrain::Grassland => 0,
                        Terrain::Plains => 1,
                        Terrain::Desert => 2,
                        Terrain::Tundra => 3,
                        Terrain::Snow => 4,
                        _ => unreachable!(),
                    };
                    let relief = if plot.terrain == Terrain::Mountain {
                        2
                    } else {
                        usize::from(plot.hills)
                    };
                    counts[biome][relief] += 1;
                    (3 * biome + relief) as u8
                }
            });
        assert_eq!(hash(native_codes), 0x6c0d1761);
        assert_eq!((coast, ocean), (665, 2318));
        assert_eq!(
            counts,
            [
                [503, 140, 39],
                [391, 123, 31],
                [105, 30, 4],
                [102, 42, 17],
                [19, 6, 1]
            ]
        );
    }

    fn standard_fixture() -> (GameConfig, Board, Rng) {
        let config = GameConfig {
            map_size: MapSize::Standard,
            seed: 591941,
            map_seed: Some(917431),
            width: 84,
            height: 54,
            ..GameConfig::default()
        };
        let board = Board::new(config.width, config.height, true, Plot::default());
        let rng = Rng::stock_gameplay(config.map_seed.unwrap());
        (config, board, rng)
    }

    fn hash_bytes(bytes: impl IntoIterator<Item = u8>) -> u64 {
        bytes.into_iter().fold(0xcbf29ce484222325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
    }

    fn native_terrain(plot: &Plot, biome: Terrain) -> i16 {
        let mountain = plot.terrain == Terrain::Mountain;
        let base = match if mountain { biome } else { plot.terrain } {
            Terrain::Grassland => 0,
            Terrain::Plains => 3,
            Terrain::Desert => 6,
            Terrain::Tundra => 9,
            Terrain::Snow => 12,
            Terrain::Coast => return 15,
            Terrain::Ocean => return 16,
            Terrain::Mountain => unreachable!(),
        };
        base + if mountain { 2 } else { i16::from(plot.hills) }
    }

    #[test]
    fn standard_continent_stamps_and_boundary_relief_match_stock() {
        let (config, mut board, mut rng) = standard_fixture();
        let (land, biomes) = generate_base_terrain(&mut board, &mut rng, &config);

        let stamps = continents::stamp(&board, config.map_size, &mut rng);

        assert_eq!(rng.state, 0xa3a825e5);
        let mut labels = vec![u32::MAX; board.plots.len()];
        let stamp_counts: Vec<_> = stamps
            .iter()
            .map(|stamp| {
                let mut water = 0;
                for &plot in &stamp.plots {
                    labels[plot.0 as usize] = stamp.id.0;
                    water += usize::from(is_water(board.get(plot).unwrap()));
                }
                (stamp.id.0, stamp.name, stamp.plots.len() - water, water)
            })
            .collect();
        assert_eq!(
            stamp_counts,
            [
                (33, "Pangaea Ultima", 380, 1),
                (27, "Nena", 436, 0),
                (37, "South America", 396, 0),
                (39, "Ur", 341, 0),
            ],
        );
        assert_eq!(labels.iter().filter(|&&id| id == u32::MAX).count(), 2982);
        assert_eq!(
            hash_bytes(labels.into_iter().flat_map(u32::to_le_bytes)),
            0x82a9de76af6e1293,
        );

        let before = board.plots.clone();
        let mut volcanoes =
            boundary_relief::place(&mut board, &biomes, &stamps, land.world_age, &mut rng);

        assert_eq!(rng.state, 0x7c3bd67e);
        assert_eq!(volcanoes.len(), 7);
        assert_eq!(
            board
                .plots
                .iter()
                .filter(|plot| plot.terrain == Terrain::Mountain)
                .count(),
            134,
        );
        assert_eq!(board.plots.iter().filter(|plot| plot.hills).count(), 367);
        assert_eq!(
            board
                .plots
                .iter()
                .zip(before)
                .filter(|(plot, previous)| (plot.terrain, plot.hills)
                    != (previous.terrain, previous.hills))
                .count(),
            82,
        );
        assert_eq!(
            hash_bytes(
                board
                    .plots
                    .iter()
                    .zip(biomes)
                    .flat_map(|(plot, biome)| { native_terrain(plot, biome).to_le_bytes() })
            ),
            0xc103933f16ae1943,
        );
        volcanoes.sort_unstable();
        assert_eq!(
            hash_bytes(volcanoes.into_iter().flat_map(|id| id.0.to_le_bytes())),
            0x0d57160f56e37eba,
        );
    }

    #[test]
    fn standard_rivers_match_stock() {
        let (config, mut board, mut rng) = standard_fixture();

        let stage = generate_through_rivers(&mut board, &mut rng, &config);

        assert_eq!(stage.continent_stamps.len(), 4);
        assert_eq!(stage.volcanoes.len(), 7);
        assert_eq!(fingerprint(&stage.land.land), (1553, 0xcb891372));
        assert_eq!(rng.state, 0x779d393b);
        let mut river_ids = BTreeSet::new();
        let mut flows = BTreeMap::new();
        let mut bytes = Vec::new();
        for &entry in board.river_registrations() {
            let RiverRegistration::Directed { edge, flow, river } = entry else {
                panic!("unexpected authored river registration");
            };
            river_ids.insert(river);
            flows.entry(edge).or_insert(flow);
            bytes.extend(edge.owner.0.to_le_bytes());
            bytes.push(edge.side as u8 + 1);
            bytes.extend(river.0.to_le_bytes());
            bytes.push(flow as u8);
        }
        // These bytes match the stock registration capture in write order.
        assert_eq!(hash_bytes(bytes), 0xfe35f372390d1863);
        assert_eq!(river_ids.len(), 37);
        assert_eq!(board.native_river_flags().len(), 523);
        assert_eq!(flows.len(), 523);
        let mut flow_counts = [0; 6];
        for flow in flows.into_values() {
            flow_counts[flow as usize] += 1;
        }
        use RiverFlow::*;
        for (flow, count) in [
            (North, 113),
            (South, 82),
            (Northeast, 86),
            (Southwest, 75),
            (Southeast, 73),
            (Northwest, 94),
        ] {
            assert_eq!(flow_counts[flow as usize], count, "{flow:?}");
        }
    }

    #[test]
    fn standard_cliffs_and_new_game_geography_match_stock() {
        let (mut config, mut board, mut rng) = standard_fixture();
        config.major_players = 8;
        config.city_states = 0;
        config.natural_wonder_pool = Some(Vec::new());

        let (shoreline, _) = generate_through_shoreline(&mut board, &config, &mut rng);
        let pool = BTreeSet::new();
        let wonders = place_natural_wonders(
            &mut board,
            &shoreline.biomes,
            &shoreline.volcanoes,
            Some(&pool),
            5,
            &mut rng,
        );
        assert_eq!(rng.state, 0x32704776);
        assert!(wonders.as_ref().is_some_and(BTreeMap::is_empty));
        let cliff_bytes = board
            .cliff_edges
            .iter()
            .flat_map(|&(a, b)| [a.0, b.0])
            .flat_map(u32::to_le_bytes);
        assert_eq!(
            (board.cliff_edges.len(), hash_bytes(cliff_bytes)),
            (140, 0x05b8e171e60772c0)
        );

        let (_, mut generated, mut rng) = standard_fixture();
        let stage = generate(&mut generated, &config, Some(&pool), &mut rng);
        assert_ne!(rng.state, 0x32704776);
        let stock_geography = stage.geography.unwrap();
        assert!(
            stock_geography
                .natural_wonders
                .as_ref()
                .is_some_and(BTreeMap::is_empty)
        );
        let stock_lowlands = stock_geography.coastal_lowlands.unwrap();
        assert!(!stock_lowlands.is_empty());
        assert!(
            generated
                .plots
                .iter()
                .any(|plot| plot.feature == Some(Feature::Geothermal))
        );

        let rules = crate::content::stock_ruleset();
        let game = crate::setup::new_game(&rules, config).unwrap();
        assert_eq!(
            game.board
                .plots
                .iter()
                .filter(|tile| tile.terrain == Terrain::Coast)
                .count(),
            665 + 19
        );
        assert_eq!(
            game.board.river_registrations(),
            board.river_registrations()
        );
        assert_eq!(game.board.river_registrations().len(), 523);
        assert!(game.board.rivers().eq(board.rivers()));
        assert!(
            game.board
                .plots
                .iter()
                .map(|plot| plot.feature)
                .eq(generated.plots.iter().map(|plot| plot.feature))
        );
        assert_eq!(
            game.board
                .plots
                .iter()
                .filter(|plot| plot.feature == Some(Feature::Floodplains))
                .count(),
            155
        );
        assert_eq!(game.board.cliff_edges, board.cliff_edges);

        let geography = &game.systems.geography;
        assert!(geography.wonders.is_empty());
        assert_eq!(geography.continent_names.len(), 4);
        assert_eq!(
            hash_bytes(game.board.ids().flat_map(|plot| {
                geography
                    .continents
                    .get(&plot)
                    .map_or(u32::MAX, |id| id.0)
                    .to_le_bytes()
            })),
            0x82a9de76af6e1293
        );
        for stamp in stage.continent_stamps {
            assert_eq!(geography.continent_names[&stamp.id], stamp.name);
        }

        let environment = &game.systems.environment;
        let recorded_volcanoes: Vec<_> = environment
            .volcano_sites
            .as_ref()
            .unwrap()
            .iter()
            .map(|site| site.plot)
            .collect();
        assert_eq!(recorded_volcanoes, stage.volcanoes);
        assert_eq!(environment.ice_melt_phases, stock_geography.ice_melt_phases);
        assert!(
            game.board
                .ids()
                .all(|id| { environment.hazards[&id].lowland == stock_lowlands.get(&id).copied() })
        );
        assert_eq!(
            game.units
                .iter()
                .filter(|(_, unit)| unit.kind == "settler")
                .count(),
            8
        );
    }

    fn assert_standard_wonders(wonders: &BTreeMap<WonderId, WonderInstance>) {
        use NaturalWonder::*;
        let expected = [
            (MatoTipila, &[1117][..]),
            (GalapagosIslands, &[2278, 2362][..]),
            (GreatBarrierReef, &[2323, 2408][..]),
            (Pantanal, &[874, 957, 958, 1042][..]),
            (Gobustan, &[3560, 3643, 3644][..]),
        ];
        assert_eq!(wonders.len(), expected.len());
        for (index, (kind, plots)) in expected.into_iter().enumerate() {
            let instance = &wonders[&WonderId(index as u32)];
            assert_eq!(instance.kind, kind);
            assert_eq!(instance.tiles, plots.iter().copied().map(PlotId).collect());
        }
    }

    fn assert_standard_post_wonder_geography(
        board: &Board,
        lowland: impl Fn(PlotId) -> Option<u8>,
    ) {
        let feature_plots = |feature| {
            board
                .ids()
                .filter(|&id| board.get(id).unwrap().feature == Some(feature))
                .map(|id| id.0)
                .collect::<Vec<_>>()
        };
        let mut lowland_counts = [0; 4];
        let lowland_hash = hash_bytes(board.ids().map(|id| {
            let elevation = lowland(id).unwrap_or(0);
            lowland_counts[usize::from(elevation)] += 1;
            elevation
        }));
        assert_eq!(feature_plots(Feature::Oasis), [1460, 2996]);
        assert_eq!(
            feature_plots(Feature::Geothermal),
            [1913, 2083, 2204, 2248, 2385, 2466, 2550]
        );
        assert_eq!(lowland_counts, [4449, 29, 29, 29]);
        assert_eq!(lowland_hash, 0x699cf4f4f510ebdd);
    }

    #[test]
    fn standard_natural_wonders_match_stock() {
        let (config, mut board, mut rng) = standard_fixture();

        let (stage, _) = generate_through_shoreline(&mut board, &config, &mut rng);
        let wonders = place_natural_wonders(
            &mut board,
            &stage.biomes,
            &stage.volcanoes,
            None,
            5,
            &mut rng,
        );

        assert_eq!(rng.state, 0x23d608b3);
        assert_standard_wonders(&wonders.unwrap());
    }

    #[test]
    fn standard_post_wonder_geography_matches_stock() {
        let (config, mut board, mut rng) = standard_fixture();

        let stage = generate(&mut board, &config, None, &mut rng);

        assert_eq!(rng.state, 0x6719b3b7);
        let lowlands = stage.geography.unwrap().coastal_lowlands.unwrap();
        assert_standard_post_wonder_geography(&board, |id| lowlands.get(&id).copied());
    }

    #[test]
    fn standard_new_game_publishes_stock_wonders_and_post_wonder_geography() {
        let (mut config, _, _) = standard_fixture();
        config.major_players = 8;
        config.city_states = 12;

        let rules = crate::content::stock_ruleset();
        let game = crate::setup::new_game(&rules, config).unwrap();

        let wonders = &game.systems.geography.wonders;
        assert_standard_wonders(wonders);
        let hazards = &game.systems.environment.hazards;
        assert_standard_post_wonder_geography(&game.board, |id| hazards[&id].lowland);
        for (&id, instance) in wonders {
            for &plot in &instance.tiles {
                assert_eq!(natural_wonder_at(&game, plot), Some((id, instance.kind)));
                let tile = game.board.get(plot).unwrap();
                assert!(tile.resource.is_none());
                assert!(!tile.hills);
            }
        }
    }

    #[test]
    fn standard_unsupported_wonder_pool_uses_generic_placement() {
        let (mut config, mut board, mut rng) = standard_fixture();
        config.natural_wonder_pool = Some(vec!["fountain_of_youth".into()]);

        let pool = BTreeSet::from([NaturalWonder::FountainOfYouth]);
        let stock_geography = generate(&mut board, &config, Some(&pool), &mut rng)
            .geography
            .unwrap();
        assert_eq!(rng.state, 0x32704776);
        assert!(stock_geography.natural_wonders.is_none());
        assert!(stock_geography.coastal_lowlands.is_none());

        let rules = crate::content::stock_ruleset();
        let game = crate::setup::new_game(&rules, config).unwrap();

        let wonders = &game.systems.geography.wonders;
        assert_eq!(wonders.len(), 1);
        assert_eq!(wonders[&WonderId(0)].kind, NaturalWonder::FountainOfYouth);
    }

    #[test]
    fn stock_continents_declines_authored_rules_and_custom_boards() {
        let config = GameConfig {
            width: 84,
            height: 54,
            ..GameConfig::default()
        };
        for (stock_rules, width, wrap_x) in [(false, 84, true), (true, 83, true), (true, 84, false)]
        {
            let mut board = Board::new(width, 54, wrap_x, Plot::default());
            assert!(
                super::super::generate_stock_map(&mut board, &config, stock_rules, None).is_none()
            );
            assert!(
                board
                    .plots
                    .iter()
                    .all(|plot| plot.terrain == Terrain::Grassland)
            );
        }
    }
}
