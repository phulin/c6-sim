use crate::ids::{PlotId, RiverId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

pub(crate) type RiverEdge = (PlotId, PlotId);

pub(crate) fn river_edge(a: PlotId, b: PlotId) -> RiverEdge {
    (a.min(b), a.max(b))
}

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
/// Immutable board topology without terrain, ownership or other plot state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HexGeometry {
    width: u32,
    height: u32,
    wrap_x: bool,
}
impl HexGeometry {
    pub fn new(width: u32, height: u32, wrap_x: bool) -> Option<Self> {
        if width == 0
            || height == 0
            || width > i32::MAX as u32
            || height > i32::MAX as u32
            || u64::from(width) * u64::from(height) > u64::from(u32::MAX)
        {
            return None;
        }
        Some(Self {
            width,
            height,
            wrap_x,
        })
    }
    pub(crate) fn plot_count(&self) -> usize {
        self.width as usize * self.height as usize
    }
    pub fn id_at(&self, hex: Hex) -> Option<PlotId> {
        if hex.r < 0 || hex.r >= self.height as i32 {
            return None;
        }
        let width = self.width as i32;
        let col = hex.q + (hex.r - (hex.r & 1)) / 2;
        let col = if (0..width).contains(&col) {
            col
        } else if self.wrap_x {
            col.rem_euclid(width)
        } else {
            return None;
        };
        Some(PlotId(hex.r as u32 * self.width + col as u32))
    }
    pub fn hex(&self, id: PlotId) -> Option<Hex> {
        if u64::from(id.0) >= u64::from(self.width) * u64::from(self.height) {
            return None;
        }
        let r = (id.0 / self.width) as i32;
        Some(Hex {
            q: (id.0 % self.width) as i32 - (r - (r & 1)) / 2,
            r,
        })
    }
    /// Direction order is preserved, with wrapped duplicates and the origin omitted.
    pub fn neighbors(&self, id: PlotId) -> Vec<PlotId> {
        let mut out = [PlotId(0); 6];
        self.neighbors_into(id, &mut out).to_vec()
    }
    pub(crate) fn neighbors_into<'a>(&self, id: PlotId, out: &'a mut [PlotId; 6]) -> &'a [PlotId] {
        if id.0 >= self.width * self.height {
            return &[];
        }
        let width = self.width as i32;
        let height = self.height as i32;
        let column = (id.0 % self.width) as i32;
        let row = (id.0 / self.width) as i32;
        let east_diagonal = row & 1;
        let west_diagonal = east_diagonal - 1;
        let aliases = self.wrap_x && self.width <= 2;
        let mut len = 0;

        // Match Hex::DIRECTIONS in odd-row offset coordinates.
        for (dx, dy) in [
            (1, 0),
            (east_diagonal, -1),
            (west_diagonal, -1),
            (-1, 0),
            (west_diagonal, 1),
            (east_diagonal, 1),
        ] {
            let y = row + dy;
            if !(0..height).contains(&y) {
                continue;
            }
            let mut x = column + dx;
            if !(0..width).contains(&x) {
                if !self.wrap_x {
                    continue;
                }
                x = if x < 0 { width - 1 } else { 0 };
            }
            let next = PlotId(y as u32 * self.width + x as u32);
            if aliases && (next == id || out[..len].contains(&next)) {
                continue;
            }
            out[len] = next;
            len += 1;
        }
        &out[..len]
    }
    /// Visit each neighbor with a greater ID in ascending order, including across the seam.
    #[inline]
    pub(crate) fn visit_forward_neighbors(&self, id: PlotId, mut visit: impl FnMut(PlotId)) {
        let width = self.width;
        let bottom = width * (self.height - 1);
        if id.0 >= bottom + width {
            return;
        }
        let column = id.0 % width;
        if column + 1 < width {
            visit(PlotId(id.0 + 1));
            if column == 0 && self.wrap_x && width > 2 {
                visit(PlotId(id.0 + width - 1));
            }
        }
        if id.0 < bottom {
            let below = id.0 + width;
            let row = id.0 / width;
            // The second neighbor shifts left on even rows and right on odd rows.
            let diagonal = match (row % 2, column) {
                (0, 0) if self.wrap_x => below + width - 1,
                (0, 0) => below,
                (0, _) => below - 1,
                (_, _) if column + 1 < width => below + 1,
                (_, _) if self.wrap_x => below - (width - 1),
                _ => below,
            };
            visit(PlotId(below.min(diagonal)));
            if below != diagonal {
                visit(PlotId(below.max(diagonal)));
            }
        }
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
}

#[derive(Clone, Debug, Default)]
struct PlotRivers {
    ids: Vec<RiverId>,
    crossings: Vec<(PlotId, RiverId)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Board {
    pub width: u32,
    pub height: u32,
    pub wrap_x: bool,
    pub plots: Vec<crate::model::Plot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mountain_portals: Option<crate::movement::portals::MountainPortals>,
    #[serde(default)]
    pub cliff_edges: BTreeSet<(PlotId, PlotId)>,
    /// Physical crossings. Use the river methods to keep registrations and plot flags aligned.
    pub river_edges: BTreeSet<RiverEdge>,
    /// River instances in creation order, each with its own mapped Floodplains.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rivers: Vec<(RiverId, Vec<PlotId>)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    river_registrations: Vec<(RiverEdge, RiverId)>,
    #[serde(skip)]
    rivers_by_plot: OnceLock<Arc<BTreeMap<PlotId, PlotRivers>>>,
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
            mountain_portals: None,
            river_edges: Default::default(),
            cliff_edges: Default::default(),
            rivers: Vec::new(),
            river_registrations: Vec::new(),
            rivers_by_plot: OnceLock::new(),
        }
    }
    pub fn geometry(&self) -> HexGeometry {
        HexGeometry::new(self.width, self.height, self.wrap_x).expect("invalid board dimensions")
    }
    pub fn id_at(&self, hex: Hex) -> Option<PlotId> {
        self.geometry().id_at(hex)
    }
    pub fn hex(&self, id: PlotId) -> Option<Hex> {
        if id.0 as usize >= self.plots.len() {
            return None;
        }
        self.geometry().hex(id)
    }
    pub fn get(&self, id: PlotId) -> Option<&crate::model::Plot> {
        self.plots.get(id.0 as usize)
    }
    pub fn get_mut(&mut self, id: PlotId) -> Option<&mut crate::model::Plot> {
        self.plots.get_mut(id.0 as usize)
    }
    pub fn neighbors(&self, id: PlotId) -> Vec<PlotId> {
        let mut out = [PlotId(0); 6];
        self.neighbors_into(id, &mut out).to_vec()
    }
    pub(crate) fn neighbors_into<'a>(&self, id: PlotId, out: &'a mut [PlotId; 6]) -> &'a [PlotId] {
        if id.0 as usize >= self.plots.len() {
            return &[];
        }
        self.geometry().neighbors_into(id, out)
    }
    pub fn distance(&self, a: PlotId, b: PlotId) -> Option<u32> {
        if a.0 as usize >= self.plots.len() || b.0 as usize >= self.plots.len() {
            return None;
        }
        self.geometry().distance(a, b)
    }
    /// Set a river on a shared edge. Returns false for invalid/nonadjacent IDs.
    /// The plot river flags are a derived freshwater convenience maintained here.
    pub fn set_river(&mut self, a: PlotId, b: PlotId, present: bool) -> bool {
        if self.get(b).is_none() || !self.neighbors(a).contains(&b) {
            return false;
        }
        let edge = river_edge(a, b);
        if present {
            self.river_edges.insert(edge);
        } else {
            self.river_edges.remove(&edge);
            if let Some(index) = self
                .river_registrations
                .iter()
                .position(|&(registered, _)| registered == edge)
            {
                self.river_registrations.remove(index);
                self.rivers_by_plot.take();
            }
        }
        for id in [a, b] {
            let river = self.has_river(id);
            self.plots[id.0 as usize].river = river;
        }
        true
    }

    /// Remove all river crossings, identities, and mapped Floodplains from the board.
    pub fn clear_rivers(&mut self) {
        self.river_edges.clear();
        self.rivers.clear();
        self.river_registrations.clear();
        self.rivers_by_plot.take();
        for plot in &mut self.plots {
            plot.river = false;
        }
    }

    /// Set a shared river edge and register its identity on both bank plots.
    /// Changing the identity registers the replacement after existing edges.
    pub fn set_river_id(&mut self, a: PlotId, b: PlotId, id: RiverId) -> bool {
        if !self.set_river(a, b, true) {
            return false;
        }
        self.register_river(id);
        let edge = river_edge(a, b);
        if let Some(index) = self
            .river_registrations
            .iter()
            .position(|&(registered, _)| registered == edge)
        {
            if self.river_registrations[index].1 == id {
                return true;
            }
            self.river_registrations.remove(index);
        }
        self.river_registrations.push((edge, id));
        self.rivers_by_plot.take();
        true
    }

    /// Create an explicit river in map order. An existing identity retains its position.
    pub fn register_river(&mut self, id: RiverId) -> bool {
        if self.river_floodplains(id).is_some() {
            return false;
        }
        self.rivers.push((id, Vec::new()));
        true
    }

    /// Replace a river's mapped Floodplains, keeping the first occurrence of each plot.
    /// Edge registration is independent of this list.
    pub fn set_river_floodplains(
        &mut self,
        id: RiverId,
        plots: impl IntoIterator<Item = PlotId>,
    ) -> bool {
        let mut seen = BTreeSet::new();
        let plots: Vec<_> = plots
            .into_iter()
            .filter(|&plot| seen.insert(plot))
            .collect();
        if plots.iter().any(|&plot| self.get(plot).is_none()) {
            return false;
        }
        let Some((_, members)) = self.rivers.iter_mut().find(|(river, _)| *river == id) else {
            return false;
        };
        *members = plots;
        true
    }

    pub fn river_floodplains(&self, id: RiverId) -> Option<&[PlotId]> {
        self.rivers
            .iter()
            .find_map(|(river, members)| (*river == id).then_some(members.as_slice()))
    }

    /// The first created river with this plot in its mapped Floodplains.
    pub fn first_floodplain_river(&self, plot: PlotId) -> Option<RiverId> {
        self.rivers
            .iter()
            .find_map(|(id, members)| members.contains(&plot).then_some(*id))
    }

    pub(crate) fn rivers(&self) -> impl ExactSizeIterator<Item = (RiverId, &[PlotId])> {
        self.rivers
            .iter()
            .map(|(id, members)| (*id, members.as_slice()))
    }

    /// The explicit identity on a shared river edge, in either endpoint order.
    pub fn river_id(&self, a: PlotId, b: PlotId) -> Option<RiverId> {
        let edge = river_edge(a, b);
        self.river_registrations
            .iter()
            .find_map(|&(registered, id)| (registered == edge).then_some(id))
    }

    /// Distinct explicit river identities in the order of their earliest remaining edge at the plot.
    pub fn river_ids_at(&self, plot: PlotId) -> &[RiverId] {
        self.rivers_at(plot)
            .map_or(&[], |rivers| rivers.ids.as_slice())
    }

    /// Opposite endpoints and identities in edge registration order.
    pub(crate) fn river_crossings_at(&self, plot: PlotId) -> &[(PlotId, RiverId)] {
        self.rivers_at(plot)
            .map_or(&[], |rivers| rivers.crossings.as_slice())
    }

    fn rivers_at(&self, plot: PlotId) -> Option<&PlotRivers> {
        self.rivers_by_plot
            .get_or_init(|| {
                let mut index = BTreeMap::<PlotId, PlotRivers>::new();
                for &((a, b), river) in &self.river_registrations {
                    for (bank, opposite) in [(a, b), (b, a)] {
                        let rivers = index.entry(bank).or_default();
                        rivers.crossings.push((opposite, river));
                        if !rivers.ids.contains(&river) {
                            rivers.ids.push(river);
                        }
                    }
                }
                Arc::new(index)
            })
            .get(&plot)
    }

    pub(crate) fn river_registrations(&self) -> &[(RiverEdge, RiverId)] {
        &self.river_registrations
    }

    pub fn is_river_crossing(&self, a: PlotId, b: PlotId) -> bool {
        self.river_edges.contains(&river_edge(a, b))
    }
    pub fn has_river(&self, id: PlotId) -> bool {
        self.river_edges.iter().any(|&(a, b)| a == id || b == id)
    }
    /// A physical shared shoreline edge; either endpoint order is accepted.
    /// Invalid, nonadjacent and non-hill/Coast additions are rejected unchanged.
    pub fn set_cliff(&mut self, a: PlotId, b: PlotId, present: bool) -> bool {
        if !self.neighbors(a).contains(&b) || present && !crate::cliffs::eligible(self, a, b) {
            return false;
        }
        let edge = crate::cliffs::edge(a, b);
        if present {
            self.cliff_edges.insert(edge);
        } else {
            self.cliff_edges.remove(&edge);
        }
        true
    }
    pub fn has_cliff(&self, a: PlotId, b: PlotId) -> bool {
        self.cliff_edges.contains(&crate::cliffs::edge(a, b))
    }
    pub fn ids(&self) -> impl Iterator<Item = PlotId> + '_ {
        (0..self.plots.len()).map(|n| PlotId(n as u32))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forward_neighbors_are_sorted_unique_and_match_board_neighbors() {
        for width in 1..=6 {
            for height in 1..=5 {
                for wrap_x in [false, true] {
                    let board = Board::new(width, height, wrap_x, Default::default());
                    let geometry = board.geometry();
                    for at in board.ids() {
                        let mut expected = board.neighbors(at);
                        expected.retain(|&neighbor| neighbor > at);
                        expected.sort_unstable();
                        let mut actual = Vec::new();
                        geometry.visit_forward_neighbors(at, |neighbor| actual.push(neighbor));
                        assert_eq!(
                            actual, expected,
                            "{width}×{height}, wrap={wrap_x}, id={at:?}"
                        );
                    }
                }
            }
        }
    }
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
    fn explicit_river_ids_follow_active_edge_registration_order_on_both_banks() {
        let mut board = Board::new(5, 5, false, Default::default());
        let plot = PlotId(12);
        let banks = board.neighbors(plot);
        let first = RiverId(40);
        let second = RiverId(3);

        assert!(board.register_river(first));
        assert!(!board.register_river(first));
        assert!(board.set_river_id(banks[0], plot, second));
        assert!(board.set_river_id(plot, banks[1], first));
        assert!(board.set_river_id(plot, banks[2], second));
        assert!(board.set_river_id(plot, banks[0], second));
        assert!(!board.set_river_id(plot, PlotId(99), first));
        assert!(board.set_river(plot, banks[1], true));
        assert_eq!(board.river_ids_at(plot), [second, first]);
        assert_eq!(board.river_ids_at(banks[0]), [second]);
        assert_eq!(board.river_ids_at(banks[1]), [first]);
        assert_eq!(board.river_id(plot, banks[1]), Some(first));

        assert!(board.set_river(plot, banks[0], false));
        assert!(!board.has_river(banks[0]));
        assert!(!board.get(banks[0]).unwrap().river);
        assert_eq!(board.river_id(banks[0], plot), None);
        assert!(board.river_ids_at(banks[0]).is_empty());
        assert!(board.has_river(plot));
        assert_eq!(board.river_ids_at(plot), [first, second]);
        assert!(board.set_river_floodplains(second, [plot]));
        let ordered = [plot, PlotId(0), PlotId(2)];
        assert!(board.set_river_floodplains(first, [plot, PlotId(0), plot, PlotId(2)]));
        assert_eq!(board.river_floodplains(first), Some(ordered.as_slice()));
        assert!(!board.set_river_floodplains(first, [PlotId(99)]));
        assert_eq!(board.first_floodplain_river(plot), Some(first));

        let loaded: Board = serde_json::from_str(&serde_json::to_string(&board).unwrap()).unwrap();
        assert_eq!(loaded.river_floodplains(first), Some(ordered.as_slice()));
        assert_eq!(loaded.river_ids_at(plot), [first, second]);
        assert_eq!(loaded.river_id(banks[2], plot), Some(second));
        assert_eq!(loaded.first_floodplain_river(plot), Some(first));
        assert!(board.set_river(banks[1], plot, false));
        assert!(board.river_ids_at(banks[1]).is_empty());
        assert_eq!(board.first_floodplain_river(plot), Some(first));

        board.clear_rivers();
        assert!(board.river_edges.is_empty());
        assert!(board.river_registrations().is_empty());
        assert_eq!(board.rivers().len(), 0);
        assert!(board.river_ids_at(plot).is_empty());
        assert!(board.plots.iter().all(|plot| !plot.river));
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
    #[test]
    fn board_neighbor_buffer_preserves_backing_length_check() {
        let mut board = Board::new(3, 2, true, crate::model::Plot::default());
        board.plots.truncate(1);
        let mut buffer = [PlotId(0); 6];
        assert_eq!(
            board.neighbors_into(PlotId(0), &mut buffer),
            board.geometry().neighbors(PlotId(0))
        );
        assert!(board.neighbors_into(PlotId(1), &mut buffer).is_empty());
        board.width = 0;
        assert!(board.neighbors_into(PlotId(1), &mut buffer).is_empty());
    }
    #[test]
    fn geometry_preserves_tiny_wrapped_neighbors_and_board_conversions() {
        let wrapped = HexGeometry::new(2, 2, true).unwrap();
        assert_eq!(
            wrapped.neighbors(PlotId(0)),
            vec![PlotId(1), PlotId(3), PlotId(2)]
        );
        assert_eq!(
            HexGeometry::new(1, 1, true).unwrap().neighbors(PlotId(0)),
            vec![]
        );
        assert_eq!(
            HexGeometry::new(1, 4, true).unwrap().neighbors(PlotId(1)),
            vec![PlotId(0), PlotId(2)]
        );
        assert_eq!(
            HexGeometry::new(2, 2, false).unwrap().neighbors(PlotId(0)),
            vec![PlotId(1), PlotId(2)]
        );
        for (width, height, wrap) in [
            (1, 1, true),
            (1, 4, true),
            (2, 2, true),
            (2, 3, true),
            (3, 2, true),
            (5, 4, false),
        ] {
            let geometry = HexGeometry::new(width, height, wrap).unwrap();
            let board = Board::new(width, height, wrap, crate::model::Plot::default());
            assert_eq!(board.geometry(), geometry);
            for id in board.ids() {
                let hex = geometry.hex(id).unwrap();
                assert_eq!(geometry.id_at(hex), Some(id));
                assert_eq!(board.hex(id), Some(hex));
                assert_eq!(board.id_at(hex), Some(id));
                assert_eq!(board.neighbors(id), geometry.neighbors(id));
                let mut queue = std::collections::VecDeque::from([id]);
                let mut steps = std::collections::BTreeMap::from([(id, 0u32)]);
                while let Some(at) = queue.pop_front() {
                    let next_step = steps[&at] + 1;
                    for next in geometry.neighbors(at) {
                        if let std::collections::btree_map::Entry::Vacant(entry) = steps.entry(next)
                        {
                            entry.insert(next_step);
                            queue.push_back(next);
                        }
                    }
                }
                for other in board.ids() {
                    assert_eq!(geometry.distance(id, other), steps.get(&other).copied());
                    assert_eq!(board.distance(id, other), geometry.distance(id, other));
                }
            }
            let invalid = PlotId(width * height);
            assert_eq!(geometry.hex(invalid), None);
            assert!(geometry.neighbors(invalid).is_empty());
            assert_eq!(geometry.distance(PlotId(0), invalid), None);
            assert_eq!(geometry.id_at(Hex { q: 0, r: -1 }), None);
        }
    }

    #[test]
    fn offset_neighbors_match_axial_direction_order() {
        let check_neighbors = |geometry: HexGeometry, id: PlotId| {
            let mut expected = Vec::new();
            if let Some(hex) = geometry.hex(id) {
                for direction in 0..6 {
                    if let Some(next) = geometry.id_at(hex.neighbor(direction))
                        && next != id
                        && !expected.contains(&next)
                    {
                        expected.push(next);
                    }
                }
            }
            assert_eq!(geometry.neighbors(id), expected, "{geometry:?} at {id:?}");
        };

        for wrap in [false, true] {
            for width in 1..=8 {
                for height in 1..=7 {
                    let geometry = HexGeometry::new(width, height, wrap).unwrap();
                    for id in 0..=width * height {
                        check_neighbors(geometry, PlotId(id));
                    }
                }
            }

            let max = i32::MAX as u32;
            let wide = HexGeometry::new(max, 2, wrap).unwrap();
            for id in [0, max - 2, max - 1, max, 2 * max - 1, 2 * max, u32::MAX] {
                check_neighbors(wide, PlotId(id));
            }
            let tall = HexGeometry::new(1, max, wrap).unwrap();
            for id in [0, 1, max - 2, max - 1, max, u32::MAX] {
                check_neighbors(tall, PlotId(id));
            }
        }
    }

    #[test]
    fn geometry_validates_dimensions_without_allocating_plots() {
        assert!(HexGeometry::new(0, 2, false).is_none());
        assert!(HexGeometry::new(2, 0, false).is_none());
        assert!(HexGeometry::new(65_536, 65_536, true).is_none());
        assert!(HexGeometry::new(u32::MAX, 1, false).is_none());
        let geometry = HexGeometry::new(i32::MAX as u32, 1, false).unwrap();
        let last = PlotId(i32::MAX as u32 - 1);
        assert_eq!(
            geometry.hex(last),
            Some(Hex {
                q: i32::MAX - 1,
                r: 0
            })
        );
        assert_eq!(
            geometry.id_at(Hex {
                q: i32::MAX - 1,
                r: 0
            }),
            Some(last)
        );
    }

    #[test]
    fn id_at_wraps_outside_columns_across_multiple_board_widths() {
        let wrapped = HexGeometry::new(5, 4, true).unwrap();
        let unwrapped = HexGeometry::new(5, 4, false).unwrap();
        for r in 0..4 {
            let hex = wrapped.hex(PlotId(5 * r + 2)).unwrap();
            for shift in [-15, -5, 0, 5, 15] {
                let shifted = Hex {
                    q: hex.q + shift,
                    ..hex
                };
                assert_eq!(wrapped.id_at(shifted), Some(PlotId(5 * r + 2)));
                assert_eq!(
                    unwrapped.id_at(shifted),
                    (shift == 0).then_some(PlotId(5 * r + 2))
                );
            }
        }
    }
}
