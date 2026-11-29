//! Ordinary unit attention and route orders.
use std::collections::BTreeSet;

use crate::model::UnitKind;
use crate::{
    engine::Command,
    ids::{PlayerId, UnitId},
    model::{Game, PlayerKind, StandingOrder, Unit, WaitingActivity, WaitingOperation},
    rules::{Domain, Ruleset, UnitClass, UnitDef},
    territory::{self, Territory},
    visibility,
};

pub(crate) mod hold_placement;
pub(crate) mod policy;
use policy::{Kind, Order};
mod routes;
pub(crate) use routes::{
    PlannedRoute, plan_exploration_route, plan_move_to_route, stock_attack_origins,
    stock_free_city_wander_destinations, stock_operation_reachable_arrivals,
    stock_operation_reachable_plots, validate_move_to_endpoint,
};

pub(crate) fn has_route_domain(rules: &Ruleset, unit: &Unit) -> bool {
    route_definition(rules, unit).is_some()
}

pub(crate) fn stock_free_city_wander_home(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
) -> Option<crate::ids::CityId> {
    if game.players.get(actor)?.kind != PlayerKind::FreeCities {
        return None;
    }
    let unit = game.units.get(id)?;
    if unit.owner != actor
        || unit.hp <= 0
        || unit.embarked
        || !unit.needs_orders()
        || route_definition(rules, unit)?.domain != Domain::Land
        || !crate::tactics::military_kind(rules, unit.kind)
        || crate::query::remaining_movement(rules, game, id).is_empty()
    {
        return None;
    }
    let home = *game.systems.npc.free_city_defenders.get(&id)?;
    (game.cities.get(home)?.owner == actor).then_some(home)
}

pub(crate) fn route_definition<'r>(rules: &'r Ruleset, unit: &Unit) -> Option<&'r UnitDef> {
    if unit.kind == UnitKind::Spy || crate::trade::is_trader(unit.kind) {
        return None;
    }
    rules
        .units
        .get(unit.kind)
        .filter(|def| matches!(def.domain, Domain::Land | Domain::Sea))
}

/// A checked unit order, prepared against the current game.
pub(crate) struct Plan {
    unit: UnitId,
    effect: OrderEffect,
}

enum OrderEffect {
    Wait { order: StandingOrder, fortify: bool },
    Hold,
    Wake,
    Disband { owner: PlayerId },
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
                    allow_attack: game
                        .players
                        .get(unit.owner)
                        .is_some_and(|player| player.visible.contains(destination)),
                },
            )?,
            _ => {
                let order = Order::from_command(command).expect("expected a unit order");
                prepare_order(rules, game, id, unit, order.kind, || {
                    hold_placement::overstacked(rules, game, id)
                })?
            }
        };
        Ok(Self { unit: id, effect })
    }

    pub(crate) fn routed_unit(&self) -> Option<UnitId> {
        matches!(self.effect, OrderEffect::Route(_)).then_some(self.unit)
    }

    pub(crate) fn prepare_unplaced_disband(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        id: UnitId,
    ) -> Result<Self, String> {
        let unit = game
            .units
            .unplaced(id)
            .filter(|unit| unit.owner == actor)
            .ok_or("unit is not owned")?;
        if crate::trade::is_active_trader(game, id) {
            return Err("unit is not owned".into());
        }
        if rules.units.get(unit.kind).is_none() {
            return Err("missing unit definition".into());
        }
        check_attention_status(game, id)?;
        let effect = prepare_disband(rules, game, id, unit.owner, unit.kind, unit.hp())?;
        Ok(Self { unit: id, effect })
    }

    /// Returns the owner if disbanding eliminated their civilization.
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Option<PlayerId> {
        match self.effect {
            OrderEffect::Wait { order, fortify } => {
                let unit = game.units.get_mut(self.unit).unwrap();
                unit.standing_order = order;
                if let StandingOrder::Waiting {
                    activity: WaitingActivity::Operation,
                    operation: Some(operation),
                } = order
                {
                    continue_operation(rules, game, self.unit, operation, true);
                }
            }
            OrderEffect::Hold => {
                game.units.get_mut(self.unit).unwrap().standing_order = StandingOrder::Hold;
            }
            OrderEffect::Wake => game.units.get_mut(self.unit).unwrap().resume_attention(),
            OrderEffect::Disband { owner } => {
                let defeated = crate::lifecycle::remove_unit_with_cargo(rules, game, self.unit);
                {
                    return defeated.then_some(owner);
                }
            }
            OrderEffect::Route(order) => set_route(game, self.unit, order),
        }
        None
    }
}

fn prepare_order(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    kind: Kind,
    overstacked: impl FnOnce() -> bool,
) -> Result<OrderEffect, String> {
    match kind {
        Kind::Skip => prepare_hold(game, id, unit, overstacked),
        Kind::AutomateExploration => {
            prepare_route(rules, game, id, unit, StandingOrder::AutomateExploration)
        }
        _ => prepare_attention(rules, game, id, unit, kind, overstacked),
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
            StandingOrder::Waiting {
                activity: WaitingActivity::Hold,
                ..
            } => "unit has a held order",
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
    if group.is_some() && order == StandingOrder::AutomateExploration {
        return Err("a unit in an Escort Formation cannot automate exploration".into());
    }
    if group.is_some_and(|group| {
        !group.co_located(unit.plot, |peer| game.units.get(peer).map(|unit| unit.plot))
    }) {
        return Err("movement requires all escort members on the same tile".into());
    }
    if let StandingOrder::MoveTo { destination, .. } = order {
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
    if order == StandingOrder::AutomateExploration {
        game.bookkeeping.exploring_units.insert(id);
    }
}

pub(crate) fn deactivate(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let orders: Vec<_> = game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .filter_map(|id| {
            let unit = game.units.get(id).unwrap();
            let (activity, operation) = waiting_operation(rules, unit)?;
            Some((id, activity, operation?))
        })
        .collect();
    for (id, activity, operation) in orders {
        let newly_prepared = activity != WaitingActivity::Operation;
        if newly_prepared {
            let unit = game.units.get(id).unwrap();
            let command = match operation {
                WaitingOperation::Alert => Command::AlertUnit { unit: id },
                WaitingOperation::Fortify => Command::FortifyUnit { unit: id },
                WaitingOperation::FortifyUntilHealed => Command::FortifyUntilHealed { unit: id },
                WaitingOperation::RestAndRepair => Command::RestAndRepair { unit: id },
            };
            if Plan::prepare(rules, game, id, unit, &command).is_err() {
                if activity != WaitingActivity::Hold || !has_moved(rules, game, id, unit) {
                    cancel_waiting_operation(game.units.get_mut(id).unwrap(), activity);
                }
                continue;
            }
            let ready = !unit.movement.is_empty();
            game.units.get_mut(id).unwrap().standing_order = waiting_order(operation, ready);
            if !ready {
                continue;
            }
        }
        continue_operation(rules, game, id, operation, newly_prepared);
    }
}

pub(crate) fn release_round_waiting(unit: &mut Unit, major: bool) {
    if unit.waiting() == Some((WaitingActivity::Heal, None)) && (!major || unit.hp >= 100) {
        unit.resume_attention();
        return;
    }
    if !major && unit.fortified_turns > 0 {
        return;
    }
    match unit.standing_order {
        StandingOrder::Hold => unit.resume_attention(),
        StandingOrder::Waiting {
            activity: WaitingActivity::Hold,
            operation,
        } => {
            unit.standing_order =
                operation.map_or(StandingOrder::None, |operation| StandingOrder::Waiting {
                    activity: WaitingActivity::Awake,
                    operation: Some(operation),
                });
        }
        _ => {}
    }
}

pub(crate) fn wake_after_round_healing(rules: &Ruleset, unit: &mut Unit) {
    if let Some((activity, Some(WaitingOperation::FortifyUntilHealed))) =
        waiting_operation(rules, unit)
    {
        complete_waiting_operation(unit, activity);
    }
}

fn complete_waiting_operation(unit: &mut Unit, activity: WaitingActivity) {
    match activity {
        WaitingActivity::Awake | WaitingActivity::Operation | WaitingActivity::Heal => {
            unit.resume_attention();
        }
        WaitingActivity::Hold => unit.standing_order = StandingOrder::Hold,
        WaitingActivity::Sentry => {
            unit.standing_order = StandingOrder::Waiting {
                activity,
                operation: None,
            };
        }
    }
}

fn cancel_waiting_operation(unit: &mut Unit, activity: WaitingActivity) {
    if activity == WaitingActivity::Sentry {
        unit.resume_attention();
    } else {
        complete_waiting_operation(unit, activity);
    }
}

fn continue_operation(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    operation: WaitingOperation,
    newly_prepared: bool,
) {
    let unit = game.units.get(id).unwrap();
    if !unit.movement.is_empty() {
        update_operation(rules, game, id, operation);
    }
    if operation == WaitingOperation::Fortify && game.units.get(id).unwrap().fortified_turns >= 2 {
        game.units.get_mut(id).unwrap().standing_order = StandingOrder::Waiting {
            activity: WaitingActivity::Sentry,
            operation: None,
        };
    } else if operation != WaitingOperation::Alert || !newly_prepared {
        // Alert preparation already checked the same sight and occupancy.
        // The continuation above changes only activity and fortification.
        check_waiting_operation(rules, game, id, false);
    }
}

fn update_operation(rules: &Ruleset, game: &mut Game, id: UnitId, operation: WaitingOperation) {
    let unit = game.units.get(id).unwrap();
    if operation == WaitingOperation::RestAndRepair {
        if unit.hp < 100 {
            game.units.get_mut(id).unwrap().movement = crate::MovementPoints::ZERO;
        }
        return;
    }

    let can_fortify = !unit.embarked
        && rules
            .units
            .get(unit.kind)
            .is_some_and(|definition| definition.can_fortify);
    if operation != WaitingOperation::Fortify && !can_fortify {
        return;
    }
    if operation != WaitingOperation::Alert && has_moved(rules, game, id, unit) {
        return;
    }

    let unit = game.units.get_mut(id).unwrap();
    if unit.fortified_turns < 2 {
        unit.fortified = true;
        unit.fortified_turns += 1;
    } else if operation == WaitingOperation::Alert {
        unit.standing_order = StandingOrder::Waiting {
            activity: WaitingActivity::Sentry,
            operation: Some(operation),
        };
    }
}

fn has_moved(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
    let support = if rules
        .units
        .get(unit.kind)
        .is_some_and(|definition| definition.domain == Domain::Air)
    {
        0
    } else {
        let owner = game.players.get(unit.owner).unwrap();
        crate::unit_auras::start_movement_bonuses(rules, game, unit.owner, &owner.units)
            .get(&unit.plot)
            .copied()
            .unwrap_or(0)
    };
    unit.movement
        < crate::readiness::movement_allowance(rules, game, id).with_whole_bonus(i32::from(support))
}

fn waiting_order(operation: WaitingOperation, ready: bool) -> StandingOrder {
    StandingOrder::Waiting {
        activity: if ready {
            WaitingActivity::Operation
        } else {
            WaitingActivity::Hold
        },
        operation: Some(operation),
    }
}

fn waiting_operation(
    rules: &Ruleset,
    unit: &Unit,
) -> Option<(WaitingActivity, Option<WaitingOperation>)> {
    if unit.standing_order == StandingOrder::HealUntilFull
        && rules.units.get(unit.kind).is_some_and(|definition| {
            definition.domain == Domain::Sea || definition.class == UnitClass::Religious
        })
    {
        return Some((
            WaitingActivity::Operation,
            Some(WaitingOperation::RestAndRepair),
        ));
    }
    unit.waiting()
}

pub(crate) fn clear_defender_operations(rules: &Ruleset, unit: &mut Unit) {
    if unit.standing_order.automates_movement() {
        unit.resume_attention();
    } else if let Some((activity, Some(_))) = waiting_operation(rules, unit) {
        cancel_waiting_operation(unit, activity);
    }
}

pub(crate) fn wake_sentry_after_defense(_rules: &Ruleset, unit: &mut Unit) {
    if unit.is_on_sentry() {
        unit.resume_attention();
    }
}

fn recovery_territory(game: &Game, unit: &Unit) -> Territory {
    territory::from_game(
        game,
        unit.owner,
        game.board.get(unit.plot).and_then(|tile| tile.owner),
    )
}

fn recovery_forbidden(rules: &Ruleset, game: &Game, unit: &Unit, territory: Territory) -> bool {
    !crate::ordinary_content::can_heal_in_territory(rules, game, unit.owner, territory)
}

fn can_rest_and_repair(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: &UnitDef,
) -> bool {
    let territory = recovery_territory(game, unit);
    if recovery_forbidden(rules, game, unit, territory) {
        return false;
    }
    let resource_available = definition
        .resource_cost
        .as_ref()
        .filter(|cost| cost.acquisition > 0)
        .is_none_or(|cost| {
            crate::civilization::complete::unit_resource_exempt(game, id)
                || game
                    .players
                    .get(unit.owner)
                    .and_then(|player| player.resources.get(cost.resource))
                    .is_some_and(|&stock| stock > 0)
        });
    resource_available
        && crate::engine::stock_rest_healing_estimate(
            rules,
            game,
            id,
            unit,
            definition.domain,
            territory,
        ) > 0
}

fn check_attention_status(game: &Game, id: UnitId) -> Result<(), String> {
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
    Ok(())
}

fn prepare_disband(
    _rules: &Ruleset,
    game: &Game,
    id: UnitId,
    owner: PlayerId,
    kind: UnitKind,
    hp: i32,
) -> Result<OrderEffect, String> {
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
    if hp != 100 {
        return Err("disband requires full health".into());
    }
    if kind == UnitKind::GreatProphet {
        return Err("Great Prophets cannot use Delete Unit".into());
    }
    if crate::diplomacy::is_levied_unit(game, id) {
        return Err("cannot disband levied units".into());
    }
    Ok(OrderEffect::Disband { owner })
}

fn prepare_attention(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    kind: Kind,
    overstacked: impl FnOnce() -> bool,
) -> Result<OrderEffect, String> {
    let definition = rules
        .units
        .get(unit.kind)
        .ok_or("missing unit definition")?;
    if kind == Kind::Wake {
        return if unit.needs_orders() {
            Err("unit has no standing order".into())
        } else if !unit.can_wake() {
            Err("unit's current activity cannot be woken".into())
        } else {
            Ok(OrderEffect::Wake)
        };
    }
    check_attention_status(game, id)?;
    let can_fortify = definition.can_fortify && !unit.embarked;

    let combat = || crate::tactics::military_kind(rules, unit.kind);
    let land_combat = || definition.domain == Domain::Land && !unit.embarked && combat();
    let stacking_blocks = || {
        unit.fortified_turns == 0
            && game
                .players
                .get(unit.owner)
                .is_some_and(|player| player.kind == PlayerKind::Major)
            && overstacked()
    };
    let (legacy_order, fortify, operation) = match kind {
        Kind::Disband => {
            return prepare_disband(rules, game, id, unit.owner, unit.kind, unit.hp);
        }
        Kind::Sleep => {
            if unit.is_waiting() || land_combat() {
                return Err("unit cannot use Sleep in its current state".into());
            }
            if stacking_blocks() {
                return Err("an overstacked unit or escort member cannot use Sleep".into());
            }
            (StandingOrder::Sleep, false, None)
        }
        Kind::Alert => {
            if !definition.can_alert
                || (definition.domain == Domain::Air
                    && visibility::based_aircraft_alert_sight(rules, game, id).is_none())
            {
                return Err("unit cannot alert".into());
            }
            {
                if unit.embarked || !combat() {
                    return Err("unit cannot alert here".into());
                }
                if stacking_blocks() {
                    return Err("an overstacked unit or escort member cannot alert".into());
                }
                if alert_spots_hostile(rules, game, id, unit, false) {
                    return Err("unit sees a hostile unit".into());
                }
            }
            (
                StandingOrder::Alert,
                can_fortify,
                Some(WaitingOperation::Alert),
            )
        }
        Kind::Fortify | Kind::FortifyUntilHealed => {
            if !can_fortify {
                return Err("unit cannot fortify here".into());
            }
            let until_healed = kind == Kind::FortifyUntilHealed;
            if until_healed
                && (definition.domain != Domain::Land || definition.class == UnitClass::Religious)
            {
                return Err("Fortify Until Healed requires a fortifying land unit".into());
            }
            {
                if unit.is_waiting() {
                    return Err("wake the unit before ordering fortification".into());
                }
                if stacking_blocks() {
                    return Err("an overstacked unit or escort member cannot fortify".into());
                }
                if until_healed
                    && unit.hp < 100
                    && recovery_forbidden(rules, game, unit, recovery_territory(game, unit))
                {
                    return Err("unit cannot heal in this territory".into());
                }
            }
            if until_healed {
                (
                    StandingOrder::HealUntilFull,
                    true,
                    Some(WaitingOperation::FortifyUntilHealed),
                )
            } else {
                (
                    StandingOrder::Fortify,
                    true,
                    Some(WaitingOperation::Fortify),
                )
            }
        }
        Kind::RestAndRepair => {
            {
                if unit.kind == UnitKind::GreatProphet || land_combat() {
                    return Err("unit cannot use Rest and Repair".into());
                }
                if unit.is_waiting() {
                    return Err("wake the unit before ordering Rest and Repair".into());
                }
                if unit.hp < 100 && !can_rest_and_repair(rules, game, id, unit, definition) {
                    return Err("unit cannot recover here with its current resource access".into());
                }
            }
            (
                StandingOrder::HealUntilFull,
                false,
                Some(WaitingOperation::RestAndRepair),
            )
        }
        Kind::Skip | Kind::Wake | Kind::AutomateExploration => {
            unreachable!("only attention orders reach their preparation")
        }
    };
    if legacy_order == StandingOrder::HealUntilFull && unit.hp >= 100 {
        return Err("unit is already at full health".into());
    }
    let order = {
        operation.map_or(legacy_order, |operation| {
            let ready = !unit.movement.is_empty()
                || unit.waiting() == Some((WaitingActivity::Operation, None));
            waiting_order(operation, ready)
        })
    };
    Ok(OrderEffect::Wait { order, fortify })
}

fn spots_hostile(
    game: &Game,
    owner: PlayerId,
    sight: &visibility::UnitSight<'_>,
    spots: impl Fn(UnitId, &Unit) -> bool,
) -> bool {
    let occupied = game.units.units_by_plot();
    let Some((first, last_occupied)) = occupied.bounds() else {
        return false;
    };
    let mut next_occupied = first;
    sight.any_candidate_span(first..=last_occupied, |first, last| {
        if next_occupied > last {
            return false;
        }
        for (plot, residents) in occupied.range(first.max(next_occupied), last_occupied) {
            if plot > last {
                // Empty spans before this plot can skip the occupancy lookup.
                next_occupied = plot;
                break;
            }
            if residents.iter().any(|&target| {
                let enemy = game.units.get(target).unwrap();
                crate::query::at_war(game, owner, enemy.owner) && spots(target, enemy)
            }) {
                return true;
            }
        }
        false
    })
}

fn alert_spots_hostile(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    starting_turn: bool,
) -> bool {
    let aircraft = rules
        .units
        .get(unit.kind)
        .is_some_and(|definition| definition.domain == Domain::Air);
    let sight = if aircraft {
        visibility::based_aircraft_alert_sight(rules, game, id)
    } else {
        visibility::unit_sight(rules, game, id)
    };
    sight.is_some_and(|sight| {
        spots_hostile(game, unit.owner, &sight, |target, enemy| {
            {
                enemy.hp > 0
                    && sight.sees_plot(enemy.plot)
                    && if starting_turn && !aircraft {
                        // The observer provides current plot sight before decisions are published.
                        visibility::detects_foreign_unit(
                            rules,
                            game,
                            unit.owner,
                            (target, enemy),
                            None,
                        )
                    } else {
                        visibility::unit_visible(rules, game, unit.owner, target)
                    }
            }
        })
    })
}

pub(crate) fn check_starting_orders(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let units = game.players.get(actor).unwrap().units.clone();
    for id in units {
        check_waiting_operation(rules, game, id, true);
    }
}

fn check_waiting_operation(rules: &Ruleset, game: &mut Game, id: UnitId, starting_turn: bool) {
    let unit = game.units.get(id).unwrap();
    let Some((activity, Some(operation))) = waiting_operation(rules, unit) else {
        return;
    };
    match operation {
        WaitingOperation::Alert if alert_spots_hostile(rules, game, id, unit, starting_turn) => {
            cancel_waiting_operation(game.units.get_mut(id).unwrap(), activity);
        }
        WaitingOperation::FortifyUntilHealed | WaitingOperation::RestAndRepair
            if unit.hp >= 100
                || recovery_forbidden(rules, game, unit, recovery_territory(game, unit)) =>
        {
            complete_waiting_operation(game.units.get_mut(id).unwrap(), activity);
        }
        _ => {}
    }
}

/// Evaluate only danger or completion already disclosed to the owner.
pub(crate) fn exploration_stop_reason(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
) -> Option<&'static str> {
    if crate::tactics::is_escorted(game, id) {
        return Some("the unit is in an Escort Formation");
    }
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

fn automated_explorers(game: &Game) -> impl Iterator<Item = (UnitId, &Unit)> {
    game.units
        .iter()
        .filter(|(_, unit)| unit.standing_order == StandingOrder::AutomateExploration)
}

pub(crate) fn exploring_units(game: &Game) -> BTreeSet<UnitId> {
    automated_explorers(game).map(|(id, _)| id).collect()
}

pub(crate) fn reconcile(rules: &Ruleset, game: &mut Game, events: &mut Vec<String>, managed: bool) {
    if managed {
        let exploring = &mut game.bookkeeping.exploring_units;
        if exploring.is_empty() {
            return;
        }
        exploring.retain(|&id| {
            game.units
                .get(id)
                .is_some_and(|unit| unit.standing_order == StandingOrder::AutomateExploration)
        });
    }
    let stop =
        |(id, unit)| exploration_stop_reason(rules, game, id, unit).map(|reason| (id, reason));
    let wake: Vec<_> = if managed {
        game.bookkeeping
            .exploring_units
            .iter()
            .map(|&id| (id, game.units.get(id).unwrap()))
            .filter_map(stop)
            .collect()
    } else {
        automated_explorers(game).filter_map(stop).collect()
    };
    for (id, reason) in wake {
        game.units.get_mut(id).unwrap().resume_attention();
        if managed {
            game.bookkeeping.exploring_units.remove(&id);
        }
        events.push(format!(
            "Unit {} ended Automate Exploration because {reason}",
            id.0
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::UnitStore;

    #[test]
    fn standing_order_sight_tracks_placed_units_across_the_map_seam() {
        use crate::{
            ids::PlotId,
            model::{HeldUnitFacts, MapSize, UnplacedUnit},
            setup::{GameConfig, MapProfile, new_game},
        };

        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                map_size: MapSize::Duel,
                map_profile: MapProfile::Pangaea,
                width: 44,
                height: 26,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        game.units = UnitStore::new_stock();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
        }
        let owner = PlayerId(0);
        let rival = PlayerId(1);
        let home = PlotId(10 * game.board.width);
        let across = PlotId(home.0 + game.board.width - 1);
        let far = PlotId(20 * game.board.width);
        assert_eq!(game.board.distance(home, across), Some(1));
        game.diplomacy.relation_mut(owner, rival).at_war = true;
        game.players.get_mut(owner).unwrap().visible = [across].into();

        let mut place = |owner, kind, plot, hp| {
            let id = game.units.insert(Unit {
                kind,
                owner,
                plot,
                hp,
                ..Default::default()
            });
            game.players.get_mut(owner).unwrap().units.push(id);
            id
        };
        let observer = place(owner, UnitKind::Warrior, home, 100);
        place(rival, UnitKind::Spy, across, 100);
        let warrior = place(rival, UnitKind::Warrior, far, 0);
        game.units.insert_unplaced(UnplacedUnit {
            kind: UnitKind::Fighter,
            owner: rival,
            ..Default::default()
        });
        let alert = |game: &Game, starting_turn| {
            alert_spots_hostile(
                &rules,
                game,
                observer,
                game.units.get(observer).unwrap(),
                starting_turn,
            )
        };
        let exploration = |game: &Game| {
            exploration_stop_reason(&rules, game, observer, game.units.get(observer).unwrap())
        };

        assert!(!alert(&game, false));
        assert_eq!(exploration(&game), None);
        game.units.get_mut(warrior).unwrap().plot = across;
        assert!(!alert(&game, false));
        assert_eq!(exploration(&game), Some("a hostile unit is in sight"));
        game.units.get_mut(warrior).unwrap().hp = 100;
        assert!(alert(&game, false));
        game.players.get_mut(owner).unwrap().visible.clear();
        assert!(!alert(&game, false));
        assert!(alert(&game, true));
        assert_eq!(exploration(&game), None);

        game.players.get_mut(owner).unwrap().visible.insert(across);
        game.units
            .remove_with_delayed_owner_slot(warrior, HeldUnitFacts::default());
        game.players
            .get_mut(rival)
            .unwrap()
            .units
            .retain(|id| *id != warrior);
        assert!(!alert(&game, true));
        assert_eq!(exploration(&game), None);
    }

    #[test]
    fn routes_use_the_current_ruleset_definition() {
        let mut authored = Ruleset::default();
        authored.units.insert(UnitKind::Scout, UnitDef::default());
        let mut units = UnitStore::new();
        let unit = Unit {
            kind: UnitKind::Scout,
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
            UnitKind::Builder,
            UnitDef {
                domain: Domain::Air,
                ..UnitDef::default()
            },
        );
        installed.units.insert(
            UnitKind::Scout,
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

        installed.units.get_mut(UnitKind::Scout).unwrap().domain = Domain::Air;
        assert!(!has_route_domain(&installed, bound));
        installed.units.remove(UnitKind::Scout);
        assert!(!has_route_domain(&installed, bound));
    }
}
