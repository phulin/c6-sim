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

pub(super) fn generate(board: &mut Board, base_hills: &[bool], eligible_areas: &[bool]) {
    // The native river helper checks the fixed Plot 0 first for every candidate.
    if board.has_river(PlotId(0)) {
        return;
    }

    let water: Vec<_> = board.plots.iter().map(is_water).collect();
    let landmass = landmass_sizes(board);
    let geometry = board.geometry();
    for (_, _, index) in super::columns(board.width as usize, board.height as usize) {
        if !base_hills[index] || water[index] || !eligible_areas[index] {
            continue;
        }
        let plot = PlotId(index as u32);
        let hex = geometry.hex(plot).unwrap();
        let neighbors = DIRECTIONS
            .into_iter()
            .filter_map(|direction| geometry.id_at(hex.neighbor(direction)));
        if neighbors.clone().any(|neighbor| {
            board.plots[neighbor.index()].feature == Some(Feature::Ice) || board.has_river(neighbor)
        }) || !neighbors.clone().any(|neighbor| {
            water[neighbor.index()] && landmass[neighbor.index()] >= MIN_SALTWATER_PLOTS
        }) {
            continue;
        }
        for neighbor in neighbors.filter(|neighbor| water[neighbor.index()]) {
            board.cliff_edges.insert(edge(plot, neighbor));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::{OwnedRiverEdge, RiverFlow, RiverSide},
        ids::RiverId,
        model::{MapSize, Plot},
        rng::Rng,
        setup::{GameConfig, MapProfile, Rainfall},
    };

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
        super::super::features::generate(&mut board, config.rainfall, &mut rng);

        assert_eq!(rng.state, 0xeee1640c);
        generate(&mut board, &base_hills, &eligible_areas);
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

    #[test]
    fn cached_area_uses_former_landmass_size_of_a_new_lake() {
        let mut board = Board::new(12, 1, false, Plot::default());
        let previous_landmass = landmass_sizes(&board);
        board.plots[5].terrain = Terrain::Coast;
        board.plots[6].hills = true;

        let eligible = cache_area_eligibility(&board, &previous_landmass);
        assert!(eligible[..5].iter().all(|&eligible| eligible));
        assert!(eligible[5..].iter().all(|&eligible| !eligible));
        assert!(
            cache_area_eligibility(&board, &landmass_sizes(&board))
                .iter()
                .all(|&eligible| !eligible)
        );

        board.plots[3].terrain = Terrain::Mountain;
        assert!(
            cache_area_eligibility(&board, &previous_landmass)
                .iter()
                .all(|&eligible| !eligible)
        );
    }

    #[test]
    fn candidate_places_ocean_and_lake_edges_unless_ice_or_river_is_adjacent() {
        let mut board = Board::new(14, 1, false, Plot::default());
        for plot in &mut board.plots[..10] {
            plot.terrain = Terrain::Ocean;
        }
        board.plots[11].terrain = Terrain::Coast;
        let candidate = PlotId(10);
        let mut base_hills = vec![false; 14];
        base_hills[candidate.index()] = true;
        // Candidate selection uses the retained hills and cached Area eligibility.
        let eligible = vec![true; 14];
        board.register_native_river_edge(
            OwnedRiverEdge {
                owner: candidate,
                side: RiverSide::Southeast,
            },
            RiverFlow::Southwest,
            RiverId(0),
        );
        assert!(board.has_river(candidate));
        generate(&mut board, &base_hills, &eligible);
        assert_eq!(
            board.cliff_edges,
            [(PlotId(9), PlotId(10)), (PlotId(10), PlotId(11))].into()
        );

        board.cliff_edges.clear();
        board.plots[0].terrain = Terrain::Grassland;
        generate(&mut board, &base_hills, &eligible);
        assert!(board.cliff_edges.is_empty());

        board.plots[0].terrain = Terrain::Ocean;
        board.plots[11].feature = Some(Feature::Ice);
        generate(&mut board, &base_hills, &eligible);
        assert!(board.cliff_edges.is_empty());

        board.plots[11].feature = None;
        assert!(board.set_river(PlotId(11), PlotId(12), true));
        generate(&mut board, &base_hills, &eligible);
        assert!(board.cliff_edges.is_empty());

        assert!(board.set_river(PlotId(11), PlotId(12), false));
        assert!(board.set_river(PlotId(0), PlotId(1), true));
        generate(&mut board, &base_hills, &eligible);
        assert!(board.cliff_edges.is_empty());
    }
}
