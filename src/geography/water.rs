use crate::{hex::HexGeometry, ids::PlotId, model::Game, query::is_water};

pub(super) const MAX_LAKE_PLOTS: usize = 9;

/// A water Landmass of at most nine plots is a lake. Coast, Ocean and Ice can
/// share a Landmass because only the water flag matters for connectivity.
pub fn is_lake(game: &Game, plot: PlotId) -> bool {
    let board = &game.board;
    lake_from_water_knowledge(board.geometry(), plot, |id| {
        Some(board.get(id).is_some_and(is_water))
    }) == Some(true)
}

/// Classify a plot using only the supplied water flags. Missing facts leave
/// the result unresolved when both a lake and a non-lake are possible.
pub(crate) fn lake_from_water_knowledge(
    geometry: HexGeometry,
    plot: PlotId,
    water: impl Fn(PlotId) -> Option<bool>,
) -> Option<bool> {
    if plot.0 as usize >= geometry.plot_count() {
        return Some(false);
    }
    let origin = water(plot);
    if origin == Some(false) {
        return Some(false);
    }

    let mut unexplored_boundary = false;
    // Assume the origin is water. Even this case can sometimes rule out a lake
    // when the origin itself is uncharted.
    if exceeds_lake_size(geometry, plot, |id| match water(id) {
        Some(value) => value,
        None => {
            unexplored_boundary = true;
            false
        }
    }) {
        return Some(false);
    }
    origin?;
    if unexplored_boundary && exceeds_lake_size(geometry, plot, |id| water(id) != Some(false)) {
        return None;
    }
    Some(true)
}

/// The first ten connected plots suffice, so a traversal never scans a sea.
fn exceeds_lake_size(
    geometry: HexGeometry,
    origin: PlotId,
    mut water: impl FnMut(PlotId) -> bool,
) -> bool {
    let mut seen = [origin; MAX_LAKE_PLOTS];
    let mut count = 1;
    let mut index = 0;
    let mut neighbors = [origin; 6];
    while index < count {
        for &next in geometry.neighbors_into(seen[index], &mut neighbors) {
            if !seen[..count].contains(&next) && water(next) {
                if count == seen.len() {
                    return true;
                }
                seen[count] = next;
                count += 1;
            }
        }
        index += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::Board,
        model::{Feature, Plot, Terrain},
        rules::Ruleset,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn water_landmass_counts_ocean_ice_and_wrapped_connections() {
        let mut game = new_game(&Ruleset::stock(), GameConfig::default()).unwrap();
        game.board = Board::new(12, 1, true, Plot::default());
        game.systems.geography = Default::default();
        let coast = PlotId(0);
        let ice = PlotId(11);
        let shore = PlotId(1);
        game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
        for id in 4..12 {
            game.board.get_mut(PlotId(id)).unwrap().terrain = Terrain::Ocean;
        }
        game.board.get_mut(ice).unwrap().feature = Some(Feature::Ice);
        assert!(is_lake(&game, coast));
        assert!(is_lake(&game, ice));
        assert!(crate::geography::has_freshwater(&game, shore));
        assert!(!is_lake(&game, shore));
        assert!(!is_lake(&game, PlotId(12)));

        game.board.get_mut(PlotId(3)).unwrap().terrain = Terrain::Ocean;
        assert!(!is_lake(&game, coast));
        assert!(!is_lake(&game, ice));
        assert!(!crate::geography::has_freshwater(&game, shore));

        game.board.wrap_x = false;
        assert!(is_lake(&game, coast));
        assert!(is_lake(&game, ice));
        assert!(crate::geography::has_freshwater(&game, shore));
    }

    #[test]
    fn water_landmass_projection_uses_both_bounds_on_size() {
        let origin = PlotId(0);
        let tiny = HexGeometry::new(1, 2, true).unwrap();
        assert_eq!(
            lake_from_water_knowledge(tiny, origin, |id| (id == origin).then_some(true)),
            Some(true)
        );
        assert_eq!(lake_from_water_knowledge(tiny, origin, |_| None), None);

        let row = HexGeometry::new(12, 1, false).unwrap();
        let projection = |known_water, known_land| {
            lake_from_water_knowledge(row, origin, |id| {
                if id.0 < known_water {
                    Some(true)
                } else if id.0 == known_land {
                    Some(false)
                } else {
                    None
                }
            })
        };
        assert_eq!(projection(9, 11), None);
        assert_eq!(projection(9, 9), Some(true));
        assert_eq!(projection(10, 11), Some(false));
        assert_eq!(projection(0, 0), Some(false));
    }
}
