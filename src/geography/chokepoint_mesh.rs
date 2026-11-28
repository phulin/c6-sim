//! Ordered triangulation of the terrain obstacles used to find stock chokepoints.

use std::ops::Range;

use crate::{
    hex::{Hex, HexGeometry},
    ids::PlotId,
};

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Mesh {
    #[cfg(test)]
    pub(super) edges: Vec<[Hex; 2]>,
    pub(super) faces: Vec<[Hex; 3]>,
}

pub(super) fn build(geometry: HexGeometry, mut obstacle: impl FnMut(PlotId) -> bool) -> Mesh {
    let mut vertices: Vec<_> = (0..geometry.plot_count() as u32)
        .map(PlotId)
        .filter(|&plot| obstacle(plot))
        .map(|plot| geometry.hex(plot).unwrap())
        .collect();
    // The even and odd rows of one offset column have distinct planar x coordinates.
    vertices.sort_by_key(|hex| (hex.q + hex.r / 2, hex.r & 1, hex.r));
    Builder::new(vertices).build()
}

type Vertex = usize;
type EdgeId = usize;
type Face = [EdgeId; 3];

#[derive(Clone, Copy)]
struct Edge {
    ends: [Vertex; 2],
    active: bool,
}

struct Segment {
    vertices: Range<Vertex>,
    edges: Vec<EdgeId>,
    faces: Vec<Face>,
}

#[derive(Clone, Copy)]
struct Candidate {
    vertex: Vertex,
    edge: EdgeId,
    score: f32,
}

impl Candidate {
    fn ranks_before(self, other: Self) -> bool {
        self.score > other.score || (self.score == other.score && self.vertex < other.vertex)
    }
}

struct Builder {
    vertices: Vec<Hex>,
    edges: Vec<Edge>,
    incident_edges: Vec<Vec<EdgeId>>,
}

impl Builder {
    fn new(vertices: Vec<Hex>) -> Self {
        Self {
            incident_edges: vec![Vec::new(); vertices.len()],
            vertices,
            edges: Vec::new(),
        }
    }

    fn add_edge(&mut self, a: Vertex, b: Vertex) -> EdgeId {
        let id = self.edges.len();
        self.edges.push(Edge {
            ends: [a, b],
            active: true,
        });
        self.incident_edges[a].push(id);
        self.incident_edges[b].push(id);
        id
    }

    fn seed(&mut self, vertices: Range<Vertex>) -> Segment {
        let [a, b, c] = [vertices.start, vertices.start + 1, vertices.start + 2];
        let mut edges = Vec::new();
        let mut faces = Vec::new();
        if vertices.len() >= 2 {
            edges.push(self.add_edge(a, b));
        }
        if vertices.len() == 3 {
            if orientation(self.vertices[a], self.vertices[b], self.vertices[c]) != 0 {
                edges.push(self.add_edge(c, a));
            }
            edges.push(self.add_edge(b, c));
            if edges.len() == 3 {
                faces.push([edges[0], edges[1], edges[2]]);
            }
        }
        Segment {
            vertices,
            edges,
            faces,
        }
    }

    fn build(mut self) -> Mesh {
        let count = self.vertices.len();
        let mut segments = Vec::new();
        let mut start = 0;
        if count >= 4 && count % 3 == 1 {
            segments.push(self.seed(0..2));
            start = 2;
        }
        while start < count {
            let end = (start + 3).min(count);
            segments.push(self.seed(start..end));
            start = end;
        }
        while segments.len() > 1 {
            let mut children = segments.into_iter();
            segments = Vec::with_capacity(children.len().div_ceil(2));
            while let Some(left) = children.next() {
                segments.push(match children.next() {
                    Some(right) => self.merge(left, right),
                    None => left,
                });
            }
        }
        let Some(segment) = segments.pop() else {
            return Mesh::default();
        };
        Mesh {
            #[cfg(test)]
            edges: segment
                .edges
                .into_iter()
                .map(|edge| self.edge_coordinates(edge))
                .collect(),
            faces: segment
                .faces
                .into_iter()
                .map(|face| self.face_coordinates(face))
                .filter(|&face| !is_tiny(face))
                .collect(),
        }
    }

    fn merge(&mut self, mut left: Segment, mut right: Segment) -> Segment {
        let mut bridges = Vec::new();
        let mut faces = Vec::new();
        if let Some([mut l, mut r]) = self.initial_bridge(&left, &right) {
            let mut old_bridge = self.add_edge(l, r);
            bridges.push(old_bridge);
            loop {
                let right_candidate = self.candidate(&right.vertices, r, l, r);
                let left_candidate = self.candidate(&left.vertices, l, l, r);
                let advance_left = match (left_candidate, right_candidate) {
                    (Some(left), Some(right)) => in_circle(
                        self.vertices[l],
                        self.vertices[r],
                        self.vertices[right.vertex],
                        self.vertices[left.vertex],
                    ),
                    (Some(_), None) => true,
                    (None, Some(_)) => false,
                    (None, None) => break,
                };
                let new_bridge = if advance_left {
                    let candidate = left_candidate.unwrap();
                    l = candidate.vertex;
                    let bridge = self.add_edge(l, r);
                    faces.push([candidate.edge, old_bridge, bridge]);
                    bridge
                } else {
                    let candidate = right_candidate.unwrap();
                    r = candidate.vertex;
                    let bridge = self.add_edge(l, r);
                    faces.push([candidate.edge, bridge, old_bridge]);
                    bridge
                };
                bridges.push(new_bridge);
                old_bridge = new_bridge;
            }
        }

        // Each face follows the lifetime of all three of its edges.
        self.retain_active(&mut left);
        self.retain_active(&mut right);
        faces.retain(|face| self.face_is_active(face));
        left.vertices.end = right.vertices.end;
        left.edges.extend(bridges);
        left.edges.extend(right.edges);
        left.faces.extend(faces);
        left.faces.extend(right.faces);
        left
    }

    fn retain_active(&self, segment: &mut Segment) {
        segment.edges.retain(|&edge| self.edges[edge].active);
        segment.faces.retain(|face| self.face_is_active(face));
    }

    fn face_is_active(&self, face: &Face) -> bool {
        face.iter().all(|&edge| self.edges[edge].active)
    }

    fn initial_bridge(&self, left: &Segment, right: &Segment) -> Option<[Vertex; 2]> {
        let coordinate_key = |vertex: Vertex| {
            let hex = self.vertices[vertex];
            (hex.r, hex.q)
        };
        let traversal = |segment: &Segment| {
            let mut vertices: Vec<_> = segment.vertices.clone().collect();
            vertices.sort_by_key(|&vertex| coordinate_key(vertex));
            vertices
        };
        let left_vertices = traversal(left);
        let right_vertices = traversal(right);
        // Only edges with overlapping row ranges can intersect a bridge.
        // Index the lower endpoints once for all the bridges tried by this merge.
        let mut edges_by_row: Vec<_> = left
            .edges
            .iter()
            .chain(&right.edges)
            .map(|&edge| {
                let ends @ [a, b] = self.edge_coordinates(edge);
                (a.r.min(b.r), a.r.max(b.r), ends)
            })
            .collect();
        edges_by_row.sort_unstable_by_key(|edge| edge.0);
        let mut left_index = 0;
        let mut right_index = 0;
        loop {
            let l = left_vertices[left_index];
            let r = right_vertices[right_index];
            let bridge @ [a, b] = [self.vertices[l], self.vertices[r]];
            let (low, high) = (a.r.min(b.r), a.r.max(b.r));
            let end = edges_by_row.partition_point(|edge| edge.0 <= high);
            if !edges_by_row[..end]
                .iter()
                .any(|&(_, edge_high, edge)| edge_high >= low && crosses(bridge, edge))
            {
                return Some([l, r]);
            }
            match (
                left_vertices.get(left_index + 1),
                right_vertices.get(right_index + 1),
            ) {
                (Some(&next_left), Some(&next_right))
                    if coordinate_key(next_left) < coordinate_key(next_right) =>
                {
                    left_index += 1;
                }
                (_, Some(_)) => right_index += 1,
                (Some(_), None) => left_index += 1,
                (None, None) => return None,
            }
        }
    }

    fn candidate(
        &mut self,
        side: &Range<Vertex>,
        endpoint: Vertex,
        left: Vertex,
        right: Vertex,
    ) -> Option<Candidate> {
        let l = self.vertices[left];
        let r = self.vertices[right];
        let bridge = difference(l, r);
        loop {
            let mut best = None;
            let mut second = None;
            for &edge in &self.incident_edges[endpoint] {
                let Edge {
                    ends: [a, b],
                    active,
                } = self.edges[edge];
                let vertex = if a == endpoint { b } else { a };
                if !active
                    || !side.contains(&vertex)
                    || orientation(l, r, self.vertices[vertex]) <= 0
                {
                    continue;
                }
                let direction = if endpoint == left {
                    difference(l, self.vertices[vertex])
                } else {
                    difference(self.vertices[vertex], r)
                };
                let candidate = Candidate {
                    vertex,
                    edge,
                    score: direction_score(bridge, direction),
                };
                if best.is_none_or(|other| candidate.ranks_before(other)) {
                    second = best;
                    best = Some(candidate);
                } else if second.is_none_or(|other| candidate.ranks_before(other)) {
                    second = Some(candidate);
                }
            }
            let best = best?;
            if !second.is_some_and(|second| {
                in_circle(
                    l,
                    r,
                    self.vertices[best.vertex],
                    self.vertices[second.vertex],
                )
            }) {
                return Some(best);
            }
            self.edges[best.edge].active = false;
        }
    }

    fn edge_coordinates(&self, edge: EdgeId) -> [Hex; 2] {
        self.edges[edge].ends.map(|vertex| self.vertices[vertex])
    }

    fn face_coordinates(&self, [first, second, _]: Face) -> [Hex; 3] {
        let [a, b] = self.edges[first].ends;
        let [u, v] = self.edges[second].ends;
        let c = if u == a || u == b { v } else { u };
        [a, b, c].map(|vertex| self.vertices[vertex])
    }
}

fn orientation(a: Hex, b: Hex, c: Hex) -> i64 {
    let ab_q = i64::from(b.q) - i64::from(a.q);
    let ab_r = i64::from(b.r) - i64::from(a.r);
    let ac_q = i64::from(c.q) - i64::from(a.q);
    let ac_r = i64::from(c.r) - i64::from(a.r);
    ab_q * ac_r - ab_r * ac_q
}

fn crosses([a, b]: [Hex; 2], [c, d]: [Hex; 2]) -> bool {
    let c_side = orientation(a, b, c);
    let d_side = orientation(a, b, d);
    let a_side = orientation(c, d, a);
    let b_side = orientation(c, d, b);
    let inside = |a: Hex, b: Hex, point: Hex| a.min(b) < point && point < a.max(b);
    (c_side.signum() * d_side.signum() < 0 && a_side.signum() * b_side.signum() < 0)
        || (c_side == 0 && inside(a, b, c))
        || (d_side == 0 && inside(a, b, d))
        || (a_side == 0 && inside(c, d, a))
        || (b_side == 0 && inside(c, d, b))
}

fn difference(a: Hex, b: Hex) -> [f32; 2] {
    [(a.q - b.q) as f32, (a.r - b.r) as f32]
}

fn horizontal(q: f32, r: f32) -> f32 {
    q + 0.5 * r
}

fn metric(q: f32, r: f32) -> f32 {
    let x = horizontal(q, r);
    (2.25 * r) * r + (3.0 * x) * x
}

fn direction_score([uq, ur]: [f32; 2], [vq, vr]: [f32; 2]) -> f32 {
    let dot = (2.25 * ur) * vr + (3.0 * horizontal(uq, ur)) * horizontal(vq, vr);
    dot / metric(vq, vr).sqrt()
}

fn in_circle(a: Hex, b: Hex, c: Hex, test: Hex) -> bool {
    let row = |hex: Hex| {
        let q = i64::from(hex.q);
        let r = i64::from(hex.r);
        (2 * q + r, r, metric(q as f32, r as f32))
    };
    let (tx, ty, tz) = row(test);
    let difference = |hex| {
        let (x, y, z) = row(hex);
        (x - tx, y - ty, z - tz)
    };
    let (ax, ay, az) = difference(a);
    let (bx, by, bz) = difference(b);
    let (cx, cy, cz) = difference(c);
    // Keep the stock determinant term order and integer products before conversion.
    let positive = (ax * by) as f32 * cz + (bx * cy) as f32 * az + (cx * ay) as f32 * bz;
    let determinant = positive - (ax as f32 * bz) * cy as f32;
    let determinant = determinant - (bx as f32 * cz) * ay as f32;
    let determinant = determinant - (cx as f32 * az) * by as f32;
    determinant > 0.0
}

fn is_tiny([a, b, c]: [Hex; 3]) -> bool {
    let length = |a: Hex, b: Hex| {
        let [q, r] = difference(a, b);
        metric(q, r)
    };
    let mut lengths = [length(a, b), length(b, c), length(c, a)];
    lengths.sort_by(f32::total_cmp);
    let near = |a: f32, b: f32| (a - b).abs() < 0.001;
    near(lengths[0], 3.0)
        && near(lengths[1], 3.0)
        && (near(lengths[2], 3.0) || near(lengths[2], 9.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn point(q: i32, r: i32) -> Hex {
        Hex { q, r }
    }

    #[test]
    fn seeds_follow_offset_column_even_rows_then_odd_rows() {
        let geometry = HexGeometry::new(4, 5, true).unwrap();
        let mesh = build(geometry, |plot| [1, 5, 9].contains(&plot.0));
        let [a, b, c] = [point(1, 0), point(0, 2), point(1, 1)];
        assert_eq!(mesh.edges, [[a, b], [c, a], [b, c]]);
        assert!(mesh.faces.is_empty());

        let [a, b, c] = [point(1, 0), point(0, 2), point(0, 3)];
        assert_eq!(Builder::new(vec![a, b, c]).build().faces, [[a, b, c]]);
        assert_eq!(build(geometry, |_| false), Mesh::default());
        assert_eq!(build(geometry, |plot| plot == PlotId(19)), Mesh::default());
    }

    #[test]
    fn cocircular_rectangle_uses_two_pair_seeds_and_advances_right_first() {
        let [a, b, c, d] = [point(0, 0), point(-1, 2), point(3, 0), point(2, 2)];
        let mesh = Builder::new(vec![a, b, c, d]).build();
        assert_eq!(mesh.edges, [[a, b], [a, c], [a, d], [b, d], [c, d]]);
        assert_eq!(mesh.faces, [[c, d, a], [a, b, d]]);
    }

    #[test]
    fn incircle_preserves_the_stock_rounding_of_cocircular_points() {
        // These points are exactly cocircular in the axial metric. The stock evaluation
        // rounds the expanded determinant to 2.0 for this order.
        assert!(in_circle(
            point(4, 0),
            point(70, 64),
            point(69, 65),
            point(-28, 65),
        ));
    }

    #[test]
    fn collinear_points_form_an_ordered_chain() {
        let vertices: Vec<_> = (0..6).map(|q| point(q, 0)).collect();
        let mesh = Builder::new(vertices.clone()).build();
        let expected: Vec<_> = vertices.windows(2).map(|pair| [pair[0], pair[1]]).collect();
        assert_eq!(mesh.edges, expected);
        assert!(mesh.faces.is_empty());
    }

    #[test]
    fn rejects_proper_crossings_and_interior_contacts_but_allows_shared_endpoints() {
        let bridge = [point(0, 0), point(4, 0)];
        assert!(crosses(bridge, [point(2, -1), point(2, 2)]));
        assert!(crosses(bridge, [point(2, 0), point(2, 2)]));
        assert!(crosses(bridge, [point(4, 0), point(2, 0)]));
        assert!(!crosses(bridge, [point(4, 0), point(4, 2)]));
        assert!(!crosses(bridge, [point(4, 0), point(6, 0)]));
    }

    #[test]
    fn merge_starts_with_the_first_visible_bridge_and_preserves_face_order() {
        let [a, b, c, d, e, f] = [
            point(4, 7),
            point(3, 9),
            point(5, 6),
            point(4, 8),
            point(8, 1),
            point(7, 3),
        ];
        let mut builder = Builder::new(vec![a, b, c, d, e, f]);
        let left = builder.seed(0..3);
        let right = builder.seed(3..6);
        assert_eq!(builder.initial_bridge(&left, &right), Some([2, 4]));
        let merged = builder.merge(left, right);
        let faces: Vec<_> = merged
            .faces
            .iter()
            .map(|&face| builder.face_coordinates(face))
            .collect();
        assert_eq!(faces, [[e, f, c], [f, d, c], [c, a, d], [a, b, d]]);
        let edges: Vec<_> = merged
            .edges
            .iter()
            .map(|&edge| builder.edge_coordinates(edge))
            .collect();
        assert_eq!(
            edges,
            [
                [a, b],
                [c, a],
                [c, e],
                [c, f],
                [c, d],
                [a, d],
                [b, d],
                [f, d],
                [e, f]
            ]
        );
    }

    #[test]
    fn prunes_both_tiny_face_shapes_without_removing_their_edges() {
        let a = point(0, 0);
        let b = point(1, 0);
        for c in [point(0, 1), point(-1, 1)] {
            let mesh = Builder::new(vec![a, b, c]).build();
            assert_eq!(mesh.edges, [[a, b], [c, a], [b, c]]);
            assert!(mesh.faces.is_empty());
        }
        assert!(!is_tiny([a, b, point(0, 2)]));
    }
}
