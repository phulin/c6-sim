use crate::hex::Hex;
use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Circumcircle {
    /// Raw Q8 axial coordinates in (q, r) order.
    pub center: [i32; 2],
    /// Raw Q8 radius. The fallback calculation preserves its sign.
    pub radius: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Q8(i32);

impl Q8 {
    const HALF: Self = Self(128);
    const TWO: Self = Self(512);
    const THREE: Self = Self(768);

    fn from_float(value: f32) -> Self {
        let whole = value.floor();
        let fraction = ((value - whole) * 256.0) as i32;
        Self(((whole as i32) << 8) | (fraction & 255))
    }

    fn as_float(self) -> f32 {
        (self.0 >> 8) as f32 + (self.0 & 255) as f32 / 256.0
    }

    fn checked_div(self, rhs: Self) -> Option<Self> {
        (i64::from(self.0) << 8)
            .checked_div(i64::from(rhs.0))
            .map(|raw| Self(raw as i32))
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

impl Mul for Q8 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        Self(((i64::from(self.0) * i64::from(rhs.0)) >> 8) as i32)
    }
}

/// Calculate the standard-map circumcircle for an ordered Chokepoint mesh face.
pub(crate) fn circumcircle(vertices: [Hex; 3]) -> Option<Circumcircle> {
    let x = vertices.map(|point| Q8::from_float(horizontal(point)));
    let y = vertices.map(|point| Q8::from_float(1.5 * point.r as f32));
    let z = vertices.map(|point| Q8::from_float(magnitude_squared(point)));
    let determinant = det(x, y);
    let u = (det(z, y) * Q8::HALF).checked_div(determinant)?;
    let v = (det(x, z) * Q8::HALF).checked_div(determinant)?;

    // The mixed determinant sums in single precision after taking the Q8 minors.
    let mut mixed = 0.0;
    for (i, j, k) in [(0, 1, 2), (1, 2, 0), (2, 0, 1)] {
        mixed += x[i].as_float() * (y[j] * z[k] - y[k] * z[j]).as_float();
    }
    let center_squared = (u * u).checked_div(Q8::THREE)? + v * v;
    let radius_squared = Q8::from_float(mixed).checked_div(determinant)? + center_squared;
    let radius = if radius_squared.0 >= 0 {
        Q8::from_float(radius_squared.as_float().sqrt())
    } else {
        fallback_radius(vertices)?
    };

    Some(Circumcircle {
        center: [
            (u - v).checked_div(Q8::THREE)?.0,
            (v * Q8::TWO).checked_div(Q8::THREE)?.0,
        ],
        radius: radius.0,
    })
}

fn det(a: [Q8; 3], b: [Q8; 3]) -> Q8 {
    a[0] * b[1] - a[0] * b[2] + a[1] * b[2] - a[1] * b[0] + a[2] * b[0] - a[2] * b[1]
}

fn horizontal(point: Hex) -> f32 {
    point.q as f32 + 0.5 * point.r as f32
}

fn magnitude_squared(point: Hex) -> f32 {
    let h = horizontal(point);
    let r = point.r as f32;
    (3.0 * h) * h + (2.25 * r) * r
}

fn difference(end: Hex, start: Hex) -> Hex {
    Hex {
        q: end.q.wrapping_sub(start.q),
        r: end.r.wrapping_sub(start.r),
    }
}

fn length(side: Hex) -> Q8 {
    Q8::from_float(magnitude_squared(side).sqrt())
}

fn fallback_radius([a, b, c]: [Hex; 3]) -> Option<Q8> {
    const AREA_SCALE: f32 = f32::from_bits(0x402646e1);

    let ab = difference(b, a);
    let bc = difference(c, b);
    let ca = difference(a, c);
    let area =
        Q8::from_float((horizontal(bc) * ca.r as f32 - horizontal(ca) * bc.r as f32) * AREA_SCALE);
    let sine = area.checked_div(length(bc) * length(ca))?;
    length(ab).checked_div(sine * Q8::TWO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_point_conversion_rounds_down_to_the_raw_fraction() {
        assert_eq!(Q8::from_float(1.1), Q8(281));
        assert_eq!(Q8::from_float(-1.1), Q8(-282));
        assert_eq!(Q8(-257).as_float(), -1.00390625);
    }

    #[test]
    fn fixed_point_operations_preserve_rounding_and_wrap() {
        assert_eq!(Q8(i32::MAX) + Q8(1), Q8(i32::MIN));
        assert_eq!(Q8(i32::MIN) - Q8(1), Q8(i32::MAX));
        assert_eq!(Q8(-1) * Q8::HALF, Q8(-1));
        assert_eq!(Q8(i32::MAX) * Q8::TWO, Q8(-2));
        assert_eq!(Q8(-1).checked_div(Q8::THREE), Some(Q8(0)));
        assert_eq!(Q8(i32::MAX).checked_div(Q8::HALF), Some(Q8(-2)));
        assert_eq!(Q8(1).checked_div(Q8(0)), None);
    }

    #[test]
    fn stock_faces_have_exact_raw_circumcircles() {
        let samples = [
            ([(0, 0), (1, 0), (0, 1)], Some(([85, 85], 256))),
            ([(5, 7), (6, 7), (5, 8)], Some(([1365, 1877], 256))),
            ([(0, 0), (-1, 0), (0, 1)], Some(([-256, 256], 443))),
            ([(0, 0), (1, 1), (2, 2)], None),
            (
                [(0, 0), (23, 2), (11, 1)],
                Some(([335872, -591616], 1365632)),
            ),
            ([(0, 0), (11, 1), (23, 2)], None),
            (
                [(0, 0), (13, 2), (27, 4)],
                Some(([321536, -526592], -800512)),
            ),
        ];
        for (face, expected) in samples {
            assert_eq!(
                circumcircle(face.map(|(q, r)| Hex { q, r })),
                expected.map(|(center, radius)| Circumcircle { center, radius }),
                "face {face:?}"
            );
        }
    }
}
