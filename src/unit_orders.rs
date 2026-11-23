//! Ordinary unit attention and route orders.
use crate::{
    engine::Command,
    ids::{PlayerId, UnitId},
    model::{Game, PlayerKind, StandingOrder, Unit},
    rules::{Domain, Ruleset, UnitClass, UnitDef},
    visibility,
};

mod hold_placement;
pub(crate) mod policy;
mod routes;
pub(crate) use routes::{plan_exploration_route, plan_move_to_route, validate_move_to_endpoint};

pub(crate) fn has_route_domain(rules: &Ruleset, unit: &Unit) -> bool {
    route_definition(rules, unit).is_some()
}

pub(crate) fn route_definition<'r>(rules: &'r Ruleset, unit: &Unit) -> Option<&'r UnitDef> {
    if unit.kind == "spy" || crate::trade::is_trader(&unit.kind) {
        return None;
    }
    rules
        .units
        .get_kind(&unit.kind)
        .filter(|def| matches!(def.domain, Domain::Land | Domain::Sea))
}

/// A checked unit order, prepared against the current game.
pub(crate) struct Plan {
    unit: UnitId,
    effect: OrderEffect,
}

enum OrderEffect {
    Exhaust { order: StandingOrder, fortify: bool },
    Hold,
    Wake,
    Disband,
    Route(StandingOrder),
}

impl Plan {
    /// The engine has already checked ownership, active trade routes, and civilian decisions.
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        id: UnitId,
        unit: &Unit,
        command: &Command,
    ) -> Result<Self, String> {
        let effect = match command {
            Command::MoveTo { destination, .. } => prepare_route(
                rules,
                game,
                id,
                unit,
                StandingOrder::MoveTo {
                    destination: *destination,
                },
            )?,
            Command::AutomateExploration { .. } => {
                prepare_route(rules, game, id, unit, StandingOrder::AutomateExploration)?
            }
            Command::SkipUnit { .. } => prepare_hold(game, id, unit, || {
                hold_placement::overstacked(rules, game, id)
            })?,
            _ => prepare_attention(rules, game, id, unit, command)?,
        };
        Ok(Self { unit: id, effect })
    }

    pub(crate) fn routed_unit(&self) -> Option<UnitId> {
        matches!(self.effect, OrderEffect::Route(_)).then_some(self.unit)
    }

    /// Returns the owner if disbanding eliminated their civilization.
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Option<PlayerId> {
        match self.effect {
            OrderEffect::Exhaust { order, fortify } => {
                let unit = game.units.get_mut(self.unit).unwrap();
                unit.standing_order = order;
                unit.fortified |= fortify;
                unit.movement = crate::MovementPoints::ZERO;
            }
            OrderEffect::Hold => {
                game.units.get_mut(self.unit).unwrap().standing_order = StandingOrder::Hold;
            }
            OrderEffect::Wake => game.units.get_mut(self.unit).unwrap().resume_attention(),
            OrderEffect::Disband => {
                let owner = game.units.get(self.unit).unwrap().owner;
                crate::lifecycle::remove_unit_with_cargo(rules, game, self.unit);
                let player = game.players.get_mut(owner).unwrap();
                if player.kind == PlayerKind::Major
                    && player.cities.is_empty()
                    && player.units.is_empty()
                {
                    crate::lifecycle::eliminate_player(rules, game, owner);
                    return Some(owner);
                }
            }
            OrderEffect::Route(order) => set_route(game, self.unit, order),
        }
        None
    }
}

fn prepare_hold(
    game: &Game,
    id: UnitId,
    unit: &Unit,
    overstacked: impl FnOnce() -> bool,
) -> Result<OrderEffect, String> {
    if crate::air::deployed(game, id) {
        return Err("aircraft on patrol cannot use Skip Turn".into());
    }
    if game.systems.espionage.spies.get(&id).is_some_and(|spy| {
        !matches!(
            spy.status,
            crate::espionage::MissionState::Home | crate::espionage::MissionState::Ready { .. }
        )
    }) {
        return Err("spy must be home or established and ready to use Skip Turn".into());
    }
    if game
        .players
        .get(unit.owner)
        .is_some_and(|player| player.kind == PlayerKind::Major)
    {
        let reason = match unit.standing_order {
            StandingOrder::Hold => "unit has already used Skip Turn",
            StandingOrder::Sleep => "sleeping unit cannot use Skip Turn",
            _ if unit.fortified_turns > 0 => "fortified unit cannot use Skip Turn",
            _ if overstacked() => "an overstacked unit or escort member cannot use Skip Turn",
            _ => return Ok(OrderEffect::Hold),
        };
        return Err(reason.into());
    }
    Ok(OrderEffect::Hold)
}

fn prepare_route(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    order: StandingOrder,
) -> Result<OrderEffect, String> {
    if !has_route_domain(rules, unit) {
        return Err("unit requires a domain-specific movement order".into());
    }
    let group = crate::tactics::escort_group_from(&game.systems.tactics.units, id)?;
    if group.is_some_and(|group| {
        !group.co_located(unit.plot, |peer| game.units.get(peer).map(|unit| unit.plot))
    }) {
        return Err("movement requires all escort members on the same tile".into());
    }
    if let StandingOrder::MoveTo { destination } = order {
        validate_move_to_endpoint(unit.plot, game.board.geometry(), destination, |plot| {
            game.players
                .get(unit.owner)
                .is_some_and(|player| player.known_plots.contains_key(&plot))
        })?;
    }
    Ok(OrderEffect::Route(order))
}

fn set_route(game: &mut Game, id: UnitId, order: StandingOrder) {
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

fn require_movement(unit: &Unit) -> Result<(), String> {
    if unit.movement.is_empty() {
        return Err("unit has no movement".into());
    }
    Ok(())
}

fn prepare_attention(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    command: &Command,
) -> Result<OrderEffect, String> {
    let definition = rules
        .units
        .get_kind(&unit.kind)
        .ok_or("missing unit definition")?;
    if matches!(command, Command::WakeUnit { .. }) {
        return if unit.needs_orders() {
            Err("unit has no standing order".into())
        } else {
            Ok(OrderEffect::Wake)
        };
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
    let can_fortify = definition.can_fortify && !unit.embarked;
    let (order, fortify) = match command {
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
            return Ok(OrderEffect::Disband);
        }
        Command::SleepUnit { .. } => (StandingOrder::Sleep, false),
        Command::AlertUnit { .. } => {
            if !definition.can_alert
                || (definition.domain == Domain::Air
                    && visibility::based_aircraft_alert_sight(rules, game, id).is_none())
            {
                return Err("unit cannot alert".into());
            }
            (StandingOrder::Alert, can_fortify)
        }
        Command::FortifyUnit { .. } | Command::FortifyUntilHealed { .. } => {
            if !can_fortify {
                return Err("unit cannot fortify here".into());
            }
            if matches!(command, Command::FortifyUnit { .. }) {
                (StandingOrder::Fortify, true)
            } else {
                if definition.domain != Domain::Land || definition.class == UnitClass::Religious {
                    return Err("Fortify Until Healed requires a fortifying land unit".into());
                }
                (StandingOrder::HealUntilFull, true)
            }
        }
        Command::RestAndRepair { .. } => {
            if definition.domain != Domain::Sea
                && !(definition.domain == Domain::Land && definition.class == UnitClass::Religious)
            {
                return Err("Rest and Repair requires a naval or religious unit".into());
            }
            (StandingOrder::HealUntilFull, false)
        }
        _ => unreachable!("only attention orders reach their preparation"),
    };
    if order == StandingOrder::HealUntilFull && unit.hp >= 100 {
        return Err("unit is already at full health".into());
    }
    require_movement(unit)?;
    Ok(OrderEffect::Exhaust { order, fortify })
}

fn spots_hostile(
    game: &Game,
    owner: PlayerId,
    sight: &visibility::UnitSight<'_>,
    spots: impl Fn(UnitId, &Unit) -> bool,
) -> bool {
    let candidate_rows = sight.candidate_rows();
    game.units.iter().any(|(target, enemy)| {
        candidate_rows.contains(&enemy.plot)
            && crate::query::at_war(game, owner, enemy.owner)
            && spots(target, enemy)
    })
}

fn alert_spots_hostile(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
    let aircraft = rules
        .units
        .get_kind(&unit.kind)
        .is_some_and(|definition| definition.domain == Domain::Air);
    let sight = if aircraft {
        visibility::based_aircraft_alert_sight(rules, game, id)
    } else {
        visibility::unit_sight(rules, game, id)
    };
    sight.is_some_and(|sight| {
        spots_hostile(game, unit.owner, &sight, |target, enemy| {
            sight.spots_unit(target, enemy)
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
        spots_hostile(game, unit.owner, &sight, |target, enemy| {
            player.visible.contains(&enemy.plot) && sight.spots_unit(target, enemy)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::UnitStore;

    #[test]
    fn routes_use_the_installed_definition_for_named_and_foreign_kinds() {
        let mut authored = Ruleset::default();
        authored
            .units
            .insert("scout_boat".into(), UnitDef::default());
        let mut units = UnitStore::new();
        units.bind_types(&authored);
        let unit = Unit {
            kind: "scout_boat".into(),
            ..Unit::default()
        };
        let id = units.insert(unit.clone());
        let bound = units.get(id).unwrap();
        assert_eq!(
            route_definition(&authored, bound).unwrap().domain,
            Domain::Land
        );

        let mut installed = Ruleset::default();
        installed.units.insert(
            "decoy".into(),
            UnitDef {
                domain: Domain::Air,
                ..UnitDef::default()
            },
        );
        installed.units.insert(
            "scout_boat".into(),
            UnitDef {
                domain: Domain::Sea,
                ..UnitDef::default()
            },
        );
        assert_eq!(
            route_definition(&installed, &unit).unwrap().domain,
            Domain::Sea
        );
        assert_eq!(
            route_definition(&installed, bound).unwrap().domain,
            Domain::Sea
        );

        installed.units.get_mut("scout_boat").unwrap().domain = Domain::Air;
        assert!(!has_route_domain(&installed, bound));
        installed.units.remove("scout_boat");
        assert!(!has_route_domain(&installed, bound));
    }
}
