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
        super::super::super::generate_stock_map(&mut board, &config, Some(&BTreeSet::new()))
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
}
