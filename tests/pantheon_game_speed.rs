use c6_sim::{
    Simulator,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
};
use std::sync::Arc;

fn simulator(game_speed: GameSpeed) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            game_speed,
            ..Default::default()
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

#[test]
fn stock_snapshot_load_clamps_only_legacy_faith_outside_native_limits() {
    let mut sim = simulator(GameSpeed::Standard);
    let ids = sim.game.players.ids().take(2).collect::<Vec<_>>();
    sim.game.players.get_mut(ids[0]).unwrap().faith = i32::MAX.into();
    sim.game.players.get_mut(ids[1]).unwrap().faith = i32::MIN.into();
    let snapshot = sim.snapshot_json().unwrap();
    let sim = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
    assert_eq!(
        sim.game.players.get(ids[0]).unwrap().faith.raw_q8(),
        i64::from(i32::MAX)
    );
    assert_eq!(
        sim.game.players.get(ids[1]).unwrap().faith.raw_q8(),
        i64::from(i32::MIN)
    );
}
