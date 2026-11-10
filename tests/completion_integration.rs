//! Cross-domain execution checks; these establish simulator consistency, not game parity.
use c6_sim::{
    Simulator,
    model::Phase,
    policy::{Policy, RandomPolicy},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    validation::validate_game,
    visibility::observe,
};
use std::sync::Arc;

#[test]
fn external_decisions_remain_pure_and_execution_snapshots_stay_valid() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            seed: 472,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let mut policy = RandomPolicy::with_budget(8721, 6);
    let mut executed = 0;
    while sim.game.turn < 12 && sim.game.phase != Phase::Finished {
        assert!(
            executed < 1500,
            "external policy failed to advance the round"
        );
        let actor = sim.game.active_player;
        let before = sim.snapshot_json().unwrap();
        let decision = sim.decision();
        let observation = observe(&sim.game, actor).unwrap();
        assert_eq!(sim.snapshot_json().unwrap(), before, "queries mutate state");
        for command in &decision.legal_commands {
            sim.validate(actor, command).expect("legal command rejects");
        }
        let command = policy
            .choose(&observation, &decision)
            .expect("decision deadlock");
        sim.execute(actor, command.clone())
            .unwrap_or_else(|e| panic!("validated {command:?} failed: {e}"));
        validate_game(&rules, &sim.game).unwrap_or_else(|e| panic!("after {command:?}: {e}"));
        if executed % 19 == 0 {
            let snapshot = sim.snapshot_json().unwrap();
            let resumed = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
            assert_eq!(resumed.snapshot_json().unwrap(), snapshot);
            assert_eq!(
                serde_json::to_string(&sim.decision()).unwrap(),
                serde_json::to_string(&resumed.decision()).unwrap(),
                "snapshot loses pending decisions"
            );
        }
        executed += 1;
    }
    assert!(
        executed > 40,
        "integration fixture must exercise multiple activations"
    );
}
