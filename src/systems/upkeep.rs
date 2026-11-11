use super::*;
/// Runs after core player yield/upkeep, before handing control to the next policy.
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    if !p.alive || p.kind != PlayerKind::Major {
        return vec![];
    }
    let s = game.systems.science.entry(actor).or_default();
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
    let mut events = crate::trade::on_player_turn(rules, game, actor);
    crate::geography::turn(rules, game, actor);
    events.extend(crate::culture::on_player_turn(rules, game, actor));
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
    events.extend(crate::religion::on_round(rules, game));
    events.extend(crate::air::on_round(rules, game));
    events.extend(crate::congress::on_round(rules, game));
    events.extend(crate::espionage::on_round(rules, game));
    events.extend(crate::city_economy::on_round(rules, game));
    events.extend(crate::culture::on_round(rules, game));
    events.extend(crate::diplomacy::on_round(rules, game));
    events.extend(crate::environment::on_round(rules, game));
    events.extend(crate::npc::on_round(rules, game));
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
    rules: &Ruleset,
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
            crate::research::credit_yields(rules, game, actor, 0, 10_000);
        }
        "launch_mars_colony" if p.science_victory_steps == 2 => p.science_victory_steps = 3,
        "launch_exoplanet_expedition" if p.science_victory_steps == 3 => {
            p.science_victory_steps = 4;
            game.systems
                .science
                .entry(actor)
                .or_default()
                .expedition_speed = 1;
        }
        "terrestrial_laser_station" if p.science_victory_steps >= 4 => {
            game.systems
                .science
                .entry(actor)
                .or_default()
                .expedition_speed += 1
        }
        _ => {}
    }
    vec![format!("Project completed: {key}")]
}
