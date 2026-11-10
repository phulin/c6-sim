use crate::ids::PlotId;
use serde::{Deserialize, Serialize};
/// Axial coordinates. Board storage uses odd-row horizontal offset coordinates.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Hex {
    pub q: i32,
    pub r: i32,
}
impl Hex {
    pub const DIRECTIONS: [Self; 6] = [
        Self { q: 1, r: 0 },
        Self { q: 1, r: -1 },
        Self { q: 0, r: -1 },
        Self { q: -1, r: 0 },
        Self { q: -1, r: 1 },
        Self { q: 0, r: 1 },
    ];
    pub fn distance(self, other: Self) -> u32 {
        let dq = i64::from(self.q) - i64::from(other.q);
        let dr = i64::from(self.r) - i64::from(other.r);
        ((dq.abs() + dr.abs() + (dq + dr).abs()) / 2) as u32
    }
    pub fn neighbor(self, direction: usize) -> Self {
        let d = Self::DIRECTIONS[direction % 6];
        Self {
            q: self.q + d.q,
            r: self.r + d.r,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Board {
    pub width: u32,
    pub height: u32,
    pub wrap_x: bool,
    pub plots: Vec<crate::model::Plot>,
    pub river_edges: std::collections::BTreeSet<(PlotId, PlotId)>,
}
impl Board {
    pub fn new(width: u32, height: u32, wrap_x: bool, plot: crate::model::Plot) -> Self {
        assert!(width > 0 && height > 0 && width <= i32::MAX as u32 && height <= i32::MAX as u32);
        let len = (width as usize)
            .checked_mul(height as usize)
            .expect("board size overflow");
        assert!(len <= u32::MAX as usize);
        Self {
            width,
            height,
            wrap_x,
            plots: vec![plot; len],
            river_edges: Default::default(),
        }
    }
    pub fn id_at(&self, hex: Hex) -> Option<PlotId> {
        if hex.r < 0 || hex.r >= self.height as i32 {
            return None;
        }
        let mut col = hex.q + (hex.r - (hex.r & 1)) / 2;
        if self.wrap_x {
            col = col.rem_euclid(self.width as i32);
        }
        if col < 0 || col >= self.width as i32 {
            None
        } else {
            Some(PlotId(hex.r as u32 * self.width + col as u32))
        }
    }
    pub fn hex(&self, id: PlotId) -> Option<Hex> {
        if id.0 as usize >= self.plots.len() {
            return None;
        }
        let r = (id.0 / self.width) as i32;
        Some(Hex {
            q: (id.0 % self.width) as i32 - (r - (r & 1)) / 2,
            r,
        })
    }
    pub fn get(&self, id: PlotId) -> Option<&crate::model::Plot> {
        self.plots.get(id.0 as usize)
    }
    pub fn get_mut(&mut self, id: PlotId) -> Option<&mut crate::model::Plot> {
        self.plots.get_mut(id.0 as usize)
    }
    pub fn neighbors(&self, id: PlotId) -> Vec<PlotId> {
        let Some(h) = self.hex(id) else { return vec![] };
        let mut out = Vec::with_capacity(6);
        for d in 0..6 {
            if let Some(n) = self.id_at(h.neighbor(d))
                && n != id
                && !out.contains(&n)
            {
                out.push(n);
            }
        }
        out
    }
    pub fn distance(&self, a: PlotId, b: PlotId) -> Option<u32> {
        let a = self.hex(a)?;
        let b = self.hex(b)?;
        let mut distance = a.distance(b);
        if self.wrap_x {
            for shift in [-i64::from(self.width), i64::from(self.width)] {
                let dq = i64::from(a.q) - i64::from(b.q) - shift;
                let dr = i64::from(a.r) - i64::from(b.r);
                distance = distance.min(((dq.abs() + dr.abs() + (dq + dr).abs()) / 2) as u32);
            }
        }
        Some(distance)
    }
    /// Set a river on a shared edge. Returns false for invalid/nonadjacent IDs.
    /// The plot river flags are a derived freshwater convenience maintained here.
    pub fn set_river(&mut self, a: PlotId, b: PlotId, present: bool) -> bool {
        if !self.neighbors(a).contains(&b) {
            return false;
        }
        let edge = if a < b { (a, b) } else { (b, a) };
        if present {
            self.river_edges.insert(edge);
        } else {
            self.river_edges.remove(&edge);
        }
        for id in [a, b] {
            let river = self.has_river(id);
            self.plots[id.0 as usize].river = river;
        }
        true
    }
    pub fn is_river_crossing(&self, a: PlotId, b: PlotId) -> bool {
        self.river_edges
            .contains(&if a < b { (a, b) } else { (b, a) })
    }
    pub fn has_river(&self, id: PlotId) -> bool {
        self.river_edges.iter().any(|&(a, b)| a == id || b == id)
    }
    pub fn ids(&self) -> impl Iterator<Item = PlotId> + '_ {
        (0..self.plots.len()).map(|n| PlotId(n as u32))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn river_edges_and_tiny_wrapping() {
        let mut b = Board::new(2, 2, true, crate::model::Plot::default());
        assert!(b.set_river(PlotId(0), PlotId(1), true));
        assert!(b.is_river_crossing(PlotId(1), PlotId(0)));
        assert!(b.get(PlotId(0)).unwrap().river);
        assert!(!b.set_river(PlotId(0), PlotId(20), true));
        assert!(b.set_river(PlotId(0), PlotId(1), false));
        assert!(!b.has_river(PlotId(0)));
        assert!(!b.get(PlotId(1)).unwrap().river);
        for p in b.ids() {
            let n = b.neighbors(p);
            let mut unique = n.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(n.len(), unique.len());
        }
    }
    #[test]
    fn topology() {
        let b = Board::new(5, 4, true, crate::model::Plot::default());
        for p in b.ids() {
            assert_eq!(b.id_at(b.hex(p).unwrap()), Some(p));
            for n in b.neighbors(p) {
                assert!(b.neighbors(n).contains(&p));
                assert_eq!(b.distance(p, n), Some(1));
            }
        }
        assert_eq!(b.distance(PlotId(0), PlotId(4)), Some(1));
    }
}
