use super::*;
use crate::{query, rules::ResourceClass};
pub(super) fn end_turn(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    settle_activation(rules, game, actor, events);
    let Some(next) = next_player(game, actor) else {
        game.phase = Phase::Finished;
        return;
    };
    if next <= actor {
        advance_round(rules, game, events);
    }
    if let Some(victory) = crate::systems::victories(game).into_iter().next() {
        game.active_player = next;
        game.world.winner = Some(victory);
        game.phase = Phase::Finished;
        return;
    }
    begin_activation(rules, game, next, events);
    events.push(format!("Turn {} player {}", game.turn, next.0));
}

fn next_player(game: &Game, actor: PlayerId) -> Option<PlayerId> {
    let mut alive = game
        .players
        .iter()
        .filter(|(_, p)| p.alive)
        .map(|(id, _)| id);
    let first = alive.next()?;
    Some(if first > actor {
        first
    } else {
        alive.find(|&id| id > actor).unwrap_or(first)
    })
}

fn advance_round(rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) {
    game.turn += 1;
    events.extend(crate::systems::on_round(rules, game));
    super::events::resolve_events(rules, game, events);
}

/// Setup has populated a fresh roster. Restoring a snapshot already inside an
/// activation must preserve its spent movement and attacks.
pub(crate) fn initialize_first_activation(rules: &Ruleset, game: &mut Game) {
    let mut trace = Vec::new();
    begin_activation(rules, game, game.active_player, &mut trace);
    game.flow.phase = ResolutionPhase::Decisions;
    crate::visibility::refresh_visibility(rules, game);
}

fn begin_activation(rules: &Ruleset, game: &mut Game, actor: PlayerId, events: &mut Vec<String>) {
    game.active_player = actor;
    emit_game_event(game, GameEvent::TurnStarted { actor });
    // Deferred grants that can deploy now join the same readiness reset.
    super::events::resolve_events(rules, game, events);
    crate::tactics::on_player_turn(rules, game, actor);
    let units = game.players.get(actor).unwrap().units.clone();
    for id in units {
        if game.units.get(id).unwrap().kind == "trader" && crate::trade::is_active_trader(game, id)
        {
            continue;
        }
        let movement = movement_allowance(rules, game, id);
        let attacks = crate::tactics::attacks_per_turn(game, id);
        if game.turn > 1 {
            recover_unit(rules, game, id, movement, attacks);
        }
        let unit = game.units.get_mut(id).unwrap();
        unit.movement = movement;
        unit.attacks_remaining = attacks;
    }
}

fn movement_allowance(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    query::unit_stats(rules, game, id).map_or(0, |s| s.movement)
        + crate::ordinary_content::turn_start_movement_bonus(game, id)
}

fn settle_activation(rules: &Ruleset, game: &mut Game, actor: PlayerId, events: &mut Vec<String>) {
    super::events::resolve_events(rules, game, events);
    settle_economy(rules, game, actor, events);
    events.extend(crate::systems::on_player_turn(rules, game, actor));
    super::events::resolve_events(rules, game, events);
}

fn settle_economy(rules: &Ruleset, game: &mut Game, actor: PlayerId, events: &mut Vec<String>) {
    crate::ordinary_content::settle_resource_bonuses(rules, game, actor);
    crate::ordinary_content::settle_policy_favor(rules, game, actor);
    crate::civilization::complete::settle_recurring_yields(rules, game, actor);
    events.extend(crate::environment::on_player_turn(rules, game, actor));
    let cities = game.players.get(actor).unwrap().cities.clone();
    let mut total = crate::yields::Yields::ZERO;
    for id in cities {
        if !game.cities.contains(id) {
            continue;
        }
        if crate::production::refresh_obsolete(rules, game, id)
            .expect("valid production investment")
        {
            events.push(format!("City {} updated its unit production", id.0));
        }
        let yields = query::city_yields(rules, game, id);
        total += yields;
        let production_yield = query::production_yield(rules, game, id, yields.production);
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
        let c = game.cities.get_mut(id).unwrap();
        c.hp = (c.hp + 10).min(200);
        if c.production
            .as_ref()
            .is_some_and(|item| !crate::production::continuous(rules, item))
        {
            crate::production::add(rules, game, id, production_yield.max(0))
                .expect("valid production bank");
        }
        match super::resolve_city_production(rules, game, id, events) {
            ProductionResolution::DeploymentBlocked => events.push(format!(
                "City {} production blocked by occupied deployment plots",
                id.0
            )),
            ProductionResolution::Unavailable => {
                game.cities.get_mut(id).unwrap().production = None;
                events.push(format!("City {} production became unavailable", id.0));
            }
            ProductionResolution::NotReady | ProductionResolution::Completed => {}
        }
    }
    let mut maintenance = settle_units(rules, game, actor);
    for (_, d) in game.districts.iter() {
        if game.cities.get(d.city).is_some_and(|c| c.owner == actor) {
            for k in &d.buildings {
                maintenance += rules.buildings[k].maintenance;
            }
        }
    }
    crate::culture::record_culture(game, actor, total.culture);
    let research_cost = game
        .players
        .get(actor)
        .unwrap()
        .researching
        .as_deref()
        .and_then(|k| query::research_cost_in_game(rules, game, actor, k, false));
    let civic_cost = game
        .players
        .get(actor)
        .unwrap()
        .civic
        .as_deref()
        .and_then(|k| query::research_cost_in_game(rules, game, actor, k, true));
    let p = game.players.get_mut(actor).unwrap();
    p.gold = p
        .gold
        .saturating_add(total.gold)
        .saturating_sub(maintenance);
    p.faith = p.faith.saturating_add(total.faith);
    p.science_progress += total.science;
    p.culture_progress += total.culture;
    if let Some(k) = p.researching.clone() {
        let d = &rules.technologies[&k];
        let cost = research_cost.unwrap();
        if p.science_progress >= cost {
            p.science_progress -= cost;
            p.technologies.insert(k.clone());
            p.researching = None;
            p.era = p.era.max(d.era);
            game.flow
                .pending_events
                .push_back(GameEvent::ResearchCompleted {
                    actor,
                    key: k.clone(),
                    civic: false,
                });
            events.push(format!("Researched {k}"));
        }
    }
    if let Some(k) = p.civic.clone() {
        let d = &rules.civics[&k];
        let cost = civic_cost.unwrap();
        if p.culture_progress >= cost {
            p.culture_progress -= cost;
            p.civics.insert(k.clone());
            p.civic = None;
            p.era = p.era.max(d.era);
            game.flow
                .pending_events
                .push_back(GameEvent::ResearchCompleted {
                    actor,
                    key: k.clone(),
                    civic: true,
                });
            events.push(format!("Completed civic {k}"));
        }
    }
    collect_strategic_deposits(rules, game, actor);
}

fn settle_units(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> i32 {
    let mut maintenance = 0;
    let units = &game.players.get(actor).unwrap().units;
    for &id in units {
        let unit = game.units.get_mut(id).unwrap();
        maintenance += rules.units.get(&unit.kind).map_or(0, |d| d.maintenance);
        if unit.fortified {
            unit.fortified_turns = unit.fortified_turns.saturating_add(1).min(2);
        }
    }
    maintenance
}

fn recover_unit(rules: &Ruleset, game: &mut Game, id: UnitId, movement: i32, attacks: u32) {
    crate::religion::on_unit_turn(rules, game, id);
    let actor = game.units.get(id).unwrap().owner;
    let can_heal = game
        .systems
        .air
        .aircraft
        .get(&id)
        .is_none_or(|a| a.patrol.is_none());
    let unit = game.units.get(id).unwrap();
    let territory = game.board.get(unit.plot).and_then(|p| p.owner);
    let heal_base = if territory == Some(actor) {
        20
    } else if territory.is_some_and(|p| query::at_war(game, actor, p)) {
        5
    } else {
        10
    };
    let sea = rules
        .units
        .get(&unit.kind)
        .is_some_and(|d| d.domain == crate::rules::Domain::Sea);
    let can_heal = rules
        .units
        .get(&unit.kind)
        .is_none_or(|d| d.class != crate::rules::UnitClass::Religious)
        && can_heal
        && (!sea
            || territory == Some(actor)
            || crate::geography::healing_bonus(game, id) >= 100
            || (crate::tactics::heals_neutral_sea(game, id)
                || crate::civilization::complete::heals_neutral_sea(rules, game, id)));
    let active_heal = crate::tactics::heals_after_attack(game, id);
    let heal_bonus = crate::tactics::heal_bonus(rules, game, id)
        + crate::religion::healing_bonus(rules, game, unit)
        + crate::culture::healing_bonus(rules, game, id)
        + crate::geography::healing_bonus(game, id);
    let unit = game.units.get_mut(id).unwrap();
    // Compare the remaining budgets with the current allowances. This is an
    // approximation when movement modifiers change between activations.
    let rested = unit.movement == movement && unit.attacks_remaining == attacks;
    if can_heal && (rested || unit.fortified || active_heal) {
        unit.hp = (unit.hp + heal_base + heal_bonus).min(100);
    }
}

fn collect_strategic_deposits(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let p = game.players.get_mut(actor).unwrap();
    for tile in &game.board.plots {
        if tile.owner != Some(actor) {
            continue;
        }
        if let Some(k) = &tile.resource
            && let Some(d) = rules.resources.get(k)
            && d.class == ResourceClass::Strategic
            && d.reveal_technology
                .as_ref()
                .is_none_or(|tech| p.technologies.contains(tech))
            && tile
                .improvement
                .as_ref()
                .is_some_and(|i| i.kind == d.improvement && !i.pillaged)
            && !tile.pillaged
        {
            let stock = p.resources.entry(k.clone()).or_default();
            *stock = (*stock + 2).min(200);
        }
    }
}

/// A newly triggered boost can complete a selected research item immediately;
/// subsequent selections remain external decisions.
pub(super) fn finish_boosted_research(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    civic: bool,
    events: &mut Vec<String>,
) {
    if !civic
        && game.players.get(actor).is_some_and(|p| {
            p.boosted_techs.contains(key)
                && crate::civilization::traits::has(
                    rules,
                    p,
                    crate::civilization::traits::Trait::EnumaAnuEnlil,
                )
        })
    {
        if super::grant_research(rules, game, actor, key, false)
            .expect("boost references known research")
        {
            events.push(format!("Researched {key} from Babylon eureka"));
        }
        return;
    }
    let Some(cost) = query::research_cost_in_game(rules, game, actor, key, civic) else {
        return;
    };
    let p = game.players.get_mut(actor).unwrap();
    if civic {
        if p.civic.as_deref() == Some(key) && p.culture_progress >= cost {
            p.culture_progress -= cost;
            p.civics.insert(key.into());
            p.civic = None;
            p.era = p.era.max(rules.civics[key].era);
            game.flow
                .pending_events
                .push_back(GameEvent::ResearchCompleted {
                    actor,
                    key: key.into(),
                    civic: true,
                });
            events.push(format!("Completed civic {key} after inspiration"));
        }
    } else if p.researching.as_deref() == Some(key) && p.science_progress >= cost {
        p.science_progress -= cost;
        p.technologies.insert(key.into());
        p.researching = None;
        p.era = p.era.max(rules.technologies[key].era);
        game.flow
            .pending_events
            .push_back(GameEvent::ResearchCompleted {
                actor,
                key: key.into(),
                civic: false,
            });
        events.push(format!("Researched {key} after eureka"));
    }
}
