use super::*;
/// Runs after core player yield/upkeep, before handing control to the next policy.
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    if !p.alive || p.kind != PlayerKind::Major {
        return vec![];
    }
    let s = game.systems.players.entry(actor).or_default();
    if s.expedition_speed > 0 {
        s.expedition_distance = s.expedition_distance.saturating_add(s.expedition_speed);
    }
    let suzerains = game
        .players
        .iter()
        .filter(|(id, p)| p.kind == PlayerKind::CityState && suzerain(game, *id) == Some(actor))
        .count() as i32;
    let p = game.players.get_mut(actor).unwrap();
    p.diplomatic_favor = p.diplomatic_favor.saturating_add(1 + suzerains);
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
    crate::tactics::on_player_turn(rules, game, actor);
    let mut events = crate::culture::on_player_turn(rules, game, actor);
    events.extend(crate::religion::on_player_turn(rules, game, actor));
    events.extend(crate::air::on_player_turn(rules, game, actor));
    events.extend(crate::congress::on_player_turn(rules, game, actor));
    events.extend(crate::espionage::on_player_turn(rules, game, actor));
    events.extend(crate::city_economy::on_player_turn(rules, game, actor));
    events.extend(crate::diplomacy::on_player_turn(rules, game, actor));
    events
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
    events.extend(crate::religion::on_round(rules, game));
    events.extend(crate::air::on_round(rules, game));
    events.extend(crate::congress::on_round(rules, game));
    events.extend(crate::espionage::on_round(rules, game));
    events.extend(crate::city_economy::on_round(rules, game));
    events.extend(crate::culture::on_round(rules, game));
    events.extend(crate::diplomacy::on_round(rules, game));
    events.extend(crate::environment::on_round(rules, game));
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
