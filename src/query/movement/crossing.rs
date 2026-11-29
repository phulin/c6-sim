//! Physical crossing facts shared by route pricing and authoritative movement.
use super::{StepTerrain, embark_facility, known_tunnel, truth_tunnel};
use crate::{
    hex::{MovementEdgeSlot, TileMovement},
    ids::{PlayerId, PlotId},
    model::{Game, Unit},
    rules::{Domain, Ruleset},
};
use std::cell::OnceCell;

pub(super) struct PhysicalCrossing {
    pub(super) from: PlotId,
    pub(super) to: PlotId,
    pub(super) slot: Option<MovementEdgeSlot>,
    river: OnceCell<bool>,
    bridge: OnceCell<crate::bridges::Step>,
}

impl PhysicalCrossing {
    pub(super) fn new(from: PlotId, to: PlotId, slot: Option<MovementEdgeSlot>) -> Self {
        Self {
            from,
            to,
            slot,
            river: OnceCell::new(),
            bridge: OnceCell::new(),
        }
    }

    pub(super) fn river(&self, game: &Game) -> bool {
        *self
            .river
            .get_or_init(|| game.board.movement_river(self.from, self.to, self.slot))
    }

    pub(super) fn bridge(&self, rules: &Ruleset, game: &Game) -> crate::bridges::Step {
        *self
            .bridge
            .get_or_init(|| crate::bridges::step(rules, game, self.from, self.to))
    }
}

pub(super) struct LiveCrossing<'a, 'r> {
    pub(super) rules: &'r Ruleset,
    pub(super) game: &'a Game,
    pub(super) physical: PhysicalCrossing,
    terrain: OnceCell<Result<StepTerrain<'a>, &'static str>>,
    known_tunnel: OnceCell<(PlayerId, bool)>,
    live_tunnel: OnceCell<bool>,
}

impl<'a, 'r> LiveCrossing<'a, 'r> {
    pub(super) fn new(rules: &'r Ruleset, game: &'a Game, from: PlotId, to: PlotId) -> Self {
        let board = &game.board;
        let slot = if [from, to]
            .iter()
            .all(|plot| (plot.0 as usize) < board.plots.len())
        {
            board.geometry().movement_edge_slot(from, to)
        } else {
            None
        };
        Self {
            rules,
            game,
            physical: PhysicalCrossing::new(from, to, slot),
            terrain: OnceCell::new(),
            known_tunnel: OnceCell::new(),
            live_tunnel: OnceCell::new(),
        }
    }

    pub(super) fn adjacent(&self) -> bool {
        self.physical.slot.is_some()
    }

    pub(super) fn to(&self) -> PlotId {
        self.physical.to
    }

    pub(super) fn known_tunnel(&self, owner: PlayerId) -> bool {
        let observe = || known_tunnel(self.rules, self.game, owner, self.physical.from, self.to());
        let &(actor, known) = self.known_tunnel.get_or_init(|| (owner, observe()));
        if actor == owner { known } else { observe() }
    }

    pub(super) fn live_tunnel(&self) -> bool {
        *self
            .live_tunnel
            .get_or_init(|| truth_tunnel(self.rules, self.game, self.physical.from, self.to()))
    }

    pub(super) fn terrain(&self, domain: Domain) -> Result<StepTerrain<'a>, &'static str> {
        let game = self.game;
        let PhysicalCrossing { from, to, .. } = self.physical;
        let mut terrain = (*self.terrain.get_or_init(|| {
            let origin = game.board.get(from).ok_or("unknown origin")?;
            let destination = game.board.get(to).ok_or("unknown destination")?;
            Ok(StepTerrain {
                from: origin,
                to: destination,
                tiles: [
                    game.board.movement_tile(from, origin),
                    game.board.movement_tile(to, destination),
                ],
                river_crossing: self.physical.river(game),
                natural_wonder: crate::geography::natural_wonder_at(game, to).map(|(_, kind)| kind),
                embark_facility: embark_facility(game, origin)
                    || embark_facility(game, destination),
                bridge: crate::bridges::Step::default(),
            })
        }))?;
        if domain == Domain::Land && terrain.tiles.into_iter().any(TileMovement::bridge_site) {
            terrain.bridge = self.physical.bridge(self.rules, game);
        }
        Ok(terrain)
    }

    pub(super) fn arrives_embarked(&self, unit: &Unit) -> bool {
        self.rules.units.get(unit.kind).is_some_and(|definition| {
            definition.domain == Domain::Land && {
                let to_water = self
                    .terrain
                    .get()
                    .and_then(|terrain| terrain.as_ref().ok())
                    .map_or_else(
                        || {
                            self.game
                                .board
                                .get(self.to())
                                .is_some_and(super::super::is_water)
                        },
                        |terrain| terrain.tiles[1].water(),
                    );
                to_water
                    && self
                        .physical
                        .bridge(self.rules, self.game)
                        .land_arrives_embarked(unit.embarked, true)
            }
        })
    }
}
