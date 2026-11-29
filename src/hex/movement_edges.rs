//! Physical adjacencies and the raw tile traits used to price a step.
use super::{HexGeometry, PlotStorage, RiverEdge, RiverEdges};
use crate::{
    RouteTier,
    ids::PlotId,
    model::{Plot, Shared, Terrain},
    store::StoreRevision,
};
use std::{collections::BTreeSet, sync::Weak};

#[derive(Clone, Copy, Debug)]
pub(crate) struct TileMovement {
    pub(crate) route: RouteTier,
    flags: u8,
}

impl TileMovement {
    const WATER: u8 = 1;
    const BRIDGE_SITE: u8 = 2;
    const EDITED: u8 = 4;

    pub(crate) fn new(plot: &Plot) -> Self {
        Self {
            route: plot.operational_route(),
            flags: u8::from(crate::query::is_water(plot)) * Self::WATER
                | u8::from(plot.terrain == Terrain::Coast && plot.wonder.is_some())
                    * Self::BRIDGE_SITE,
        }
    }

    pub(crate) fn water(self) -> bool {
        self.flags & Self::WATER != 0
    }

    pub(crate) fn bridge_site(self) -> bool {
        self.flags & Self::BRIDGE_SITE != 0
    }

    fn edited(self) -> bool {
        self.flags & Self::EDITED != 0
    }
}

#[derive(Debug)]
pub(super) struct MovementEdges {
    geometry: HexGeometry,
    edges: Vec<[u8; 3]>,
    rivers: StoreRevision,
    cliffs: Weak<BTreeSet<RiverEdge>>,
    tiles: Vec<TileMovement>,
    edited: Vec<PlotId>,
}

impl MovementEdges {
    pub(super) const RIVER: u8 = 1;
    pub(super) const CLIFF: u8 = 2;

    pub(super) fn new(
        geometry: HexGeometry,
        plots: &PlotStorage,
        rivers: &RiverEdges,
        cliffs: &Shared<BTreeSet<RiverEdge>>,
    ) -> Self {
        let mut result = Self {
            geometry,
            edges: vec![[0; 3]; geometry.plot_count()],
            rivers: rivers.revision.current(),
            cliffs: cliffs.downgrade(),
            tiles: plots.iter().map(TileMovement::new).collect(),
            edited: Vec::new(),
        };
        result.record_edges(rivers.iter(), Self::RIVER);
        result.record_edges(cliffs.iter(), Self::CLIFF);
        result
    }

    fn record_edges<'a>(&mut self, edges: impl Iterator<Item = &'a RiverEdge>, flag: u8) {
        for &(a, b) in edges {
            if a <= b
                && let Some((owner, index)) = self.geometry.movement_edge_index(a, b)
            {
                self.edges[owner][index] |= flag;
            }
        }
    }

    pub(super) fn refresh(
        &mut self,
        geometry: HexGeometry,
        plots: &[Plot],
        rivers: &RiverEdges,
        cliffs: &Shared<BTreeSet<RiverEdge>>,
    ) {
        if self.geometry != geometry {
            self.geometry = geometry;
            self.edges.resize(geometry.plot_count(), [0; 3]);
            self.edges.fill([0; 3]);
            self.record_edges(rivers.iter(), Self::RIVER);
            self.record_edges(cliffs.iter(), Self::CLIFF);
            self.rivers = rivers.revision.current();
            self.cliffs = cliffs.downgrade();
        } else {
            let revision = rivers.revision.current();
            if self.rivers != revision {
                self.replace_edges(rivers.iter(), Self::RIVER);
                self.rivers = revision;
            }
            if !self.cliffs_match(cliffs) {
                self.replace_edges(cliffs.iter(), Self::CLIFF);
                self.cliffs = cliffs.downgrade();
            }
        }
        for id in self.edited.drain(..) {
            self.tiles[id.0 as usize] = TileMovement::new(&plots[id.0 as usize]);
        }
    }

    fn replace_edges<'a>(&mut self, edges: impl Iterator<Item = &'a RiverEdge>, flag: u8) {
        for edge in self.edges.iter_mut().flatten() {
            *edge &= !flag;
        }
        self.record_edges(edges, flag);
    }

    pub(super) fn mark_edited(&mut self, id: PlotId) {
        let tile = &mut self.tiles[id.0 as usize];
        if !tile.edited() {
            tile.flags |= TileMovement::EDITED;
            self.edited.push(id);
        }
    }

    pub(super) fn tile(&self, id: PlotId) -> Option<TileMovement> {
        self.tiles
            .get(id.0 as usize)
            .copied()
            .filter(|tile| !tile.edited())
    }

    pub(super) fn edge(
        &self,
        geometry: (u32, u32, bool),
        a: PlotId,
        b: PlotId,
        flag: u8,
    ) -> Option<bool> {
        self.edge_at(geometry, self.geometry.movement_edge_index(a, b)?, flag)
    }

    pub(super) fn edge_at(
        &self,
        geometry: (u32, u32, bool),
        (owner, side): (usize, usize),
        flag: u8,
    ) -> Option<bool> {
        if (
            self.geometry.width,
            self.geometry.height,
            self.geometry.wrap_x,
        ) != geometry
        {
            return None;
        }
        Some(self.edges[owner][side] & flag != 0)
    }

    pub(super) fn rivers_match(&self, rivers: &RiverEdges) -> bool {
        self.rivers == rivers.revision.current()
    }

    pub(super) fn cliffs_match(&self, cliffs: &Shared<BTreeSet<RiverEdge>>) -> bool {
        std::ptr::eq(self.cliffs.as_ptr(), &**cliffs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hex::Board, model::WonderKind};

    #[test]
    fn ordered_movement_neighbors_use_the_canonical_shared_slot() {
        fn assert_order<const STOCK: bool>(geometry: HexGeometry, from: PlotId, order: [usize; 6]) {
            let hex = geometry.hex(from).unwrap();
            let mut expected = Vec::new();
            for direction in order {
                if let Some(to) = geometry.id_at(hex.neighbor(direction))
                    && to != from
                    && !expected.contains(&to)
                {
                    expected.push(to);
                }
            }
            let mut buffer = [super::super::MovementNeighbor::EMPTY; 6];
            let actual = geometry.movement_neighbors_into::<STOCK>(from, &mut buffer);
            assert!(actual.iter().map(|edge| edge.plot).eq(expected));
            for edge in actual {
                assert_eq!(
                    Some(edge.slot),
                    geometry.movement_edge_slot(from, edge.plot)
                );
            }
        }

        for width in 1..=8 {
            for height in 1..=5 {
                for wrap_x in [false, true] {
                    let geometry = HexGeometry::new(width, height, wrap_x).unwrap();
                    for id in 0..width * height {
                        let from = PlotId(id);
                        assert_order::<false>(geometry, from, [0, 1, 2, 3, 4, 5]);
                        assert_order::<true>(geometry, from, [5, 0, 1, 2, 3, 4]);
                    }
                }
            }
        }
    }

    #[test]
    fn edge_slots_cover_both_directions_without_aliasing_distinct_pairs() {
        for width in 1..=10 {
            for height in 1..=6 {
                for wrap_x in [false, true] {
                    let geometry = HexGeometry::new(width, height, wrap_x).unwrap();
                    let mut owners = BTreeSet::new();
                    for low in 0..width * height {
                        let low = PlotId(low);
                        let adjacent = geometry.neighbors(low);
                        for high in low.0..width * height {
                            let high = PlotId(high);
                            let slot = geometry.movement_edge_index(low, high);
                            assert_eq!(slot, geometry.movement_edge_index(high, low));
                            assert_eq!(slot.is_some(), adjacent.contains(&high));
                            if let Some((owner, side)) = slot {
                                assert!(owner < geometry.plot_count() && side < 3);
                                assert!(owner == low.0 as usize || owner == high.0 as usize);
                                assert!(owners.insert((owner, side)));
                            }
                        }
                        assert_eq!(
                            geometry.movement_edge_index(low, PlotId(width * height)),
                            None
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn move_facts_follow_scoped_edits_raw_writes_clone_and_serde() {
        let mut board = Board::new(5, 4, true, Plot::default());
        let shore = PlotId(0);
        let sea = PlotId(4);
        let elsewhere = PlotId(19);
        board.get_mut(shore).unwrap().hills = true;
        board.get_mut(sea).unwrap().terrain = Terrain::Coast;
        assert!(board.set_river(shore, sea, true));
        assert!(board.set_cliff(shore, sea, true));
        board.refresh_movement_edges();

        let check = |board: &Board, river: bool, cliff: bool, route, wonder| {
            for (from, to) in [(shore, sea), (sea, shore)] {
                let slot = board.geometry().movement_edge_slot(from, to);
                assert!(slot.is_some());
                assert_eq!(board.is_river_crossing(from, to), river);
                assert_eq!(board.movement_river(from, to, slot), river);
                assert_eq!(board.has_cliff(from, to), cliff);
                assert_eq!(board.movement_cliff(from, to, slot), cliff);
            }
            let tile = board.movement_tile(sea, board.get(sea).unwrap());
            assert!(tile.water());
            assert_eq!(tile.route, route);
            assert_eq!(tile.bridge_site(), wonder);
        };
        check(&board, true, true, RouteTier::None, false);
        let mut branch = board.clone();
        {
            let tile = board.get_mut(sea).unwrap();
            tile.road = RouteTier::Railroad;
            tile.wonder = Some(WonderKind::GoldenGateBridge);
        }
        board.river_edges.remove(&(shore, sea));
        board.river_edges.insert((shore, elsewhere));
        board.cliff_edges.clear();
        check(&board, false, false, RouteTier::Railroad, true);
        board.refresh_movement_edges();
        check(&board, false, false, RouteTier::Railroad, true);
        assert!(board.is_river_crossing(elsewhere, shore));

        // The raw array edit clears all derived tile facts.
        board.plots[sea.0 as usize].route_pillaged = true;
        assert!(board.set_cliff(shore, sea, true));
        check(&board, false, true, RouteTier::None, true);
        board.refresh_movement_edges();
        let saved = serde_json::to_string(&board).unwrap();
        let mut loaded: Board = serde_json::from_str(&saved).unwrap();
        assert!(loaded.plots.movement_edges().is_none());
        loaded.refresh_movement_edges();
        check(&loaded, false, true, RouteTier::None, true);
        assert_eq!(serde_json::to_string(&loaded).unwrap(), saved);

        branch.refresh_movement_edges();
        check(&branch, true, true, RouteTier::None, false);
    }
}
