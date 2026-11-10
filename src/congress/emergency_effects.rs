//! Concrete active and permanent emergency consumers.
use super::*;
fn active_member(c: &Competition, actor: PlayerId) -> bool {
    c.started && !c.resolved && c.responses.get(&actor) == Some(&true)
}
pub fn emergency_combat_bonus(game: &Game, attacker: PlayerId, defender: PlayerId) -> i32 {
    let active: i32 = game
        .systems
        .congress
        .competitions
        .iter()
        .filter(|c| c.started && !c.resolved)
        .map(|c| {
            let Some(kind) = c.kind.armed() else { return 0 };
            let target = c.kind.aggressor();
            if active_member(c, attacker) && target == Some(defender) {
                kind.active_member_strength()
            } else if target == Some(attacker) && active_member(c, defender) {
                kind.active_target_strength()
            } else {
                0
            }
        })
        .sum();
    active
        + game
            .systems
            .congress
            .emergency_results
            .iter()
            .map(|result| result.strength_delta(attacker, defender))
            .sum::<i32>()
}
pub fn emergency_city_strike_bonus(game: &Game, attacker: PlayerId, defender: PlayerId) -> i32 {
    game.systems
        .congress
        .emergency_results
        .iter()
        .map(|result| result.target_city_strike(attacker, defender))
        .sum()
}
pub fn emergency_healing(game: &Game, actor: PlayerId, plot: PlotId) -> i32 {
    game.board
        .get(plot)
        .and_then(|plot| plot.owner)
        .map_or(0, |owner| {
            game.systems
                .congress
                .emergency_results
                .iter()
                .map(|result| result.healing(actor, owner))
                .sum()
        })
}
pub fn emergency_movement_bonus(game: &Game, actor: PlayerId, plot: PlotId) -> i32 {
    let owner = game.board.get(plot).and_then(|plot| plot.owner);
    game.systems
        .congress
        .competitions
        .iter()
        .filter(|c| active_member(c, actor) && c.kind.aggressor() == owner)
        .map(|c| c.kind.armed().map_or(0, ArmedKind::active_movement))
        .sum()
}
pub fn emergency_city_loyalty(game: &Game, city: CityId) -> i32 {
    game.systems
        .congress
        .competitions
        .iter()
        .filter(|c| c.started && !c.resolved && c.kind.city() == Some(city))
        .map(|c| c.kind.armed().map_or(0, ArmedKind::active_city_loyalty))
        .sum()
}
pub fn emergency_trade_production(game: &Game, origin: PlayerId, destination: PlayerId) -> i32 {
    game.systems
        .congress
        .competitions
        .iter()
        .filter(|c| {
            matches!(c.kind, EmergencyKind::Betrayal { .. })
                && active_member(c, origin)
                && active_member(c, destination)
        })
        .count() as i32
        * 200
}
pub fn emergency_envoy_gold(game: &Game, actor: PlayerId) -> i32 {
    let Some(player) = game.players.get(actor) else {
        return 0;
    };
    game.systems
        .congress
        .emergency_results
        .iter()
        .map(|result| {
            result.member_envoy_income(
                actor,
                result.restored_owner,
                player
                    .envoys
                    .get(&result.restored_owner)
                    .copied()
                    .unwrap_or(0),
            )
        })
        .sum()
}
pub fn emergency_citystate_trade_gold(game: &Game, actor: PlayerId) -> i32 {
    game.systems
        .congress
        .emergency_results
        .iter()
        .map(|result| result.target_city_state_trade_gold(actor))
        .sum()
}
pub fn emergency_loyalty_pressure_delta(game: &Game, actor: PlayerId) -> i32 {
    game.systems
        .congress
        .emergency_results
        .iter()
        .map(|result| result.member_loyalty_pressure_delta(actor))
        .sum()
}
pub fn emergency_weariness_percent(game: &Game, actor: PlayerId, opponent: PlayerId) -> i32 {
    game.systems
        .congress
        .emergency_results
        .iter()
        .map(|result| result.war_weariness_percent(actor, opponent))
        .sum()
}
pub fn emergency_vision_partners(game: &Game, actor: PlayerId) -> Vec<PlayerId> {
    game.systems
        .congress
        .competitions
        .iter()
        .filter(|c| !c.kind.aid() && active_member(c, actor))
        .flat_map(|c| {
            c.responses
                .iter()
                .filter(|(_, join)| **join)
                .map(|(id, _)| *id)
        })
        .filter(|id| *id != actor)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}
