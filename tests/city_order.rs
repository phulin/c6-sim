use c6_sim::model::ResourceKind;
use c6_sim::{
    Simulator,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

fn fixture() -> Simulator {
    let mut rules = Ruleset::stock();
    rules
        .resources
        .get_mut(ResourceKind::Diamonds)
        .unwrap()
        .amenity_cities = 1;
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            natural_wonder_pool: Some(vec![]),
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    Simulator::new(Arc::new(rules), game).unwrap()
}

#[test]
fn snapshots_reject_missing_duplicate_or_out_of_range_city_slots() {
    let sim = fixture();
    let snapshot: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    for invalid_slots in [None, Some(vec![0, 0]), Some(vec![1])] {
        let mut corrupted = snapshot.clone();
        let player = &mut corrupted["game"]["players"]["slots"][0];
        if let Some(slots) = invalid_slots {
            player["free_city_slots"] = serde_json::json!(slots);
        } else {
            player.as_object_mut().unwrap().remove("free_city_slots");
        }
        assert!(Simulator::from_snapshot_json(sim.rules.clone(), &corrupted.to_string()).is_err());
    }
}
