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
}
