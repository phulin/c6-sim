use super::*;
use crate::{query, rules::ResourceClass};
pub(super) fn end_turn(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    emit_game_event(game, GameEvent::TurnStarted { actor });
    super::events::resolve_events(rules, game, events);
    events.extend(crate::environment::on_player_turn(rules, game, actor));
    let cities = game.players.get(actor).unwrap().cities.clone();
    let mut total = crate::yields::Yields::ZERO;
    for id in cities {
        if !game.cities.contains(id) {
            continue;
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
        let continuous=c.production.as_ref().is_some_and(|p| matches!(p,Production::Project(key) if rules.projects.get(key).is_some_and(|d|d.process.is_some())));
        if c.production.is_some() && !continuous {
            c.production_progress += production_yield.max(0);
        }
        let complete = game.cities.get(id).and_then(|c| {
            c.production.as_ref().and_then(|p| {
                query::production_cost_in_city(rules, game, id, p)
                    .filter(|cost| c.production_progress >= *cost)
                    .map(|cost| (p.clone(), cost))
            })
        });
        if let Some((item, cost)) = complete {
            if let Production::Unit(k) = &item
                && query::deployment_plot(rules, game, id, k).is_none()
            {
                events.push(format!(
                    "City {} production blocked by occupied deployment plots",
                    id.0
                ));
                continue;
            }
            // Recheck placement/uniqueness after other cities completed production.
            if query::can_produce(rules, game, id, &item).is_ok() {
                let c = game.cities.get_mut(id).unwrap();
                c.production_progress -= cost;
                c.production = None;
                super::actions::complete_production(
                    rules,
                    game,
                    id,
                    item,
                    ProductionSource::Production,
                    events,
                );
            } else {
                let c = game.cities.get_mut(id).unwrap();
                c.production = None;
                events.push(format!("City {} production became unavailable", id.0));
            }
        }
    }
    let mut maintenance = 0;
    let units = game.players.get(actor).unwrap().units.clone();
    for id in units {
        crate::religion::on_unit_turn(rules, game, id);
        let movement = query::unit_stats(rules, game, id).map_or(0, |s| s.movement)
            + crate::ordinary_content::turn_start_movement_bonus(game, id);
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
        let attacks = crate::tactics::attacks_per_turn(game, id);
        if let Some(u) = game.units.get_mut(id) {
            maintenance += rules.units.get(&u.kind).map_or(0, |d| d.maintenance);
            if can_heal && (u.movement == movement || u.fortified || active_heal) {
                u.hp = (u.hp + heal_base + heal_bonus).min(100);
            }
            u.movement = movement;
            if u.fortified {
                u.fortified_turns = u.fortified_turns.saturating_add(1).min(2);
            }
            u.attacks_remaining = attacks;
        }
    }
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
    for (plot, tile) in game
        .board
        .ids()
        .filter_map(|id| game.board.get(id).map(|p| (id, p)))
    {
        let _ = plot;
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
    events.extend(crate::systems::on_player_turn(rules, game, actor));
    let alive: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.alive)
        .map(|(id, _)| id)
        .collect();
    if alive.is_empty() {
        game.phase = Phase::Finished;
        return;
    }
    let next = alive
        .iter()
        .copied()
        .find(|id| *id > actor)
        .unwrap_or(alive[0]);
    if next <= actor {
        game.turn += 1;
        events.extend(crate::systems::on_round(rules, game));
    }
    game.active_player = next;
    if let Some(victory) = crate::systems::victories(game).into_iter().next() {
        game.world.winner = Some(victory);
        game.phase = Phase::Finished;
    }
    events.push(format!("Turn {} player {}", game.turn, next.0));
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
