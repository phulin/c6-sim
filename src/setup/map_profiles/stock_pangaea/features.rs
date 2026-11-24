use super::GeneratedFeatures;
use std::collections::BTreeMap;

use crate::{
    geography::lake_from_water_knowledge,
    hex::Board,
    ids::PlotId,
    model::{Feature, Terrain},
    query::{is_navigable_water, is_passable_land, is_water},
    rng::Rng,
    setup::Rainfall,
};

const LAND_NEIGHBOR_THRESHOLDS: [u32; 7] = [300, 350, 450, 450, 250, 100, 100];
const REEF_NEIGHBOR_THRESHOLDS: [u32; 7] = [100, 125, 150, 175, 175, 10_000, 10_000];
const ICE_PERCENT: u32 = 15;
const PERMANENT_ICE_PERCENT: u32 = 15;
const TEMPORARY_ICE_PERCENT_BY_PHASE: [u32; 7] = [10, 10, 10, 10, 15, 15, 15];

pub(super) fn generate(board: &mut Board, rainfall: Rainfall, rng: &mut Rng) -> GeneratedFeatures {
    let rainfall = match rainfall {
        Rainfall::Random => {
            [Rainfall::Arid, Rainfall::Standard, Rainfall::Wet][rng.native_below(3) as usize]
        }
        rainfall => rainfall,
    };
    super::floodplains::generate(board);
    let ice_melt_phases = place_ice(board, || rng.native_below(100));
    let eligible_land = place_reef_and_vegetation(board, rainfall, rng);
    GeneratedFeatures {
        ice_melt_phases,
        rainfall,
        eligible_land,
    }
}

fn is_lake(board: &Board, plot: PlotId) -> bool {
    lake_from_water_knowledge(board.geometry(), plot, |id| {
        Some(is_water(board.get(id).unwrap()))
    }) == Some(true)
}

fn ice_eligible(board: &Board, plot: PlotId) -> bool {
    let tile = board.get(plot).unwrap();
    tile.feature.is_none() && is_water(tile) && !is_lake(board, plot)
}

fn adjacent_land(board: &Board, plot: PlotId) -> bool {
    let mut neighbors = [PlotId(0); 6];
    board
        .neighbors_into(plot, &mut neighbors)
        .iter()
        .any(|&neighbor| !is_water(board.get(neighbor).unwrap()))
}

fn place_ice(board: &mut Board, mut roll: impl FnMut() -> u32) -> BTreeMap<PlotId, u8> {
    let grid_size = board.plots.len() as u32;
    let polar_candidates: Vec<_> = (0..board.width)
        .chain((grid_size - board.width)..grid_size)
        .map(PlotId)
        .filter(|&plot| ice_eligible(board, plot) && !adjacent_land(board, plot))
        .collect();
    let permanent_chance = ice_chance(grid_size, PERMANENT_ICE_PERCENT, polar_candidates.len());
    for plot in polar_candidates {
        if f64::from(roll()) <= permanent_chance {
            board.get_mut(plot).unwrap().feature = Some(Feature::Ice);
        }
    }

    let mut melt_phases = BTreeMap::new();
    for (index, percent) in TEMPORARY_ICE_PERCENT_BY_PHASE.into_iter().enumerate().rev() {
        let phase = index as u8 + 1;
        let candidates: Vec<_> = board
            .ids()
            .filter(|&plot| ice_eligible(board, plot))
            .filter_map(|plot| {
                let adjacent_ice = adjacent_feature_count(board, plot, Feature::Ice);
                (adjacent_ice > 0).then(|| (plot, adjacent_ice, adjacent_land(board, plot)))
            })
            .collect();
        let base_chance = ice_chance(grid_size, percent, candidates.len());
        for (plot, adjacent_ice, adjacent_to_land) in candidates {
            let mut chance = base_chance + 10.0 * adjacent_ice as f64;
            if adjacent_to_land {
                chance /= 5.0;
            }
            if f64::from(roll()) <= chance {
                board.get_mut(plot).unwrap().feature = Some(Feature::Ice);
                melt_phases.insert(plot, phase);
            }
        }
    }
    melt_phases
}

fn ice_chance(grid_size: u32, phase_percent: u32, candidate_count: usize) -> f64 {
    f64::from(grid_size * ICE_PERCENT * phase_percent) / (100.0 * candidate_count.max(1) as f64)
}

struct FeatureLimits {
    marsh: usize,
    rainforest: usize,
    woods: usize,
}

impl FeatureLimits {
    fn from_rainfall(rainfall: Rainfall) -> Self {
        let (marsh, rainforest, woods) = match rainfall {
            Rainfall::Arid => (1, 36, 14),
            Rainfall::Standard => (3, 40, 18),
            Rainfall::Wet => (5, 44, 22),
            Rainfall::Random => unreachable!("rainfall was resolved before assigning features"),
        };
        Self {
            marsh,
            rainforest,
            woods,
        }
    }
}

#[derive(Default)]
struct FeatureCounts {
    land_seen: usize,
    marsh_placed: usize,
    woods_placed: usize,
    rainforest_seen: usize,
    rainforest_placed: usize,
    reef_seen: usize,
    reef_placed: usize,
}

fn place_reef_and_vegetation(board: &mut Board, rainfall: Rainfall, rng: &mut Rng) -> usize {
    let mut counts = FeatureCounts::default();
    let limits = FeatureLimits::from_rainfall(rainfall);
    for index in 0..board.plots.len() {
        let tile = &board.plots[index];
        if tile.feature.is_some() {
            continue;
        }
        let plot = PlotId(index as u32);
        if is_navigable_water(tile) {
            place_reef(board, plot, &mut counts, rng);
        } else if is_passable_land(tile) {
            place_vegetation(board, plot, &limits, &mut counts, rng);
        }
    }
    counts.land_seen
}

fn within_limit(placed: usize, seen: usize, limit: usize) -> bool {
    (100 * placed).div_ceil(seen) <= limit
}

fn adjacent_feature_count(board: &Board, plot: PlotId, feature: Feature) -> usize {
    let mut neighbors = [PlotId(0); 6];
    board
        .neighbors_into(plot, &mut neighbors)
        .iter()
        .filter(|&&neighbor| board.get(neighbor).unwrap().feature == Some(feature))
        .count()
}

fn roll_vegetation(board: &Board, plot: PlotId, feature: Feature, rng: &mut Rng) -> bool {
    let adjacent = adjacent_feature_count(board, plot, feature);
    rng.native_below(450) <= LAND_NEIGHBOR_THRESHOLDS[adjacent]
}

fn place_vegetation(
    board: &mut Board,
    plot: PlotId,
    limits: &FeatureLimits,
    counts: &mut FeatureCounts,
    rng: &mut Rng,
) {
    counts.land_seen += 1;
    let tile = board.get(plot).unwrap();
    let terrain = tile.terrain;
    if terrain == Terrain::Grassland
        && !tile.hills
        && within_limit(counts.marsh_placed, counts.land_seen, limits.marsh)
        && roll_vegetation(board, plot, Feature::Marsh, rng)
    {
        board.get_mut(plot).unwrap().feature = Some(Feature::Marsh);
        counts.marsh_placed += 1;
        return;
    }

    let row = plot.0 / board.width;
    let equator = board.height.div_ceil(2);
    let rainforest_terrain = matches!(terrain, Terrain::Grassland | Terrain::Plains);
    if rainforest_terrain && row.abs_diff(equator) <= board.height / 9 {
        counts.rainforest_seen += 1;
        if within_limit(
            counts.rainforest_placed,
            counts.rainforest_seen,
            limits.rainforest,
        ) && roll_vegetation(board, plot, Feature::Rainforest, rng)
        {
            let tile = board.get_mut(plot).unwrap();
            tile.feature = Some(Feature::Rainforest);
            tile.terrain = Terrain::Plains;
            counts.rainforest_placed += 1;
            return;
        }
    }

    if (rainforest_terrain || terrain == Terrain::Tundra)
        && within_limit(counts.woods_placed, counts.land_seen, limits.woods)
        && roll_vegetation(board, plot, Feature::Woods, rng)
    {
        board.get_mut(plot).unwrap().feature = Some(Feature::Woods);
        counts.woods_placed += 1;
    }
}

fn place_reef(board: &mut Board, plot: PlotId, counts: &mut FeatureCounts, rng: &mut Rng) {
    let row = plot.0 / board.width;
    let equator = f64::from(board.height) / 2.0;
    let distance = (equator - f64::from(row)).abs();
    if board.get(plot).unwrap().terrain != Terrain::Coast
        || distance / equator >= 0.78 * 0.9
        || board.has_river(plot)
    {
        return;
    }
    let mut neighbors = [PlotId(0); 6];
    if board
        .neighbors_into(plot, &mut neighbors)
        .iter()
        .any(|&neighbor| board.has_river(neighbor))
        || is_lake(board, plot)
    {
        return;
    }

    counts.reef_seen += 1;
    if within_limit(counts.reef_placed, counts.reef_seen, 9) {
        let adjacent = adjacent_feature_count(board, plot, Feature::Reef);
        let threshold = 3 * row.abs_diff(board.height / 2) + REEF_NEIGHBOR_THRESHOLDS[adjacent];
        if rng.native_below(200) >= threshold {
            board.get_mut(plot).unwrap().feature = Some(Feature::Reef);
            counts.reef_placed += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        MapOptions, floodplains, generate_base_terrain, lakes, place_duel_volcanoes, rivers,
        stamp_duel_continent,
    };
    use super::*;
    use crate::{
        model::{MapSize, Plot},
        setup::{GameConfig, MapProfile},
    };

    fn board(width: u32, height: u32, terrain: Terrain) -> Board {
        Board::new(
            width,
            height,
            true,
            Plot {
                terrain,
                ..Plot::default()
            },
        )
    }

    #[test]
    fn wet_duel_feature_counts_and_map_rand_match_stock() {
        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591945,
            map_seed: Some(917431),
            rainfall: Rainfall::Wet,
            ..GameConfig::default()
        };
        let mut board = board(config.width, config.height, Terrain::Grassland);
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let options = MapOptions::resolve(&config, &mut rng);
        let land = generate_base_terrain(&mut board, &mut rng, &options);
        stamp_duel_continent(&board, &mut rng);
        let volcanoes = place_duel_volcanoes(&board, &land, options.world_age, &mut rng);
        rivers::generate(&mut board, &mut rng);
        lakes::place_duel_lakes(&mut board, &volcanoes, &mut rng);
        floodplains::generate(&mut board);
        assert_eq!(rng.state, 0xab7b6aff, "after Floodplains");

        let mut ice_draws = 0;
        let melt_phases = place_ice(&mut board, || {
            ice_draws += 1;
            rng.native_below(100)
        });
        let count = |board: &Board, feature| {
            board
                .plots
                .iter()
                .filter(|tile| tile.feature == Some(feature))
                .count()
        };
        let phase_counts = std::array::from_fn(|i| {
            melt_phases
                .values()
                .filter(|&&phase| phase == i as u8 + 1)
                .count()
        });
        assert_eq!(
            (
                rng.state,
                ice_draws,
                count(&board, Feature::Ice),
                phase_counts
            ),
            (0xdee1b536, 711, 257, [28, 19, 24, 37, 47, 46, 31]),
            "after Ice"
        );
        assert_eq!(count(&board, Feature::Ice) - melt_phases.len(), 25);

        place_reef_and_vegetation(&mut board, config.rainfall, &mut rng);
        let counts = [
            Feature::Reef,
            Feature::Marsh,
            Feature::Rainforest,
            Feature::Woods,
        ]
        .map(|feature| count(&board, feature));
        assert_eq!((rng.state, counts), (0xeee1640c, [15, 18, 49, 83]));
    }

    #[test]
    fn standard_continents_ice_and_ordinary_features_match_stock() {
        use crate::setup::map_profiles::stock_continents::generate_through_rivers;

        let config = GameConfig {
            seed: 591941,
            map_seed: Some(917431),
            width: 84,
            height: 54,
            ..GameConfig::default()
        };
        let mut board = board(config.width, config.height, Terrain::Grassland);
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let stage = generate_through_rivers(&mut board, &mut rng, &config);
        lakes::place(&mut board, &stage.volcanoes, 4, &mut rng);
        floodplains::generate(&mut board);
        assert_eq!(rng.state, 0x53a151e1);

        let mut ice_draws = 0;
        let phases = place_ice(&mut board, || {
            ice_draws += 1;
            rng.native_below(100)
        });
        let count = |board: &Board, feature| {
            board
                .plots
                .iter()
                .filter(|tile| tile.feature == Some(feature))
                .count()
        };
        let phase_counts = std::array::from_fn(|i| {
            phases
                .values()
                .filter(|&&phase| phase == i as u8 + 1)
                .count()
        });
        assert_eq!(
            (
                rng.state,
                ice_draws,
                count(&board, Feature::Ice),
                phase_counts
            ),
            (0xd377c97d, 1700, 975, [107, 99, 107, 116, 143, 146, 138])
        );
        assert_eq!(count(&board, Feature::Ice) - phases.len(), 119);

        place_reef_and_vegetation(&mut board, config.rainfall, &mut rng);
        let counts = [
            Feature::Woods,
            Feature::Rainforest,
            Feature::Marsh,
            Feature::Reef,
        ]
        .map(|feature| count(&board, feature));
        assert_eq!((rng.state, counts), (0x32704776, [224, 145, 36, 35]));
    }

    #[test]
    fn polar_ice_draws_once_per_candidate_in_each_snapshot() {
        let mut board = board(10, 10, Terrain::Ocean);
        let mut rolls = [11]
            .into_iter()
            .chain([99; 19])
            .chain([66, 99, 70, 99])
            .chain([99; 30]);
        let phases = place_ice(&mut board, || rolls.next().unwrap());

        assert_eq!(rolls.next(), None);
        assert_eq!(phases, BTreeMap::from([(PlotId(1), 7)]));
        let ice: Vec<_> = board
            .ids()
            .filter(|&plot| board.get(plot).unwrap().feature == Some(Feature::Ice))
            .collect();
        assert_eq!(ice, [PlotId(0), PlotId(1)]);
    }

    #[test]
    fn rainfall_random_rolls_before_any_feature_draws() {
        let mut board = board(10, 10, Terrain::Ocean);
        let mut expected = board.clone();
        let mut random_rng = Rng::stock_gameplay(7);
        let mut fixed_rng = random_rng.clone();
        assert_eq!(fixed_rng.native_below(3), 2);

        let features = generate(&mut board, Rainfall::Random, &mut random_rng);

        assert_eq!(
            features,
            generate(&mut expected, Rainfall::Wet, &mut fixed_rng)
        );
        assert_eq!(board.plots, expected.plots);
        assert_eq!(random_rng, fixed_rng);
    }

    #[test]
    fn reef_and_land_draws_share_ascending_plot_order() {
        let mut board = board(12, 10, Terrain::Ocean);
        for (plot, terrain) in [
            (60, Terrain::Coast),
            (61, Terrain::Tundra),
            (62, Terrain::Coast),
        ] {
            board.get_mut(PlotId(plot)).unwrap().terrain = terrain;
        }
        let mut rng = Rng::stock_gameplay(3);

        place_reef_and_vegetation(&mut board, Rainfall::Standard, &mut rng);

        assert_eq!(board.get(PlotId(60)).unwrap().feature, Some(Feature::Reef));
        assert_eq!(board.get(PlotId(61)).unwrap().feature, Some(Feature::Woods));
        assert_eq!(board.get(PlotId(62)).unwrap().feature, None);
        assert_eq!(rng.state, 0x1bc3e5b9);
    }

    #[test]
    fn marsh_stops_land_processing_and_rainforest_uses_its_own_denominator() {
        let mut board = board(8, 18, Terrain::Grassland);
        let mut counts = FeatureCounts::default();
        let limits = FeatureLimits::from_rainfall(Rainfall::Standard);
        let mut rng = Rng::stock_gameplay(1);
        let equator = 9 * board.width;

        place_vegetation(&mut board, PlotId(equator), &limits, &mut counts, &mut rng);
        let hills = PlotId(equator + 1);
        board.get_mut(hills).unwrap().hills = true;
        place_vegetation(&mut board, hills, &limits, &mut counts, &mut rng);
        let beyond_band = PlotId(6 * board.width);
        board.get_mut(beyond_band).unwrap().terrain = Terrain::Snow;
        place_vegetation(&mut board, beyond_band, &limits, &mut counts, &mut rng);

        assert_eq!(
            board.get(PlotId(equator)).unwrap().feature,
            Some(Feature::Marsh)
        );
        let rainforest = board.get(hills).unwrap();
        assert_eq!(rainforest.feature, Some(Feature::Rainforest));
        assert_eq!(rainforest.terrain, Terrain::Plains);
        assert!(rainforest.hills);
        assert_eq!(counts.land_seen, 3);
        assert_eq!(counts.rainforest_seen, 1);
        assert_eq!(counts.rainforest_placed, 1);
        assert_eq!(counts.woods_placed, 0);
    }

    #[test]
    fn woods_cap_counts_featureless_passable_land_of_all_terrains() {
        let mut board = board(8, 2, Terrain::Snow);
        for plot in [0, 6, 7].map(PlotId) {
            let tile = board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Tundra;
            tile.hills = true;
        }
        board.get_mut(PlotId(1)).unwrap().terrain = Terrain::Mountain;
        let floodplains = board.get_mut(PlotId(2)).unwrap();
        floodplains.terrain = Terrain::Grassland;
        floodplains.feature = Some(Feature::Floodplains);
        let mut rng = Rng::stock_gameplay(1);

        place_reef_and_vegetation(&mut board, Rainfall::Standard, &mut rng);

        assert_eq!(board.get(PlotId(0)).unwrap().feature, Some(Feature::Woods));
        assert_eq!(board.get(PlotId(6)).unwrap().feature, None);
        let woods = board.get(PlotId(7)).unwrap();
        assert_eq!(woods.feature, Some(Feature::Woods));
        assert_eq!(woods.terrain, Terrain::Tundra);
        assert!(woods.hills);
        assert_eq!(
            board.get(PlotId(2)).unwrap().feature,
            Some(Feature::Floodplains)
        );
    }

    #[test]
    fn reef_excludes_lakes_high_latitudes_and_live_riverside_neighbors() {
        let mut board = board(16, 26, Terrain::Ocean);
        let river_coast = PlotId(13 * board.width + 4);
        let lake = PlotId(12 * board.width + 10);
        let northern_limit = PlotId(4 * board.width);
        let above_limit = PlotId(3 * board.width);
        for plot in [river_coast, lake, northern_limit, above_limit] {
            board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        for plot in board.neighbors(lake) {
            board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
        }
        let bank = PlotId(river_coast.0 + 1);
        let other = PlotId(river_coast.0 + 2);
        for plot in [bank, other] {
            board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        assert!(board.set_river(bank, other, true));
        board.get_mut(PlotId(northern_limit.0 + 1)).unwrap().feature = Some(Feature::Ice);
        let mut counts = FeatureCounts::default();
        let mut rng = Rng::stock_gameplay(3);

        for plot in [river_coast, lake, above_limit, northern_limit] {
            place_reef(&mut board, plot, &mut counts, &mut rng);
        }

        assert_eq!(counts.reef_seen, 1);
        assert_eq!(counts.reef_placed, 1);
        assert_eq!(
            board.get(northern_limit).unwrap().feature,
            Some(Feature::Reef)
        );
        assert_eq!(rng.state, 0xc5531b80);
    }
}
