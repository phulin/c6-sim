use crate::{
    hex::{Board, Hex},
    ids::PlotId,
};

const Q8_ONE: i32 = 256;
const MIN_LEAF_RADIUS: i32 = 384; // 1.5 in Q8
const MIN_REGION_CLEARANCE_SQUARED: i32 = 3072; // 12 in Q8
const NINE_TENTHS: i32 = 230;
const EIGHTY_FIVE_PERCENT: i32 = 217;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Circle {
    pub(crate) center: [i32; 2],
    pub(crate) radius: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) circle: Circle,
    pub(crate) links: Vec<usize>,
    pub(crate) is_region: bool,
    pub(crate) is_chokepoint: bool,
    pub(crate) region_pairs: Vec<[usize; 2]>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct DualGraph {
    pub(crate) cells: Vec<Cell>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bottleneck {
    cell: usize,
    regions: [usize; 2],
}

impl DualGraph {
    pub(crate) fn from_faces(faces: impl IntoIterator<Item = ([Hex; 3], Option<Circle>)>) -> Self {
        let mut graph = Self::default();
        let mut accepted_faces = Vec::new();
        for (face, circle) in faces {
            let Some(circle) = circle else {
                continue;
            };
            let index = graph.cells.len();
            let mut links = Vec::new();
            for (earlier_index, earlier_face) in accepted_faces.iter().enumerate() {
                if share_open_edge(&face, earlier_face) {
                    links.push(earlier_index);
                    graph.cells[earlier_index].links.push(index);
                }
            }
            graph.cells.push(Cell {
                circle,
                links,
                is_region: false,
                is_chokepoint: false,
                region_pairs: Vec::new(),
            });
            accepted_faces.push(face);
        }
        graph
    }

    pub(crate) fn remove_isolated_cells(&mut self) {
        self.remove_cells_where(|cell| cell.links.is_empty());
    }

    pub(crate) fn refine_radii(&mut self, board: &Board, is_obstacle: impl Fn(PlotId) -> bool) {
        for cell in &mut self.cells {
            let circle = &mut cell.circle;
            let (anchor, [fraction_q, fraction_r]) = rounded_center(circle.center);
            let mut x = 0;
            while x <= circle.radius >> 8 {
                let mut y = 0;
                while y <= circle.radius >> 8 {
                    let search_range = (circle.radius >> 8) + i32::from(circle.radius & 255 != 0);
                    for (q, r) in [(x, y), (x, -y), (-x, y), (-x, -y)] {
                        let offset = Hex { q, r };
                        if offset.distance(Hex::default()) > search_range as u32 {
                            continue;
                        }
                        let Some(plot) = plot_from_delta(board, anchor, offset) else {
                            continue;
                        };
                        if !is_obstacle(plot) {
                            continue;
                        }
                        let Some(canonical) = board.hex(plot) else {
                            continue;
                        };
                        let dx = (canonical.q.wrapping_sub(anchor.q) << 8).wrapping_sub(fraction_q);
                        let dy = (canonical.r.wrapping_sub(anchor.r) << 8).wrapping_sub(fraction_r);
                        let diagonal = dx.wrapping_add(dy / 2);
                        let squared =
                            qmul(diagonal, diagonal).wrapping_add(qmul(qmul(dy, dy), 192));
                        let distance =
                            ((squared as f32 / Q8_ONE as f32).sqrt() * Q8_ONE as f32) as i32;
                        circle.radius = circle.radius.min(distance);
                    }
                    y += 1;
                }
                x += 1;
            }
        }
    }

    /// Apply the two leaf passes to the refined radii.
    pub(crate) fn prune_leaves(&mut self) {
        self.prune_leaves_where(|cell, neighbor| cell.circle.radius < neighbor.circle.radius);
        self.prune_leaves_where(|cell, _| cell.circle.radius < MIN_LEAF_RADIUS);
    }

    pub(crate) fn mark_regions(&mut self) {
        for index in 0..self.cells.len() {
            let cell = &self.cells[index];
            let circle = cell.circle;
            let limit = qmul(circle.radius, circle.radius).wrapping_mul(3);
            self.cells[index].is_region = cell.links.len() != 2
                || (limit > MIN_REGION_CLEARANCE_SQUARED
                    && !self.cells.iter().any(|other| {
                        let dx = other.circle.center[0].wrapping_sub(circle.center[0]);
                        let dy = other.circle.center[1].wrapping_sub(circle.center[1]);
                        let distance = metric_squared(dx, dy);
                        distance > 0 && distance <= limit && other.circle.radius >= circle.radius
                    }));
        }
    }

    pub(crate) fn find_chokepoints(&mut self) {
        for start in 0..self.cells.len() {
            if !self.cells[start].is_region {
                continue;
            }
            // Attachments from earlier starts are visible, but this start's new links are not walked.
            let degree = self.cells[start].links.len();
            for link in 0..degree {
                let first = self.cells[start].links[link];
                let Some(Bottleneck {
                    cell: choke,
                    regions: [a, b],
                }) = self.trace_bottleneck(start, first)
                else {
                    continue;
                };
                self.cells[choke].is_chokepoint = true;
                self.cells[choke].region_pairs.push([a, b]);
                if a != choke && !self.cells[a].links.contains(&choke) {
                    self.cells[choke].links.push(a);
                    self.cells[a].links.push(choke);
                }
                if b != choke && !self.cells[b].links.contains(&choke) {
                    self.cells[b].links.push(choke);
                    self.cells[choke].links.push(b);
                }
            }
        }
    }

    pub(crate) fn remove_unused_cells(&mut self) {
        self.remove_cells_where(|cell| !cell.is_region && !cell.is_chokepoint);
    }

    pub(crate) fn merge_regions(&mut self) {
        let mut processed = vec![false; self.cells.len()];
        while let Some(mut choke) = self.largest_unprocessed_choke(&processed) {
            processed[choke] = true;
            let mut pair_index = 0;
            while let Some(&pair) = self.cells[choke].region_pairs.get(pair_index) {
                let Some((source, survivor)) = self.merge_direction(choke, pair) else {
                    pair_index += 1;
                    continue;
                };
                self.merge_cells(source, survivor, choke);
                processed.remove(source);
                if source == choke {
                    break;
                }
                if source < choke {
                    choke -= 1;
                }
                if self.cells[choke].region_pairs.is_empty() {
                    self.remove_cell(choke);
                    processed.remove(choke);
                    break;
                }
            }
        }
    }

    fn largest_unprocessed_choke(&self, processed: &[bool]) -> Option<usize> {
        // Reverse the scan so max_by_key's last tie is the first dense index.
        (0..self.cells.len())
            .rev()
            .filter(|&index| !processed[index] && self.cells[index].is_chokepoint)
            .max_by_key(|&index| self.cells[index].circle.radius)
    }

    fn merge_direction(&self, choke: usize, [a, b]: [usize; 2]) -> Option<(usize, usize)> {
        let radius = self.cells[choke].circle.radius;
        let radius_a = self.cells[a].circle.radius;
        let radius_b = self.cells[b].circle.radius;
        if [a, b].into_iter().any(|endpoint| {
            let cell = &self.cells[endpoint];
            cell.is_chokepoint && cell.circle.radius > radius
        }) {
            return None;
        }
        let can_merge = if a == choke || b == choke {
            let other = if a == choke { radius_b } else { radius_a };
            let factor = if other < radius {
                NINE_TENTHS
            } else {
                EIGHTY_FIVE_PERCENT
            };
            radius >= qmul(other, factor)
        } else {
            radius >= qmul(radius_a.min(radius_b), NINE_TENTHS)
                || radius >= qmul(radius_a.max(radius_b), EIGHTY_FIVE_PERCENT)
        };
        can_merge.then_some(if radius_a < radius_b { (a, b) } else { (b, a) })
    }

    fn trace_bottleneck(&self, start: usize, first: usize) -> Option<Bottleneck> {
        let mut minimum = start;
        let mut previous = start;
        let mut current = first;
        while !self.cells[current].is_region {
            if self.cells[current].circle.radius <= self.cells[minimum].circle.radius {
                minimum = current;
            }
            let &[left, right, ..] = self.cells[current].links.as_slice() else {
                return None;
            };
            let next = if left == previous { right } else { left };
            previous = current;
            current = next;
        }
        if current <= start {
            return None;
        }
        if self.cells[current].circle.radius < self.cells[minimum].circle.radius {
            minimum = current;
        }
        Some(Bottleneck {
            cell: minimum,
            regions: [start, current],
        })
    }

    fn prune_leaves_where(&mut self, should_remove: impl Fn(&Cell, &Cell) -> bool) {
        loop {
            let count = self.cells.len();
            let mut index = 0;
            while index < self.cells.len() {
                let cell = &self.cells[index];
                if let [neighbor] = cell.links.as_slice()
                    && should_remove(cell, &self.cells[*neighbor])
                {
                    self.remove_cell(index);
                } else {
                    index += 1;
                }
            }
            if count == self.cells.len() {
                break;
            }
        }
    }

    fn remove_cells_where(&mut self, should_remove: impl Fn(&Cell) -> bool) {
        let mut index = 0;
        while index < self.cells.len() {
            if should_remove(&self.cells[index]) {
                self.remove_cell(index);
            } else {
                index += 1;
            }
        }
    }

    fn remove_cell(&mut self, index: usize) {
        self.cells.remove(index);
        for cell in &mut self.cells {
            cell.links.retain(|&link| link != index);
            for link in &mut cell.links {
                if *link > index {
                    *link -= 1;
                }
            }
            cell.region_pairs.retain(|pair| !pair.contains(&index));
            for region in cell.region_pairs.iter_mut().flatten() {
                if *region > index {
                    *region -= 1;
                }
            }
        }
    }

    fn merge_cells(&mut self, source: usize, survivor: usize, choke: usize) {
        let links = std::mem::take(&mut self.cells[source].links);
        for link in links {
            if link != choke && link != survivor {
                self.cells[survivor].links.push(link);
                self.cells[link].links.push(survivor);
            }
        }
        for cell in &mut self.cells {
            for [a, b] in &mut cell.region_pairs {
                if *a == source && *b != survivor {
                    *a = survivor;
                }
                if *b == source && *a != survivor {
                    *b = survivor;
                }
            }
        }
        self.remove_cell(source);
    }
}

fn share_open_edge(face: &[Hex; 3], earlier: &[Hex; 3]) -> bool {
    [(0, 1), (1, 2), (2, 0)].into_iter().any(|(a, b)| {
        // For whole axial coordinates, M is 3 exactly on the six unit edges.
        face[a].distance(face[b]) != 1 && earlier.contains(&face[a]) && earlier.contains(&face[b])
    })
}

fn rounded_center([q, r]: [i32; 2]) -> (Hex, [i32; 2]) {
    let q_floor = q >> 8;
    let r_floor = r >> 8;
    let a = q & 255;
    let b = r & 255;
    let (dq, dr) = if (b < 85 && a > (256 - b) / 2)
        || (a >= b && (85..170).contains(&b) && b < (512 - a) / 2)
    {
        (1, 0)
    } else if (a < 85 && b > (256 - a) / 2)
        || (a < b && a >= 85 && (85..170).contains(&b) && a < (512 - b) / 2)
    {
        (0, 1)
    } else if a > 128 || b > 128 {
        (1, 1)
    } else {
        (0, 0)
    };
    let column = q_floor + (r_floor >> 1) + dq + dr * (r_floor % 2);
    let row = r_floor + dr;
    (
        Hex {
            q: column - (row >> 1),
            r: row,
        },
        [a - Q8_ONE * dq, b - Q8_ONE * dr],
    )
}

fn plot_from_delta(board: &Board, anchor: Hex, delta: Hex) -> Option<PlotId> {
    let row = anchor.r + delta.r;
    if !(0..board.height as i32).contains(&row) {
        return None;
    }
    let width = board.width as i32;
    let mut column = anchor.q + delta.q + (row >> 1);
    if board.wrap_x {
        column = if column < 0 {
            (column % width) + width
        } else {
            column % width
        };
    }
    (0..width)
        .contains(&column)
        .then(|| PlotId(row as u32 * board.width + column as u32))
}

fn qmul(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 8) as i32
}

fn metric_squared(dx: i32, dy: i32) -> i32 {
    let diagonal = dx.wrapping_add(dy / 2);
    qmul(diagonal, diagonal)
        .wrapping_mul(3)
        .wrapping_add(qmul(qmul(dy, dy), 576))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(q: i32, r: i32) -> Hex {
        Hex { q, r }
    }

    fn graph(rows: &[(i32, &[usize])]) -> DualGraph {
        DualGraph {
            cells: rows
                .iter()
                .enumerate()
                .map(|(index, &(radius, links))| Cell {
                    circle: Circle {
                        center: [index as i32 * 256, 0],
                        radius,
                    },
                    links: links.to_vec(),
                    is_region: false,
                    is_chokepoint: false,
                    region_pairs: Vec::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn successful_faces_keep_distinct_cells_and_link_in_face_order() {
        let a = hex(0, 0);
        let b = hex(3, 0);
        let c = hex(0, 3);
        let d = hex(3, 3);
        let e = hex(1, 0);
        let f = hex(0, 1);
        let circle = Some(Circle {
            center: [0, 0],
            radius: 512,
        });
        let mut graph = DualGraph::from_faces([
            ([a, b, c], circle),
            ([a, b, hex(0, -3)], None),
            ([d, c, b], circle),
            ([c, d, a], circle),
            ([a, e, f], circle),
            ([a, e, hex(1, -1)], circle),
            ([a, b, d], circle),
        ]);

        assert_eq!(graph.cells.len(), 6);
        assert!(graph.cells.iter().all(|cell| Some(cell.circle) == circle));
        assert_eq!(graph.cells[0].links, [1, 2, 5]);
        assert_eq!(graph.cells[1].links, [0, 2, 5]);
        assert_eq!(graph.cells[2].links, [0, 1, 5]);
        assert!(graph.cells[3].links.is_empty());
        assert!(graph.cells[4].links.is_empty());
        assert_eq!(graph.cells[5].links, [0, 1, 2]);

        graph.remove_isolated_cells();
        assert_eq!(graph.cells.len(), 4);
        assert_eq!(graph.cells[0].links, [1, 2, 3]);
        assert_eq!(graph.cells[3].links, [0, 1, 2]);
    }

    #[test]
    fn leaf_passes_restart_and_compare_radii_before_using_the_cutoff() {
        let mut graph = graph(&[
            (600, &[1, 2]),
            (500, &[0]),
            (700, &[0]),
            (370, &[4]),
            (380, &[3, 5]),
            (375, &[4]),
            (384, &[7]),
            (384, &[6]),
            (383, &[9]),
            (383, &[8]),
        ]);
        graph.prune_leaves();

        assert_eq!(
            graph
                .cells
                .iter()
                .map(|cell| cell.circle.center[0] / 256)
                .collect::<Vec<_>>(),
            [2, 4, 6, 7, 9]
        );
        assert_eq!(graph.cells[2].links, [3]);
        assert_eq!(graph.cells[3].links, [2]);
    }

    #[test]
    fn refine_radii_keeps_rounding_and_distances_to_canonical_wrapped_plots() {
        let board = Board::new(8, 4, true, Default::default());
        let mut graph = graph(&[(384, &[]), (384, &[])]);
        graph.cells[0].circle.center = [7 * 256 + 128, 0];
        graph.cells[1].circle.center = [128, 2 * 256 + 128];

        assert_eq!(rounded_center([128, 128]), (hex(1, 0), [-128, 128]));
        assert_eq!(rounded_center([0, -127]), (hex(-2, 0), [0, -127]));
        assert_eq!(plot_from_delta(&board, hex(0, 0), hex(-8, 0)), None);
        assert_eq!(
            plot_from_delta(&board, hex(0, 0), hex(8, 0)),
            Some(PlotId(0))
        );

        graph.refine_radii(&board, |plot| [PlotId(0), PlotId(18)].contains(&plot));
        assert_eq!(graph.cells[0].circle.radius, 384);
        assert_eq!(graph.cells[1].circle.radius, 128);

        graph.refine_radii(&board, |plot| plot == PlotId(7));
        assert_eq!(graph.cells[0].circle.radius, 128);
    }

    #[test]
    fn trace_selects_last_interior_tie_and_keeps_ties_at_the_end() {
        let mut graph = graph(&[(512, &[1]), (512, &[0, 2]), (512, &[1, 3]), (512, &[2])]);
        graph.cells[0].is_region = true;
        graph.cells[3].is_region = true;
        assert_eq!(
            graph.trace_bottleneck(0, 1),
            Some(Bottleneck {
                cell: 2,
                regions: [0, 3],
            })
        );
        assert_eq!(graph.trace_bottleneck(3, 2), None);

        graph.cells[3].circle.radius -= 1;
        assert_eq!(graph.trace_bottleneck(0, 1).unwrap().cell, 3);
        graph.cells[0].circle.radius -= 2;
        assert_eq!(graph.trace_bottleneck(0, 1).unwrap().cell, 0);
    }

    #[test]
    fn mark_regions_uses_strict_clearance_positive_distance_and_equal_radius() {
        let mut graph = graph(&[(512, &[1, 2]), (384, &[0]), (384, &[0]), (768, &[])]);
        graph.cells[3].circle.center = [0, 0];
        graph.mark_regions();
        assert!(!graph.cells[0].is_region);
        assert!(graph.cells[1..].iter().all(|cell| cell.is_region));

        graph.cells[0].circle.radius = 513;
        graph.mark_regions();
        assert!(graph.cells[0].is_region);

        graph.cells[0].circle.radius = 768;
        graph.mark_regions();
        assert!(graph.cells[0].is_region);

        graph.cells[3].circle.center[0] = 768;
        graph.mark_regions();
        assert!(!graph.cells[0].is_region);

        graph.cells[3].circle.radius -= 1;
        graph.mark_regions();
        assert!(graph.cells[0].is_region);

        assert_eq!(metric_squared(256, -1), 768);
        assert_eq!(metric_squared(255, -1), 762);
        assert_eq!(metric_squared(1, 0), 0);
    }

    #[test]
    fn find_chokepoints_keeps_pairs_and_appends_only_missing_endpoint_links() {
        let mut graph = graph(&[
            (512, &[1, 3]),
            (513, &[0, 2]),
            (511, &[3, 1]),
            (512, &[2, 0]),
        ]);
        graph.cells[0].is_region = true;
        graph.cells[3].is_region = true;
        graph.find_chokepoints();

        assert!(graph.cells[2].is_chokepoint);
        assert!(graph.cells[0].is_chokepoint);
        assert_eq!(graph.cells[2].region_pairs, [[0, 3]]);
        assert_eq!(graph.cells[2].links, [3, 1, 0]);
        assert_eq!(graph.cells[0].region_pairs, [[0, 3]]);
        assert_eq!(graph.cells[0].links, [1, 3, 2]);
        assert_eq!(graph.cells[3].links, [2, 0]);

        graph.remove_unused_cells();
        assert_eq!(graph.cells.len(), 3);
        assert_eq!(graph.cells[0].links, [2, 1]);
        assert_eq!(graph.cells[1].links, [2, 0]);
        assert_eq!(graph.cells[2].links, [1, 0]);
        assert_eq!(graph.cells[0].region_pairs, [[0, 2]]);
        assert_eq!(graph.cells[1].region_pairs, [[0, 2]]);
    }

    #[test]
    fn merge_keeps_duplicate_links_and_discards_removed_or_collapsed_pairs() {
        let mut graph = graph(&[
            (512, &[1, 2, 3]),
            (512, &[0, 2, 3]),
            (512, &[0, 1]),
            (512, &[0, 1]),
        ]);
        graph.cells[1].is_region = true;
        graph.cells[1].is_chokepoint = true;
        graph.cells[1].region_pairs = vec![[3, 2]];
        graph.cells[2].region_pairs = vec![[0, 1], [1, 0], [3, 1], [0, 3], [1, 3], [3, 0]];
        graph.merge_cells(1, 0, 2);

        assert_eq!(graph.cells[0].links, [1, 2, 2]);
        assert_eq!(graph.cells[1].links, [0]);
        assert_eq!(graph.cells[2].links, [0, 0]);
        assert!(!graph.cells[0].is_region);
        assert!(!graph.cells[0].is_chokepoint);
        assert!(graph.cells[0].region_pairs.is_empty());
        assert_eq!(
            graph.cells[1].region_pairs,
            [[2, 0], [0, 2], [0, 2], [2, 0]]
        );
    }

    #[test]
    fn merge_uses_inclusive_thresholds_and_retries_shifted_pairs() {
        let mut graph = graph(&[(1024, &[]), (512, &[]), (460, &[]), (500, &[])]);
        graph.cells[0].is_region = true;
        graph.cells[2].is_chokepoint = true;
        graph.cells[2].region_pairs = vec![[0, 1], [1, 3]];
        assert_eq!(graph.merge_direction(2, [0, 1]), Some((1, 0)));

        graph.cells[2].circle.radius -= 1;
        assert_eq!(graph.merge_direction(2, [0, 1]), None);
        graph.cells[2].circle.radius += 1;

        graph.cells[3].is_chokepoint = true;
        assert_eq!(graph.largest_unprocessed_choke(&[false; 4]), Some(3));
        assert_eq!(graph.merge_direction(2, [1, 3]), None);
        graph.cells[3].is_chokepoint = false;

        graph.merge_regions();
        assert_eq!(graph.cells.len(), 1);
        assert!(graph.cells[0].is_region);
        assert_eq!(graph.cells[0].circle.radius, 1024);
    }

    #[test]
    fn merge_equal_radii_prefers_first_choke_and_ordered_first_endpoint() {
        let mut graph = graph(&[(512, &[]), (512, &[]), (512, &[])]);
        graph.cells[0].is_chokepoint = true;
        graph.cells[0].region_pairs.push([1, 0]);
        graph.cells[2].is_chokepoint = true;
        graph.cells[2].region_pairs.push([2, 1]);
        assert_eq!(graph.largest_unprocessed_choke(&[false; 3]), Some(0));
        assert_eq!(
            graph.largest_unprocessed_choke(&[true, false, false]),
            Some(2)
        );
        assert_eq!(graph.merge_direction(0, [1, 0]), Some((0, 1)));

        graph.merge_regions();
        assert!(graph.cells.is_empty());
    }

    #[test]
    fn losing_a_pair_leaves_other_choke_flags_active_even_at_zero_radius() {
        let mut graph = graph(&[(0, &[]), (512, &[]), (512, &[])]);
        graph.cells[0].is_chokepoint = true;
        graph.cells[0].region_pairs.push([1, 2]);
        graph.cells[2].is_chokepoint = true;
        graph.cells[2].region_pairs.push([1, 2]);

        graph.merge_regions();
        assert_eq!(graph.cells.len(), 2);
        assert!(graph.cells[0].is_chokepoint);
        assert!(graph.cells[0].region_pairs.is_empty());
        assert_eq!(graph.largest_unprocessed_choke(&[false; 2]), Some(0));
    }
}
