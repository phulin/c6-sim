use super::{
    chokepoint_circumcircle::circumcircle,
    chokepoint_edge_selection::{AxialQ8, select_edges},
    chokepoint_graph::{Circle, DualGraph},
    chokepoint_mesh,
    map_areas::{self, Assignment},
    map_regions::{AreaId, Partition},
    region_partition,
};
use crate::{
    hex::{Board, Hex, HexGeometry},
    ids::PlotId,
    model::{Feature, Plot},
    query::is_passable_land,
};
use std::collections::{BTreeMap, BTreeSet};

/// State retained between the two stock analyses during map setup.
pub(crate) struct RegionAnalysis {
    areas: Assignment,
    chokepoints: Chokepoints,
}

impl RegionAnalysis {
    pub(crate) fn begin(board: &Board) -> Self {
        let areas = capture_areas(board);
        let mut chokepoints = Chokepoints::default();
        chokepoints.analyze_board(board, &areas);
        Self { areas, chokepoints }
    }

    pub(crate) fn refresh_areas(&mut self, board: &Board) {
        self.areas = capture_areas(board);
    }

    pub(crate) fn finish(mut self, board: &Board) -> Partition {
        self.chokepoints.analyze_board(board, &self.areas);
        let passable_land_areas: Vec<_> = board
            .plots
            .iter()
            .zip(&self.areas.plot_areas)
            .map(|(tile, &area)| is_open_land(tile).then_some(area))
            .collect();
        let mut partition = region_partition::build(
            board,
            &passable_land_areas,
            self.areas.areas,
            &self.chokepoints.lines,
            &self.chokepoints.active,
        );
        partition.plot_areas = Some(self.areas.plot_areas);
        partition
    }
}

fn capture_areas(board: &Board) -> Assignment {
    map_areas::assign(board, &BTreeMap::new()).expect("valid stock map during Area assignment")
}

fn is_open_land(tile: &Plot) -> bool {
    is_passable_land(tile) && tile.feature != Some(Feature::Ice)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChokepointLine {
    pub endpoints: [PlotId; 2],
    pub interior: BTreeSet<PlotId>,
}

/// Chokepoint analysis for one map. Region validation uses both collections.
#[derive(Debug, Default)]
pub(crate) struct Chokepoints {
    /// Plots marked by the most recent analysis.
    pub active: BTreeSet<PlotId>,
    /// Accepted lines from all analyses, in order of first registration.
    pub lines: Vec<ChokepointLine>,
}

impl Chokepoints {
    fn analyze_board(&mut self, board: &Board, areas: &Assignment) {
        let geometry = board.geometry();
        let obstacle = |plot: PlotId| !is_open_land(&board.plots[plot.0 as usize]);
        let mesh = chokepoint_mesh::build(geometry, obstacle);
        let mut graph = DualGraph::from_faces(mesh.faces.iter().copied().map(|face| {
            let circle = circumcircle(face).map(|circle| Circle {
                center: circle.center,
                radius: circle.radius,
            });
            (face, circle)
        }));
        graph.remove_isolated_cells();
        graph.refine_radii(board, obstacle);
        graph.prune_leaves();
        graph.mark_regions();
        graph.find_chokepoints();
        graph.remove_unused_cells();
        graph.merge_regions();
        let center = |index: usize| {
            let [q, r] = graph.cells[index].circle.center;
            AxialQ8 { q, r }
        };
        let segments = graph
            .cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.is_chokepoint)
            .flat_map(|(index, cell)| {
                let endpoint_pairs: Vec<_> = cell
                    .region_pairs
                    .iter()
                    .map(|&[first, second]| (center(first), center(second)))
                    .collect();
                select_edges(&mesh.faces, center(index), cell.is_region, &endpoint_pairs)
            })
            .filter_map(|(first, last)| Some([geometry.id_at(first)?, geometry.id_at(last)?]));
        self.analyze(geometry, |plot| areas.area_at(plot), segments);
    }

    pub(crate) fn analyze(
        &mut self,
        geometry: HexGeometry,
        mut area_at: impl FnMut(PlotId) -> Option<AreaId>,
        segments: impl IntoIterator<Item = [PlotId; 2]>,
    ) {
        self.active.clear();
        let mut known: BTreeSet<_> = self.lines.iter().map(|line| line.endpoints).collect();
        for endpoints in segments {
            let [Some(first), Some(last)] = endpoints.map(|plot| geometry.hex(plot)) else {
                continue;
            };
            let samples = raster(geometry, first, last);
            self.active.extend(samples.iter().copied());
            if known.contains(&endpoints) {
                continue;
            }
            let interior: BTreeSet<_> = samples
                .into_iter()
                .filter(|plot| !endpoints.contains(plot))
                .collect();
            let mut areas = interior.iter().filter_map(|&plot| area_at(plot));
            if let Some(first_area) = areas.next() {
                if areas.any(|area| area != first_area) {
                    continue;
                }
            }
            known.insert(endpoints);
            self.lines.push(ChokepointLine {
                endpoints,
                interior,
            });
        }
    }
}

fn raster(geometry: HexGeometry, first: Hex, last: Hex) -> BTreeSet<PlotId> {
    // Hex ordering is lexicographic by (q, r), even on a wrapping map.
    let start = first.min(last);
    let end = first.max(last);
    let steps = start.distance(end);
    if steps == 0 {
        return BTreeSet::new();
    }

    let q = i64::from(start.q);
    let r = i64::from(start.r);
    let dq = i64::from(end.q) - q;
    let dr = i64::from(end.r) - r;
    let increments = [dq, dr, -dq - dr].map(|delta| delta as f32 / steps as f32);
    let mut sample = [q, r, -q - r].map(|coordinate| coordinate as f32);
    let mut plots = BTreeSet::new();
    for _ in 0..steps {
        for i in 0..3 {
            sample[i] += increments[i];
        }
        let [q, r, _] = round_cube(sample);
        if let (Ok(q), Ok(r)) = (i32::try_from(q), i32::try_from(r)) {
            plots.extend(geometry.id_at(Hex { q, r }));
        }
    }
    plots
}

fn round_cube(sample: [f32; 3]) -> [i64; 3] {
    let rounded = sample.map(f32::round);
    let [q_error, r_error, s_error] = std::array::from_fn(|i| (sample[i] - rounded[i]).abs());
    let [q, r, s] = rounded.map(|coordinate| coordinate as i64);
    if q_error >= r_error && q_error >= s_error {
        [-r - s, r, s]
    } else if r_error >= s_error {
        [q, -q - s, s]
    } else {
        [q, r, -q - r]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_by_axial_coordinate_and_uses_cube_rounding() {
        let geometry = HexGeometry::new(4, 4, false).unwrap();
        let [first, last] = [PlotId(0), PlotId(8)];
        let mut analysis = Chokepoints::default();
        let area_at = |_| Some(AreaId(0));

        // Axial (-1, 2) sorts before (0, 0). Their midpoint gives equal q and s errors.
        analysis.analyze(geometry, area_at, [[first, last]]);
        assert_eq!(analysis.active, [PlotId(0), PlotId(4)].into());
        assert_eq!(
            analysis.lines,
            [ChokepointLine {
                endpoints: [first, last],
                interior: [PlotId(4)].into(),
            }],
        );

        // The midpoint of (0, 1) and (1, 2) gives equal q and r errors.
        analysis.analyze(geometry, area_at, [[PlotId(4), PlotId(10)]]);
        assert_eq!(analysis.active, [PlotId(9), PlotId(10)].into());
    }

    #[test]
    fn accumulates_single_precision_increments_before_rounding() {
        let geometry = HexGeometry::new(18, 2, false).unwrap();
        let mut analysis = Chokepoints::default();
        analysis.analyze(geometry, |_| Some(AreaId(0)), [[PlotId(0), PlotId(35)]]);

        // At step nine q has passed 8.5, so r wins the cube correction.
        assert!(analysis.active.contains(&PlotId(9)));
        assert!(!analysis.active.contains(&PlotId(26)));
        assert!(!analysis.active.contains(&PlotId(0)));
        assert!(analysis.active.contains(&PlotId(35)));
    }

    #[test]
    fn preserves_ordered_line_history_while_refreshing_the_active_raster() {
        let geometry = HexGeometry::new(5, 1, true).unwrap();
        let initial = [PlotId(0), PlotId(4)];
        let reverse = [PlotId(4), PlotId(0)];
        let short = [PlotId(2), PlotId(3)];
        let mut analysis = Chokepoints::default();
        let area_at = |_| Some(AreaId(0));

        // The raster follows the canonical coordinates across the row.
        analysis.analyze(geometry, area_at, [initial, initial, reverse]);
        assert_eq!(
            analysis.active,
            [PlotId(1), PlotId(2), PlotId(3), PlotId(4)].into()
        );
        assert_eq!(
            analysis.lines[0].interior,
            [PlotId(1), PlotId(2), PlotId(3)].into()
        );
        assert_eq!(analysis.lines[0].interior, analysis.lines[1].interior);

        analysis.analyze(geometry, area_at, [short, short]);
        assert_eq!(analysis.active, [PlotId(3)].into());
        assert_eq!(
            analysis
                .lines
                .iter()
                .map(|line| line.endpoints)
                .collect::<Vec<_>>(),
            [initial, reverse, short],
        );

        analysis.analyze(geometry, area_at, [initial]);
        assert_eq!(
            analysis.active,
            [PlotId(1), PlotId(2), PlotId(3), PlotId(4)].into()
        );
        assert_eq!(analysis.lines.len(), 3);
    }

    #[test]
    fn incompatible_interior_areas_reject_the_line_but_leave_the_raster() {
        let geometry = HexGeometry::new(4, 1, false).unwrap();
        let segment = [PlotId(0), PlotId(3)];
        let mut analysis = Chokepoints::default();

        analysis.analyze(geometry, |plot| Some(AreaId(plot.0)), [segment]);
        assert_eq!(analysis.active, [PlotId(1), PlotId(2), PlotId(3)].into());
        assert!(analysis.lines.is_empty());

        analysis.analyze(
            geometry,
            |plot| Some(AreaId(u32::from(segment.contains(&plot)))),
            [segment],
        );
        assert_eq!(
            analysis.lines,
            [ChokepointLine {
                endpoints: segment,
                interior: [PlotId(1), PlotId(2)].into(),
            }],
        );
    }
}
