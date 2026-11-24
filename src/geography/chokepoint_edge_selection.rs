//! Selects directed primal edges before the separate chokepoint raster pass.

use crate::hex::Hex;
use std::ops::{Add, Div, Mul, Neg, Sub};

/// Axial center coordinates in signed Q8 units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AxialQ8 {
    pub q: i32,
    pub r: i32,
}

impl AxialQ8 {
    fn transformed(self) -> (Q8, Q8) {
        let (q, r) = (Q8(self.q), Q8(self.r));
        (q + q + r, r)
    }
}

impl From<Hex> for AxialQ8 {
    fn from(plot: Hex) -> Self {
        Self {
            q: Q8::from_int(plot.q).0,
            r: Q8::from_int(plot.r).0,
        }
    }
}

type Edge = (Hex, Hex);

/// Emits the current directed edge after each endpoint pair with a selected edge.
pub(crate) fn select_edges(
    faces: &[[Hex; 3]],
    center: AxialQ8,
    is_region: bool,
    endpoint_pairs: &[(AxialQ8, AxialQ8)],
) -> Vec<Edge> {
    let Some(&[a, b, c]) = faces.iter().find(|&&face| contains(face, center)) else {
        return Vec::new();
    };
    let edges = [(a, b), (b, c), (c, a)];
    let mut selected = edges[0];
    let mut score = -1;
    let mut emitted = Vec::new();
    for &(first, second) in endpoint_pairs {
        for endpoint in [first, second] {
            if let Some(edge) = edges
                .into_iter()
                .find(|&edge| intersects(center, endpoint, edge))
            {
                let length = edge_score(edge);
                if length >= 2 && (score < 0 || length < score) {
                    (selected, score) = (edge, length);
                }
            }
            if (score < 0 || (is_region && endpoint == center))
                && let Some((edge, distance)) = nearest_edge(center, edges)
            {
                // The truncated line distance becomes the score for later rays.
                (selected, score) = (edge, distance.as_int());
            }
        }
        if score >= 0 {
            emitted.push(selected);
        }
    }
    emitted
}

fn plot_delta(a: Hex, b: Hex) -> Hex {
    Hex {
        q: b.q.wrapping_sub(a.q),
        r: b.r.wrapping_sub(a.r),
    }
}

fn contains([a, b, c]: [Hex; 3], p: AxialQ8) -> bool {
    let d = plot_delta(a, b);
    let e = plot_delta(a, c);
    let denominator = plot_cross(d, e);
    if denominator == Q8::ZERO {
        return false;
    }
    let u = (fixed_cross(p, e.into()) - plot_cross(a, e)) / denominator;
    let v = -((fixed_cross(p, d.into()) - plot_cross(a, d)) / denominator);
    u >= Q8::ZERO && v >= Q8::ZERO && u + v <= Q8::ONE
}

fn fixed_cross(a: AxialQ8, b: AxialQ8) -> Q8 {
    let (ax, ay) = a.transformed();
    let (bx, by) = b.transformed();
    ax * by - bx * ay
}

fn plot_cross(a: Hex, b: Hex) -> Q8 {
    let ax = transformed_plot_x(a);
    let bx = transformed_plot_x(b);
    Q8::from_float(ax * b.r as f32 - bx * a.r as f32)
}

fn transformed_plot_x(plot: Hex) -> f32 {
    plot.q.wrapping_mul(2).wrapping_add(plot.r) as f32
}

fn edge_score((a, b): Edge) -> i32 {
    let Hex { q, r } = plot_delta(a, b);
    let dq = Q8::from_int(q);
    let dr = Q8::from_int(r);
    let dx = dq + dr * Q8::HALF;
    (dx * dx + dr * dr * Q8::THREE_QUARTERS).as_int()
}

fn nearest_edge(p: AxialQ8, edges: [Edge; 3]) -> Option<(Edge, Q8)> {
    let mut minimum = Q8::from_int(-1);
    let mut nearest = None;
    for edge in edges {
        if let Some(distance) = line_distance_squared(p, edge)
            && (minimum < Q8::ZERO || distance < minimum)
        {
            minimum = distance;
            nearest = Some(edge);
        }
    }
    nearest.map(|edge| (edge, minimum))
}

fn line_distance_squared(p: AxialQ8, (a, b): Edge) -> Option<Q8> {
    let Hex { q, r } = plot_delta(a, b);
    let dx = Q8::from_float(q as f32 + 0.5 * r as f32);
    let dy = Q8::from_float(r as f32);
    let xp = Q8(p.q) + Q8(p.r) / Q8::from_int(2);
    let ax = a.q as f32 + 0.5 * a.r as f32;
    let bx = b.q as f32 + 0.5 * b.r as f32;
    let k =
        xp * dy - Q8(p.r) * dx - Q8::from_float(ax * b.r as f32) + Q8::from_float(bx * a.r as f32);
    let denominator = dx * dx + dy * dy * Q8::THREE_QUARTERS;
    (denominator != Q8::ZERO).then(|| k * k * Q8::THREE_QUARTERS / denominator)
}

fn orientation(a: AxialQ8, b: AxialQ8, c: AxialQ8) -> i32 {
    let (ax, ay) = a.transformed();
    let (bx, by) = b.transformed();
    let (cx, cy) = c.transformed();
    ((bx - ax) * (cy - by) - (cx - bx) * (by - ay)).0.signum()
}

fn intersects(start: AxialQ8, end: AxialQ8, (a, b): Edge) -> bool {
    let first_a = orientation(start, end, a.into());
    let first_b = orientation(start, end, b.into());
    let second_start = orientation(a.into(), b.into(), start);
    let second_end = orientation(a.into(), b.into(), end);
    (first_a * first_b < 0 && second_start * second_end < 0)
        || (first_a == 0 && plot_on_fixed_segment(a, start, end))
        || (first_b == 0 && plot_on_fixed_segment(b, start, end))
        || (second_start == 0 && fixed_on_plot_segment(start, a, b))
        || (second_end == 0 && fixed_on_plot_segment(end, a, b))
}

fn plot_on_fixed_segment(p: Hex, a: AxialQ8, b: AxialQ8) -> bool {
    let as_float_pair = |(x, y): (Q8, Q8)| (x.as_float(), y.as_float());
    let p_axial = (p.q as f32, p.r as f32);
    let a_axial = as_float_pair((Q8(a.q), Q8(a.r)));
    let b_row = Q8(b.r).as_float();
    // The second equality uses the end row for both coordinates.
    p_axial != a_axial
        && p_axial != (b_row, b_row)
        && in_bounds(
            (transformed_plot_x(p), p.r as f32),
            as_float_pair(a.transformed()),
            as_float_pair(b.transformed()),
        )
}

fn fixed_on_plot_segment(p: AxialQ8, a: Hex, b: Hex) -> bool {
    let a = AxialQ8::from(a);
    let b = AxialQ8::from(b);
    p != a
        && p != (AxialQ8 { q: b.r, r: b.r })
        && in_bounds(p.transformed(), a.transformed(), b.transformed())
}

fn in_bounds<T: Copy + PartialOrd>((px, py): (T, T), (ax, ay): (T, T), (bx, by): (T, T)) -> bool {
    let between = |p, a, b| (a <= p && p <= b) || (b <= p && p <= a);
    between(px, ax, bx) && between(py, ay, by)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Q8(i32);

impl Q8 {
    const ZERO: Self = Self(0);
    const HALF: Self = Self(128);
    const THREE_QUARTERS: Self = Self(192);
    const ONE: Self = Self(256);

    fn from_int(value: i32) -> Self {
        Self(value << 8)
    }

    fn from_float(value: f32) -> Self {
        let floor = value.floor();
        let whole = Self::from_int(floor as i32);
        let fraction = ((value - floor) * 256.0) as i32 & 0xff;
        Self(whole.0 | fraction)
    }

    fn as_int(self) -> i32 {
        self.0 >> 8
    }

    fn as_float(self) -> f32 {
        self.0 as f32 / 256.0
    }
}

impl Add for Q8 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self(self.0.wrapping_add(rhs.0))
    }
}

impl Sub for Q8 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self(self.0.wrapping_sub(rhs.0))
    }
}

impl Neg for Q8 {
    type Output = Self;

    fn neg(self) -> Self {
        Self(self.0.wrapping_neg())
    }
}

impl Mul for Q8 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        Self(((i64::from(self.0) * i64::from(rhs.0)) >> 8) as i32)
    }
}

impl Div for Q8 {
    type Output = Self;

    fn div(self, rhs: Self) -> Self {
        Self(((i64::from(self.0) << 8) / i64::from(rhs.0)) as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(q: i32, r: i32) -> Hex {
        Hex { q, r }
    }

    fn point(q: f32, r: f32) -> AxialQ8 {
        AxialQ8 {
            q: Q8::from_float(q).0,
            r: Q8::from_float(r).0,
        }
    }

    #[test]
    fn emits_once_per_pair_and_carries_the_best_score() {
        let [a, b, c] = [hex(0, 0), hex(4, 0), hex(0, 2)];
        let center = point(1.0, 0.5);
        let pairs = [
            (point(1.0, -1.0), point(3.0, 2.0)),
            (point(-1.0, 0.5), point(1.0, -1.0)),
            (point(1.0, -1.0), point(3.0, 2.0)),
        ];
        assert_eq!(
            select_edges(&[[a, b, c]], center, false, &pairs),
            [(b, c), (c, a), (c, a)]
        );

        let equal_b = hex(2, 0);
        let tied_pairs = [
            (point(1.0, -1.0), point(2.0, 2.0)),
            (point(-1.0, 0.5), point(2.0, 2.0)),
        ];
        assert_eq!(
            select_edges(&[[a, equal_b, c]], center, false, &tied_pairs),
            [(a, equal_b), (a, equal_b)]
        );
    }

    #[test]
    fn region_center_fallback_replaces_the_score_with_line_distance() {
        let [a, b, c] = [hex(0, 0), hex(4, 0), hex(0, 2)];
        let center = point(1.0, 0.5);
        let pairs = [
            (point(1.0, -1.0), point(3.0, 2.0)),
            (center, point(-1.0, 0.5)),
        ];
        assert_eq!(
            select_edges(&[[a, b, c]], center, true, &pairs),
            [(b, c), (a, b)]
        );
        assert_eq!(
            select_edges(&[[a, b, c]], center, false, &pairs),
            [(b, c), (c, a)]
        );
        assert_eq!(
            [(a, b), (b, c), (c, a)].map(|edge| line_distance_squared(center, edge).unwrap().0),
            [48, 256, 192]
        );
    }

    #[test]
    fn fallback_keeps_the_first_edge_at_equal_raw_distance() {
        let [a, b, c] = [hex(0, 0), hex(2, 0), hex(0, 2)];
        let center = point(0.5, 0.5);
        let inside = point(0.75, 0.5);
        assert_eq!(
            select_edges(&[[a, b, c]], center, false, &[(inside, inside)]),
            [(a, b)]
        );
        assert_eq!(
            select_edges(&[[c, a, b]], center, false, &[(inside, inside)]),
            [(c, a)]
        );
    }

    #[test]
    fn a_negative_wrapped_fallback_distance_leaves_the_next_edge_eligible() {
        let [a, b, c] = [hex(0, 0), hex(100, 0), hex(0, 100)];
        let center = point(10.0, 30.0);
        assert!(line_distance_squared(center, (a, b)).unwrap() < Q8::ZERO);
        assert_eq!(
            select_edges(&[[a, b, c]], center, false, &[(center, center)]),
            [(c, a)]
        );
    }

    #[test]
    fn fallback_truncates_a_negative_odd_center_row_toward_zero() {
        let center = AxialQ8 { q: 256, r: -1 };
        let distance = line_distance_squared(center, (hex(0, 0), hex(0, 2))).unwrap();
        assert_eq!(distance.0, 192);
    }

    #[test]
    fn an_ineligible_first_hit_stops_the_ray_edge_search() {
        let [a, b, c] = [hex(0, 0), hex(1, 0), hex(3, 3)];
        let center = point(1.25, 1.0);
        let pair = (point(0.0, 1.0), point(1.0, 0.0));
        assert_eq!(select_edges(&[[a, b, c]], center, false, &[pair]), [(c, a)]);
    }

    #[test]
    fn uses_the_first_inclusive_face_and_skips_uncontained_centers() {
        let [a, b, c, d] = [hex(0, 0), hex(4, 0), hex(0, 4), hex(0, -4)];
        let center = point(2.0, 0.0);
        let pairs = [(center, center)];
        assert_eq!(
            select_edges(&[[a, b, c], [b, a, d]], center, true, &pairs),
            [(a, b)]
        );
        assert_eq!(
            select_edges(&[[b, a, d], [a, b, c]], center, true, &pairs),
            [(b, a)]
        );
        assert!(select_edges(&[[a, b, c]], point(-1.0, -1.0), false, &pairs).is_empty());
        assert!(select_edges(&[[a, b, c]], center, false, &[]).is_empty());
        assert!(contains([a, b, c], point(-1.0 / 256.0, 1.0)));
    }

    #[test]
    fn mixed_collinear_bounds_apply_the_directed_endpoint_quirk() {
        let edge = (hex(0, 0), hex(2, 0));
        assert!(!intersects(point(0.0, 0.0), point(0.0, 1.0), edge));
        assert!(intersects(point(2.0, 0.0), point(2.0, 1.0), edge));
        assert!(!intersects(
            point(1.0, 1.0),
            point(1.0, 2.0),
            (hex(0, 1), hex(4, 1))
        ));
        let fixed_start = point(0.0, 1.0);
        let fixed_end = point(4.0, 1.0);
        assert!(!plot_on_fixed_segment(hex(1, 1), fixed_start, fixed_end));
        assert!(plot_on_fixed_segment(hex(4, 1), fixed_start, fixed_end));
    }
}
