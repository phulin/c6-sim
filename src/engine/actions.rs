use super::*;
use crate::research::{self, ResearchKind};
use crate::{
    civilization::{self, ContentKind},
    query,
    research_boosts::{self, Event as BoostEvent, Historical},
    rules::{Domain, Requirements, Ruleset},
};
use std::{borrow::Borrow, collections::BTreeSet};

pub(super) fn requirements(game: &Game, actor: PlayerId, r: &Requirements) -> bool {
    let p = game.players.get(actor).unwrap();
    r.technology
        .as_ref()
        .is_none_or(|k| p.technologies.contains(k))
        && r.civic.as_ref().is_none_or(|k| p.civics.contains(k))
        && r.resource
            .as_ref()
            .is_none_or(|k| p.resources.get(k).copied().unwrap_or(0) > 0)
}
fn own_unit(game: &Game, actor: PlayerId, id: UnitId) -> Result<&Unit, String> {
    game.units
        .get(id)
        .filter(|u| {
            u.owner == actor
                && !crate::tactics::unit_pending(game, id)
                && !crate::trade::is_active_trader(game, id)
        })
        .ok_or("unit is not owned".into())
}
fn own_city(game: &Game, actor: PlayerId, id: CityId) -> Result<&City, String> {
    game.cities
        .get(id)
        .filter(|c| c.owner == actor)
        .ok_or("city is not owned".into())
}
fn require(ok: bool, message: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(message.into()) }
}
fn target_data(game: &Game, target: &AttackTarget) -> Result<(PlayerId, PlotId, i32), String> {
    match target {
        AttackTarget::Unit(id) => game.units.get(*id).map(|u| (u.owner, u.plot, u.hp)),
        AttackTarget::City(id) => game.cities.get(*id).map(|c| (c.owner, c.plot, c.hp)),
    }
    .ok_or("target does not exist".into())
}
/// A single-use operation prepared against the current game. Plans carry their
/// own validated payloads, while legacy commands retain the original input.
#[allow(clippy::large_enum_variant)]
pub(super) enum PreparedAction<'r, C> {
    Attack {
        attacker: UnitId,
        target: AttackTarget,
        method: crate::tactics::AttackMethod,
    },
    FoundCity {
        settler: UnitId,
        plot: PlotId,
        name: String,
    },
    Move {
        attempt: MovementAttempt,
        plan: query::movement::StepPlan,
    },
    AirPillage {
        plan: crate::air::AirPillagePlan,
    },
    Airlift {
        plan: crate::air::AirliftPlan,
    },
    SelectProduction(crate::production::SelectionPlan),
    Purchase {
        city: CityId,
        item: Production,
        currency: Currency,
        currency_cost: i32,
        resource_payment: Option<crate::unit_economy::ResourcePayment>,
        placement: CompletionPlacement,
    },
    Upgrade {
        unit: UnitId,
        plan: crate::unit_economy::UpgradePlan<'r>,
    },
    Work(workers::Plan),
    Harvest(harvest::Plan<'r>),
    RemoveImprovement(harvest::RemovalPlan),
    Espionage(crate::espionage::Plan),
    Legacy(C),
}

pub(super) struct MovementAttempt {
    unit: UnitId,
    from: PlotId,
    to: PlotId,
}

impl MovementAttempt {
    // Transition callbacks can remove or relocate the initiating unit.
    pub(super) fn finish(self, game: &Game) -> MovementOutcome {
        let unit = game.units.get(self.unit);
        MovementOutcome {
            unit: self.unit,
            from: self.from,
            attempted: self.to,
            remaining: unit.map(|u| u.movement),
            result: match unit {
                Some(u) if u.plot != self.from => MovementResult::Moved { to: u.plot },
                Some(_) => MovementResult::Stopped,
                None => MovementResult::UnitRemoved,
            },
        }
    }
}

pub(super) struct AppliedAction {
    pub events: Vec<String>,
    pub movement: Option<MovementAttempt>,
}

pub(super) enum CompletionPlacement {
    Default,
    Unit(PlotId),
    PurchasedDistrict(query::construction::DistrictPurchaseSite),
}

pub(super) fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    prepare(rules, game, actor, cmd).map(|_| ())
}

pub(super) fn prepare<'r, C: Borrow<Command>>(
    rules: &'r Ruleset,
    game: &Game,
    actor: PlayerId,
    command: C,
) -> Result<PreparedAction<'r, C>, String> {
    let cmd = command.borrow();
    let p = game.players.get(actor).ok_or("player does not exist")?;
    let mut blocking = blocking_obligations(rules, game, actor);
    if let Some(priority) = blocking.clone().map(|need| need.priority()).max()
        && let Some(message) = priority.blocking_message()
    {
        require(
            blocking.any(|need| priority.resolved_by(&need, cmd)),
            message,
        )?;
    }
    match cmd {
        Command::MoveUnit { unit, to } => {
            let u = own_unit(game, actor, *unit)?;
            require(u.kind != "spy", "use Espionage commands for spies")?;
            require(
                rules.units[&u.kind].domain != Domain::Air,
                "use Air commands for aircraft",
            )?;
            require(!u.movement.is_empty(), "unit has no movement")?;
            let plan = query::movement::prepare_step(rules, game, *unit, *to)?;
            return Ok(PreparedAction::Move {
                attempt: MovementAttempt {
                    unit: *unit,
                    from: u.plot,
                    to: *to,
                },
                plan,
            });
        }
        Command::Attack {
            attacker,
            target,
            mode,
        } => {
            let u = own_unit(game, actor, *attacker)?;
            let d = rules.units.get(&u.kind).ok_or("unknown attacker kind")?;
            require(u.kind != "spy", "use Espionage commands for spies")?;
            require(d.domain != Domain::Air, "use Air commands for aircraft")?;
            let (owner, plot, _) = target_data(game, target)?;
            require(
                owner != actor && query::at_war(game, actor, owner),
                "target must be at war",
            )?;
            require(p.visible.contains(&plot), "target is not visible")?;
            if let AttackTarget::Unit(t) = target {
                require(
                    crate::tactics::support_attack_allowed(rules, game, *attacker, *t),
                    "support is protected by its military defender",
                )?;
                require(
                    crate::visibility::unit_visible(rules, game, actor, *t),
                    "target unit is concealed",
                )?;
                require(
                    crate::air::direct_target_allowed(rules, game, *attacker, *t, *mode),
                    "aircraft require a ranged attack against an exposed patrol",
                )?;
                require(
                    !matches!(
                        rules.units[&game.units.get(*t).unwrap().kind].class,
                        crate::rules::UnitClass::Religious | crate::rules::UnitClass::Civilian
                    ),
                    "use CaptureCivilian for civilians or theological combat for religious units",
                )?;
            }
            require(
                !u.movement.is_empty() && u.attacks_remaining > 0,
                "unit cannot attack",
            )?;
            require(
                d.attack_modes.contains(mode),
                "unit does not support attack mode",
            )?;
            let stats = query::unit_stats(rules, game, *attacker).unwrap();
            require(
                match mode {
                    AttackMode::Melee => stats.melee,
                    AttackMode::Ranged => stats.ranged,
                    AttackMode::Bombard => stats.bombard,
                } > 0,
                "attack mode has no strength",
            )?;
            let ranged = *mode != AttackMode::Melee;
            if ranged && query::unit_stats(rules, game, *attacker).unwrap().range <= 2 {
                match crate::geography::actor_line_of_sight(game, actor, u.plot, plot) {
                    crate::geography::Sight::Clear => {}
                    crate::geography::Sight::Blocked => return Err("ranged target obscured".into()),
                    crate::geography::Sight::Unconfirmed => {
                        return Err("ranged line of sight unconfirmed".into());
                    }
                }
            }
            require(
                crate::tactics::can_attack_after_moving(rules, game, *attacker),
                "unit cannot attack after moving",
            )?;
            require(
                (d.melee > 0 || ranged)
                    && !matches!(
                        d.class,
                        crate::rules::UnitClass::Support
                            | crate::rules::UnitClass::Civilian
                            | crate::rules::UnitClass::Religious
                    ),
                "unit cannot initiate military combat",
            )?;
            require(
                game.board.distance(u.plot, plot).is_some_and(|n| {
                    n <= if ranged {
                        query::unit_stats(rules, game, *attacker).unwrap().range
                    } else {
                        1
                    }
                }),
                "target out of range",
            )?;
            if !ranged {
                require(
                    !crate::cliffs::blocked(rules, game, *attacker, plot),
                    "cliff blocks land assault",
                )?;
                if crate::bridges::deck(rules, game, plot)
                    && let AttackTarget::Unit(target_id) = target
                {
                    let enemy = game.units.get(*target_id).ok_or("unknown target")?;
                    let arriving_deck = d.domain == Domain::Land
                        && !crate::bridges::embarked_after(rules, game, u, plot);
                    require(
                        arriving_deck
                            == crate::bridges::deck_unit(rules, &enemy.kind, enemy.embarked),
                        "melee target is on the other bridge surface",
                    )?;
                }
                let capabilities = query::movement_capabilities(rules, game, *attacker)
                    .ok_or("unknown movement capabilities")?;
                require(
                    capabilities.domain != Domain::Land
                        || u.embarked
                        || !crate::bridges::deck(rules, game, u.plot)
                        || game.board.get(plot).is_some_and(query::is_water)
                        || crate::bridges::land_edge(rules, game, u.plot, plot),
                    "land attack does not follow the bridge connection",
                )?;
                require(
                    capabilities.domain != Domain::Sea
                        || crate::canals::naval_edge(rules, game, u.plot, plot),
                    "naval attack does not follow the Canal connection",
                )?;
                require(
                    game.board.get(plot).is_some_and(|tile| {
                        (capabilities.domain == Domain::Land
                            && !u.embarked
                            && crate::bridges::land_edge(rules, game, u.plot, plot))
                            || query::terrain_entry_allowed_with_passage(
                                &capabilities,
                                tile,
                                crate::canals::naval_passage(rules, game, plot),
                            )
                    }),
                    "melee target terrain is impassable",
                )?;
            }
            if matches!(target, AttackTarget::City(_)) && ranged {
                require(
                    target_data(game, target)?.2 > 1,
                    "ranged attacks cannot capture cities",
                )?;
            }
            return Ok(PreparedAction::Attack {
                attacker: *attacker,
                target: target.clone(),
                method: (*mode).into(),
            });
        }
        Command::FoundCity { settler, name } => {
            own_unit(game, actor, *settler)?;
            let assessment = crate::founding::assess(rules, game, actor, *settler)
                .ok_or("unit cannot found a city")?;
            if let Some(blocker) = assessment.blocker {
                return Err(blocker.message().into());
            }
            require(
                !name.trim().is_empty() && name.len() <= 128,
                "city name required (max 128 bytes)",
            )?;
            return Ok(PreparedAction::FoundCity {
                settler: *settler,
                plot: assessment.plot,
                name: name.clone(),
            });
        }
        Command::SleepUnit { unit }
        | Command::AlertUnit { unit }
        | Command::WakeUnit { unit }
        | Command::DisbandUnit { unit }
        | Command::FortifyUnit { unit } => {
            own_unit(game, actor, *unit)?;
            crate::unit_orders::validate(rules, game, *unit, cmd)
        }
        Command::SkipUnit { unit } => {
            let u = own_unit(game, actor, *unit)?;
            require(!u.movement.is_empty(), "unit has no movement")
        }
        Command::PromoteUnit { .. } => {
            Err("use Tactics::Promote with an explicit promotion".into())
        }
        Command::UpgradeUnit { unit } => {
            let u = own_unit(game, actor, *unit)?;
            let friendly = crate::territory::from_game(
                game,
                actor,
                game.board.get(u.plot).and_then(|tile| tile.owner),
            )
            .is_friendly();
            let facts = crate::unit_economy::adapter::upgrade_facts(game, *unit);
            return crate::unit_economy::plan_upgrade(rules, u, p, friendly, facts)
                .map(|plan| PreparedAction::Upgrade { unit: *unit, plan });
        }
        Command::ImproveTile { .. }
        | Command::RepairTile { .. }
        | Command::RemoveFeature { .. } => {
            return workers::prepare(rules, game, actor, cmd).map(PreparedAction::Work);
        }
        Command::RemoveImprovement { builder } => {
            return harvest::prepare_removal(rules, game, actor, *builder)
                .map(PreparedAction::RemoveImprovement);
        }
        Command::HarvestResource { builder, city } => {
            return harvest::prepare(rules, game, actor, *builder, *city)
                .map(PreparedAction::Harvest);
        }
        Command::SetProduction { city, production } => {
            own_city(game, actor, *city)?;
            query::construction::confirm_spatial_acquisition(rules, game, *city, production, None)?;
            return crate::production::plan_start_or_resume(rules, game, *city, production.clone())
                .map(PreparedAction::SelectProduction);
        }
        Command::Purchase {
            city,
            item,
            currency,
        } => {
            own_city(game, actor, *city)?;
            require(
                !matches!(item, Production::Repair(_)),
                "repairs require city production",
            )?;
            query::construction::confirm_spatial_acquisition(
                rules,
                game,
                *city,
                item,
                Some(*currency),
            )?;
            let faith = *currency == Currency::Faith;
            let assessment = query::purchase_assessment(rules, game, *city, item, faith)?;
            let (currency_cost, placement) = if let Some(plan) = assessment.district_purchase {
                (
                    plan.currency_cost,
                    CompletionPlacement::PurchasedDistrict(plan.site),
                )
            } else {
                let placement = if let Production::Unit(key) = item {
                    if rules.units[key.as_str()].class == crate::rules::UnitClass::Religious {
                        return Err("use Religion::Purchase for religious units".into());
                    }
                    CompletionPlacement::Unit(
                        query::deployment_plot(rules, game, *city, key.as_str())
                            .ok_or("no room for purchased unit")?,
                    )
                } else {
                    CompletionPlacement::Default
                };
                let cost = query::purchase_cost(rules, game, actor, *city, item, faith)
                    .ok_or("item cannot be purchased with this currency")?;
                (cost, placement)
            };
            require(
                match currency {
                    Currency::Gold => p.gold,
                    Currency::Faith => p.faith,
                } >= currency_cost,
                "insufficient currency",
            )?;
            return Ok(PreparedAction::Purchase {
                city: *city,
                item: item.clone(),
                currency: *currency,
                currency_cost,
                resource_payment: assessment.resource_payment,
                placement,
            });
        }
        Command::ChooseResearch { technology } => require(
            ResearchKind::Technology.can_select(rules, game, p, technology),
            "technology unavailable",
        ),
        Command::ChooseCivic { civic } => require(
            ResearchKind::Civic.can_select(rules, game, p, civic),
            "civic unavailable",
        ),
        Command::AssignCitizen { city, plot, worked } => crate::city_economy::validate(
            rules,
            game,
            actor,
            &crate::city_economy::Command::LockTile {
                city: *city,
                plot: *plot,
                locked: *worked,
            },
        ),
        Command::SetCitizenFocus { city, focus } => {
            let c = own_city(game, actor, *city)?;
            require(c.focus != *focus, "focus unchanged")
        }
        Command::SetGovernment { government } => {
            require(
                p.kind == PlayerKind::Major,
                "government requires a major player",
            )?;
            let d = rules
                .governments
                .get(government)
                .ok_or("unknown government")?;
            require(
                p.government != *government && requirements(game, actor, &d.requirements),
                "government unavailable",
            )
        }
        Command::SetPolicies { policies } => {
            require(
                p.kind == PlayerKind::Major,
                "policies require a major player",
            )?;
            crate::ordinary_content::policy_loadout_allowed(rules, game, actor, policies)
        }
        Command::System(crate::systems::SystemCommand::Air(crate::air::Command::Pillage {
            unit,
            target,
        })) => {
            let plan = crate::air::prepare_pillage(rules, game, actor, *unit, target.clone())?;
            return Ok(PreparedAction::AirPillage { plan });
        }
        Command::System(crate::systems::SystemCommand::Air(crate::air::Command::Airlift {
            unit,
            airport,
            plot,
        })) => {
            let plan = crate::air::prepare_airlift(rules, game, actor, *unit, *airport, *plot)?;
            return Ok(PreparedAction::Airlift { plan });
        }
        Command::System(crate::systems::SystemCommand::Espionage(cmd)) => {
            return crate::espionage::prepare(rules, game, actor, cmd).map(PreparedAction::Espionage);
        }
        Command::System(cmd) => crate::systems::validate(rules, game, actor, cmd),
        Command::EndTurn => require(
            obligations(rules, game, actor).is_empty(),
            "mandatory decisions remain",
        ),
    }
    .map(|_| PreparedAction::Legacy(command))
}

fn blocking_obligations<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = Obligation> + Clone + 'a {
    let civilians = game
        .systems
        .tactics
        .liberation
        .keys()
        .filter(move |&&unit| game.units.get(unit).is_some_and(|u| u.owner == actor))
        .copied()
        .map(Obligation::Civilian);
    let captures = game
        .systems
        .pending_captures
        .iter()
        .filter(move |(_, capture)| capture.captor == actor)
        .map(|(&city, _)| Obligation::CapturedCity(city));
    let policy = game
        .players
        .get(actor)
        .is_some_and(|p| {
            p.kind == PlayerKind::Major
                && !crate::ordinary_content::policy_loadout_fits(rules, game, actor)
        })
        .then_some(Obligation::PolicyLoadout);
    civilians.chain(captures).chain(policy)
}

pub(crate) fn obligations(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Obligation> {
    if game.phase == Phase::Finished {
        return vec![];
    }
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out: Vec<_> = blocking_obligations(rules, game, actor).collect();
    if p.kind != PlayerKind::Major {
        return out;
    }
    out.extend(
        game.systems
            .diplomacy
            .defections
            .iter()
            .filter(|(city, intent)| {
                intent.recipient == actor
                    && crate::diplomacy::valid_defection(rules, game, **city, intent)
            })
            .map(|(&city, _)| Obligation::Defection(city)),
    );
    for (&id, spy) in &game.systems.espionage.spies {
        if spy.owner == actor
            && matches!(
                spy.status,
                crate::espionage::MissionState::EscapeChoice { .. }
            )
        {
            out.push(Obligation::SpyEscape(id));
        }
    }
    if crate::congress::pending_decision(game, actor).is_some() {
        out.push(Obligation::Congress);
    }
    if game
        .systems
        .environment
        .eras
        .get(&actor)
        .is_some_and(|era| era.pending_dedication)
    {
        out.push(Obligation::Dedication);
    }
    for (kind, obligation) in [
        (ResearchKind::Technology, Obligation::Research),
        (ResearchKind::Civic, Obligation::Civic),
    ] {
        if kind.track(p).selected.is_none()
            && kind
                .definitions(rules)
                .keys()
                .any(|key| kind.available(rules, game, p, key))
        {
            out.push(obligation);
        }
    }
    for id in &p.cities {
        if game.cities.get(*id).is_some_and(|c| c.production.is_none()) {
            out.push(Obligation::Production(*id));
        }
    }
    out
}
pub(super) fn apply(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    action: PreparedAction<'_, Command>,
) -> AppliedAction {
    let mut events = Vec::new();
    let mut movement = None;
    match action {
        PreparedAction::Attack {
            attacker,
            target,
            method,
        } => combat(rules, game, attacker, target, method, &mut events),
        PreparedAction::FoundCity {
            settler,
            plot,
            name,
        } => {
            debug_assert_eq!(game.units.get(settler).unwrap().plot, plot);
            found_city(rules, game, actor, settler, plot, name, &mut events);
        }
        PreparedAction::Move { attempt, plan } => {
            apply_move(rules, game, actor, &attempt, plan, &mut events);
            movement = Some(attempt);
        }
        PreparedAction::AirPillage { plan } => {
            events.extend(crate::air::apply_pillage(rules, game, plan));
        }
        PreparedAction::Airlift { plan } => {
            events.extend(crate::air::apply_airlift(rules, game, plan));
        }
        PreparedAction::SelectProduction(plan) => {
            crate::production::apply_selection(rules, game, plan);
        }
        PreparedAction::Purchase {
            city,
            item,
            currency,
            currency_cost,
            resource_payment,
            placement,
        } => {
            let p = game.players.get_mut(actor).unwrap();
            crate::unit_economy::pay_resource(&mut p.resources, resource_payment.as_ref())
                .expect("purchase quote is still funded");
            match currency {
                Currency::Gold => p.gold -= currency_cost,
                Currency::Faith => p.faith -= currency_cost,
            }
            complete_production(
                rules,
                game,
                city,
                item,
                ProductionSource::Purchase,
                placement,
                &mut events,
            );
        }
        PreparedAction::Upgrade { unit, plan } => {
            let previous = crate::query::escort_allowances(rules, game, unit);
            let player = game.players.get_mut(actor).unwrap();
            crate::unit_economy::pay_upgrade(&mut player.gold, &mut player.resources, &plan.quote)
                .expect("upgrade quote is still funded");
            let u = game.units.get_mut(unit).unwrap();
            u.inherited_worker = workers::capabilities(rules, u);
            u.kind = plan.target.into();
            u.mark_activity();
            u.movement = crate::MovementPoints::ZERO;
            u.attacks_remaining = 0;
            crate::tactics::on_unit_created(rules, game, unit);
            crate::query::reconcile_escort_allowances(rules, game, previous);
            events.push(format!("Unit {} upgraded", unit.0));
        }
        PreparedAction::Work(plan) => plan.apply(rules, game, actor, &mut events),
        PreparedAction::Harvest(plan) => plan.apply(rules, game, actor, &mut events),
        PreparedAction::RemoveImprovement(plan) => plan.apply(game, &mut events),
        PreparedAction::Espionage(plan) => {
            events.extend(crate::espionage::apply_plan(rules, game, actor, plan));
        }
        PreparedAction::Legacy(command) => apply_legacy(rules, game, actor, command, &mut events),
    }
    AppliedAction { events, movement }
}

fn apply_move(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    attempt: &MovementAttempt,
    plan: query::movement::StepPlan,
    events: &mut Vec<String>,
) {
    let MovementAttempt { unit, from, to } = *attempt;
    match plan {
        query::movement::StepPlan::Move {
            remaining,
            allowance,
            escort,
            embarked,
        } => {
            let u = game.units.get_mut(unit).unwrap();
            u.mark_activity();
            u.plot = to;
            u.movement = remaining;
            u.movement_start = allowance;
            u.fortified = false;
            u.fortified_turns = 0;
            u.standing_order = crate::model::StandingOrder::None;
            u.embarked = embarked;
            if let Some((other, remaining, allowance)) = escort {
                crate::tactics::move_escort(rules, game, other, to, remaining);
                if let Some(peer) = game.units.get_mut(other) {
                    peer.movement_start = allowance;
                }
            }
            events.extend(crate::tactics::on_unit_enter(rules, game, unit));
            crate::geography::unit_moved(rules, game, unit);
            crate::religion::on_unit_moved(rules, game);
            let actual_to = game.units.get(unit).map_or(to, |u| u.plot);
            emit_game_event(
                game,
                GameEvent::UnitMoved {
                    actor,
                    unit,
                    from,
                    to: actual_to,
                },
            );
            events.push(format!("Unit {} moved to {}", unit.0, to.0));
        }
        query::movement::StepPlan::Stop { escort } => {
            game.units.get_mut(unit).unwrap().mark_activity();
            game.units.get_mut(unit).unwrap().movement = crate::MovementPoints::ZERO;
            if let Some(other) = escort
                && let Some(peer) = game.units.get_mut(other)
            {
                peer.mark_activity();
                peer.movement = crate::MovementPoints::ZERO;
            }
            crate::visibility::reveal_attempted_plot(rules, game, actor, to);
            events.push(format!("Unit {} movement stopped at {}", unit.0, to.0));
        }
    }
}

fn apply_legacy(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    cmd: Command,
    events: &mut Vec<String>,
) {
    match cmd {
        Command::Attack { .. } => unreachable!("attacks carry a prepared method"),
        Command::SkipUnit { unit } => {
            game.units.get_mut(unit).unwrap().standing_order = crate::model::StandingOrder::None;
            game.units.get_mut(unit).unwrap().movement = crate::MovementPoints::ZERO;
        }
        Command::SleepUnit { unit }
        | Command::AlertUnit { unit }
        | Command::WakeUnit { unit }
        | Command::DisbandUnit { unit }
        | Command::FortifyUnit { unit } => {
            crate::unit_orders::apply(rules, game, unit, &cmd);
            if matches!(cmd, Command::DisbandUnit { .. }) {
                let player = game.players.get_mut(actor).unwrap();
                if player.kind == PlayerKind::Major
                    && player.cities.is_empty()
                    && player.units.is_empty()
                {
                    player.alive = false;
                    events.push(format!(
                        "Player {} eliminated after disbanding last unit",
                        actor.0
                    ));
                    if game
                        .players
                        .iter()
                        .any(|(_, player)| player.alive && player.kind == PlayerKind::Major)
                    {
                        super::turn::advance_after_activation(rules, game, actor, events);
                    }
                }
            }
        }
        Command::PromoteUnit { unit } => {
            let u = game.units.get_mut(unit).unwrap();
            u.promotions
                .insert(format!("veteran_{}", u.promotions.len() + 1));
            u.hp = (u.hp + 50).min(100);
            u.mark_activity();
            u.movement = crate::MovementPoints::ZERO;
            events.push(format!("Unit {} promoted", unit.0));
        }
        Command::ImproveTile { .. }
        | Command::RepairTile { .. }
        | Command::RemoveFeature { .. } => {
            unreachable!("worker operation has its own prepared action")
        }
        Command::ChooseResearch { technology } => {
            research::select(rules, game, actor, ResearchKind::Technology, technology)
                .expect("validated technology selection");
        }
        Command::ChooseCivic { civic } => {
            research::select(rules, game, actor, ResearchKind::Civic, civic)
                .expect("validated civic selection");
        }
        Command::AssignCitizen { city, plot, worked } => events.extend(crate::city_economy::apply(
            rules,
            game,
            actor,
            crate::city_economy::Command::LockTile {
                city,
                plot,
                locked: worked,
            },
        )),
        Command::SetCitizenFocus { city, focus } => {
            game.cities.get_mut(city).unwrap().focus = focus;
            assign_citizens(rules, game, city);
        }
        Command::SetGovernment { government } => {
            let p = game.players.get_mut(actor).unwrap();
            p.government = government;
            p.policies.clear();
        }
        Command::SetPolicies { policies } => {
            if policies.len() >= 6 {
                research_boosts::record(
                    game,
                    actor,
                    BoostEvent::Occurred(Historical::GovernmentWithSixPolicies),
                );
            }
            game.players.get_mut(actor).unwrap().policies = policies.into_iter().collect()
        }
        Command::System(command) => {
            events.extend(crate::systems::apply(rules, game, actor, command))
        }
        Command::EndTurn => super::turn::end_turn(rules, game, actor, events),
        Command::MoveUnit { .. }
        | Command::FoundCity { .. }
        | Command::SetProduction { .. }
        | Command::Purchase { .. }
        | Command::UpgradeUnit { .. }
        | Command::HarvestResource { .. }
        | Command::RemoveImprovement { .. } => {
            unreachable!("operation has its own prepared action")
        }
    }
}
pub(super) fn construction_effects(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    builder: UnitId,
    plot: PlotId,
    improvement: &str,
    events: &mut Vec<String>,
) {
    let tile = game.board.get(plot).unwrap();
    if improvement == "mine" && tile.resource.is_some() {
        research_boosts::record(
            game,
            actor,
            BoostEvent::Occurred(Historical::ResourceMineBuilt),
        );
    }
    let tile = game.board.get(plot).unwrap();
    let history = match improvement {
        "farm" if tile.resource.is_some() => Some(Historical::ResourceFarmBuilt),
        "quarry" => Some(Historical::QuarryBuilt),
        "pasture" => Some(Historical::PastureBuilt),
        "fishing_boats" if tile.resource.is_some() => Some(Historical::SeaResourceImproved),
        "fort" => Some(Historical::FortBuilt),
        "oil_well" | "offshore_oil_rig" => Some(Historical::OilWellBuilt),
        "mine" if tile.resource.is_some() => match tile.resource.as_deref().unwrap() {
            "iron" => Some(Historical::IronMineBuilt),
            "niter" => Some(Historical::NiterMineBuilt),
            "coal" => Some(Historical::CoalMineBuilt),
            "aluminum" => Some(Historical::AluminumMineBuilt),
            _ => None,
        },
        _ => None,
    };
    if let Some(h) = history {
        research_boosts::record(game, actor, BoostEvent::Occurred(h));
    }
    consume_charge(rules, game, builder);
    emit_game_event(
        game,
        GameEvent::ImprovementBuilt {
            actor,
            plot,
            kind: improvement.to_owned(),
        },
    );
    events.push(format!("Built {improvement}"));
}
pub(super) fn consume_charge(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let u = game.units.get_mut(id).unwrap();
    u.charges -= 1;
    u.mark_activity();
    u.movement = crate::MovementPoints::ZERO;
    if u.charges == 0 && !workers::capabilities(rules, u).survives_last_charge {
        remove_unit(rules, game, id);
    }
}
pub(super) fn spawn_unit(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    plot: PlotId,
) -> UnitId {
    let home = game.board.get(plot).and_then(|p| p.city);
    spawn_unit_with_origin(rules, game, actor, key, plot, home, ProductionSource::Grant)
}
pub(super) fn spawn_unit_with_origin(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    plot: PlotId,
    home: Option<CityId>,
    source: ProductionSource,
) -> UnitId {
    let d = &rules.units[key];
    let unit = Unit {
        owner: actor,
        kind: key.into(),
        plot,
        hp: 100,
        movement: crate::MovementPoints::from_whole(d.movement),
        attacks_remaining: 1,
        training_movement_bonus: home
            .filter(|_| {
                matches!(
                    source,
                    ProductionSource::Production | ProductionSource::Purchase
                ) || (source == ProductionSource::DistrictGrant
                    && d.domain == crate::rules::Domain::Sea)
            })
            .map_or(0, |city| {
                crate::tactics::training_movement_bonus(rules, game, city, key)
            }),
        charges: d
            .charges
            .saturating_add(civilization::unit_charge_bonus(
                rules,
                game.players.get(actor).unwrap(),
                key,
            ))
            .saturating_add(crate::environment::unit_charge_bonus(game, actor, key)),
        ..Unit::default()
    };
    let id = crate::lifecycle::insert_unit(game, unit);
    let allowance = query::unit_stats(rules, game, id)
        .expect("spawned unit has rule definition")
        .movement;
    let allowance = allowance.with_whole_bonus(crate::ordinary_content::turn_start_movement_bonus(
        rules, game, id,
    ));
    game.units.get_mut(id).unwrap().reset_movement(allowance);
    if key == "spy" {
        crate::espionage::initialize(game, id, actor);
    }
    crate::tactics::on_unit_created(rules, game, id);
    crate::civilization::complete::unit_created(rules, game, id, home, source);
    if rules.units[key].can_improve {
        let mut bonus = crate::ordinary_content::builder_charges(rules, game, actor);
        if matches!(
            source,
            ProductionSource::Production | ProductionSource::Purchase
        ) {
            bonus += crate::ordinary_content::trained_builder_charges(rules, game, actor);
        }
        game.units.get_mut(id).unwrap().charges += bonus;
        crate::ordinary_content::record_builder_wonder_charge(rules, game, id);
    }
    if let Some(city) = home {
        if rules.units[key].can_improve {
            game.units.get_mut(id).unwrap().charges +=
                crate::diplomacy::builder_charges(game, city);
        }
        if matches!(
            source,
            ProductionSource::Production | ProductionSource::Purchase
        ) {
            let training = crate::tactics::training_experience_percent(rules, game, city, key);
            game.units.get_mut(id).unwrap().training_experience_percent += training;
            let credits = u32::from(crate::diplomacy::trained_unit_experience(game, city) > 0)
                + u32::from(crate::diplomacy::alliance_free_promotion(game, actor));
            if credits > 0
                && !crate::tactics::promotion_choices(rules, game.units.get(id).unwrap()).is_empty()
            {
                crate::tactics::grant_free_promotion(rules, game, id, credits)
                    .expect("promotion eligibility checked");
            }
        }
    }
    if let Some(city) = home {
        crate::religion::unit_created(rules, game, id, city);
    }
    id
}
fn combat(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    target: AttackTarget,
    method: crate::tactics::AttackMethod,
    events: &mut Vec<String>,
) {
    let attacker = game.units.get(id).unwrap().clone();
    // Retain the original relationship and budget before any encounter effects.
    let advancing_escort = crate::tactics::reciprocal_escort(rules, game, id)
        .map(|peer| (peer, game.units.get(peer).unwrap().movement));
    let attacking_killer = super::defeat::Killer::attack(game, id);
    let defending_killer = match target {
        AttackTarget::Unit(t) => super::defeat::Killer::unit(game, t),
        _ => super::defeat::Killer::city(target_data(game, &target).unwrap().0),
    };
    let defender = defending_killer.unit.as_ref().map(|(_, u)| u.clone());
    let def = query::unit_stats(rules, game, id).unwrap();
    let ranged = method != crate::tactics::AttackMethod::Melee;
    let (_, plot, _) = target_data(game, &target).unwrap();
    let opponent = match target {
        AttackTarget::Unit(t) => Some(t),
        _ => None,
    };
    let target_city = match target {
        AttackTarget::City(c) => Some(c),
        _ => None,
    };
    let attack_ctx = crate::tactics::CombatContext {
        attacking: true,
        method,
        target_city,
        opponent,
        from: attacker.plot,
        to: plot,
    };
    let mut attack = if ranged {
        if method == crate::tactics::AttackMethod::Bombard {
            def.bombard
        } else {
            def.ranged
        }
    } else {
        def.melee
    } + crate::tactics::combat_modifier(rules, game, id, &attack_ctx);
    if !ranged {
        attack += super::combat_context::flanking(rules, game, id, plot);
        if !crate::tactics::amphibious(game, id)
            && (game.board.is_river_crossing(attacker.plot, plot) || attacker.embarked)
        {
            attack -= if attacker.embarked { 10 } else { 5 };
        }
    }
    if let Some(enemy) = opponent {
        attack += super::combat_context::class_modifier(rules, game, id, enemy);
    }
    if target_city.is_some()
        && method == crate::tactics::AttackMethod::Ranged
        && rules.units[&attacker.kind].class == crate::rules::UnitClass::Ranged
    {
        attack -= 17;
    }
    let (owner, plot, _) = target_data(game, &target).unwrap();
    let attack = attack
        + crate::diplomacy::visibility_combat_bonus(game, attacker.owner, owner)
        + crate::diplomacy::alliance_combat_bonus(game, attacker.owner, owner)
        + crate::civilization::enkidu::strength(rules, game, attacker.owner, owner)
        + crate::religion::military_strength_bonus(game, &attacker, plot)
        + crate::civilization::complete::strength(rules, game, id, opponent, true, plot)
        + crate::geography::combat_bonus_at(game, id, plot);
    let defense = match &target {
        AttackTarget::Unit(t) => {
            let u = game.units.get(*t).unwrap();
            query::unit_stats(rules, game, *t).unwrap().melee
                + crate::tactics::combat_modifier(
                    rules,
                    game,
                    *t,
                    &crate::tactics::CombatContext {
                        attacking: false,
                        method,
                        target_city: None,
                        opponent: Some(id),
                        from: attacker.plot,
                        to: plot,
                    },
                )
                + crate::diplomacy::visibility_combat_bonus(game, u.owner, attacker.owner)
                + crate::diplomacy::alliance_combat_bonus(game, u.owner, attacker.owner)
                + crate::civilization::enkidu::strength(rules, game, u.owner, attacker.owner)
                + crate::diplomacy::defensive_unit_bonus(game, u.owner, u.plot)
                + crate::religion::military_strength_bonus(game, u, attacker.plot)
                + crate::civilization::complete::strength(
                    rules,
                    game,
                    *t,
                    Some(id),
                    false,
                    attacker.plot,
                )
                + if rules.units[&u.kind].domain == Domain::Air {
                    0
                } else {
                    crate::geography::combat_bonus_at(game, *t, u.plot)
                        + crate::geography::defense_bonus(game, u.plot)
                        + super::combat_context::terrain_defense(game, u.plot)
                        + super::combat_context::support(rules, game, *t)
                        + super::combat_context::class_modifier(rules, game, *t, id)
                        + crate::tactics::fortification_bonus(rules, game, *t)
                        + crate::tactics::fort_defense_bonus(game, u.plot)
                        + crate::diplomacy::special_improvement_defense(game, u.plot)
                }
        }
        AttackTarget::City(c) => crate::tactics::city_defense_strength(rules, game, *c),
    };
    // Approximate Civ-style exponential damage; one independent gameplay draw per damage roll.
    let support_target = defender
        .as_ref()
        .is_some_and(|u| rules.units[&u.kind].class == crate::rules::UnitClass::Support);
    let damage = if support_target {
        if ranged {
            65
        } else {
            defender.as_ref().unwrap().hp.max(1)
        }
    } else {
        let roll = 24 + game.rng.gameplay.below(13).unwrap();
        crate::tactics::combat_damage(attack - defense, roll)
    };
    let retaliation = if ranged || support_target {
        0
    } else {
        let roll = 24 + game.rng.gameplay.below(13).unwrap() as i32;
        crate::tactics::combat_damage(defense - attack, roll as u32)
    };
    let knockback = opponent.map_or(crate::tactics::Knockback::None, |other| {
        crate::tactics::knockback_plan(rules, game, id, other, method, damage, retaliation)
    });
    let damage = damage.saturating_add(match knockback {
        crate::tactics::Knockback::Blocked(extra) => extra,
        _ => 0,
    });
    let expert_extra = crate::tactics::has(game, id, "expert_marksman")
        && attacker.attacks_remaining > 1
        && attacker.has_full_movement(crate::query::unit_stats(rules, game, id).unwrap().movement);
    let moves_after = crate::tactics::moves_after_attacking(game, id);

    let victim_lost = match target {
        AttackTarget::Unit(t) => game.units.get(t).is_some_and(|u| u.hp <= damage),
        _ => false,
    };
    crate::diplomacy::record_battle(
        rules,
        game,
        attacker.owner,
        owner,
        plot,
        attacker.hp <= retaliation,
        victim_lost,
    );
    let shared_attacker = crate::civilization::enkidu::recipient(rules, game, id, owner);
    let shared_defender = opponent.and_then(|other| {
        crate::civilization::enkidu::recipient(rules, game, other, attacker.owner)
    });
    let attacker_context = crate::tactics::Experience::Unit {
        own_strength: attack,
        enemy_strength: defense,
        ranged,
        initiated: true,
        defeated_enemy: victim_lost,
        opponent: game.players.get(owner).unwrap().kind,
    };
    let defender_context = crate::tactics::Experience::Unit {
        own_strength: defense,
        enemy_strength: attack,
        ranged,
        initiated: false,
        defeated_enemy: attacker.hp <= retaliation,
        opponent: game.players.get(attacker.owner).unwrap().kind,
    };
    let attacker_xp = if opponent.is_some() {
        crate::tactics::experience_gain(rules, game, id, attacker_context)
    } else {
        0
    };
    let defender_xp = opponent.map_or(0, |other| {
        crate::tactics::experience_gain(rules, game, other, defender_context)
    });
    if opponent.is_some() {
        let gain = shared_attacker.map_or(0, |r| {
            crate::tactics::shared_experience_gain(rules, game, r.unit, attacker_context)
        });
        crate::civilization::enkidu::share_xp(game, shared_attacker, gain);
    }
    let gain = shared_defender.map_or(0, |r| {
        crate::tactics::shared_experience_gain(rules, game, r.unit, defender_context)
    });
    crate::civilization::enkidu::share_xp(game, shared_defender, gain);
    let u = game.units.get_mut(id).unwrap();
    u.hp -= retaliation;
    u.mark_attack();
    u.movement = if expert_extra {
        attacker.movement
    } else if moves_after {
        attacker.movement.spend(crate::MovementPoints::ONE)
    } else {
        crate::MovementPoints::ZERO
    };
    u.attacks_remaining -= 1;
    u.fortified = false;
    u.fortified_turns = 0;
    u.experience = u.experience.saturating_add(attacker_xp);
    let mut advance = false;
    match target {
        AttackTarget::Unit(t) => {
            let u = game.units.get_mut(t).unwrap();
            u.hp -= damage;
            u.experience = u.experience.saturating_add(defender_xp);
            if u.hp <= 0 {
                super::defeat::resolve(rules, game, t, &attacking_killer, events);
                advance = true;
            } else if let crate::tactics::Knockback::Retreat(to) = knockback {
                combat_displace(rules, game, t, to, None, events);
                advance = true;
                events.push(format!("Unit {} retreated to {}", t.0, to.0));
            }
        }
        AttackTarget::City(c) => {
            let already_zero = game.cities.get(c).unwrap().hp <= 0;
            let bypass = crate::tactics::bypasses_walls(rules, game, id, c, method);
            let wall_percent = crate::tactics::siege_wall_multiplier(rules, game, id, c, method);
            let city = game.cities.get_mut(c).unwrap();
            let absorbed = if bypass {
                0
            } else {
                (damage * wall_percent / 100).max(1).min(city.walls)
            };
            let hp_damage = if city.walls > 0 && !bypass {
                (damage * 15 / 100).max(1)
            } else {
                damage
            };
            city.walls -= absorbed;
            city.hp = (city.hp - hp_damage).max(if ranged { 1 } else { 0 });
            let reduced_to_zero = city.hp == 0;
            let xp = crate::tactics::experience_gain(
                rules,
                game,
                id,
                crate::tactics::Experience::CityAttack {
                    reduced_to_zero,
                    already_zero,
                },
            );
            let shared_gain = shared_attacker.map_or(0, |r| {
                crate::tactics::shared_experience_gain(
                    rules,
                    game,
                    r.unit,
                    crate::tactics::Experience::CityAttack {
                        reduced_to_zero,
                        already_zero,
                    },
                )
            });
            let unit = game.units.get_mut(id).unwrap();
            unit.experience = unit.experience.saturating_add(xp);
            crate::civilization::enkidu::share_xp(game, shared_attacker, shared_gain);
            if reduced_to_zero && game.units.get(id).unwrap().hp > 0 {
                let barbarian = game
                    .players
                    .get(attacker.owner)
                    .is_some_and(|p| p.kind == PlayerKind::Barbarian);
                if barbarian {
                    if !crate::capital::is_protected(game, c) {
                        super::capture::raze(rules, game, c).expect("non-capital city");
                        // The ruined plot no longer provides a city tile for a ship.
                        advance = rules.units[&attacker.kind].domain != Domain::Sea;
                        events.push(format!("Barbarians razed city {}", c.0));
                    }
                } else {
                    super::transfer_city(game, c, attacker.owner).expect("combat owners validated");
                    let population = crate::civilization::complete::conquest_population(
                        rules,
                        game,
                        attacker.owner,
                        game.cities.get(c).unwrap().population,
                    );
                    let city = game.cities.get_mut(c).unwrap();
                    city.hp = 100;
                    city.population = population;
                    city.occupied = true;
                    if game
                        .players
                        .get(attacker.owner)
                        .is_some_and(|p| p.kind == PlayerKind::Major)
                    {
                        game.systems.pending_captures.insert(
                            c,
                            crate::systems::PendingCapture {
                                captor: attacker.owner,
                                previous_owner: owner,
                            },
                        );
                    }
                    assign_citizens(rules, game, c);
                    normalize_followers(game, c);
                    advance = true;
                    crate::civilization::conquest::on_military_city_capture(rules, game, id, c);
                    crate::congress::city_captured(game, c, owner, attacker.owner);
                    emit_game_event(
                        game,
                        GameEvent::CityCaptured {
                            actor: attacker.owner,
                            city: c,
                            previous_owner: owner,
                        },
                    );
                    events.push(format!("Captured city {}", c.0));
                }
            }
        }
    }
    if game.units.get(id).unwrap().hp <= 0 {
        super::defeat::resolve(rules, game, id, &defending_killer, events);
    } else if advance
        && !ranged
        && !game.units.iter().any(|(other, unit)| {
            other != id
                && unit.owner == attacker.owner
                && unit.plot == plot
                && query::stacking_layer(rules.units[&unit.kind].class)
                    == query::stacking_layer(rules.units[&attacker.kind].class)
        })
    {
        // A successful military capture can fill the defeated unit's slot.
        combat_displace(rules, game, id, plot, advancing_escort, events);
    }
    // Capturing the final city eliminates the defender and removes its remaining armies.
    if game
        .players
        .get(owner)
        .is_some_and(|p| p.kind == PlayerKind::Major && p.cities.is_empty())
        && matches!(target, AttackTarget::City(_))
    {
        let units = game.players.get(owner).unwrap().units.clone();
        for u in units {
            remove_unit(rules, game, u);
        }
        game.players.get_mut(owner).unwrap().alive = false;
    }
    events.push(format!("Attack dealt {damage}; retaliation {retaliation}"));
}
/// Retreat detaches its defender; an advancing attacker retains its original
/// companion only when that companion can legally enter the vacated destination.
fn combat_displace(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    to: PlotId,
    advancing_escort: Option<(UnitId, crate::MovementPoints)>,
    events: &mut Vec<String>,
) {
    let from = game.units.get(id).unwrap().plot;
    let actor = game.units.get(id).unwrap().owner;
    let following = advancing_escort.and_then(|(peer, original_budget)| {
        if crate::tactics::reciprocal_escort(rules, game, id) != Some(peer)
            || !query::can_enter(rules, game, peer, to)
        {
            return None;
        }
        // Embark/disembark transitions must leave a valid formation, including
        // naval escorts at land city tiles and robots that never embark.
        let at_destination = |member| {
            let mut unit = game.units.get(member).unwrap().clone();
            unit.plot = to;
            unit.embarked =
                crate::bridges::embarked_after(rules, game, game.units.get(member).unwrap(), to);
            unit
        };
        if !crate::tactics::escort_compatible(rules, &at_destination(id), &at_destination(peer)) {
            return None;
        }
        // Use shared terrain/transition pricing after the defender vacates its
        // slot. Automatic advance may exhaust a companion, never refill it.
        let cost = query::movement_cost(rules, game, peer, to).ok()?;
        let budget = game.units.get(peer)?.movement.min(original_budget);
        Some((peer, budget.spend(cost)))
    });
    if following.is_none() {
        crate::tactics::detach_unit(rules, game, id);
    }
    let movement = game.units.get(id).unwrap().movement;
    crate::tactics::move_escort(rules, game, id, to, movement);
    if let Some((peer, remaining)) = following {
        crate::tactics::move_escort(rules, game, peer, to, remaining);
    }
    // Move both linked members before callbacks inspect authoritative positions.
    for member in std::iter::once(id).chain(following.map(|(peer, _)| peer)) {
        events.extend(crate::tactics::on_unit_enter(rules, game, member));
        crate::geography::unit_moved(rules, game, member);
        let actual_to = game.units.get(member).map_or(to, |unit| unit.plot);
        emit_game_event(
            game,
            GameEvent::UnitMoved {
                actor,
                unit: member,
                from,
                to: actual_to,
            },
        );
    }
    crate::religion::on_unit_moved(rules, game);
}
pub(super) fn assign_citizens(rules: &Ruleset, game: &mut Game, city: CityId) {
    crate::city_economy::assign_citizens(rules, game, city);
}
pub(super) fn complete_production(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    item: Production,
    source: ProductionSource,
    placement: CompletionPlacement,
    events: &mut Vec<String>,
) {
    let c = game.cities.get(city).unwrap();
    let actor = c.owner;
    let completed_item = item.clone();
    match item {
        Production::Repair(target) => {
            crate::tactics::complete_repair(game, target);
            events.push(format!("City {} completed repair", city.0));
        }
        Production::Unit(k) => {
            if rules.units[k.as_str()].can_found
                && crate::diplomacy::settler_consumes_population(game, city)
            {
                game.cities.get_mut(city).unwrap().population = game
                    .cities
                    .get(city)
                    .unwrap()
                    .population
                    .saturating_sub(1)
                    .max(1);
                assign_citizens(rules, game, city);
                normalize_followers(game, city);
            }
            let CompletionPlacement::Unit(spawn) = placement else {
                unreachable!("unit completion requires a prepared deployment plot");
            };
            let unit =
                spawn_unit_with_origin(rules, game, actor, k.as_str(), spawn, Some(city), source);
            crate::formation_production::grant(rules, game, unit, &k);
            events.push(format!("City {} completed {k}", city.0));
        }
        Production::Building(k) => {
            let d = &rules.buildings[&k];
            let district = game
                .cities
                .get(city)
                .unwrap()
                .districts
                .iter()
                .copied()
                .find(|id| {
                    game.districts.get(*id).is_some_and(|d2| {
                        crate::production::district_completed(d2)
                            && civilization::is_kind(
                                rules,
                                ContentKind::District,
                                &d2.kind,
                                &d.district,
                            )
                    })
                })
                .unwrap();
            game.districts
                .get_mut(district)
                .unwrap()
                .buildings
                .install(k.clone());
            game.cities.get_mut(city).unwrap().walls += d.defense;
            crate::religion::building_completed(game, city, &k);
            events.push(format!("City {} completed {k}", city.0));
        }
        Production::District { kind, plot, layout } => {
            use query::construction::DistrictPurchaseSite;
            let site = match placement {
                CompletionPlacement::PurchasedDistrict(site) => site,
                CompletionPlacement::Default => DistrictPurchaseSite::Placed(
                    crate::production::placed_district(game, city, &kind, plot)
                        .expect("district production requires a placed site"),
                ),
                CompletionPlacement::Unit(_) => unreachable!("district cannot deploy a unit"),
            };
            let id = match site {
                DistrictPurchaseSite::Placed(id) => {
                    game.districts.get_mut(id).unwrap().construction =
                        crate::production::ConstructionStatus::Complete;
                    id
                }
                DistrictPurchaseSite::New {
                    plot,
                    construction_cost,
                } => {
                    let id = game.districts.insert(District {
                        layout,
                        construction_cost,
                        city,
                        kind: kind.clone(),
                        plot,
                        ..District::default()
                    });
                    game.cities.get_mut(city).unwrap().districts.push(id);
                    let preserve_feature = crate::civilization::traits::has(
                        rules,
                        game.players.get(actor).unwrap(),
                        crate::civilization::traits::Trait::NineDragonRiverDelta,
                    );
                    let tile = game.board.get_mut(plot).unwrap();
                    tile.district = Some(id);
                    tile.improvement = None;
                    if !preserve_feature {
                        crate::vegetation::remove(tile);
                    }
                    if tile.resource.as_ref().is_some_and(|key| {
                        rules.resources.get(key).is_some_and(|resource| {
                            resource.class == crate::rules::ResourceClass::Bonus
                        })
                    }) {
                        tile.resource = None;
                    }
                    id
                }
            };
            crate::religion::district_completed(rules, game, city, id);
            events.push(format!("Completed {kind}"));
        }
        Production::Wonder { kind, plot, layout } => {
            crate::production::complete_wonder_site(rules, game, city, &kind, plot, &layout);
            if let crate::model::WonderLayout::Canal(plan) = &layout {
                crate::canals::complete_sides(rules, game, city, plan);
            }
            if let crate::model::WonderLayout::Bridge { axis } = &layout {
                crate::bridges::complete(game, plot, *axis);
            }
            game.world.wonders.insert(kind.clone(), city);
            crate::religion::wonder_completed(rules, game, city, &kind);
            let req = &rules.wonders[&kind].requirements;
            let era = req
                .technology
                .as_ref()
                .and_then(|k| rules.technologies.get(k))
                .map(|d| d.era)
                .into_iter()
                .chain(
                    req.civic
                        .as_ref()
                        .and_then(|k| rules.civics.get(k))
                        .map(|d| d.era),
                )
                .max()
                .unwrap_or(crate::model::Era::Ancient);
            research_boosts::record(game, actor, BoostEvent::WonderCompleted { era });
            events.push(format!("Completed wonder {kind}"));
        }
        Production::Project(k) => {
            crate::air::on_project_completed(game, actor, &k);
            if crate::congress::decommissioned_plant(&k).is_none() {
                crate::congress::on_competition_project(game, actor, &k);
            }
            if k == "create_product" {
                crate::culture::product_project_completed(game, city);
            }
            *game
                .cities
                .get_mut(city)
                .unwrap()
                .completed_projects
                .entry(k.clone())
                .or_default() += 1;
            let d = &rules.projects[&k];
            let p = game.players.get_mut(actor).unwrap();
            p.gold += d.completion_yields.gold;
            p.faith += d.completion_yields.faith;
            if let Some(class) = &d.great_person_class {
                crate::culture::earn_person_points(game, actor, class, d.great_person_points);
            }
            research::credit_yields(
                rules,
                game,
                actor,
                d.completion_yields.science,
                d.completion_yields.culture,
            );
            game.cities.get_mut(city).unwrap().food += d.completion_yields.food;
            crate::production::add(rules, game, city, d.completion_yields.production)
                .expect("valid production bank");
            if let Some(project) = crate::space_race::SpaceProject::from_key(&k) {
                crate::space_race::complete_project(rules, game, actor, project);
            }
            if k == "move_capital" {
                crate::capital::move_capital(game, actor, city);
            }
            events.push(format!("Completed project {k}"));
        }
    }
    crate::production::acquisition_completed(game, city, &completed_item);
    emit_game_event(
        game,
        GameEvent::ProductionCompleted {
            actor,
            city,
            item: completed_item,
            source,
        },
    );
}
pub(super) fn normalize_followers(game: &mut Game, city: CityId) {
    let old = game
        .systems
        .religion
        .population
        .get(&city)
        .copied()
        .unwrap_or_else(|| game.cities.get(city).unwrap().population);
    crate::religion::on_population_changed(game, city, old);
}

fn found_city(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    settler: UnitId,
    plot: PlotId,
    name: String,
    events: &mut Vec<String>,
) {
    let first_city = game.players.get(actor).unwrap().capital_identity.is_none();
    let mut territory: BTreeSet<_> = game
        .board
        .neighbors(plot)
        .into_iter()
        .filter(|p| game.board.get(*p).unwrap().owner.is_none_or(|o| o == actor))
        .collect();
    territory.insert(plot);
    let extra = civilization::founding_extra_tiles(rules, game.players.get(actor).unwrap());
    let mut candidates: Vec<_> = game
        .board
        .ids()
        .filter(|p| {
            !territory.contains(p)
                && game.board.distance(plot, *p).is_some_and(|d| d <= 3)
                && game.board.get(*p).unwrap().owner.is_none()
        })
        .collect();
    candidates.sort_by_key(|p| (game.board.distance(plot, *p).unwrap(), *p));
    territory.extend(candidates.into_iter().take(extra as usize));
    let founded = City {
        owner: actor,
        founder: actor,
        name: name.clone(),
        plot,
        population: crate::civilization::traits::founding_population(
            rules,
            game.players.get(actor).unwrap(),
        ),
        hp: 200,
        loyalty: 100,
        territory,
        founded_turn: game.turn,
        ..City::default()
    };
    let city = crate::lifecycle::insert_city(game, founded);
    let district = game.districts.insert(District {
        city,
        kind: "city_center".into(),
        plot,
        buildings: civilization::founding_buildings(
            rules,
            game.players.get(actor).unwrap(),
            first_city,
        )
        .into_iter()
        .collect(),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.district = Some(district);
    tile.improvement = None;
    crate::vegetation::remove(tile);
    crate::capital::city_founded(game, actor, city);
    remove_unit(rules, game, settler);
    assign_citizens(rules, game, city);
    if game
        .board
        .neighbors(plot)
        .iter()
        .any(|p| game.board.get(*p).is_some_and(query::is_water))
    {
        research_boosts::record(
            game,
            actor,
            BoostEvent::Occurred(Historical::CoastalCityFounded),
        );
    }
    crate::religion::on_city_founded(game, city);
    emit_game_event(game, GameEvent::CityFounded { actor, city });
    events.push(format!("Founded {name}"));
}
