use super::*;
use crate::research::{self, ResearchKind};
use crate::{
    city_economy, civilization,
    content::STOCK_RULESET_ID,
    culture::{CombatResultDamage, record_stock_combat},
    hex::Hex,
    model::{MainPlotOccupant, Player, UnitFormation, UnitUpgradeProgress},
    modifier::UnitAcquisitionSource,
    npc::city_state_assault_war_score::{self, DefendingDistrict, UnitValue},
    query, religion,
    research_boosts::{self, Event as BoostEvent, Historical},
    rock_bands,
    rules::{Domain, Ruleset},
    systems::SystemCommand,
    tactics::{
        CombatDamageRoll,
        combat_assessment::{DirectMeleeCivilian, ResolvedAttackTarget},
    },
};
use std::{borrow::Borrow, collections::BTreeSet};

mod armed_advance;
#[allow(dead_code, reason = "the City Assault planner will consume the forecast")]
mod city_attack_forecast;
mod combat_placement;
mod forced_retreat;

pub(crate) use city_attack_forecast::city_attack_forecast;

pub(crate) fn own_unit(game: &Game, actor: PlayerId, id: UnitId) -> Result<&Unit, String> {
    game.units
        .get(id)
        .filter(|u| u.owner == actor && !crate::trade::is_active_trader(game, id))
        .ok_or_else(|| {
            if game
                .units
                .unplaced(id)
                .is_some_and(|unit| unit.owner == actor)
            {
                "unit has no plot".into()
            } else {
                "unit is not owned".into()
            }
        })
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
        AttackTarget::Plot(_) => unreachable!("plot targets are resolved before combat"),
        AttackTarget::Unit(id) => game.units.get(*id).map(|u| (u.owner, u.plot, u.hp)),
        AttackTarget::City(id) => game.cities.get(*id).map(|c| (c.owner, c.plot, c.hp)),
        AttackTarget::District(id) => game.districts.get(*id).and_then(|d| {
            Some((
                game.cities.get(d.city)?.owner,
                d.plot,
                d.fortification.as_ref()?.inner_hp,
            ))
        }),
    }
    .ok_or("target does not exist".into())
}

pub(super) enum CityDefeat {
    Capture(crate::lifecycle::CityTransfer),
    Destroy(crate::lifecycle::CityRaze),
}

pub(super) enum AttackResolution {
    Ordinary(crate::tactics::AttackMethod),
    PriorityTarget(crate::tactics::AttackMethod),
}

/// A single-use operation prepared against the current game. Plans carry their
/// own validated payloads, while legacy commands retain the original input.
#[allow(clippy::large_enum_variant)]
pub(super) enum PreparedAction<'r, C> {
    Attack {
        attacker: UnitId,
        target: ResolvedAttackTarget,
        resolution: AttackResolution,
        city_defeat: Option<CityDefeat>,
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
    SwapUnits(super::routes::stock_swap::Plan),
    UnitOrder(crate::unit_orders::Plan),
    WanderNearCamp {
        unit: UnitId,
        home: PlotId,
        destinations: Vec<PlotId>,
    },
    AirPillage {
        plan: crate::air::AirPillagePlan,
    },
    DefensiveStrike(crate::tactics::DefensiveStrikePlan),
    Airlift {
        plan: crate::air::AirliftPlan,
    },
    AirFlight(crate::air::FlightPlan),
    AirStrike(crate::air::StrikePlan),
    AirLaunch(crate::air::LaunchPlan),
    CleanFallout(crate::air::CleanFalloutPlan),
    Jump(crate::tactics::JumpPlan),
    Paradrop {
        attempt: MovementAttempt,
        plan: crate::tactics::ParadropPlan,
    },
    Religion(religion::Plan),
    RecruitGreatPerson(crate::culture::RecruitmentPlan),
    PassGreatPerson(crate::culture::PersonPass),
    MoveGreatPerson(crate::culture::PersonMove),
    TransferGreatPerson(crate::culture::PersonTransfer),
    ActivateGreatPerson(crate::culture::PersonActivation),
    RelocateGreatWork(crate::culture::WorkRelocation),
    Excavate(crate::culture::Excavation),
    ChooseArtifactOrigin(crate::culture::ArtifactOriginSelection),
    PurchaseNaturalist(crate::culture::NaturalistPurchase),
    DesignateNationalPark(crate::culture::ParkDesignation),
    SelectResearch(research::SelectionPlan),
    SelectProduction(crate::production::SelectionPlan),
    EditProductionQueue(crate::production::QueuePlan),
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
    ResolveCapturedCity(capture::Plan),
    Trade(crate::trade::Plan),
    PlunderTradeRoute(crate::trade::PlunderPlan),
    CoastalRaid(crate::tactics::CoastalRaidPlan),
    CaptureCivilian(crate::tactics::CivilianCapturePlan),
    Infrastructure(crate::tactics::InfrastructurePlan),
    FormFormation(crate::tactics::FormationPlan),
    Escort(crate::tactics::EscortPlan),
    Promote(crate::tactics::PromotionPlan),
    Engineer(crate::tactics::EngineerPlan),
    DiplomaticOfferProposal {
        plan: crate::diplomacy::OfferProposal,
        command: C,
    },
    DiplomaticAllianceRenewal(crate::diplomacy::OfferProposal),
    DiplomaticMissionProposal(crate::diplomacy::MissionProposal),
    DiplomaticOfferWithdrawal(crate::diplomacy::OfferWithdrawal),
    DiplomaticOfferResponse(crate::diplomacy::OfferResponse),
    DiplomaticDenouncement(crate::diplomacy::DenouncementPlan),
    DiplomaticWarDeclaration(crate::diplomacy::WarDeclarationPlan),
    CityStatePeace(crate::diplomacy::CityStatePeacePlan),
    PromiseRequest(crate::diplomacy::PromiseRequest),
    PromiseResponse(crate::diplomacy::PromiseResponse),
    DefectionResponse(crate::diplomacy::DefectionResponse),
    LevyArmy(crate::diplomacy::LevyPlan),
    Governor(crate::diplomacy::GovernorPlan),
    SendEnvoy(crate::diplomacy::EnvoyDispatch),
    IssueQuest {
        plan: crate::diplomacy::QuestIssuePlan,
        command: C,
    },
    CongressBallot(crate::congress::BallotPlan),
    CongressEmergency(crate::congress::EmergencyPlan),
    Environment(crate::environment::Plan<'r>),
    CityEconomy(city_economy::Plan),
    RockBand(rock_bands::Plan),
    Civilization(civilization::actions::Plan),
    UnlockPolicies(i32),
    Configuration {
        target: ConfigurationTarget<'r>,
        gold_cost: i32,
    },
    EndTurn,
    Legacy(C),
}

pub(super) enum ConfigurationTarget<'r> {
    Government(crate::government::Adoption<'r>),
    Policies(crate::model::InstalledPolicies),
}

pub(crate) struct MovementAttempt {
    unit: UnitId,
    from: PlotId,
    to: PlotId,
}

impl MovementAttempt {
    pub(crate) fn new(unit: UnitId, from: PlotId, to: PlotId) -> Self {
        Self { unit, from, to }
    }

    // Transition callbacks can remove or relocate the initiating unit.
    pub(super) fn finish(self, rules: &Ruleset, game: &Game) -> MovementOutcome {
        let unit = game.units.get(self.unit);
        MovementOutcome {
            unit: self.unit,
            from: self.from,
            attempted: self.to,
            remaining: unit.map(|_| query::remaining_movement(rules, game, self.unit)),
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
    Unit {
        deployment: UnitCompletionDeployment,
        defer_citizens: bool,
    },
    PurchasedDistrict(query::construction::DistrictPurchaseSite),
}

pub(super) enum UnitCompletionDeployment {
    Recruitment(Option<query::construction::UnitDeployment>),
    StockAircraft(crate::air::StockTrainingSite),
}

pub(super) fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    if let Command::System(
        system @ (SystemCommand::Diplomacy(crate::diplomacy::Command::Respond { .. })
        | SystemCommand::Environment(_)),
    ) = cmd
    {
        validate_action_actor(rules, game, actor, cmd, None)?;
        return crate::systems::validate(rules, game, actor, system);
    }
    prepare(rules, game, actor, cmd, None).map(|_| ())
}

fn highest_blocking_priority(
    priorities: impl Iterator<Item = ObligationPriority>,
) -> Option<(ObligationPriority, &'static str)> {
    let priority = priorities.max()?;
    Some((priority, priority.blocking_message()?))
}

fn validate_action_actor<'g>(
    rules: &Ruleset,
    game: &'g Game,
    actor: PlayerId,
    cmd: &Command,
    compiled: Option<&DecisionRules<'_>>,
) -> Result<&'g Player, String> {
    let p = game.players.get(actor).ok_or("player does not exist")?;
    if matches!(
        cmd,
        Command::System(SystemCommand::Congress(
            crate::congress::Command::Abstain { .. }
        ))
    ) {
        return Err("Regular Sessions require an explicit vote".into());
    }
    if matches!(game.phase, Phase::WorldCongress(_)) {
        require(
            matches!(cmd, Command::System(SystemCommand::Congress(order)) if crate::congress::is_required(order)),
            "only ballots may be cast during World Congress voting",
        )?;
        return Ok(p);
    }
    check_action_gate(rules, game, actor, cmd, compiled)?;
    Ok(p)
}

pub(crate) fn check_action_gate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
    compiled: Option<&DecisionRules<'_>>,
) -> Result<(), String> {
    if rules.id == STOCK_RULESET_ID
        && matches!(
            cmd,
            Command::System(SystemCommand::ResolveCapturedCity { .. })
        )
    {
        return Ok(());
    }
    let mut blocking = blocking_obligations_with_rules(rules, game, actor, compiled);
    if let Some((priority, message)) =
        highest_blocking_priority(blocking.clone().map(|need| need.priority()))
    {
        require(
            (priority == ObligationPriority::PolicyLoadout
                && rules.id == STOCK_RULESET_ID
                && matches!(cmd, Command::ChooseCivic { .. }))
                || blocking.any(|need| priority.resolved_by(&need, cmd)),
            message,
        )?;
    }
    Ok(())
}

pub(super) fn prepare<'r, C: Borrow<Command>>(
    rules: &'r Ruleset,
    game: &Game,
    actor: PlayerId,
    command: C,
    compiled: Option<(&Compiled, &ConstructionCatalog<'_, 'r>)>,
) -> Result<PreparedAction<'r, C>, String> {
    let policy_rules = compiled.map(|(_, catalog)| catalog.decision_rules());
    let player = validate_action_actor(rules, game, actor, command.borrow(), policy_rules)?;
    prepare_admitted(rules, game, actor, player, command, None, compiled)
}

fn prepare_admitted<'r, C: Borrow<Command>>(
    rules: &'r Ruleset,
    game: &Game,
    actor: PlayerId,
    p: &Player,
    command: C,
    observed_obligations: Option<&[Obligation]>,
    compiled: Option<(&Compiled, &ConstructionCatalog<'_, 'r>)>,
) -> Result<PreparedAction<'r, C>, String> {
    let cmd = command.borrow();
    let catalog = compiled.map(|(_, catalog)| catalog);
    let policy_rules = catalog.map(ConstructionCatalog::decision_rules);
    match cmd {
        Command::MoveUnit { unit, to } => {
            let u = own_unit(game, actor, *unit)?;
            require(u.kind != "spy", "use Espionage commands for spies")?;
            require(
                !crate::trade::is_trader(&u.kind),
                "use Trade commands for Traders",
            )?;
            require(
                rules.units[u.kind.as_str()].domain != Domain::Air,
                "use Air commands for aircraft",
            )?;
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
        Command::SwapUnits { unit, to } => {
            return super::routes::stock_swap::prepare(rules, game, actor, *unit, *to)
                .map(PreparedAction::SwapUnits);
        }
        Command::DisbandUnit { unit } if game.units.get(*unit).is_none() => {
            return crate::unit_orders::Plan::prepare_unplaced_disband(rules, game, actor, *unit)
                .map(PreparedAction::UnitOrder);
        }
        Command::SkipUnit { unit }
        | Command::SleepUnit { unit }
        | Command::AlertUnit { unit }
        | Command::WakeUnit { unit }
        | Command::DisbandUnit { unit }
        | Command::FortifyUnit { unit }
        | Command::FortifyUntilHealed { unit }
        | Command::RestAndRepair { unit }
        | Command::MoveTo { unit, .. }
        | Command::AutomateExploration { unit } => {
            let owned = own_unit(game, actor, *unit)?;
            return crate::unit_orders::Plan::prepare(rules, game, *unit, owned, cmd)
                .map(PreparedAction::UnitOrder);
        }
        Command::WanderNearCamp { unit } => {
            let home =
                crate::unit_orders::stock_free_city_wander_home(rules, game, actor, *unit)
                    .ok_or("Wander Near Camp requires a stock Free City defender ready to move")?;
            let destinations = crate::unit_orders::stock_free_city_wander_destinations(
                rules, game, actor, *unit, home,
            );
            return Ok(PreparedAction::WanderNearCamp {
                unit: *unit,
                home: game.cities.get(home).unwrap().plot,
                destinations,
            });
        }
        Command::Attack {
            attacker,
            target,
            mode,
        } => {
            own_unit(game, actor, *attacker)?;
            let assessment = crate::tactics::combat_assessment::Assessment::actor(
                rules, game, actor, *attacker,
            )?;
            let (sight, target) = assessment.attack(*mode, *target)?;
            match sight {
                crate::geography::Sight::Clear => {}
                crate::geography::Sight::Blocked => return Err("ranged target obscured".into()),
                crate::geography::Sight::Unconfirmed => {
                    return Err("ranged line of sight unconfirmed".into());
                }
            }
            let city_defeat = match target {
                ResolvedAttackTarget::Physical(AttackTarget::City(city))
                    if *mode == AttackMode::Melee && p.kind == PlayerKind::Major =>
                {
                    Some(CityDefeat::Capture(
                        crate::lifecycle::CityTransfer::prepare(rules, game, city, actor)?,
                    ))
                }
                ResolvedAttackTarget::Physical(AttackTarget::City(city))
                    if p.kind == PlayerKind::Major =>
                {
                    crate::captured_infrastructure::prepare(rules, game, city, actor)?;
                    None
                }
                ResolvedAttackTarget::Physical(AttackTarget::City(city))
                    if *mode == AttackMode::Melee =>
                {
                    crate::lifecycle::prepare_combat_city_destruction(game, city, actor)?
                        .map(CityDefeat::Destroy)
                }
                _ => None,
            };
            return Ok(PreparedAction::Attack {
                attacker: *attacker,
                target,
                resolution: AttackResolution::Ordinary((*mode).into()),
                city_defeat,
            });
        }
        Command::PriorityTarget { unit, plot } => {
            own_unit(game, actor, *unit)?;
            let (defender, method) = crate::tactics::combat_assessment::priority_target::prepare(
                rules, game, actor, *unit, *plot,
            )?;
            return Ok(PreparedAction::Attack {
                attacker: *unit,
                target: ResolvedAttackTarget::Physical(AttackTarget::Unit(defender)),
                resolution: AttackResolution::PriorityTarget(method),
                city_defeat: None,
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
        Command::PromoteUnit { .. } => {
            Err("use Tactics::Promote with an explicit promotion".into())
        }
        Command::UpgradeUnit { unit } => {
            let u = own_unit(game, actor, *unit)?;
            let owner = game.board.get(u.plot).and_then(|tile| tile.owner);
            let friendly = crate::territory::from_game(game, actor, owner).is_friendly();
            return crate::unit_economy::adapter::plan_upgrade_on_plot(
                rules, game, p, *unit, u, owner, friendly,
            )
            .map(|plan| PreparedAction::Upgrade { unit: *unit, plan });
        }
        Command::ImproveTile { .. }
        | Command::RepairTile { .. }
        | Command::RemoveFeature { .. } => {
            return workers::prepare(rules, game, actor, cmd, catalog).map(PreparedAction::Work);
        }
        Command::RemoveImprovement { builder } => {
            return harvest::prepare_removal(rules, game, actor, *builder)
                .map(PreparedAction::RemoveImprovement);
        }
        Command::HarvestResource { builder, city } => {
            return harvest::prepare(rules, game, actor, *builder, *city, catalog)
                .map(PreparedAction::Harvest);
        }
        Command::SetProduction { city, production } => {
            own_city(game, actor, *city)?;
            let mut item = production.clone();
            item.bind_wonder_kind(game.systems.wonder_types.as_ref());
            query::construction::confirm_spatial_acquisition(
                rules, game, *city, &item, None, catalog,
            )?;
            return crate::production::plan_direct_selection(rules, game, *city, item, catalog)
                .map(PreparedAction::SelectProduction);
        }
        Command::EditProductionQueue { city, edit } => {
            own_city(game, actor, *city)?;
            return crate::production::plan_queue_edit(rules, game, *city, edit, catalog)
                .map(PreparedAction::EditProductionQueue);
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
                catalog,
            )?;
            let mut item = item.clone();
            item.bind_building_kind(game.systems.building_names.as_ref());
            item.bind_district_kind(game.systems.district_types.as_ref());
            let faith = *currency == Currency::Faith;
            let assessment = query::purchase_assessment(rules, game, *city, &item, faith, catalog)?;
            let (currency_cost, placement) = if let Some(plan) = assessment.district_purchase {
                (
                    plan.currency_cost,
                    CompletionPlacement::PurchasedDistrict(plan.site),
                )
            } else {
                let placement = if let Production::Unit(key) = &item {
                    if rules.units[key.as_str()].class == crate::rules::UnitClass::Religious {
                        return Err("use Religion::Purchase for religious units".into());
                    }
                    let stock_surface =
                        query::construction::uses_stock_surface_recruitment(rules, key.as_str());
                    if stock_surface {
                        require(
                            query::construction::stock_purchase_deployment_available(
                                rules,
                                game,
                                *city,
                                key.as_str(),
                            ),
                            "no room for purchased unit",
                        )?;
                    }
                    let deployment = query::construction::truth_unit_recruitment(
                        rules,
                        game,
                        *city,
                        key.as_str(),
                    );
                    require(
                        stock_surface || deployment.is_some(),
                        "no room for purchased unit",
                    )?;
                    CompletionPlacement::Unit {
                        deployment: UnitCompletionDeployment::Recruitment(deployment),
                        defer_citizens: false,
                    }
                } else {
                    CompletionPlacement::Default
                };
                let cost = query::purchase_cost(rules, game, actor, *city, &item, faith)
                    .ok_or("item cannot be purchased with this currency")?;
                (cost, placement)
            };
            require(
                query::construction::can_afford_purchase(p, *currency, currency_cost),
                "insufficient currency",
            )?;
            return Ok(PreparedAction::Purchase {
                city: *city,
                item,
                currency: *currency,
                currency_cost,
                resource_payment: assessment.resource_payment,
                placement,
            });
        }
        Command::ChooseResearch { technology } => {
            let plan = research::SelectionPlan::direct(
                rules,
                game,
                p,
                ResearchKind::Technology,
                technology,
            )
            .ok_or("technology unavailable")?;
            return Ok(PreparedAction::SelectResearch(plan));
        }
        Command::ChooseCivic { civic } => {
            let plan = research::SelectionPlan::direct(rules, game, p, ResearchKind::Civic, civic)
                .ok_or("civic unavailable")?;
            return Ok(PreparedAction::SelectResearch(plan));
        }
        Command::ChooseResearchDestination { kind, destination } => {
            let plan = research::SelectionPlan::destination(
                rules,
                game,
                p,
                *kind,
                destination,
                compiled.map(|(research, _)| research),
            )
            .ok_or("research destination unavailable")?;
            return Ok(PreparedAction::SelectResearch(plan));
        }
        Command::AppendResearchDestination { kind, destination } => {
            let plan = research::SelectionPlan::append(
                rules,
                game,
                p,
                *kind,
                destination,
                compiled.map(|(research, _)| research),
            )
            .ok_or("research queue cannot append this destination")?;
            return Ok(PreparedAction::SelectResearch(plan));
        }
        Command::CancelResearchDestination { kind } => {
            let plan = research::SelectionPlan::cancel_destination(p, *kind)
                .ok_or("no research destination to cancel")?;
            return Ok(PreparedAction::SelectResearch(plan));
        }
        Command::AssignCitizen { city, plot, worked } => {
            let command = city_economy::Command::LockTile {
                city: *city,
                plot: *plot,
                locked: *worked,
            };
            return city_economy::prepare(rules, game, actor, &command)
                .map(PreparedAction::CityEconomy);
        }
        Command::SetCitizenFocus { city, focus } => {
            return city_economy::prepare_focus(rules, game, actor, *city, *focus)
                .map(PreparedAction::CityEconomy);
        }
        Command::SetGovernment { government } => {
            require(
                p.kind == PlayerKind::Major,
                "government requires a major player",
            )?;
            let (adoption, quote) = crate::government::prepare_adoption(
                rules,
                game,
                actor,
                p,
                government,
                policy_rules,
            )?;
            require(
                quote.affordable,
                "insufficient Gold for political configuration",
            )?;
            return Ok(PreparedAction::Configuration {
                target: ConfigurationTarget::Government(adoption),
                gold_cost: quote.gold_cost,
            });
        }
        Command::UnlockPolicies => {
            let quote = crate::government::policy_unlock_quote_with_rules(
                rules,
                game,
                actor,
                policy_rules,
            )?;
            require(quote.affordable, "insufficient Gold to unlock policies")?;
            return Ok(PreparedAction::UnlockPolicies(quote.gold_cost));
        }
        Command::SetPolicies { policies } => {
            require(
                p.kind == PlayerKind::Major,
                "policies require a major player",
            )?;
            let repair_required =
                !crate::ordinary_content::policy_loadout_ready(rules, game, actor, policy_rules);
            let quote =
                crate::government::policy_change_quote(rules, game, actor, repair_required)?;
            let policies = crate::ordinary_content::confirm_policy_loadout(
                rules,
                game,
                actor,
                policies,
                policy_rules,
            )?;
            require(
                quote.affordable,
                "insufficient Gold for political configuration",
            )?;
            return Ok(PreparedAction::Configuration {
                target: ConfigurationTarget::Policies(policies),
                gold_cost: quote.gold_cost,
            });
        }
        Command::System(crate::systems::SystemCommand::Air(crate::air::Command::Pillage {
            unit,
            target,
        })) => {
            let plan = crate::air::prepare_pillage(rules, game, actor, *unit, target.clone())?;
            return Ok(PreparedAction::AirPillage { plan });
        }
        Command::System(crate::systems::SystemCommand::Tactics(
            cmd @ (crate::tactics::Command::CityRangedAttack { .. }
            | crate::tactics::Command::DistrictRangedAttack { .. }),
        )) => {
            return crate::tactics::prepare_defensive_strike(rules, game, actor, cmd)
                .map(PreparedAction::DefensiveStrike);
        }
        Command::System(crate::systems::SystemCommand::Air(crate::air::Command::Airlift {
            unit,
            airport,
            plot,
        })) => {
            let plan = crate::air::prepare_airlift(rules, game, actor, *unit, *airport, *plot)?;
            return Ok(PreparedAction::Airlift { plan });
        }
        Command::System(crate::systems::SystemCommand::Air(
            cmd @ (crate::air::Command::Rebase { .. }
            | crate::air::Command::Patrol { .. }
            | crate::air::Command::ReturnToBase { .. }),
        )) => {
            require(p.alive, "player eliminated")?;
            return crate::air::prepare_flight(rules, game, actor, cmd)
                .map(PreparedAction::AirFlight);
        }
        Command::System(SystemCommand::Air(crate::air::Command::Strike { unit, target })) => {
            require(p.alive, "player eliminated")?;
            return crate::air::prepare_strike(rules, game, actor, *unit, *target)
                .map(PreparedAction::AirStrike);
        }
        Command::System(SystemCommand::Air(crate::air::Command::Launch {
            launcher,
            device,
            plot,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::air::prepare_launch(rules, game, actor, *launcher, *device, *plot)
                .map(PreparedAction::AirLaunch);
        }
        Command::System(SystemCommand::Air(crate::air::Command::CleanFallout { unit })) => {
            return crate::air::prepare_clean_fallout(rules, game, actor, *unit)
                .map(PreparedAction::CleanFallout);
        }
        Command::System(SystemCommand::Tactics(crate::tactics::Command::Jump { unit, to })) => {
            return crate::tactics::prepare_jump(rules, game, actor, *unit, *to)
                .map(PreparedAction::Jump);
        }
        Command::System(crate::systems::SystemCommand::Tactics(
            crate::tactics::Command::Paradrop { unit, to },
        )) => {
            let plan = crate::tactics::prepare_paradrop(rules, game, actor, *unit, *to)?;
            return Ok(PreparedAction::Paradrop {
                attempt: MovementAttempt {
                    unit: *unit,
                    from: plan.from,
                    to: *to,
                },
                plan,
            });
        }
        Command::System(crate::systems::SystemCommand::Tactics(
            crate::tactics::Command::PlunderTradeRoute { unit, route },
        )) => {
            return crate::tactics::prepare_trade_plunder(rules, game, actor, *unit, *route)
                .map(PreparedAction::PlunderTradeRoute);
        }
        Command::System(crate::systems::SystemCommand::Tactics(
            crate::tactics::Command::CoastalRaid { unit, plot, target },
        )) => {
            return crate::tactics::prepare_coastal_raid(rules, game, actor, *unit, *plot, target)
                .map(PreparedAction::CoastalRaid);
        }
        Command::System(SystemCommand::Tactics(crate::tactics::Command::CaptureCivilian {
            unit,
            target,
        })) => {
            use crate::tactics::CivilianCapturePlan;
            let plan =
                crate::tactics::prepare_civilian_capture(rules, game, actor, *unit, *target)?;
            return Ok(match plan {
                CivilianCapturePlan::Stock { attempt, step } => PreparedAction::Move {
                    attempt,
                    plan: step,
                },
                plan @ CivilianCapturePlan::Authored(_) => PreparedAction::CaptureCivilian(plan),
            });
        }
        Command::System(SystemCommand::Tactics(
            cmd
            @ (crate::tactics::Command::Pillage { .. } | crate::tactics::Command::Repair { .. }),
        )) => {
            return crate::tactics::prepare_infrastructure_action(rules, game, actor, cmd)
                .map(PreparedAction::Infrastructure);
        }
        Command::System(SystemCommand::Tactics(crate::tactics::Command::FormFormation {
            unit,
            other,
        })) => {
            return crate::tactics::prepare_formation(rules, game, actor, *unit, *other)
                .map(PreparedAction::FormFormation);
        }
        Command::System(SystemCommand::Tactics(
            cmd @ (crate::tactics::Command::LinkEscort { .. }
            | crate::tactics::Command::LinkEscortFrom { .. }
            | crate::tactics::Command::UnlinkEscort { .. }),
        )) => {
            return crate::tactics::prepare_escort(rules, game, actor, cmd)
                .map(PreparedAction::Escort);
        }
        Command::System(SystemCommand::Tactics(crate::tactics::Command::Engineer {
            unit,
            work,
        })) => {
            return crate::tactics::prepare_engineer_work(rules, game, actor, *unit, work)
                .map(PreparedAction::Engineer);
        }
        Command::System(SystemCommand::Tactics(crate::tactics::Command::Promote {
            unit,
            promotion,
        })) => {
            return crate::tactics::prepare_promotion(rules, game, actor, *unit, promotion)
                .map(PreparedAction::Promote);
        }
        Command::System(crate::systems::SystemCommand::Espionage(cmd)) => {
            return crate::espionage::prepare(rules, game, actor, cmd)
                .map(PreparedAction::Espionage);
        }
        Command::System(SystemCommand::ResolveCapturedCity { city, disposition }) => {
            return capture::prepare(rules, game, actor, *city, *disposition)
                .map(PreparedAction::ResolveCapturedCity);
        }
        Command::System(
            cmd @ (crate::systems::SystemCommand::Trade(_)
            | crate::systems::SystemCommand::EstablishTradeRoute { .. }),
        ) => {
            return crate::systems::prepare_trade(rules, game, actor, cmd)
                .map(PreparedAction::Trade);
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::Propose {
            target,
            give,
            receive,
            duration,
        })) => {
            require(p.alive, "player eliminated")?;
            let plan = crate::diplomacy::OfferProposal::prepare(
                rules,
                game,
                actor,
                *target,
                (give, receive),
                *duration,
            )?;
            return Ok(PreparedAction::DiplomaticOfferProposal { plan, command });
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::RenewAlliance {
            target,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::OfferProposal::prepare_renewal(game, actor, *target)
                .map(PreparedAction::DiplomaticAllianceRenewal);
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::SendMission {
            target,
            embassy,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::MissionProposal::prepare(game, actor, *target, *embassy)
                .map(PreparedAction::DiplomaticMissionProposal);
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::Withdraw {
            offer,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::OfferWithdrawal::prepare(game, actor, *offer)
                .map(PreparedAction::DiplomaticOfferWithdrawal);
        }
        Command::System(crate::systems::SystemCommand::Diplomacy(
            crate::diplomacy::Command::Respond { offer, accept },
        )) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::prepare_offer_response(rules, game, actor, *offer, *accept)
                .map(PreparedAction::DiplomaticOfferResponse);
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::Denounce {
            target,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::DenouncementPlan::prepare(game, actor, *target)
                .map(PreparedAction::DiplomaticDenouncement);
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::DeclareWar {
            target,
            casus_belli,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::WarDeclarationPlan::prepare(
                rules,
                game,
                actor,
                *target,
                *casus_belli,
            )
            .map(PreparedAction::DiplomaticWarDeclaration);
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::MakePeace {
            city_state,
        })) => {
            return crate::diplomacy::CityStatePeacePlan::prepare(game, actor, *city_state)
                .map(PreparedAction::CityStatePeace);
        }
        Command::System(SystemCommand::DeclareWar { target }) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::WarDeclarationPlan::prepare(
                rules,
                game,
                actor,
                *target,
                crate::diplomacy::CasusBelli::Surprise,
            )
            .map(PreparedAction::DiplomaticWarDeclaration);
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::RequestPromise {
            target,
            kind,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::PromiseRequest::prepare(game, actor, *target, *kind)
                .map(PreparedAction::PromiseRequest);
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::RespondPromise {
            promise,
            accept,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::PromiseResponse::prepare(game, actor, *promise, *accept)
                .map(PreparedAction::PromiseResponse);
        }
        Command::System(SystemCommand::Diplomacy(
            crate::diplomacy::Command::RespondDefection { city, accept },
        )) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::prepare_defection_response(
                rules, game, actor, *city, *accept,
            )
            .map(PreparedAction::DefectionResponse);
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::LevyArmy {
            city_state,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::prepare_levy_command(rules, game, actor, *city_state)
                .map(PreparedAction::LevyArmy);
        }
        Command::System(SystemCommand::Diplomacy(
            cmd @ (crate::diplomacy::Command::AppointGovernor { .. }
            | crate::diplomacy::Command::AssignGovernor { .. }
            | crate::diplomacy::Command::PromoteGovernor { .. }),
        )) => {
            return crate::diplomacy::GovernorPlan::prepare(game, actor, cmd)
                .map(PreparedAction::Governor);
        }
        Command::System(
            SystemCommand::Diplomacy(crate::diplomacy::Command::SendEnvoy { city_state })
            | SystemCommand::SendEnvoy { city_state },
        ) => {
            require(p.alive, "player eliminated")?;
            return crate::diplomacy::EnvoyDispatch::prepare(rules, game, actor, *city_state)
                .map(PreparedAction::SendEnvoy);
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::IssueQuest {
            target,
            quest,
        })) => {
            require(p.alive, "player eliminated")?;
            let plan =
                crate::diplomacy::QuestIssuePlan::prepare(rules, game, actor, *target, quest)?;
            return Ok(PreparedAction::IssueQuest { plan, command });
        }
        Command::System(SystemCommand::Congress(cmd @ crate::congress::Command::Vote { .. })) => {
            return crate::congress::prepare_ballot(rules, game, actor, cmd)
                .map(PreparedAction::CongressBallot);
        }
        Command::System(SystemCommand::Congress(crate::congress::Command::Emergency(cmd))) => {
            require(p.alive, "player eliminated")?;
            return crate::congress::prepare_emergency(game, actor, cmd)
                .map(PreparedAction::CongressEmergency);
        }
        Command::System(SystemCommand::Environment(cmd)) => {
            require(p.alive, "player eliminated")?;
            return crate::environment::prepare(rules, game, actor, cmd)
                .map(PreparedAction::Environment);
        }
        Command::System(SystemCommand::CityEconomy(cmd)) => {
            require(p.alive, "player eliminated")?;
            return city_economy::prepare(rules, game, actor, cmd).map(PreparedAction::CityEconomy);
        }
        Command::System(SystemCommand::RockBand(cmd)) => {
            require(p.alive, "player eliminated")?;
            return rock_bands::prepare(rules, game, actor, cmd).map(PreparedAction::RockBand);
        }
        Command::System(SystemCommand::Civilization(cmd)) => {
            require(p.alive, "player eliminated")?;
            return civilization::actions::prepare(rules, game, actor, cmd)
                .map(PreparedAction::Civilization);
        }
        Command::System(SystemCommand::Religion(cmd)) => {
            require(p.alive, "player eliminated")?;
            return religion::prepare(rules, game, actor, cmd).map(PreparedAction::Religion);
        }
        Command::System(SystemCommand::SpreadReligion { unit, city }) => {
            require(p.alive, "player eliminated")?;
            let cmd = religion::Command::Spread {
                unit: *unit,
                city: *city,
            };
            return religion::prepare(rules, game, actor, &cmd).map(PreparedAction::Religion);
        }
        Command::System(crate::systems::SystemCommand::Culture(
            crate::culture::Command::Recruit { class, payment },
        )) => {
            require(p.alive, "player eliminated")?;
            return crate::culture::prepare_recruitment(rules, game, actor, *class, payment)
                .map(PreparedAction::RecruitGreatPerson);
        }
        Command::System(SystemCommand::Culture(crate::culture::Command::Pass { class })) => {
            require(p.alive, "player eliminated")?;
            return crate::culture::PersonPass::prepare(rules, game, actor, *class)
                .map(PreparedAction::PassGreatPerson);
        }
        Command::System(SystemCommand::Culture(crate::culture::Command::MovePerson {
            person,
            to,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::culture::PersonMove::prepare(rules, game, actor, *person, *to)
                .map(PreparedAction::MoveGreatPerson);
        }
        Command::System(SystemCommand::Culture(crate::culture::Command::TransferPerson {
            person,
            city,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::culture::PersonTransfer::prepare(rules, game, actor, *person, *city)
                .map(PreparedAction::TransferGreatPerson);
        }
        Command::System(SystemCommand::Culture(crate::culture::Command::Activate {
            person,
            target,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::culture::PersonActivation::prepare(rules, game, actor, *person, target)
                .map(PreparedAction::ActivateGreatPerson);
        }
        Command::System(SystemCommand::Culture(
            cmd @ (crate::culture::Command::MoveWork { .. }
            | crate::culture::Command::SwapWorks { .. }),
        )) => {
            require(p.alive, "player eliminated")?;
            return crate::culture::WorkRelocation::prepare(game, actor, cmd)
                .map(PreparedAction::RelocateGreatWork);
        }
        Command::System(SystemCommand::Culture(
            command @ (crate::culture::Command::Excavate { .. }
            | crate::culture::Command::Dig { .. }),
        )) => {
            require(p.alive, "player eliminated")?;
            return crate::culture::Excavation::prepare(rules, game, actor, command)
                .map(PreparedAction::Excavate);
        }
        Command::System(SystemCommand::Culture(
            crate::culture::Command::ChooseArtifactOrigin { origin },
        )) => {
            return crate::culture::ArtifactOriginSelection::prepare(rules, game, actor, *origin)
                .map(PreparedAction::ChooseArtifactOrigin);
        }
        Command::System(SystemCommand::Culture(crate::culture::Command::PurchaseNaturalist {
            city,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::culture::NaturalistPurchase::prepare(rules, game, actor, *city)
                .map(PreparedAction::PurchaseNaturalist);
        }
        Command::System(SystemCommand::Culture(crate::culture::Command::FoundPark {
            unit,
            city,
            plots,
        })) => {
            require(p.alive, "player eliminated")?;
            return crate::culture::ParkDesignation::prepare(
                rules, game, actor, *unit, *city, *plots,
            )
            .map(PreparedAction::DesignateNationalPark);
        }
        Command::System(cmd) => crate::systems::validate(rules, game, actor, cmd),
        Command::EndTurn => {
            require(
                capture_obligations(game, actor).next().is_none(),
                "resolve captured city disposition before End Turn",
            )?;
            super::turn::preflight_end_turn(rules, game, actor)?;
            require(
                observed_obligations.map_or_else(
                    || obligations(rules, game, actor, policy_rules).is_empty(),
                    <[Obligation]>::is_empty,
                ),
                "mandatory decisions remain",
            )?;
            return Ok(PreparedAction::EndTurn);
        }
    }
    .map(|_| PreparedAction::Legacy(command))
}

pub(crate) fn blocking_obligations<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = Obligation> + Clone + 'a {
    blocking_obligations_with_rules(rules, game, actor, None)
}

pub(crate) fn blocking_obligations_with_rules<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    compiled: Option<&DecisionRules<'_>>,
) -> impl Iterator<Item = Obligation> + Clone + 'a {
    (rules.id != STOCK_RULESET_ID)
        .then(|| capture_obligations(game, actor))
        .into_iter()
        .flatten()
        .chain(policy_loadout_obligation(rules, game, actor, compiled))
}

fn capture_obligations(
    game: &Game,
    actor: PlayerId,
) -> impl Iterator<Item = Obligation> + Clone + '_ {
    game.systems
        .pending_captures
        .iter()
        .filter(move |(_, capture)| capture.captor == actor)
        .map(|(&city, _)| Obligation::CapturedCity(city))
}

fn policy_loadout_obligation(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    compiled: Option<&DecisionRules<'_>>,
) -> Option<Obligation> {
    game.players
        .get(actor)
        .is_some_and(|p| {
            p.kind == PlayerKind::Major
                && !crate::government::policy_confirmation_blocked(rules, p, game.turn)
                && !crate::ordinary_content::policy_loadout_ready(rules, game, actor, compiled)
        })
        .then_some(Obligation::PolicyLoadout)
}

pub(crate) fn obligations(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    compiled: Option<&DecisionRules<'_>>,
) -> Vec<Obligation> {
    match game.phase {
        Phase::Finished => return vec![],
        Phase::WorldCongress(_) => {
            return crate::congress::pending_decision(rules, game, actor)
                .map(|_| Obligation::Congress)
                .into_iter()
                .collect();
        }
        Phase::Decisions => {}
    }
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out: Vec<_> = capture_obligations(game, actor)
        .chain(policy_loadout_obligation(rules, game, actor, compiled))
        .collect();
    if p.kind != PlayerKind::Major {
        return out;
    }
    out.extend(
        crate::culture::reserved_recruitments(rules, game, actor).map(Obligation::GreatPerson),
    );
    if rules.id == STOCK_RULESET_ID
        && crate::culture::pending_artifact_choice(game, actor).is_some()
    {
        out.push(Obligation::ArtifactOrigin);
    }
    out.extend(
        game.systems
            .diplomacy
            .defections
            .iter()
            .filter(|(city, intent)| {
                intent.recipient == actor && crate::diplomacy::valid_defection(game, **city, intent)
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
    if game
        .systems
        .environment
        .eras
        .get(&actor)
        .is_some_and(|era| era.pending_dedication)
    {
        out.push(Obligation::Dedication);
    }
    if rules.id == STOCK_RULESET_ID && p.cities.is_empty() {
        return out;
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
        if game
            .cities
            .get(*id)
            .is_some_and(|c| c.production.is_none() && c.production_bank.queue.is_empty())
        {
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
    compiled: Option<ActivationRules<'_, '_>>,
) -> AppliedAction {
    let mut events = Vec::new();
    let mut movement = None;
    match action {
        PreparedAction::UnlockPolicies(gold_cost) => {
            let p = game.players.get_mut(actor).unwrap();
            p.gold.spend_cents(gold_cost);
            p.free_configuration = true;
        }
        PreparedAction::Configuration { target, gold_cost } => {
            game.players
                .get_mut(actor)
                .unwrap()
                .gold
                .spend_cents(gold_cost);
            match target {
                ConfigurationTarget::Government(destination) => {
                    crate::government::adopt(rules, game, actor, destination)
                }
                ConfigurationTarget::Policies(policies) => {
                    crate::government::confirm_policy_change(rules, game, actor);
                    if policies.len() >= 6 {
                        research_boosts::record(
                            game,
                            actor,
                            BoostEvent::Occurred(Historical::GovernmentWithSixPolicies),
                        );
                    }
                    let previously_blocked_bands =
                        crate::ordinary_content::blocks_foreign_rock_bands(rules, game, actor);
                    game.players.get_mut(actor).unwrap().policies = policies;
                    if !previously_blocked_bands
                        && crate::ordinary_content::blocks_foreign_rock_bands(rules, game, actor)
                    {
                        use crate::diplomacy::border_expulsion::{AccessLoss, relocate};
                        relocate(rules, game, AccessLoss::MusicCensorship(actor), &mut events);
                    }
                }
            }
            crate::environment::refresh_owner_free_power(rules, game, actor);
        }
        PreparedAction::Attack {
            attacker,
            target: ResolvedAttackTarget::Physical(target),
            resolution,
            city_defeat,
        } => combat(
            rules,
            game,
            attacker,
            target,
            resolution,
            city_defeat,
            &mut events,
        ),
        PreparedAction::Attack {
            attacker,
            target: ResolvedAttackTarget::GreatPerson(index, plot),
            ..
        } => {
            let (actor, from) = begin_direct_melee(game, attacker);
            crate::culture::displace_hostile_person(rules, game, index as usize, plot, &mut events);
            finish_direct_noncombat_melee(
                rules,
                game,
                actor,
                MovementAttempt {
                    unit: attacker,
                    from,
                    to: plot,
                },
                &mut events,
            );
        }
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
        PreparedAction::SwapUnits(_) => unreachable!("Swap Units publishes each leg separately"),
        PreparedAction::UnitOrder(plan) => {
            if let Some(owner) = plan.apply(rules, game) {
                events.push(format!(
                    "Player {} eliminated after disbanding last unit",
                    owner.0
                ));
                if game
                    .players
                    .iter()
                    .any(|(_, player)| player.alive && player.kind == PlayerKind::Major)
                {
                    super::turn::advance_after_activation(
                        rules,
                        game,
                        owner,
                        &mut events,
                        compiled,
                    );
                }
            }
        }
        PreparedAction::WanderNearCamp {
            unit,
            home,
            destinations,
        } => {
            let destination = if destinations.is_empty() {
                home
            } else {
                // The pool fits inside the five-tile radius. Even its singleton
                // case consumes one draw from the synchronous gameplay stream.
                let index = game.rng.gameplay.native_below(destinations.len() as u16) as usize;
                destinations[index]
            };
            let state = game.units.get(unit).expect("prepared Free City defender");
            if let Ok(order) = crate::unit_orders::Plan::prepare(
                rules,
                game,
                unit,
                state,
                &Command::MoveTo { unit, destination },
            ) {
                order.apply(rules, game);
            }
        }
        PreparedAction::AirPillage { plan } => {
            events.extend(crate::air::apply_pillage(rules, game, plan));
        }
        PreparedAction::DefensiveStrike(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::Airlift { plan } => {
            events.extend(crate::air::apply_airlift(rules, game, plan));
        }
        PreparedAction::AirFlight(plan) => {
            events.extend(crate::air::apply_flight(rules, game, plan));
        }
        PreparedAction::AirStrike(plan) => {
            events.extend(crate::air::apply_strike(rules, game, plan));
        }
        PreparedAction::AirLaunch(plan) => {
            events.extend(crate::air::apply_launch(rules, game, plan));
        }
        PreparedAction::CleanFallout(plan) => {
            events.extend(crate::air::apply_clean_fallout(rules, game, plan));
        }
        PreparedAction::Jump(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::Paradrop { attempt, plan } => {
            events.extend(crate::tactics::apply_paradrop(rules, game, plan));
            movement = Some(attempt);
        }
        PreparedAction::Religion(plan) => events.extend(plan.apply(rules, game, actor)),
        PreparedAction::RecruitGreatPerson(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::PassGreatPerson(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::MoveGreatPerson(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::TransferGreatPerson(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::ActivateGreatPerson(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::RelocateGreatWork(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::Excavate(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::ChooseArtifactOrigin(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::PurchaseNaturalist(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::DesignateNationalPark(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::SelectResearch(plan) => {
            plan.apply(rules, game, actor, compiled.map(|(research, _)| research))
                .expect("validated research selection");
        }
        PreparedAction::SelectProduction(plan) => {
            let (city, item) = plan.order();
            let rating = crate::npc::city_state_improvements::selected_order_rating(
                rules, game, city, item,
            );
            crate::production::apply_direct_selection(rules, game, plan);
            if let Some(rating) = rating {
                crate::npc::city_state_improvements::remember_selected_order(game, city, rating);
            }
        }
        PreparedAction::EditProductionQueue(plan) => {
            crate::production::apply_queue_edit(rules, game, plan);
        }
        PreparedAction::Purchase {
            city,
            item,
            currency,
            currency_cost,
            resource_payment,
            placement,
        } => {
            crate::unit_economy::pay_resource(
                game.players.get_mut(actor).unwrap(),
                resource_payment.as_ref(),
            )
            .expect("purchase quote is still funded");
            if resource_payment.is_some() {
                crate::resources::note_resource_owner_change(game, actor);
            }
            if let Production::Unit(order) = &item {
                crate::environment::record_carbon_payment(
                    game,
                    actor,
                    resource_payment.as_ref(),
                    crate::environment::CarbonUsage::Unit,
                );
                if crate::production::is_stock_janissary(rules, order.as_str()) {
                    crate::production::charge_janissary_population(rules, game, city);
                }
            }
            let p = game.players.get_mut(actor).unwrap();
            match currency {
                Currency::Gold => p.gold.spend_cents(currency_cost),
                Currency::Faith => p.faith.spend(currency_cost),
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
            crate::production::advance_queue(rules, game, city);
        }
        PreparedAction::Upgrade { unit, plan } => {
            let replacement = apply_field_upgrade(rules, game, unit, plan);
            events.push(format!(
                "Unit {} upgraded to unit {}",
                unit.0, replacement.0
            ));
        }
        PreparedAction::Work(plan) => plan.apply(rules, game, actor, &mut events),
        PreparedAction::Harvest(plan) => plan.apply(rules, game, actor, &mut events),
        PreparedAction::RemoveImprovement(plan) => plan.apply(rules, game, &mut events),
        PreparedAction::Espionage(plan) => {
            events.extend(crate::espionage::apply_plan(rules, game, actor, plan));
        }
        PreparedAction::ResolveCapturedCity(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::Trade(plan) => {
            events.extend(crate::trade::apply_plan(rules, game, actor, plan));
        }
        PreparedAction::PlunderTradeRoute(plan) => {
            events.extend(crate::tactics::apply_trade_plunder(rules, game, plan));
        }
        PreparedAction::CoastalRaid(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::CaptureCivilian(plan) => {
            events.extend(plan.apply(rules, game, actor));
        }
        PreparedAction::Infrastructure(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::FormFormation(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::Escort(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::Promote(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::Engineer(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::DiplomaticOfferProposal { plan, command } => {
            let Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::Propose {
                give,
                receive,
                ..
            })) = command
            else {
                unreachable!("offer proposal plan requires its original command");
            };
            events.extend(plan.apply(rules, game, give, receive));
        }
        PreparedAction::DiplomaticAllianceRenewal(plan) => {
            events.extend(plan.apply_renewal(rules, game));
        }
        PreparedAction::DiplomaticMissionProposal(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::DiplomaticOfferWithdrawal(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::DiplomaticOfferResponse(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::DiplomaticDenouncement(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::DiplomaticWarDeclaration(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::CityStatePeace(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::PromiseRequest(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::PromiseResponse(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::DefectionResponse(plan) => {
            events.extend(plan.apply(rules, game));
            if game.players.get(actor).is_some_and(|player| !player.alive) {
                super::turn::advance_after_activation(rules, game, actor, &mut events, compiled);
            }
        }
        PreparedAction::LevyArmy(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::Governor(plan) => {
            events.extend(plan.apply(rules, game));
            crate::environment::refresh_owner_free_power(rules, game, actor);
        }
        PreparedAction::SendEnvoy(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::IssueQuest { plan, command } => {
            let Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::IssueQuest {
                quest,
                ..
            })) = command
            else {
                unreachable!("quest issue plan requires its original command");
            };
            events.extend(plan.apply(rules, game, quest));
        }
        PreparedAction::CongressBallot(plan) => {
            events.extend(plan.apply(game));
            super::turn::advance_after_ballot(rules, game, &mut events, compiled);
        }
        PreparedAction::CongressEmergency(plan) => {
            events.extend(plan.apply(game));
            super::turn::advance_after_ballot(rules, game, &mut events, compiled);
        }
        PreparedAction::Environment(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::CityEconomy(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::RockBand(plan) => {
            events.extend(rock_bands::apply_plan(rules, game, plan));
        }
        PreparedAction::Civilization(plan) => {
            events.extend(plan.apply(rules, game));
        }
        PreparedAction::EndTurn => {
            super::turn::end_turn(rules, game, actor, &mut events, compiled);
        }
        PreparedAction::Legacy(command) => apply_legacy(rules, game, actor, command, &mut events),
    }
    AppliedAction { events, movement }
}

pub(crate) fn apply_move(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    attempt: &MovementAttempt,
    plan: query::movement::StepPlan,
    events: &mut Vec<String>,
) {
    apply_move_with_passage(rules, game, actor, attempt, plan, &[], events);
}

fn apply_move_with_passage(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    attempt: &MovementAttempt,
    plan: query::movement::StepPlan,
    passage: &[query::movement::TransitWaypoint],
    events: &mut Vec<String>,
) {
    let MovementAttempt { unit, from, to } = *attempt;
    match plan {
        query::movement::StepPlan::Move { member, companions } => {
            let steps = || std::iter::once(&member).chain(&companions);
            let stock = rules.id == crate::content::STOCK_RULESET_ID;
            let fortified_turns = if stock {
                crate::tactics::stock_entry_fortification_turns(rules, game, to)
            } else {
                0
            };
            for step in steps() {
                crate::tactics::update_recovery_after_action(game, step.id);
                let remaining = if stock {
                    game.units.get(step.id).unwrap().movement
                } else {
                    step.remaining
                };
                crate::tactics::place_moving_unit(game, step.id, to, remaining, step.embarked);
                let moved = game.units.get_mut(step.id).unwrap();
                moved.movement_start = step.allowance;
                moved.fortified_turns = fortified_turns;
            }
            if stock {
                // Resolve hostile residents with the formation in place before charging the step.
                crate::tactics::resolve_stock_movement_entry(rules, game, unit, to, events);
                for step in steps() {
                    if let Some(unit) = game.units.get_mut(step.id) {
                        unit.movement = step.remaining;
                    }
                }
            }
            crate::tactics::mark_escort_movement(rules, game, unit);
            // Passage is already committed. A grant must see the vacated
            // origin and occupied destination when it checks deployment.
            for waypoint in passage {
                for (index, step) in steps().enumerate() {
                    events.extend(crate::environment::collect_meteor_site_on_entry(
                        rules,
                        game,
                        step.id,
                        waypoint.plot,
                        waypoint.embarked & (1 << index) != 0,
                    ));
                }
            }
            for step in steps() {
                events.extend(if stock {
                    crate::tactics::on_unit_enter_without_capture(rules, game, step.id)
                } else {
                    crate::tactics::on_unit_enter(rules, game, step.id)
                });
                crate::geography::unit_moved(rules, game, step.id);
                let actual_to = game.units.get(step.id).map_or(to, |u| u.plot);
                emit_game_event(
                    game,
                    GameEvent::UnitMoved {
                        actor,
                        unit: step.id,
                        from,
                        to: actual_to,
                    },
                );
            }
            crate::religion::on_unit_moved(rules, game);
            events.push(format!("Unit {} moved to {}", unit.0, to.0));
        }
        query::movement::StepPlan::Stop { companions } => {
            for id in std::iter::once(unit).chain(companions) {
                let member = game.units.get_mut(id).unwrap();
                if rules.id == crate::content::STOCK_RULESET_ID {
                    member.resume_attention();
                } else {
                    member.mark_activity();
                    member.movement = crate::MovementPoints::ZERO;
                }
            }
            crate::visibility::reveal_attempted_plot(rules, game, actor, to);
            events.push(format!("Unit {} movement stopped at {}", unit.0, to.0));
        }
    }
}

pub(super) fn apply_transit(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    attempt: &MovementAttempt,
    plan: query::movement::PreparedTransit,
    events: &mut Vec<String>,
) -> crate::visibility::PassageSight {
    let mut from = attempt.from;
    for waypoint in &plan.through {
        let plot = waypoint.plot;
        for &unit in &plan.participants {
            crate::npc::on_unit_enter_at(rules, game, unit, plot);
            crate::geography::unit_passed_through(rules, game, unit, plot);
            crate::religion::unit_passed_through(game, unit, plot);
            emit_game_event(
                game,
                GameEvent::UnitMoved {
                    actor,
                    unit,
                    from,
                    to: plot,
                },
            );
        }
        from = plot;
    }
    let final_step = MovementAttempt::new(attempt.unit, from, attempt.to);
    apply_move_with_passage(
        rules,
        game,
        actor,
        &final_step,
        plan.final_step,
        &plan.through,
        events,
    );
    crate::visibility::PassageSight {
        actor,
        participants: plan.participants,
        waypoints: plan.through,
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
        Command::Attack { .. } | Command::PriorityTarget { .. } => {
            unreachable!("attacks carry a prepared method")
        }
        Command::SkipUnit { .. }
        | Command::SleepUnit { .. }
        | Command::AlertUnit { .. }
        | Command::WakeUnit { .. }
        | Command::DisbandUnit { .. }
        | Command::FortifyUnit { .. }
        | Command::FortifyUntilHealed { .. }
        | Command::RestAndRepair { .. }
        | Command::MoveTo { .. }
        | Command::AutomateExploration { .. } => {
            unreachable!("unit orders carry a prepared action")
        }
        Command::WanderNearCamp { .. } => {
            unreachable!("Wander Near Camp carries its candidate pool")
        }
        Command::PromoteUnit { .. } => unreachable!("implicit unit promotions are rejected"),
        Command::System(SystemCommand::Tactics(crate::tactics::Command::Jump { .. })) => {
            unreachable!("Jump uses a prepared action")
        }
        Command::System(SystemCommand::Tactics(crate::tactics::Command::Promote { .. })) => {
            unreachable!("unit promotions use a prepared action")
        }
        Command::System(SystemCommand::Tactics(
            crate::tactics::Command::LinkEscort { .. }
            | crate::tactics::Command::LinkEscortFrom { .. }
            | crate::tactics::Command::UnlinkEscort { .. },
        )) => {
            unreachable!("escort orders use a prepared action")
        }
        Command::ImproveTile { .. }
        | Command::RepairTile { .. }
        | Command::RemoveFeature { .. } => {
            unreachable!("worker operation has its own prepared action")
        }
        Command::ChooseResearch { .. }
        | Command::ChooseCivic { .. }
        | Command::ChooseResearchDestination { .. }
        | Command::AppendResearchDestination { .. }
        | Command::CancelResearchDestination { .. } => {
            unreachable!("research selections carry a prepared action")
        }
        Command::AssignCitizen { .. }
        | Command::SetCitizenFocus { .. }
        | Command::System(SystemCommand::CityEconomy(_)) => {
            unreachable!("city economy decisions carry a prepared action")
        }
        Command::System(SystemCommand::RockBand(_)) => {
            unreachable!("Rock Band commands carry a prepared action")
        }
        Command::System(SystemCommand::Civilization(_)) => {
            unreachable!("civilization commands carry a prepared action")
        }
        Command::UnlockPolicies | Command::SetGovernment { .. } | Command::SetPolicies { .. } => {
            unreachable!("configuration has a prepared action")
        }
        Command::System(SystemCommand::Environment(_)) => {
            unreachable!("environment decisions carry a prepared action")
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::IssueQuest {
            ..
        })) => {
            unreachable!("quest issues carry a prepared action")
        }
        Command::System(SystemCommand::Diplomacy(crate::diplomacy::Command::RenewAlliance {
            ..
        })) => {
            unreachable!("alliance renewals carry a prepared offer proposal")
        }
        Command::System(SystemCommand::Religion(_) | SystemCommand::SpreadReligion { .. }) => {
            unreachable!("religion commands carry a prepared action")
        }
        Command::System(command) => {
            events.extend(crate::systems::apply(rules, game, actor, command))
        }
        Command::EndTurn => unreachable!("End Turn carries a prepared action"),
        Command::MoveUnit { .. }
        | Command::SwapUnits { .. }
        | Command::FoundCity { .. }
        | Command::SetProduction { .. }
        | Command::EditProductionQueue { .. }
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
    crate::city_economy::builder_plot_changed(rules, game, plot);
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
fn apply_field_upgrade(
    rules: &Ruleset,
    game: &mut Game,
    old_id: UnitId,
    plan: crate::unit_economy::UpgradePlan<'_>,
) -> UnitId {
    use crate::unit_economy::adapter::{stock_upgrade_materials, upgrade_facts};

    let stock = rules.id == STOCK_RULESET_ID;
    let old = game.units.get(old_id).unwrap().clone();
    if !stock {
        let player = game.players.get_mut(old.owner).unwrap();
        crate::unit_economy::pay_upgrade(player, &plan.quote)
            .expect("upgrade quote is still funded");
        record_upgrade_materials(game, old.owner, plan.quote.resource.as_ref());
    }
    let stock_facts = stock.then(|| upgrade_facts(game, old_id));
    let original_owner = game
        .units
        .original_owner(old_id)
        .filter(|&owner| owner != old.owner);
    let target = plan.target;
    let definition = &rules.units[target];
    let rank = crate::tactics::formation(game, old_id);
    let mut progress = UnitUpgradeProgress::from_unit(
        &old,
        crate::tactics::promotion_level(game, old_id),
        target,
        definition,
    );
    if stock {
        progress.upgrade_experience_modifier_q8 =
            crate::tactics::stock_upgrade_experience_modifier(rules, game, old_id, &old);
    }
    let level = progress.promotion_progress.promotion_level;
    let levy_positions: Vec<_> = game
        .systems
        .diplomacy
        .levies
        .iter()
        .enumerate()
        .filter(|(_, state)| !state.returned && state.controller == old.owner)
        .filter_map(|(levy, state)| {
            let position = state.units.iter().position(|&unit| unit == old_id)?;
            Some((levy, position))
        })
        .collect();
    let failed_rebase_landing = game.systems.air.failed_rebase_landing(old_id);
    let aircraft = game.systems.air.unpair_aircraft(old_id);
    // Retain existing simulator bookkeeping for civilization effects and Fjord visits.
    let civilization = game.systems.civilization.units.get(&old_id).cloned();
    let gifts = game.systems.geography.unit_gifts.remove(&old_id);
    let fjord_visits = game.systems.geography.fjord_visits.remove(&old_id);
    // The stock loss callback can defeat the owner before the successor is registered.
    crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, old_id);
    let landing = if stock
        && (definition.domain == Domain::Air || crate::tactics::military_kind(rules, target))
    {
        let successor = Unit {
            owner: old.owner,
            kind: game.units.kind_for_key(target),
            plot: old.plot,
            embarked: old.embarked,
            ..Default::default()
        };
        crate::diplomacy::border_expulsion::stock_direct_unit_placement(
            rules, game, &successor, definition,
        )
    } else {
        Some((old.plot, old.embarked && definition.domain == Domain::Land))
    };

    let id = if let Some((plot, _)) = landing {
        spawn_unit_with_origin(
            rules,
            game,
            old.owner,
            target,
            plot,
            None,
            UnitAcquisitionSource::Grant,
        )
    } else {
        let id = crate::lifecycle::create_unplaced_unit(rules, game, old.owner, &target.into());
        research_boosts::unit_registered(rules, game, old.owner, target);
        id
    };
    if stock {
        let registered_experience = if let Some(unit) = game.units.get(id) {
            unit.experience
        } else {
            game.units
                .unplaced_mut(id)
                .unwrap()
                .training
                .promotion_progress
                .take()
                .map_or(0, |progress| progress.experience)
        };
        if registered_experience > 0 {
            // XP earned during registration locks the successor against the later XP transfer.
            progress.promotion_progress.experience = registered_experience;
            progress.promotion_progress.promotion_ready = true;
        }
        // Gold settles after registration and before restoring rank, which can trigger a boost.
        game.players
            .get_mut(old.owner)
            .unwrap()
            .gold
            .spend_cents(plan.quote.gold);
    }
    if let Some((_, embarked)) = landing {
        let unit = game.units.get_mut(id).unwrap();
        unit.embarked = embarked;
        unit.hp = progress.hp;
        if rank > 1 {
            crate::tactics::set_formation(rules, game, id, rank);
        }
        game.systems.tactics.promotion_levels.insert(id, level);
        progress.apply_after_damage(game.units.get_mut(id).unwrap());
        if let Some(state) = civilization {
            game.systems.civilization.units.insert(id, state);
        }
        if let Some(gifts) = gifts {
            game.systems.geography.unit_gifts.insert(id, gifts);
        }
        if let Some(visits) = fjord_visits {
            game.systems.geography.fjord_visits.insert(id, visits);
        }
    } else {
        game.units.unplaced_mut(id).unwrap().formation = match rank {
            2 => UnitFormation::CorpsOrFleet,
            3 => UnitFormation::ArmyOrArmada,
            _ => UnitFormation::Single,
        };
        research_boosts::formation_changed(rules, game, old.owner, rank);
        game.units.unplaced_mut(id).unwrap().upgrade = Some(progress);
    }
    for (levy, position) in levy_positions {
        let units = &mut game.systems.diplomacy.levies[levy].units;
        units.insert(position.min(units.len()), id);
    }
    if stock && let Some(owner) = original_owner {
        game.units.restore_original_owner(id, owner);
    }
    if let Some(aircraft) = aircraft
        && definition.domain == Domain::Air
    {
        game.systems.air.pair_aircraft(rules, id, aircraft);
        if let Some(destination) = failed_rebase_landing
            && game.units.get(id).is_some_and(|unit| unit.plot == old.plot)
        {
            game.systems
                .air
                .record_failed_rebase_landing(id, destination);
        }
    }
    if let Some(unit) = game.units.get_mut(id) {
        if stock {
            unit.standing_order = old.upgrade_waiting_order();
        } else {
            unit.activity = old.activity;
        }
        unit.movement = crate::MovementPoints::ZERO;
    }
    if let Some(facts) = stock_facts
        && let Some(payment) =
            stock_upgrade_materials(rules, game, id, &rules.units[old.kind.as_str()], facts)
    {
        game.players
            .get_mut(old.owner)
            .unwrap()
            .resources
            .deduct_clamped(&payment.resource, payment.amount);
        record_upgrade_materials(game, old.owner, Some(&payment));
    }
    crate::tactics::on_unit_created(rules, game, id);
    id
}

fn record_upgrade_materials(
    game: &mut Game,
    owner: PlayerId,
    payment: Option<&crate::unit_economy::ResourcePayment>,
) {
    if payment.is_some() {
        crate::resources::note_resource_owner_change(game, owner);
        crate::environment::record_carbon_payment(
            game,
            owner,
            payment,
            crate::environment::CarbonUsage::Unit,
        );
    }
}

/// Replace a captured civilian using the recipient's ordinary unit initialization.
pub(crate) fn replace_captured_civilian(
    rules: &Ruleset,
    game: &mut Game,
    victim: UnitId,
    recipient: PlayerId,
) -> (Option<UnitId>, bool) {
    let previous = game
        .units
        .get(victim)
        .expect("validated capture target")
        .clone();
    let defeated = crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, victim);
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let replacement_can_embark = !stock
        || !previous.embarked
        || game.board.get(previous.plot).is_some_and(|plot| {
            let capabilities = query::stock_civilian_movement_capabilities(
                rules,
                game,
                recipient,
                Some(previous.owner),
                &previous.kind,
            );
            query::terrain_entry_allowed(&capabilities, plot)
        });
    if stock
        && (!replacement_can_embark
            || !crate::tactics::stock_replacement_slot_open(rules, game, &previous, recipient))
    {
        let order = previous.kind.as_str().into();
        let id = crate::lifecycle::create_unplaced_unit(rules, game, recipient, &order);
        crate::lifecycle::remove_unit_with_delayed_owner_slot(rules, game, id);
        return (None, defeated);
    }
    let id = spawn_unit_with_origin(
        rules,
        game,
        recipient,
        previous.kind.as_str(),
        previous.plot,
        None,
        UnitAcquisitionSource::Grant,
    );
    let unit = game.units.get_mut(id).unwrap();
    unit.hp = previous.hp;
    unit.embarked = previous.embarked;
    unit.religion = previous.religion;
    unit.religious_strength = previous.religious_strength;
    if previous.charges > 0 && (stock || rules.units[previous.kind.as_str()].can_improve) {
        unit.charges = previous.charges;
    }
    unit.mark_activity();
    unit.movement = crate::MovementPoints::ZERO;
    unit.attacks_remaining = 0;
    game.systems
        .tactics
        .civilian_origins
        .insert(id, previous.owner);
    (Some(id), defeated)
}

pub(super) fn spawn_unit(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    plot: PlotId,
) -> UnitId {
    let home = game.board.get(plot).and_then(|p| p.city);
    spawn_unit_with_origin(
        rules,
        game,
        actor,
        key,
        plot,
        home,
        UnitAcquisitionSource::Grant,
    )
}

impl From<ProductionSource> for UnitAcquisitionSource {
    fn from(source: ProductionSource) -> Self {
        match source {
            ProductionSource::Production => Self::Production,
            ProductionSource::Purchase => Self::Purchase,
            ProductionSource::Grant => Self::Grant,
            ProductionSource::DistrictGrant => Self::DistrictGrant,
        }
    }
}

pub(super) fn spawn_unit_with_origin(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    plot: PlotId,
    home: Option<CityId>,
    source: UnitAcquisitionSource,
) -> UnitId {
    spawn_unit_with_order(
        rules,
        game,
        actor,
        (key, UnitFormation::Single),
        plot,
        home,
        source,
    )
}

fn spawn_unit_with_order(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    (key, rank): (&str, UnitFormation),
    plot: PlotId,
    home: Option<CityId>,
    source: UnitAcquisitionSource,
) -> UnitId {
    let d = &rules.units[key];
    let (training_movement, movement_ability) = home
        .filter(|_| {
            source.is_trained()
                || (source == UnitAcquisitionSource::DistrictGrant
                    && d.domain == crate::rules::Domain::Sea)
        })
        .map_or((0, None), |city| {
            crate::tactics::training_movement_instruction(rules, game, city, key)
        });
    let dockyard_after_readiness = movement_ability.filter(|(ability, _)| {
        rules.id == STOCK_RULESET_ID
            && source == UnitAcquisitionSource::Production
            && *ability == crate::model::PermanentUnitAbility::RoyalNavyDockyardMovement
    });
    let unit = Unit {
        owner: actor,
        kind: game.units.kind_for_key(key),
        plot,
        hp: 100,
        movement: crate::MovementPoints::from_whole(d.movement),
        attacks_remaining: 1,
        training_movement_bonus: training_movement
            - movement_ability.map_or(0, |(_, amount)| amount),
        permanent_abilities: movement_ability
            .filter(|_| dockyard_after_readiness.is_none())
            .into_iter()
            .collect(),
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
    // Trusted factory: checked acquisition/grant callers must establish a home.
    let archaeological_home = if key == "archaeologist" {
        let city = home
            .filter(|city| game.cities.get(*city).is_some_and(|c| c.owner == actor))
            .expect("archaeologist creation requires an owned explicit source museum");
        let capacity = crate::culture::archaeologist_home_capacity(game, city)
            .expect("archaeologist creation requires an eligible source museum");
        Some((city, capacity))
    } else {
        None
    };
    let id = crate::lifecycle::create_unit(rules, game, unit);
    if let Some((city, capacity)) = archaeological_home {
        game.systems.culture.archaeologist_museum.insert(id, city);
        game.units.get_mut(id).unwrap().charges = capacity;
    }
    let allowance = crate::readiness::movement_allowance(rules, game, id);
    let unit = game.units.get_mut(id).unwrap();
    unit.reset_movement(allowance);
    if let Some((ability, amount)) = dockyard_after_readiness {
        unit.permanent_abilities.insert(ability, amount);
    }
    crate::formation_production::restore_trained_rank(rules, game, id, rank);
    if rank != UnitFormation::Single {
        crate::npc::opening_combat::observe_created_unit(rules, game, actor, id);
    }
    if key == "spy" {
        crate::espionage::initialize(rules, game, id, actor);
    }
    if source == UnitAcquisitionSource::DistrictGrant {
        crate::tactics::on_unit_created(rules, game, id);
    }
    let production_source = match source {
        UnitAcquisitionSource::Production => ProductionSource::Production,
        UnitAcquisitionSource::Purchase => ProductionSource::Purchase,
        UnitAcquisitionSource::DistrictGrant => ProductionSource::DistrictGrant,
        UnitAcquisitionSource::Grant | UnitAcquisitionSource::AncestralHall => {
            ProductionSource::Grant
        }
    };
    crate::civilization::complete::unit_created(rules, game, id, home, production_source);
    if d.can_improve {
        let wonder = crate::ordinary_content::record_builder_wonder_charge(rules, game, id);
        let policy = crate::ordinary_content::acquired_builder_charges(rules, game, actor, source);
        let governor = home.map_or(0, |city| crate::diplomacy::builder_charges(game, city));
        let unit = game.units.get_mut(id).unwrap();
        unit.charges = unit
            .charges
            .saturating_add(wonder)
            .saturating_add(policy)
            .saturating_add(governor);
    }
    if let Some(city) = home
        && source.is_trained()
    {
        crate::tactics::record_training_experience(rules, game, city, id);
        if rules.id == STOCK_RULESET_ID {
            crate::tactics::award_stock_city_training_experience(rules, game, city, id);
        } else {
            let credits = u32::from(crate::diplomacy::trained_unit_experience(game, city) > 0)
                + u32::from(crate::diplomacy::alliance_free_promotion(game, actor));
            if credits > 0
                && !crate::tactics::promotion_choices(rules, game.units.get(id).unwrap()).is_empty()
            {
                crate::tactics::grant_free_promotion(rules, game, id, credits)
                    .expect("promotion eligibility checked");
            }
        }
        if d.domain == crate::rules::Domain::Sea && d.melee > 0 {
            crate::geography::grant_lysefjord_training_promotions(rules, game, id, city);
        }
    }
    if let Some(city) = home {
        crate::religion::unit_created(rules, game, id, city);
    }
    id
}
fn melee_resolve_noncombat_defender(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    target: UnitId,
    civilian: Option<DirectMeleeCivilian>,
    events: &mut Vec<String>,
) {
    let defender = game.units.get_mut(target).unwrap();
    let to = defender.plot;
    if defender.standing_order.automates_movement() {
        defender.resume_attention();
    }
    let stock = rules.id == STOCK_RULESET_ID;
    let embarked_without_combat =
        defender.embarked && !rules.units[defender.kind.as_str()].can_fight_while_embarked;
    // The outgoing roll applies to exposed Support on land or able to fight while embarked.
    if civilian.is_none() && (!stock || !embarked_without_combat) {
        crate::tactics::roll_damage_base(&mut game.rng.gameplay);
    }
    let (actor, from) = begin_direct_melee(game, id);

    match civilian {
        // At this point a linked formation is still at its original plot.
        Some(DirectMeleeCivilian::Capture)
            if crate::tactics::active_escort(rules, game, id).is_none() =>
        {
            crate::tactics::resolve_hostile_civilian_loss(
                rules,
                game,
                target,
                Some((actor, id)),
                events,
            );
        }
        Some(DirectMeleeCivilian::Retreat)
            if crate::tactics::civilian_retreat::try_retreat_unit(rules, game, target, None) =>
        {
            let survivor = game.units.get(target).unwrap();
            events.push(format!(
                "{} retreated",
                rules.units[survivor.kind.as_str()].name
            ));
        }
        _ => {
            let killer = super::defeat::Killer::attack(game, id);
            let defender = game.units.get_mut(target).unwrap();
            let kind = defender.kind.as_str();
            let subject = if civilian.is_some() {
                rules.units[kind].name.as_str()
            } else {
                "Support unit"
            };
            defender.hp = 0;
            super::defeat::resolve(rules, game, target, &killer, events);
            events.push(format!("Unit {} defeated {subject} {}", id.0, target.0));
        }
    }

    finish_direct_noncombat_melee(
        rules,
        game,
        actor,
        MovementAttempt { unit: id, from, to },
        events,
    );
}

fn begin_direct_melee(game: &mut Game, id: UnitId) -> (PlayerId, PlotId) {
    let attacker = game.units.get_mut(id).unwrap();
    attacker.fortified = false;
    attacker.fortified_turns = 0;
    if attacker.standing_order.automates_movement() {
        attacker.resume_attention();
    }
    (attacker.owner, attacker.plot)
}

fn finish_direct_noncombat_melee(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    attempt: MovementAttempt,
    events: &mut Vec<String>,
) {
    let MovementAttempt { unit: id, to, .. } = attempt;
    let stock = rules.id == STOCK_RULESET_ID;
    let hostile = |owner| {
        game.players.get(owner).is_some_and(|owner| owner.alive)
            && query::at_war(game, actor, owner)
    };
    let enemy_remains = if stock {
        game.main_plot_occupants_in_entry_order(rules, to)
            .into_iter()
            .any(|occupant| match occupant {
                MainPlotOccupant::Unit(other) => {
                    let unit = game.units.get(other).unwrap();
                    unit.hp > 0
                        && hostile(unit.owner)
                        && crate::visibility::unit_visible(rules, game, actor, other)
                }
                MainPlotOccupant::GreatPerson(index) => {
                    crate::tactics::combat_assessment::visible_melee_person_owner(
                        game, actor, index, to,
                    )
                    .is_some_and(hostile)
                }
            })
    } else {
        game.units.iter().any(|(other, unit)| {
            unit.plot == to
                && unit.hp > 0
                && unit.kind != "spy"
                && !crate::trade::is_trader(&unit.kind)
                && rules.units[unit.kind.as_str()].class != crate::rules::UnitClass::Religious
                && hostile(unit.owner)
                && crate::visibility::unit_visible(rules, game, actor, other)
        })
    };
    if enemy_remains {
        return;
    }
    if let Ok(plan @ query::movement::StepPlan::Move { .. }) =
        query::movement::prepare_placement(rules, game, id, to, to)
    {
        apply_move(rules, game, actor, &attempt, plan, events);
    }
}

fn physical_attack_strength(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    stats: &query::UnitStats,
    context: &crate::tactics::CombatContext,
    owner: PlayerId,
) -> i32 {
    let attacker = game.units.get(id).expect("checked physical attacker");
    let attacker_def = &rules.units[attacker.kind.as_str()];
    let method = context.method;
    let ranged = method != crate::tactics::AttackMethod::Melee;
    let target = context.opponent;
    let opponent = context.unit();
    let plot = context.to;
    let mut attack = if ranged {
        if method == crate::tactics::AttackMethod::Bombard {
            stats.bombard
        } else {
            stats.ranged
        }
    } else {
        stats.melee
    } + crate::tactics::combat_modifier(rules, game, id, context)
        + super::combat_context::adjacency_modifier(rules, game, id, context);
    if !ranged && !crate::tactics::amphibious(game, id) {
        if attacker.embarked {
            attack -= 10 * i32::from(!attacker_def.can_fight_while_embarked);
        } else if !matches!(target, Some(AttackTarget::City(_)))
            && game.board.is_river_crossing(attacker.plot, plot)
        {
            attack -= 5;
        }
    }
    if let Some(enemy) = opponent {
        attack += super::combat_context::class_modifier(rules, game, id, enemy);
    }
    let defender_domain = opponent
        .and_then(|other| game.units.get(other))
        .map(|unit| rules.units[unit.kind.as_str()].domain);
    if method == crate::tactics::AttackMethod::Ranged
        && attacker_def.class == crate::rules::UnitClass::Ranged
        && (matches!(
            target,
            Some(AttackTarget::City(_) | AttackTarget::District(_))
        ) || (attacker_def.domain == Domain::Land && defender_domain == Some(Domain::Sea)))
    {
        attack -= 17;
    }
    if method == crate::tactics::AttackMethod::Bombard
        && attacker_def.class == crate::rules::UnitClass::Siege
        && attacker_def.domain == Domain::Land
        && defender_domain == Some(Domain::Land)
    {
        attack -= 17;
    }
    attack
        + crate::diplomacy::visibility_combat_bonus(game, attacker.owner, owner)
        + crate::diplomacy::alliance_combat_bonus(game, attacker.owner, owner)
        + crate::civilization::enkidu::strength(rules, game, attacker.owner, owner)
        + crate::civilization::complete::strength(rules, game, id, opponent, true, plot)
        + crate::geography::combat_bonus_at(game, id, plot)
}

fn combat(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    target: AttackTarget,
    resolution: AttackResolution,
    city_defeat: Option<CityDefeat>,
    events: &mut Vec<String>,
) {
    use crate::fortifications::{self, FortifiedSiteId};

    let (method, priority_target) = match resolution {
        AttackResolution::Ordinary(method) => (method, false),
        AttackResolution::PriorityTarget(method) => (method, true),
    };
    let attacker = game.units.get(id).unwrap();
    let attacker_def = &rules.units[attacker.kind.as_str()];
    let stock = rules.id == STOCK_RULESET_ID;
    if method == crate::tactics::AttackMethod::Melee
        && let AttackTarget::Unit(target) = target
    {
        let defender = game.units.get(target).unwrap();
        let definition = &rules.units[defender.kind.as_str()];
        let civilian = crate::tactics::combat_assessment::stock_direct_melee_civilian(
            rules,
            attacker_def.domain,
            &defender.kind,
            defender.embarked,
        );
        let exposed_support = (stock || attacker_def.domain == Domain::Land)
            && definition.formation_class() == crate::rules::FormationClass::Support
            && !super::combat_context::has_physical_combat_strength(
                rules, game, target, defender, definition,
            );
        if civilian.is_some() || exposed_support {
            melee_resolve_noncombat_defender(rules, game, id, target, civilian, events);
            return;
        }
    }

    let attacker = attacker.clone();
    // Retain the original relationship and budget before any encounter effects.
    let advancing_escort: Vec<_> = crate::tactics::movement_participants(game, id)
        .skip(1)
        .map(|peer| (peer, game.units.get(peer).unwrap().movement))
        .collect();
    let attacking_killer = super::defeat::Killer::attack(game, id);
    let defending_killer = match target {
        AttackTarget::Unit(t) => super::defeat::Killer::unit(game, t),
        _ => super::defeat::Killer::city(target_data(game, &target).unwrap().0),
    };
    let score_combat = stock && !priority_target;
    let attacker_value = score_combat.then(|| UnitValue::snapshot(rules, game, id, &attacker));
    let defender_value = if score_combat {
        defending_killer
            .unit
            .as_ref()
            .map(|(id, unit)| UnitValue::snapshot(rules, game, *id, unit))
    } else {
        None
    };
    let defender = defending_killer.unit.as_ref().map(|(_, u)| u.clone());
    let def = query::unit_stats(rules, game, id).unwrap();
    let ranged = method != crate::tactics::AttackMethod::Melee;
    let (owner, plot, _) = target_data(game, &target).unwrap();
    let melee_cost = if stock && !ranged {
        query::movement::melee_entry_cost(rules, game, id, plot)
            .expect("checked melee attack has a terrain entry cost")
    } else {
        crate::MovementPoints::ZERO
    };
    let opponent = match target {
        AttackTarget::Unit(t) => Some(t),
        _ => None,
    };
    let stock_armed_melee = stock
        && !ranged
        && matches!(attacker_def.domain, Domain::Land | Domain::Sea)
        && defending_killer
            .unit
            .as_ref()
            .is_some_and(|(id, unit)| armed_advance::armed(rules, game, *id, unit));
    let armed_advance_has_room =
        stock_armed_melee && armed_advance::has_room_before_damage(rules, game, plot);
    let attack_ctx = crate::tactics::CombatContext {
        opponent: Some(target),
        attacking: true,
        method,
        from: attacker.plot,
        to: plot,
    };
    let attack = physical_attack_strength(rules, game, id, &def, &attack_ctx, owner);
    let defense = match &target {
        AttackTarget::Unit(t) => {
            let u = game.units.get(*t).unwrap();
            let defense_ctx = crate::tactics::CombatContext {
                opponent: Some(AttackTarget::Unit(id)),
                attacking: false,
                ..attack_ctx
            };
            (query::unit_defensive_strength(rules, game, *t).unwrap()
                + crate::tactics::combat_modifier(rules, game, *t, &defense_ctx)
                + crate::diplomacy::visibility_combat_bonus(game, u.owner, attacker.owner)
                + crate::diplomacy::alliance_combat_bonus(game, u.owner, attacker.owner)
                + crate::civilization::enkidu::strength(rules, game, u.owner, attacker.owner)
                + crate::diplomacy::defensive_unit_bonus(game, u.owner, u.plot)
                + crate::civilization::complete::strength(
                    rules,
                    game,
                    *t,
                    Some(id),
                    false,
                    attacker.plot,
                )
                + super::combat_context::terrain_and_fortification_defense(
                    rules,
                    game,
                    *t,
                    super::combat_context::TerrainDefense::UnitAttack,
                )
                + if rules.units[u.kind.as_str()].domain == Domain::Air {
                    0
                } else {
                    crate::geography::combat_bonus_at(game, *t, u.plot)
                        + crate::geography::defense_bonus(game, u.plot)
                        + super::combat_context::adjacency_modifier(rules, game, *t, &defense_ctx)
                        + super::combat_context::class_modifier(rules, game, *t, id)
                })
            .into()
        }
        AttackTarget::City(c) => {
            crate::tactics::city_defense_in_combat(rules, game, *c, id, &attack_ctx)
        }
        AttackTarget::Plot(_) => unreachable!("plot targets are resolved before combat"),
        AttackTarget::District(d) => {
            crate::fortifications::district_defense(rules, game, *d).into()
        }
    };
    let support_target = defender
        .as_ref()
        .is_some_and(|u| rules.units[u.kind.as_str()].class == crate::rules::UnitClass::Support);
    let cannot_retaliate_embarked = defender.as_ref().is_some_and(|unit| {
        unit.embarked && !rules.units[unit.kind.as_str()].can_fight_while_embarked
    });
    let nonpositive_defender_base = defender.as_ref().is_some_and(|unit| {
        query::unit_base_melee_defense(game, unit, &rules.units[unit.kind.as_str()]) <= 0
    });
    let fortified_target = match target {
        AttackTarget::City(city) => Some(FortifiedSiteId::City(city)),
        AttackTarget::District(district) => Some(FortifiedSiteId::District(district)),
        _ => None,
    };
    let city_melee = !ranged && matches!(target, AttackTarget::City(_));
    // City Center melee consumes all three rolls even if there are no Outer Defenses.
    let mut roll = || crate::tactics::roll_damage_base(&mut game.rng.gameplay);
    let city_retaliation_roll = city_melee.then(&mut roll);
    let rolled_damage = if support_target && !ranged {
        CombatDamageRoll::Rounded(i64::from(defender.as_ref().unwrap().hp))
    } else if nonpositive_defender_base {
        CombatDamageRoll::Rounded(65)
    } else {
        CombatDamageRoll::from_fixed_strengths(attack.into(), defense, roll())
    };
    let mut retaliation = if ranged || support_target || cannot_retaliate_embarked {
        0
    } else {
        let roll = city_retaliation_roll.unwrap_or_else(&mut roll);
        CombatDamageRoll::from_fixed_strengths(defense, attack.into(), roll).against_unit()
    };
    let city_wall_roll = city_melee.then(roll);
    let mut damage = rolled_damage.against_unit();
    // Stock melee keeps one unit alive when the exchange would defeat both.
    if stock_armed_melee
        && let Some(defender) = defender.as_ref()
        && damage >= defender.hp
        && retaliation >= attacker.hp
    {
        if damage - defender.hp < retaliation - attacker.hp {
            damage = defender.hp - 1;
        } else {
            retaliation = attacker.hp - 1;
        }
    }
    let plan_site_damage = |game: &mut Game, site_id, melee| {
        let facts = fortifications::site(rules, game, site_id).expect("validated site");
        let is_city = matches!(site_id, FortifiedSiteId::City(_));
        let tower = crate::tactics::bypasses_site_walls(rules, game, id, site_id, method);
        let wall_percent = crate::tactics::site_wall_multiplier(rules, game, id, site_id, method);
        // At a City Center the Siege Tower removes only the protection of the Garrison.
        let bypass = tower && !is_city;
        let full_damage = is_city
            && method == crate::tactics::AttackMethod::Melee
            && crate::civilization::complete::full_city_damage(rules, game, id, facts.city);
        let wall_amount = if facts.remaining > 0 && !bypass {
            let roll = city_wall_roll
                .unwrap_or_else(|| crate::tactics::roll_damage_base(&mut game.rng.gameplay));
            Some(CombatDamageRoll::from_fixed_strengths(
                attack.into(),
                defense,
                roll,
            ))
        } else {
            None
        };
        fortifications::plan_rolled_damage(
            rules,
            game,
            facts,
            Some((attacker.owner, method)),
            fortifications::Damage {
                inner_amount: Some(rolled_damage),
                wall_amount,
                wall_percent,
                bypass,
                full_inner: tower || full_damage,
                melee,
            },
        )
    };
    let stock_site_melee = fortified_target
        .filter(|_| stock && !ranged)
        .map(|site_id| {
            let mut plan = plan_site_damage(game, site_id, true);
            plan.resolve_mutual_lethality(attacker.hp, &mut retaliation);
            plan
        });
    let knockback = opponent
        .filter(|_| !stock)
        .map_or(crate::tactics::Knockback::None, |other| {
            crate::tactics::authored_knockback_plan(
                rules,
                game,
                id,
                other,
                method,
                damage,
                retaliation,
            )
        });
    let damage = damage.saturating_add(match knockback {
        crate::tactics::Knockback::Blocked(extra) => extra,
        _ => 0,
    });
    let expert_extra = !stock
        && crate::tactics::has(game, id, "expert_marksman")
        && attacker.attacks_remaining > 1
        && attacker.has_full_movement(def.movement);
    let moves_after = crate::tactics::moves_after_attacking(game, id);

    let victim_lost = match target {
        AttackTarget::Unit(t) => game.units.get(t).is_some_and(|u| u.hp <= damage),
        _ => false,
    };
    let location = match target {
        AttackTarget::City(_) => crate::diplomacy::BattleLocation::CityCenter {
            target_plot: plot,
            city_owner: owner,
        },
        _ => crate::diplomacy::BattleLocation::Plot(plot),
    };
    crate::diplomacy::record_battle(
        rules,
        game,
        attacker.owner,
        owner,
        location,
        attacker.hp <= retaliation,
        victim_lost,
    );
    let shared_attacker = crate::civilization::enkidu::recipient(rules, game, id, owner);
    let shared_defender = opponent.and_then(|other| {
        crate::civilization::enkidu::recipient(rules, game, other, attacker.owner)
    });
    let (attacker_xp, defender_xp) = if let Some((other, defender)) =
        opponent.zip(defender.as_ref())
        && !(priority_target && nonpositive_defender_base)
    {
        let attack_strength =
            crate::tactics::unit_experience_strength(game, id, &attacker, attacker_def, method);
        let defense_strength = crate::tactics::unit_experience_strength(
            game,
            other,
            defender,
            &rules.units[defender.kind.as_str()],
            crate::tactics::AttackMethod::Melee,
        );
        let attacker_context = crate::tactics::Experience::Unit {
            own_strength: attack_strength,
            enemy_strength: defense_strength,
            ranged,
            initiated: true,
            defeated_enemy: victim_lost,
            opponent: game.players.get(owner).unwrap().kind,
        };
        let defender_context = crate::tactics::Experience::Unit {
            own_strength: defense_strength,
            enemy_strength: attack_strength,
            ranged,
            initiated: false,
            defeated_enemy: false,
            opponent: game.players.get(attacker.owner).unwrap().kind,
        };
        let attacker_xp = crate::tactics::experience_gain(rules, game, id, attacker_context);
        let defender_xp = crate::tactics::experience_gain(rules, game, other, defender_context);
        for (recipient, context) in [
            (shared_attacker, attacker_context),
            (shared_defender, defender_context),
        ] {
            if let Some(recipient) = recipient {
                let gain =
                    crate::tactics::shared_experience_gain(rules, game, recipient.unit, context);
                crate::civilization::enkidu::share_xp(game, Some(recipient), gain);
            }
        }
        (attacker_xp, defender_xp)
    } else {
        (0, 0)
    };
    crate::tactics::update_recovery_after_action(game, id);
    let u = game.units.get_mut(id).unwrap();
    u.hp -= retaliation;
    u.mark_attack();
    if !stock {
        u.attacks_remaining -= 1;
    }
    u.movement = if stock {
        attacker.movement.spend(melee_cost)
    } else if expert_extra {
        attacker.movement
    } else if moves_after {
        attacker.movement.spend(crate::MovementPoints::ONE)
    } else {
        crate::MovementPoints::ZERO
    };
    u.fortified = false;
    u.fortified_turns = 0;
    let unit_target = matches!(target, AttackTarget::Unit(_));
    if stock && !ranged && !unit_target {
        // A melee attack on a fortified site charges the formation even if it stays put.
        for &(peer, _) in &advancing_escort {
            let unit = game.units.get_mut(peer).unwrap();
            unit.movement = unit.movement.spend(melee_cost);
        }
    }
    crate::tactics::award_experience(game, id, attacker_xp);
    let mut advance = false;
    let mut defender_killed = false;
    let mut final_damage = damage;
    let mut defending_district = None;
    let defender_damage = match target {
        AttackTarget::Unit(t) => {
            let damage_result = CombatResultDamage::unit(defender.as_ref().unwrap().hp, damage);
            crate::air::mark_patrol_combat(game, t);
            let u = game.units.get_mut(t).unwrap();
            u.hp -= damage;
            if priority_target {
                crate::unit_orders::clear_defender_operations(rules, u);
            }
            crate::unit_orders::wake_sentry_after_defense(rules, u);
            let lost = u.hp <= 0;
            crate::npc::on_unit_combat(rules, game, id, t);
            crate::tactics::award_experience(game, t, defender_xp);
            if lost {
                defender_killed = super::defeat::resolve(rules, game, t, &attacking_killer, events);
                advance = true;
            } else if let crate::tactics::Knockback::Retreat(to) = knockback {
                combat_displace(rules, game, t, to, &[], None, events);
                advance = true;
                events.push(format!("Unit {} retreated to {}", t.0, to.0));
            }
            damage_result
        }
        AttackTarget::Plot(_) => unreachable!("plot targets are resolved before combat"),
        AttackTarget::City(_) | AttackTarget::District(_) => {
            let plan = stock_site_melee.unwrap_or_else(|| {
                let melee = !ranged && game.units.get(id).is_some_and(|u| u.hp > 0);
                plan_site_damage(game, fortified_target.unwrap(), melee)
            });
            let facts = plan.site.clone();
            let (c, inner_max, inner_hp) = (facts.city, facts.inner_max, facts.inner_hp);
            let already_zero = inner_hp <= 0;
            let result = plan.apply(game);
            if stock && !ranged {
                final_damage = result.inner_damage.max(0);
            }
            let reduced_to_zero = result.reduced_to_zero;
            let context = crate::tactics::Experience::CityAttack {
                reduced_to_zero: !ranged && reduced_to_zero,
                already_zero: ranged && already_zero,
                opponent: game.players.get(owner).unwrap().kind,
            };
            let xp = crate::tactics::experience_gain(rules, game, id, context);
            let shared_gain = shared_attacker.map_or(0, |r| {
                crate::tactics::shared_experience_gain(rules, game, r.unit, context)
            });
            crate::tactics::award_experience(game, id, xp);
            crate::civilization::enkidu::share_xp(game, shared_attacker, shared_gain);
            if reduced_to_zero && !ranged && game.units.get(id).unwrap().hp > 0 {
                if stock && city_defeat.is_some() {
                    crate::fortifications::clear_city_capture_garrisons(rules, game, c, id, events);
                }
                if let AttackTarget::District(district) = target {
                    crate::fortifications::defeat_district(
                        rules,
                        game,
                        district,
                        &attacking_killer,
                        events,
                    );
                    advance = true;
                } else if let Some(CityDefeat::Destroy(plan)) = city_defeat {
                    crate::lifecycle::destroy_city_in_combat(rules, game, plan);
                    advance = attacker_def.domain == Domain::Land
                        && query::can_enter(rules, game, id, plot);
                    events.push(format!("City {} destroyed in combat", c.0));
                } else if let Some(CityDefeat::Capture(transfer)) = city_defeat {
                    let city = game.cities.get(c).unwrap();
                    let old_population = city.population;
                    let before_occupation = if city.occupied {
                        crate::diplomacy::owner_before_occupation(game, c, owner)
                    } else {
                        owner
                    };
                    let automatic_keep =
                        city.founder == attacker.owner && before_occupation == attacker.owner;
                    let capture_conversion = (!stock)
                        .then(|| {
                            crate::civilization::conquest::capture_conversion(rules, game, id, c)
                        })
                        .flatten();
                    let population = crate::civilization::complete::conquest_population(
                        rules,
                        game,
                        attacker.owner,
                        old_population,
                    );
                    let fortification_capture =
                        crate::fortifications::capture_plan(rules, game, c, attacker.owner);
                    // Combat changes HP and outer-defense damage, leaving
                    // ownership, infrastructure and investments intact.
                    transfer.apply_military_capture(rules, game, population, events);
                    crate::fortifications::military_aftermath(rules, game, &fortification_capture);
                    if !stock {
                        crate::fortifications::defeat_city_occupants(
                            rules,
                            game,
                            c,
                            owner,
                            &fortification_capture.old_site_plots,
                            &attacking_killer,
                            events,
                        );
                    }
                    let city = game.cities.get_mut(c).unwrap();
                    city.hp = 100;
                    city.population = population;
                    city.occupied = false;
                    city.owner_before_occupation = Some(before_occupation);
                    if city.founder != attacker.owner {
                        crate::diplomacy::reset_loyalty(rules, game, c, 50);
                    }
                    if !automatic_keep {
                        game.systems.pending_captures.insert(
                            c,
                            crate::systems::PendingCapture {
                                captor: attacker.owner,
                                previous_owner: owner,
                            },
                        );
                    }
                    crate::diplomacy::refresh_stock_grievance_occupation(
                        game,
                        attacker.owner,
                        before_occupation,
                    );
                    assign_citizens(rules, game, c);
                    if !stock {
                        normalize_followers(game, c);
                    }
                    advance = true;
                    crate::civilization::conquest::on_military_city_capture(rules, game, id, c);
                    if let Some(conversion) = capture_conversion {
                        crate::religion::apply_military_capture_conversion(game, conversion);
                    }

                    crate::congress::city_captured(rules, game, c, owner, attacker.owner);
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
            if score_combat {
                defending_district = DefendingDistrict::after_combat(rules, game, &facts);
            }
            CombatResultDamage::inner(inner_max, inner_hp, result.inner_damage)
        }
    };
    let attacker_killed = if !game.units.contains(id) {
        true
    } else if game.units.get(id).unwrap().hp <= 0 {
        super::defeat::resolve(rules, game, id, &defending_killer, events)
    } else {
        if defender_killed && stock_armed_melee {
            if armed_advance_has_room {
                armed_advance::apply(rules, game, id, plot, melee_cost, &advancing_escort, events);
            }
        } else if advance && !ranged && advance_slot_open(rules, game, id, &attacker, plot) {
            let follower_cost = stock.then_some(if unit_target {
                melee_cost
            } else {
                crate::MovementPoints::ZERO
            });
            combat_displace(
                rules,
                game,
                id,
                plot,
                &advancing_escort,
                follower_cost,
                events,
            );
        }
        if stock && let Some(unit) = game.units.get_mut(id) {
            unit.attacks_remaining -= 1;
            if crate::tactics::attack_finishes_movement(game, id) {
                let members: Vec<_> = crate::tactics::movement_participants(game, id).collect();
                for member in members {
                    game.units.get_mut(member).unwrap().movement = crate::MovementPoints::ZERO;
                }
            } else if priority_target {
                game.units.get_mut(id).unwrap().movement = crate::MovementPoints::ZERO;
            }
        }
        false
    };
    if stock_armed_melee
        && attacker_def.knockback
        && damage > retaliation
        && !defender_killed
        && let Some(defender) = opponent
        && forced_retreat::try_relocate(rules, game, &attacking_killer, defender, events).is_err()
    {
        let base = crate::tactics::roll_damage_base(&mut game.rng.gameplay);
        let strength = crate::tactics::CombatStrength::from(attack).with_modifiers(10);
        final_damage =
            CombatDamageRoll::from_fixed_strengths(strength, defense, base).against_unit();
        let unit = game.units.get_mut(defender).unwrap();
        unit.hp -= final_damage - damage;
        if unit.hp <= 0 {
            crate::npc::on_unit_combat(rules, game, id, defender);
            defender_killed =
                super::defeat::resolve(rules, game, defender, &attacking_killer, events);
        }
    }
    if unit_target {
        crate::npc::opening_combat::observe_attacker(rules, game, owner, id);
    }
    // Capturing the final city eliminates the defender and removes its remaining armies.
    if game
        .players
        .get(owner)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major && p.cities.is_empty())
        && matches!(target, AttackTarget::City(_))
    {
        crate::lifecycle::eliminate_player(rules, game, owner);
    }
    if score_combat {
        city_state_assault_war_score::record_combat(
            game,
            attacker.owner,
            owner,
            attacker_value.filter(|_| attacker_killed),
            defender_value.filter(|_| defender_killed),
            defending_district,
        );
    }
    let attacker_damage = if ranged {
        CombatResultDamage::ZERO
    } else {
        CombatResultDamage::unit(attacker.hp, retaliation)
    };
    record_stock_combat(
        game,
        plot,
        [attacker.owner, owner],
        [attacker_damage, defender_damage],
    );
    use crate::diplomacy::BattleParticipant;
    let defender = match target {
        AttackTarget::Unit(_) => BattleParticipant::Unit {
            owner,
            killed: defender_killed,
        },
        AttackTarget::City(_) | AttackTarget::District(_) => BattleParticipant::District(owner),
        AttackTarget::Plot(_) => unreachable!("plot targets are resolved before combat"),
    };
    crate::diplomacy::record_stock_battle(
        rules,
        game,
        plot,
        BattleParticipant::Unit {
            owner: attacker.owner,
            killed: attacker_killed,
        },
        defender,
        false,
    );
    events.push(format!(
        "Attack dealt {final_damage}; retaliation {retaliation}"
    ));
}

fn advance_slot_open(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    attacker: &Unit,
    to: PlotId,
) -> bool {
    let embarked = crate::bridges::embarked_after(rules, game, attacker, to);
    let layer = query::OccupancyLayer::for_unit(rules, &attacker.kind, embarked);
    let deck = crate::bridges::deck(rules, game, to);
    let arriving_on_deck = crate::bridges::deck_unit(rules, &attacker.kind, embarked);
    !game.units.iter().any(|(other, unit)| {
        if other == id
            || unit.plot != to
            || deck
                && arriving_on_deck != crate::bridges::deck_unit(rules, &unit.kind, unit.embarked)
        {
            return false;
        }
        let occupied = query::OccupancyLayer::for_unit(rules, &unit.kind, unit.embarked);
        if unit.owner == attacker.owner {
            occupied == layer
        } else {
            occupied.is_some_and(query::OccupancyLayer::is_surface_combat)
        }
    })
}

/// A retreat detaches the defender. Automatic advance carries its original
/// formation when every member can enter the vacated destination.
fn combat_displace(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    to: PlotId,
    advancing_escort: &[(UnitId, crate::MovementPoints)],
    follower_cost: Option<crate::MovementPoints>,
    events: &mut Vec<String>,
) {
    let from = game.units.get(id).unwrap().plot;
    let actor = game.units.get(id).unwrap().owner;
    let following = (!advancing_escort.is_empty())
        .then(|| combat_followers(rules, game, id, to, advancing_escort, follower_cost))
        .flatten();
    if following.is_none() {
        crate::tactics::detach_unit(rules, game, id);
    }
    let fortified_turns = if rules.id == crate::content::STOCK_RULESET_ID {
        crate::tactics::stock_entry_fortification_turns(rules, game, to)
    } else {
        0
    };
    let movement = game.units.get(id).unwrap().movement;
    let following = following.unwrap_or_default();
    for (member, remaining) in std::iter::once((id, movement)).chain(following.iter().copied()) {
        if member != id {
            crate::tactics::update_recovery_after_action(game, member);
        }
        crate::tactics::move_escort(rules, game, member, to, remaining);
        game.units.get_mut(member).unwrap().fortified_turns = fortified_turns;
    }
    // Commit every position before pending entry effects inspect the group.
    for member in std::iter::once(id).chain(following.into_iter().map(|(peer, _)| peer)) {
        emit_combat_entry(rules, game, actor, member, from, to, true, events);
    }
    crate::religion::on_unit_moved(rules, game);
}

fn emit_combat_entry(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    member: UnitId,
    from: PlotId,
    to: PlotId,
    capture: bool,
    events: &mut Vec<String>,
) {
    events.extend(if capture {
        crate::tactics::on_unit_enter(rules, game, member)
    } else {
        crate::tactics::on_unit_enter_without_capture(rules, game, member)
    });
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

fn combat_followers(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    original: &[(UnitId, crate::MovementPoints)],
    follower_cost: Option<crate::MovementPoints>,
) -> Option<Vec<(UnitId, crate::MovementPoints)>> {
    let group = crate::tactics::active_escort(rules, game, id)?;
    if !group
        .members()
        .filter(|&member| member != id)
        .eq(original.iter().map(|&(peer, _)| peer))
        || original
            .iter()
            .any(|&(peer, _)| !query::can_enter(rules, game, peer, to))
    {
        return None;
    }
    let landing = |member| {
        let unit = game.units.get(member).unwrap();
        (unit, crate::bridges::embarked_after(rules, game, unit, to))
    };
    let (anchor, embarked) = landing(group.anchor);
    if !crate::tactics::compatible_escort_members(
        rules,
        anchor,
        embarked,
        group.companions.iter().copied().map(landing),
    ) {
        return None;
    }
    // Automatic advance can exhaust a companion; it never restores movement.
    let cost = follower_cost.or_else(|| query::movement_cost(rules, game, id, to).ok())?;
    original
        .iter()
        .map(|&(peer, original_budget)| {
            let budget = game.units.get(peer)?.movement.min(original_budget);
            Some((peer, budget.spend(cost)))
        })
        .collect()
}
pub(super) fn assign_citizens(rules: &Ruleset, game: &mut Game, city: CityId) {
    crate::city_economy::assign_citizens(rules, game, city);
}
pub(super) fn complete_production(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    mut item: Production,
    source: ProductionSource,
    placement: CompletionPlacement,
    events: &mut Vec<String>,
) {
    item.bind_wonder_kind(game.systems.wonder_types.as_ref());
    item.bind_project_kind(game.systems.project_names.as_ref());
    let c = game.cities.get(city).unwrap();
    let actor = c.owner;
    let completed_item = item.clone();
    let mut plaza_legacy_resolved = false;
    match item {
        Production::Repair(target) => {
            crate::tactics::complete_repair(rules, game, target);
            crate::environment::refresh_city_free_power(rules, game, city);
            events.push(format!("City {} completed repair", city.0));
        }
        Production::Unit(k) => {
            let CompletionPlacement::Unit {
                deployment,
                defer_citizens,
            } = placement
            else {
                unreachable!("unit completion requires a prepared deployment");
            };
            let (deployment, unplaced_air_base) = match deployment {
                UnitCompletionDeployment::Recruitment(deployment) => (deployment, None),
                UnitCompletionDeployment::StockAircraft(site) => (
                    site.plot.map(|plot| query::construction::UnitDeployment {
                        plot,
                        air_base: Some(site.base),
                    }),
                    site.plot.is_none().then_some(site.base),
                ),
            };
            let definition = &rules.units[k.as_str()];
            let stock_training = rules.id == STOCK_RULESET_ID
                && matches!(
                    source,
                    ProductionSource::Production | ProductionSource::Purchase
                );
            let stock_trained_military =
                stock_training && crate::formation_production::eligible(definition);
            crate::formation_production::pricing::record_city_unit(rules, game, actor, k.as_str());
            if definition.can_found && crate::diplomacy::settler_consumes_population(game, city) {
                let c = game.cities.get_mut(city).unwrap();
                let previous = c.population;
                c.population = previous.saturating_sub(1).max(1);
                if city_economy::uses_stored_workforce(rules) {
                    city_economy::population_changed(rules, game, city, previous);
                } else {
                    if !defer_citizens {
                        assign_citizens(rules, game, city);
                    }
                    normalize_followers(game, city);
                }
            }
            let unit = if let Some(deployment) = deployment {
                let rank = if stock_trained_military {
                    k.formation
                } else {
                    UnitFormation::Single
                };
                let unit = spawn_unit_with_order(
                    rules,
                    game,
                    actor,
                    (k.as_str(), rank),
                    deployment.plot,
                    Some(city),
                    source.into(),
                );
                if let Some(base) = deployment.air_base {
                    game.systems.air.pair_aircraft(
                        rules,
                        unit,
                        crate::air::Aircraft { base, patrol: None },
                    );
                }
                if !stock_trained_military {
                    crate::formation_production::grant(rules, game, unit, &k);
                }
                if source == ProductionSource::Production {
                    crate::npc::opening_combat::observe_trained_unit(rules, game, actor, unit);
                }
                if k.as_str() == "builder"
                    && matches!(
                        source,
                        ProductionSource::Production | ProductionSource::Purchase
                    )
                {
                    crate::npc::city_state_improvements::builder_created(game, city, actor, unit);
                }
                events.push(format!("City {} completed {k}", city.0));
                unit
            } else {
                events.push(format!(
                    "City {} completed {k} without a legal deployment slot",
                    city.0
                ));
                let id = if stock_trained_military || unplaced_air_base.is_some() {
                    crate::lifecycle::create_trained_unplaced_unit(rules, game, actor, &k, city)
                } else {
                    crate::lifecycle::create_unplaced_unit(rules, game, actor, &k)
                };
                if let Some(base) = unplaced_air_base {
                    game.systems.air.pair_aircraft(
                        rules,
                        id,
                        crate::air::Aircraft { base, patrol: None },
                    );
                }
                if stock_training {
                    crate::tactics::award_stock_city_training_experience(rules, game, city, id);
                }
                id
            };
            if matches!(
                source,
                ProductionSource::Production | ProductionSource::Purchase
            ) {
                crate::tactics::on_unit_created(rules, game, unit);
            }
            if rules.id == STOCK_RULESET_ID && source == ProductionSource::Purchase {
                if let Some(unit) = game.units.get_mut(unit) {
                    unit.movement = crate::MovementPoints::ZERO;
                } else {
                    let readiness = game
                        .units
                        .unplaced_mut(unit)
                        .unwrap()
                        .readiness
                        .get_or_insert(crate::model::UnplacedUnitReadiness {
                            movement: crate::MovementPoints::ZERO,
                            attacks_remaining: 1,
                        });
                    readiness.movement = crate::MovementPoints::ZERO;
                }
            }
        }
        Production::Building(k) => {
            let (district, _) = completed_building_site(rules, game, c, &k)
                .expect("building completion requires an eligible district");
            game.districts
                .get_mut(district)
                .unwrap()
                .buildings
                .install_kind(&k);
            plaza_legacy_resolved =
                crate::ordinary_content::plaza_building_installed(rules, game, actor, &k);
            // Capacity derives from inventory; construction preserves absolute injury.
            crate::religion::building_completed(game, city, &k);
            crate::environment::refresh_city_free_power(rules, game, city);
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
                CompletionPlacement::Unit { .. } => unreachable!("district cannot deploy a unit"),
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
                    let id = game.insert_district(District {
                        layout,
                        construction_cost,
                        construction_cost_is_fixed: crate::district_pricing::uses_stock_prices(
                            rules,
                        )
                            || crate::district_pricing::uses_late_start_prices(
                                game.world.start_era,
                            ),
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
                    if !preserve_feature
                        && game.board.get(plot).unwrap().feature != Some(Feature::Floodplains)
                    {
                        crate::vegetation::set_feature(game, plot, None);
                    }
                    game.remove_improvement(plot);
                    let tile = game.board.get_mut(plot).unwrap();
                    tile.district = Some(id);
                    if tile.resource.as_deref().is_some_and(|key| {
                        rules.resources.get(key).is_some_and(|resource| {
                            resource.class == crate::rules::ResourceClass::Bonus
                        })
                    }) {
                        tile.resource = None;
                    }
                    crate::resources::note_luxury_plot_change(game, plot);
                    id
                }
            };
            crate::canals::district_completed(rules, game, id);
            crate::district_pricing::refresh_type(rules, game, actor, &kind);
            if kind == "dam" {
                crate::environment::on_dam_completed(rules, game, city, plot);
            }
            crate::environment::refresh_city_free_power(rules, game, city);
            crate::fortifications::completed_district(rules, game, id);
            let player = game.players.get(actor).unwrap();
            if player.kind == PlayerKind::Major && !game.world.start_era.is_ancient() {
                let buildings = crate::setup::start_era::free_buildings(
                    rules,
                    game.world.start_era,
                    player,
                    &kind,
                );
                for building in buildings {
                    game.districts
                        .get_mut(id)
                        .unwrap()
                        .buildings
                        .install(building);
                }
            }
            events.extend(crate::religion::district_completed_with_reports(
                rules, game, city, id,
            ));
            crate::setup::game_difficulty::district_completed(rules, game, actor, city, events);
            events.push(format!("Completed {kind}"));
        }
        Production::Wonder { kind, plot, layout } => {
            let stock = rules.id == crate::content::STOCK_RULESET_ID;
            let previous_slots = crate::ordinary_content::policy_slots(rules, game, actor).ok();
            if stock {
                crate::ordinary_content::prepare_wonder_policy_slot_grants(
                    rules, game, actor, &kind,
                );
            }
            crate::production::complete_wonder_site(rules, game, city, &kind, plot, &layout);
            if let crate::model::WonderLayout::Canal(plan) = &layout {
                crate::canals::complete_sides(rules, game, city, plan);
            }
            if let crate::model::WonderLayout::Bridge { axis } = &layout {
                crate::bridges::complete(game, plot, *axis, kind.as_str());
            }
            if !stock {
                crate::ordinary_content::register_wonder_policy_slot_grants(
                    rules, game, actor, &kind,
                );
            }
            game.world.wonders.insert(kind.clone(), city);
            if stock {
                if kind == "pyramids" {
                    // The Builder that finished the Wonder can still have a charge to spend.
                    crate::ordinary_content::grant_existing_builder_charges(
                        rules, game, actor, city,
                    );
                }
                events.push(format!("Completed wonder {kind}"));
                crate::production::settle_wonder_race(rules, game, city, &completed_item, events);
                crate::ordinary_content::register_wonder_policy_slot_grants(
                    rules, game, actor, &kind,
                );
            }
            if crate::environment::wonder_changes_free_power(rules, &kind) {
                crate::environment::refresh_owner_free_power(rules, game, actor);
            }
            crate::diplomacy::settle_wonder_loyalty(rules, game, city);
            crate::government::slots_changed(rules, game, actor, previous_slots, false);
            crate::religion::wonder_completed(rules, game, city, &kind);
            let era = rules
                .wonder_unlock_era(&kind)
                .unwrap_or(crate::model::Era::Ancient);
            research_boosts::record(game, actor, BoostEvent::WonderCompleted { era });
            if !stock {
                events.push(format!("Completed wonder {kind}"));
            }
        }
        Production::Project(project) => {
            let k = project.as_str();
            crate::air::apply_project_completion(game, actor, k);
            if crate::congress::decommissioned_plant(k).is_none() {
                crate::congress::on_competition_project(game, actor, k);
            }
            if k == "create_product" {
                crate::culture::product_project_completed(game, city);
            }
            *game
                .cities
                .get_mut(city)
                .unwrap()
                .completed_projects
                .entry(project.clone())
                .or_default() += 1;
            let d = &rules.projects[k];
            let p = game.players.get_mut(actor).unwrap();
            p.add_generated_gold(d.completion_yields.gold);
            p.add_generated_faith(&rules.id, d.completion_yields.faith);
            crate::production::district_projects::award_points(rules, game, actor, d);
            research::credit_yields(
                rules,
                game,
                actor,
                d.completion_yields.science,
                d.completion_yields.culture,
            );
            let c = game.cities.get_mut(city).unwrap();
            c.food.add_reward(d.completion_yields.food);
            if let Some(loyalty) = d.loyalty {
                crate::diplomacy::change_loyalty(rules, game, city, i32::from(loyalty.completion));
            }
            crate::production::add(rules, game, city, d.completion_yields.production)
                .expect("valid production bank");
            if let Some(project) = crate::space_race::SpaceProject::from_key(k) {
                if project == crate::space_race::SpaceProject::TerrestrialLaser {
                    crate::environment::refresh_city_required_power(rules, game, city);
                }
                crate::space_race::complete_project(rules, game, actor, city, project);
            }
            if k == "move_capital" {
                crate::capital::move_capital(game, actor, city);
            }
            events.push(format!("Completed project {k}"));
        }
    }
    if rules.id == crate::content::STOCK_RULESET_ID
        && matches!(completed_item, Production::District { .. })
    {
        crate::production::stock_district_acquisition_completed(game, city, &completed_item);
    } else if rules.id != crate::content::STOCK_RULESET_ID
        || !matches!(completed_item, Production::Wonder { .. })
    {
        crate::production::acquisition_completed(game, city, &completed_item);
    }
    if city_economy::uses_stored_workforce(rules)
        && matches!(
            completed_item,
            Production::Building(_) | Production::District { .. }
        )
    {
        assign_citizens(rules, game, city);
    }
    emit_game_event(
        game,
        GameEvent::ProductionCompleted {
            actor,
            city,
            item: completed_item,
            source,
            plaza_legacy_resolved,
        },
    );
}
fn normalize_followers(game: &mut Game, city: CityId) {
    let old = game
        .systems
        .religion
        .population
        .get(&city)
        .copied()
        .unwrap_or_else(|| game.cities.get(city).unwrap().population);
    crate::religion::on_population_changed(game, city, old);
}

fn founding_territory(
    game: &Game,
    actor: PlayerId,
    center: PlotId,
    bonus: u32,
) -> BTreeSet<PlotId> {
    const CLAIM_RADIUS: i32 = 3;

    let geometry = game.board.geometry();
    let origin = geometry.hex(center).unwrap();
    // Count clipped directions separately from wrapped aliases of real plots.
    let mut replacements = (0..Hex::DIRECTIONS.len())
        .filter(|&direction| geometry.id_at(origin.neighbor(direction)).is_none())
        .count() as u32;
    let mut territory = BTreeSet::from([center]);
    for plot in geometry.neighbors(center) {
        let tile = game.board.get(plot).unwrap();
        match tile.owner {
            Some(owner) if owner != actor => replacements += 1,
            Some(_) if crate::lifecycle::plot_anchors_city(game, plot, tile) => {}
            _ => {
                territory.insert(plot);
            }
        }
    }

    let extra = replacements.saturating_add(bonus);
    if extra == 0 {
        return territory;
    }

    let mut candidates = BTreeSet::new();
    for dr in -CLAIM_RADIUS..=CLAIM_RADIUS {
        let min_dq = (-CLAIM_RADIUS).max(-dr - CLAIM_RADIUS);
        let max_dq = CLAIM_RADIUS.min(-dr + CLAIM_RADIUS);
        for dq in min_dq..=max_dq {
            let Some(plot) = geometry.id_at(Hex {
                q: origin.q + dq,
                r: origin.r + dr,
            }) else {
                continue;
            };
            if !territory.contains(&plot)
                && game
                    .board
                    .get(plot)
                    .is_some_and(|tile| tile.owner.is_none())
            {
                candidates.insert((geometry.distance(center, plot).unwrap(), plot));
            }
        }
    }
    territory.extend(
        candidates
            .into_iter()
            .take(extra as usize)
            .map(|(_, plot)| plot),
    );
    territory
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
    let player = game.players.get(actor).unwrap();
    let first_city = player.capital_identity.is_none();
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let start = if player.kind == PlayerKind::Major {
        game.world.start_era
    } else {
        crate::setup::StartEra::Ancient
    };
    let profile = start.city(if stock {
        player.cities.is_empty()
    } else {
        first_city
    });
    let mut population =
        profile.population + crate::civilization::traits::founding_population(rules, player) - 1;
    let mut founding_religion = None;
    if stock {
        population += crate::founding::hic_sunt_dracones_population_bonus(game, actor, plot);
        founding_religion = crate::religion::founding_religion(game, actor);
    }
    let opening_settler = game.units.get(settler).unwrap().opening_settler_for == Some(actor);
    let extra =
        civilization::founding_extra_tiles(rules, player).saturating_add(profile.extra_tiles);
    let territory = if stock {
        BTreeSet::from([plot])
    } else {
        founding_territory(game, actor, plot, extra)
    };
    let claimed_sites: Vec<_> = territory
        .iter()
        .copied()
        .filter(|&site| {
            game.board.get(site).unwrap().owner.is_none()
                && (crate::environment::has_meteor_site(game, site)
                    || (!stock && game.systems.npc.villages.contains(&site)))
        })
        .collect();
    let founded = City {
        owner: actor,
        founder: actor,
        name: name.clone(),
        plot,
        population,
        hp: 200,
        loyalty: 100,
        territory,
        housing_bonus: profile.housing,
        amenities_bonus: profile.amenities,
        founded_turn: game.turn,
        ..City::default()
    };
    let starting_walls = (player.kind == PlayerKind::CityState
        && crate::setup::city_states_start_with_settler(rules, game.world.start_era)
        && game
            .world
            .difficulty
            .is_some_and(|d| d.level.city_state_walls())
        && rules
            .buildings
            .get("ancient_walls")
            .is_some_and(|walls| walls.district == "city_center"))
    .then(|| "ancient_walls".into());
    let buildings = civilization::founding_buildings(rules, player, first_city)
        .into_iter()
        .chain(crate::setup::start_era::free_buildings(
            rules,
            start,
            player,
            "city_center",
        ))
        .chain(starting_walls)
        .collect();
    if !stock && game.board.get(plot).unwrap().feature != Some(Feature::Floodplains) {
        crate::vegetation::set_feature(game, plot, None);
    }
    let (city, donors) = crate::lifecycle::insert_founded_city(game, founded);
    let mut donors: BTreeSet<_> = donors.into_iter().collect();
    let district = game.insert_district(District {
        city,
        kind: "city_center".into(),
        plot,
        buildings,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    game.remove_improvement(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.district = Some(district);
    if stock {
        if matches!(
            tile.feature,
            Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
        ) {
            crate::vegetation::set_feature(game, plot, None);
        }
        game.systems.npc.villages.remove(&plot);
        crate::npc::remove_camp(game, plot);
    }
    crate::capital::city_founded(game, actor, city);
    if stock {
        crate::religion::initialize_founding_population(game, city);
        crate::founding::claim_stock_territory(rules, game, city, &mut donors, events);
        use crate::diplomacy::border_expulsion::{AccessLoss, relocate};
        relocate(
            rules,
            game,
            AccessLoss::CityFounding { plot, center: true },
            events,
        );
    }
    crate::resources::note_luxury_plot_change(game, plot);
    crate::resources::reconcile_luxury_amenities(rules, game);
    crate::systems::retest_domination_after_city_change(game);
    if stock {
        crate::lifecycle::remove_unit_with_delayed_owner_slot(rules, game, settler);
    } else {
        remove_unit(rules, game, settler);
    }
    if opening_settler {
        crate::setup::start_era::deploy_founding_units(rules, game, actor, city);
    }
    for plot in claimed_sites {
        events.extend(crate::city_economy::collect_claim_reward(
            rules, game, actor, plot,
        ));
    }
    for donor in donors {
        crate::environment::refresh_city_free_power(rules, game, donor);
        assign_citizens(rules, game, donor);
    }
    crate::environment::refresh_city_free_power(rules, game, city);
    assign_citizens(rules, game, city);
    if stock {
        research_boosts::city_population_changed(rules, game, city);
    }
    research_boosts::city_created(rules, game, city);
    if !stock {
        crate::religion::on_city_founded(game, city);
    }
    crate::district_pricing::refresh(rules, game, actor);
    emit_game_event(game, GameEvent::CityFounded { actor, city });
    if let Some(religion) = founding_religion {
        emit_game_event(
            game,
            GameEvent::FoundingReligion {
                actor,
                city,
                religion,
            },
        );
    }
    events.push(format!("Founded {name}"));
}
