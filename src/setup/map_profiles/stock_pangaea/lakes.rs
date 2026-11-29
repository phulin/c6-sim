use crate::{
    hex::Board,
    ids::{Id, PlotId},
    model::Terrain,
    query::{is_navigable_water, is_water},
    rng::Rng,
};

// Native clockwise compass order is NE, E, SE, SW, W, NW.
const LAKE_DIRECTIONS: [usize; 6] = [5, 0, 1, 2, 3, 4];

#[cfg(test)]
pub(super) fn place_duel_lakes(board: &mut Board, volcanoes: &[PlotId], rng: &mut Rng) {
    // Pangaea rounds 1.5 times the map size's continent count up. Duel has one continent.
    let rivers = super::river_plots(board);
    place(board, volcanoes, &rivers, 2, rng);
}

/// Carve inland lakes after rivers and before features and natural wonders.
pub(super) fn place(
    board: &mut Board,
    volcanoes: &[PlotId],
    rivers: &[bool],
    large_lake_limit: usize,
    rng: &mut Rng,
) -> bool {
    let mut large_lakes = 0;
    let mut placed = false;
    for index in 0..board.plots.len() {
        let origin = PlotId(index as u32);
        if !eligible(board, volcanoes, rivers, origin) || rng.native_below(40) != 0 {
            continue;
        }
        placed = true;

        let mut expansion = [origin; LAKE_DIRECTIONS.len()];
        let mut expanded = 0;
        if large_lakes < large_lake_limit {
            let hex = board.hex(origin).unwrap();
            for direction in LAKE_DIRECTIONS {
                let Some(neighbor) = board.id_at(hex.neighbor(direction)) else {
                    continue;
                };
                if eligible(board, volcanoes, rivers, neighbor)
                    && rng.native_below(4 + expanded as u16) < 3
                {
                    expansion[expanded] = neighbor;
                    expanded += 1;
                }
            }
            if expanded >= 3 {
                large_lakes += 1;
            }
        }

        // All expansion candidates use the terrain from before this lake.
        for plot in expansion
            .into_iter()
            .take(expanded)
            .chain(std::iter::once(origin))
        {
            let tile = board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Coast;
            tile.hills = false;
        }
    }
    placed
}

fn eligible(board: &Board, volcanoes: &[PlotId], rivers: &[bool], plot: PlotId) -> bool {
    !is_water(board.get(plot).unwrap()) && !volcanoes.contains(&plot) && !rivers[plot.index()] && {
        let mut neighbors = [PlotId(0); 6];
        board
            .neighbors_into(plot, &mut neighbors)
            .iter()
            .all(|&neighbor| {
                !is_navigable_water(board.get(neighbor).unwrap()) && !rivers[neighbor.index()]
            })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        MapOptions, generate_base_terrain, place_duel_volcanoes, rivers, stamp_duel_continent,
    };
    use super::*;
    use crate::{geography::lake_from_water_knowledge, model::Plot, setup::GameConfig};
    use std::collections::BTreeSet;

    #[test]
    fn shoreline_river_flags_match_shared_and_native_edges() {
        use crate::{
            hex::{OwnedRiverEdge, RiverFlow, RiverSide},
            ids::RiverId,
        };

        let mut board = Board::new(8, 6, true, Plot::default());
        let land_border = PlotId(40);
        let water_border = PlotId(41);
        let water_outlet = PlotId(12);
        board.plots[water_border.index()].terrain = Terrain::Coast;
        board.plots[water_outlet.index()].terrain = Terrain::Coast;
        assert!(board.set_river(PlotId(7), PlotId(0), true));
        for (owner, side) in [
            (land_border, RiverSide::Southeast),
            (water_border, RiverSide::Southwest),
            (PlotId(11), RiverSide::East),
        ] {
            board.register_native_river_edge(
                OwnedRiverEdge { owner, side },
                RiverFlow::South,
                RiverId(0),
            );
        }

        let rivers = super::super::river_plots(&board);
        assert!(rivers[land_border.index()]);
        assert!(!rivers[water_border.index()]);
        assert!(!rivers[water_outlet.index()]);
        for plot in board.ids() {
            assert_eq!(rivers[plot.index()], board.has_river(plot), "{plot:?}");
        }
    }

    #[test]
    fn duel_lake_draw_checkpoint_matches_stock() {
        let config = GameConfig {
            map_seed: Some(917431),
            ..GameConfig::default()
        };
        let mut board = Board::new(44, 26, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let options = MapOptions::resolve(&config, &mut rng);
        let land = generate_base_terrain(&mut board, &mut rng, &options);
        let continent = stamp_duel_continent(&board, &mut rng);
        let volcanoes = place_duel_volcanoes(&board, &land, options.world_age, &mut rng);
        rivers::generate(&mut board, &mut rng);
        assert_eq!(rng.state, 0x0f3f8eab);
        let river_edges = board.river_edges.clone();
        let registrations = board.river_registrations().to_vec();

        place_duel_lakes(&mut board, &volcanoes, &mut rng);

        assert_eq!(rng.state, 0xab7b6aff);
        assert_eq!(board.river_edges, river_edges);
        assert_eq!(board.river_registrations(), registrations);
        let carved: BTreeSet<_> = board
            .ids()
            .filter(|id| land[id.index()] && is_water(board.get(*id).unwrap()))
            .collect();
        assert_eq!(carved.len(), 18);
        for &plot in &carved {
            assert!(continent.plots.contains(&plot));
            assert_eq!(board.get(plot).unwrap().terrain, Terrain::Coast);
            assert!(!board.get(plot).unwrap().hills);
            assert_eq!(
                lake_from_water_knowledge(board.geometry(), plot, |id| {
                    board.get(id).map(is_water)
                }),
                Some(true)
            );
        }

        assert_eq!(lake_group_sizes(&board, carved), [2, 3, 3, 3, 3, 4]);
    }

    fn lake_group_sizes(board: &Board, mut carved: BTreeSet<PlotId>) -> Vec<usize> {
        let mut sizes = Vec::new();
        while let Some(start) = carved.pop_first() {
            let mut frontier = vec![start];
            let mut size = 0;
            while let Some(plot) = frontier.pop() {
                size += 1;
                frontier.extend(
                    board
                        .neighbors(plot)
                        .into_iter()
                        .filter(|neighbor| carved.remove(neighbor)),
                );
            }
            sizes.push(size);
        }
        sizes.sort_unstable();
        sizes
    }
}
