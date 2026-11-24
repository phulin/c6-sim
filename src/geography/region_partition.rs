//! Region flood fill during map setup.
use super::{
    chokepoints::ChokepointLine,
    map_regions::{Area, AreaId, MapRegion, MapRegionId, Partition},
};
use crate::{
    hex::{Board, Hex, HexGeometry},
    ids::PlotId,
};
use std::collections::{BTreeMap, BTreeSet};

/// Build a setup-only partition from Area labels present only on passable land.
pub(crate) fn build(
    board: &Board,
    passable_land_areas: &[Option<AreaId>],
    areas: BTreeMap<AreaId, Area>,
    lines: &[ChokepointLine],
    active_raster: &BTreeSet<PlotId>,
) -> Partition {
    assert_eq!(passable_land_areas.len(), board.plots.len());
    let geometry = HexGeometry::new(board.width, board.height, false).expect("valid setup board");
    let chokepoints = Chokepoints::new(geometry, lines, active_raster);
    let mut partition = Partition {
        areas,
        ..Partition::default()
    };
    let mut frontier = Vec::new();
    let mut next_depth = Vec::new();
    let mut pending = vec![false; passable_land_areas.len()];
    for (index, seed_area) in passable_land_areas.iter().enumerate() {
        let seed = PlotId(index as u32);
        if seed_area.is_none() || partition.plot_regions.contains_key(&seed) {
            continue;
        }
        let region_id = MapRegionId(partition.regions.len() as u32);
        let mut region_area = *seed_area;
        pending[index] = true;
        frontier.push(seed);
        while !frontier.is_empty() {
            // Within a depth, the latest inserted plot closes first.
            while let Some(source) = frontier.pop() {
                let source_index = source.0 as usize;
                pending[source_index] = false;
                partition.plot_regions.insert(source, region_id);
                region_area = passable_land_areas[source_index];
                let source_hex = geometry.hex(source).expect("valid Region plot");
                // Stock starts with (0, +1), then follows the usual axial order.
                for direction in [5, 0, 1, 2, 3, 4] {
                    let Some(destination) = geometry.id_at(source_hex.neighbor(direction)) else {
                        continue;
                    };
                    let destination_index = destination.0 as usize;
                    // Equal-cost routes keep the first insertion's queue position.
                    if pending[destination_index]
                        || passable_land_areas[destination_index].is_none()
                    {
                        continue;
                    }
                    let assigned = partition.plot_regions.get(&destination);
                    if assigned != Some(&region_id)
                        && chokepoints.allows_step(source, destination, assigned.is_some())
                    {
                        pending[destination_index] = true;
                        next_depth.push(destination);
                    }
                }
            }
            std::mem::swap(&mut frontier, &mut next_depth);
        }
        partition.regions.push(MapRegion {
            id: region_id,
            area: region_area,
        });
    }
    partition
}

struct Chokepoints<'a> {
    geometry: HexGeometry,
    lines: Vec<(Segment, &'a BTreeSet<PlotId>)>,
    active_raster: &'a BTreeSet<PlotId>,
}

impl<'a> Chokepoints<'a> {
    fn new(
        geometry: HexGeometry,
        lines: &'a [ChokepointLine],
        active_raster: &'a BTreeSet<PlotId>,
    ) -> Self {
        let lines = lines
            .iter()
            .map(|line| {
                let [start, end] = line
                    .endpoints
                    .map(|plot| geometry.hex(plot).expect("valid chokepoint endpoint"));
                (Segment::new(start, end), &line.interior)
            })
            .collect();
        Self {
            geometry,
            lines,
            active_raster,
        }
    }

    fn allows_step(&self, source: PlotId, destination: PlotId, destination_assigned: bool) -> bool {
        let source_active = self.active_raster.contains(&source);
        let destination_active = self.active_raster.contains(&destination);
        if !source_active && !destination_active {
            return true;
        }
        let [start, end] =
            [source, destination].map(|plot| self.geometry.hex(plot).expect("valid Region step"));
        let step = Segment::new(start, end);
        for &(line, interior) in &self.lines {
            let source_hit = source_active && interior.contains(&source);
            let destination_hit = destination_active && interior.contains(&destination);
            if !source_hit && !destination_hit {
                continue;
            }
            let [source_side, destination_side] = step.0.map(|point| line.side(point));
            let intersects = line.intersects(step, source_side, destination_side);
            if source_hit && destination_hit {
                return !intersects || (source_side == 0 && destination_side == 0);
            }
            if intersects {
                return source_side != 0 && destination_side == 0 && !destination_assigned;
            }
        }
        true
    }
}

type Point = (i64, i64);

#[derive(Clone, Copy)]
struct Segment([Point; 2]);

impl Segment {
    fn new(start: Hex, end: Hex) -> Self {
        Self([start, end].map(|Hex { q, r }| (2 * i64::from(q) + i64::from(r), i64::from(r))))
    }

    fn side(self, (x, y): Point) -> i128 {
        let [(ax, ay), (bx, by)] = self.0;
        i128::from(bx - ax) * i128::from(y - ay) - i128::from(by - ay) * i128::from(x - ax)
    }

    fn contains_interior(self, point @ (x, y): Point) -> bool {
        let [a @ (ax, ay), b @ (bx, by)] = self.0;
        point != a
            && point != b
            && (ax.min(bx)..=ax.max(bx)).contains(&x)
            && (ay.min(by)..=ay.max(by)).contains(&y)
    }

    fn intersects(self, step: Self, source_side: i128, destination_side: i128) -> bool {
        let [source, destination] = step.0;
        let [a, b] = self.0;
        let [a_side, b_side] = self.0.map(|point| step.side(point));
        let opposite = |first: i128, second: i128| first.signum() * second.signum() == -1;
        (opposite(source_side, destination_side) && opposite(a_side, b_side))
            || (source_side == 0 && self.contains_interior(source))
            || (destination_side == 0 && self.contains_interior(destination))
            || (a_side == 0 && step.contains_interior(a))
            || (b_side == 0 && step.contains_interior(b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geography::{State, chokepoints::Chokepoints as ChokepointHistory, map_areas},
        model::{Plot, Terrain},
    };

    const GEOMETRY_WIDTH: u32 = 4;

    fn plot(col: u32, row: u32) -> PlotId {
        PlotId(row * GEOMETRY_WIDTH + col)
    }

    fn chokepoint<const N: usize>(endpoints: [PlotId; 2], interior: [PlotId; N]) -> ChokepointLine {
        ChokepointLine {
            endpoints,
            interior: interior.into(),
        }
    }

    #[test]
    fn may_enter_the_interior_of_a_line_only_in_the_permitted_direction() {
        let geometry = HexGeometry::new(GEOMETRY_WIDTH, 3, false).unwrap();
        let outside = plot(1, 0);
        let inside = plot(1, 1);
        let active = [inside].into();
        let lines = [chokepoint([plot(0, 1), plot(3, 1)], [inside])];
        let boundaries = Chokepoints::new(geometry, &lines, &active);

        assert!(boundaries.allows_step(outside, inside, false));
        assert!(!boundaries.allows_step(outside, inside, true));
        assert!(!boundaries.allows_step(inside, outside, false));
    }

    #[test]
    fn the_first_intersecting_line_can_immediately_admit_an_unassigned_plot() {
        let geometry = HexGeometry::new(GEOMETRY_WIDTH, 3, false).unwrap();
        let outside = plot(1, 0);
        let inside = plot(1, 1);
        let active = [inside].into();
        let mut lines = [
            chokepoint([plot(0, 1), plot(3, 1)], [inside]),
            chokepoint([plot(0, 0), plot(3, 0)], [inside]),
        ];
        let boundaries = Chokepoints::new(geometry, &lines, &active);
        assert!(boundaries.allows_step(outside, inside, false));

        lines.swap(0, 1);
        let boundaries = Chokepoints::new(geometry, &lines, &active);
        assert!(!boundaries.allows_step(outside, inside, false));
    }

    #[test]
    fn edge_crossings_require_an_endpoint_in_both_the_raster_and_line_interior() {
        let geometry = HexGeometry::new(GEOMETRY_WIDTH, 3, false).unwrap();
        let source = plot(1, 1);
        let destination = plot(2, 1);
        let vertical_endpoints = [plot(2, 0), plot(2, 2)];
        let lines = [chokepoint(vertical_endpoints, [source])];

        let active = [source, destination].into();
        let boundaries = Chokepoints::new(geometry, &lines, &active);
        assert!(!boundaries.allows_step(source, destination, false));

        let active = [destination].into();
        let boundaries = Chokepoints::new(geometry, &lines, &active);
        assert!(boundaries.allows_step(source, destination, false));

        let lines = [chokepoint(vertical_endpoints, [source, destination])];
        let active = [source, destination].into();
        let boundaries = Chokepoints::new(geometry, &lines, &active);
        assert!(!boundaries.allows_step(source, destination, false));
    }

    #[test]
    fn collinear_steps_can_be_allowed_before_a_later_line_rejects_them() {
        let geometry = HexGeometry::new(GEOMETRY_WIDTH, 3, false).unwrap();
        let source = plot(1, 1);
        let destination = plot(2, 1);
        let active = [source, destination].into();
        let mut lines = [
            chokepoint([plot(0, 1), plot(3, 1)], [source, destination]),
            chokepoint([plot(2, 0), plot(2, 2)], [source, destination]),
        ];
        let boundaries = Chokepoints::new(geometry, &lines, &active);
        assert!(boundaries.allows_step(source, destination, true));

        lines.swap(0, 1);
        let boundaries = Chokepoints::new(geometry, &lines, &active);
        assert!(!boundaries.allows_step(source, destination, true));
    }

    #[test]
    fn endpoint_contact_does_not_count_as_an_intersection() {
        let geometry = HexGeometry::new(GEOMETRY_WIDTH, 3, false).unwrap();
        let source = plot(0, 0);
        let destination = plot(0, 1);
        let active = [source].into();
        let lines = [chokepoint([destination, plot(3, 1)], [source])];
        let boundaries = Chokepoints::new(geometry, &lines, &active);

        assert!(boundaries.allows_step(source, destination, true));
        assert!(boundaries.allows_step(destination, source, true));
    }

    #[test]
    fn a_single_hit_without_an_intersection_leaves_later_lines_in_play() {
        let geometry = HexGeometry::new(GEOMETRY_WIDTH, 3, false).unwrap();
        let source = plot(1, 1);
        let destination = plot(2, 1);
        let active = [source, destination].into();
        let crossing = chokepoint([plot(2, 0), plot(2, 2)], [source]);
        let mut lines = [chokepoint([plot(0, 0), plot(3, 0)], [source]), crossing];
        let boundaries = Chokepoints::new(geometry, &lines, &active);
        assert!(!boundaries.allows_step(source, destination, false));

        lines[0].interior.insert(destination);
        let boundaries = Chokepoints::new(geometry, &lines, &active);
        assert!(boundaries.allows_step(source, destination, false));
    }

    #[test]
    fn region_flood_ignores_the_wrapped_seam_but_keeps_the_area_label() {
        let mut board = Board::new(4, 1, true, Plot::default());
        board.get_mut(PlotId(1)).unwrap().terrain = Terrain::Mountain;
        board.get_mut(PlotId(2)).unwrap().terrain = Terrain::Coast;
        let shared_area = AreaId(0);
        let areas = [
            (shared_area, Area { size: 2 }),
            (AreaId(1), Area { size: 1 }),
            (AreaId(2), Area { size: 1 }),
        ]
        .into();
        let partition = build(
            &board,
            &[Some(shared_area), None, None, Some(shared_area)],
            areas,
            &[],
            &BTreeSet::new(),
        );

        assert_eq!(
            partition.plot_regions,
            [(PlotId(0), MapRegionId(0)), (PlotId(3), MapRegionId(1))].into()
        );
        assert_eq!(
            partition.regions,
            [
                MapRegion {
                    id: MapRegionId(0),
                    area: Some(shared_area),
                },
                MapRegion {
                    id: MapRegionId(1),
                    area: Some(shared_area),
                },
            ]
        );
        assert_eq!(partition.areas[&shared_area].size, 2);
        assert!(partition.validate(&board).is_ok());
    }

    #[test]
    fn captured_areas_and_chokepoint_history_build_a_saved_region_partition() {
        let water = Plot {
            terrain: Terrain::Coast,
            ..Plot::default()
        };
        let mut board = Board::new(5, 4, true, water);
        let [west, east, left, middle, right, south] = [0, 4, 11, 12, 13, 17].map(PlotId);
        for plot in [west, east, left, middle, right, south] {
            board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        let assignment = map_areas::assign(&board, &BTreeMap::new()).unwrap();
        let passable_land = assignment.passable_land_areas();
        // Later terrain changes leave the captured passable land and Area sizes intact.
        board.get_mut(middle).unwrap().terrain = Terrain::Mountain;

        let geometry = HexGeometry::new(board.width, board.height, board.wrap_x).unwrap();
        let segment = [PlotId(10), PlotId(14)];
        let mut chokepoints = ChokepointHistory::default();
        chokepoints.analyze(geometry, |plot| assignment.area_at(plot), [segment]);
        assert_eq!(
            chokepoints.lines,
            [chokepoint(segment, [left, middle, right])]
        );
        assert_eq!(chokepoints.active, [left, middle, right, segment[1]].into());

        let partition = build(
            &board,
            &passable_land,
            assignment.areas.clone(),
            &chokepoints.lines,
            &chokepoints.active,
        );
        assert_eq!(
            partition.plot_regions,
            [
                (west, MapRegionId(0)),
                (east, MapRegionId(1)),
                (left, MapRegionId(2)),
                (middle, MapRegionId(2)),
                (right, MapRegionId(2)),
                (south, MapRegionId(3)),
            ]
            .into()
        );
        assert_eq!(
            partition
                .regions
                .iter()
                .map(|region| region.area)
                .collect::<Vec<_>>(),
            [
                Some(AreaId(0)),
                Some(AreaId(0)),
                Some(AreaId(11)),
                Some(AreaId(11))
            ]
        );
        assert_eq!(partition.areas[&AreaId(0)].size, 2);
        assert_eq!(partition.areas[&AreaId(11)].size, 4);

        chokepoints.analyze(geometry, |plot| assignment.area_at(plot), []);
        assert_eq!(
            chokepoints.lines,
            [chokepoint(segment, [left, middle, right])]
        );
        assert!(chokepoints.active.is_empty());
        let merged = build(
            &board,
            &passable_land,
            assignment.areas,
            &chokepoints.lines,
            &chokepoints.active,
        );
        assert_eq!(merged.regions.len(), 3);
        assert_eq!(merged.plot_regions[&south], merged.plot_regions[&middle]);

        let state = State {
            map_regions: Some(partition.clone()),
            ..State::default()
        };
        let saved = serde_json::to_vec(&state).unwrap();
        let restored: State = serde_json::from_slice(&saved).unwrap();
        assert_eq!(restored.map_regions.as_ref(), Some(&partition));
        assert!(restored.map_regions.unwrap().validate(&board).is_ok());
    }

    #[test]
    fn region_area_comes_from_the_last_plot_closed_at_equal_depth() {
        let board = Board::new(2, 2, false, Plot::default());
        let plot_areas = [Some(AreaId(0)), Some(AreaId(1)), Some(AreaId(2)), None];
        let areas: BTreeMap<_, _> = (0..3)
            .map(|index| (AreaId(index), Area { size: 1 }))
            .collect();
        let partition = build(&board, &plot_areas, areas, &[], &BTreeSet::new());

        // Plot 2 is inserted before plot 1. Both are one step from the seed.
        assert_eq!(partition.plot_regions.len(), 3);
        assert_eq!(partition.regions.len(), 1);
        assert_eq!(partition.regions[0].area, Some(AreaId(2)));
    }

    #[test]
    fn all_plots_at_one_depth_close_before_a_deeper_plot() {
        let board = Board::new(GEOMETRY_WIDTH, 3, false, Plot::default());
        let mut plot_areas = vec![None; board.plots.len()];
        let mut areas = BTreeMap::new();
        for tile in [
            plot(0, 0),
            plot(2, 0),
            plot(3, 0),
            plot(0, 1),
            plot(1, 1),
            plot(2, 1),
        ] {
            let area = AreaId(tile.0);
            plot_areas[tile.0 as usize] = Some(area);
            areas.insert(area, Area { size: 1 });
        }
        let partition = build(&board, &plot_areas, areas, &[], &BTreeSet::new());

        // Plot (3, 0) is four steps from the seed. A last-in-first-out traversal
        // without depth ordering would instead close (2, 1) last.
        assert_eq!(partition.regions[0].area, Some(AreaId(plot(3, 0).0)));
    }

    #[test]
    fn equal_cost_rediscovery_keeps_the_first_queue_position() {
        let board = Board::new(GEOMETRY_WIDTH, 2, false, Plot::default());
        let mut plot_areas = vec![None; board.plots.len()];
        let mut areas = BTreeMap::new();
        for tile in [plot(0, 0), plot(1, 0), plot(2, 0), plot(0, 1), plot(1, 1)] {
            let area = AreaId(tile.0);
            plot_areas[tile.0 as usize] = Some(area);
            areas.insert(area, Area { size: 1 });
        }
        let partition = build(&board, &plot_areas, areas, &[], &BTreeSet::new());

        // Both (1, 0) and (0, 1) reach (1, 1) at depth two. The first
        // discovery keeps (1, 1) ahead of (2, 0) in insertion order.
        assert_eq!(partition.regions[0].area, Some(AreaId(plot(1, 1).0)));
    }

    #[test]
    fn a_chokepoint_plot_closed_by_an_earlier_seed_cannot_be_reentered_from_the_side() {
        let board = Board::new(GEOMETRY_WIDTH, 3, false, Plot::default());
        let inside = plot(1, 1);
        let outside = plot(1, 2);
        let active = [inside].into();
        let lines = [chokepoint([plot(0, 1), plot(3, 1)], [inside])];
        let mut plot_areas = vec![None; board.plots.len()];
        let area = AreaId(0);
        plot_areas[inside.0 as usize] = Some(area);
        plot_areas[outside.0 as usize] = Some(area);
        let partition = build(
            &board,
            &plot_areas,
            [(area, Area { size: 2 })].into(),
            &lines,
            &active,
        );

        assert_eq!(partition.regions.len(), 2);
        assert_eq!(partition.plot_regions[&inside], MapRegionId(0));
        assert_eq!(partition.plot_regions[&outside], MapRegionId(1));
    }
}
