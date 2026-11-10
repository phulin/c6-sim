use super::*;
use std::collections::BTreeMap;
/// Runs after core player yield/upkeep, before handing control to the next policy.
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    if !p.alive || p.kind != PlayerKind::Major {
        return vec![];
    }
    let culture = p
        .cities
        .iter()
        .map(|&id| i64::from(crate::query::city_yields(rules, game, id).culture.max(0)))
        .sum::<i64>();
    let tourism = p.tourism.max(0) as i64
        + game
            .world
            .wonders
            .values()
            .filter(|&&c| game.cities.get(c).is_some_and(|c| c.owner == actor))
            .count() as i64
            * 200;
    let contacts: Vec<_> = p
        .met
        .iter()
        .copied()
        .filter(|id| {
            game.players
                .get(*id)
                .is_some_and(|q| q.kind == PlayerKind::Major && q.alive)
        })
        .collect();
    let mut tourism_targets = Vec::new();
    for target in contacts {
        let mut multiplier = 100;
        if has_open_borders(game, actor, target) {
            multiplier += 25;
        }
        if game.trade_routes.iter().any(|(_, r)| {
            r.owner == actor
                && r.remaining_turns > 0
                && game
                    .cities
                    .get(r.destination)
                    .is_some_and(|c| c.owner == target)
        }) {
            multiplier += 25;
        }
        if !is_at_war(game, actor, target) {
            tourism_targets.push((target, tourism * multiplier / 100));
        }
    }
    let gp = game
        .districts
        .iter()
        .filter(|(_, d)| game.cities.get(d.city).is_some_and(|c| c.owner == actor) && !d.pillaged)
        .count() as i32
        * 100;
    let s = game.systems.players.entry(actor).or_default();
    s.lifetime_culture += culture;
    for (target, n) in tourism_targets {
        *s.tourism_by_target.entry(target).or_default() += n;
    }
    let visiting = s.tourism_by_target.values().sum::<i64>()
        / (20000
            * game
                .players
                .iter()
                .filter(|(_, q)| q.kind == PlayerKind::Major)
                .count()
                .max(1) as i64);
    if s.expedition_speed > 0 {
        s.expedition_distance = s.expedition_distance.saturating_add(s.expedition_speed);
    }
    let culture_total = s.lifetime_culture;
    let suzerains = game
        .players
        .iter()
        .filter(|(id, p)| p.kind == PlayerKind::CityState && suzerain(game, *id) == Some(actor))
        .count() as i32;
    let p = game.players.get_mut(actor).unwrap();
    p.domestic_tourists = (culture_total / 10000).max(0) as u32;
    p.visiting_tourists = visiting.max(0) as u32;
    p.diplomatic_favor = p.diplomatic_favor.saturating_add(1 + suzerains);
    *p.great_people_points.entry("general".into()).or_default() += gp;
    if game.turn.is_multiple_of(15) {
        p.unassigned_envoys += 1;
    }
    if game.turn.is_multiple_of(30) {
        p.governor_titles += 1;
    }
    let ids: Vec<_> = game
        .trade_routes
        .iter()
        .filter(|(_, r)| r.owner == actor)
        .map(|(id, _)| id)
        .collect();
    for id in ids {
        let r = game.trade_routes.get(id).unwrap().clone();
        let invalid = game.cities.get(r.origin).is_none_or(|c| c.owner != actor)
            || game
                .cities
                .get(r.destination)
                .is_none_or(|c| is_at_war(game, actor, c.owner));
        if invalid {
            game.trade_routes.remove(id);
            continue;
        }
        if r.remaining_turns <= 1 {
            let Some(plot) = crate::query::deployment_plot(rules, game, r.origin, "trader") else {
                game.trade_routes.get_mut(id).unwrap().remaining_turns = 0;
                continue;
            };
            game.trade_routes.remove(id);
            let unit = game.units.insert(Unit {
                owner: actor,
                kind: "trader".into(),
                plot,
                hp: 100,
                movement: rules.units["trader"].movement,
                ..Unit::default()
            });
            game.players.get_mut(actor).unwrap().units.push(unit);
            let movement = crate::query::unit_stats(rules, game, unit)
                .unwrap()
                .movement;
            game.units.get_mut(unit).unwrap().movement = movement;
        } else {
            game.trade_routes.get_mut(id).unwrap().remaining_turns -= 1;
        }
    }
    vec![]
}
/// Round boundary: simultaneous passive religious pressure, expiring treaties,
/// scheduled congress resolution and camp spawning. No major-player policy is run.
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = vec![];
    let expired: Vec<_> = game
        .systems
        .border_expiry
        .iter()
        .filter(|(_, until)| **until <= game.turn)
        .map(|(k, _)| *k)
        .collect();
    for key in expired {
        game.systems.border_expiry.remove(&key);
        if let Some(r) = game.diplomacy.relations.get_mut(&key) {
            r.open_borders = false;
        }
    }
    let mut incoming: BTreeMap<CityId, BTreeMap<ReligionId, i32>> = BTreeMap::new();
    for (_, source) in game.cities.iter() {
        let religion = source
            .religion_followers
            .iter()
            .find(|(_, n)| **n > source.population / 2)
            .map(|(&id, _)| id);
        if let Some(religion) = religion {
            for (target, c) in game.cities.iter() {
                if game
                    .board
                    .distance(source.plot, c.plot)
                    .is_some_and(|d| d > 0 && d <= 10)
                {
                    *incoming
                        .entry(target)
                        .or_default()
                        .entry(religion)
                        .or_default() += 6;
                }
            }
        }
    }
    for (city, pressure) in incoming {
        let c = game.cities.get_mut(city).unwrap();
        for (r, n) in pressure {
            *c.religious_pressure.entry(r).or_default() += n;
        }
        recompute_followers(c);
    }
    // Established governors give a modest, visible stability and growth benefit.
    for (&city, &turn) in &game.systems.governor_established {
        if turn <= game.turn
            && let Some(c) = game.cities.get_mut(city)
            && game
                .players
                .get(c.owner)
                .is_some_and(|p| p.governors.iter().any(|g| g.city == Some(city)))
        {
            c.loyalty = (c.loyalty + 8).min(100);
            c.food += 100;
        }
    }
    if game
        .world
        .congress
        .as_ref()
        .is_some_and(|c| c.deadline_turn <= game.turn)
    {
        let mut totals: BTreeMap<PlayerId, u32> = BTreeMap::new();
        for (candidate, votes) in game.systems.congress_votes.values() {
            *totals.entry(*candidate).or_default() += votes;
        }
        if let Some((winner, _)) = totals
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
            && let Some(p) = game.players.get_mut(winner)
        {
            p.diplomatic_victory_points += 2;
            events.push(format!("{} gained 2 diplomatic victory points", p.name));
        }
        game.world.congress = None;
        game.systems.congress_votes.clear();
    }
    if game.turn > 0 && game.turn.is_multiple_of(30) && game.world.congress.is_none() {
        game.world.congress = Some(Congress {
            session: game.turn / 30,
            resolution: "world_leader".into(),
            votes: BTreeMap::new(),
            deadline_turn: game.turn + 1,
        });
        events.push("World Congress opened; every major may vote".into());
    }
    let barbarian = game
        .players
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .map(|(id, _)| id);
    if let Some(owner) = barbarian {
        let camps: Vec<_> = game
            .world
            .camps
            .iter()
            .map(|(&plot, &next)| (plot, next))
            .collect();
        for (plot, next) in camps {
            if game.board.get(plot).is_some_and(|p| p.owner.is_some()) {
                game.world.camps.remove(&plot);
                continue;
            }
            if next > game.turn {
                continue;
            }
            game.world.camps.insert(plot, game.turn + 8);
            let tile = std::iter::once(plot)
                .chain(game.board.neighbors(plot))
                .find(|tile| {
                    game.board.get(*tile).is_some_and(|p| {
                        !matches!(
                            p.terrain,
                            Terrain::Mountain | Terrain::Coast | Terrain::Ocean
                        )
                    }) && !game.units.iter().any(|(_, u)| u.plot == *tile)
                });
            if let Some(plot) = tile {
                let kind = if game.turn > 80 && rules.units.contains_key("swordsman") {
                    "swordsman"
                } else {
                    "warrior"
                };
                if let Some(def) = rules.units.get(kind) {
                    let id = game.units.insert(Unit {
                        owner,
                        kind: kind.into(),
                        plot,
                        hp: 100,
                        movement: def.movement,
                        attacks_remaining: 1,
                        ..Unit::default()
                    });
                    game.players.get_mut(owner).unwrap().units.push(id);
                    events.push("Barbarian camp raised a raider".into());
                }
            }
        }
    }
    events
}
pub fn can_start_project(game: &Game, actor: PlayerId, key: &str) -> bool {
    let p = match game.players.get(actor) {
        Some(p) => p,
        None => return false,
    };
    match key {
        "launch_earth_satellite" => p.science_victory_steps == 0,
        "launch_moon_landing" => p.science_victory_steps == 1,
        "launch_mars_colony" => p.science_victory_steps == 2,
        "launch_exoplanet_expedition" => p.science_victory_steps == 3,
        "terrestrial_laser_station" => p.science_victory_steps >= 4,
        _ => true,
    }
}
pub fn project_completed(
    _rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    _city: CityId,
    key: &str,
) -> Vec<String> {
    let p = game.players.get_mut(actor).unwrap();
    match key {
        "launch_earth_satellite" if p.science_victory_steps == 0 => p.science_victory_steps = 1,
        "launch_moon_landing" if p.science_victory_steps == 1 => {
            p.science_victory_steps = 2;
            p.culture_progress += 10_000;
        }
        "launch_mars_colony" if p.science_victory_steps == 2 => p.science_victory_steps = 3,
        "launch_exoplanet_expedition" if p.science_victory_steps == 3 => {
            p.science_victory_steps = 4;
            game.systems
                .players
                .entry(actor)
                .or_default()
                .expedition_speed = 1;
        }
        "terrestrial_laser_station" if p.science_victory_steps >= 4 => {
            game.systems
                .players
                .entry(actor)
                .or_default()
                .expedition_speed += 1
        }
        _ => {}
    }
    vec![format!("Project completed: {key}")]
}
