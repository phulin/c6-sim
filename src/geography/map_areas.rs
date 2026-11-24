//! Connected Areas captured when map setup calculates Areas.
use super::{
    WonderId, WonderInstance,
    map_regions::{Area, AreaId},
    wonder_passable,
};
use crate::{
    hex::{Board, HexGeometry},
    ids::PlotId,
    model::Feature,
    query::{is_passable_land, is_water},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    pub plot_areas: Vec<AreaId>,
    pub areas: BTreeMap<AreaId, Area>,
    passable_land: BTreeSet<AreaId>,
}

impl Assignment {
    pub fn area_at(&self, plot: PlotId) -> Option<AreaId> {
        self.plot_areas.get(plot.0 as usize).copied()
    }

    /// Plot-indexed labels for the passable land Areas at the time of assignment.
    pub fn passable_land_areas(&self) -> Vec<Option<AreaId>> {
        self.plot_areas
            .iter()
            .map(|&area| self.passable_land.contains(&area).then_some(area))
            .collect()
    }
}

/// Assign Areas using the board's actual topology. The first plot in each
/// component supplies the local Area ID. Region analysis traverses separately.
/// Returns `None` when the board geometry and plot storage are inconsistent.
pub fn assign(board: &Board, wonders: &BTreeMap<WonderId, WonderInstance>) -> Option<Assignment> {
    let geometry = HexGeometry::new(board.width, board.height, board.wrap_x)?;
    let count = geometry.plot_count();
    if board.plots.len() != count {
        return None;
    }

    let classes: Vec<_> = board
        .plots
        .iter()
        .enumerate()
        .map(|(index, tile)| {
            let water = is_water(tile);
            let impassable = !(water || is_passable_land(tile))
                || tile.feature == Some(Feature::Ice)
                || !wonder_passable(wonders, PlotId(index as u32));
            (water, impassable)
        })
        .collect();

    // All valid plot IDs are below this marker.
    const UNASSIGNED: AreaId = AreaId(u32::MAX);
    let mut plot_areas = vec![UNASSIGNED; count];
    let mut areas = BTreeMap::new();
    let mut passable_land = BTreeSet::new();
    let mut pending = Vec::new();
    let mut ring = [PlotId(0); 6];
    for seed in 0..count {
        if plot_areas[seed] != UNASSIGNED {
            continue;
        }
        let seed_plot = PlotId(seed as u32);
        let area = AreaId(seed_plot.0);
        let class = classes[seed];
        let mut size = 0;
        plot_areas[seed] = area;
        pending.push(seed_plot);
        while let Some(plot) = pending.pop() {
            size += 1;
            for &next in geometry.neighbors_into(plot, &mut ring) {
                let index = next.0 as usize;
                if plot_areas[index] == UNASSIGNED && classes[index] == class {
                    plot_areas[index] = area;
                    pending.push(next);
                }
            }
        }
        areas.insert(area, Area { size });
        if class == (false, false) {
            passable_land.insert(area);
        }
    }

    Some(Assignment {
        plot_areas,
        areas,
        passable_land,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geography::NaturalWonder,
        ids::PlayerId,
        model::{Plot, Terrain},
    };

    fn board_row(terrains: &[Terrain], wrap_x: bool) -> Board {
        let mut board = Board::new(terrains.len() as u32, 1, wrap_x, Plot::default());
        for (tile, &terrain) in board.plots.iter_mut().zip(terrains) {
            tile.terrain = terrain;
        }
        board
    }

    #[test]
    fn joins_matching_endpoints_across_the_horizontal_seam() {
        use Terrain::*;
        let mut board = board_row(&[Grassland, Mountain, Coast, Plains], true);
        let wonders = BTreeMap::new();
        let wrapped = assign(&board, &wonders).unwrap();
        assert_eq!(wrapped.plot_areas, [0, 1, 2, 0].map(AreaId));
        assert_eq!(wrapped.areas[&AreaId(0)].size, 2);
        assert_eq!(wrapped.area_at(PlotId(4)), None);

        board.wrap_x = false;
        let unwrapped = assign(&board, &wonders).unwrap();
        assert_eq!(unwrapped.plot_areas, [0, 1, 2, 3].map(AreaId));
        assert_eq!(unwrapped.areas[&AreaId(0)].size, 1);
        assert_eq!(unwrapped.areas[&AreaId(3)].size, 1);
    }

    #[test]
    fn distinguishes_both_bits_and_ignores_ownership_and_passable_terrain_changes() {
        use Terrain::*;
        let mut board = board_row(
            &[
                Grassland, Plains, Coast, Ocean, Coast, Coast, Mountain, Mountain,
            ],
            false,
        );
        board.plots[0].owner = Some(PlayerId(0));
        board.plots[1].hills = true;
        board.plots[4].feature = Some(Feature::Ice);
        let wonders = [(
            WonderId(0),
            WonderInstance {
                kind: NaturalWonder::GalapagosIslands,
                tiles: [PlotId(5)].into(),
            },
        )]
        .into();
        let assignment = assign(&board, &wonders).unwrap();

        assert_eq!(assignment.plot_areas, [0, 0, 2, 2, 4, 4, 6, 6].map(AreaId));
        assert_eq!(assignment.areas.len(), 4);
        assert!(assignment.areas.values().all(|area| area.size == 2));
        let mut passable = [None; 8];
        passable[..2].fill(Some(AreaId(0)));
        assert_eq!(assignment.passable_land_areas(), passable);
    }

    #[test]
    fn captures_passability_and_sizes_before_later_wonder_placement() {
        let board = Board::new(3, 1, false, Plot::default());
        let initial = assign(&board, &BTreeMap::new()).unwrap();
        let wonders = [(
            WonderId(0),
            WonderInstance {
                kind: NaturalWonder::TsingyDeBemaraha,
                tiles: [PlotId(1)].into(),
            },
        )]
        .into();
        let after_wonder = assign(&board, &wonders).unwrap();

        assert_eq!(initial.area_at(PlotId(1)), Some(AreaId(0)));
        assert_eq!(initial.areas[&AreaId(0)].size, 3);
        assert_eq!(initial.passable_land_areas(), [Some(AreaId(0)); 3]);
        assert_eq!(after_wonder.plot_areas, [0, 1, 2].map(AreaId));
        assert_eq!(
            after_wonder.passable_land_areas(),
            [Some(AreaId(0)), None, Some(AreaId(2))]
        );
    }

    #[test]
    fn uses_unique_neighbors_on_narrow_boards_and_validates_storage() {
        let mut board = Board::new(1, 3, true, Plot::default());
        board.plots[1].terrain = Terrain::Coast;
        let wonders = BTreeMap::new();
        let assignment = assign(&board, &wonders).unwrap();
        assert_eq!(assignment.plot_areas, [0, 1, 2].map(AreaId));
        assert!(assignment.areas.values().all(|area| area.size == 1));

        board.plots[1].terrain = Terrain::Plains;
        let assignment = assign(&board, &wonders).unwrap();
        assert_eq!(assignment.plot_areas, [AreaId(0); 3]);
        assert_eq!(assignment.areas[&AreaId(0)].size, 3);

        board.plots.pop();
        assert!(assign(&board, &wonders).is_none());
        board.width = 0;
        assert!(assign(&board, &wonders).is_none());
    }
}
