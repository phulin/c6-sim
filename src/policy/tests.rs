use crate::model::UnitKind;
use super::{
    Activation, RandomPolicy, StockPolicy, execute_policy_decision,
    run_self_play_with_action_budget,
};
use crate::{
    engine::{Command, Currency, Error, Simulator},
    ids::PlayerId,
    model::{Phase, PlayerKind, Production, Victory, VictoryKind},
    rng::Rng,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

#[test]
fn player_view_checks_the_current_actor_and_finished_game() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let turn = sim.game.turn;

    let view = sim.player_view().unwrap();
    assert_eq!((view.player(), view.turn()), (actor, turn));
    sim.game.active_player = PlayerId(u32::MAX);
    assert!(matches!(
        sim.player_view(),
        Err(Error::Invalid(reason)) if reason == "unknown player"
    ));
    sim.game.phase = Phase::Finished;
    assert!(matches!(sim.player_view(), Err(Error::GameOver)));

    sim.game.phase = Phase::Decisions;
    sim.game.active_player = actor;
    sim.game.world.winner = Some(Victory {
        player: actor,
        kind: VictoryKind::Score,
        turn,
    });
    assert!(matches!(sim.player_view(), Err(Error::GameOver)));
    assert!(matches!(
        sim.decision_session().player_view(),
        Err(Error::GameOver)
    ));
}

#[test]
fn live_stock_choices_replay_self_play() {
    const BUDGET: u64 = 128;
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            seed: 42,
            major_players: 2,
            city_states: 1,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut manual = Simulator::new(Arc::clone(&rules), game).unwrap();
    let mut replay =
        Simulator::from_snapshot_json(rules, &manual.snapshot_json().unwrap()).unwrap();
    let mut session = manual.decision_session();
    let mut policies = None;
    let (mut saw_major, mut saw_npc, mut saw_obligation, mut saw_optional_major) =
        (false, false, false, false);
    for step in 0..BUDGET {
        let view = session.player_view().unwrap();
        let boundary = (view.turn(), view.player());
        let kind = view.kind();
        let is_major = kind == PlayerKind::Major;
        saw_major |= is_major;
        saw_npc |= !is_major;
        saw_obligation |= !view.obligations().is_empty();
        saw_optional_major |= is_major && view.obligations().is_empty();

        if policies
            .as_ref()
            .is_none_or(|(previous, _)| *previous != boundary)
        {
            let seed = session.next_policy_seed();
            policies = Some((boundary, StockPolicy::new(kind, seed)));
        }

        let before_choice = session.game().rng.clone();
        let view = session.player_view().unwrap();
        let command = policies
            .as_mut()
            .unwrap()
            .1
            .choose_view(&view)
            .unwrap()
            .unwrap();
        assert!(
            view.allows(&command).unwrap(),
            "decision {step}: {command:?}"
        );
        assert!(
            view.action_space().unwrap().contains(&command),
            "decision {step}: {command:?}"
        );
        assert_eq!(session.game().rng, before_choice);
        session.execute(boundary.1, command).unwrap();
    }
    drop(session);

    assert!(saw_major && saw_npc && saw_obligation && saw_optional_major);
    let summary = run_self_play_with_action_budget(&mut replay, BUDGET).unwrap();
    assert_eq!(summary.actions, BUDGET);
    assert_eq!(manual.game.rng, replay.game.rng);
    assert_eq!(
        manual.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn self_play_recovers_only_the_stock_unit_deployment_rejection() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let mut policy = RandomPolicy::new(17);
    let city = loop {
        let view = sim.player_view().unwrap();
        if let Some((id, _)) = view.owned_cities().next() {
            break id;
        }
        let command = policy.choose_stock_view(&view).unwrap().unwrap();
        sim.execute(actor, command).unwrap();
    };
    let center = sim.game.cities.get(city).unwrap().plot;
    let (warrior, _) = sim
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == actor && unit.kind == UnitKind::Warrior)
        .unwrap();
    sim.game.units.get_mut(warrior).unwrap().plot = center;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(100_000);

    let purchase = Command::Purchase {
        city,
        item: Production::Unit(UnitKind::Scout.into()),
        currency: Currency::Gold,
    };
    assert_eq!(
        sim.validate(actor, &purchase),
        Err(Error::Invalid("no room for purchased unit".into()))
    );
    let mut session = sim.decision_session();
    let mut activation = Activation::new(1);
    let before = serde_json::to_value(session.game()).unwrap();
    assert_eq!(
        execute_policy_decision(&mut session, actor, purchase.clone(), &mut activation),
        Ok(false)
    );
    assert_eq!(serde_json::to_value(session.game()).unwrap(), before);
    assert_eq!(
        execute_policy_decision(&mut session, PlayerId(u32::MAX), purchase, &mut activation),
        Err(Error::WrongPlayer)
    );
}

#[test]
fn stock_founding_draws_once_and_budget_end_turn_draws_nothing() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let mut session = sim.decision_session();
    let mut required = RandomPolicy::new(17);
    for _ in 0..8 {
        let view = session.player_view().unwrap();
        if view.obligations().is_empty() {
            break;
        }
        let player = view.player();
        let command = required.choose_stock_view(&view).unwrap().unwrap();
        session.execute(player, command).unwrap();
    }

    let view = session.player_view().unwrap();
    assert!(view.obligations().is_empty());
    let founders: Vec<_> = view.founding_options().collect();
    assert_eq!(founders.len(), 1);
    let founder = &founders[0];
    let actions = view.action_space().unwrap();
    for (name, allowed) in [
        (" ".into(), false),
        ("é".repeat(65), false),
        ("é".repeat(64), true),
    ] {
        let command = Command::FoundCity {
            settler: founder.settler,
            name,
        };
        assert_eq!(view.allows(&command).unwrap(), allowed);
        assert_eq!(actions.contains(&command), allowed);
    }

    let seed = 42;
    let mut expected_rng = Rng::new(seed);
    expected_rng.below(1).unwrap();
    let mut policy = RandomPolicy::with_budget(seed, 1);
    let expected = Command::FoundCity {
        settler: founder.settler,
        name: founder.suggested_name.clone(),
    };
    assert_eq!(policy.choose_stock_view(&view).unwrap(), Some(expected));
    assert_eq!(policy.rng, expected_rng);
    assert_eq!(policy.activation.count, 1);
    assert_eq!(
        policy.choose_stock_view(&view).unwrap(),
        Some(Command::EndTurn)
    );
    assert_eq!(policy.rng, expected_rng);
    assert_eq!(policy.activation.count, 1);
}
