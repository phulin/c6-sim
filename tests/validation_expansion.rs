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
fn identity_schema_and_domain_state_are_checked_at_snapshot_boundary() {
    let s = sim();
    let original = s.snapshot_json().unwrap();
    for mutate in [0, 2] {
        let mut value: serde_json::Value = serde_json::from_str(&original).unwrap();
        match mutate {
            0 => value["game"]["schema_version"] = 1.into(),
            _ => value["version"] = 1.into(),
        };
        let text = serde_json::to_string(&value).unwrap();
        assert!(Simulator::from_snapshot_json(s.rules.clone(), &text).is_err());
    }
    let mut game = s.game.clone();
    let id = game.active_player;
    game.players.get_mut(id).unwrap().leader = "unregistered".into();
    assert!(Simulator::new(s.rules.clone(), game).is_err());
    let mut game = s.game.clone();
    game.systems
        .tactics
        .city_attacks
        .insert(c6_sim::ids::CityId(u32::MAX));
    assert!(Simulator::new(s.rules.clone(), game).is_err());
}
