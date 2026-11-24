use crate::{
    hex::Board,
    ids::PlotId,
    model::Terrain,
    query::{is_navigable_water, is_water},
    rng::Rng,
};

// Native clockwise compass order is NE, E, SE, SW, W, NW.
const LAKE_DIRECTIONS: [usize; 6] = [5, 0, 1, 2, 3, 4];
// Duel stamps one continent, giving a large-lake quota of ceil(1.5).
const LARGE_LAKE_LIMIT: usize = 2;

/// Carve inland lakes after rivers and before features and natural wonders.
pub(super) fn place_duel_lakes(board: &mut Board, volcanoes: &[PlotId], rng: &mut Rng) {
    let mut large_lakes = 0;
    for index in 0..board.plots.len() {
        let origin = PlotId(index as u32);
        if !eligible(board, volcanoes, origin) || rng.native_below(40) != 0 {
            continue;
        }

        let mut expansion = Vec::new();
        if large_lakes < LARGE_LAKE_LIMIT {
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
    use super::*;
    use crate::model::{Feature, Plot};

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
        let mut board = Board::new(10, 10, true, Plot::default());
        let mut rng = Rng::stock_gameplay(101);

        place_duel_lakes(&mut board, &[], &mut rng);

        // Origins 4, 58, and 75 add two, three, and three neighbors. Origin 83
        // is reached after the quota and consumes only its placement roll.
        assert_eq!(
            coast(&board),
            [4, 5, 14, 48, 57, 58, 65, 69, 75, 76, 83, 86].map(PlotId)
        );
        assert_eq!(rng.state, 0xa993c749);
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
}
