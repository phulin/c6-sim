use super::*;
/// Runs after core player yield/upkeep, before handing control to the next policy.
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    if !p.alive || p.kind != PlayerKind::Major {
        return vec![];
    }
    let suzerain_favor = game
        .players
        .iter()
        .filter(|(id, p)| {
            p.alive && p.kind == PlayerKind::CityState && suzerain(game, *id) == Some(actor)
        })
        .map(|(id, _)| {
            let base = 1;
            base + game
                .systems
                .diplomacy
                .city_states
                .get(&id)
                .map_or(0, |state| {
                    crate::congress::suzerain_favor_delta(game, state.category, base)
                })
        })
        .sum::<i32>();
    let occupied_capitals = crate::capital::occupied_foreign_major_claims(game, actor);
    crate::congress::add_favor(game, actor, suzerain_favor - 5 * occupied_capitals);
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
    crate::production::reconcile_unit_availability(rules, game, None);
    events.extend(crate::diplomacy::on_round(rules, game));
    events.extend(crate::environment::on_round(rules, game));
    events.extend(crate::npc::on_round(rules, game));
    events
}
