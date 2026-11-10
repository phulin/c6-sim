use super::*;
use crate::{query, rules::ResourceClass};
pub(super) fn end_turn(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    let cities = game.players.get(actor).unwrap().cities.clone();
    let mut total = crate::yields::Yields::ZERO;
    for id in cities {
        if !game.cities.contains(id) {
            continue;
        }
        let yields = query::city_yields(rules, game, id);
        total += yields;
        let housing = query::housing(rules, game, id);
        let amenities = query::amenities(rules, game, id);
        let c = game.cities.get_mut(id).unwrap();
        let surplus = yields.food - c.population as i32 * 200;
        let growth_percent = if c.population as i32 >= housing {
            25
        } else if c.population as i32 + 2 > housing {
            50
        } else {
            100
        };
        let surplus = if surplus > 0 {
            surplus * growth_percent / 100
        } else {
            surplus
        };
        c.food += surplus;
        let needed = 1500 + c.population as i32 * 800;
        let mut changed = false;
        if c.food >= needed {
            c.food -= needed;
            c.population += 1;
            changed = true;
            events.push(format!("{} grew to {}", c.name, c.population));
        } else if c.food < 0 {
            if c.population > 1 {
                c.population -= 1;
                changed = true;
                events.push(format!("{} starved", c.name));
            }
            c.food = 0;
        }
        c.loyalty = (c.loyalty + if amenities < 0 { -2 } else { 1 }).clamp(1, 100);
        c.hp = (c.hp + 10).min(200);
        if c.production.is_some() {
            c.production_progress += yields.production.max(0);
        }
        if changed {
            super::actions::assign_citizens(rules, game, id);
            super::actions::normalize_followers(game, id);
        }
        let complete = game.cities.get(id).and_then(|c| {
            c.production.as_ref().and_then(|p| {
                query::production_cost(rules, p)
                    .filter(|cost| c.production_progress >= *cost)
                    .map(|cost| (p.clone(), cost))
            })
        });
        if let Some((item, cost)) = complete {
            if let Production::Unit(k) = &item
                && super::actions::production_spawn_plot(rules, game, id, k).is_none()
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
                super::actions::complete_production(rules, game, id, item, events);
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
        let movement = query::unit_stats(rules, game, id).map_or(0, |s| s.movement);
        if let Some(u) = game.units.get_mut(id) {
            maintenance += rules.units.get(&u.kind).map_or(0, |d| d.maintenance);
            if u.movement == movement || u.fortified {
                u.hp = (u.hp + if u.fortified { 20 } else { 10 }).min(100);
            }
            u.movement = movement;
            u.attacks_remaining = 1;
        }
    }
    for (_, d) in game.districts.iter() {
        if game.cities.get(d.city).is_some_and(|c| c.owner == actor) {
            for k in &d.buildings {
                maintenance += rules.buildings[k].maintenance;
            }
        }
    }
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
        let cost = if p.boosted_techs.contains(&k) {
            d.cost * 60 / 100
        } else {
            d.cost
        };
        if p.science_progress >= cost {
            p.science_progress -= cost;
            p.technologies.insert(k.clone());
            p.researching = None;
            p.era = p.era.max(d.era);
            events.push(format!("Researched {k}"));
        }
    }
    if let Some(k) = p.civic.clone() {
        let d = &rules.civics[&k];
        let cost = if p.boosted_civics.contains(&k) {
            d.cost * 60 / 100
        } else {
            d.cost
        };
        if p.culture_progress >= cost {
            p.culture_progress -= cost;
            p.civics.insert(k.clone());
            p.civic = None;
            p.era = p.era.max(d.era);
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
