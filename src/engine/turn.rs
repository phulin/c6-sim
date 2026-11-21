use super::{
    events::{finish_if_no_surviving_majors, publish_decisions, settle_semantic_effects},
    *,
};
use crate::{query, research::ResearchKind};
pub(super) fn end_turn(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    game.players.get_mut(actor).unwrap().free_configuration = false;
    settle_activation(rules, game, actor, events);
    advance_after_activation(rules, game, actor, events);
}

/// Sequence the next activation after upkeep or voluntary removal of the actor.
pub(super) fn advance_after_activation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    if finish_if_no_surviving_majors(game, events) {
        return;
    }
    let (next, round) = next_activation(game, actor, &std::collections::BTreeSet::new())
        .expect("a surviving major has an activation");
    let next = if round {
        advance_round(rules, game, events);
        // Round effects such as loyalty can change the living roster.
        if finish_if_no_surviving_majors(game, events) {
            return;
        }
        living_players(game)
            .next()
            .expect("a surviving major has an activation")
    } else {
        next
    };
    let victory = crate::systems::victories_at_activation(rules, game, next)
        .into_iter()
        .next();
    if victory.is_some() || game.world.turn_limit_reached_without_score(game.turn) {
        game.active_player = next;
        game.world.winner = victory;
        game.phase = Phase::Finished;
        if game.world.winner.is_none() {
            events.push("Turn limit reached without a winner".into());
        }
        return;
    }
    begin_activation(rules, game, next, events);
    events.push(format!("Turn {} player {}", game.turn, next.0));
}

fn living_players(game: &Game) -> impl Iterator<Item = PlayerId> + '_ {
    game.players
        .iter()
        .filter(|(_, p)| p.alive)
        .map(|(id, _)| id)
}

fn next_activation(
    game: &Game, actor: PlayerId, excluded: &std::collections::BTreeSet<PlayerId>,
) -> Option<(PlayerId, bool)> {
    let mut alive = living_players(game).filter(|id| !excluded.contains(id));
    let first = alive.next()?;
    let next = if first > actor { first } else { alive.find(|&id| id > actor).unwrap_or(first) };
    Some((next, next <= actor))
}
/// Share actual sequencing with a conservative view of due-upkeep roster loss.
pub(super) fn end_turn_may_reach_round(
    game: &Game, actor: PlayerId, possibly_eliminated: &std::collections::BTreeSet<PlayerId>,
) -> bool {
    next_activation(game, actor, &std::collections::BTreeSet::new()).is_some_and(|(_, round)| round)
        || next_activation(game, actor, possibly_eliminated).is_some_and(|(_, round)| round)
}

fn advance_round(rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) {
    game.turn += 1;
    crate::diplomacy::establish_city_state_governors(rules, game, events);
    events.extend(crate::systems::on_round(rules, game));
    settle_semantic_effects(rules, game, events);
}

/// Start a fresh game's first activation and publish its settled decision.
pub(crate) fn initialize_first_activation(rules: &Ruleset, game: &mut Game) {
    let mut trace = Vec::new();
    begin_activation(rules, game, game.active_player, &mut trace);
    publish_decisions(rules, game, &mut trace);
}

fn begin_activation(rules: &Ruleset, game: &mut Game, actor: PlayerId, events: &mut Vec<String>) {
    crate::government::begin_activation(game, actor);
    game.active_player = actor;
    emit_game_event(game, GameEvent::TurnStarted { actor });
    // Deferred grants that can deploy now join the same readiness reset.
    settle_semantic_effects(rules, game, events);
    crate::setup::game_difficulty::deploy_pending_builder(rules, game, actor, events);
    crate::tactics::on_player_turn(rules, game, actor);
    crate::culture::refresh_people_movement(rules, game, actor);
    let units = game.players.get(actor).unwrap().units.clone();
    let movement_bonuses = crate::unit_auras::start_movement_bonuses(rules, game, actor, &units);
    for id in units {
        let unit = game.units.get(id).unwrap();
        if unit.kind == "trader" && crate::trade::is_active_trader(game, id) {
            continue;
        }
        // Reciprocal escorts share a hex and both qualify for the same bonus.
        let support = movement_bonuses
            .get(&unit.plot)
            .filter(|_| {
                rules
                    .units
                    .get(&unit.kind)
                    .is_some_and(|definition| definition.domain != crate::rules::Domain::Air)
            })
            .copied()
            .unwrap_or(0);
        let movement = crate::readiness::movement_allowance(rules, game, id)
            .with_whole_bonus(i32::from(support));
        let attacks = crate::tactics::attacks_per_turn(game, id);
        if game.turn > 1 {
            recover_unit(rules, game, id);
        }
        let unit = game.units.get_mut(id).unwrap();
        unit.activity = crate::model::UnitActivity::Idle;
        unit.reset_movement(movement);
        unit.attacks_remaining = attacks;
    }
}

fn settle_activation(rules: &Ruleset, game: &mut Game, actor: PlayerId, events: &mut Vec<String>) {
    settle_semantic_effects(rules, game, events);
    let opening_gold = game.players.get(actor).unwrap().gold;
    settle_economy(rules, game, actor, events);
    // City accrual uses frozen yields. Its completion effects become visible to
    // downstream systems, including Great Person upkeep, at this checkpoint.
    settle_semantic_effects(rules, game, events);
    events.extend(crate::systems::on_player_turn(rules, game, actor));
    settle_semantic_effects(rules, game, events);
    // Include downstream recurring income and callbacks before economic losses.
    events.extend(crate::bankruptcy::settle(rules, game, actor, opening_gold));
    crate::government::finish_settlement(game, actor);
}

fn settle_economy(rules: &Ruleset, game: &mut Game, actor: PlayerId, events: &mut Vec<String>) {
    crate::unit_economy::settle_resources(rules, game, actor);
    events.extend(crate::environment::on_player_turn(rules, game, actor));
    let expedition_speed = crate::space_race::expedition_speed(rules, game, actor);
    crate::fortifications::recover_districts(rules, game, actor);
    let cities = game.players.get(actor).unwrap().cities.clone();
    for &id in &cities {
        crate::fortifications::reconcile_recovery(rules, game, id);
        if crate::production::blocked_project_order(rules, game, id) {
            game.cities.get_mut(id).unwrap().production = None;
            events.push(format!("City {} production became unavailable", id.0));
        } else if game.cities.contains(id)
            && crate::production::refresh_obsolete(rules, game, id)
                .expect("valid production investment")
        {
            events.push(format!("City {} updated its unit production", id.0));
        }
        // Recheck an idle head after settling income, environment and availability.
        crate::production::advance_queue(rules, game, id);
    }
    // Freeze city yields and production rates before growth and completion change
    // the luxury assignment, power network, or other inputs.
    let work: Vec<_> = query::owner_city_yields(rules, game, actor, &cities)
        .map(|(id, yields)| {
            let production = query::production_yield(rules, game, id, yields.production);
            (id, yields, production)
        })
        .collect();
    let policy = crate::ordinary_content::policy_recurring_yields(rules, game, actor);
    let (city_science, city_culture) =
        work.iter()
            .fold((0i64, 0i64), |(science, culture), (_, yields, _)| {
                (
                    science + i64::from(yields.science),
                    culture + i64::from(yields.culture),
                )
            });
    let research_income = query::RecurringResearchIncome::new(rules, game, actor, policy);
    let science = research_income.with_city_total(ResearchKind::Technology, city_science);
    let culture = research_income.with_city_total(ResearchKind::Civic, city_culture);
    let siphon_assignments = crate::espionage::SiphonAssignments::for_owner(game, actor);
    let mut total = crate::yields::Yields::ZERO;
    let mut siphon_losses = 0u32;
    for (id, yields, production_yield) in work {
        if !game.cities.contains(id) {
            continue;
        }
        total += yields;
        siphon_losses = siphon_losses.saturating_add(siphon_assignments.settle_city_gold(
            game,
            id,
            yields.gold,
        ));
        let old_population = game.cities.get(id).unwrap().population;
        events.extend(crate::city_economy::advance_growth(
            rules,
            game,
            id,
            yields.food,
        ));
        events.extend(crate::city_economy::advance_borders(
            rules,
            game,
            id,
            yields.culture,
        ));
        if game.cities.get(id).unwrap().population != old_population {
            crate::religion::on_population_changed(game, id, old_population);
        }
        crate::fortifications::recover_inner(
            rules,
            game,
            crate::fortifications::FortifiedSiteId::City(id),
        );
        let c = game.cities.get(id).unwrap();
        let recovering = c
            .production
            .as_ref()
            .is_some_and(|item| crate::fortifications::recovery(rules, item));
        if c.production
            .as_ref()
            .is_some_and(|item| !crate::production::continuous(rules, item))
        {
            let paused = game
                .cities
                .get(id)
                .and_then(|c| c.production.as_ref())
                .is_some_and(|p| crate::fortifications::recovery(rules, p))
                && crate::fortifications::recovery_gate(rules, game, id).is_err();
            if !paused {
                crate::production::add(rules, game, id, production_yield.max(0))
                .expect("valid production bank");
            }
        }
        match super::resolve_city_production(rules, game, id, events) {
            ProductionResolution::DeploymentBlocked => events.push(format!(
                "City {} production blocked: no legal deployment slot",
                id.0
            )),
            ProductionResolution::Unavailable => {
                game.cities.get_mut(id).unwrap().production = None;
                events.push(format!("City {} production became unavailable", id.0));
                crate::production::advance_queue(rules, game, id);
            }
            ProductionResolution::NotReady | ProductionResolution::Completed => {}
        }
        if recovering {
            crate::production::advance_queue(rules, game, id);
        }
    }
    settle_fortification(rules, game, actor);
    let mut maintenance = crate::unit_economy::total_gold_maintenance(rules, game, actor);
    let uses_gold_budget = game.players.get(actor).unwrap().kind.uses_gold_budget();
    if uses_gold_budget {
        for (_, d) in game.districts.iter() {
            if game.cities.get(d.city).is_some_and(|c| c.owner == actor) {
                for k in d.buildings.unpillaged() {
                    maintenance = maintenance.saturating_add(rules.buildings[k].maintenance);
                }
            }
        }
    }
    let difficulty = crate::setup::game_difficulty::modifiers(game, actor);
    let p = game.players.get_mut(actor).unwrap();
    use crate::setup::game_difficulty::add_recurring_income;
    p.gold = add_recurring_income(p.gold, total.gold, policy.gold, difficulty.production_gold)
        .saturating_sub(maintenance)
        .saturating_sub_unsigned(siphon_losses);
    p.faith = add_recurring_income(
        p.faith,
        total.faith,
        policy.faith,
        difficulty.science_culture_faith,
    );
    crate::research::credit_yields(rules, game, actor, science, culture);
    crate::space_race::settle_expedition(game, actor, expedition_speed);
}

fn settle_fortification(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let units = &game.players.get(actor).unwrap().units;
    for &id in units {
        let unit = game.units.get_mut(id).unwrap();
        if unit.fortified
            && unit.activity == crate::model::UnitActivity::Idle
            && rules.units[&unit.kind].can_fortify
        {
            unit.fortified_turns = unit.fortified_turns.saturating_add(1).min(2);
        }
    }
}

fn recover_unit(rules: &Ruleset, game: &mut Game, id: UnitId) {
    crate::religion::on_unit_turn(rules, game, id);
    let unit = game.units.get(id).unwrap();
    let actor = unit.owner;
    let definition = rules.units.get(&unit.kind);
    let heal_base = if definition.is_some_and(|d| d.domain == crate::rules::Domain::Air) {
        let Some(amount) = crate::air::recovery_base(rules, game, id) else {
            return;
        };
        amount
    } else {
        crate::territory::healing_base(game, actor, unit.plot)
    };
    let territory = game.board.get(unit.plot).and_then(|p| p.owner);
    let territory_class = crate::territory::from_game(game, actor, territory);
    let sea = definition.is_some_and(|d| d.domain == crate::rules::Domain::Sea);
    let can_heal = definition.is_none_or(|d| d.class != crate::rules::UnitClass::Religious)
        && crate::unit_economy::can_heal(rules, game, id)
        && (territory == Some(actor)
            || !crate::ordinary_content::active_policy_effects(rules, game, actor).any(|effect| {
                effect == &crate::ordinary_content::PolicyEffect::CannotHealOutsideTerritory
            }))
        && (!(sea || unit.embarked)
            || territory_class.is_friendly()
            || crate::geography::healing_bonus(game, id) >= 100
            || (sea
                && (crate::tactics::heals_neutral_sea(game, id)
                    || crate::civilization::complete::heals_neutral_sea(rules, game, id))));
    let full_heal = sea && city_naval_full_heal(rules, game, actor, unit.plot);
    let active_heal = crate::tactics::heals_after_attack(game, id);
    let heal_bonus = crate::tactics::heal_bonus(rules, game, id)
        + crate::religion::healing_bonus(rules, game, unit)
        + crate::culture::healing_bonus(rules, game, id)
        + crate::geography::healing_bonus(game, id)
        + crate::congress::emergency_healing(game, actor, unit.plot);
    let unit = game.units.get_mut(id).unwrap();
    let rested = unit.activity == crate::model::UnitActivity::Idle;
    if can_heal && (rested || active_heal) {
        // The district changes recovery amount, not the need to spend a turn
        // resting (or have an explicit capability that allows active healing).
        unit.hp = if full_heal && (rested || active_heal) {
            100
        } else {
            (unit.hp + heal_base + heal_bonus).min(100)
        };
    }
}

fn city_naval_full_heal(rules: &Ruleset, game: &Game, owner: PlayerId, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .is_some_and(|tile| tile.owner == Some(owner))
        && game.cities.iter().any(|(city_id, city)| {
            city.owner == owner
                && city.territory.contains(&plot)
                && city.districts.iter().any(|id| {
                    game.districts.get(*id).is_some_and(|district| {
                        district.city == city_id
                            && crate::production::district_operational(district)
                            && rules
                                .districts
                                .get(&district.kind)
                                .is_some_and(|definition| definition.naval_full_heal)
                    })
                })
        })
}
