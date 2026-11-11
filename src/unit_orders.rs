//! Ordinary persistent attention orders for the approximate simulator.
use crate::{
    engine::Command,
    ids::UnitId,
    model::{Game, StandingOrder},
    rules::Ruleset,
};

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
        Command::FortifyUnit { .. } if !definition.can_fortify || unit.embarked => {
            return Err("unit cannot fortify here".into());
        }
        Command::AlertUnit { .. } if !definition.can_alert => {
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
        // Profile rule: deleting a carrier also deletes all aircraft based on it,
        // including deployed patrols. Stable ID order consumes no RNG and uses
        // structural removal, never combat-defeat or evacuation callbacks.
        // Finish cargo removal here so last-unit elimination sees the final roster.
        let cargo: Vec<_> = game
            .systems
            .air
            .aircraft
            .iter()
            .filter_map(|(aircraft, state)| {
                (state.base == crate::air::Base::Carrier(id)).then_some(*aircraft)
            })
            .collect();
        for aircraft in cargo {
            crate::lifecycle::remove_unit(rules, game, aircraft);
        }
        crate::lifecycle::remove_unit(rules, game, id);
        return;
    }
    let unit = game.units.get_mut(id).unwrap();
    unit.standing_order = match command {
        Command::SleepUnit { .. } => StandingOrder::Sleep,
        Command::AlertUnit { .. } => StandingOrder::Alert,
        Command::FortifyUnit { .. } => StandingOrder::Fortify,
        Command::WakeUnit { .. } => StandingOrder::None,
        _ => unreachable!(),
    };
    if !matches!(command, Command::WakeUnit { .. }) {
        if matches!(
            command,
            Command::FortifyUnit { .. } | Command::AlertUnit { .. }
        ) && rules.units[&unit.kind].can_fortify
            && !unit.embarked
        {
            unit.fortified = true;
        }
        unit.movement = crate::MovementPoints::ZERO;
    }
}

/// Local sight only: other units, cities and shared empire sight cannot wake Alert.
pub(crate) fn reconcile(rules: &Ruleset, game: &mut Game) {
    let wake: Vec<_> = game
        .units
        .iter()
        .filter(|(id, unit)| {
            unit.standing_order == StandingOrder::Alert
                && crate::visibility::unit_sight(rules, game, *id).is_some_and(|sight| {
                    game.units.iter().any(|(target, enemy)| {
                        crate::query::at_war(game, unit.owner, enemy.owner) && sight.spots(target)
                    })
                })
        })
        .map(|(id, _)| id)
        .collect();
    for id in wake {
        game.units.get_mut(id).unwrap().standing_order = StandingOrder::None;
    }
}
