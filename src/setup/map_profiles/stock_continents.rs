use super::{SeaLevel, largest_landmass, stock_pangaea::continent_height_field};
use crate::{
    hex::Board,
    rng::Rng,
    setup::{GameConfig, Temperature, WorldAge},
};

// The stock plate lookup falls back to four for each stock Continents map size.
const RIDGE_PLATES: usize = 4;

pub(super) struct LandStage {
    pub(super) land: Vec<bool>,
    pub(super) temperature: Temperature,
    pub(super) world_age: u8,
}

pub(super) fn generate_land(board: &Board, rng: &mut Rng, config: &GameConfig) -> LandStage {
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
    use crate::model::{MapSize, Plot};

    fn fingerprint(land: &[bool]) -> (usize, u32) {
        let count = land.iter().filter(|&&is_land| is_land).count();
        let hash = land.iter().fold(0x811c9dc5_u32, |hash, &is_land| {
            (hash ^ u32::from(is_land)).wrapping_mul(0x01000193)
        });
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
}
