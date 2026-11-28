use super::{Command, is_escorted, military};
use crate::{
    MovementPoints, air,
    geography::{self, definition},
    hex::HexGeometry,
    ids::*,
    model::{Game, Player, Plot, Unit},
    query::{self, GreatPersonOccupant, OccupancyLayer, movement},
    rules::{Domain, Ruleset},
    territory,
    visibility::{self, intelligence::PlayerEntityKnowledge},
};
use std::collections::BTreeSet;

mod stock;

const RANGE: u32 = 7;
const AIRFIELD_RANGE: u32 = 12;

#[derive(Clone, Copy)]
enum View<'a> {
    KnownGame {
        game: &'a Game,
        player: &'a Player,
    },
    Borrowed {
        game: &'a Game,
        player: &'a Player,
        sightings: Option<&'a PlayerEntityKnowledge>,
    },
}

struct Assessment<'a> {
    rules: &'a Ruleset,
    actor: PlayerId,
    geometry: HexGeometry,
    view: View<'a>,
}

impl<'a> Assessment<'a> {}

fn launch_sites(geometry: HexGeometry, origin: PlotId) -> impl Iterator<Item = PlotId> {
    std::iter::once(origin).chain(geometry.neighbors(origin))
}

pub(crate) struct Plan {
    actor: PlayerId,
    unit: UnitId,
    pub(crate) from: PlotId,
    to: PlotId,
    landing: Landing,
}

enum Landing {
    Arrive,
    Unavailable,
    PlacementRefused,
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    to: PlotId,
) -> Result<Plan, String> {
    {
        return stock::prepare(rules, game, actor, id, to);
    }
}

pub(super) fn borrowed_options(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    _player: &Player,
    sightings: Option<&PlayerEntityKnowledge>,
    id: UnitId,
    _unit: &Unit,
) -> Vec<Command> {
    {
        return stock::Assessment::new(rules, game, actor, sightings, id)
            .map_or_else(Vec::new, |assessment| assessment.commands());
    }
}

pub(super) fn borrowed_allows(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    _player: &Player,
    sightings: Option<&PlayerEntityKnowledge>,
    id: UnitId,
    to: PlotId,
) -> bool {
    {
        return stock::Assessment::new(rules, game, actor, sightings, id)
            .is_some_and(|assessment| assessment.allows(to));
    }
}

pub(crate) fn apply_prepared(rules: &Ruleset, game: &mut Game, plan: Plan) -> Vec<String> {
    if matches!(plan.landing, Landing::Unavailable) {
        return vec!["Paradrop aborted: route unavailable".into()];
    }

    {
        super::escorts::detach_formation_target(rules, game, plan.unit);
        if matches!(plan.landing, Landing::PlacementRefused) {
            let unit = game
                .units
                .get_mut(plan.unit)
                .expect("prepared Paradrop unit");
            unit.movement = MovementPoints::ZERO;
            unit.resume_attention();
            return vec!["Paradrop aborted: route unavailable".into()];
        }
        super::update_recovery_after_action(game, plan.unit);
        super::place_moving_unit(game, plan.unit, plan.to, MovementPoints::ZERO, false);
        let fortified_turns = super::stock_entry_fortification_turns(rules, game, plan.to);
        game.units
            .get_mut(plan.unit)
            .expect("placed Paradrop unit")
            .fortified_turns = fortified_turns;
        super::mark_escort_movement(rules, game, plan.unit);
    }
    let mut events = { super::on_unit_enter_without_capture(rules, game, plan.unit) };
    geography::unit_moved(rules, game, plan.unit);
    crate::religion::on_unit_moved(rules, game);
    let to = game.units.get(plan.unit).map_or(plan.to, |unit| unit.plot);
    crate::engine::emit_game_event(
        game,
        crate::engine::GameEvent::UnitMoved {
            actor: plan.actor,
            unit: plan.unit,
            from: plan.from,
            to,
        },
    );
    events.push(format!("Unit {} paradropped to {}", plan.unit.0, plan.to.0));
    events
}
