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
        let mut incidences = Vec::new();
        for (mut face, circle) in faces {
            let Some(circle) = circle else {
                continue;
            };
            let index = graph.cells.len();
            graph.cells.push(Cell {
                circle,
                links: Vec::new(),
                is_region: false,
                is_chokepoint: false,
                region_pairs: Vec::new(),
            });
            face.sort_unstable();
            // A repeated vertex opens a zero-length edge to every earlier face
            // containing that vertex, including faces with no repeated vertices.
            for vertices in face.chunk_by(|a, b| a == b) {
                let vertex = vertices[0];
                incidences.push(([vertex, vertex], index, vertices.len() > 1));
            }
            let [a, b, c] = face;
            for [start, end] in [[a, b], [a, c], [b, c]] {
                // Whole axial coordinates have M = 3 exactly on the six unit edges.
                if start != end && start.distance(end) != 1 {
                    incidences.push(([start, end], index, true));
                }
            }
        }
        // Within each edge, the earlier faces precede the later ones.
        incidences.sort_unstable();
        incidences.dedup();
        for edge in incidences.chunk_by(|a, b| a.0 == b.0) {
            for (position, &(_, later, open)) in edge.iter().enumerate() {
                if open {
                    for &(_, earlier, _) in &edge[..position] {
                        graph.cells[earlier].links.push(later);
                        graph.cells[later].links.push(earlier);
                    }
                }
            }
        }
        for cell in &mut graph.cells {
            // Multiple edges can connect a pair. Keep links in accepted face order.
            cell.links.sort_unstable();
            cell.links.dedup();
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
    fn edge_incidence_matches_pairwise_links_for_raw_faces() {
        let vertices = [
            hex(0, 0),
            hex(1, 0),
            hex(0, -1),
            hex(2, 3),
            hex(i32::MIN, i32::MIN),
            hex(i32::MAX, i32::MAX),
        ];
        let mut faces = Vec::new();
        let mut accepted = Vec::new();
        for a in vertices {
            for b in vertices {
                for c in vertices {
                    let face = [a, b, c];
                    let index = faces.len() as i32;
                    let circle = (index % 7 != 0).then_some(Circle {
                        center: [index, -index],
                        radius: 512,
                    });
                    faces.push((face, circle));
                    if let Some(circle) = circle {
                        accepted.push((face, circle));
                    }
                }
            }
        }
        let actual = DualGraph::from_faces(faces);
        assert_eq!(actual.cells.len(), accepted.len());
        for (index, cell) in actual.cells.iter().enumerate() {
            assert_eq!(cell.circle, accepted[index].1);
            let expected: Vec<_> = (0..accepted.len())
                .filter(|&other| {
                    if other == index {
                        return false;
                    }
                    let earlier = accepted[index.min(other)].0;
                    let later = accepted[index.max(other)].0;
                    [(0, 1), (1, 2), (2, 0)].into_iter().any(|(a, b)| {
                        later[a].distance(later[b]) != 1
                            && earlier.contains(&later[a])
                            && earlier.contains(&later[b])
                    })
                })
                .collect();
            assert_eq!(cell.links, expected, "accepted face {index}");
        }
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
}
