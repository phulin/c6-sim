use crate::{
    hex::Board,
    ids::PlotId,
    model::Terrain,
    query::{is_navigable_water, is_water},
    rng::Rng,
};

// Native clockwise compass order is NE, E, SE, SW, W, NW.
const LAKE_DIRECTIONS: [usize; 6] = [5, 0, 1, 2, 3, 4];

#[cfg(test)]
pub(super) fn place_duel_lakes(board: &mut Board, volcanoes: &[PlotId], rng: &mut Rng) {
    // Pangaea rounds 1.5 times the map size's continent count up. Duel has one continent.
    place(board, volcanoes, 2, rng);
}

/// Carve inland lakes after rivers and before features and natural wonders.
pub(in crate::setup::map_profiles) fn place(
    board: &mut Board,
    volcanoes: &[PlotId],
    large_lake_limit: usize,
    rng: &mut Rng,
) -> bool {
    let mut large_lakes = 0;
    let mut placed = false;
    for index in 0..board.plots.len() {
        let origin = PlotId(index as u32);
        if !eligible(board, volcanoes, origin) || rng.native_below(40) != 0 {
            continue;
        }
        placed = true;

        let mut expansion = Vec::new();
        if large_lakes < large_lake_limit {
            let hex = board.hex(origin).unwrap();
            for direction in LAKE_DIRECTIONS {
                let Some(neighbor) = board.id_at(hex.neighbor(direction)) else {
                    continue;
                };
                if eligible(board, volcanoes, neighbor)
                    && rng.native_below(4 + expansion.len() as u16) < 3
                {
                    expansion.push(neighbor);
                }
            }
            if expansion.len() >= 3 {
                large_lakes += 1;
            }
        }

        // All expansion candidates use the terrain from before this lake.
        for plot in expansion.into_iter().chain(std::iter::once(origin)) {
            let tile = board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Coast;
            tile.hills = false;
        }
    }
    placed
}

fn eligible(board: &Board, volcanoes: &[PlotId], plot: PlotId) -> bool {
    !is_water(board.get(plot).unwrap()) && !volcanoes.contains(&plot) && !board.has_river(plot) && {
        let mut neighbors = [PlotId(0); 6];
        board
            .neighbors_into(plot, &mut neighbors)
            .iter()
            .all(|&neighbor| {
                !is_navigable_water(board.get(neighbor).unwrap()) && !board.has_river(neighbor)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        MapOptions, generate_base_terrain, place_duel_volcanoes, rivers, stamp_duel_continent,
    };
    use super::*;
    use crate::{
        geography::lake_from_water_knowledge,
        ids::Id,
        model::{Feature, Plot},
        setup::GameConfig,
    };
    use std::collections::BTreeSet;

    fn coast(board: &Board) -> Vec<PlotId> {
        board
            .ids()
            .filter(|&plot| board.get(plot).unwrap().terrain == Terrain::Coast)
            .collect()
    }

    #[test]
    fn lake_expansion_wraps_x_and_stays_inside_y() {
        let mut board = Board::new(
            7,
            3,
            true,
            Plot {
                hills: true,
                ..Plot::default()
            },
        );
        let mountain = board.get_mut(PlotId(13)).unwrap();
        mountain.terrain = Terrain::Mountain;
        mountain.hills = false;
        let mut rng = Rng::stock_gameplay(0);

        place_duel_lakes(&mut board, &[], &mut rng);

        // The NE roll fails, E succeeds, W fails, and the wrapped NW succeeds.
        assert_eq!(coast(&board), [0, 1, 13].map(PlotId));
        for id in coast(&board) {
            assert!(!board.get(id).unwrap().hills);
        }
        assert!(board.get(PlotId(7)).unwrap().hills);
        assert_eq!(rng.state, 1695770928);
    }

    #[test]
    fn quota_counts_only_large_expansions_and_allows_later_single_lakes() {
        // Origins 4, 58, and 75 add two, three, and three neighbors. Origin
        // 83 is a single-tile lake with budget 2 and expands with budget 4.
        for (limit, expected, end_state) in [
            (
                2,
                [4, 5, 14, 48, 57, 58, 65, 69, 75, 76, 83, 86].as_slice(),
                0xa993c749,
            ),
            (
                4,
                [4, 5, 14, 48, 57, 58, 65, 69, 75, 76, 83, 86, 92, 93].as_slice(),
                0xf2c88f05,
            ),
        ] {
            let mut board = Board::new(10, 10, true, Plot::default());
            let mut rng = Rng::stock_gameplay(101);

            place(&mut board, &[], limit, &mut rng);

            assert!(
                coast(&board)
                    .into_iter()
                    .map(|plot| plot.0)
                    .eq(expected.iter().copied())
            );
            assert_eq!(rng.state, end_state);
        }
    }

    #[test]
    fn eligibility_checks_passable_water_active_rivers_and_local_volcanoes() {
        let mut board = Board::new(7, 3, true, Plot::default());
        let origin = PlotId(0);
        let west = PlotId(6);
        board.get_mut(origin).unwrap().terrain = Terrain::Mountain;
        assert!(eligible(&board, &[PlotId(1)], origin));
        assert!(!eligible(&board, &[origin], origin));

        board.get_mut(west).unwrap().terrain = Terrain::Coast;
        assert!(!eligible(&board, &[], origin));
        board.get_mut(west).unwrap().feature = Some(Feature::Ice);
        assert!(eligible(&board, &[], origin));
        assert!(!eligible(&board, &[], west));

        // The origin has no crossing, but its eastern neighbor does.
        assert!(board.set_river(PlotId(1), PlotId(2), true));
        assert!(!board.has_river(origin));
        assert!(!eligible(&board, &[], origin));
        assert!(!eligible(&board, &[], PlotId(1)));
        assert!(board.set_river(PlotId(1), PlotId(2), false));
        assert!(eligible(&board, &[], origin));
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

    fn plot_hash(words: impl IntoIterator<Item = u32>) -> u64 {
        words
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .fold(0xcbf29ce484222325, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            })
    }

    #[test]
    fn standard_continents_lakes_and_ordered_floodplains_match_stock() {
        use crate::setup::map_profiles::stock_continents::generate_through_rivers;

        let config = GameConfig {
            map_size: crate::model::MapSize::Standard,
            width: 84,
            height: 54,
            seed: 591941,
            map_seed: Some(917431),
            ..GameConfig::default()
        };
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let stage = generate_through_rivers(&mut board, &mut rng, &config);
        assert_eq!(rng.state, 0x779d393b);
        assert_eq!(board.native_river_flags().len(), 523);
        assert_eq!(board.rivers().len(), 37);

        place(&mut board, &stage.volcanoes, 4, &mut rng);
        assert_eq!(rng.state, 0x53a151e1);
        let carved = board
            .ids()
            .filter(|&plot| stage.land.land[plot.index()] && is_water(board.get(plot).unwrap()))
            .collect::<BTreeSet<_>>();
        assert_eq!(carved.len(), 19);
        assert_eq!(
            plot_hash(carved.iter().map(|plot| plot.0)),
            0x269e989d0ce0eadd
        );
        assert_eq!(lake_group_sizes(&board, carved), [1, 2, 2, 2, 3, 4, 5]);

        super::super::floodplains::generate(&mut board);
        let mut terrain_counts = [0; 3];
        let floodplain_plots = board.ids().filter(|&plot| {
            let tile = board.get(plot).unwrap();
            if tile.feature != Some(Feature::Floodplains) {
                return false;
            }
            let terrain = match tile.terrain {
                Terrain::Desert => 0,
                Terrain::Grassland => 1,
                Terrain::Plains => 2,
                terrain => panic!("Unexpected Floodplains terrain {terrain:?}"),
            };
            terrain_counts[terrain] += 1;
            true
        });
        assert_eq!(
            plot_hash(floodplain_plots.map(|plot| plot.0)),
            0x82acba26bf047963
        );
        assert_eq!(terrain_counts, [6, 93, 56]);

        let mut nonempty_rivers = 0;
        let mut memberships = 0;
        let river_groups = board.rivers().flat_map(|(river, plots)| {
            nonempty_rivers += usize::from(!plots.is_empty());
            memberships += plots.len();
            [river.0, plots.len() as u32]
                .into_iter()
                .chain(plots.iter().map(|plot| plot.0))
        });
        assert_eq!(plot_hash(river_groups), 0x33f8169bd2453dde);
        assert_eq!((nonempty_rivers, memberships), (23, 161));
    }
}
