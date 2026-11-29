use crate::ids::{PlotId, RiverId};
use crate::model::Shared;
use crate::store::{StoreRevision, StoreRevisionState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

mod movement_edges;
use movement_edges::MovementEdges;
pub(crate) use movement_edges::TileMovement;

/// Selects the canonical edge owner and its slot relative to this directed step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MovementEdgeSlot {
    FromEast,
    FromSouth,
    FromDiagonal,
    ToEast,
    ToSouth,
    ToDiagonal,
}

impl MovementEdgeSlot {
    fn indices(self, from: PlotId, to: PlotId) -> (usize, usize) {
        let (owner, side) = match self {
            Self::FromEast => (from, 0),
            Self::FromSouth => (from, 1),
            Self::FromDiagonal => (from, 2),
            Self::ToEast => (to, 0),
            Self::ToSouth => (to, 1),
            Self::ToDiagonal => (to, 2),
        };
        (owner.0 as usize, side)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MovementNeighbor {
    pub(crate) plot: PlotId,
    pub(crate) slot: MovementEdgeSlot,
}

impl MovementNeighbor {
    pub(crate) const EMPTY: Self = Self {
        plot: PlotId(0),
        slot: MovementEdgeSlot::FromEast,
    };
}
mod plot_storage;
pub use plot_storage::PlotStorage;

pub(crate) type RiverEdge = (PlotId, PlotId);

pub(crate) fn river_edge(a: PlotId, b: PlotId) -> RiverEdge {
    (a.min(b), a.max(b))
}

/// Physical river crossings in canonical edge order.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RiverEdges {
    edges: BTreeSet<RiverEdge>,
    #[serde(skip)]
    revision: StoreRevisionState,
}

impl PartialEq for RiverEdges {
    fn eq(&self, other: &Self) -> bool {
        self.edges == other.edges
    }
}

impl Eq for RiverEdges {}

impl Deref for RiverEdges {
    type Target = BTreeSet<RiverEdge>;

    fn deref(&self) -> &Self::Target {
        &self.edges
    }
}

impl DerefMut for RiverEdges {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.revision.invalidate();
        &mut self.edges
    }
}

impl<'a> IntoIterator for &'a RiverEdges {
    type Item = &'a RiverEdge;
    type IntoIter = std::collections::btree_set::Iter<'a, RiverEdge>;

    fn into_iter(self) -> Self::IntoIter {
        self.edges.iter()
    }
}

/// The three sides stored by the owning plot of a generated river edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum RiverSide {
    East,
    Southeast,
    Southwest,
}

impl RiverSide {
    const fn direction(self) -> usize {
        match self {
            Self::East => 0,
            Self::Southeast => 1,
            Self::Southwest => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum RiverFlow {
    North,
    Northeast,
    Southeast,
    South,
    Southwest,
    Northwest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct OwnedRiverEdge {
    pub owner: PlotId,
    pub side: RiverSide,
}

impl OwnedRiverEdge {
    pub(crate) fn opposite(self, board: &Board) -> Option<PlotId> {
        self.opposite_in(board.geometry())
    }

    pub(crate) fn opposite_in(self, geometry: HexGeometry) -> Option<PlotId> {
        geometry.id_at(geometry.hex(self.owner)?.neighbor(self.side.direction()))
    }

    fn shared(self, geometry: HexGeometry) -> Option<RiverEdge> {
        Some(river_edge(self.owner, self.opposite_in(geometry)?))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum RiverRegistration {
    Shared(RiverEdge, RiverId),
    Directed {
        edge: OwnedRiverEdge,
        flow: RiverFlow,
        river: RiverId,
    },
}

impl RiverRegistration {
    pub(crate) fn river(self) -> RiverId {
        match self {
            Self::Shared(_, river) | Self::Directed { river, .. } => river,
        }
    }

    pub(crate) fn banks(self, board: &Board) -> [Option<PlotId>; 2] {
        match self {
            Self::Shared((a, b), _) => [Some(a), Some(b)],
            Self::Directed { edge, .. } => [Some(edge.owner), edge.opposite(board)],
        }
    }

    fn shared(self, geometry: HexGeometry) -> Option<(RiverEdge, RiverId)> {
        match self {
            Self::Shared(edge, river) => Some((edge, river)),
            Self::Directed { edge, river, .. } => Some((edge.shared(geometry)?, river)),
        }
    }
}

pub(crate) fn visit_plot_rings(center: Hex, radius: i32, mut visit: impl FnMut(Hex)) {
    // Walk unwrapped rings. The caller resolves each coordinate to a plot.
    const CORNERS: [usize; 6] = [5, 3, 1, 2, 0, 4];
    const EDGES: [usize; 6] = [3, 1, 5, 0, 4, 2];
    visit(center);
    for ring in 1..=radius {
        for (corner, edge) in CORNERS.into_iter().zip(EDGES) {
            let corner = Hex::DIRECTIONS[corner];
            let mut hex = Hex {
                q: center.q + ring * corner.q,
                r: center.r + ring * corner.r,
            };
            for _ in 0..ring {
                visit(hex);
                hex = hex.neighbor(edge);
            }
        }
    }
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
/// A plot's row and doubled column in a particular geometry.
#[derive(Clone, Copy)]
pub(crate) struct HexDistancePoint {
    row: u32,
    column: u32,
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
        let mut len = 0;
        self.visit_neighbors::<false>(id, |plot, _| {
            out[len] = plot;
            len += 1;
        });
        &out[..len]
    }

    /// The stock order starts at the southeast side. Both orders skip wrapped duplicates.
    pub(crate) fn movement_neighbors_into<'a, const STOCK: bool>(
        &self,
        id: PlotId,
        out: &'a mut [MovementNeighbor; 6],
    ) -> &'a [MovementNeighbor] {
        let mut len = 0;
        self.visit_neighbors::<STOCK>(id, |plot, slot| {
            out[len] = MovementNeighbor { plot, slot };
            len += 1;
        });
        &out[..len]
    }

    #[inline]
    fn visit_neighbors<const STOCK: bool>(
        &self,
        id: PlotId,
        mut visit: impl FnMut(PlotId, MovementEdgeSlot),
    ) {
        let width = self.width;
        let row = id.0 / width;
        if row >= self.height {
            return;
        }
        let column = id.0 % width;
        let east = if column + 1 < width {
            Some(column + 1)
        } else if self.wrap_x && width > 1 {
            Some(0)
        } else {
            None
        };
        let west = if column > 0 {
            Some(column - 1)
        } else if self.wrap_x && width > 1 {
            Some(width - 1)
        } else {
            None
        };
        let [east_diagonal, west_diagonal] = if row & 1 == 0 {
            [Some(column), west]
        } else {
            [east, Some(column)]
        };

        let row_start = id.0 - column;
        let below = row_start.wrapping_add(width);
        let has_below = row + 1 < self.height;
        let down = |next_column: u32| {
            (
                PlotId(below + next_column),
                if next_column == column {
                    MovementEdgeSlot::FromSouth
                } else {
                    MovementEdgeSlot::FromDiagonal
                },
            )
        };

        let collapsed_south = STOCK && self.wrap_x && width == 1;
        if STOCK
            && has_below
            && let Some(next) = east_diagonal.or(collapsed_south.then_some(column))
        {
            let (plot, side) = down(next);
            visit(plot, side);
        }
        if let Some(next) = east {
            let plot = PlotId(row_start + next);
            visit(
                plot,
                if width == 2 && plot < id {
                    MovementEdgeSlot::ToEast
                } else {
                    MovementEdgeSlot::FromEast
                },
            );
        }
        if row > 0 {
            let above = row_start - width;
            for next in [east_diagonal, west_diagonal].into_iter().flatten() {
                let plot = PlotId(above + next);
                visit(
                    plot,
                    if next == column {
                        MovementEdgeSlot::ToSouth
                    } else {
                        MovementEdgeSlot::ToDiagonal
                    },
                );
            }
        }
        // A two-column wrapped row has only one horizontal neighbor.
        if west != east
            && let Some(next) = west
        {
            let plot = PlotId(row_start + next);
            visit(
                plot,
                if width == 2 && id < plot {
                    MovementEdgeSlot::FromEast
                } else {
                    MovementEdgeSlot::ToEast
                },
            );
        }
        if has_below {
            if !collapsed_south && let Some(next) = west_diagonal {
                let (plot, side) = down(next);
                visit(plot, side);
            }
            if !STOCK && let Some(next) = east_diagonal {
                let (plot, side) = down(next);
                visit(plot, side);
            }
        }
    }
    pub(crate) fn movement_edge_slot(self, a: PlotId, b: PlotId) -> Option<MovementEdgeSlot> {
        let (owner, side) = self.movement_edge_index(a, b)?;
        Some(match (owner == a.0 as usize, side) {
            (true, 0) => MovementEdgeSlot::FromEast,
            (true, 1) => MovementEdgeSlot::FromSouth,
            (true, _) => MovementEdgeSlot::FromDiagonal,
            (false, 0) => MovementEdgeSlot::ToEast,
            (false, 1) => MovementEdgeSlot::ToSouth,
            (false, _) => MovementEdgeSlot::ToDiagonal,
        })
    }

    /// Own horizontal edges to the east, and downward edges on the upper row.
    /// A wrapped pair that collapses to one neighbor has one canonical slot.
    fn movement_edge_index(self, a: PlotId, b: PlotId) -> Option<(usize, usize)> {
        let (low, high) = (a.0.min(b.0), a.0.max(b.0));
        let width = self.width;
        if high as usize >= self.plot_count() || low == high {
            return None;
        }
        let gap = high - low;
        if gap == width {
            return Some((low as usize, 1));
        }
        let row = low / width;
        let column = low % width;
        if gap == 1 && column + 1 < width {
            return Some((low as usize, 0));
        }
        if self.wrap_x && gap == width - 1 && column == 0 {
            return Some((high as usize, 0));
        }

        let horizontal = if row & 1 == 0 {
            if column > 0 {
                -1
            } else if self.wrap_x {
                i64::from(width - 1)
            } else {
                0
            }
        } else if column + 1 < width {
            1
        } else if self.wrap_x {
            -i64::from(width - 1)
        } else {
            0
        };
        (i64::from(gap) == i64::from(width) + horizontal && horizontal != 0)
            .then_some((low as usize, 2))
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
    /// Visit the row spans of an axial radius in ascending plot order, clipped to the given IDs.
    #[inline]
    pub(crate) fn visit_radius_row_spans(
        &self,
        center: PlotId,
        radius: u32,
        bounds: std::ops::RangeInclusive<PlotId>,
        mut visit: impl FnMut(PlotId, PlotId),
    ) {
        self.any_radius_row_span(center, radius, bounds, |first, last| {
            visit(first, last);
            false
        });
    }

    /// Test radius row spans in ascending plot order until one matches.
    #[inline]
    pub(crate) fn any_radius_row_span(
        &self,
        center: PlotId,
        radius: u32,
        bounds: std::ops::RangeInclusive<PlotId>,
        mut matches: impl FnMut(PlotId, PlotId) -> bool,
    ) -> bool {
        let Some(center) = self.hex(center) else {
            return false;
        };
        let (first, last) = bounds.into_inner();
        let width = i64::from(self.width);
        let first_row = i64::from(first.0 / self.width);
        let last_row = i64::from((last.0 / self.width).min(self.height - 1));
        let radius = i64::from(radius);
        let center_row = i64::from(center.r);
        for row in (center_row - radius).max(first_row)..=(center_row + radius).min(last_row) {
            let row_start = row * width;
            let mut span = |low, high| {
                let low = PlotId((row_start + low) as u32).max(first);
                let high = PlotId((row_start + high) as u32).min(last);
                low <= high && matches(low, high)
            };

            // Intersect the axial q bound with the third cube coordinate's bound,
            // then add the odd-row offset to turn the result into board columns.
            let dr = row - center_row;
            let offset = i64::from(center.q) + row / 2;
            let low = offset + (-radius).max(-radius - dr);
            let high = offset + radius.min(radius - dr);
            let matched = if self.wrap_x && high - low + 1 >= width {
                span(0, width - 1)
            } else if self.wrap_x && low < 0 {
                span(0, high) || span(low + width, width - 1)
            } else if self.wrap_x && high >= width {
                span(0, high - width) || span(low, width - 1)
            } else {
                span(low.max(0), high.min(width - 1))
            };
            if matched {
                return true;
            }
        }
        false
    }

    pub fn distance(&self, a: PlotId, b: PlotId) -> Option<u32> {
        if a.0.max(b.0) >= self.width * self.height {
            return None;
        }
        Some(self.distance_between_points(
            self.distance_point_in_bounds(a),
            self.distance_point_in_bounds(b),
        ))
    }

    #[inline]
    pub(crate) fn distance_point(&self, plot: PlotId) -> Option<HexDistancePoint> {
        (plot.0 < self.width * self.height).then(|| self.distance_point_in_bounds(plot))
    }

    #[inline]
    fn distance_point_in_bounds(&self, plot: PlotId) -> HexDistancePoint {
        let row = plot.0 / self.width;
        let column = 2 * (plot.0 % self.width) + (row & 1);
        HexDistancePoint { row, column }
    }

    /// Measure points obtained from this geometry.
    #[inline]
    pub(crate) fn distance_between_points(&self, a: HexDistancePoint, b: HexDistancePoint) -> u32 {
        let mut horizontal = a.column.abs_diff(b.column);
        if self.wrap_x {
            // Both columns lie within one circumference, so crossing the seam once suffices.
            horizontal = horizontal.min(2 * self.width - horizontal);
        }
        let vertical = a.row.abs_diff(b.row);

        // The doubled column is 2q + r. The larger of the other cube deltas
        // is (horizontal + vertical) / 2. With at least two rows the sum is
        // bounded by 2 * width + height - 2 <= width * height. A single row
        // fits because the width is at most i32::MAX.
        vertical.max((horizontal + vertical) / 2)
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
    pub plots: PlotStorage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mountain_portals: Option<crate::movement::portals::MountainPortals>,
    #[serde(default)]
    pub cliff_edges: Shared<BTreeSet<(PlotId, PlotId)>>,
    /// Physical crossings. Use the river methods to keep registrations and plot flags aligned.
    pub river_edges: RiverEdges,
    /// River instances in creation order, each with its own mapped Floodplains.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rivers: Vec<(RiverId, Vec<PlotId>)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    river_registrations: Vec<RiverRegistration>,
    /// Live flags may survive without a second bank. River registrations
    /// retain their original order and membership after terrain conversion.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    native_river_flags: BTreeSet<OwnedRiverEdge>,
    #[serde(skip)]
    rivers_by_plot: OnceLock<Arc<BTreeMap<PlotId, PlotRivers>>>,
    #[serde(skip)]
    native_river_revision: StoreRevisionState,
    #[serde(skip)]
    plot_mutations: crate::store::MutationLog<PlotId>,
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
            plots: vec![plot; len].into(),
            mountain_portals: None,
            river_edges: Default::default(),
            cliff_edges: Default::default(),
            rivers: Vec::new(),
            river_registrations: Vec::new(),
            native_river_flags: BTreeSet::new(),
            rivers_by_plot: OnceLock::new(),
            native_river_revision: StoreRevisionState::default(),
            plot_mutations: Default::default(),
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
        let plot = self.plots.get_plot_mut(id)?;
        self.plot_mutations.record(id);
        Some(plot)
    }

    pub(crate) fn take_plot_changes(&mut self) -> Option<Vec<PlotId>> {
        self.plot_mutations.take()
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
            self.remove_shared_river_registrations(edge);
        }
        self.refresh_river_flags([a, b]);
        true
    }

    /// Remove all river crossings, identities, and mapped Floodplains from the board.
    pub fn clear_rivers(&mut self) {
        self.river_edges.clear();
        self.rivers.clear();
        self.river_registrations.clear();
        self.native_river_flags.clear();
        self.native_river_revision.invalidate();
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
        let geometry = self.geometry();
        let mut registered = self.river_registrations.iter().copied().filter(|record| {
            record
                .shared(geometry)
                .is_some_and(|(registered, _)| registered == edge)
        });
        if registered.next() == Some(RiverRegistration::Shared(edge, id))
            && registered.next().is_none()
        {
            return true;
        }
        self.remove_shared_river_registrations(edge);
        self.river_registrations
            .push(RiverRegistration::Shared(edge, id));
        true
    }

    fn remove_shared_river_registrations(&mut self, edge: RiverEdge) {
        let geometry = self.geometry();
        self.river_registrations.retain(|record| {
            record
                .shared(geometry)
                .is_none_or(|(registered, _)| registered != edge)
        });
        self.native_river_flags
            .retain(|flag| flag.shared(geometry) != Some(edge));
        self.native_river_revision.invalidate();
        self.rivers_by_plot.take();
    }

    /// Add a generated membership in flow order and activate its physical flag.
    pub(crate) fn register_native_river_edge(
        &mut self,
        edge: OwnedRiverEdge,
        flow: RiverFlow,
        river: RiverId,
    ) {
        assert!(self.get(edge.owner).is_some());
        self.register_river(river);
        self.river_registrations
            .push(RiverRegistration::Directed { edge, flow, river });
        self.rivers_by_plot.take();
        if !self.native_river_flags.insert(edge) {
            return;
        }
        self.native_river_revision.invalidate();

        let other = edge.opposite(self);
        if let Some(other) = other
            && !crate::query::is_water(&self.plots[edge.owner.0 as usize])
            && !crate::query::is_water(&self.plots[other.0 as usize])
        {
            self.river_edges.insert(river_edge(edge.owner, other));
        }
        self.refresh_river_flags([Some(edge.owner), other].into_iter().flatten());
    }

    /// Land converted to water loses incident generated flags while rivers
    /// retain the ordered membership recorded when their routes were made.
    pub(crate) fn clear_native_river_flags_at(&mut self, plot: PlotId) {
        let incident: Vec<_> = self
            .native_river_flags
            .iter()
            .copied()
            .filter_map(|edge| {
                let other = edge.opposite(self);
                (edge.owner == plot || other == Some(plot)).then_some((edge, other))
            })
            .collect();
        for (edge, other) in incident {
            self.native_river_flags.remove(&edge);
            self.native_river_revision.invalidate();
            if let Some(other) = other {
                let shared = river_edge(edge.owner, other);
                if !self.river_registrations.iter().any(|&registration| {
                    matches!(registration, RiverRegistration::Shared(registered, _) if registered == shared)
                }) {
                    self.river_edges.remove(&shared);
                }
            }
            self.refresh_river_flags([Some(edge.owner), other].into_iter().flatten());
        }
    }

    fn refresh_river_flags(&mut self, plots: impl IntoIterator<Item = PlotId>) {
        for id in plots {
            let river = self.has_river(id);
            self.get_mut(id).unwrap().river = river;
        }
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

    /// The first registered identity on a shared edge, in either endpoint order.
    pub fn river_id(&self, a: PlotId, b: PlotId) -> Option<RiverId> {
        let edge = river_edge(a, b);
        self.shared_river_registrations()
            .find_map(|(registered, id)| (registered == edge).then_some(id))
    }

    /// Distinct river identities in the order of their first registered sides at the plot.
    pub fn river_ids_at(&self, plot: PlotId) -> &[RiverId] {
        self.rivers_at(plot)
            .map_or(&[], |rivers| rivers.ids.as_slice())
    }

    /// Registered opposite endpoints and identities in edge registration order.
    pub(crate) fn river_crossings_at(&self, plot: PlotId) -> &[(PlotId, RiverId)] {
        self.rivers_at(plot)
            .map_or(&[], |rivers| rivers.crossings.as_slice())
    }

    fn rivers_at(&self, plot: PlotId) -> Option<&PlotRivers> {
        self.rivers_by_plot
            .get_or_init(|| {
                let mut index = BTreeMap::<PlotId, PlotRivers>::new();
                let geometry = self.geometry();
                for &registration in &self.river_registrations {
                    if let Some(((a, b), river)) = registration.shared(geometry) {
                        for (bank, opposite) in [(a, b), (b, a)] {
                            let rivers = index.entry(bank).or_default();
                            rivers.crossings.push((opposite, river));
                            if !rivers.ids.contains(&river) {
                                rivers.ids.push(river);
                            }
                        }
                    } else if let RiverRegistration::Directed { edge, river, .. } = registration {
                        let rivers = index.entry(edge.owner).or_default();
                        if !rivers.ids.contains(&river) {
                            rivers.ids.push(river);
                        }
                    }
                }
                Arc::new(index)
            })
            .get(&plot)
    }

    pub(crate) fn river_registrations(&self) -> &[RiverRegistration] {
        &self.river_registrations
    }

    pub(crate) fn shared_river_registrations(&self) -> impl Iterator<Item = (RiverEdge, RiverId)> {
        let geometry = self.geometry();
        self.river_registrations
            .iter()
            .filter_map(move |&registration| registration.shared(geometry))
    }

    pub(crate) fn native_river_flags(&self) -> &BTreeSet<OwnedRiverEdge> {
        &self.native_river_flags
    }

    pub(crate) fn river_edge_revisions(&self) -> [StoreRevision; 2] {
        [
            self.river_edges.revision.current(),
            self.native_river_revision.current(),
        ]
    }

    pub(crate) fn has_border_river(&self, id: PlotId) -> bool {
        self.get(id)
            .is_some_and(|plot| !crate::query::is_water(plot))
            && self
                .native_river_flags
                .iter()
                .any(|&edge| edge.owner == id && edge.opposite(self).is_none())
    }

    pub(crate) fn refresh_movement_edges(&mut self) {
        let Some(geometry) = HexGeometry::new(self.width, self.height, self.wrap_x)
            .filter(|geometry| geometry.plot_count() == self.plots.len())
        else {
            return;
        };
        self.plots
            .refresh_movement_edges(geometry, &self.river_edges, &self.cliff_edges);
    }

    pub(crate) fn movement_tile(&self, id: PlotId, tile: &crate::model::Plot) -> TileMovement {
        self.plots
            .movement_edges()
            .and_then(|table| table.tile(id))
            .unwrap_or_else(|| TileMovement::new(tile))
    }

    pub fn is_river_crossing(&self, a: PlotId, b: PlotId) -> bool {
        self.plots
            .movement_edges()
            .filter(|table| table.rivers_match(&self.river_edges))
            .and_then(|table| {
                table.edge(
                    (self.width, self.height, self.wrap_x),
                    a,
                    b,
                    MovementEdges::RIVER,
                )
            })
            .unwrap_or_else(|| self.river_edges.contains(&river_edge(a, b)))
    }
    pub(crate) fn movement_river(
        &self,
        from: PlotId,
        to: PlotId,
        slot: Option<MovementEdgeSlot>,
    ) -> bool {
        self.plots
            .movement_edges()
            .filter(|table| table.rivers_match(&self.river_edges))
            .and_then(|table| {
                slot.and_then(|slot| {
                    table.edge_at(
                        (self.width, self.height, self.wrap_x),
                        slot.indices(from, to),
                        MovementEdges::RIVER,
                    )
                })
            })
            .unwrap_or_else(|| self.river_edges.contains(&river_edge(from, to)))
    }

    pub(crate) fn movement_cliff(
        &self,
        from: PlotId,
        to: PlotId,
        slot: Option<MovementEdgeSlot>,
    ) -> bool {
        self.plots
            .movement_edges()
            .filter(|table| table.cliffs_match(&self.cliff_edges))
            .and_then(|table| {
                slot.and_then(|slot| {
                    table.edge_at(
                        (self.width, self.height, self.wrap_x),
                        slot.indices(from, to),
                        MovementEdges::CLIFF,
                    )
                })
            })
            .unwrap_or_else(|| self.cliff_edges.contains(&crate::cliffs::edge(from, to)))
    }
    pub fn has_river(&self, id: PlotId) -> bool {
        self.river_edges.iter().any(|&(a, b)| a == id || b == id) || self.has_border_river(id)
    }
    /// A physical shared shoreline edge; either endpoint order is accepted.
    /// Invalid, nonadjacent and non-hill/Coast additions are rejected unchanged.
    pub fn set_cliff(&mut self, a: PlotId, b: PlotId, present: bool) -> bool {
        if !self.neighbors(a).contains(&b) || present && !crate::cliffs::eligible(self, a, b) {
            return false;
        }
        let edge = crate::cliffs::edge(a, b);
        if self.cliff_edges.contains(&edge) == present {
            return true;
        }
        if present {
            self.cliff_edges.insert(edge);
        } else {
            self.cliff_edges.remove(&edge);
        }
        true
    }
    pub fn has_cliff(&self, a: PlotId, b: PlotId) -> bool {
        self.plots
            .movement_edges()
            .filter(|table| table.cliffs_match(&self.cliff_edges))
            .and_then(|table| {
                table.edge(
                    (self.width, self.height, self.wrap_x),
                    a,
                    b,
                    MovementEdges::CLIFF,
                )
            })
            .unwrap_or_else(|| self.cliff_edges.contains(&crate::cliffs::edge(a, b)))
    }
    pub fn ids(&self) -> impl Iterator<Item = PlotId> + '_ {
        (0..self.plots.len()).map(|n| PlotId(n as u32))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_matches_axial_images_for_valid_and_invalid_plots() {
        fn axial_distance(geometry: HexGeometry, a: PlotId, b: PlotId) -> Option<u32> {
            let a = geometry.hex(a)?;
            let b = geometry.hex(b)?;
            let width = if geometry.wrap_x {
                i64::from(geometry.width)
            } else {
                0
            };
            [-width, 0, width]
                .into_iter()
                .map(|image| {
                    let dq = i64::from(a.q) - i64::from(b.q) + image;
                    let dr = i64::from(a.r) - i64::from(b.r);
                    ((dq.abs() + dr.abs() + (dq + dr).abs()) / 2) as u32
                })
                .min()
        }

        fn check(geometry: HexGeometry, ids: impl IntoIterator<Item = u32>) {
            let ids: Vec<_> = ids.into_iter().map(PlotId).collect();
            for &a in &ids {
                for &b in &ids {
                    assert_eq!(
                        geometry.distance(a, b),
                        axial_distance(geometry, a, b),
                        "{geometry:?}, {a:?}, {b:?}"
                    );
                }
            }
        }

        for wrap_x in [false, true] {
            for width in 1..=10 {
                for height in 1..=7 {
                    let geometry = HexGeometry::new(width, height, wrap_x).unwrap();
                    check(geometry, (0..=width * height).chain([u32::MAX]));
                }
            }

            let max_side = i32::MAX as u32;
            for (width, height) in [
                (max_side, 1),
                (max_side, 2),
                (1, max_side),
                (2, max_side),
                (65535, 65537),
            ] {
                let geometry = HexGeometry::new(width, height, wrap_x).unwrap();
                let count = width * height;
                check(
                    geometry,
                    [
                        0,
                        1,
                        width - 1,
                        width,
                        count / 2,
                        count - width,
                        count - 1,
                        count,
                        u32::MAX,
                    ],
                );
            }
        }
    }

    #[test]
    fn board_distance_requires_both_plots_in_storage() {
        let mut board = Board::new(2, 2, true, Default::default());
        board.plots = vec![Default::default(); 3].into();
        assert_eq!(board.geometry().distance(PlotId(0), PlotId(3)), Some(1));
        assert_eq!(board.distance(PlotId(0), PlotId(3)), None);
        assert_eq!(board.distance(PlotId(3), PlotId(0)), None);
        assert_eq!(board.distance(PlotId(0), PlotId(2)), Some(1));
    }

    #[test]
    fn radius_row_spans_match_distance_in_plot_order() {
        for wrap_x in [false, true] {
            for width in 1..=10 {
                for height in 1..=7 {
                    let geometry = HexGeometry::new(width, height, wrap_x).unwrap();
                    let plot_count = width * height;
                    for center in (0..plot_count).map(PlotId) {
                        for radius in [0, 1, 3, 7] {
                            for bounds in [
                                PlotId(0)..=PlotId(u32::MAX),
                                PlotId(plot_count / 4)..=PlotId(3 * plot_count / 4),
                            ] {
                                let expected: Vec<_> = (0..plot_count)
                                    .map(PlotId)
                                    .filter(|plot| {
                                        bounds.contains(plot)
                                            && geometry.distance(center, *plot).unwrap() <= radius
                                    })
                                    .collect();
                                let mut actual = Vec::new();
                                geometry.visit_radius_row_spans(
                                    center,
                                    radius,
                                    bounds.clone(),
                                    |first, last| actual.extend((first.0..=last.0).map(PlotId)),
                                );
                                assert_eq!(
                                    actual, expected,
                                    "{geometry:?}, {center:?}, {radius}, {bounds:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn neighbors_match_axial_direction_order_at_board_edges() {
        fn check(geometry: HexGeometry, ids: impl IntoIterator<Item = u32>) {
            let mut out = [PlotId(u32::MAX); 6];
            for id in ids.into_iter().map(PlotId) {
                let mut expected = Vec::new();
                if let Some(hex) = geometry.hex(id) {
                    for direction in 0..Hex::DIRECTIONS.len() {
                        if let Some(next) = geometry.id_at(hex.neighbor(direction))
                            && next != id
                            && !expected.contains(&next)
                        {
                            expected.push(next);
                        }
                    }
                }
                assert_eq!(
                    geometry.neighbors_into(id, &mut out),
                    expected,
                    "{geometry:?}, {id:?}"
                );
            }
        }

        for wrap_x in [false, true] {
            for width in 1..=10 {
                for height in 1..=7 {
                    let geometry = HexGeometry::new(width, height, wrap_x).unwrap();
                    check(geometry, (0..=width * height).chain([u32::MAX]));
                }
            }

            for (width, height) in [(i32::MAX as u32, 2), (2, i32::MAX as u32), (65535, 65537)] {
                let geometry = HexGeometry::new(width, height, wrap_x).unwrap();
                let count = width * height;
                check(
                    geometry,
                    [
                        0,
                        width - 1,
                        width,
                        count / 2,
                        count - width - 1,
                        count - width,
                        count - 1,
                        count,
                        u32::MAX,
                    ],
                );
            }
        }
    }

    #[test]
    fn legacy_river_registration_tuples_keep_authored_replacement_order() {
        let a = PlotId(0);
        let b = PlotId(1);
        let mut board = Board::new(5, 5, false, Default::default());
        assert!(board.set_river_id(a, b, RiverId(7)));
        let snapshot = serde_json::to_value(&board).unwrap();
        assert_eq!(
            snapshot["river_registrations"],
            serde_json::json!([[[0, 1], 7]])
        );
        assert!(snapshot.get("native_river_flags").is_none());
        let mut loaded: Board = serde_json::from_value(snapshot).unwrap();
        loaded.clear_native_river_flags_at(a);
        assert!(loaded.is_river_crossing(a, b));
        assert!(loaded.set_river_id(b, a, RiverId(8)));
        assert_eq!(loaded.river_ids_at(a), [RiverId(8)]);
        assert_eq!(loaded.river_crossings_at(b), [(a, RiverId(8))]);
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
}
