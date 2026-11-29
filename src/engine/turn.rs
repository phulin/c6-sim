use super::{
    events::{finish_if_no_surviving_majors, publish_decisions, settle_semantic_effects},
    *,
};
use std::collections::BTreeSet;

use crate::{
    city_economy::BorderCulture,
    model::{Era, GOLD_Q8_SCALE, Victory},
    query,
    research::ResearchKind,
    systems::StockActivationResult,
    yields::Yields,
};

#[cfg(test)]
mod luxury_tests;
pub(super) fn end_turn(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
    compiled: Option<ActivationRules<'_, '_>>,
) {
    {
        crate::npc::opening_combat::end_activation(rules, game, actor);
        crate::npc::city_state_assault_knowledge::sweep_deactivation(rules, game, actor);
        crate::npc::city_state_assault_strategics::finish_activation(game, actor);
        crate::npc::free_cities::remember_at_deactivation(rules, game, actor);
        crate::unit_orders::deactivate(rules, game, actor);
    }
    let _player = game.players.get_mut(actor).unwrap();
    settle_semantic_effects(rules, game, events);
    settle_captive_safety(rules, game, actor, events);
    crate::environment::settle_end_turn(rules, game, actor);
    events.extend(crate::systems::settle_end_turn(rules, game, actor));
    settle_semantic_effects(rules, game, events);
    crate::unit_economy::trim_stockpile(rules, game, actor);
    crate::npc::city_state_improvements::finish_opening_activation(rules, game, actor);
    advance_after_activation(rules, game, actor, events, compiled);
}

fn settle_captive_safety(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    use crate::npc::captive_safety;

    if game.systems.npc.captive_influence.is_empty() {
        return;
    }
    let influence = std::mem::take(&mut game.systems.npc.captive_influence);
    let mut reserved = std::collections::BTreeSet::new();
    let sight_owners = std::collections::BTreeSet::from([actor]);
    for unit in captive_safety::candidates(rules, game, actor) {
        let Some(path) = captive_safety::choose(rules, game, unit, &influence, &reserved) else {
            continue;
        };
        reserved.insert(path.last().expect("safety destination has a route").plot);
        let mut segment = Vec::new();
        for waypoint in path {
            segment.push(waypoint.plot);
            if !waypoint.can_stop {
                continue;
            }
            let Some(from) = game
                .units
                .get(unit)
                .filter(|state| state.owner == actor && state.hp > 0)
                .map(|state| state.plot)
            else {
                break;
            };
            let to = waypoint.plot;
            let attempt = actions::MovementAttempt::new(unit, from, to);
            let passage = if segment.len() == 1 {
                let Ok(plan) = query::movement::prepare_step(rules, game, unit, to) else {
                    break;
                };
                actions::apply_move(rules, game, actor, &attempt, plan, events);
                None
            } else {
                match query::movement::prepare_transit(rules, game, unit, &segment, to) {
                    Ok(plan) => Some(actions::apply_transit(
                        rules, game, actor, &attempt, plan, events,
                    )),
                    Err(blocker) => {
                        let attempt = actions::MovementAttempt::new(unit, from, blocker);
                        let plan = query::movement::stopped_step(game, unit);
                        actions::apply_move(rules, game, actor, &attempt, plan, events);
                        None
                    }
                }
            };
            settle_semantic_effects(rules, game, events);
            let moved = game.units.get(unit).is_some_and(|state| state.plot == to);
            crate::visibility::refresh_visibility_for_owners(
                rules,
                game,
                passage.as_ref(),
                &sight_owners,
                if moved {
                    std::slice::from_ref(&unit)
                } else {
                    &[]
                },
            );
            if !moved {
                break;
            }
            query::movement::settle_zone_of_control_after_move(rules, game, unit);
            if query::movement::ordinary_move_stopped(rules, game, unit) {
                break;
            }
            segment.clear();
        }
    }
    settle_semantic_effects(rules, game, events);
}

/// Sequence the next activation after upkeep or voluntary removal of the actor.
pub(super) fn advance_after_activation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
    compiled: Option<ActivationRules<'_, '_>>,
) {
    advance_sequence(rules, game, actor, false, events, compiled);
}

pub(super) fn advance_after_ballot(
    rules: &Ruleset,
    game: &mut Game,
    events: &mut Vec<String>,
    compiled: Option<ActivationRules<'_, '_>>,
) {
    let Phase::WorldCongress(_) = game.phase else {
        return;
    };
    crate::congress::advance_voting(rules, game, events);
    if game.phase == Phase::Decisions {
        crate::resources::note_city_state_luxury_access(game);
        settle_semantic_effects(rules, game, events);
        advance_sequence(rules, game, game.active_player, true, events, compiled);
    }
}

fn advance_sequence(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    voting_finished: bool,
    events: &mut Vec<String>,
    compiled: Option<ActivationRules<'_, '_>>,
) {
    let mut previous = actor;
    let mut voting_finished = voting_finished;
    while !finish_if_no_surviving_majors(game, events) && !finish_after_pending_stock_victory(game)
    {
        let (next, round) =
            next_activation(game, previous).expect("a surviving major has an activation");
        let round = round || voting_finished;
        let next = if round {
            if !voting_finished {
                {
                    for (_, player) in game.players.iter_mut().filter(|(_, player)| player.alive) {
                        crate::government::clear_configuration_access(player);
                    }
                }
                if crate::congress::open_voting(rules, game, events) {
                    if matches!(game.phase, Phase::WorldCongress(_)) {
                        return;
                    }
                    crate::resources::note_city_state_luxury_access(game);
                    settle_semantic_effects(rules, game, events);
                    if finish_after_pending_stock_victory(game) {
                        return;
                    }
                }
            }
            voting_finished = false;
            advance_round(rules, game, events);
            if finish_if_no_surviving_majors(game, events)
                || finish_after_pending_stock_victory(game)
            {
                return;
            }
            living_players(game)
                .next()
                .expect("a surviving major has an activation")
        } else {
            next
        };
        if begin_activation(rules, game, next, round, events, compiled) {
            if game.phase != Phase::Finished {
                events.push(format!("Turn {} player {}", game.turn, next.0));
            }
            return;
        }
        previous = next;
    }
}

fn finish_after_pending_stock_victory(game: &mut Game) -> bool {
    let Some(victory) = crate::systems::take_pending_stock_victory(game) else {
        return false;
    };
    if !game
        .players
        .get(game.active_player)
        .is_some_and(|player| player.alive)
    {
        game.active_player = victory.player;
    }
    game.world.winner = Some(victory);
    game.phase = Phase::Finished;
    true
}

fn finish_at_activation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    check_turn_limit: bool,
    events: &mut Vec<String>,
) -> bool {
    let victory = crate::systems::victories_at_activation(rules, game, actor, check_turn_limit)
        .into_iter()
        .next();
    let time_defeat = check_turn_limit && game.world.turn_limit_reached_without_score(game.turn);
    if victory.is_none() && !time_defeat {
        return false;
    }
    finish_activation_result(game, actor, victory, events);
    true
}

fn finish_activation_result(
    game: &mut Game,
    actor: PlayerId,
    victory: Option<Victory>,
    events: &mut Vec<String>,
) {
    game.active_player = actor;
    game.world.winner = victory;
    game.phase = Phase::Finished;
    if game.world.winner.is_none() {
        events.push("Turn limit reached without a winner".into());
    }
}

fn finish_stock_time_defeat(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    // Stop victory listeners before marking any major defeated.
    finish_activation_result(game, actor, None, events);
    let majors: Vec<_> = game
        .players
        .iter()
        .filter_map(|(id, player)| (player.alive && player.kind == PlayerKind::Major).then_some(id))
        .collect();
    for major in majors {
        crate::lifecycle::defeat_major_at_turn_limit(rules, game, major);
    }
}

fn living_players(game: &Game) -> impl Iterator<Item = PlayerId> + '_ {
    game.players
        .iter()
        .filter(|(_, p)| p.alive)
        .map(|(id, _)| id)
}

fn next_activation(game: &Game, actor: PlayerId) -> Option<(PlayerId, bool)> {
    let mut alive = living_players(game);
    let first = alive.next()?;
    let next = std::iter::once(first)
        .chain(alive)
        .find(|id| *id > actor && !game.flow.revived_players.contains(id));
    Some(next.map_or((first, true), |id| (id, false)))
}

pub(crate) fn preflight_end_turn(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> Result<(), String> {
    if let Some((next, round)) = next_activation(game, actor) {
        crate::captured_infrastructure::preflight_end_turn(rules, game, (!round).then_some(next))?;
    }
    Ok(())
}

fn advance_round(rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) {
    settle_round_end(rules, game);
    game.turn += 1;
    crate::visibility::advance_relationship_sight_clock(game);
    crate::diplomacy::note_legacy_amani_establishment(game);
    game.flow.revived_players.clear();
    {
        events.extend(crate::systems::settle_round_start(rules, game, false));
    }
    settle_semantic_effects(rules, game, events);
}

/// Start a fresh game's first activation and publish its settled decision.
pub(crate) fn initialize_first_activation(rules: &Ruleset, game: &mut Game) {
    crate::resources::initialize_luxury_amenities(rules, game);
    crate::npc::opening_combat::initialize(rules, game);
    let mut trace = Vec::new();
    let actor = game.active_player;
    if !finish_if_no_surviving_majors(game, &mut trace) {
        crate::systems::initialize_stock_activation_victory(game);
        trace.extend(crate::systems::settle_round_start(rules, game, true));
        settle_semantic_effects(rules, game, &mut trace);
        if !begin_activation(rules, game, actor, true, &mut trace, None) {
            advance_after_activation(rules, game, actor, &mut trace, None);
        }
    }
    publish_decisions(rules, game, &mut trace);
}

/// Returns false when settlement eliminated this actor and the roster must advance.
fn begin_activation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    _starts_round: bool,
    events: &mut Vec<String>,
    compiled: Option<ActivationRules<'_, '_>>,
) -> bool {
    use crate::npc::{
        city_state_assault_activation as assault, city_state_assault_behavior as assault_behavior,
        city_state_assault_knowledge as knowledge, city_state_assault_trade as trade,
        city_state_assault_war_score as war_score, city_state_defense as defense,
    };

    if finish_after_pending_stock_victory(game) {
        return true;
    }

    match crate::systems::stock_victory_at_activation(rules, game, actor) {
        Some(StockActivationResult::Victory(victory)) => {
            // Latch the first notification and finish the activation already underway.
            game.world.winner = Some(victory);
        }
        Some(StockActivationResult::TimeDefeat) => {
            finish_stock_time_defeat(rules, game, actor, events);
            return true;
        }
        None if finish_at_activation(rules, game, actor, false, events) => {
            return true;
        }
        None => {}
    }
    game.active_player = actor;
    crate::npc::opening_combat::begin_activation(rules, game, actor);
    events.extend(crate::diplomacy::on_player_turn(rules, game, actor));
    crate::diplomacy::first_impressions::on_activation(game, actor);
    crate::diplomacy::opinion::on_activation(game, actor);
    emit_game_event(game, GameEvent::TurnStarted { actor });
    // Deferred grants that can deploy now join the same readiness reset.
    settle_semantic_effects(rules, game, events);
    crate::setup::game_difficulty::deploy_pending_builder(rules, game, actor, events);
    let early_aircraft = {
        let can_recover = game.players.get(actor).unwrap().kind != PlayerKind::Barbarian;
        crate::air::settle_stock_airfields(rules, game, actor, |game, id| {
            if game.units.contains(id) {
                let readiness = UnitReadiness::read(rules, game, id, 0, can_recover);
                readiness.apply(game.units.get_mut(id).unwrap());
            } else {
                ready_unplaced_unit(rules, game, id);
            }
        })
    };
    let stock_treasury_income = settle_owner_economy(rules, game, actor, events, compiled);
    crate::npc::city_state_assault_strategics::sample_research(
        rules,
        game,
        actor,
        compiled.map(|(research, rules)| (research, &rules.units)),
    );
    // Military and CityBuild read the earlier Targets knowledge after owner
    // Production has delivered its completion notifications.
    let assault_candidate = assault::freeze_candidate(rules, game, actor);
    let possible_assault_backup = assault_behavior::possible_backup(game, actor, assault_candidate);
    crate::npc::opening_combat::freeze_city_build(rules, game, actor);
    // Economic publishes its Gold bonus after Military has read the previous one.
    if let Some(StockTreasuryIncomeQ8(income_q8)) = stock_treasury_income {
        game.systems
            .npc
            .city_state_assault_economic
            .publish_gold_income_q8(actor, income_q8);
    }
    let actor_alive = game.players.get(actor).is_some_and(|player| player.alive);
    {
        latch_pending_stock_victory(game);
    }
    if game.world.winner.is_none()
        && (finish_if_no_surviving_majors(game, events)
            || finish_at_activation(rules, game, actor, false, events))
    {
        return true;
    }
    if actor_alive {
        settle_opening_readiness(rules, game, actor, &early_aircraft, events);
        if game.world.winner.is_none() {
            war_score::decay_at_targets_activation(rules, game, actor);
            if game.players.get(actor).unwrap().kind == PlayerKind::CityState {
                crate::visibility::refresh_visibility_for_owners(
                    rules,
                    game,
                    None,
                    &BTreeSet::from([actor]),
                    &[],
                );
                knowledge::sweep_activation(rules, game, actor);
                crate::npc::opening_combat::scan_for_city_build(rules, game);

                let known_cities: Vec<_> = game
                    .systems
                    .npc
                    .city_state_assault_knowledge
                    .known_city_ids(actor)
                    .collect();
                trade::refresh(rules, game, actor, &known_cities);
            }

            settle_city_state_improvements(rules, game, actor, events, compiled);
            defense::start_from_city_build(rules, game, actor);
            assault::start_from_candidate(game, actor, assault_candidate);
            let assault_activation =
                assault_behavior::read_activation(rules, game, actor, possible_assault_backup);
            if defense::has_active_operation(game, actor) {
                let mut publication = super::events::PublicationState::default();
                defense::run_behavior(rules, game, actor, |game, command| {
                    super::routes::execute_city_defense_order(
                        rules,
                        game,
                        actor,
                        command,
                        events,
                        &mut publication,
                    )
                });
            }
            let mut publication = super::events::PublicationState::default();
            if let Err(reason) = assault_behavior::run_behavior(
                rules,
                game,
                actor,
                assault_activation,
                |game, command, allow_route_attack| {
                    super::routes::execute_operation_order(
                        rules,
                        game,
                        actor,
                        command,
                        allow_route_attack,
                        events,
                        &mut publication,
                    )
                },
            ) {
                events.push(format!("City-State City Assault: {reason}"));
            }
        }
    }
    {
        latch_pending_stock_victory(game);
    }
    if game.world.winner.is_some() {
        game.phase = Phase::Finished;
        return true;
    }
    actor_alive
}

fn settle_city_state_improvements(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
    compiled: Option<ActivationRules<'_, '_>>,
) {
    use crate::npc::city_state_improvements as improvements;

    let activation = improvements::begin_activation(rules, game, actor);
    let mut build_requests = Vec::new();
    for &city in &activation.pending_requests {
        let Some(purchase) = improvements::purchase_order(game, city) else {
            continue;
        };
        let Ok(action @ actions::PreparedAction::Purchase { currency_cost, .. }) =
            actions::prepare(rules, game, actor, purchase, None)
        else {
            build_requests.push(city);
            continue;
        };
        match improvements::builder_funding(game, actor, city, currency_cost) {
            improvements::BuilderFunding::Purchase { threatened } => {
                events.extend(actions::apply(rules, game, actor, action, compiled).events);
                improvements::debit_unit_savings(game, actor, currency_cost, threatened);
            }
            improvements::BuilderFunding::Insufficient => build_requests.push(city),
            improvements::BuilderFunding::Unsupported => {}
        }
    }
    if !game.flow.pending_events.is_empty() {
        settle_semantic_effects(rules, game, events);
    }
    // Economic reads the previous CityBuild result. Publish this activation before training.
    improvements::publish_city_build_threats(rules, game, actor);
    for city in build_requests {
        let Some((command, value_q8)) = improvements::training_order(rules, game, city) else {
            continue;
        };
        let Ok(action) = actions::prepare(rules, game, actor, command, None) else {
            continue;
        };
        events.extend(actions::apply(rules, game, actor, action, compiled).events);
        improvements::training_started(game, city, value_q8);
    }
    activation.check_for_improvements(rules, game, actor);
}

fn latch_pending_stock_victory(game: &mut Game) {
    if game.world.winner.is_none() {
        game.world.winner = crate::systems::take_pending_stock_victory(game);
    }
}

fn settle_opening_readiness(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    early_aircraft: &BTreeSet<UnitId>,
    events: &mut Vec<String>,
) {
    events.extend(crate::espionage::settle_opening_operations(
        rules, game, actor,
    ));
    settle_semantic_effects(rules, game, events);
    crate::congress::refresh_stock_emergency_proposals(game, actor);
    ready_player(rules, game, actor, early_aircraft);
    crate::npc::free_cities::activate(rules, game, actor);
    if crate::npc::barbarian(game) == Some(actor) {
        events.extend(crate::npc::begin_scout_activation(rules, game));
        settle_semantic_effects(rules, game, events);
        if crate::npc::scout_birth_sight_pending(game) {
            crate::visibility::refresh_visibility_for_owners(
                rules,
                game,
                None,
                &std::collections::BTreeSet::from([actor]),
                &[],
            );
        }
        crate::npc::finish_scout_activation(rules, game);
        settle_semantic_effects(rules, game, events);
    }
}

fn settle_personal_era(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let player = game.players.get_mut(actor).unwrap();
    let previous = player.era;
    let minimum = { Era::Ancient };
    player.era = player
        .technologies
        .iter()
        .filter_map(|key| rules.technologies.get(&(*key).into()))
        .chain(
            player
                .civics
                .iter()
                .filter_map(|key| rules.civics.get(&(*key).into())),
        )
        .map(|definition| definition.era)
        .fold(minimum, Era::max);
    if player.era != previous
        && matches!(player.era, Era::Classical | Era::Industrial | Era::Modern)
    {
        let road =
            { crate::RouteTier::for_stock_placement(rules, player.era, Some(player), false) };
        for index in 0..game.board.plots.len() {
            let tile = &game.board.plots[index];
            if tile.owner == Some(actor) && tile.road.exists() && !query::is_water(tile) {
                game.board
                    .get_mut(PlotId::from_index(index))
                    .unwrap()
                    .upgrade_route(road);
            }
        }
    }
}

fn ready_player(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    early_aircraft: &BTreeSet<UnitId>,
) {
    crate::culture::refresh_people_movement(rules, game, actor);
    let player = game.players.get(actor).unwrap();
    let player_can_recover = player.kind != PlayerKind::Barbarian;
    let units = player.units.clone();
    let movement_bonuses = crate::unit_auras::start_movement_bonuses(rules, game, actor, &units);
    for id in units {
        let unit = game.units.get(id).unwrap();
        if early_aircraft.contains(&id)
            || unit.kind == UnitKind::Trader && crate::trade::is_active_trader(game, id)
        {
            continue;
        }
        // Reciprocal escorts share a hex and both qualify for the same bonus.
        let support = movement_bonuses
            .get(&unit.plot)
            .filter(|_| {
                rules
                    .units
                    .get(unit.kind)
                    .is_some_and(|definition| definition.domain != crate::rules::Domain::Air)
            })
            .copied()
            .unwrap_or(0);
        let readiness =
            UnitReadiness::read(rules, game, id, i32::from(support), player_can_recover);
        readiness.apply(game.units.get_mut(id).unwrap());
        if let Some(state) = game.systems.tactics.units.get_mut(&id) {
            state.escort_has_moved = false;
            state.moved_into_zone_of_control = false;
        }
    }
    {
        let unplaced: Vec<_> = game
            .units
            .unplaced_units_in_slot_order(actor)
            .filter(|(id, _)| !early_aircraft.contains(id))
            .map(|(id, _)| id)
            .collect();
        for id in unplaced {
            ready_unplaced_unit(rules, game, id);
        }
        crate::unit_orders::check_starting_orders(rules, game, actor);
        crate::tactics::on_player_turn(rules, game, actor);
    }
    if !crate::npc::captive_safety::candidates(rules, game, actor).is_empty() {
        crate::visibility::refresh_visibility_for_owners(
            rules,
            game,
            None,
            &std::collections::BTreeSet::from([actor]),
            &[],
        );
        game.systems.npc.captive_influence =
            crate::npc::captive_safety::influence(rules, game, actor);
    }
}

fn ready_unplaced_unit(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let unit = game.units.unplaced(id).unwrap();
    let readiness = crate::model::UnplacedUnitReadiness {
        movement: query::unplaced_movement_allowance(rules, game, id, unit),
        attacks_remaining: crate::tactics::attacks_per_turn_with_promotions(
            game,
            unit.promotion_progress()
                .map(|progress| &progress.promotions),
        ),
    };
    game.units
        .unplaced_mut(id)
        .unwrap()
        .reset_readiness(readiness);
}

struct UnitReadiness {
    movement: crate::MovementPoints,
    attacks: u32,
    recovery_eligible: bool,
}

impl UnitReadiness {
    fn read(
        rules: &Ruleset,
        game: &Game,
        id: UnitId,
        movement_bonus: i32,
        can_recover: bool,
    ) -> Self {
        Self {
            movement: crate::readiness::stored_allowance(rules, game, id)
                .with_whole_bonus(movement_bonus),
            attacks: crate::tactics::attacks_per_turn(game, id),
            recovery_eligible: can_recover
                && (!crate::air::deployed(game, id)
                    || crate::tactics::heals_after_attack(game, id)),
        }
    }

    fn apply(self, unit: &mut Unit) {
        unit.activity = crate::model::UnitActivity::Idle;
        unit.upgrade_finished_moves = false;
        unit.recovery_eligible = Some(self.recovery_eligible);
        unit.reset_movement(self.movement);
        unit.attacks_remaining = self.attacks;
    }
}

fn settle_owner_economy(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
    compiled: Option<ActivationRules<'_, '_>>,
) -> Option<StockTreasuryIncomeQ8> {
    let speed = crate::space_race::expedition_speed(rules, game, actor);
    let (mut opening_cities, stock_treasury_income) =
        settle_owner_income(rules, game, actor, events, compiled);
    let owner = game.players.get(actor).unwrap();
    // The military snapshot uses embarkation strength from before this era check.
    let pre_check_era = owner.era;
    if owner.alive {
        // Spies still in transit were absent from this activation's Treasury budget.
        events.extend(crate::espionage::settle_opening_deployments(
            rules, game, actor,
        ));
        // City production and Barbarian research catch-up follow the stock era check.
        settle_personal_era(rules, game, actor);
    }
    if crate::religion::settle_passive_spread(rules, game, actor) {
        settle_semantic_effects(rules, game, events);
        opening_cities = OwnerIncome::read(
            rules,
            game,
            actor,
            compiled.map(|(_, rules)| rules.improvements),
        )
        .cities;
    }
    {
        // Passive religious spread can have already triggered a victory.
        latch_pending_stock_victory(game);
        crate::space_race::settle_expedition(rules, game, actor, speed);
        latch_pending_stock_victory(game);
    }
    crate::culture::settle_great_people_points(rules, game, actor);
    let weariness_changed = crate::diplomacy::settle_war_weariness(game, actor);
    let amenities_changed = {
        crate::unit_economy::collect_resources(rules, game, actor);
        crate::unit_economy::pay_upkeep(rules, game, actor);
        let allocated = crate::resources::settle_luxury_amenities(rules, game, actor);
        let parks = crate::culture::settle_park_amenities(game, actor);
        allocated || parks
    };
    if weariness_changed || amenities_changed || city_yields_depend_on_stock(rules, game, actor) {
        opening_cities.invalidate_owner();
    }
    // Auckland reads the personal Era, while Trade Route yields can read
    // Cultural Dominance updated after the opening income sample.
    opening_cities.keep_other_cities &=
        pre_check_era == game.players.get(actor).unwrap().era && game.trade_routes.is_empty();
    crate::congress::sample_owner_favor(game, actor);
    if crate::diplomacy::advance_stock_governor_activation(rules, game, actor, events) {
        opening_cities.opening.clear();
        opening_cities.queries =
            query::CitySettlementQueries::new(actor, compiled.map(|(_, rules)| rules.improvements));
    }
    {
        crate::tactics::sample_stock_land_military_strength(rules, game, actor, pre_check_era);
    }
    settle_cities(rules, game, actor, events, &mut opening_cities);

    settle_semantic_effects(rules, game, events);
    // Income and city settlement use the preceding paid Power. Settle new
    // fuel deliveries with the operating plants and owners after the city pass.
    if !game.players.get(actor).unwrap().cities.is_empty() {
        crate::environment::settle_activation_power(rules, game, actor);
    }
    events.extend(crate::systems::settle_post_city_economy(rules, game, actor));
    settle_semantic_effects(rules, game, events);
    crate::government::finish_settlement(game, actor);
    stock_treasury_income
}

fn city_yields_depend_on_stock(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    let player = game.players.get(actor).unwrap();
    player.policies.iter().any(|key| {
        rules
            .policies
            .get(key)
            .is_some_and(|policy| policy.requirements.resource.is_some())
    }) || player.cities.iter().any(|&id| {
        let Some(Production::Project(key)) = &game.cities.get(id).unwrap().production else {
            return false;
        };
        rules.projects.get(*key).is_some_and(|project| {
            project.requirements.resource.is_some()
                && project
                    .district_economy
                    .as_ref()
                    .is_some_and(|economy| economy.conversion.is_some())
        })
    })
}

struct CitySettlement {
    id: CityId,
    dirty: bool,
    yields: Yields,
    stock_gold_q8: i32,
    border_culture: BorderCulture,
    build_production: crate::production::BuildProduction,
}

struct CitySettlements<'r> {
    opening: Vec<CitySettlement>,
    keep_other_cities: bool,
    queries: query::CitySettlementQueries<'r>,
}

impl CitySettlements<'_> {
    fn invalidate_owner(&mut self) {
        self.opening.clear();
        self.queries.invalidate_amenities();
    }

    fn invalidate_city(&mut self, index: usize) {
        if !self.keep_other_cities {
            self.invalidate_owner();
            return;
        }
        if let Some(row) = self.opening.get_mut(index) {
            row.dirty = true;
        }
        self.queries.invalidate_amenities();
    }

    fn opening_city(&self, index: usize, id: CityId) -> Option<&CitySettlement> {
        self.opening
            .get(index)
            .filter(|row| !row.dirty && row.id == id)
    }
}

struct StockTreasuryIncomeQ8(i32);

struct OwnerIncome<'r> {
    city_gold: i32,
    stock_city_gold_q8: i32,
    city_faith: i32,
    stock_city_faith_q8: i64,
    // Research sums in Q8 for stock games and in hundredths for authored games.
    city_science: i64,
    city_culture: i64,
    policy: Yields,
    founder: crate::modifier::FounderIncome,
    cities: CitySettlements<'r>,
}

impl<'r> OwnerIncome<'r> {
    fn read(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        improvements: Option<&'r crate::rules::compiled_improvements::CompiledImprovements>,
    ) -> Self {
        let player = game.players.get(actor).unwrap();
        let policies = crate::ordinary_content::ActivePolicySources::new(rules, game, actor);

        let mut income = Self {
            city_gold: 0,
            stock_city_gold_q8: 0,
            city_faith: 0,
            stock_city_faith_q8: 0,
            city_science: 0,
            city_culture: 0,
            policy: crate::modifier::national_policy_yields(rules, game, actor, Some(&policies)),
            founder: crate::modifier::founder_recurring_income(rules, game, actor),
            cities: CitySettlements {
                opening: Vec::with_capacity(player.cities.len()),
                keep_other_cities: true,
                queries: query::CitySettlementQueries::new(actor, improvements),
            },
        };
        for (id, facts) in
            income
                .cities
                .queries
                .opening_yields(rules, game, &player.cities, &policies)
        {
            let yields = facts.yields;
            income.city_gold = income.city_gold.saturating_add(yields.gold);
            income.stock_city_gold_q8 = income
                .stock_city_gold_q8
                .saturating_add(facts.stock_gold_q8);
            income.city_faith = income.city_faith.saturating_add(yields.faith);
            income.stock_city_faith_q8 += i64::from(facts.stock_faith_q8);
            income.city_science += i64::from(facts.stock_science_q8);
            income.city_culture += i64::from(facts.stock_culture_q8);
            income.cities.opening.push(CitySettlement {
                id,
                dirty: false,
                yields,
                stock_gold_q8: facts.stock_gold_q8,
                border_culture: facts.border_culture(rules),
                build_production: facts.build_production,
            });
        }
        income
    }

    fn settle_research(
        &self,
        rules: &Ruleset,
        game: &mut Game,
        actor: PlayerId,
        kind: ResearchKind,
        events: &mut Vec<String>,
        compiled: Option<&Compiled>,
    ) -> bool {
        let city_total = match kind {
            ResearchKind::Technology => self.city_science,
            ResearchKind::Civic => self.city_culture,
        };
        let amount =
            query::RecurringResearchIncome::new(rules, game, actor, self.policy, self.founder)
                .with_city_total(kind, city_total);
        crate::research::credit_work_with_planning(rules, game, actor, kind, amount, compiled)
            .expect("valid research track");
        if game.flow.pending_events.is_empty() {
            return false;
        }
        settle_semantic_effects(rules, game, events);
        true
    }

    fn settle_treasury(
        &self,
        rules: &Ruleset,
        game: &mut Game,
        actor: PlayerId,
    ) -> Option<StockTreasuryIncomeQ8> {
        let kind = game.players.get(actor).unwrap().kind;
        let uses_budget = kind.uses_gold_budget();
        if !uses_budget {
            return None;
        }
        let siphon_losses = self.cities.opening.iter().fold(0i64, |losses, city| {
            let whole_gold = { city.stock_gold_q8.div_euclid(GOLD_Q8_SCALE) };
            losses.saturating_add(crate::espionage::settle_siphoned_city_gold(
                game, actor, city.id, whole_gold,
            ))
        });
        let installments = crate::diplomacy::installment_gold(game, actor);
        {
            let rate = crate::diplomacy::StockTreasuryRate::new(
                rules,
                game,
                actor,
                self.stock_city_gold_q8,
                self.policy.gold,
                self.founder.yields.gold,
            );
            let delta = rate.net_q8(installments, siphon_losses);
            game.players
                .get_mut(actor)
                .unwrap()
                .gold
                .add_stock_q8(i64::from(delta));
            return (kind == PlayerKind::CityState).then_some(StockTreasuryIncomeQ8(delta));
        }
    }

    fn settle_faith(&self, rules: &Ruleset, game: &mut Game, actor: PlayerId) {
        let alliance_faith = crate::diplomacy::alliance_religious_faith(game, actor);
        {
            let satyagraha =
                crate::civilization::complete::stock_satyagraha_faith(rules, game, actor);
            let converted = crate::culture::unused_great_people_faith(rules, game, actor);
            let p = game.players.get_mut(actor).unwrap();
            let religious = if p.kind == PlayerKind::Major {
                i64::from(alliance_faith) + i64::from(self.founder.yields.faith) + satyagraha
            } else {
                0
            };
            let national = i64::from(self.policy.faith) + i64::from(converted) + religious;
            crate::religion::credit_stock_recurring_faith(p, self.stock_city_faith_q8, national);
            return;
        }
    }
}

fn settle_owner_income<'r>(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
    compiled: Option<ActivationRules<'r, 'r>>,
) -> (CitySettlements<'r>, Option<StockTreasuryIncomeQ8>) {
    // Credits and payments alone leave the income sources intact. A completed
    // Technology or Civic can change those sources before the next stage.
    let (research, improvements) = compiled
        .map(|(research, rules)| (research, rules.improvements))
        .unzip();
    let mut income = OwnerIncome::read(rules, game, actor, improvements);
    let settles_research = game.players.get(actor).unwrap().kind != PlayerKind::Barbarian;
    if settles_research
        && income.settle_research(
            rules,
            game,
            actor,
            ResearchKind::Technology,
            events,
            research,
        )
    {
        income = OwnerIncome::read(rules, game, actor, improvements);
    }
    let old_penalty = crate::bankruptcy::amenity_penalty(game, actor);
    let stock_treasury_income = income.settle_treasury(rules, game, actor);
    let bankruptcy = crate::bankruptcy::settle(rules, game, actor);
    let mut refresh =
        !bankruptcy.is_empty() || old_penalty != crate::bankruptcy::amenity_penalty(game, actor);
    events.extend(bankruptcy);
    if game.players.get(actor).unwrap().kind != PlayerKind::Barbarian {
        let events_before = events.len();
        events.extend(crate::diplomacy::expire_agreements(rules, game));
        crate::diplomacy::finish_installments(rules, game, actor, events);
        income.cities.keep_other_cities &= events.len() == events_before;
        refresh |= crate::resources::reconcile_luxury_amenities(rules, game);
    }
    if !game.players.get(actor).unwrap().alive {
        return (
            CitySettlements {
                opening: Vec::new(),
                keep_other_cities: true,
                queries: query::CitySettlementQueries::new(actor, improvements),
            },
            None,
        );
    }
    refresh |= crate::government::expire_stock_anarchy(rules, game, actor);
    if refresh {
        income = OwnerIncome::read(rules, game, actor, improvements);
    }
    crate::government::settle_civic_access(rules, game, actor);
    if settles_research
        && income.settle_research(rules, game, actor, ResearchKind::Civic, events, research)
    {
        income = OwnerIncome::read(rules, game, actor, improvements);
    }
    crate::culture::settle_stock_tourism(rules, game, actor);
    income.settle_faith(rules, game, actor);
    (income.cities, stock_treasury_income)
}

fn settle_cities(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
    settlement: &mut CitySettlements<'_>,
) {
    let player = game.players.get(actor).unwrap();
    let cities = player.cities.clone();
    let single_city_state = player.kind == PlayerKind::CityState && cities.len() == 1;
    let mut assigned_food = None;

    // Trade Routes start and advance outside this loop. Removed routes are
    // skipped by ID, and Loyalty transfers follow settlement of every city.
    let mut loyalty_transfers = Vec::new();
    let mut plot_yields = query::WorkedPlotYieldSnapshot::default();
    for (index, &id) in cities.iter().enumerate() {
        let Some(c) = game.cities.get(id).filter(|city| city.owner == actor) else {
            settlement.invalidate_owner();
            continue;
        };
        plot_yields.clear();
        let previous_order = c.production.clone();
        crate::fortifications::reconcile_recovery(rules, game, id);
        let eligibility = crate::production::RecurringEligibility::check(rules, game, id);
        if eligibility.is_none() {
            crate::production::retire_active(rules, game, id);
            events.push(format!("City {} production became unavailable", id.0));
        }
        crate::production::advance_queue(rules, game, id);

        let opening_order = game.cities.get(id).unwrap().production.clone();
        if opening_order != previous_order {
            if matches!(
                opening_order,
                Some(Production::District { .. } | Production::Wonder { .. })
            ) {
                // Placing a site can change other cities' Adjacencies, work or Amenities.
                settlement.invalidate_owner();
            } else {
                settlement.invalidate_city(index);
            }
        }
        let (yields, build_production, opening_border_culture) = if let Some(row) =
            settlement.opening_city(index, id)
        {
            (row.yields, row.build_production, row.border_culture)
        } else {
            settlement
                .queries
                .city_yields_before_production(rules, game, &cities, id, &plot_yields)
        };
        let recovering = opening_order
            .as_ref()
            .is_some_and(|item| crate::fortifications::recovery(rules, item));
        let conversion_before = {
            crate::production::release_wonder_salvage(game, id);
            let bank = &game.cities.get(id).unwrap().production_bank;
            let before = crate::production::district_projects::stored_yields(bank);
            crate::production::district_projects::reset_conversion(game, id);
            before
        };
        {
            crate::production::add_recurring(
                rules,
                game,
                id,
                build_production,
                eligibility.unwrap_or_default(),
            )
            .expect("valid production bank");
        }
        let resolution = super::resolve_city_production(rules, game, id, true, events);
        match resolution {
            ProductionResolution::DeploymentBlocked => events.push(format!(
                "City {} production blocked: no legal deployment slot",
                id.0
            )),
            ProductionResolution::Unavailable => {
                crate::production::retire_active(rules, game, id);
                events.push(format!("City {} production became unavailable", id.0));
                crate::production::advance_queue(rules, game, id);
            }
            ProductionResolution::NotReady | ProductionResolution::Completed => {}
        }
        if recovering {
            crate::production::advance_queue(rules, game, id);
        }

        // Production can change growth and border inputs before Loyalty.
        let has_effects = !game.flow.pending_events.is_empty();
        if has_effects {
            settle_semantic_effects(rules, game, events);
        }
        let amenities_changed = crate::resources::reconcile_luxury_amenities(rules, game);
        let c = game.cities.get(id).unwrap();
        let production_changed = has_effects
            || amenities_changed
            || resolution == ProductionResolution::Completed
            || c.production != opening_order;
        let food = if production_changed {
            settlement.invalidate_owner();
            plot_yields.clear();
            settlement
                .queries
                .city_food(rules, game, &cities, id, &plot_yields)
        } else {
            yields.food
        };
        let old_population = c.population;
        let food = crate::city_economy::FoodBalance::new(old_population, food);
        events.extend(crate::city_economy::settle_growth(rules, game, id, food));
        let population_changed = game.cities.get(id).unwrap().population != old_population;
        let conversion_after = {
            let bank = &game.cities.get(id).unwrap().production_bank;
            crate::production::district_projects::stored_yields(bank)
        };
        // Population and religious followers can change a worked plot's yield.
        // Without growth, the Food credit only updated the bank.
        let culture = if population_changed {
            plot_yields.clear();
            if game
                .flow
                .pending_events
                .iter()
                .any(|event| matches!(event, GameEvent::ResearchCompleted { .. }))
            {
                // City growth can complete a civic before the border calculation.
                settle_semantic_effects(rules, game, events);
                settlement.invalidate_owner();
            } else {
                // The new population and workforce belong to this city. The
                // settled city allocations of Luxuries and War Weariness stay
                // in place. Any remaining semantic effects are handled below.
                settlement.invalidate_city(index);
            }
            settlement
                .queries
                .city_border_culture(rules, game, &cities, id, &plot_yields)
        } else if production_changed || conversion_before != conversion_after {
            settlement
                .queries
                .city_border_culture(rules, game, &cities, id, &plot_yields)
        } else {
            opening_border_culture
        };
        let borders = crate::city_economy::settle_borders(rules, game, id, culture);
        let amenities_changed = crate::resources::reconcile_luxury_amenities(rules, game);
        let loyalty_before = game.cities.get(id).map(City::loyalty_units);
        let loyalty_transfer =
            crate::diplomacy::record_city_loyalty_with_food(rules, game, id, food);
        let loyalty_changed = game.cities.get(id).map(City::loyalty_units) != loyalty_before;
        // Loyalty conditions affect this city; transfers and changes to
        // settled Luxury allocations can also affect other cities.
        let owner_yields_changed =
            borders.claimed_plot.is_some() || amenities_changed || loyalty_transfer.is_some();
        if owner_yields_changed {
            settlement.invalidate_owner();
        } else if loyalty_changed {
            settlement.invalidate_city(index);
        }
        events.extend(borders.events);
        loyalty_transfers.extend(loyalty_transfer);
        let unchanged_plot_inputs =
            !owner_yields_changed && !loyalty_changed && game.flow.pending_events.is_empty();
        let snapshot = unchanged_plot_inputs.then_some(&plot_yields);
        // A lone City-State city can share the live inputs read during assignment.
        // Keep older plot samples and mutation barriers on the normal query path.
        let live_focus_inputs = single_city_state
            && loyalty_transfers.is_empty()
            && game.flow.pending_events.is_empty()
            && game.players.get(actor).unwrap().cities.as_slice() == [id]
            && game
                .cities
                .get(id)
                .is_some_and(|city| city.founder != actor || city.founded_turn != game.turn)
            && snapshot
                .and_then(query::WorkedPlotYieldSnapshot::populated)
                .is_none();
        let focus_inputs = if live_focus_inputs {
            Some(crate::city_economy::assign_citizens_for_growth_focus(
                rules, game, id,
            ))
        } else {
            crate::city_economy::assign_citizens_with_snapshot(rules, game, id, snapshot);
            None
        };
        let post_assignment_effects = !game.flow.pending_events.is_empty();
        if post_assignment_effects {
            settle_semantic_effects(rules, game, events);
            settlement.invalidate_owner();
        }
        if crate::environment::refresh_city_power(rules, game, id) {
            settlement.invalidate_owner();
        } else if !post_assignment_effects && let Some(inputs) = focus_inputs {
            let city = game
                .cities
                .get(id)
                .expect("assigned City-State city exists");
            assigned_food = Some((id, inputs.read(rules, game, id, city)));
        }
    }
    for transfer in loyalty_transfers {
        transfer.complete(rules, game, events);
    }
    crate::city_economy::settle_stock_city_state_growth_focus(rules, game, actor, assigned_food);
}

fn settle_round_end(rules: &Ruleset, game: &mut Game) {
    let mut changed_sight = BTreeSet::new();
    for owner in game.players.ids().collect::<Vec<_>>() {
        let player = game.players.get(owner).unwrap();
        if !player.alive {
            continue;
        }
        let kind = player.kind;
        let mut close = game.units.begin_owner_unit_close(owner);
        while let Some(id) = close.next_live(&game.units) {
            if kind == PlayerKind::Barbarian {
                continue;
            }
            if crate::air::apply_unit_fallout(rules, game, id) {
                changed_sight.insert(owner);
                continue;
            }
            if let Some(hp) = recovered_unit_health(rules, game, id) {
                let unit = game.units.get_mut(id).unwrap();
                unit.hp = hp;
                if hp == 100 {
                    crate::unit_orders::wake_after_round_healing(rules, unit);
                }
            }
            let unit = game.units.get_mut(id).unwrap();
            crate::unit_orders::release_round_waiting(unit, kind == PlayerKind::Major);
        }
        close.finish(&mut game.units);

        if kind != PlayerKind::Barbarian
            && crate::air::apply_great_people_fallout(rules, game, owner)
        {
            changed_sight.insert(owner);
        }
        settle_stock_great_person_recovery(rules, game, owner);
        crate::culture::release_person_round_hold(game, owner);

        let sites = crate::fortifications::stock_garrison_recovery_sites(game, owner);
        if !sites.is_empty() && !changed_sight.is_empty() {
            crate::visibility::refresh_visibility_for_owners(
                rules,
                game,
                None,
                &std::mem::take(&mut changed_sight),
                &[],
            );
        }
        for site in sites {
            crate::fortifications::recover_inner(rules, game, site);
        }
    }
}

fn settle_stock_great_person_recovery(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    let culture = &game.systems.culture;
    let restored: Vec<_> = culture
        .people_effects
        .person_damage
        .iter()
        .filter_map(|(&index, &damage)| {
            let person = culture.people.get(index as usize)?;
            if person.owner != owner
                || person.charges == 0
                || culture
                    .people_effects
                    .person_recovery_blocked
                    .contains(&index)
            {
                return None;
            }
            let (plot, _) = person.on_map()?;
            let amount = stock_great_person_healing_amount(rules, game, person, plot)?;
            Some((index, (i64::from(damage) - amount).max(0) as i32))
        })
        .collect();
    let damage = &mut game.systems.culture.people_effects.person_damage;
    for (index, remaining) in restored {
        if remaining == 0 {
            damage.remove(&index);
        } else {
            damage.insert(index, remaining);
        }
    }
}

fn stock_great_person_healing_amount(
    rules: &Ruleset,
    game: &Game,
    person: &crate::culture::Person,
    plot: PlotId,
) -> Option<i64> {
    use crate::{rules::Domain, territory};

    let owner = person.owner;
    let tile = game.board.get(plot)?;
    let relations = territory::from_game(game, owner, tile.owner);
    if !can_heal_in_territory(rules, game, owner, relations) {
        return None;
    }
    let city = stock_recovery_city(game, owner, plot, relations);
    let governor = recovery_governor_healing(game, city);
    if person.embarked(game) && !relations.is_friendly() {
        return (governor > 0).then_some(governor);
    }
    let (domain, base) = if crate::culture::person_is_admiral(person) {
        let cothon = city.is_some_and(|id| city_has_naval_recovery(rules, game, id));
        (
            Domain::Sea,
            i32::from(relations.is_friendly()) * 20 + i32::from(cothon) * 100,
        )
    } else {
        (
            Domain::Land,
            territory::land_healing_base(relations, tile.city.is_some()),
        )
    };
    let amount = i64::from(base)
        + governor
        + crate::unit_auras::round_great_person_healing_bonus(rules, game, owner, plot, domain)
        + crate::religion::ordinary_round_healing_bonus(rules, game, owner, plot)
        + i64::from(crate::geography::round_terrain_healing_bonus(
            game, plot, domain,
        ))
        + i64::from(crate::culture::healing_bonus_at(
            game,
            owner,
            plot,
            domain == Domain::Land,
        ))
        + i64::from(crate::congress::emergency_healing(game, owner, plot));
    (amount > 0).then_some(amount)
}

fn can_heal_in_territory(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    territory: crate::territory::Territory,
) -> bool {
    territory.is_friendly()
        || !crate::ordinary_content::active_policy_effects(rules, game, actor).any(|effect| {
            effect == &crate::ordinary_content::PolicyEffect::CannotHealOutsideTerritory
        })
}

fn recovered_unit_health(rules: &Ruleset, game: &Game, id: UnitId) -> Option<i32> {
    use crate::territory;

    let unit = game.units.get(id)?;
    let actor = unit.owner;
    let definition = rules.units.get(unit.kind)?;

    if unit.hp >= 100 {
        return None;
    }
    let deployed = crate::air::deployed(game, id);
    // Older snapshots could store an eligible flag for an ordinary deployed aircraft.
    if deployed && !crate::tactics::heals_after_attack(game, id) {
        return None;
    }
    let eligible = unit.recovery_eligible.unwrap_or_else(|| {
        unit.activity == crate::model::UnitActivity::Idle
            || crate::tactics::heals_after_attack(game, id)
    });
    if (unit.kind == UnitKind::Trader && crate::trade::is_active_trader(game, id))
        || !eligible
        || !crate::unit_economy::can_heal(rules, game, id)
    {
        return None;
    }
    let plot = game.board.get(unit.plot)?;
    let territory = territory::from_game(game, actor, plot.owner);
    let _friendly = territory.is_friendly();
    if !can_heal_in_territory(rules, game, actor, territory) {
        return None;
    }
    let healing =
        { stock_round_healing_amount(rules, game, id, unit, definition.domain, plot, territory) };
    if healing <= 0 {
        return None;
    }
    Some((i64::from(unit.hp) + healing).min(100) as i32)
}

fn stock_round_healing_amount(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    domain: crate::rules::Domain,
    plot: &crate::model::Plot,
    territory: crate::territory::Territory,
) -> i64 {
    use crate::rules::Domain;

    let purchasing_city = stock_recovery_city(game, unit.owner, unit.plot, territory);
    let governor_healing = recovery_governor_healing(game, purchasing_city);
    if domain != Domain::Sea {
        if unit.religious_strength > 0 {
            return crate::religion::religious_round_healing_amount(rules, game, unit)
                + governor_healing;
        }
        if unit.embarked && !territory.is_friendly() {
            return governor_healing;
        }
    }

    let ordinary = stock_ordinary_healing_bonus(rules, game, id, unit, domain);
    if domain == Domain::Sea {
        let cothon = i32::from(
            purchasing_city.is_some_and(|city| city_has_naval_recovery(rules, game, city)),
        ) * 100;
        return ordinary + i64::from(naval_healing_rate(rules, game, id, territory, true) + cothon);
    }
    ordinary
        + i64::from(crate::territory::land_healing_base(
            territory,
            plot.city.is_some(),
        ))
        + governor_healing
}

pub(crate) fn stock_rest_healing_estimate(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    domain: crate::rules::Domain,
    territory: crate::territory::Territory,
) -> i64 {
    use crate::rules::Domain;

    let governor_healing = recovery_governor_healing(
        game,
        stock_recovery_city(game, unit.owner, unit.plot, territory),
    );
    let healing = if unit.religious_strength > 0 {
        // Laying On of Hands contributes in both the religious and ordinary lanes.
        crate::religion::religious_round_healing_amount(rules, game, unit) + governor_healing
    } else if unit.embarked && !territory.is_friendly() {
        0
    } else {
        let base = if domain == Domain::Sea {
            naval_healing_rate(rules, game, id, territory, true)
        } else {
            crate::territory::land_healing_base(territory, false)
        };
        i64::from(base) + stock_ordinary_healing_bonus(rules, game, id, unit, domain)
    };
    healing + governor_healing
}

fn stock_recovery_city(
    game: &Game,
    owner: PlayerId,
    plot: PlotId,
    territory: crate::territory::Territory,
) -> Option<CityId> {
    if territory != crate::territory::Territory::Home {
        return None;
    }
    game.players.get(owner)?.cities.iter().copied().find(|&id| {
        game.cities
            .get(id)
            .is_some_and(|city| city.owner == owner && city.territory.contains(&plot))
    })
}

fn recovery_governor_healing(game: &Game, city: Option<CityId>) -> i64 {
    i64::from(city.is_some_and(|city| {
        crate::diplomacy::governor_has(
            game,
            city,
            crate::diplomacy::GovernorKind::Moksha,
            Some(crate::diplomacy::Promotion::LayingOnOfHands),
        )
    })) * 100
}

fn stock_ordinary_healing_bonus(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    domain: crate::rules::Domain,
) -> i64 {
    crate::unit_auras::round_healing_bonus(rules, game, id)
        + crate::religion::ordinary_round_healing_bonus(rules, game, unit.owner, unit.plot)
        + i64::from(crate::geography::round_healing_bonus(game, id, domain))
        + other_healing_bonuses(rules, game, id, unit)
}

fn naval_healing_rate(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    territory: crate::territory::Territory,
    round_close: bool,
) -> i32 {
    use crate::territory::{self, Territory};
    if territory.is_friendly() {
        return 20;
    }
    let promotions = crate::tactics::sea_healing_promotion_count(game, id);
    let promotion_count = if round_close {
        promotions
    } else {
        promotions.min(1)
    };
    let knarr = territory == Territory::Neutral
        && crate::civilization::complete::heals_neutral_sea(rules, game, id);
    promotion_count * territory::land_healing_base(territory, false) + i32::from(knarr) * 10
}

fn other_healing_bonuses(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> i64 {
    i64::from(crate::culture::healing_bonus(rules, game, id))
        + i64::from(crate::congress::emergency_healing(
            game, unit.owner, unit.plot,
        ))
}

fn city_has_naval_recovery(rules: &Ruleset, game: &Game, id: CityId) -> bool {
    game.cities.get(id).is_some_and(|city| {
        city.districts.iter().any(|&district| {
            game.districts.get(district).is_some_and(|district| {
                district.city == id
                    && crate::production::district_operational(district)
                    && rules
                        .districts
                        .get(district.kind)
                        .is_some_and(|def| def.naval_full_heal)
            })
        })
    })
}
