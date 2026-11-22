use super::{
    events::{finish_if_no_surviving_majors, publish_decisions, settle_semantic_effects},
    *,
};
use crate::{city_economy::CityJobs, query, research::ResearchKind, yields::Yields};
pub(super) fn end_turn(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    let player = game.players.get_mut(actor).unwrap();
    player.free_configuration = false;
    player.free_government_destinations.clear();
    settle_semantic_effects(rules, game, events);
    crate::environment::settle_end_turn(rules, game, actor);
    settle_fortification(rules, game, actor);
    events.extend(crate::systems::settle_end_turn(rules, game, actor));
    settle_semantic_effects(rules, game, events);
    advance_after_activation(rules, game, actor, events);
}

/// Sequence the next activation after upkeep or voluntary removal of the actor.
pub(super) fn advance_after_activation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    let mut previous = actor;
    while !finish_if_no_surviving_majors(game, events) {
        let (next, round) =
            next_activation(game, previous).expect("a surviving major has an activation");
        let next = if round {
            advance_round(rules, game, events);
            if finish_if_no_surviving_majors(game, events) {
                return;
            }
            living_players(game)
                .next()
                .expect("a surviving major has an activation")
        } else {
            next
        };
        if begin_activation(rules, game, next, events) {
            if game.phase != Phase::Finished {
                events.push(format!("Turn {} player {}", game.turn, next.0));
            }
            return;
        }
        previous = next;
    }
}

fn finish_at_activation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) -> bool {
    let victory = crate::systems::victories_at_activation(rules, game, actor)
        .into_iter()
        .next();
    if victory.is_none() && !game.world.turn_limit_reached_without_score(game.turn) {
        return false;
    }
    game.active_player = actor;
    game.world.winner = victory;
    game.phase = Phase::Finished;
    if game.world.winner.is_none() {
        events.push("Turn limit reached without a winner".into());
    }
    true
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
    let next = if first > actor {
        first
    } else {
        alive.find(|&id| id > actor).unwrap_or(first)
    };
    Some((next, next <= actor))
}

pub(super) fn preflight_end_turn(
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
    game.turn += 1;
    crate::diplomacy::establish_city_state_governors(rules, game, events);
    events.extend(crate::systems::on_round(rules, game));
    settle_semantic_effects(rules, game, events);
}

/// Start a fresh game's first activation and publish its settled decision.
pub(crate) fn initialize_first_activation(rules: &Ruleset, game: &mut Game) {
    let mut trace = Vec::new();
    let actor = game.active_player;
    if !finish_if_no_surviving_majors(game, &mut trace)
        && !begin_activation(rules, game, actor, &mut trace)
    {
        advance_after_activation(rules, game, actor, &mut trace);
    }
    publish_decisions(rules, game, &mut trace);
}

/// Returns false when settlement eliminated this actor and the roster must advance.
fn begin_activation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) -> bool {
    if finish_at_activation(rules, game, actor, events) {
        return true;
    }
    crate::government::begin_activation(game, actor);
    game.active_player = actor;
    let cities = game.players.get(actor).unwrap().cities.clone();
    for city in cities {
        crate::production::release_wonder_salvage(game, city);
    }
    emit_game_event(game, GameEvent::TurnStarted { actor });
    // Deferred grants that can deploy now join the same readiness reset.
    settle_semantic_effects(rules, game, events);
    crate::setup::game_difficulty::deploy_pending_builder(rules, game, actor, events);
    settle_owner_economy(rules, game, actor, events);
    // Expire anarchy after its final economy settlement, before the next decision.
    crate::government::begin_activation(game, actor);
    if finish_if_no_surviving_majors(game, events)
        || finish_at_activation(rules, game, actor, events)
    {
        return true;
    }
    if game.players.get(actor).is_none_or(|player| !player.alive) {
        return false;
    }
    events.extend(crate::espionage::settle_opening_siphons(rules, game, actor));
    settle_semantic_effects(rules, game, events);
    ready_player(rules, game, actor);
    true
}

fn ready_player(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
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
    crate::npc::advance_captive_escorts(rules, game, actor);
}

fn settle_owner_economy(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    let opening_gold = game.players.get(actor).unwrap().gold;

    // Power uses the stockpile after strategic resource income and unit upkeep.
    crate::unit_economy::settle_resources(rules, game, actor);
    if !game.players.get(actor).unwrap().cities.is_empty() {
        crate::environment::settle_activation_power(rules, game, actor);
    }
    // Capture travel speed before production can launch or accelerate an expedition.
    let expedition_speed = crate::space_race::expedition_speed(rules, game, actor);
    settle_cities_and_income(rules, game, actor, events);
    crate::space_race::settle_expedition(game, actor, expedition_speed);

    settle_semantic_effects(rules, game, events);
    events.extend(crate::systems::settle_recurring_economy(rules, game, actor));
    settle_semantic_effects(rules, game, events);
    // Bankruptcy sees recurring income, upkeep and their completion effects.
    events.extend(crate::bankruptcy::settle(rules, game, actor, opening_gold));
    crate::government::finish_settlement(game, actor);
}

struct CitySettlement {
    id: CityId,
    yields: Yields,
    selected_production_percent: i64,
    jobs: CityJobs,
}

fn settle_cities_and_income(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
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
    let settlements: Vec<_> = query::owner_city_settlement_yields(rules, game, actor, &cities)
        .map(|(id, yields, jobs)| CitySettlement {
            id,
            yields,
            selected_production_percent: query::production_percent(rules, game, id),
            jobs,
        })
        .collect();
    let policy = crate::ordinary_content::policy_recurring_yields(rules, game, actor);
    let (city_science, city_culture) =
        settlements
            .iter()
            .fold((0i64, 0i64), |(science, culture), settlement| {
                (
                    science + i64::from(settlement.yields.science),
                    culture + i64::from(settlement.yields.culture),
                )
            });
    let research_income = query::RecurringResearchIncome::new(rules, game, actor, policy);
    let science = research_income.with_city_total(ResearchKind::Technology, city_science);
    let culture = research_income.with_city_total(ResearchKind::Civic, city_culture);
    let mut total = Yields::ZERO;
    let mut siphon_losses = 0i64;
    for CitySettlement {
        id,
        yields,
        selected_production_percent,
        jobs,
    } in settlements
    {
        if !game.cities.contains(id) {
            continue;
        }
        total += yields;
        siphon_losses = siphon_losses.saturating_add(crate::espionage::settle_siphoned_city_gold(
            game,
            actor,
            id,
            yields.gold,
        ));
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
                crate::production::add_modified(
                    rules,
                    game,
                    id,
                    yields.production.max(0),
                    selected_production_percent,
                )
                .expect("valid production bank");
            }
        }
        let resolution = super::resolve_city_production(rules, game, id, true, events);
        match resolution {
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

        // Completion effects belong to this owner before Loyalty can transfer the city.
        let food = if resolution == ProductionResolution::Completed {
            settle_semantic_effects(rules, game, events);
            query::city_food_with_jobs(rules, game, id, &jobs)
        } else {
            yields.food
        };
        let old_population = game.cities.get(id).unwrap().population;
        let food = crate::city_economy::FoodBalance::new(old_population, food);
        events.extend(crate::city_economy::settle_growth(rules, game, id, food));
        if game.cities.get(id).unwrap().population != old_population {
            crate::religion::on_population_changed(game, id, old_population);
        }
        events.extend(crate::city_economy::settle_borders(
            rules,
            game,
            id,
            yields.culture,
        ));
        events.extend(crate::diplomacy::settle_city_loyalty_with_food(
            rules, game, id, food,
        ));
        crate::city_economy::assign_citizens(rules, game, id);
    }
    // Charge Gold maintenance for units, districts and buildings after production.
    let maintenance = query::owner_gold_maintenance(rules, game, actor);
    let difficulty = crate::setup::game_difficulty::modifiers(game, actor);
    let p = game.players.get_mut(actor).unwrap();
    use crate::setup::game_difficulty::add_recurring_income;
    let treasury =
        add_recurring_income(p.gold, total.gold, policy.gold, difficulty.production_gold)
            .saturating_sub(maintenance);
    p.gold = i64::from(treasury)
        .saturating_sub(siphon_losses)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    p.faith = add_recurring_income(
        p.faith,
        total.faith,
        policy.faith,
        difficulty.science_culture_faith,
    );
    crate::research::credit_yields(rules, game, actor, science, culture);
}

fn settle_fortification(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    crate::fortifications::recover_districts(rules, game, actor);
    let cities = game.players.get(actor).unwrap().cities.clone();
    for city in cities {
        crate::fortifications::recover_inner(
            rules,
            game,
            crate::fortifications::FortifiedSiteId::City(city),
        );
    }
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
    let air_base = if definition.is_some_and(|d| d.domain == crate::rules::Domain::Air) {
        let Some(amount) = crate::air::recovery_base(rules, game, id) else {
            return;
        };
        Some(amount)
    } else {
        None
    };
    if definition.is_some_and(|d| d.class == crate::rules::UnitClass::Religious)
        || !crate::unit_economy::can_heal(rules, game, id)
        || (unit.activity != crate::model::UnitActivity::Idle
            && !crate::tactics::heals_after_attack(game, id))
    {
        return;
    }
    let plot_owner = game.board.get(unit.plot).and_then(|p| p.owner);
    if plot_owner != Some(actor)
        && crate::ordinary_content::active_policy_effects(rules, game, actor).any(|effect| {
            effect == &crate::ordinary_content::PolicyEffect::CannotHealOutsideTerritory
        })
    {
        return;
    }
    let sea = definition.is_some_and(|d| d.domain == crate::rules::Domain::Sea);
    let geography_bonus = crate::geography::healing_bonus(game, id);
    let naval_bonus = if let Some(territory) = (sea || unit.embarked)
        .then(|| crate::territory::from_game(game, actor, plot_owner))
        .filter(|territory| !territory.is_friendly())
    {
        let promotion = sea && crate::tactics::heals_outside_friendly_sea(game, id);
        let knarr = sea
            && territory == crate::territory::Territory::Neutral
            && crate::civilization::complete::heals_neutral_sea(rules, game, id);
        if !promotion && !knarr && geography_bonus < 100 {
            return;
        }
        // Knarr and Auxiliary Ships each contribute 10 HP in neutral waters.
        i32::from(knarr && promotion) * 10
    } else {
        0
    };
    let hp = if sea && city_naval_full_heal(rules, game, actor, unit.plot) {
        100
    } else {
        let heal_base =
            air_base.unwrap_or_else(|| crate::territory::healing_base(game, actor, unit.plot));
        let recovered_hp = [
            unit.hp,
            heal_base,
            naval_bonus,
            crate::tactics::heal_bonus(rules, game, id),
            crate::religion::healing_bonus(rules, game, unit),
            crate::culture::healing_bonus(rules, game, id),
            geography_bonus,
            crate::congress::emergency_healing(game, actor, unit.plot),
        ]
        .into_iter()
        .map(i64::from)
        .sum::<i64>();
        i32::try_from(recovered_hp.min(100)).unwrap_or(i32::MIN)
    };
    game.units.get_mut(id).unwrap().hp = hp;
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
