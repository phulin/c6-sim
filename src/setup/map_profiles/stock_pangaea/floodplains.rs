use std::collections::{BTreeMap, BTreeSet};

use crate::{
    hex::Board,
    ids::{PlotId, RiverId},
    model::{Feature, Terrain},
};

const MIN_FLOODPLAINS: usize = 4;
const MAX_FLOODPLAINS: usize = 10;

pub(super) fn generate(board: &mut Board) {
    let mut banks = BTreeMap::<RiverId, Vec<Option<PlotId>>>::new();
    for &record in board.river_registrations() {
        banks
            .entry(record.river())
            .or_default()
            .extend(record.banks(board));
    }

    let rivers: Vec<_> = board.rivers().map(|(river, _)| river).collect();
    for river in rivers {
        let Some(mut banks) = banks.remove(&river) else {
            continue;
        };
        // Keep the earliest occurrence, including the absent bank at a map edge.
        let mut seen = BTreeSet::new();
        banks.retain(|&bank| seen.insert(bank));
        let floodplains = select_run(board, banks);
        for &plot in &floodplains {
            board.get_mut(plot).unwrap().feature = Some(Feature::Floodplains);
        }
        assert!(board.set_river_floodplains(river, floodplains));
    }
}

fn select_run(board: &Board, banks: Vec<Option<PlotId>>) -> Vec<PlotId> {
    let mut run = Vec::new();
    for bank in banks.into_iter().rev() {
        if let Some(plot) = bank.filter(|&plot| eligible(board, plot)) {
            run.push(plot);
            if run.len() == MAX_FLOODPLAINS {
                break;
            }
        } else if run.len() >= MIN_FLOODPLAINS {
            break;
        } else {
            run.clear();
        }
    }
    if run.len() < MIN_FLOODPLAINS {
        run.clear();
    }
    run
}

fn eligible(board: &Board, plot: PlotId) -> bool {
    board.get(plot).is_some_and(|tile| {
        tile.city.is_none()
            && !tile.hills
            && matches!(
                tile.terrain,
                Terrain::Grassland | Terrain::Plains | Terrain::Desert
            )
            && matches!(tile.feature, None | Some(Feature::Floodplains))
            && board.has_river(plot)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::{OwnedRiverEdge, RiverFlow, RiverSide},
        model::{MapSize, Plot},
        setup::{GameConfig, MapProfile, Rainfall, new_game},
    };

    #[test]
    fn stock_seed_matches_ordered_floodplain_groups() {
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
        super::super::generate(
            &mut board,
            &config,
            Some(&std::collections::BTreeSet::new()),
        )
        .unwrap();

        let mut counts = Vec::new();
        let mut mapped = BTreeSet::new();
        let mut hash = 0xcbf29ce484222325_u64;
        for (river, plots) in board.rivers() {
            counts.push(plots.len());
            mapped.extend(plots.iter().copied());
            let words = [river.0, plots.len() as u32]
                .into_iter()
                .chain(plots.iter().map(|plot| plot.0));
            for byte in words.flat_map(u32::to_le_bytes) {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
        }
        assert_eq!(counts, [4, 10, 6, 0, 10, 8]);
        assert_eq!(hash, 0xf987b4599157ee16);
        assert_eq!(mapped.len(), 33);

        let feature_plots = |board: &Board| {
            board
                .ids()
                .filter(|&plot| board.get(plot).unwrap().feature == Some(Feature::Floodplains))
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(feature_plots(&board), mapped);

        let game = new_game(&crate::content::stock_ruleset(), config).unwrap();
        for (river, plots) in board.rivers() {
            assert_eq!(game.board.river_floodplains(river), Some(plots));
        }
        assert_eq!(feature_plots(&game.board), mapped);
    }

    fn row(width: u32) -> Board {
        Board::new(width, 1, false, Default::default())
    }

    fn east_edges(board: &mut Board, river: RiverId, owners: impl IntoIterator<Item = u32>) {
        for owner in owners {
            board.register_native_river_edge(
                OwnedRiverEdge {
                    owner: PlotId(owner),
                    side: RiverSide::East,
                },
                RiverFlow::North,
                river,
            );
        }
    }

    fn assert_members(board: &Board, river: RiverId, expected: impl IntoIterator<Item = u32>) {
        let expected: Vec<_> = expected.into_iter().map(PlotId).collect();
        assert_eq!(board.river_floodplains(river), Some(expected.as_slice()));
        for plot in expected {
            assert_eq!(board.get(plot).unwrap().feature, Some(Feature::Floodplains));
        }
    }

    #[test]
    fn takes_first_qualifying_run_in_reverse_bank_order() {
        let mut board = row(17);
        let river = RiverId(12);
        east_edges(&mut board, river, 0..16);
        board.get_mut(PlotId(13)).unwrap().feature = Some(Feature::Woods);
        board.get_mut(PlotId(8)).unwrap().hills = true;
        board.get_mut(PlotId(9)).unwrap().terrain = Terrain::Desert;
        board.get_mut(PlotId(10)).unwrap().terrain = Terrain::Plains;

        generate(&mut board);

        assert_members(&board, river, (9..13).rev());
        for plot in (0..=8).chain(14..=16) {
            assert_eq!(board.get(PlotId(plot)).unwrap().feature, None);
        }
        assert_eq!(board.get(PlotId(13)).unwrap().feature, Some(Feature::Woods));
    }

    #[test]
    fn off_map_bank_breaks_a_run_without_excluding_its_owner() {
        let mut board = row(12);
        let right = RiverId(4);
        east_edges(&mut board, right, (0..=5).chain([11]).chain(7..=9));
        let left = RiverId(5);
        east_edges(&mut board, left, (8..=9).chain([11]));
        assert!(board.has_border_river(PlotId(11)));
        assert!(!board.is_river_crossing(PlotId(10), PlotId(11)));

        generate(&mut board);

        assert_members(&board, right, (7..=10).rev());
        assert_members(&board, left, (8..=11).rev());
    }

    #[test]
    fn keeps_only_the_first_missing_bank_per_river() {
        let mut board = row(12);
        let river = RiverId(7);
        for (owners, border_owner) in [(0..1, 1), (4..6, 6)] {
            east_edges(&mut board, river, owners);
            board.register_native_river_edge(
                OwnedRiverEdge {
                    owner: PlotId(border_owner),
                    side: RiverSide::Southeast,
                },
                RiverFlow::Northeast,
                river,
            );
        }
        east_edges(&mut board, river, [6]);

        generate(&mut board);

        assert_members(&board, river, (4..=7).rev());
    }

    #[test]
    fn limits_the_run_to_ten_unique_banks() {
        let mut board = row(14);
        let river = RiverId(2);
        east_edges(&mut board, river, (0..13).chain([4, 3]));

        generate(&mut board);

        assert_members(&board, river, (4..14).rev());
        for plot in 0..4 {
            assert_eq!(board.get(PlotId(plot)).unwrap().feature, None);
        }
    }

    #[test]
    fn shortened_tail_has_no_floodplains_after_lake_removes_active_sides() {
        let mut board = row(6);
        let river = RiverId(1);
        east_edges(&mut board, river, 0..5);
        let lake = PlotId(3);
        board.clear_native_river_flags_at(lake);
        board.get_mut(lake).unwrap().terrain = Terrain::Coast;

        generate(&mut board);

        assert_members(&board, river, []);
        assert!(board.plots.iter().all(|tile| tile.feature.is_none()));
    }

    #[test]
    fn a_river_mouth_cannot_extend_the_run_without_an_active_land_side() {
        let mut board = row(5);
        let river = RiverId(1);
        board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Coast;
        east_edges(&mut board, river, [0, 2, 3]);
        assert_eq!(board.river_ids_at(PlotId(1)), [river]);
        assert!(!board.has_river(PlotId(1)));

        generate(&mut board);

        assert_members(&board, river, []);
    }

    #[test]
    fn single_and_multiple_sides_qualify_and_rivers_share_floodplains() {
        let mut board = row(7);
        let first = RiverId(20);
        let second = RiverId(3);
        east_edges(&mut board, first, 0..3);
        let sides_at = |plot| {
            board
                .neighbors(plot)
                .into_iter()
                .filter(|&neighbor| board.is_river_crossing(plot, neighbor))
                .count()
        };
        assert_eq!(sides_at(PlotId(0)), 1);
        assert_eq!(sides_at(PlotId(2)), 2);
        east_edges(&mut board, second, 2..6);

        generate(&mut board);

        assert_members(&board, first, (0..4).rev());
        assert_members(&board, second, (2..7).rev());
        assert_eq!(board.first_floodplain_river(PlotId(2)), Some(first));
        assert_eq!(board.first_floodplain_river(PlotId(4)), Some(second));
    }
}
