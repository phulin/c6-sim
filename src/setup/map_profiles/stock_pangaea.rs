use super::{SeaLevel, largest_landmass};
use crate::{
    hex::{Board, Hex},
    model::MapSize,
    rng::Rng,
    setup::{GameConfig, Temperature, WorldAge},
};

// The stock plate lookup uses an integer Map Size against named keys and falls back to four.
const RIDGE_PLATES: usize = 4;

pub(super) fn generate(board: &Board, config: &GameConfig) -> Option<Vec<bool>> {
    let dimensions = match config.map_size {
        MapSize::Duel => (44, 26),
        MapSize::Tiny => (60, 38),
        MapSize::Small => (74, 46),
        MapSize::Standard => (84, 54),
        MapSize::Large => (96, 60),
        MapSize::Huge => (106, 66),
    };
    if (board.width, board.height) != dimensions {
        return None;
    }
    let (width, height) = (board.width as usize, board.height as usize);

    // MapRand drives the initial land mask. Terrain and placement use the
    // simulator's map stream once the continent has been selected.
    let mut rng = Rng::stock_gameplay(config.map_seed.unwrap_or(config.seed));
    if config.temperature == Temperature::Random {
        rng.native_below(3);
    }
    if config.world_age == WorldAge::Random {
        rng.native_below(4);
    }
    let water_percent = match config.sea_level {
        SeaLevel::Low => 53,
        SeaLevel::Standard => 58,
        SeaLevel::High => 63,
        SeaLevel::Random => 54 + rng.native_below(10) as u8,
    };

    loop {
        let land = land_candidate::<RIDGE_PLATES>(&mut rng, width, height, water_percent);
        let largest = largest_landmass(board, &land);
        let land_count = land.iter().filter(|&&is_land| is_land).count();
        let largest_count = largest.iter().filter(|&&is_land| is_land).count();
        if largest_count * 100 >= land_count * 84 {
            return Some(land);
        }
    }
}

fn land_candidate<const N: usize>(
    rng: &mut Rng,
    width: usize,
    height: usize,
    water_percent: u8,
) -> Vec<bool> {
    let mut field = generate_continent(rng, 6, 5);
    let seeds = ridge_seeds::<N>(rng, field.x_extent as u16, field.y_extent as u16);
    field.apply_ridges(seeds);
    field.land_mask(width, height, water_percent)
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
    (grain != 0).then(|| HeightField::generate(rng, x_exponent, y_exponent, grain, false))
}

fn generate_continent(rng: &mut Rng, x_exponent: u32, y_exponent: u32) -> HeightField {
    let (continent_grain, rift_grain) = roll_grains(rng);
    let rift = generate_rift(rng, x_exponent, y_exponent, rift_grain);
    let mut continent = HeightField::generate(rng, x_exponent, y_exponent, continent_grain, true);
    if let Some(rift) = rift {
        continent.apply_tectonic_rift(&rift);
    }
    continent
}

fn axial(x: i32, y: i32) -> Hex {
    Hex { q: x - y / 2, r: y }
}

fn ridge_seeds<const N: usize>(rng: &mut Rng, width: u16, height: u16) -> [Hex; N] {
    let mut seeds = [Hex { q: 0, r: 0 }; N];
    for index in 0..seeds.len() {
        let y = rng.native_below(height) as i32;
        let x = rng.native_below(width) as i32;
        let mut seed = axial(x, y);

        // The ridge flags leave these attributes unused but still consume their draws.
        if rng.native_below(7) >= 3 {
            rng.native_below(7);
        }
        rng.native_below(6);
        if rng.native_below(8) >= 4 {
            rng.native_below(8);
        }

        while seeds[..index]
            .iter()
            .any(|&prior| seed.distance(prior) <= 6)
        {
            // Retried coordinates are already axial.
            seed = Hex {
                q: rng.native_below(width) as i32,
                r: rng.native_below(height) as i32,
            };
        }
        seeds[index] = seed;
    }
    seeds
}

struct HeightField {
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

    fn generate(rng: &mut Rng, x_exponent: u32, y_exponent: u32, grain: u32, polar: bool) -> Self {
        let mut field = Self::new(x_exponent, y_exponent);
        let mut step = 1 << x_exponent.min(y_exponent).saturating_sub(grain);
        // The zero-filled edges already satisfy Polar on the first pass.
        field.seed_coarse(rng, step);
        let mut bound = 256;
        while step > 1 {
            step /= 2;
            bound /= 2;
            if polar {
                field.clear_edges();
            }
            field.refine(rng, step, bound);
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

    fn seed_coarse(&mut self, rng: &mut Rng, step: usize) {
        for x in (0..=self.x_extent).step_by(step) {
            for y in (0..=self.y_extent).step_by(step) {
                self.set_height(x, y, rng.native_below(256) as u8);
            }
        }
    }

    fn refine(&mut self, rng: &mut Rng, step: usize, bound: u16) {
        let prior_step = 2 * step;
        for x in (0..=self.x_extent).step_by(step) {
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

    fn sample(&self, x: usize, y: usize, width: usize, height: usize) -> u8 {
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

    fn height_from_percent(&self, percent: u8) -> u8 {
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

    fn apply_ridges<const N: usize>(&mut self, seeds: [Hex; N]) {
        for x in 0..self.x_extent {
            for y in 0..self.y_extent {
                let tile = axial(x as i32, y as i32);
                let mut distances = seeds.map(|seed| tile.distance(seed));
                distances.sort_unstable();
                let ridge = 255 * distances[0] / distances[1];
                let height = (ridge + 2 * self.height(x, y) as u32) / 3;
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
    fn duel_rift_passes_match_stock_map_rand() {
        let mut rng = duel_map_rand_after_options();
        let mut field = HeightField::new(6, 5);

        field.seed_coarse(&mut rng, 8);
        assert_eq!(rng.state, 0x020f32c6);
        assert_eq!(
            [0, 8, 16, 24, 32].map(|y| field.height(0, y)),
            [85, 233, 208, 39, 134]
        );
        assert_eq!(field.height(8, 0), 186);

        field.refine(&mut rng, 4, 128);
        assert_eq!(rng.state, 0xf8817eca);
        assert_eq!(field.height(0, 4), 101);
        assert_eq!(field.height(0, 12), 255);
        assert_eq!(field.height(4, 0), 136);
        assert_eq!(field.height(4, 4), 218);
        assert_eq!(field.height(64, 28), 127);

        field.refine(&mut rng, 2, 64);
        assert_eq!(rng.state, 0x6f432b52);
        assert_eq!(field.height(0, 2), 100);

        field.refine(&mut rng, 1, 32);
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
        let direct = HeightField::generate(&mut rng, 6, 5, continent_grain, true);

        let mut combined_rng = Rng::stock_gameplay(3);
        let field = generate_continent(&mut combined_rng, 6, 5);
        assert_eq!(combined_rng.state, rng.state);
        assert_eq!(field.heights, direct.heights);
    }

    #[test]
    fn duel_continent_passes_match_stock_map_rand_and_heights() {
        let mut rng = Rng::stock_gameplay(0xb5071662);
        let mut field = HeightField::new(6, 5);
        field.seed_coarse(&mut rng, 16);
        assert_eq!(rng.state, 0x36edff9d);
        for (step, bound, state) in [
            (8, 128, 0x0fafd427),
            (4, 64, 0x302ba7db),
            (2, 32, 0x4b01c9c3),
            (1, 16, 0x287f3793),
        ] {
            field.clear_edges();
            field.refine(&mut rng, step, bound);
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
        let seeds = ridge_seeds::<3>(&mut rng, 64, 32);
        assert_eq!(
            seeds.map(|seed| (seed.q, seed.r)),
            [(30, 9), (46, 9), (9, 0)]
        );
        assert_eq!(rng.state, 0x7b37a100);
        field.apply_ridges(seeds);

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
        let seeds = ridge_seeds::<3>(&mut rng, 64, 32);

        // The third seed rejects (47, 11) and (32, 15) before accepting (23, 9).
        assert_eq!(
            seeds.map(|seed| (seed.q, seed.r)),
            [(36, 9), (51, 8), (23, 9)]
        );
        assert_eq!(rng.state, 0x4e6fbed6);
    }

    #[test]
    fn duel_pangaea_dispatch_uses_map_random_seed_and_preserves_setup_stream() {
        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: DUEL_WIDTH as u32,
            height: DUEL_HEIGHT as u32,
            seed: 591945,
            map_seed: Some(917431),
            ..GameConfig::default()
        };
        let board = Board::new(config.width, config.height, true, Plot::default());
        let mut setup_rng = Rng::new(512);
        let original_setup_rng = setup_rng.clone();
        let land = super::super::generate_land_mask(&board, &mut setup_rng, &config, true);

        // Closed native maps confirm this shoreline with six inland lakes carved afterward.
        assert_eq!(
            height_checksums(DUEL_WIDTH, DUEL_HEIGHT, |x, y| {
                u8::from(land[y * DUEL_WIDTH + x])
            }),
            (0x7d306085, 460)
        );
        let largest = largest_landmass(&board, &land);
        assert_eq!(largest.into_iter().filter(|&is_land| is_land).count(), 460);
        assert_eq!(setup_rng, original_setup_rng);

        let mut candidate_rng = Rng::stock_gameplay(917431);
        assert_eq!(
            land_candidate::<4>(&mut candidate_rng, DUEL_WIDTH, DUEL_HEIGHT, 58),
            land
        );
        assert_eq!(candidate_rng.state, 0x5033f3f5);

        let custom_land = super::super::generate_land_mask(&board, &mut setup_rng, &config, false);
        assert_ne!(custom_land, land);
        assert_ne!(setup_rng, original_setup_rng);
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
        let board = Board::new(config.width, config.height, true, Plot::default());
        let mut setup_rng = Rng::new(512);
        let land = super::super::generate_land_mask(&board, &mut setup_rng, &config, true);

        // Independently computed by projecting the verified lattice onto the Standard grid.
        assert_eq!(
            height_checksums(84, 54, |x, y| u8::from(land[y * 84 + x])),
            (0x212631f6, 1835)
        );

        let custom_board = Board::new(44, 26, true, Plot::default());
        assert!(generate(&custom_board, &config).is_none());
    }
}
