use crate::{
    cliffs::edge,
    hex::Board,
    ids::{Id, PlotId},
    model::{Feature, Terrain},
    query::{is_navigable_water, is_passable_land, is_water},
};

// Native clockwise compass order is NE, E, SE, SW, W, NW.
const DIRECTIONS: [usize; 6] = [5, 0, 1, 2, 3, 4];
const MIN_SALTWATER_PLOTS: usize = 10;

pub(super) fn landmass_sizes(board: &Board) -> Vec<usize> {
    let water: Vec<_> = board.plots.iter().map(is_water).collect();
    let mut sizes = vec![0; board.plots.len()];
    for_each_component(board, &water, |members| {
        for plot in members {
            sizes[plot.index()] = members.len();
        }
    });
    sizes
}

pub(super) fn saltwater_plots(board: &Board, landmass: &[usize]) -> Vec<bool> {
    board
        .plots
        .iter()
        .zip(landmass)
        .map(|(tile, &size)| is_water(tile) && size >= MIN_SALTWATER_PLOTS)
        .collect()
}

pub(super) fn cache_area_eligibility(board: &Board, previous_landmass: &[usize]) -> Vec<bool> {
    let kinds: Vec<_> = board
        .plots
        .iter()
        .map(|plot| {
            (
                is_water(plot),
                is_passable_land(plot) || is_navigable_water(plot),
            )
        })
        .collect();
    let mut eligible = vec![false; board.plots.len()];
    let mut neighbors = [PlotId(0); 6];
    for_each_component(board, &kinds, |members| {
        if members.len() <= 1 || kinds[members[0].index()].0 {
            return;
        }
        // Areas count a coastal land plot once, with a separate count for hills
        // and mountains. These counts differ if the Area has any flat coast.
        let has_flat_coast = members.iter().any(|&plot| {
            let tile = &board.plots[plot.index()];
            !tile.hills
                && tile.terrain != Terrain::Mountain
                && board
                    .neighbors_into(plot, &mut neighbors)
                    .iter()
                    .any(|water| {
                        // Area stats are rebuilt before the new Landmass sizes.
                        kinds[water.index()] == (true, true)
                            && previous_landmass[water.index()] >= MIN_SALTWATER_PLOTS
                    })
        });
        if has_flat_coast {
            for plot in members {
                eligible[plot.index()] = true;
            }
        }
    });
    eligible
}

fn for_each_component<K: PartialEq>(board: &Board, kinds: &[K], mut visit: impl FnMut(&[PlotId])) {
    let mut seen = vec![false; board.plots.len()];
    let mut members = Vec::new();
    let mut neighbors = [PlotId(0); 6];
    for origin in board.ids() {
        if seen[origin.index()] {
            continue;
        }
        seen[origin.index()] = true;
        members.clear();
        members.push(origin);
        let mut cursor = 0;
        while let Some(&plot) = members.get(cursor) {
            cursor += 1;
            for &neighbor in board.neighbors_into(plot, &mut neighbors) {
                if !seen[neighbor.index()] && kinds[neighbor.index()] == kinds[origin.index()] {
                    seen[neighbor.index()] = true;
                    members.push(neighbor);
                }
            }
        }
        visit(&members);
    }
}

pub(super) fn generate(
    board: &mut Board,
    base_hills: &[bool],
    eligible_areas: &[bool],
    rivers: &[bool],
    saltwater: &[bool],
) {
    // The native river helper checks the fixed Plot 0 first for every candidate.
    if rivers.first() == Some(&true) {
        return;
    }

    let geometry = board.geometry();
    for (_, _, index) in super::columns(board.width as usize, board.height as usize) {
        if !base_hills[index] || !eligible_areas[index] || is_water(&board.plots[index]) {
            continue;
        }
        let plot = PlotId(index as u32);
        let hex = geometry.hex(plot).unwrap();
        let neighbors = DIRECTIONS
            .into_iter()
            .filter_map(|direction| geometry.id_at(hex.neighbor(direction)));
        if neighbors.clone().any(|neighbor| {
            board.plots[neighbor.index()].feature == Some(Feature::Ice) || rivers[neighbor.index()]
        }) || !neighbors
            .clone()
            .any(|neighbor| saltwater[neighbor.index()])
        {
            continue;
        }
        for neighbor in neighbors {
            if is_water(&board.plots[neighbor.index()]) {
                board.cliff_edges.insert(edge(plot, neighbor));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{MapSize, Plot},
        rng::Rng,
        setup::{GameConfig, MapProfile, Rainfall},
    };

    #[test]
    fn shoreline_saltwater_matches_lake_query_at_size_boundary() {
        use crate::geography::lake_from_water_knowledge;

        let mut board = Board::new(16, 8, true, Plot::default());
        let lake = (12..16).chain(0..5).map(|column| PlotId(16 + column));
        let sea = (0..10).map(|column| PlotId(5 * 16 + column));
        for plot in lake.chain(sea) {
            board.plots[plot.index()].terrain = Terrain::Coast;
        }
        let sizes = landmass_sizes(&board);
        let saltwater = saltwater_plots(&board, &sizes);
        assert_eq!(sizes[16], 9);
        assert_eq!(sizes[5 * 16], 10);
        for plot in board.ids() {
            assert_eq!(
                saltwater[plot.index()],
                is_water(&board.plots[plot.index()])
                    && lake_from_water_knowledge(board.geometry(), plot, |id| {
                        board.get(id).map(is_water)
                    }) == Some(false),
                "{plot:?}"
            );
        }
    }

    #[test]
    fn wet_duel_cliff_edges_and_map_rand_match_stock() {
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
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let options = super::super::MapOptions::resolve(&config, &mut rng);
        let land = super::super::generate_base_terrain(&mut board, &mut rng, &options);
        let base_hills: Vec<_> = board.plots.iter().map(|tile| tile.hills).collect();
        super::super::stamp_duel_continent(&board, &mut rng);
        let volcanoes =
            super::super::place_duel_volcanoes(&board, &land, options.world_age, &mut rng);
        super::super::rivers::generate(&mut board, &mut rng);
        let previous_landmass = landmass_sizes(&board);
        super::super::lakes::place_duel_lakes(&mut board, &volcanoes, &mut rng);
        let eligible_areas = cache_area_eligibility(&board, &previous_landmass);
        let rivers = super::super::river_plots(&board);
        let saltwater = saltwater_plots(&board, &landmass_sizes(&board));
        super::super::features::generate(
            &mut board,
            config.rainfall,
            &rivers,
            &saltwater,
            &mut rng,
        );

        assert_eq!(rng.state, 0xeee1640c);
        generate(
            &mut board,
            &base_hills,
            &eligible_areas,
            &rivers,
            &saltwater,
        );
        assert_eq!(rng.state, 0xeee1640c);
        let bytes = board
            .cliff_edges
            .iter()
            .flat_map(|&(a, b)| [a.0, b.0])
            .flat_map(u32::to_le_bytes);
        let hash = bytes.fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
        assert_eq!((board.cliff_edges.len(), hash), (81, 0xb11646c669ca27c1));

        let rules = crate::content::stock_ruleset();
        let game = crate::setup::new_game(&rules, config).unwrap();
        assert_eq!(game.board.cliff_edges, board.cliff_edges);
    }
}
