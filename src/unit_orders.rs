//! Ordinary persistent attention orders for the approximate simulator.
use crate::{
    engine::Command,
    ids::{PlotId, UnitId},
    model::{Game, StandingOrder, Unit},
    rules::{Domain, Ruleset, UnitClass},
    visibility,
};

mod routes;
pub use routes::plan_move_to;
pub(crate) use routes::{plan_exploration_route, plan_move_to_route};

pub(crate) fn has_route_domain(rules: &Ruleset, unit: &Unit) -> bool {
    unit.kind != "spy"
        && !crate::trade::is_trader(&unit.kind)
        && rules
            .units
            .get(&unit.kind)
            .is_some_and(|def| matches!(def.domain, Domain::Land | Domain::Sea))
}

pub(crate) fn validate_move_to(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    destination: PlotId,
) -> Result<(), String> {
    let unit = game.units.get(id).ok_or("missing unit")?;
    if !has_route_domain(rules, unit) {
        return Err("unit requires a domain-specific movement order".into());
    }
    if destination == unit.plot {
        return Err("unit is already at the Move To destination".into());
    }
    if game.board.get(destination).is_none()
        || !game
            .players
            .get(unit.owner)
            .is_some_and(|player| player.known_plots.contains_key(&destination))
    {
        return Err("Move To destination must be a known plot".into());
    }
    Ok(())
}

pub(crate) fn set_route(game: &mut Game, id: UnitId, order: StandingOrder) {
    let companions: Vec<_> = crate::tactics::movement_participants(game, id)
        .skip(1)
        .collect();
    for peer in companions {
        if let Some(unit) = game.units.get_mut(peer)
            && unit.standing_order.automates_movement()
        {
            unit.resume_attention();
        }
    }
    game.units.get_mut(id).unwrap().standing_order = order;
}

pub(crate) fn validate(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    command: &Command,
) -> Result<(), String> {
    let unit = game.units.get(id).ok_or("missing unit")?;
    let definition = rules
        .units
        .get(&unit.kind)
        .ok_or("missing unit definition")?;
    if matches!(command, Command::WakeUnit { .. }) {
        return if unit.needs_orders() {
            Err("unit has no standing order".into())
        } else {
            Ok(())
        };
    }
    if crate::trade::is_active_trader(game, id) || crate::tactics::unit_pending(game, id) {
        return Err("unit has a pending mission or decision".into());
    }
    if game
        .systems
        .espionage
        .spies
        .get(&id)
        .is_some_and(|spy| !matches!(spy.status, crate::espionage::MissionState::Home))
    {
        return Err("ordinary orders unsupported during a spy mission".into());
    }
    if game
        .systems
        .air
        .aircraft
        .get(&id)
        .is_some_and(|aircraft| aircraft.patrol.is_some())
    {
        return Err("deployed aircraft require an explicit air order".into());
    }
    match command {
        Command::DisbandUnit { .. } => {
            if game.systems.religion.promotion_choices.contains_key(&id)
                || game
                    .systems
                    .espionage
                    .spies
                    .get(&id)
                    .is_some_and(|spy| spy.promotion_pending)
            {
                return Err("resolve the unit's pending promotion before disbanding".into());
            }
            if unit.hp != 100 {
                return Err("disband requires full health".into());
            }
            if crate::diplomacy::is_levied_unit(game, id) {
                return Err("cannot disband levied units".into());
            }
        }
        Command::FortifyUnit { .. } | Command::FortifyUntilHealed { .. }
            if !definition.can_fortify || unit.embarked =>
        {
            return Err("unit cannot fortify here".into());
        }
        Command::FortifyUntilHealed { .. }
            if definition.domain != Domain::Land || definition.class == UnitClass::Religious =>
        {
            return Err("Fortify Until Healed requires a fortifying land unit".into());
        }
        Command::RestAndRepair { .. }
            if definition.domain != Domain::Sea
                && !(definition.domain == Domain::Land
                    && definition.class == UnitClass::Religious) =>
        {
            return Err("Rest and Repair requires a naval or religious unit".into());
        }
        Command::FortifyUntilHealed { .. } | Command::RestAndRepair { .. } if unit.hp >= 100 => {
            return Err("unit is already at full health".into());
        }
        Command::AlertUnit { .. }
            if !definition.can_alert
                || (definition.domain == Domain::Air
                    && visibility::based_aircraft_alert_sight(rules, game, id).is_none()) =>
        {
            return Err("unit cannot alert".into());
        }
        _ => {}
    }
    if !matches!(command, Command::DisbandUnit { .. }) && unit.movement.is_empty() {
        return Err("unit has no movement".into());
    }
    Ok(())
}

pub(crate) fn apply(rules: &Ruleset, game: &mut Game, id: UnitId, command: &Command) {
    if matches!(command, Command::DisbandUnit { .. }) {
        crate::lifecycle::remove_unit_with_cargo(rules, game, id);
        return;
    }
    let unit = game.units.get_mut(id).unwrap();
    unit.standing_order = match command {
        Command::SleepUnit { .. } => StandingOrder::Sleep,
        Command::AlertUnit { .. } => StandingOrder::Alert,
        Command::FortifyUnit { .. } => StandingOrder::Fortify,
        Command::FortifyUntilHealed { .. } | Command::RestAndRepair { .. } => {
            StandingOrder::HealUntilFull
        }
        Command::WakeUnit { .. } => StandingOrder::None,
        _ => unreachable!(),
    };
    if !matches!(command, Command::WakeUnit { .. }) {
        if matches!(
            command,
            Command::FortifyUnit { .. }
                | Command::FortifyUntilHealed { .. }
                | Command::AlertUnit { .. }
        ) && rules.units[&unit.kind].can_fortify
            && !unit.embarked
        {
            unit.fortified = true;
        }
        unit.movement = crate::MovementPoints::ZERO;
    }
}

fn spots_hostile(game: &Game, unit: &Unit, spots: impl Fn(UnitId, PlotId) -> bool) -> bool {
    game.units.iter().any(|(target, enemy)| {
        crate::query::at_war(game, unit.owner, enemy.owner) && spots(target, enemy.plot)
    })
}

fn alert_spots_hostile(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
    let aircraft = rules
        .units
        .get(&unit.kind)
        .is_some_and(|definition| definition.domain == Domain::Air);
    let sight = if aircraft {
        visibility::based_aircraft_alert_sight(rules, game, id)
    } else {
        visibility::unit_sight(rules, game, id)
    };
    sight.is_some_and(|sight| {
        spots_hostile(game, unit, |target, _| {
            sight.spots(target)
                // A visible change to the aircraft's order must not disclose units in fog.
                && (!aircraft || visibility::unit_visible(rules, game, unit.owner, target))
        })
    })
}

/// Evaluate only danger or completion already disclosed to the owner.
pub(crate) fn exploration_stop_reason(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
) -> Option<&'static str> {
    let player = game.players.get(unit.owner)?;
    if visibility::unit_sight(rules, game, id).is_some_and(|sight| {
        spots_hostile(game, unit, |target, plot| {
            player.visible.contains(&plot) && sight.spots(target)
        })
    }) {
        Some("a hostile unit is in sight")
    } else if player.known_plots.len() == game.board.plots.len() {
        Some("the map is charted")
    } else {
        None
    }
}

pub(crate) fn reconcile(rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) {
    let wake: Vec<_> = game
        .units
        .iter()
        .filter_map(|(id, unit)| match unit.standing_order {
            StandingOrder::Alert if alert_spots_hostile(rules, game, id, unit) => Some((id, None)),
            StandingOrder::HealUntilFull if unit.hp >= 100 => Some((id, None)),
            StandingOrder::AutomateExploration => {
                exploration_stop_reason(rules, game, id, unit).map(|reason| (id, Some(reason)))
            }
            _ => None,
        })
        .collect();
    for (id, reason) in wake {
        game.units.get_mut(id).unwrap().resume_attention();
        if let Some(reason) = reason {
            events.push(format!(
                "Unit {} ended Automate Exploration because {reason}",
                id.0
            ));
        }
    }
}
