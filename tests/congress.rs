use c6_sim::model::DistrictKind;
#[path = "support/fortified_sites.rs"]
mod fortified_sites;

use c6_sim::{
    action_space::{ActionFamily, Family},
    congress::{self as c, *},
    content::stock_ruleset,
    engine::{Command as EngineCommand, Simulator},
    ids::*,
    model::*,
    player_view::ConstructionMethod,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
};
use std::{collections::BTreeMap, sync::Arc};
fn fixture() -> (Ruleset, Game) {
    fixture_with_speed(GameSpeed::Standard)
}
fn fixture_with_speed(game_speed: GameSpeed) -> (Ruleset, Game) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            game_speed,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.turn = 0;
    g.systems.environment.carbon = Default::default();
    g.world.era = Era::Modern;
    for (_, p) in g.players.iter_mut() {
        p.era = Era::Modern;
        p.diplomatic_favor = 1000;
        p.gold.set_cents(10000);
    }
    for a in 0..3 {
        for b in 0..3 {
            g.players
                .get_mut(PlayerId(a))
                .unwrap()
                .met
                .insert(PlayerId(b));
        }
    }
    (r, g)
}
fn end_free_cities_turn(sim: &mut Simulator) {
    let free_cities = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    sim.execute(free_cities, EngineCommand::EndTurn).unwrap();
}

fn session(g: &mut Game, resolution: Resolution) {
    g.phase = Phase::WorldCongress(VotingSession::Regular);
    g.systems.congress.session = Some(Session {
        opened: g.turn,
        participants: vec![PlayerId(0), PlayerId(1), PlayerId(2)],
        agenda: vec![Agenda {
            resolution,
            ballots: BTreeMap::new(),
        }],
    });
}
fn act(r: &Ruleset, g: &mut Game, actor: u32, cmd: Command) {
    let proposing = matches!(cmd, Command::Emergency(EmergencyCommand::Propose { .. }));
    c::validate(r, g, PlayerId(actor), &cmd).unwrap();
    c::apply(r, g, PlayerId(actor), cmd);
    if proposing {
        g.turn += 1;
        c::on_round(r, g);
        assert!(c::open_voting(r, g, &mut Vec::new()));
    }
}
fn vote(r: &Ruleset, g: &mut Game, actor: u32, side: Side, target: Target, votes: u32) {
    act(
        r,
        g,
        actor,
        Command::Vote {
            agenda: 0,
            side,
            target,
            votes,
        },
    );
}
#[test]
fn explicit_ballots_increasing_cost_refunds_and_outcome_target_tally() {
    let (r, mut g) = fixture();
    session(&mut g, Resolution::DiplomaticVictory);
    assert!(pending_decision(&r, &g, PlayerId(0)).is_some());
    assert_eq!(vote_cost(4), 60);
    assert_eq!(vote_cost(u32::MAX), i64::MAX);
    vote(&r, &mut g, 0, Side::A, Target::Player(PlayerId(0)), 3);
    assert_eq!(g.players.get(PlayerId(0)).unwrap().diplomatic_favor, 970);
    assert!(c::validate(&r, &g, PlayerId(0), &Command::Abstain { agenda: 0 }).is_err());
    vote(&r, &mut g, 1, Side::A, Target::Player(PlayerId(1)), 2);
    vote(&r, &mut g, 2, Side::B, Target::Player(PlayerId(2)), 4);
    assert!(g.systems.congress.session.is_none());
    assert_eq!(
        g.players
            .get(PlayerId(0))
            .unwrap()
            .diplomatic_victory_points,
        3
    );
    assert_eq!(g.players.get(PlayerId(1)).unwrap().diplomatic_favor, 995);
    assert_eq!(g.players.get(PlayerId(2)).unwrap().diplomatic_favor, 1000);
    session(&mut g, Resolution::DiplomaticVictory);
    vote(&r, &mut g, 0, Side::B, Target::Player(PlayerId(0)), 1);
    vote(&r, &mut g, 1, Side::B, Target::Player(PlayerId(0)), 1);
    vote(&r, &mut g, 2, Side::A, Target::Player(PlayerId(2)), 1);
    assert_eq!(
        g.players
            .get(PlayerId(0))
            .unwrap()
            .diplomatic_victory_points,
        2
    );
}
#[test]
fn regular_ballot_price_survives_choice_and_snapshot_round_trips() {
    let actor = PlayerId(0);
    for (speed, cost) in [
        (GameSpeed::Online, 50),
        (GameSpeed::Quick, 67),
        (GameSpeed::Epic, 150),
        (GameSpeed::Marathon, 300),
    ] {
        let (r, mut g) = fixture_with_speed(speed);
        g.turn = 1;
        g.players.get_mut(actor).unwrap().diplomatic_favor = cost;
        session(&mut g, Resolution::DiplomaticVictory);
        let mut sim = Simulator::new(Arc::new(r), g).unwrap();
        let ballot = |votes| {
            EngineCommand::System(SystemCommand::Congress(Command::Vote {
                agenda: 0,
                side: Side::A,
                target: Target::Player(actor),
                votes,
            }))
        };
        let view = sim.player_view().unwrap();
        let family = view
            .congress_options()
            .into_iter()
            .find(|family| matches!(family.choices, ActionFamily::CongressBallot(_)))
            .unwrap();
        let json = serde_json::to_string(&family).unwrap();
        let restored: Family = serde_json::from_str(&json).unwrap();
        let ActionFamily::CongressBallot(options) = &restored.choices else {
            panic!("expected a regular ballot family");
        };
        assert_eq!(options.votes.max, 5);
        assert_eq!(options.price.cost(1), 0);
        assert_eq!(options.price.cost(5), i64::from(cost));
        for (count, accepted) in [(0, false), (1, true), (5, true), (6, false)] {
            assert_eq!(restored.choices.contains(&ballot(count)), accepted);
            assert_eq!(view.allows(&ballot(count)).unwrap(), accepted);
            assert_eq!(sim.validate(actor, &ballot(count)).is_ok(), accepted);
        }
        assert!(sim.execute(actor, ballot(6)).is_err());
        assert_eq!(sim.game.players.get(actor).unwrap().diplomatic_favor, cost);
        sim.execute(actor, ballot(5)).unwrap();
        assert_eq!(sim.game.players.get(actor).unwrap().diplomatic_favor, 0);
        let snapshot = sim.snapshot_json().unwrap();
        let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        let mut invalid = replay.game.clone();
        let saved_ballot = invalid.systems.congress.session.as_mut().unwrap().agenda[0]
            .ballots
            .get_mut(&actor)
            .unwrap()
            .as_mut()
            .unwrap();
        assert_eq!((saved_ballot.cost, saved_ballot.favor_before), (cost, cost));
        saved_ballot.cost -= 1;
        assert!(Simulator::new(sim.rules.clone(), invalid).is_err());
        for state in [&mut sim, &mut replay] {
            vote(
                &state.rules,
                &mut state.game,
                1,
                Side::A,
                Target::Player(PlayerId(1)),
                6,
            );
            vote(
                &state.rules,
                &mut state.game,
                2,
                Side::B,
                Target::Player(PlayerId(2)),
                2,
            );
            assert_eq!(
                state.game.players.get(actor).unwrap().diplomatic_favor,
                cost / 2
            );
            assert_eq!(
                state
                    .game
                    .players
                    .get(PlayerId(2))
                    .unwrap()
                    .diplomatic_favor,
                1000
            );
        }
        assert_eq!(
            sim.snapshot_json().unwrap(),
            replay.snapshot_json().unwrap()
        );
    }
}

#[test]
fn checked_ballots_use_current_favor_and_settle_in_agenda_order() {
    let actor = PlayerId(0);
    let (rules, mut game) = fixture_with_speed(GameSpeed::Quick);
    game.turn = 1;
    game.players.get_mut(actor).unwrap().diplomatic_favor = 6;
    session(&mut game, Resolution::DiplomaticVictory);
    game.systems
        .congress
        .session
        .as_mut()
        .unwrap()
        .agenda
        .push(Agenda {
            resolution: Resolution::MercenaryCompanies,
            ballots: BTreeMap::new(),
        });
    for other in [1, 2] {
        vote(&rules, &mut game, other, Side::A, Target::Player(actor), 1);
        act(
            &rules,
            &mut game,
            other,
            Command::Vote {
                agenda: 1,
                side: Side::A,
                target: Target::Currency("production".into()),
                votes: 1,
            },
        );
    }
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let ballot = |agenda, side, target, votes| Command::Vote {
        agenda,
        side,
        target,
        votes,
    };
    let submit = |sim: &mut Simulator, cmd| {
        sim.execute(actor, EngineCommand::System(SystemCommand::Congress(cmd)))
    };
    let congress_events = |events: Vec<String>| {
        events
            .into_iter()
            .filter(|event| event.starts_with("Congress "))
            .collect::<Vec<_>>()
    };
    let reject = |sim: &mut Simulator, cmd: Command| {
        let before = sim.snapshot_json().unwrap();
        let command = EngineCommand::System(SystemCommand::Congress(cmd.clone()));
        assert!(sim.validate(actor, &command).is_err());
        assert!(sim.execute(actor, command).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);
        let events = c::apply(&sim.rules, &mut sim.game, actor, cmd);
        assert_eq!(events.len(), 1);
        assert!(events[0].starts_with("rejected Congress ballot: "));
        assert_eq!(sim.snapshot_json().unwrap(), before);
    };

    let view = sim.player_view().unwrap();
    assert_eq!(
        view.congress_resolution(0),
        Some(Resolution::DiplomaticVictory)
    );
    assert_eq!(
        view.congress_resolution(1),
        Some(Resolution::MercenaryCompanies)
    );
    assert_eq!(view.congress_resolution(usize::MAX), None);

    reject(&mut sim, Command::Abstain { agenda: usize::MAX });
    reject(&mut sim, ballot(1, Side::B, Target::Player(actor), 2));
    let gold = Target::Currency("gold".into());
    reject(&mut sim, ballot(1, Side::B, gold.clone(), 0));
    let report = submit(&mut sim, ballot(1, Side::B, gold.clone(), 2)).unwrap();
    assert_eq!(congress_events(report.events), ["Congress ballot recorded"]);
    let saved = &sim.game.systems.congress.session.as_ref().unwrap().agenda[1].ballots[&actor];
    assert_eq!(
        *saved,
        Some(Ballot {
            side: Side::B,
            target: gold.clone(),
            votes: 2,
            cost: 6,
            favor_before: 6,
        })
    );
    assert_eq!(sim.game.players.get(actor).unwrap().diplomatic_favor, 0);
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    assert_eq!(
        view.congress_resolution(0),
        Some(Resolution::DiplomaticVictory)
    );
    assert_eq!(view.congress_resolution(1), None);
    reject(&mut sim, Command::Abstain { agenda: 1 });
    reject(&mut sim, ballot(0, Side::A, Target::Player(actor), 2));

    let report = submit(&mut sim, ballot(0, Side::A, Target::Player(actor), 1)).unwrap();
    let congress = &sim.game.systems.congress;
    assert!(congress.session.is_none());
    let view = sim.player_view().unwrap();
    assert_eq!(view.congress_resolution(0), None);
    assert_eq!(view.congress_resolution(1), None);
    assert_eq!(
        congress
            .history
            .iter()
            .map(|e| (e.resolution, e.side, &e.target))
            .collect::<Vec<_>>(),
        [
            (
                Resolution::DiplomaticVictory,
                Side::A,
                &Target::Player(actor)
            ),
            (Resolution::MercenaryCompanies, Side::B, &gold),
        ]
    );
    assert_eq!(
        congress_events(report.events),
        [
            "Congress ballot recorded",
            "Congress enacted DiplomaticVictory A Player(PlayerId(0))",
            "Congress enacted MercenaryCompanies B Currency(\"gold\")",
        ]
    );
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.diplomatic_favor, 0);
    assert_eq!(player.diplomatic_victory_points, 4);
}

#[test]
fn regular_ballots_reuse_opening_targets_while_legacy_sessions_reconstruct_them() {
    let (rules, mut legacy) = fixture();
    session(&mut legacy, Resolution::DiplomaticVictory);
    let mut opened = legacy.clone();
    opened.phase = Phase::Decisions;
    assert!(c::open_voting(&rules, &mut opened, &mut Vec::new()));

    let target_id = PlayerId(2);
    let target = Target::Player(target_id);
    let voter = PlayerId(1);
    let command = Command::Vote {
        agenda: 0,
        side: Side::A,
        target: target.clone(),
        votes: 1,
    };
    for (state, keeps_opening_targets) in [(&mut opened, true), (&mut legacy, false)] {
        vote(&rules, state, 0, Side::A, target.clone(), 1);
        state.players.get_mut(target_id).unwrap().alive = false;

        c::validate_state(&rules, state).unwrap();
        assert_eq!(
            ballot_options(&rules, state, voter)[0]
                .targets
                .contains(&target),
            keeps_opening_targets
        );
        assert_eq!(
            c::validate(&rules, state, voter, &command).is_ok(),
            keeps_opening_targets
        );
    }
}

#[test]
fn very_fast_custom_game_speed_keeps_paid_ballots_positive() {
    let (_, mut g) = fixture();
    g.systems.environment.speed_percent = 1;
    let price = VotePrice::for_game(&g);
    assert_eq!(price.cost(2), 1);
    assert_eq!(price.max_votes(0), 1);
    let max = price.max_votes(i32::MAX);
    assert!(price.affordable_cost(max, i32::MAX).is_some());
    assert!(price.affordable_cost(max + 1, i32::MAX).is_none());
    g.systems.environment.speed_percent = 0;
    assert_eq!(VotePrice::for_game(&g), VotePrice::default());
}
#[test]
fn deterministic_ties_expiry_and_pure_ballot_options() {
    let (r, mut g) = fixture();
    session(&mut g, Resolution::MilitaryAdvisory);
    let sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = serde_json::to_value(&sim.game).unwrap();
    let families = sim.player_view().unwrap().congress_options();
    let [family] = families.as_slice() else {
        panic!("expected one ballot family");
    };
    let ActionFamily::CongressBallot(options) = &family.choices else {
        panic!("expected a regular ballot family");
    };
    assert!(options.votes.max > 10);
    assert_eq!(options.votes.min, 1);
    for side in [Side::A, Side::B] {
        assert!(options.contains(&Command::Vote {
            agenda: 0,
            side,
            target: Target::UnitClass("melee".into()),
            votes: 4,
        }));
    }
    let trusted = ballot_options(&sim.rules, &sim.game, PlayerId(0));
    assert_eq!(options.targets, trusted[0].targets);
    let standard = serde_json::to_value(&trusted[0]).unwrap();
    assert!(standard.get("price").is_none());
    let imported: c::BallotOptions = serde_json::from_value(standard).unwrap();
    assert_eq!(imported.price.cost(4), vote_cost(4));
    assert_eq!(before, serde_json::to_value(&sim.game).unwrap());
    let Simulator {
        rules: r,
        game: mut g,
    } = sim;
    g.players.get_mut(PlayerId(0)).unwrap().diplomatic_favor = 100;
    vote(&r, &mut g, 0, Side::B, Target::UnitClass("melee".into()), 2);
    g.players.get_mut(PlayerId(2)).unwrap().alive = false;
    vote(
        &r,
        &mut g,
        1,
        Side::A,
        Target::UnitClass("ranged".into()),
        2,
    );
    assert_eq!(combat_modifier(&g, "melee"), -5);
    g.turn = 30;
    c::on_round(&r, &mut g);
    assert_eq!(combat_modifier(&g, "melee"), 0);
    assert!(g.systems.congress.session.is_none());
    assert!(c::open_voting(&r, &mut g, &mut Vec::new()));
}
#[test]
fn tied_ordinary_ballots_use_percentage_then_pre_refund_favor_then_player_id() {
    for other_side in [Side::A, Side::B] {
        for (votes, other_favor, winner) in [
            (1, 1002, 1), // Equal percentages, player 1 has less Favor left.
            (2, 1002, 0), // Player 0 spent a higher percentage despite having more Favor left.
            (1, 1010, 0), // Equal percentages and equal remaining Favor.
        ] {
            let (rules, mut game) = fixture();
            game.players.get_mut(PlayerId(1)).unwrap().diplomatic_favor = other_favor;
            session(&mut game, Resolution::MercenaryCompanies);
            let session = game.systems.congress.session.as_mut().unwrap();
            session.agenda.push(Agenda {
                resolution: Resolution::MilitaryAdvisory,
                ballots: BTreeMap::new(),
            });

            let choices = [
                (Side::A, Target::UnitClass("melee".into())),
                (other_side, Target::UnitClass("ranged".into())),
            ];
            for (actor, (side, target)) in choices.iter().enumerate() {
                act(
                    &rules,
                    &mut game,
                    actor as u32,
                    Command::Vote {
                        agenda: 1,
                        side: *side,
                        target: target.clone(),
                        votes,
                    },
                );
            }
            // Player 1 spends another 10 on the first item and receives a full refund.
            let gold = Target::Currency("gold".into());
            vote(&rules, &mut game, 1, Side::A, gold.clone(), 2);
            vote(&rules, &mut game, 2, Side::B, gold, 4);
            game.players.get_mut(PlayerId(2)).unwrap().alive = false;

            let mut replay: Game =
                serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
            for state in [&mut game, &mut replay] {
                vote(
                    &rules,
                    state,
                    0,
                    Side::A,
                    Target::Currency("production".into()),
                    1,
                );
                let history = &state.systems.congress.history;
                assert_eq!(history.len(), 2);
                assert_eq!(history[0].side, Side::B);
                assert_eq!(
                    (history[1].side, &history[1].target),
                    (choices[winner].0, &choices[winner].1),
                    "{other_side:?}, {votes} votes, {other_favor} starting Favor",
                );
            }
        }
    }
}
#[test]
fn snapshot_replay_preserves_unanswered_ballots() {
    let (r, mut g) = fixture();
    session(&mut g, Resolution::MercenaryCompanies);
    vote(&r, &mut g, 0, Side::B, Target::Currency("gold".into()), 1);
    let json = serde_json::to_string(&g).unwrap();
    let mut replay: Game = serde_json::from_str(&json).unwrap();
    for state in [&mut g, &mut replay] {
        vote(&r, state, 1, Side::B, Target::Currency("gold".into()), 1);
        vote(&r, state, 2, Side::A, Target::Currency("faith".into()), 1);
    }
    assert_eq!(
        serde_json::to_string(&g).unwrap(),
        serde_json::to_string(&replay).unwrap()
    );
    assert_eq!(purchase_percent(&g, "gold"), -50);
    assert_eq!(purchase_percent(&g, "faith"), 0);
}
#[test]
fn congress_obligation_blocks_end_turn_until_an_explicit_vote() {
    let (r, mut g) = fixture();
    g.turn = 1;
    session(&mut g, Resolution::DiplomaticVictory);
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    assert!(sim.execute(PlayerId(0), EngineCommand::EndTurn).is_err());
    let order = EngineCommand::System(SystemCommand::Congress(Command::Abstain { agenda: 0 }));
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&order).unwrap());
    assert!(
        view.congress_options()
            .iter()
            .all(|family| !family.choices.contains(&order))
    );
    assert!(
        sim.execute(PlayerId(0), order)
            .unwrap_err()
            .to_string()
            .contains("explicit vote")
    );
    sim.execute(
        PlayerId(0),
        EngineCommand::System(SystemCommand::Congress(Command::Vote {
            agenda: 0,
            side: Side::A,
            target: Target::Player(PlayerId(0)),
            votes: 1,
        })),
    )
    .unwrap();
    assert!(pending_decision(&sim.rules, &sim.game, PlayerId(0)).is_none());
}
#[test]
fn aid_requires_proposal_and_invitation_and_conserves_gold() {
    let (r, mut g) = fixture();
    g.turn = 20;
    g.systems.congress.last_session = 1;
    g.systems.congress.last_any_session = 1;
    c::disaster(&mut g, PlayerId(0));
    assert!(g.systems.congress.competitions.is_empty());
    act(
        &r,
        &mut g,
        0,
        Command::Emergency(EmergencyCommand::Propose { opportunity: 0 }),
    );
    assert!(pending_decision(&r, &g, PlayerId(1)).is_some());
    for (actor, approve, votes) in [(0, true, 1), (1, true, 1), (2, false, 2)] {
        act(
            &r,
            &mut g,
            actor,
            Command::Emergency(EmergencyCommand::Vote {
                competition: 0,
                approve,
                votes,
            }),
        );
    }
    assert!(g.systems.congress.competitions[0].resolved); // tie rejects; no silent enrollment
    g.turn = g.systems.congress.competitions[0].deadline + 30;
    c::disaster(&mut g, PlayerId(0));
    act(
        &r,
        &mut g,
        0,
        Command::Emergency(EmergencyCommand::Propose { opportunity: 1 }),
    );
    for actor in [0, 1, 2] {
        act(
            &r,
            &mut g,
            actor,
            Command::Emergency(EmergencyCommand::Respond {
                competition: 1,
                join: true,
            }),
        );
    }
    let before: i32 = g.players.iter().map(|(_, p)| p.gold.cents()).sum();
    act(
        &r,
        &mut g,
        1,
        Command::Emergency(EmergencyCommand::SendAid {
            competition: 1,
            gold: 1000,
        }),
    );
    assert_eq!(
        before,
        g.players.iter().map(|(_, p)| p.gold.cents()).sum::<i32>()
    );
    g.turn = g.systems.congress.competitions[1].deadline;
    c::on_round(&r, &mut g);
    assert_eq!(
        g.players
            .get(PlayerId(1))
            .unwrap()
            .diplomatic_victory_points,
        2
    );
}
#[test]
fn military_emergency_capture_qualifies_regardless_of_victory_standings() {
    use c6_sim::{
        capital::CapitalIdentity,
        engine::{AttackMode, AttackTarget},
    };

    for conditions in [
        VictoryConditions::default(),
        VictoryConditions::from_enabled([VictoryKind::Domination]),
        VictoryConditions::from_enabled([VictoryKind::Diplomacy]),
        VictoryConditions::from_enabled([]),
    ] {
        let (mut sim, aggressor_capital, city, _, _) = fortified_sites::fixture();
        let [aggressor, victim] = [PlayerId(0), PlayerId(1)];
        let victim_capital = sim.game.players.get(victim).unwrap().cities[1];
        for (owner, capital) in [(aggressor, aggressor_capital), (victim, victim_capital)] {
            let plot = sim.game.cities.get(capital).unwrap().plot;
            let player = sim.game.players.get_mut(owner).unwrap();
            player.capital = Some(capital);
            player.capital_identity = Some(CapitalIdentity {
                first_founded_plot: plot,
                domination_city: capital,
            });
        }
        let observer = sim.game.players.insert(Player {
            kind: PlayerKind::Major,
            alive: true,
            met: [aggressor].into(),
            ..Default::default()
        });
        let observer_city = fortified_sites::city(&mut sim.game, observer.0, PlotId(151));
        sim.game
            .players
            .get_mut(victim)
            .unwrap()
            .met
            .insert(aggressor);
        let continent = c6_sim::geography::ContinentId(0);
        for id in [city, victim_capital, observer_city] {
            let plot = sim.game.cities.get(id).unwrap().plot;
            sim.game
                .systems
                .geography
                .continents
                .insert(plot, continent);
        }
        sim.game.world.victory_conditions = conditions;
        sim.game
            .players
            .get_mut(victim)
            .unwrap()
            .diplomatic_victory_points = 3;
        let target = sim.game.cities.get_mut(city).unwrap();
        target.hp = 1;
        let from = sim.game.board.neighbors(target.plot)[0];
        let warrior = fortified_sites::unit(&mut sim, aggressor.0, "warrior", from);
        fortified_sites::activate(&mut sim, aggressor);
        sim.execute(
            aggressor,
            fortified_sites::attack(warrior, AttackTarget::City(city), AttackMode::Melee),
        )
        .unwrap();

        assert_eq!(sim.game.cities.get(city).unwrap().owner, aggressor);
        assert_eq!(
            sim.game.cities.get(city).unwrap().owner_before_occupation,
            Some(victim)
        );
        let opportunities = &sim.game.systems.congress.opportunities;
        assert_eq!(
            opportunities.len(),
            1,
            "{:?}",
            sim.game.world.victory_conditions
        );
        assert_eq!(
            opportunities[0].kind,
            EmergencyKind::Military {
                victim,
                aggressor,
                city
            }
        );
        assert_eq!(opportunities[0].eligible_proposers, [victim, observer]);
    }
}

#[test]
fn city_capture_preserves_the_prior_owner_and_generic_transfer_starts_fresh() {
    use c6_sim::engine::{AttackMode, AttackTarget};

    let (mut sim, _, city, _, _) = fortified_sites::fixture();
    let [attacker, occupier] = [PlayerId(0), PlayerId(1)];
    let former_owner = sim.game.players.insert(Player::default());
    let state = sim.game.cities.get_mut(city).unwrap();
    state.occupied = true;
    state.owner_before_occupation = Some(former_owner);
    state.hp = 1;
    let from = sim.game.board.neighbors(state.plot)[0];
    sim.game.systems.diplomacy.occupations.insert(
        city,
        c6_sim::diplomacy::Occupation {
            occupier,
            victim: former_owner,
            grievances: 0,
        },
    );
    let warrior = fortified_sites::unit(&mut sim, attacker.0, "warrior", from);
    fortified_sites::activate(&mut sim, attacker);
    sim.execute(
        attacker,
        fortified_sites::attack(warrior, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.owner, attacker);
    assert_eq!(state.owner_before_occupation, Some(former_owner));
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, occupier).unwrap();
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.owner, occupier);
    assert_eq!(state.owner_before_occupation, Some(occupier));
    assert!(!state.occupied);
}

#[test]
fn military_emergency_preserves_capture_and_sponsorship_requirements() {
    let (rules, mut game) = fixture();
    let [victim, third_party, aggressor] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    game.turn = 20;
    let city = game.cities.insert(City {
        owner: aggressor,
        founder: victim,
        ..Default::default()
    });
    let continent = c6_sim::geography::ContinentId(0);
    game.systems
        .geography
        .continents
        .insert(PlotId(0), continent);
    for owner in [victim, third_party] {
        game.cities.insert(City {
            owner,
            founder: owner,
            ..Default::default()
        });
    }
    game.players.get_mut(third_party).unwrap().kind = PlayerKind::CityState;
    c::city_captured(&rules, &mut game, city, victim, third_party);
    c::city_captured(&rules, &mut game, city, aggressor, aggressor);
    game.players.get_mut(aggressor).unwrap().alive = false;
    c::city_captured(&rules, &mut game, city, victim, aggressor);
    assert!(game.systems.congress.opportunities.is_empty());

    game.players.get_mut(aggressor).unwrap().alive = true;
    c::city_captured(&rules, &mut game, city, victim, aggressor);
    assert!(game.systems.congress.opportunities.is_empty());
    game.players.get_mut(third_party).unwrap().kind = PlayerKind::Major;
    let request = Command::Emergency(EmergencyCommand::Propose { opportunity: 0 });
    let mut recapture = game.clone();
    recapture.cities.get_mut(city).unwrap().founder = aggressor;
    c::city_captured(&rules, &mut recapture, city, victim, aggressor);
    assert_eq!(recapture.systems.congress.opportunities.len(), 1);
    assert!(c::validate(&rules, &recapture, victim, &request).is_err());

    c::city_captured(&rules, &mut game, city, victim, aggressor);
    let another = game.cities.insert(City {
        owner: aggressor,
        founder: victim,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().owner = victim;
    c::city_captured(&rules, &mut game, another, victim, aggressor);
    assert_eq!(game.systems.congress.opportunities.len(), 1);
    game.cities.get_mut(city).unwrap().owner = aggressor;

    game.world.era = Era::Classical;
    assert!(c::validate(&rules, &game, victim, &request).is_err());
    game.world.era = Era::Medieval;
    assert!(c::validate(&rules, &game, third_party, &request).is_ok());
    game.players.get_mut(victim).unwrap().diplomatic_favor = 0;
    assert!(c::validate(&rules, &game, victim, &request).is_err());
    game.players.get_mut(victim).unwrap().diplomatic_favor = 1000;
    game.cities.get_mut(city).unwrap().owner = victim;
    assert!(c::validate(&rules, &game, victim, &request).is_err());
    game.cities.get_mut(city).unwrap().owner = third_party;
    assert!(c::validate(&rules, &game, victim, &request).is_ok());
    game.cities.get_mut(city).unwrap().owner_before_occupation = Some(third_party);
    assert!(c::validate(&rules, &game, victim, &request).is_err());
    game.cities.get_mut(city).unwrap().owner_before_occupation = None;
    let mut legacy = serde_json::to_value(&game).unwrap();
    legacy["systems"]["congress"]
        .as_object_mut()
        .unwrap()
        .remove("stock_emergencies");
    legacy["systems"]["congress"]["opportunities"][0]
        .as_object_mut()
        .unwrap()
        .remove("trigger_plot");
    legacy["systems"]["congress"]["opportunities"][0]["eligible_proposers"] =
        serde_json::json!([victim]);
    let mut legacy: Game = serde_json::from_value(legacy).unwrap();
    assert!(c::validate(&rules, &legacy, victim, &request).is_err());
    legacy.cities.get_mut(city).unwrap().owner = aggressor;
    assert!(c::validate(&rules, &legacy, victim, &request).is_ok());
    assert!(c::validate(&rules, &legacy, third_party, &request).is_err());
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), victim);
    let proposal = EngineCommand::System(SystemCommand::Congress(request.clone()));
    assert!(view.allows(&proposal).unwrap());
    assert!(
        view.optional_congress_options()
            .iter()
            .any(|family| family.choices.contains(&proposal))
    );
    act(&sim.rules, &mut sim.game, victim.0, request);
    let mut game = sim.game;
    c::city_captured(&sim.rules, &mut game, another, victim, aggressor);
    assert_eq!(game.systems.congress.opportunities.len(), 1);
    assert_eq!(
        game.systems.congress.competitions[0].kind,
        EmergencyKind::Military {
            victim,
            aggressor,
            city
        }
    );
}

#[test]
fn military_emergency_requires_external_join_and_rewards_liberation() {
    let (r, mut g) = fixture();
    g.turn = 20;
    g.systems.congress.last_session = 1;
    g.systems.congress.last_any_session = 1;
    let continent = c6_sim::geography::ContinentId(0);
    g.systems.geography.continents.insert(PlotId(0), continent);
    for actor in [PlayerId(0), PlayerId(1)] {
        g.cities.insert(City {
            owner: actor,
            founder: actor,
            ..Default::default()
        });
    }
    let city = g.cities.insert(City {
        owner: PlayerId(2),
        founder: PlayerId(0),
        ..Default::default()
    });
    c::city_captured(&r, &mut g, city, PlayerId(0), PlayerId(2));
    act(
        &r,
        &mut g,
        0,
        Command::Emergency(EmergencyCommand::Propose { opportunity: 0 }),
    );
    assert!(
        !g.diplomacy
            .relation(PlayerId(1), PlayerId(2))
            .is_some_and(|r| r.at_war)
    );
    act(
        &r,
        &mut g,
        0,
        Command::Emergency(EmergencyCommand::Respond {
            competition: 0,
            join: true,
        }),
    );
    act(
        &r,
        &mut g,
        1,
        Command::Emergency(EmergencyCommand::Respond {
            competition: 0,
            join: true,
        }),
    );
    act(
        &r,
        &mut g,
        2,
        Command::Emergency(EmergencyCommand::Respond {
            competition: 0,
            join: false,
        }),
    );
    assert!(!g.systems.congress.competitions[0].started);
    assert!(g.systems.congress.competitions[0].scores.is_empty());
    let mut eliminated = g.clone();
    eliminated.players.get_mut(PlayerId(2)).unwrap().alive = false;
    eliminated.turn += 1;
    c::on_round(&r, &mut eliminated);
    assert!(eliminated.systems.congress.competitions[0].started);
    assert!(!eliminated.systems.congress.competitions[0].resolved);
    eliminated.turn += 1;
    c::on_round(&r, &mut eliminated);
    assert!(eliminated.systems.congress.competitions[0].resolved);
    assert!(eliminated.systems.congress.emergency_results[0].members_won);

    assert_eq!(g.systems.congress.competitions[0].deadline, g.turn + 31);
    g.turn += 1;
    c::on_round(&r, &mut g);
    assert!(
        g.diplomacy
            .relation(PlayerId(1), PlayerId(2))
            .unwrap()
            .at_war
    );
    c::record_emergency_contribution(&mut g, PlayerId(1), PlayerId(2), 1);
    g.turn += 1;
    g.cities.get_mut(city).unwrap().owner = PlayerId(0);
    c::on_round(&r, &mut g);
    assert!(g.systems.congress.competitions[0].resolved);
    assert_eq!(g.players.get(PlayerId(1)).unwrap().diplomatic_favor, 1100);
    g.cities.get_mut(city).unwrap().owner = PlayerId(2);
    c::city_captured(&r, &mut g, city, PlayerId(0), PlayerId(2));
    assert_eq!(g.systems.congress.opportunities.len(), 1);
    c::on_round(&r, &mut g);
    c::city_captured(&r, &mut g, city, PlayerId(0), PlayerId(2));
    assert_eq!(g.systems.congress.opportunities.len(), 1);
    g.turn += 1;
    c::on_round(&r, &mut g);
    c::city_captured(&r, &mut g, city, PlayerId(0), PlayerId(2));
    assert_eq!(g.systems.congress.opportunities.len(), 2);
}

fn military_proposal_fixture() -> (Ruleset, Game, CityId, CityId) {
    let (rules, mut game) = fixture();
    let [victim, observer, target] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    game.turn = 20;
    game.world.era = Era::Classical;
    for (_, player) in game.players.iter_mut() {
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
        player.diplomatic_favor = 0;
    }
    let plots: Vec<_> = game
        .board
        .plots
        .iter()
        .enumerate()
        .filter(|(_, tile)| tile.terrain == Terrain::Grassland && tile.wonder.is_none())
        .map(|(index, _)| PlotId(index as u32))
        .take(4)
        .collect();
    for (owner, &plot) in [victim, observer, target, target].iter().zip(&plots) {
        let city = fortified_sites::city(&mut game, owner.0, plot);
        c6_sim::production::select(&rules, &mut game, city, Production::Unit("warrior".into()))
            .unwrap();
        game.systems
            .geography
            .continents
            .insert(plot, c6_sim::geography::ContinentId(0));
    }
    let [first, second] = game.players.get(target).unwrap().cities[..] else {
        panic!("expected two target cities");
    };
    game.cities.get_mut(second).unwrap().founder = victim;
    (rules, game, first, second)
}

#[test]
fn invalid_military_proposal_blocks_its_key_until_the_round_tick() {
    let (rules, mut game, invalid, valid) = military_proposal_fixture();
    let [victim, observer, target] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    c::city_captured(&rules, &mut game, invalid, victim, target);
    c::city_captured(&rules, &mut game, valid, victim, target);
    assert_eq!(game.systems.congress.opportunities.len(), 1);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    sim.execute(victim, EngineCommand::EndTurn)
        .unwrap_or_else(|error| panic!("{error}: {:?}", sim.player_view().unwrap().obligations()));
    assert_eq!((sim.game.turn, sim.game.active_player), (20, observer));

    // The reason becomes valid again, but the activation has closed this opportunity.
    sim.game.cities.get_mut(invalid).unwrap().founder = victim;
    sim.game.world.era = Era::Modern;
    sim.game.players.get_mut(observer).unwrap().diplomatic_favor = 1000;
    let proposal = EngineCommand::System(SystemCommand::Congress(Command::Emergency(
        EmergencyCommand::Propose { opportunity: 0 },
    )));
    let snapshot = sim.snapshot_json().unwrap();
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&proposal).unwrap());
    assert!(
        !view
            .optional_congress_options()
            .iter()
            .any(|f| f.choices.contains(&proposal))
    );
    assert!(sim.execute(observer, proposal).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for sim in [&mut sim, &mut replay] {
        c::city_captured(&sim.rules, &mut sim.game, valid, victim, target);
        assert_eq!(sim.game.systems.congress.opportunities.len(), 1);
        sim.execute(observer, EngineCommand::EndTurn).unwrap();
        sim.execute(target, EngineCommand::EndTurn).unwrap();
        end_free_cities_turn(sim);
        assert_eq!(sim.game.turn, 21);
        c::city_captured(&sim.rules, &mut sim.game, valid, victim, target);
        assert_eq!(sim.game.systems.congress.opportunities.len(), 2);
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn a_queued_emergency_can_be_averted_before_the_special_session_opens() {
    let (rules, mut game, contested, second) = military_proposal_fixture();
    let [victim, observer, target] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    game.world.era = Era::Modern;
    game.cities.get_mut(contested).unwrap().founder = victim;
    game.players.get_mut(victim).unwrap().diplomatic_favor = 1000;
    c::city_captured(&rules, &mut game, contested, victim, target);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let propose = |opportunity| {
        EngineCommand::System(SystemCommand::Congress(Command::Emergency(
            EmergencyCommand::Propose { opportunity },
        )))
    };
    sim.execute(victim, propose(0)).unwrap();
    assert_eq!(sim.game.players.get(victim).unwrap().diplomatic_favor, 970);
    let snapshot = sim.snapshot_json().unwrap();
    for with_other_request in [false, true] {
        let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        if with_other_request {
            c::disaster(&mut sim.game, victim);
            sim.execute(victim, propose(1)).unwrap();
        }
        sim.game.turn += 1;
        c::on_round(&sim.rules, &mut sim.game);
        let favor = sim.game.players.get(victim).unwrap().diplomatic_favor;
        sim.game.cities.get_mut(contested).unwrap().founder = target;
        sim.execute(victim, EngineCommand::EndTurn).unwrap();
        assert_eq!(sim.game.active_player, observer);
        assert_eq!(
            sim.game.players.get(victim).unwrap().diplomatic_favor,
            favor
        );
        c::validate_state(&sim.rules, &sim.game).unwrap();
        let count = sim.game.systems.congress.opportunities.len();
        c::city_captured(&sim.rules, &mut sim.game, second, victim, target);
        assert_eq!(sim.game.systems.congress.opportunities.len(), count);
        assert_eq!(
            c::open_voting(&sim.rules, &mut sim.game, &mut Vec::new()),
            with_other_request
        );
        let competitions = &sim.game.systems.congress.competitions;
        assert_eq!(competitions.len(), usize::from(with_other_request));
        assert!(
            competitions
                .iter()
                .all(|c| matches!(c.kind, EmergencyKind::Aid { .. }))
        );
        assert!(sim.game.systems.congress.emergency_results.is_empty());
    }
}
#[test]
fn timed_effects_change_real_unit_stats_and_production_validation() {
    let (r, mut g) = fixture();
    let unit = g
        .players
        .get(PlayerId(0))
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| {
            g.units.get(*id).is_some_and(|u| {
                r.units
                    .get(u.kind.as_str())
                    .is_some_and(|d| d.class == c6_sim::rules::UnitClass::Melee)
            })
        })
        .unwrap();
    let before = c6_sim::query::unit_stats(&r, &g, unit).unwrap();
    g.systems.congress.active.push(Enactment {
        resolution: Resolution::MilitaryAdvisory,
        side: Side::A,
        target: Target::UnitClass("melee".into()),
        expires: 10,
    });
    let after = c6_sim::query::unit_stats(&r, &g, unit).unwrap();
    assert_eq!(after.melee, before.melee + 5);
    let (k, b) = r.buildings.iter().next().unwrap();
    let item = Production::Building(k.into());
    g.systems.congress.active.push(Enactment {
        resolution: Resolution::UrbanDevelopment,
        side: Side::A,
        target: Target::District(b.district.clone()),
        expires: 10,
    });
    assert_eq!(production_percent(&r, &g, &item), 100);
    g.systems.congress.active.last_mut().unwrap().side = Side::B;
    assert!(!production_allowed(&r, &g, &item));
    g.turn = 10;
    assert!(production_allowed(&r, &g, &item));
    assert_eq!(
        c6_sim::query::unit_stats(&r, &g, unit).unwrap().melee,
        before.melee
    );
}

#[test]
fn active_building_bans_block_construction_choices_until_expiry() {
    let (rules, mut game) = fixture();
    let coal = "coal_power_plant";
    assert!(rules.buildings.contains_key(coal));
    game.systems.congress.active = vec![
        Enactment {
            resolution: Resolution::UrbanDevelopment,
            side: Side::B,
            target: Target::District(DistrictKind::Campus),
            expires: 3,
        },
        Enactment {
            resolution: Resolution::GlobalEnergyTreaty,
            side: Side::B,
            target: Target::Building(coal.into()),
            expires: 5,
        },
        Enactment {
            resolution: Resolution::UrbanDevelopment,
            side: Side::A,
            target: Target::District(DistrictKind::HolySite),
            expires: 10,
        },
    ];

    let actor = game.active_player;
    let center = game
        .units
        .get(game.players.get(actor).unwrap().units[0])
        .unwrap()
        .plot;
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: center,
        population: 7,
        territory: [center].into(),
        ..Default::default()
    });
    let owner = game.players.get_mut(actor).unwrap();
    owner.cities.push(city);
    owner
        .technologies
        .extend(rules.technologies.keys().cloned());
    owner.civics.extend(rules.civics.keys().cloned());
    let tile = game.board.get_mut(center).unwrap();
    tile.owner = Some(actor);
    tile.city = Some(city);
    for ((kind, buildings), plot) in [
        (DistrictKind::Campus, &[][..]),
        (DistrictKind::IndustrialZone, &["workshop", "factory"][..]),
        (DistrictKind::HolySite, &[][..]),
    ]
    .into_iter()
    .zip(game.board.neighbors(center))
    {
        let district = game.districts.insert(District {
            city,
            plot,
            kind: kind.into(),
            buildings: buildings
                .iter()
                .map(|building| (*building).into())
                .collect(),
            ..Default::default()
        });
        let city = game.cities.get_mut(city).unwrap();
        city.districts.push(district);
        city.territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.district = Some(district);
    }
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    for turn in [0, 3, 5] {
        sim.game.turn = turn;
        let view = sim.player_view().unwrap();
        for (kind, def) in &sim.rules.buildings {
            let banned =
                (def.district == DistrictKind::Campus && turn < 3) || (kind == coal && turn < 5);
            let item = Production::Building(kind.into());
            assert_eq!(production_allowed(&sim.rules, &sim.game, &item), !banned);
        }
        for (kind, banned) in [("library", turn < 3), (coal, turn < 5), ("shrine", false)] {
            let result = view.assess_construction(
                city,
                &Production::Building(kind.into()),
                ConstructionMethod::Select,
            );
            if banned {
                assert_eq!(result.unwrap_err(), "production blocked by world congress");
            } else {
                assert!(result.is_ok(), "{kind} {result:?}");
            }
        }
    }
}

#[test]
fn special_voting_uses_the_round_boundary_and_defers_a_due_regular_session() {
    let (rules, mut game) = fixture();
    let actors = [PlayerId(0), PlayerId(1), PlayerId(2)];
    game.turn = 29;
    for (_, player) in game.players.iter_mut() {
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }

    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let propose = |opportunity| {
        EngineCommand::System(SystemCommand::Congress(Command::Emergency(
            EmergencyCommand::Propose { opportunity },
        )))
    };
    c::disaster(&mut sim.game, actors[0]);
    sim.execute(actors[0], propose(0)).unwrap();
    for actor in actors {
        sim.execute(actor, EngineCommand::EndTurn).unwrap();
    }
    assert_eq!(sim.game.turn, 29);
    assert_eq!(sim.game.phase, Phase::Decisions);
    end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.turn, 30);
    assert_eq!(sim.game.phase, Phase::Decisions);
    assert!(sim.game.systems.congress.competitions.is_empty());
    let pending = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &pending).unwrap();

    // A pending request blocks duplicates. A distinct request joins the same agenda.
    c::disaster(&mut sim.game, actors[0]);
    assert_eq!(sim.game.systems.congress.opportunities.len(), 1);
    let unit = sim.game.players.get(actors[0]).unwrap().units[0];
    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::ZERO;
    sim.execute(actors[0], EngineCommand::EndTurn).unwrap();
    c::disaster(&mut sim.game, actors[1]);
    sim.execute(actors[1], propose(1)).unwrap();
    sim.execute(actors[1], EngineCommand::EndTurn).unwrap();
    c::disaster(&mut sim.game, actors[2]);
    sim.execute(actors[2], EngineCommand::EndTurn).unwrap();
    assert_eq!(sim.game.phase, Phase::Decisions);
    end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.turn, 30);
    assert_eq!(sim.game.active_player, actors[0]);
    assert_eq!(
        sim.game.phase,
        Phase::WorldCongress(VotingSession::Special { agenda: vec![0, 1] })
    );
    assert!(sim.game.systems.congress.session.is_none());
    assert_eq!(sim.game.systems.congress.competitions.len(), 2);
    assert_eq!(
        sim.game.units.get(unit).unwrap().movement,
        c6_sim::MovementPoints::ZERO
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for sim in [&mut sim, &mut replay] {
        let before = sim.game.rng.clone();
        let favor = sim.game.players.get(actors[0]).unwrap().diplomatic_favor;
        let vote = |competition| {
            EngineCommand::System(SystemCommand::Congress(Command::Emergency(
                EmergencyCommand::Respond {
                    competition,
                    join: true,
                },
            )))
        };
        let view = sim.player_view().unwrap();
        let space = view.action_space().unwrap();
        assert!(!space.contains(&propose(2)));
        assert!(!view.allows(&propose(2)).unwrap());
        assert!(!view.allows(&EngineCommand::EndTurn).unwrap());
        assert!(sim.validate(actors[0], &propose(2)).is_err());
        assert!(sim.execute(actors[0], EngineCommand::EndTurn).is_err());
        sim.execute(actors[0], vote(0)).unwrap();
        sim.execute(actors[0], vote(1)).unwrap();
        sim.execute(actors[1], vote(0)).unwrap();
        sim.execute(actors[1], vote(1)).unwrap();
        sim.execute(actors[2], vote(0)).unwrap();
        assert_eq!(sim.game.active_player, actors[2]);
        assert_eq!(sim.game.rng, before);
        assert_eq!(
            sim.game.players.get(actors[0]).unwrap().diplomatic_favor,
            favor
        );
        assert!(
            sim.game
                .systems
                .congress
                .competitions
                .iter()
                .all(|c| !c.started)
        );
        sim.execute(actors[2], vote(1)).unwrap();
        assert_eq!(sim.game.turn, 31);
        assert_eq!(sim.game.phase, Phase::Decisions);
        assert_eq!(sim.game.active_player, actors[0]);
        assert!(
            sim.game
                .systems
                .congress
                .competitions
                .iter()
                .all(|c| c.started && c.deadline == 61)
        );
        for actor in actors {
            sim.execute(actor, EngineCommand::EndTurn).unwrap();
        }
        end_free_cities_turn(sim);
        assert_eq!(sim.game.turn, 31);
        assert_eq!(sim.game.phase, Phase::WorldCongress(VotingSession::Regular));
        for actor in actors {
            for ballot in c::ballot_options(&sim.rules, &sim.game, actor) {
                sim.execute(
                    actor,
                    EngineCommand::System(SystemCommand::Congress(Command::Vote {
                        agenda: ballot.agenda,
                        side: Side::A,
                        target: ballot.targets[0].clone(),
                        votes: 1,
                    })),
                )
                .unwrap();
            }
        }
        assert_eq!(sim.game.turn, 32);
        assert_eq!(sim.game.active_player, actors[0]);
        assert_eq!(sim.game.phase, Phase::Decisions);
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn special_session_request_gate_is_unscaled_and_uses_the_actual_opening_turn() {
    for speed in [
        GameSpeed::Online,
        GameSpeed::Quick,
        GameSpeed::Standard,
        GameSpeed::Epic,
        GameSpeed::Marathon,
    ] {
        let (rules, mut game) = fixture_with_speed(speed);
        let recipient = PlayerId(0);
        game.turn = 14;
        c::disaster(&mut game, recipient);
        let proposal = |opportunity| Command::Emergency(EmergencyCommand::Propose { opportunity });
        assert!(c::validate(&rules, &game, recipient, &proposal(0)).is_err());
        game.turn = 15;
        game.world.era = Era::Classical;
        assert!(c::validate(&rules, &game, recipient, &proposal(0)).is_err());
        game.world.era = Era::Medieval;
        assert!(c::validate(&rules, &game, recipient, &proposal(0)).is_ok());
        act(&rules, &mut game, 0, proposal(0));
        let opening = game.turn;
        assert_eq!(opening, 16);
        for actor in [0, 1, 2] {
            act(
                &rules,
                &mut game,
                actor,
                Command::Emergency(EmergencyCommand::Respond {
                    competition: 0,
                    join: true,
                }),
            );
        }
        let duration = match speed {
            GameSpeed::Online => 20,
            GameSpeed::Quick => 25,
            GameSpeed::Standard => 30,
            GameSpeed::Epic => 40,
            GameSpeed::Marathon => 60,
        };
        assert_eq!(
            game.systems.congress.competitions[0].deadline,
            opening + duration + 1
        );
        c::disaster(&mut game, PlayerId(2));
        assert!(c::validate(&rules, &game, PlayerId(2), &proposal(1)).is_ok());
        game.turn = opening + 15;
        c::disaster(&mut game, PlayerId(1));
        assert!(c::validate(&rules, &game, PlayerId(1), &proposal(2)).is_err());
        game.turn += 1;
        assert!(c::validate(&rules, &game, PlayerId(1), &proposal(2)).is_ok());
    }
}

#[test]
fn old_snapshot_preserves_normal_activations_and_previously_cast_ballots() {
    let (rules, mut game) = fixture();
    let actors = [PlayerId(0), PlayerId(1), PlayerId(2)];
    game.turn = 30;
    for (_, player) in game.players.iter_mut() {
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    session(&mut game, Resolution::DiplomaticVictory);
    game.systems.congress.last_session = game.turn;
    vote(&rules, &mut game, 0, Side::A, Target::Player(actors[0]), 2);
    game.systems.congress.session.as_mut().unwrap().agenda[0]
        .ballots
        .insert(actors[2], None);
    game.phase = Phase::Decisions;
    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let mut old: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let congress = old["game"]["systems"]["congress"].as_object_mut().unwrap();
    for field in [
        "regular_clock",
        "last_special_session",
        "pending_session",
        "queued_emergencies",
    ] {
        congress.remove(field);
    }
    let mut sim = Simulator::from_snapshot_json(sim.rules, &old.to_string()).unwrap();
    assert_eq!(sim.game.active_player, actors[1]);
    assert_eq!(sim.game.phase, Phase::Decisions);
    assert!(sim.game.systems.congress.session.is_some());
    assert_eq!(sim.player_view().unwrap().congress_resolution(0), None);
    assert_eq!(
        sim.game.players.get(actors[0]).unwrap().diplomatic_favor,
        990
    );
    let ballot = EngineCommand::System(SystemCommand::Congress(Command::Vote {
        agenda: 0,
        side: Side::A,
        target: Target::Player(actors[0]),
        votes: 1,
    }));
    assert!(sim.validate(actors[1], &ballot).is_err());
    sim.execute(actors[1], EngineCommand::EndTurn).unwrap();
    sim.execute(actors[2], EngineCommand::EndTurn).unwrap();
    end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.active_player, actors[1]);
    assert_eq!(sim.game.turn, 30);
    assert_eq!(sim.game.phase, Phase::WorldCongress(VotingSession::Regular));
    assert_eq!(
        sim.player_view().unwrap().congress_resolution(0),
        Some(Resolution::DiplomaticVictory)
    );
    assert_eq!(
        sim.game.systems.congress.session.as_ref().unwrap().agenda[0]
            .ballots
            .len(),
        2
    );
    sim.execute(actors[1], ballot).unwrap();
    assert_eq!(sim.game.active_player, actors[0]);
    assert_eq!(sim.game.turn, 31);
    assert!(sim.game.systems.congress.session.is_none());
    assert_eq!(sim.game.systems.congress.history.len(), 1);
    assert_eq!(
        sim.game
            .players
            .get(actors[2])
            .unwrap()
            .diplomatic_victory_points,
        1
    );
    assert_eq!(
        sim.game.players.get(actors[0]).unwrap().diplomatic_favor,
        990
    );
}
