use super::stock_candidates::{ChoppedEdges, RegionBounds, StockMajorStartCandidates};
use crate::{
    geography::ContinentStamp,
    hex::{Board, Hex, HexGeometry},
    ids::PlotId,
    query::is_water,
};
use std::collections::BTreeMap;

const CONTINENTS_MAJOR_FERTILITY: u32 = 150;
pub(super) const PANGAEA_MAJOR_FERTILITY: u32 = 300;
const MINOR_FERTILITY: u32 = 50;

#[derive(Clone, Copy, Debug)]
pub(super) struct StockStartRegion {
    pub(super) bounds: RegionBounds,
    pub(super) fertility: u32,
    group: usize,
    plot_count: u32,
}

pub(super) struct StockStartRegions {
    pub(super) majors: Vec<StockStartRegion>,
    pub(super) minor_only: Vec<StockStartRegion>,
    geometry: HexGeometry,
    group_at: Vec<Option<usize>>,
}

impl StockStartRegions {
    /// Visit matching plots in raw row-major order within the inclusive bounds.
    pub(super) fn plots_in_region(
        &self,
        region: StockStartRegion,
    ) -> impl Iterator<Item = PlotId> + '_ {
        let RegionBounds {
            west,
            east,
            south,
            north,
            ..
        } = region.bounds;
        (south..=north).flat_map(move |y| {
            (west..=east).filter_map(move |x| {
                matching_plot(self.geometry, &self.group_at, region.group, x, y)
            })
        })
    }

    pub(super) fn city_state_regions(
        &self,
        fertility: &[u32],
        weighted_fertility: impl Fn(PlotId) -> u32,
        requested: usize,
    ) -> Vec<StockStartRegion> {
        // Allocation uses the weighted totals. Cuts consume unweighted strips.
        let pool = self
            .minor_only
            .iter()
            .chain(&self.majors)
            .map(|&region| StockStartRegion {
                fertility: self
                    .plots_in_region(region)
                    .map(&weighted_fertility)
                    .fold(0u32, u32::wrapping_add),
                ..region
            })
            .collect();
        RegionPlots {
            geometry: self.geometry,
            group_at: &self.group_at,
            fertility,
        }
        .allocate(pool, requested)
    }
}

pub(super) fn major_regions(
    candidates: &StockMajorStartCandidates<'_>,
    continent_stamps: &[ContinentStamp],
    land_majors: usize,
) -> StockStartRegions {
    major_regions_with_minimum(
        candidates,
        continent_stamps,
        land_majors,
        CONTINENTS_MAJOR_FERTILITY,
    )
}

pub(super) fn major_regions_with_minimum(
    candidates: &StockMajorStartCandidates<'_>,
    continent_stamps: &[ContinentStamp],
    land_majors: usize,
    minimum_major_fertility: u32,
) -> StockStartRegions {
    let board = candidates.board;
    // Subdivision uses the original unpenalized scores, before starts change plots.
    let fertility: Vec<_> = board
        .ids()
        .map(|plot| candidates.fertility(plot, None).unwrap())
        .collect();
    build_regions(
        board,
        continent_stamps,
        &fertility,
        land_majors,
        minimum_major_fertility,
    )
}

fn build_regions(
    board: &Board,
    continent_stamps: &[ContinentStamp],
    fertility: &[u32],
    land_majors: usize,
    minimum_major_fertility: u32,
) -> StockStartRegions {
    let (mut groups, group_at) = group_plots(board, continent_stamps, fertility);
    sort_descending(&mut groups, |region| region.fertility);
    groups.truncate(groups.partition_point(|region| region.fertility >= MINOR_FERTILITY));
    let minor_only = groups
        .split_off(groups.partition_point(|region| region.fertility >= minimum_major_fertility));

    let geometry = board.geometry();
    let plots = RegionPlots {
        geometry,
        group_at: &group_at,
        fertility,
    };
    let majors = plots.allocate(groups, land_majors);
    StockStartRegions {
        majors,
        minor_only,
        geometry,
        group_at,
    }
}

fn group_plots(
    board: &Board,
    stamps: &[ContinentStamp],
    fertility: &[u32],
) -> (Vec<StockStartRegion>, Vec<Option<usize>>) {
    let mut continents = vec![None; board.plots.len()];
    for stamp in stamps {
        for plot in &stamp.plots {
            continents[plot.0 as usize] = Some(stamp.id);
        }
    }
    let landmasses = landmass_origins(board);
    let mut group_indices = BTreeMap::new();
    let mut group_at = vec![None; board.plots.len()];
    let mut regions: Vec<StockStartRegion> = Vec::new();

    for plot in board.ids() {
        let index = plot.0 as usize;
        let Some(continent) = continents[index] else {
            continue;
        };
        let x = (plot.0 % board.width) as i32;
        let y = (plot.0 / board.width) as i32;
        let group = *group_indices
            .entry((continent, landmasses[index]))
            .or_insert(regions.len());
        group_at[index] = Some(group);
        if let Some(region) = regions.get_mut(group) {
            region.fertility = region.fertility.wrapping_add(fertility[index]);
            region.plot_count += 1;
            let bounds = &mut region.bounds;
            // A plot extending multiple sides can update only the first one.
            if x < bounds.west {
                bounds.west = x;
            } else if x > bounds.east {
                bounds.east = x;
            } else if y < bounds.south {
                bounds.south = y;
            } else if y > bounds.north {
                bounds.north = y;
            }
        } else {
            regions.push(StockStartRegion {
                bounds: RegionBounds {
                    west: x,
                    east: x,
                    south: y,
                    north: y,
                    chopped: ChoppedEdges::default(),
                },
                fertility: fertility[index],
                group,
                plot_count: 1,
            });
        }
    }
    (regions, group_at)
}

fn landmass_origins(board: &Board) -> Vec<Option<PlotId>> {
    let mut origins = vec![None; board.plots.len()];
    let mut members = Vec::new();
    let mut neighbors = [PlotId(0); 6];
    for origin in board.ids() {
        let index = origin.0 as usize;
        if origins[index].is_some() {
            continue;
        }
        let water = is_water(&board.plots[index]);
        origins[index] = Some(origin);
        members.clear();
        members.push(origin);
        let mut cursor = 0;
        while let Some(&plot) = members.get(cursor) {
            cursor += 1;
            for &neighbor in board.neighbors_into(plot, &mut neighbors) {
                let i = neighbor.0 as usize;
                if origins[i].is_none() && is_water(&board.plots[i]) == water {
                    origins[i] = Some(origin);
                    members.push(neighbor);
                }
            }
        }
    }
    origins
}

#[derive(Clone, Copy)]
struct Award {
    region: StockStartRegion,
    assigned: u32,
}

fn apportion(regions: Vec<StockStartRegion>, requested: usize) -> Vec<Award> {
    let mut awards: Vec<_> = regions
        .into_iter()
        .map(|region| Award {
            region,
            assigned: 0,
        })
        .collect();
    if awards.is_empty() {
        return awards;
    }
    for _ in 0..requested {
        sort_descending(&mut awards, |award| {
            award.region.fertility / (award.assigned + 1)
        });
        awards[0].assigned += 1;
    }
    awards
}

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
}

struct RegionPlots<'a> {
    geometry: HexGeometry,
    group_at: &'a [Option<usize>],
    fertility: &'a [u32],
}

impl RegionPlots<'_> {
    fn allocate(&self, regions: Vec<StockStartRegion>, requested: usize) -> Vec<StockStartRegion> {
        let mut leaves = Vec::new();
        for award in apportion(regions, requested) {
            self.subdivide(award.region, award.assigned, &mut leaves);
        }
        sort_descending(&mut leaves, |region| region.fertility);
        leaves
    }

    fn subdivide(
        &self,
        region: StockStartRegion,
        assigned: u32,
        leaves: &mut Vec<StockStartRegion>,
    ) {
        let (splits, child_count) = match assigned {
            0 | 1 => {
                leaves.push(region);
                return;
            }
            2 => (2, 1),
            3 => (3, 1),
            4 => (2, 2),
            5..=6 => (3, 2),
            7..=8 => (2, 4),
            9 => (3, 3),
            10..=12 => (3, 4),
            13..=16 => (2, 8),
            17..=18 => (3, 6),
            19..=20 => (2, 10),
            21..=24 => (3, 8),
            _ => return,
        };
        let bounds = region.bounds;
        let axis = if bounds.east - bounds.west > bounds.north - bounds.south {
            Axis::X
        } else {
            Axis::Y
        };
        let (low, remainder) = self.cut(region, axis, if splits == 2 { 50 } else { 33 });
        self.subdivide(low, child_count, leaves);
        if splits == 3 {
            let (middle, high) = self.cut(remainder, axis, 50);
            self.subdivide(middle, child_count, leaves);
            self.subdivide(high, child_count, leaves);
        } else {
            self.subdivide(remainder, child_count, leaves);
        }
    }

    fn cut(
        &self,
        region: StockStartRegion,
        axis: Axis,
        percent: u32,
    ) -> (StockStartRegion, StockStartRegion) {
        let bounds = region.bounds;
        let (mut cursor, upper, across) = match axis {
            Axis::X => (bounds.west, bounds.east, bounds.south..=bounds.north),
            Axis::Y => (bounds.south, bounds.north, bounds.west..=bounds.east),
        };
        let target = region.fertility.wrapping_mul(percent) / 100;
        let mut accumulated = 0u32;
        while cursor < upper && (accumulated as i32) < target as i32 {
            for perpendicular in across.clone() {
                let (x, y) = match axis {
                    Axis::X => (cursor, perpendicular),
                    Axis::Y => (perpendicular, cursor),
                };
                if let Some(plot) = matching_plot(self.geometry, self.group_at, region.group, x, y)
                {
                    accumulated = accumulated.wrapping_add(self.fertility[plot.0 as usize]);
                }
            }
            cursor += 1;
        }

        let mut low = region;
        let mut high = StockStartRegion {
            fertility: region.fertility.wrapping_sub(accumulated),
            plot_count: 0,
            bounds: RegionBounds {
                chopped: ChoppedEdges::default(),
                ..bounds
            },
            ..region
        };
        low.fertility = accumulated;
        match axis {
            Axis::X => {
                low.bounds.east = cursor - 1;
                low.bounds.chopped.east = true;
                high.bounds.west = cursor;
                high.bounds.chopped.west = true;
            }
            Axis::Y => {
                low.bounds.north = cursor - 1;
                low.bounds.chopped.north = true;
                high.bounds.south = cursor;
                high.bounds.chopped.south = true;
            }
        }
        (low, high)
    }
}

fn matching_plot(
    geometry: HexGeometry,
    group_at: &[Option<usize>],
    group: usize,
    x: i32,
    y: i32,
) -> Option<PlotId> {
    let plot = geometry.id_at(Hex {
        q: x - y.div_euclid(2),
        r: y,
    })?;
    (group_at[plot.0 as usize] == Some(group)).then_some(plot)
}

const INSERTION_CUTOFF: usize = 28;

fn sort_descending<T: Copy>(values: &mut [T], key: impl Fn(&T) -> u32) {
    if let Some(log_len) = values.len().checked_ilog2() {
        partition_descending(values, &key, 2 * log_len);
    }
    for index in 1..values.len() {
        let value = values[index];
        let priority = key(&value);
        let mut slot = index;
        while slot > 0 && key(&values[slot - 1]) < priority {
            values[slot] = values[slot - 1];
            slot -= 1;
        }
        values[slot] = value;
    }
}

fn partition_descending<T: Copy>(mut values: &mut [T], key: &impl Fn(&T) -> u32, mut depth: u32) {
    loop {
        if depth == 0 {
            heap_sort_descending(values, key);
            return;
        }
        if values.len() <= INSERTION_CUTOFF {
            return;
        }
        depth -= 1;
        let middle = values.len() / 2;
        let last = values.len() - 1;
        let mut samples = [key(&values[0]), key(&values[middle]), key(&values[last])];
        samples.sort_unstable();
        let pivot = samples[1];

        let mut left = 0;
        let mut right = last;
        loop {
            while key(&values[left]) > pivot {
                left += 1;
            }
            while key(&values[right]) < pivot {
                right -= 1;
            }
            if left >= right {
                break;
            }
            values.swap(left, right);
            left += 1;
            right -= 1;
        }
        let (lower, upper) = values.split_at_mut(left);
        partition_descending(upper, key, depth);
        values = lower;
    }
}

fn heap_sort_descending<T: Copy>(values: &mut [T], key: &impl Fn(&T) -> u32) {
    for root in (0..values.len() / 2).rev() {
        sift_down(values, root, key);
    }
    for end in (1..values.len()).rev() {
        values.swap(0, end);
        sift_down(&mut values[..end], 0, key);
    }
}

fn sift_down<T: Copy>(values: &mut [T], root: usize, key: &impl Fn(&T) -> u32) {
    let saved = values[root];
    let priority = key(&saved);
    let mut hole = root;
    // The heap moves children to a leaf before placing the saved record.
    // Moving the right child on ties affects the order of equal regions.
    while hole < values.len() / 2 {
        let left = 2 * hole + 1;
        let right = left + 1;
        let child = if right < values.len() && key(&values[right]) <= key(&values[left]) {
            right
        } else {
            left
        };
        values[hole] = values[child];
        hole = child;
    }
    while hole > root {
        let parent = (hole - 1) / 2;
        if key(&values[parent]) <= priority {
            break;
        }
        values[hole] = values[parent];
        hole = parent;
    }
    values[hole] = saved;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geography::ContinentId,
        model::{Feature, Plot, Terrain},
        rules::Ruleset,
    };

    fn plot(board: &Board, x: u32, y: u32) -> PlotId {
        PlotId(y * board.width + x)
    }

    fn stamp(id: u32, plots: impl IntoIterator<Item = PlotId>) -> ContinentStamp {
        ContinentStamp {
            id: ContinentId(id),
            name: "",
            plots: plots.into_iter().collect(),
        }
    }

    fn bounds(region: StockStartRegion) -> [i32; 4] {
        let RegionBounds {
            west,
            east,
            south,
            north,
            ..
        } = region.bounds;
        [west, east, south, north]
    }

    fn chopped(region: StockStartRegion) -> [bool; 4] {
        let ChoppedEdges {
            west,
            east,
            south,
            north,
        } = region.bounds.chopped;
        [west, east, south, north]
    }

    #[test]
    fn groups_current_landmasses_and_stored_continents_including_water_and_impassables() {
        let mut board = Board::new(
            8,
            4,
            true,
            Plot {
                terrain: Terrain::Coast,
                ..Plot::default()
            },
        );
        let [mountain, seam, island, ice, sea, other] =
            [(0, 0), (7, 0), (3, 0), (4, 0), (5, 0), (0, 1)].map(|(x, y)| plot(&board, x, y));
        for id in [seam, island, other] {
            board.plots[id.0 as usize].terrain = Terrain::Grassland;
        }
        board.plots[mountain.0 as usize].terrain = Terrain::Mountain;
        board.plots[ice.0 as usize].feature = Some(Feature::Ice);
        let mut fertility = vec![500; board.plots.len()];
        for (id, score) in [mountain, seam, island, ice, sea, other]
            .into_iter()
            .zip([120, 30, 80, 20, 30, 49])
        {
            fertility[id.0 as usize] = score;
        }
        let stamps = [
            stamp(1, [other]),
            stamp(0, [sea, ice, island, seam, mountain]),
        ];

        let regions = build_regions(&board, &stamps, &fertility, 1, CONTINENTS_MAJOR_FERTILITY);
        assert_eq!(regions.majors.len(), 1);
        assert_eq!(regions.minor_only.len(), 2);
        let major = regions.majors[0];
        assert_eq!(major.fertility, 150);
        assert_eq!(major.plot_count, 2);
        assert_eq!(bounds(major), [0, 7, 0, 0]);
        assert_eq!(
            regions.plots_in_region(major).collect::<Vec<_>>(),
            [mountain, seam]
        );
        assert_eq!(regions.minor_only[0].fertility, 80);
        assert_eq!(regions.minor_only[1].fertility, 50);
        assert_eq!(
            regions
                .plots_in_region(regions.minor_only[1])
                .collect::<Vec<_>>(),
            [ice, sea]
        );
    }

    #[test]
    fn raw_bounds_change_at_most_one_extremum_per_plot() {
        let board = Board::new(5, 3, true, Plot::default());
        let plots = [(3, 2), (1, 1), (2, 0)].map(|(x, y)| plot(&board, x, y));
        let regions = build_regions(
            &board,
            &[stamp(0, plots)],
            &vec![50; board.plots.len()],
            1,
            CONTINENTS_MAJOR_FERTILITY,
        );
        let major = regions.majors[0];
        assert_eq!(major.plot_count, 3);
        assert_eq!(major.fertility, 150);
        assert_eq!(bounds(major), [1, 3, 0, 0]);
        assert_eq!(
            regions.plots_in_region(major).collect::<Vec<_>>(),
            [plots[2]]
        );
    }

    #[test]
    fn apportions_by_truncated_priority_and_preserves_last_sort_order() {
        let board = Board::new(3, 1, false, Plot::default());
        let stamps: Vec<_> = (0..3).map(|id| stamp(id, [PlotId(id)])).collect();
        let (mut regions, _) = group_plots(&board, &stamps, &[301, 300, 150]);
        sort_descending(&mut regions, |region| region.fertility);
        let awards = apportion(regions, 3);
        assert_eq!(
            awards
                .iter()
                .map(|award| (award.region.fertility, award.assigned))
                .collect::<Vec<_>>(),
            [(300, 2), (301, 1), (150, 0)]
        );
    }

    #[test]
    fn city_state_pool_keeps_zero_awards_and_uses_live_unweighted_strips() {
        let board = Board::new(10, 3, false, Plot::default());
        let stamps = [
            stamp(0, board.ids().filter(|id| id.0 % 10 < 5)),
            stamp(1, board.ids().filter(|id| id.0 % 10 >= 7)),
        ];
        let regions = build_regions(
            &board,
            &stamps,
            &vec![10; board.plots.len()],
            1,
            CONTINENTS_MAJOR_FERTILITY,
        );
        let live: Vec<_> = board
            .ids()
            .map(|id| if id.0 % 10 < 5 { 25 } else { 10 })
            .collect();
        let ties = regions.city_state_regions(&live, |_| 0, 1);
        assert_eq!(
            ties.iter().copied().map(bounds).collect::<Vec<_>>(),
            [[7, 9, 0, 2], [0, 4, 0, 2]]
        );

        let split = regions.city_state_regions(&live, |id| u32::from(id.0 % 10 < 5), 2);
        assert_eq!(
            split.iter().copied().map(bounds).collect::<Vec<_>>(),
            [[1, 4, 0, 2], [0, 0, 0, 2], [7, 9, 0, 2]]
        );
        assert_eq!(
            split
                .iter()
                .map(|region| region.fertility)
                .collect::<Vec<_>>(),
            [15u32.wrapping_sub(75), 75, 0]
        );
    }

    #[test]
    fn nested_cuts_reconsider_axis_preserve_low_flags_and_clear_high_flags() {
        let board = Board::new(6, 6, true, Plot::default());
        let regions = build_regions(
            &board,
            &[stamp(0, board.ids())],
            &vec![10; board.plots.len()],
            4,
            CONTINENTS_MAJOR_FERTILITY,
        );
        let leaves = regions.majors;
        assert_eq!(
            leaves.iter().copied().map(bounds).collect::<Vec<_>>(),
            [[0, 2, 0, 2], [3, 5, 0, 2], [0, 2, 3, 5], [3, 5, 3, 5]]
        );
        assert_eq!(
            leaves.iter().copied().map(chopped).collect::<Vec<_>>(),
            [
                [false, true, false, true],
                [true, false, false, false],
                [false, true, true, false],
                [true, false, false, false]
            ]
        );
        assert_eq!(
            leaves
                .iter()
                .map(|region| (region.fertility, region.plot_count))
                .collect::<Vec<_>>(),
            [(90, 36), (90, 0), (90, 0), (90, 0)]
        );
    }

    #[test]
    fn ternary_cuts_keep_the_axis_and_sort_the_leaves_by_stored_fertility() {
        let board = Board::new(9, 7, true, Plot::default());
        let fertility: Vec<_> = board
            .ids()
            .map(|plot| if plot.0 % 9 == 7 { 21 } else { 10 })
            .collect();
        let regions = build_regions(
            &board,
            &[stamp(0, board.ids())],
            &fertility,
            3,
            CONTINENTS_MAJOR_FERTILITY,
        );
        let leaves = regions.majors;
        assert_eq!(
            leaves
                .iter()
                .map(|&region| (bounds(region), region.fertility, chopped(region)))
                .collect::<Vec<_>>(),
            [
                ([4, 7, 0, 6], 357, [true, true, false, false]),
                ([0, 3, 0, 6], 280, [false, true, false, false]),
                ([8, 8, 0, 6], 70, [true, false, false, false])
            ]
        );
    }

    #[test]
    fn includes_unassigned_majors_and_recursively_rounds_twenty_to_twenty_four() {
        let board = Board::new(12, 8, true, Plot::default());
        let continent = stamp(0, board.ids().filter(|id| id.0 != 95));
        let unassigned = stamp(1, [PlotId(95)]);
        let mut fertility = vec![400; board.plots.len()];
        fertility[95] = 150;
        let stamps = [continent, unassigned];
        let regions = build_regions(&board, &stamps, &fertility, 20, CONTINENTS_MAJOR_FERTILITY);
        assert_eq!(regions.majors.len(), 25);
        assert_eq!(regions.majors[24].fertility, 150);
        let regions = build_regions(&board, &stamps, &fertility, 25, CONTINENTS_MAJOR_FERTILITY);
        assert_eq!(regions.majors.len(), 1);
        assert_eq!(regions.majors[0].fertility, 150);
    }

    #[test]
    fn subdivision_compares_the_wrapped_accumulator_as_signed() {
        let board = Board::new(1, 3, true, Plot::default());
        let regions = build_regions(
            &board,
            &[stamp(0, board.ids())],
            &[0x8000_0000, 3, 147],
            2,
            CONTINENTS_MAJOR_FERTILITY,
        );
        assert_eq!(
            regions
                .majors
                .iter()
                .map(|&region| (bounds(region), region.fertility))
                .collect::<Vec<_>>(),
            [([0, 0, 0, 1], 0x8000_0003), ([0, 0, 2, 2], 147)]
        );
    }

    #[test]
    fn pangaea_raises_the_major_threshold_and_keeps_the_minor_threshold() {
        let board = Board::new(4, 1, true, Plot::default());
        let stamps: Vec<_> = (0..4).map(|id| stamp(id, [PlotId(id)])).collect();
        let regions = build_regions(
            &board,
            &stamps,
            &[299, 300, 50, 49],
            1,
            PANGAEA_MAJOR_FERTILITY,
        );
        assert_eq!(
            regions
                .majors
                .iter()
                .map(|region| region.fertility)
                .collect::<Vec<_>>(),
            [300]
        );
        assert_eq!(
            regions
                .minor_only
                .iter()
                .map(|region| region.fertility)
                .collect::<Vec<_>>(),
            [299, 50]
        );
    }

    #[test]
    fn takes_unpenalized_fertility_from_stock_major_candidates() {
        let board = Board::new(7, 6, true, Plot::default());
        let rules = Ruleset::default();
        let wonders = crate::geography::NaturalWonderMap::default();
        let candidates = StockMajorStartCandidates {
            board: &board,
            rules: &rules,
            wonders: &wonders,
        };
        let expected = board
            .ids()
            .map(|plot| candidates.fertility(plot, None).unwrap())
            .sum::<u32>();
        let regions = major_regions(&candidates, &[stamp(0, board.ids())], 1);
        assert_eq!(regions.majors[0].fertility, expected);
    }

    #[test]
    fn exhausted_depth_uses_the_heap_below_the_insertion_cutoff() {
        let mut values = [0, 1, 2, 3, 4, 5, 6];
        partition_descending(&mut values, &|_| 10, 0);
        assert_eq!(values, [3, 4, 1, 0, 5, 2, 6]);
    }

    #[test]
    fn full_sort_preserves_native_ties_after_depth_exhaustion() {
        let priorities = [
            200, 188, 199, 187, 198, 186, 197, 185, 196, 184, 195, 183, 194, 182, 193, 181, 192,
            180, 191, 179, 190, 178, 189, 177, 199, 198, 197, 196, 195, 194, 193, 192, 191, 190,
            189, 188, 187, 186, 185, 184, 183, 182, 181, 180, 179, 178, 177, 176,
        ];
        let mut values: Vec<_> = priorities.into_iter().enumerate().collect();
        sort_descending(&mut values, |entry| entry.1);
        assert!(values.windows(2).all(|pair| pair[0].1 >= pair[1].1));
        assert_eq!(
            values
                .into_iter()
                .filter_map(|(id, _)| [1, 35, 36].contains(&id).then_some(id))
                .collect::<Vec<_>>(),
            [35, 1, 36]
        );
    }

    #[test]
    fn stable_insertion_starts_exchanging_ties_only_above_twenty_eight_entries() {
        let mut stable: Vec<_> = (0..28).map(|id| (10, id)).collect();
        sort_descending(&mut stable, |entry| entry.0);
        assert_eq!(
            stable.iter().map(|entry| entry.1).collect::<Vec<_>>(),
            (0..28).collect::<Vec<_>>()
        );
        let mut partitioned: Vec<_> = (0..29).map(|id| (10, id)).collect();
        sort_descending(&mut partitioned, |entry| entry.0);
        assert_eq!(
            partitioned.iter().map(|entry| entry.1).collect::<Vec<_>>(),
            (0..29).rev().collect::<Vec<_>>()
        );
    }
}
