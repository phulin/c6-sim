use super::{cliffs, shuffle_volcano_candidates as shuffle_candidates};
use crate::{
    geography::{ContinentId, ContinentStamp},
    hex::{Board, Hex},
    ids::{Id, PlotId},
    model::{Feature, Terrain},
    query::{is_navigable_water, is_passable_land, is_water},
    rng::Rng,
    setup::Rainfall,
};

pub(super) fn place(
    board: &mut Board,
    continent_stamps: &[ContinentStamp],
    volcanoes: &[PlotId],
    wonder_tiles: impl IntoIterator<Item = PlotId>,
    rainfall: Rainfall,
    eligible_land: usize,
    rng: &mut Rng,
) {
    if eligible_land == 0 {
        return;
    }
    let oasis_percent = match rainfall {
        Rainfall::Arid => 0,
        Rainfall::Standard => 1,
        Rainfall::Wet => 2,
        Rainfall::Random => unreachable!("rainfall was resolved before assigning features"),
    };
    // The limit is checked before each attempt, including at exact equality.
    let oasis_limit = oasis_percent * eligible_land / 100;
    let fissure_target = eligible_land.div_ceil(200);

    let mut fixed_features = vec![false; board.plots.len()];
    for plot in volcanoes.iter().copied().chain(wonder_tiles) {
        fixed_features[plot.index()] = true;
    }
    let mut stamps = vec![None; board.plots.len()];
    for continent in continent_stamps {
        for plot in &continent.plots {
            stamps[plot.index()] = Some(continent.id);
        }
    }
    let landmass_sizes = cliffs::landmass_sizes(board);
    let mut preferred = Vec::new();
    let mut oases = 0;
    for index in 0..board.plots.len() {
        let plot = PlotId(index as u32);
        if !fissure_eligible(board, plot, &fixed_features) {
            continue;
        }
        if oases <= oasis_limit
            && oasis_eligible(board, plot, &fixed_features, &landmass_sizes)
            && rng.native_below(4) == 1
        {
            board.plots[index].feature = Some(Feature::Oasis);
            oases += 1;
        } else if near_continent_divide(board, plot, &stamps) {
            preferred.push(plot);
        }
    }

    let placed = place_fissures(board, preferred, fissure_target, rng);
    if placed < fissure_target {
        // All preferred sites were filled, so the live scan only needs general eligibility.
        let candidates = board
            .ids()
            .filter(|&plot| fissure_eligible(board, plot, &fixed_features))
            .collect();
        place_fissures(board, candidates, fissure_target - placed, rng);
    }
}

fn has_feature(board: &Board, plot: PlotId, fixed_features: &[bool]) -> bool {
    fixed_features[plot.index()] || board.plots[plot.index()].feature.is_some()
}

fn fissure_eligible(board: &Board, plot: PlotId, fixed_features: &[bool]) -> bool {
    let tile = &board.plots[plot.index()];
    is_passable_land(tile) && tile.city.is_none() && !has_feature(board, plot, fixed_features)
}

fn oasis_eligible(
    board: &Board,
    plot: PlotId,
    fixed_features: &[bool],
    landmass_sizes: &[usize],
) -> bool {
    let tile = &board.plots[plot.index()];
    if tile.terrain != Terrain::Desert || tile.hills || board.has_river(plot) {
        return false;
    }
    let mut neighbors = [PlotId(0); 6];
    board
        .neighbors_into(plot, &mut neighbors)
        .iter()
        .all(|&neighbor| {
            !has_feature(board, neighbor, fixed_features)
                && !board.has_river(neighbor)
                && !(is_navigable_water(&board.plots[neighbor.index()])
                    && landmass_sizes[neighbor.index()] >= 10)
        })
}

fn near_continent_divide(board: &Board, plot: PlotId, stamps: &[Option<ContinentId>]) -> bool {
    let stamp = stamps[plot.index()];
    if stamp.is_none() {
        return false;
    }
    let geometry = board.geometry();
    let origin = geometry.hex(plot).unwrap();
    const RADIUS: i32 = 3;
    for dq in -RADIUS..=RADIUS {
        for dr in (-RADIUS).max(-dq - RADIUS)..=RADIUS.min(RADIUS - dq) {
            let hex = Hex {
                q: origin.q + dq,
                r: origin.r + dr,
            };
            if geometry.id_at(hex).is_some_and(|neighbor| {
                stamps[neighbor.index()] != stamp && !is_water(&board.plots[neighbor.index()])
            }) {
                return true;
            }
        }
    }
    false
}

fn place_fissures(
    board: &mut Board,
    candidates: Vec<PlotId>,
    target: usize,
    rng: &mut Rng,
) -> usize {
    let order = shuffle_candidates(candidates, rng);
    let placed = target.min(order.len());
    for plot in order.into_iter().take(placed) {
        board.plots[plot.index()].feature = Some(Feature::Geothermal);
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::super::{
        MapOptions, features, floodplains, generate, generate_base_terrain_with_biomes, lakes,
        natural_wonders, place_duel_volcanoes, rivers, stamp_duel_continent,
    };
    use super::*;
    use crate::{
        model::{MapSize, Plot},
        setup::{GameConfig, MapProfile},
    };

    #[test]
    fn wet_duel_continent_features_match_stock_phase() {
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
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let options = MapOptions::resolve(&config, &mut rng);
        let (land, biomes) = generate_base_terrain_with_biomes(&mut board, &mut rng, &options);
        let base_hills: Vec<_> = board.plots.iter().map(|tile| tile.hills).collect();
        let continent = stamp_duel_continent(&board, &mut rng);
        let volcanoes = place_duel_volcanoes(&board, &land, options.world_age, &mut rng);
        rivers::generate(&mut board, &mut rng);
        let previous_landmass = cliffs::landmass_sizes(&board);
        lakes::place_duel_lakes(&mut board, &volcanoes, &mut rng);
        let eligible_areas = cliffs::cache_area_eligibility(&board, &previous_landmass);
        let mut before_vegetation = board.clone();
        floodplains::generate(&mut before_vegetation);
        let eligible_land = before_vegetation
            .plots
            .iter()
            .filter(|tile| is_passable_land(tile) && tile.feature.is_none())
            .count();

        let features = features::generate(&mut board, config.rainfall, &mut rng);
        assert_eq!(features.eligible_land, eligible_land);
        assert_eq!(features.rainfall, Rainfall::Wet);
        cliffs::generate(&mut board, &base_hills, &eligible_areas);
        let wonders = natural_wonders::place(&mut board, &biomes, &volcanoes, None, 2, &mut rng);
        assert_eq!(continent.id, ContinentId(27));
        assert_eq!(rng.state, 0x1edd7f83);

        place(
            &mut board,
            &[continent],
            &volcanoes,
            wonders
                .iter()
                .flat_map(|wonder| wonder.tiles.iter().copied()),
            config.rainfall,
            eligible_land,
            &mut rng,
        );
        let placed = |board: &Board, feature| {
            board
                .ids()
                .filter(|&plot| board.plots[plot.index()].feature == Some(feature))
                .collect::<Vec<_>>()
        };
        let fissures = placed(&board, Feature::Geothermal);
        let hash = fissures
            .iter()
            .flat_map(|plot| plot.0.to_le_bytes())
            .fold(0xcbf29ce484222325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        assert!(placed(&board, Feature::Oasis).is_empty());
        assert_eq!((fissures.len(), hash), (2, 0x4816e4aaefbead3e));
        assert_eq!(rng.state, 0xa41ea0da);

        let mut generated = Board::new(config.width, config.height, true, Plot::default());
        let mut generator_rng = Rng::stock_gameplay(config.map_seed.unwrap());
        generate(&mut generated, &config, None, &mut generator_rng);
        assert_eq!(generator_rng, rng);
        assert_eq!(placed(&generated, Feature::Geothermal), fissures);
        assert!(placed(&generated, Feature::Oasis).is_empty());
    }
}
