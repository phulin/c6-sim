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

#[test]
fn capture_disposition_is_a_persisted_external_decision() {
    use c6_sim::{
        Command,
        engine::Obligation,
        ids::PlayerId,
        systems::{CaptureDisposition, PendingCapture, SystemCommand},
    };
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let actor = sim.game.active_player;
    let founding = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, founding).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    sim.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor: actor,
            previous_owner: PlayerId(1),
        },
    );
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.decision()
            .mandatory
            .contains(&Obligation::CapturedCity(city))
    );
    assert!(
        sim.execute(
            actor,
            Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Raze
            })
        )
        .is_err()
    );
    assert_eq!(
        before,
        sim.snapshot_json().unwrap(),
        "original capital raze must reject atomically"
    );
    let mut resumed = Simulator::from_snapshot_json(rules, &before).unwrap();
    let keep = Command::System(SystemCommand::ResolveCapturedCity {
        city,
        disposition: CaptureDisposition::Keep,
    });
    assert!(resumed.decision().is_required_command(&keep));
    resumed.execute(actor, keep).unwrap();
    assert!(resumed.game.systems.pending_captures.is_empty());
    assert!(resumed.game.cities.contains(city));
}

#[test]
fn foreign_views_do_not_fabricate_private_gameplay_fields() {
    use c6_sim::{Command, ids::PlayerId};
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let founding = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, founding).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let plot = sim.game.cities.get(city).unwrap().plot;
    let observer = PlayerId(1);
    sim.game
        .players
        .get_mut(observer)
        .unwrap()
        .visible
        .insert(plot);
    let view = observe(&sim.game, observer).unwrap();
    let foreign = &view.cities.iter().find(|(id, _)| *id == city).unwrap().1;
    assert!(foreign.owned.is_none());
    let serialized = serde_json::to_value(foreign).unwrap();
    assert!(serialized.get("production").is_none());
    assert!(serialized.get("religious_pressure").is_none());
    let own = observe(&sim.game, actor).unwrap();
    assert!(
        own.cities
            .iter()
            .find(|(id, _)| *id == city)
            .unwrap()
            .1
            .owned
            .is_some()
    );
    assert!(sim.game.flow.pending_events.is_empty());
    assert_eq!(
        sim.game.flow.phase,
        c6_sim::engine::ResolutionPhase::Decisions
    );
}
