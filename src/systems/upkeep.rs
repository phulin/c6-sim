use super::*;
/// Runs after core player yield/upkeep, before handing control to the next policy.
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    if !p.alive || p.kind != PlayerKind::Major {
        return vec![];
    }
    let suzerains = game
        .players
        .iter()
        .filter(|(id, p)| p.kind == PlayerKind::CityState && suzerain(game, *id) == Some(actor))
        .count() as i32;
    let occupied_capitals = crate::capital::occupied_foreign_major_claims(game, actor);
    let p = game.players.get_mut(actor).unwrap();
    p.diplomatic_favor = p
        .diplomatic_favor
        .saturating_add(1 + suzerains - 5 * occupied_capitals)
        .max(0);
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
