//! Cross-domain execution checks; these establish simulator consistency, not game parity.
use c6_sim::action_space::resolves;
use c6_sim::{
    Simulator,
    model::Phase,
    policy::{Policy, RandomPolicy},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    validation::validate_game,
    visibility::refresh_visibility,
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
        let before = serde_json::to_vec(&sim.game).unwrap();
        let view = sim.player_view().unwrap();
        let actor = view.player();
        let actions = view.action_space().unwrap();
        let commands = actions.representative_commands();
        assert_eq!(
            serde_json::to_vec(&sim.game).unwrap(),
            before,
            "queries mutate state"
        );
        for command in &commands {
            if actions.availability(command) == Some(&c6_sim::action_space::Availability::Known) {
                sim.validate(actor, command)
                    .unwrap_or_else(|e| panic!("Known action {command:?} rejects: {e}"));
            }
        }
        let command = policy
            .choose_view(&view)
            .unwrap()
            .expect("decision deadlock");
        sim.execute(actor, command.clone())
            .unwrap_or_else(|e| panic!("validated {command:?} failed: {e}"));
        validate_game(&rules, &sim.game).unwrap_or_else(|e| panic!("after {command:?}: {e}"));
        if executed % 19 == 0 {
            let snapshot = sim.snapshot_json().unwrap();
            let resumed = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
            assert_eq!(resumed.snapshot_json().unwrap(), snapshot);
            if sim.game.phase == Phase::Finished {
                use c6_sim::engine::Error;
                assert!(matches!(sim.player_view(), Err(Error::GameOver)));
                assert!(matches!(resumed.player_view(), Err(Error::GameOver)));
            } else {
                let live = sim.player_view().unwrap();
                let restored = resumed.player_view().unwrap();
                assert_eq!(live.player(), restored.player());
                assert_eq!(live.turn(), restored.turn());
                assert_eq!(live.obligations(), restored.obligations());
                let live_actions = live.action_space().unwrap();
                let restored_actions = restored.action_space().unwrap();
                assert_eq!(
                    serde_json::to_string(&live_actions).unwrap(),
                    serde_json::to_string(&restored_actions).unwrap(),
                    "snapshot changes available actions"
                );
                assert_eq!(
                    live_actions.representative_commands(),
                    restored_actions.representative_commands(),
                    "snapshot changes representative commands or their order"
                );
            }
        }
        executed += 1;
    }
    assert!(
        executed > 40,
        "integration fixture must exercise multiple activations"
    );
}

#[test]
fn city_capture_disposition_still_blocks_end_turn_after_resume() {
    use c6_sim::{
        Command,
        engine::Obligation,
        ids::PlayerId,
        rng::Rng,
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
    let opponent = PlayerId(1);
    let founding = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, founding).unwrap();
    let player = sim.game.players.get(actor).unwrap();
    let city = player.cities[0];
    let warrior = player.units[0];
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
    let skip = Command::SkipUnit { unit: warrior };
    let reject = |sim: &mut Simulator, command: &Command| {
        let snapshot = sim.snapshot_json().unwrap();
        assert!(sim.validate(actor, command).is_err(), "{command:?}");
        assert!(sim.execute(actor, command.clone()).is_err(), "{command:?}");
        assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    };

    let view = resumed.player_view().unwrap();
    assert!(view.obligations().contains(&Obligation::CapturedCity(city)));
    assert!(view.obligations().iter().any(|need| resolves(need, &keep)));
    let actions = view.action_space().unwrap();
    assert!(actions.contains(&keep));
    assert!(actions.contains(&skip));
    resumed.validate(actor, &skip).unwrap();
    assert_eq!(actions.sample(&mut Rng::new(1)), Some(keep.clone()));
    for command in [&raze, &Command::EndTurn] {
        assert!(!actions.contains(command));
        reject(&mut resumed, command);
    }
    resumed.validate(actor, &keep).unwrap();
    resumed.execute(actor, keep.clone()).unwrap();
    assert!(resumed.game.systems.pending_captures.is_empty());
    assert!(resumed.game.cities.contains(city));

    assert_eq!(resumed.game.active_player, actor);
    assert_eq!(resumed.game.rng, rng);
    validate_game(&resumed.rules, &resumed.game).unwrap();

    let view = resumed.player_view().unwrap();
    assert!(view.obligations().contains(&Obligation::Research));
    assert!(view.action_space().unwrap().contains(&skip));
    resumed.validate(actor, &skip).unwrap();
    reject(&mut resumed, &Command::EndTurn);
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
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, founding).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let plot = sim.game.cities.get(city).unwrap().plot;
    let observer = PlayerId(1);
    let scout = sim.game.players.get(observer).unwrap().units[0];
    let approach = sim.game.board.neighbors(plot)[0];
    sim.game.units.get_mut(scout).unwrap().plot = approach;
    refresh_visibility(&sim.rules, &mut sim.game);

    let own = sim.player_view().unwrap();
    assert_eq!(own.owned_city(city).unwrap().plot, plot);
    sim.game.active_player = observer;
    let view = sim.player_view().unwrap();
    assert!(view.owned_city(city).is_none());
    assert!(view.city_economy_state(city).is_none());
    let foreign = view
        .entity_knowledge()
        .unwrap()
        .cities
        .current(city)
        .unwrap();
    assert_eq!(foreign.plot, plot);
    assert_eq!(foreign.owner, actor);
    let serialized = serde_json::to_value(foreign).unwrap();
    assert!(serialized.get("production").is_none());
    assert!(serialized.get("religious_pressure").is_none());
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
    let view = sim.player_view().unwrap();
    let mut first = RandomPolicy::new(9281);
    let mut second = RandomPolicy::new(9281);
    for _ in 0..8 {
        let chosen = first.choose_view(&view).unwrap();
        assert_eq!(chosen, second.choose_view(&view).unwrap());
        assert!(
            chosen
                .as_ref()
                .is_some_and(|command| view.allows(command).unwrap())
        );
    }
    assert_eq!(sim.game.rng, before);
}

#[test]
fn hidden_obstruction_is_an_accepted_stopped_order_not_a_legal_list_probe() {
    use c6_sim::{
        Command,
        engine::MovementResult,
        hex::Board,
        ids::{PlotId, RiverId},
        model::Plot,
    };
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = game.active_player;
    let unit = game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == "warrior")
        .map(|(id, _)| id)
        .unwrap();
    let (enemy, rival) = game
        .units
        .iter()
        .find(|(_, u)| u.owner != actor && u.kind == "warrior")
        .map(|(id, u)| (id, u.owner))
        .unwrap();
    let [settler_start, from, to, rival_start] = [24, 26, 27, 34].map(PlotId);
    game.board = Board::new(12, 5, false, Plot::default());
    game.systems = Default::default();
    for (id, placed) in game.units.iter_mut() {
        placed.plot = if id == unit {
            from
        } else if placed.owner == actor {
            settler_start
        } else {
            rival_start
        };
    }
    for (_, player) in game.players.iter_mut() {
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
    }
    game.players.get_mut(actor).unwrap().met.insert(rival);
    game.players.get_mut(rival).unwrap().met.insert(actor);

    // Both Settlers start outside sight of the river banks.
    // The rival Warrior sees the shared bank at Plot 29 from the obstruction.
    let rivers = [RiverId(1), RiverId(2)];
    assert!(game.board.set_river_id(PlotId(29), PlotId(30), rivers[0]));
    assert!(game.board.set_river_id(PlotId(29), PlotId(41), rivers[1]));
    refresh_visibility(&rules, &mut game);
    assert!(game.systems.geography.river_names.is_empty());
    // Supply an observation from before the adjacent destination came into sight.
    let player = game.players.get_mut(actor).unwrap();
    player.visible.remove(&to);
    player.discovered.remove(&to);
    player.known_plots.remove(&to);
    player
        .known_cliff_edges
        .retain(|&(a, b), _| a != to && b != to);
    let free = Simulator::new(rules.clone(), game.clone()).unwrap();
    game.units.get_mut(enemy).unwrap().plot = to;
    let mut blocked = Simulator::new(rules, game).unwrap();
    let command = Command::MoveUnit { unit, to };
    assert_eq!(
        serde_json::to_string(&free.player_view().unwrap().action_space().unwrap()).unwrap(),
        serde_json::to_string(&blocked.player_view().unwrap().action_space().unwrap()).unwrap()
    );
    assert!(
        blocked
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command)
    );
    blocked.validate(actor, &command).unwrap();
    let mut revealed = Simulator::new(blocked.rules.clone(), blocked.game.clone()).unwrap();
    refresh_visibility(&revealed.rules, &mut revealed.game);
    assert!(revealed.player_view().unwrap().is_visible(to));
    let before = revealed.snapshot_json().unwrap();
    assert!(revealed.validate(actor, &command).is_err());
    assert!(revealed.execute(actor, command.clone()).is_err());
    assert_eq!(revealed.snapshot_json().unwrap(), before);

    let mut expected_rng = blocked.game.rng.clone();
    for _ in rivers {
        expected_rng.gameplay.next_u64();
    }
    let allowance = blocked.game.units.get(unit).unwrap().movement;
    let report = blocked.execute(actor, command).unwrap();
    let movement = report.movement.unwrap();
    assert_eq!(movement.result, MovementResult::Stopped);
    assert_eq!(movement.remaining, Some(allowance));
    assert_eq!(blocked.game.units.get(unit).unwrap().plot, from);
    assert_eq!(blocked.game.units.get(unit).unwrap().movement, allowance);
    assert!(
        blocked
            .game
            .players
            .get(actor)
            .unwrap()
            .discovered
            .contains(&to)
    );
    let names = &blocked.game.systems.geography.river_names;
    assert_eq!(names.len(), rivers.len());
    for river in rivers {
        assert_eq!(names[&river].discoverer, rival);
    }
    assert_eq!(blocked.game.rng, expected_rng);
    validate_game(&blocked.rules, &blocked.game).unwrap();
}
