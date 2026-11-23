use c6_sim::{
    Simulator,
    engine::{Command, Error, Report},
    ids::{PlayerId, UnitId},
    model::{Phase, PlayerKind, Production, Victory, VictoryConditions, VictoryKind},
    modifier::{Operation, RecipientKind, Rule, Value},
    rules::{Ruleset, WonderDef},
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);
const EXTINCTION: &str = "Game finished without a winner: no surviving major civilizations";

fn simulator(rules: Ruleset, majors: u32, city_states: u32) -> Simulator {
    let rules = Arc::new(rules);
    let game = new_game(
        &rules,
        GameConfig {
            major_players: majors,
            city_states,
            barbarians: false,
            tribal_villages: false,
            // With Score Victory disabled, going into round two would end the game.
            turn_limit: 1,
            victory_conditions: VictoryConditions::from_enabled([VictoryKind::Science]),
            ..Default::default()
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn cityless_major(majors: u32, city_states: u32, kind: &str, upkeep: i32) -> (Simulator, UnitId) {
    let mut rules = Ruleset::stock();
    rules.units.get_mut(kind).unwrap().maintenance = upkeep;
    let mut sim = simulator(rules, majors, city_states);
    let units = sim.game.players.get(ACTOR).unwrap().units.clone();
    let retained = units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == kind)
        .unwrap();
    for unit in units.into_iter().filter(|&id| id != retained) {
        sim.game.units.remove(unit).unwrap();
    }
    sim.game.players.get_mut(ACTOR).unwrap().units = vec![retained];
    (sim, retained)
}

fn select_research(sim: &mut Simulator) {
    sim.execute(
        ACTOR,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.execute(
        ACTOR,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
}

fn end_turn_with_unfunded_upkeep(sim: &mut Simulator) -> Report {
    sim.game.world.turn_limit = 3;
    select_research(sim);
    sim.game.players.get_mut(ACTOR).unwrap().gold.set_cents(0);
    let report = sim.execute(ACTOR, Command::EndTurn).unwrap();
    if report.round > 1 {
        return report;
    }
    let incoming = sim.game.active_player;
    if sim.game.players.get(incoming).unwrap().kind == PlayerKind::Major {
        for command in [
            Command::ChooseResearch {
                technology: "pottery".into(),
            },
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
            },
        ] {
            sim.execute(incoming, command).unwrap();
        }
    }
    sim.execute(incoming, Command::EndTurn).unwrap()
}

fn assert_extinction(sim: &Simulator, report: &Report, round: u32, loss_event: &str) {
    assert_eq!(sim.game.phase, Phase::Finished);
    assert!(sim.game.world.winner.is_none());
    assert_eq!(sim.game.active_player, ACTOR);
    assert!(!sim.game.players.get(ACTOR).unwrap().alive);
    assert_eq!(report.next_player, None);
    assert_eq!(report.round, round);
    assert!(report.events.iter().any(|event| event == loss_event));
    assert_eq!(
        report
            .events
            .iter()
            .filter(|event| *event == EXTINCTION)
            .count(),
        1
    );
    assert!(!report.events.iter().any(|event| event.starts_with("Turn ")));

    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
    assert_eq!(restored.game.active_player, ACTOR);
    assert!(matches!(restored.player_view(), Err(Error::GameOver)));
    assert!(matches!(
        restored.execute(ACTOR, Command::EndTurn),
        Err(Error::GameOver)
    ));
}

#[test]
fn disbanding_the_last_settler_retains_the_eliminated_actor() {
    for city_states in [0, 1] {
        let (mut sim, settler) = cityless_major(1, city_states, "settler", 0);
        let report = sim
            .execute(ACTOR, Command::DisbandUnit { unit: settler })
            .unwrap();
        assert_extinction(
            &sim,
            &report,
            1,
            "Player 0 eliminated after disbanding last Settler",
        );
    }
}

#[test]
fn disbanding_a_sole_warrior_keeps_the_stock_civilization_alive() {
    let (mut sim, warrior) = cityless_major(1, 0, "warrior", 0);
    let report = sim
        .execute(ACTOR, Command::DisbandUnit { unit: warrior })
        .unwrap();
    assert!(!sim.game.units.contains(warrior));
    assert!(sim.game.players.get(ACTOR).unwrap().alive);
    assert_eq!(sim.game.phase, Phase::Decisions);
    assert_eq!(report.next_player, Some(ACTOR));
    assert!(!report.events.iter().any(|event| event == EXTINCTION));
}

#[test]
fn bankruptcy_finishes_when_the_last_major_next_activates() {
    for city_states in [0, 1] {
        let (mut sim, settler) = cityless_major(1, city_states, "settler", 1_000);
        let report = end_turn_with_unfunded_upkeep(&mut sim);
        assert!(!sim.game.units.contains(settler));
        assert_extinction(&sim, &report, 2, "Player 0 eliminated after bankruptcy");
    }
}

#[test]
fn incoming_loyalty_extinction_finishes_the_game_before_policy() {
    let mut rules = Ruleset::stock();
    let wonder = "loyalty_fixture";
    rules.wonders.insert(
        wonder.into(),
        WonderDef {
            name: "Loyalty test wonder".into(),
            cost: 1,
            modifier_rules: vec![Rule {
                recipient: RecipientKind::City,
                conditions: vec![],
                operations: vec![Operation::Add(Value::Loyalty(-200))],
            }],
            ..Default::default()
        },
    );
    let mut sim = simulator(rules, 1, 0);
    for unit in sim.game.players.get(ACTOR).unwrap().units.clone() {
        let command = if sim.game.units.get(unit).unwrap().kind == "settler" {
            Command::FoundCity {
                settler: unit,
                name: "Last city".into(),
            }
        } else {
            Command::DisbandUnit { unit }
        };
        sim.execute(ACTOR, command).unwrap();
    }
    let city = sim.game.players.get(ACTOR).unwrap().cities[0];
    let command = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|command| {
            matches!(
                command,
                Command::SetProduction {
                    production: Production::Wonder { kind, .. },
                    ..
                } if kind == wonder
            )
        })
        .unwrap();
    sim.execute(ACTOR, command).unwrap();
    select_research(&mut sim);

    let mut at_limit = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    let report = at_limit.execute(ACTOR, Command::EndTurn).unwrap();
    assert_eq!(report.next_player, None);
    assert_eq!(report.round, 2);
    assert_eq!(at_limit.game.phase, Phase::Finished);
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "Turn limit reached without a winner")
    );
    assert!(!at_limit.game.world.wonders.contains_key(wonder));
    assert_eq!(at_limit.game.cities.get(city).unwrap().owner, ACTOR);
    assert!(!at_limit.game.players.get(ACTOR).unwrap().alive);

    sim.game.world.turn_limit = 3;
    let report = sim.execute(ACTOR, Command::EndTurn).unwrap();
    assert_extinction(
        &sim,
        &report,
        2,
        &format!("City {} rebelled at the loyalty decision boundary", city.0),
    );
}

#[test]
fn bankruptcy_continues_to_the_next_major_when_one_survives() {
    let (mut sim, _) = cityless_major(2, 0, "settler", 1_000);
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .gold
        .set_cents(100_000);
    let report = end_turn_with_unfunded_upkeep(&mut sim);
    assert_eq!(sim.game.phase, Phase::Decisions);
    assert_eq!(report.next_player, Some(PlayerId(1)));
    assert!(!report.events.iter().any(|event| event == EXTINCTION));
    let mut invalid = sim.game.clone();
    invalid.active_player = ACTOR;
    assert!(Simulator::new(sim.rules.clone(), invalid.clone()).is_err());
    invalid.turn = invalid.world.turn_limit;
    invalid.phase = Phase::Finished;
    assert!(Simulator::new(sim.rules.clone(), invalid).is_err());
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn terminal_import_still_checks_the_actor_and_winner() {
    let (mut sim, settler) = cityless_major(1, 1, "settler", 0);
    sim.execute(ACTOR, Command::DisbandUnit { unit: settler })
        .unwrap();

    let import = |game| Simulator::new(sim.rules.clone(), game);
    let mut invalid = sim.game.clone();
    invalid.active_player = PlayerId(u32::MAX);
    assert!(import(invalid).is_err());

    let mut invalid = sim.game.clone();
    let city_state = invalid
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
        .unwrap();
    invalid.active_player = city_state;
    invalid.world.winner = Some(Victory {
        player: city_state,
        kind: VictoryKind::Science,
        turn: invalid.turn,
    });
    assert!(matches!(
        import(invalid),
        Err(Error::Snapshot(message)) if message == "invalid winner player or turn"
    ));
}
