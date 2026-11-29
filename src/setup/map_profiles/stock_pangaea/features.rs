use super::GeneratedFeatures;
use std::collections::BTreeMap;

use crate::{
    hex::Board,
    ids::{Id, PlotId},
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

pub(super) fn generate(
    board: &mut Board,
    rainfall: Rainfall,
    rivers: &[bool],
    saltwater: &[bool],
    rng: &mut Rng,
) -> GeneratedFeatures {
    let rainfall = match rainfall {
        Rainfall::Random => {
            [Rainfall::Arid, Rainfall::Standard, Rainfall::Wet][rng.native_below(3) as usize]
        }
        rainfall => rainfall,
    };
    super::floodplains::generate(board);
    let ice_melt_phases = place_ice(board, saltwater, || rng.native_below(100));
    let eligible_land = place_reef_and_vegetation(board, rainfall, rivers, saltwater, rng);
    GeneratedFeatures {
        ice_melt_phases,
        rainfall,
        eligible_land,
    }
}

fn ice_eligible(board: &Board, saltwater: &[bool], plot: PlotId) -> bool {
    saltwater[plot.index()] && board.plots[plot.index()].feature.is_none()
}

fn adjacent_land(board: &Board, plot: PlotId) -> bool {
    let mut neighbors = [PlotId(0); 6];
    board
        .neighbors_into(plot, &mut neighbors)
        .iter()
        .any(|&neighbor| !is_water(board.get(neighbor).unwrap()))
}

fn place_ice(
    board: &mut Board,
    saltwater: &[bool],
    mut roll: impl FnMut() -> u32,
) -> BTreeMap<PlotId, u8> {
    let grid_size = board.plots.len() as u32;
    let polar_candidates: Vec<_> = (0..board.width)
        .chain((grid_size - board.width)..grid_size)
        .map(PlotId)
        .filter(|&plot| ice_eligible(board, saltwater, plot) && !adjacent_land(board, plot))
        .collect();
    let permanent_chance = ice_chance(grid_size, PERMANENT_ICE_PERCENT, polar_candidates.len());
    for plot in polar_candidates {
        if f64::from(roll()) <= permanent_chance {
            board.get_mut(plot).unwrap().feature = Some(Feature::Ice);
        }
    }

    let mut melt_phases = BTreeMap::new();
    let mut candidates = Vec::new();
    for (index, percent) in TEMPORARY_ICE_PERCENT_BY_PHASE.into_iter().enumerate().rev() {
        let phase = index as u8 + 1;
        candidates.extend(
            board
                .ids()
                .filter(|&plot| ice_eligible(board, saltwater, plot))
                .filter_map(|plot| {
                    let adjacent_ice = adjacent_feature_count(board, plot, Feature::Ice);
                    (adjacent_ice > 0).then(|| (plot, adjacent_ice, adjacent_land(board, plot)))
                }),
        );
        let base_chance = ice_chance(grid_size, percent, candidates.len());
        for (plot, adjacent_ice, adjacent_to_land) in candidates.drain(..) {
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

fn place_reef_and_vegetation(
    board: &mut Board,
    rainfall: Rainfall,
    rivers: &[bool],
    saltwater: &[bool],
    rng: &mut Rng,
) -> usize {
    let mut counts = FeatureCounts::default();
    let limits = FeatureLimits::from_rainfall(rainfall);
    for index in 0..board.plots.len() {
        let tile = &board.plots[index];
        if tile.feature.is_some() {
            continue;
        }
        let plot = PlotId(index as u32);
        if saltwater[index] && is_navigable_water(tile) {
            place_reef(board, plot, rivers, &mut counts, rng);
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

fn place_reef(
    board: &mut Board,
    plot: PlotId,
    rivers: &[bool],
    counts: &mut FeatureCounts,
    rng: &mut Rng,
) {
    let row = plot.0 / board.width;
    let equator = f64::from(board.height) / 2.0;
    let distance = (equator - f64::from(row)).abs();
    if board.get(plot).unwrap().terrain != Terrain::Coast
        || distance / equator >= 0.78 * 0.9
        || rivers[plot.index()]
    {
        return;
    }
    let mut neighbors = [PlotId(0); 6];
    if board
        .neighbors_into(plot, &mut neighbors)
        .iter()
        .any(|&neighbor| rivers[neighbor.index()])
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

        let rivers = super::super::river_plots(&board);
        let saltwater = super::super::cliffs::saltwater_plots(
            &board,
            &super::super::cliffs::landmass_sizes(&board),
        );
        let mut ice_draws = 0;
        let melt_phases = place_ice(&mut board, &saltwater, || {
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

        place_reef_and_vegetation(&mut board, config.rainfall, &rivers, &saltwater, &mut rng);
        let counts = [
            Feature::Reef,
            Feature::Marsh,
            Feature::Rainforest,
            Feature::Woods,
        ]
        .map(|feature| count(&board, feature));
        assert_eq!((rng.state, counts), (0xeee1640c, [15, 18, 49, 83]));
    }
}
