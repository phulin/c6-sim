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
        let observation = observe(&sim.rules, &sim.game, actor).unwrap();
        assert_eq!(sim.snapshot_json().unwrap(), before, "queries mutate state");
        for command in &decision.legal_commands {
            if decision.action_space.availability(command)
                == Some(&c6_sim::action_space::Availability::Known)
            {
                sim.validate(actor, command)
                    .unwrap_or_else(|e| panic!("Known action {command:?} rejects: {e}"));
            }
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
fn overlapping_capture_dispositions_resolve_in_order_after_resume() {
    use c6_sim::{
        Command,
        engine::Obligation,
        ids::PlayerId,
        rng::Rng,
        systems::{CaptureDisposition, PendingCapture, SystemCommand},
        tactics,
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
    let opponent = PlayerId(1);
    let founding = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
        .unwrap();
    let Command::FoundCity { settler, .. } = founding else {
        unreachable!();
    };
    let captured_unit = sim.game.units.get(settler).unwrap().clone();
    let foreign_civilian = sim
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == opponent && unit.kind == captured_unit.kind)
        .unwrap()
        .0;
    sim.execute(actor, founding).unwrap();
    let player = sim.game.players.get(actor).unwrap();
    let city = player.cities[0];
    let warrior = player.units[0];
    let civilian = sim.game.units.insert(captured_unit);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .units
        .push(civilian);
    let tactics = &mut sim.game.systems.tactics;
    for (unit, original_owner) in [(civilian, opponent), (foreign_civilian, actor)] {
        tactics.civilian_origins.insert(unit, original_owner);
        tactics.liberation.insert(unit, original_owner);
    }
    sim.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor: actor,
            previous_owner: opponent,
        },
    );
    let before = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(rules, &before).unwrap();
    let rng = resumed.game.rng.clone();
    let keep = Command::System(SystemCommand::ResolveCapturedCity {
        city,
        disposition: CaptureDisposition::Keep,
    });
    let raze = Command::System(SystemCommand::ResolveCapturedCity {
        city,
        disposition: CaptureDisposition::Raze,
    });
    let resolve_civilian = |unit| {
        Command::System(SystemCommand::Tactics(tactics::Command::ResolveCivilian {
            unit,
            liberate: false,
        }))
    };
    let retain = resolve_civilian(civilian);
    let foreign = resolve_civilian(foreign_civilian);
    let skip = Command::SkipUnit { unit: warrior };
    let reject = |sim: &mut Simulator, command: &Command| {
        let snapshot = sim.snapshot_json().unwrap();
        assert!(sim.validate(actor, command).is_err(), "{command:?}");
        assert!(sim.execute(actor, command.clone()).is_err(), "{command:?}");
        assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    };

    let decision = resumed.decision();
    assert!(decision.mandatory.contains(&Obligation::CapturedCity(city)));
    assert!(decision.mandatory.contains(&Obligation::Civilian(civilian)));
    assert!(decision.is_required_command(&keep));
    assert!(decision.action_space.contains(&keep));
    assert_eq!(decision.legal_commands, vec![keep.clone()]);
    assert_eq!(
        decision.action_space.sample(&mut Rng::new(1)),
        Some(keep.clone())
    );
    for command in [&retain, &raze, &skip, &Command::EndTurn] {
        assert!(!decision.action_space.contains(command));
        reject(&mut resumed, command);
    }
    resumed.validate(actor, &keep).unwrap();
    resumed.execute(actor, keep.clone()).unwrap();
    assert!(resumed.game.systems.pending_captures.is_empty());
    assert!(resumed.game.cities.contains(city));

    let decision = resumed.decision();
    assert!(decision.action_space.contains(&retain));
    assert!(decision.legal_commands.contains(&retain));
    assert!(decision.legal_commands.iter().all(|command| matches!(command,
        Command::System(SystemCommand::Tactics(tactics::Command::ResolveCivilian { unit, .. }))
        if *unit == civilian
    )));
    for command in [&foreign, &keep, &skip, &Command::EndTurn] {
        assert!(!decision.action_space.contains(command));
        reject(&mut resumed, command);
    }
    resumed.validate(actor, &retain).unwrap();
    resumed.execute(actor, retain).unwrap();
    assert!(!tactics::unit_pending(&resumed.game, civilian));
    assert!(tactics::unit_pending(&resumed.game, foreign_civilian));
    assert_eq!(resumed.game.active_player, actor);
    assert_eq!(resumed.game.rng, rng);
    validate_game(&resumed.rules, &resumed.game).unwrap();

    let decision = resumed.decision();
    assert!(decision.mandatory.contains(&Obligation::Research));
    assert!(decision.action_space.contains(&skip));
    resumed.validate(actor, &skip).unwrap();
    reject(&mut resumed, &Command::EndTurn);
}

#[test]
fn npc_policy_resolves_its_pending_civilian_disposition() {
    use c6_sim::{
        Command,
        engine::{Obligation, transfer_unit},
        ids::PlayerId,
        model::PlayerKind,
        policy::NpcPolicy,
        rules::UnitClass,
        systems::SystemCommand,
        tactics,
    };
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let actor = game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::CityState)
        .unwrap()
        .0;
    let civilian = game
        .units
        .iter()
        .find(|(_, unit)| {
            unit.owner == PlayerId(1) && rules.units[unit.kind.as_str()].class == UnitClass::Civilian
        })
        .unwrap()
        .0;
    let original_owner = PlayerId(0);
    transfer_unit(&rules, &mut game, civilian, actor).unwrap();
    game.systems
        .tactics
        .civilian_origins
        .insert(civilian, original_owner);
    game.systems
        .tactics
        .liberation
        .insert(civilian, original_owner);
    game.active_player = actor;
    let mut sim = Simulator::new(rules, game).unwrap();
    let frame = sim.decision_frame().unwrap();
    assert_eq!(frame.obligations(), &[Obligation::Civilian(civilian)]);
    assert!(!frame.action_space().contains(&Command::EndTurn));
    assert!(sim.validate(actor, &Command::EndTurn).is_err());
    let choice = NpcPolicy::new(3).choose_frame(&frame).unwrap();
    assert!(matches!(choice,
        Command::System(SystemCommand::Tactics(tactics::Command::ResolveCivilian { unit, .. }))
        if unit == civilian
    ));
    let rng = sim.game.rng.clone();
    sim.execute(actor, choice).unwrap();
    assert!(!tactics::unit_pending(&sim.game, civilian));
    assert!(sim.decision().action_space.contains(&Command::EndTurn));
    assert_eq!(sim.game.rng, rng);
    validate_game(&sim.rules, &sim.game).unwrap();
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
    let view = observe(&sim.rules, &sim.game, observer).unwrap();
    let foreign = &view.cities.iter().find(|(id, _)| *id == city).unwrap().1;
    assert!(foreign.owned.is_none());
    let serialized = serde_json::to_value(foreign).unwrap();
    assert!(serialized.get("production").is_none());
    assert!(serialized.get("religious_pressure").is_none());
    let own = observe(&sim.rules, &sim.game, actor).unwrap();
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

#[test]
fn structured_policy_sampling_preserves_all_game_streams() {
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
    let sim = Simulator::new(rules, game).unwrap();
    let before = sim.game.rng.clone();
    let decision = sim.decision();
    let view =
        c6_sim::visibility::observe_with_rules(&sim.rules, &sim.game, decision.player).unwrap();
    let mut first = RandomPolicy::new(9281);
    let mut second = RandomPolicy::new(9281);
    for _ in 0..8 {
        let chosen = first.choose(&view, &decision);
        assert_eq!(chosen, second.choose(&view, &decision));
        assert!(
            chosen
                .as_ref()
                .is_some_and(|command| decision.action_space.contains(command))
        );
    }
    assert_eq!(sim.game.rng, before);
}

#[test]
fn hidden_obstruction_is_an_accepted_stopped_order_not_a_legal_list_probe() {
    use c6_sim::{Command, engine::MovementResult, model::Terrain};
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = game.active_player;
    let (unit, from) = game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == "warrior")
        .map(|(id, u)| (id, u.plot))
        .unwrap();
    let to = game
        .board
        .neighbors(from)
        .into_iter()
        .find(|p| {
            game.board.get(*p).is_some_and(|t| {
                matches!(t.terrain, Terrain::Grassland | Terrain::Plains) && t.city.is_none()
            }) && !game.units.iter().any(|(_, u)| u.plot == *p)
                && c6_sim::geography::natural_wonder_at(&game, *p).is_none()
        })
        .unwrap();
    let player = game.players.get_mut(actor).unwrap();
    player.visible.remove(&to);
    player.discovered.remove(&to);
    player.known_plots.remove(&to);
    player
        .known_cliff_edges
        .retain(|&(a, b), _| a != to && b != to);
    let free = Simulator::new(rules.clone(), game.clone()).unwrap();
    let enemy = game
        .units
        .iter()
        .find(|(_, u)| u.owner != actor && u.kind == "warrior")
        .map(|(id, _)| id)
        .unwrap();
    game.units.get_mut(enemy).unwrap().plot = to;
    let mut blocked = Simulator::new(rules, game).unwrap();
    let command = Command::MoveUnit { unit, to };
    assert_eq!(
        serde_json::to_string(&free.decision().action_space).unwrap(),
        serde_json::to_string(&blocked.decision().action_space).unwrap()
    );
    assert!(blocked.decision().action_space.contains(&command));
    blocked.validate(actor, &command).unwrap();
    let rng = blocked.game.rng.clone();
    let report = blocked.execute(actor, command).unwrap();
    assert_eq!(report.movement.unwrap().result, MovementResult::Stopped);
    assert_eq!(blocked.game.units.get(unit).unwrap().plot, from);
    assert_eq!(
        blocked.game.units.get(unit).unwrap().movement,
        c6_sim::MovementPoints::from_whole(0)
    );
    assert!(
        blocked
            .game
            .players
            .get(actor)
            .unwrap()
            .discovered
            .contains(&to)
    );
    assert_eq!(blocked.game.rng, rng);
    validate_game(&blocked.rules, &blocked.game).unwrap();
}
