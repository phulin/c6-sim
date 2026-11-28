use c6_sim::{
    engine::Simulator,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;
fn sim() -> Simulator {
    let r = Arc::new(Ruleset::stock());
    let g = new_game(
        &r,
        GameConfig {
            width: 20,
            height: 14,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    Simulator::new(r, g).unwrap()
}
#[test]
fn identity_and_domain_state_are_checked_at_constructor_boundary() {
    let s = sim();
    let mut game = s.game.clone();
    let id = game.active_player;
    game.players.get_mut(id).unwrap().leader = Some(c6_sim::model::LeaderKind::Trajan);
    assert!(Simulator::new(s.rules.clone(), game).is_err());
    let mut game = s.game.clone();
    game.systems
        .tactics
        .city_attacks
        .insert(c6_sim::ids::CityId(u32::MAX));
    assert!(Simulator::new(s.rules.clone(), game).is_err());
}
