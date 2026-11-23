//! Independent approximate public-profile Congress lifecycle tests; no native parity claim.
use c6_sim::{
    action_space::{ActionFamily, Family},
    congress::{self as c, *},
    content::stock_ruleset,
    engine::{Command as EngineCommand, Simulator},
    ids::*,
    model::*,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;
fn fixture() -> (c6_sim::rules::Ruleset, Game) {
    fixture_with_speed(GameSpeed::Standard)
}
fn fixture_with_speed(game_speed: GameSpeed) -> (c6_sim::rules::Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            game_speed,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.turn = 15;
    game.world.era = Era::Modern;
    game.systems.congress.last_session = 1;
    game.systems.congress.last_any_session = 1;
    for (_, p) in game.players.iter_mut() {
        p.era = Era::Modern;
        p.gold.set_cents(50000);
        p.diplomatic_favor = 1000;
        p.met.extend([PlayerId(0), PlayerId(1), PlayerId(2)]);
    }
    (rules, game)
}
pub(super) fn command(
    rules: &c6_sim::rules::Ruleset,
    game: &mut Game,
    actor: u32,
    order: EmergencyCommand,
) {
    let proposing = matches!(order, EmergencyCommand::Propose { .. });
    let order = c::Command::Emergency(order);
    c::validate(rules, game, PlayerId(actor), &order).unwrap();
    c::apply(rules, game, PlayerId(actor), order);
    if proposing {
        game.turn += 1;
        c::on_round(rules, game);
        assert!(c::open_voting(rules, game, &mut Vec::new()));
        let competition = game.systems.congress.competitions.len() - 1;
        let kind = &game.systems.congress.competitions[competition].kind;
        let approve = kind.aid();
        let target = if approve {
            kind.victim()
        } else {
            kind.aggressor().unwrap()
        };
        command(
            rules,
            game,
            target.0,
            EmergencyCommand::Respond {
                competition,
                join: approve,
            },
        );
    }
}
#[test]
fn special_ballots_spend_actual_favor_and_expose_every_integer_count() {
    let (rules, mut game) = fixture();
    c::disaster(&mut game, PlayerId(0));
    command(
        &rules,
        &mut game,
        0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    let actor = PlayerId(1);
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let before = sim.game.rng.clone();
    let vote = EngineCommand::System(SystemCommand::Congress(c::Command::Emergency(
        EmergencyCommand::Vote {
            competition: 0,
            approve: true,
            votes: 7,
        },
    )));
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    assert!(view.optional_congress_options().is_empty());
    assert!(view.congress_options().iter().any(|family| {
        matches!(&family.choices, ActionFamily::CongressInvitation(options) if options.contains_votes(7))
            && family.choices.contains(&vote)
    }));
    assert!(view.allows(&vote).unwrap());
    assert_eq!(before, sim.game.rng);
    sim.execute(actor, vote.clone()).unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().diplomatic_favor, 790);
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), PlayerId(2));
    assert!(
        view.congress_options()
            .iter()
            .any(|family| family.choices.contains(&vote))
    );
    assert!(sim.validate(actor, &vote).is_err());
    let mut game = sim.game;
    assert!(
        c::validate(
            &rules,
            &game,
            PlayerId(1),
            &c::Command::Emergency(EmergencyCommand::Vote {
                competition: 0,
                approve: false,
                votes: 1
            })
        )
        .is_err()
    );
    let json = serde_json::to_string(&game).unwrap();
    let mut replay: Game = serde_json::from_str(&json).unwrap();
    for state in [&mut game, &mut replay] {
        command(
            &rules,
            state,
            2,
            EmergencyCommand::Vote {
                competition: 0,
                approve: false,
                votes: 2,
            },
        );
        assert!(state.systems.congress.competitions[0].started);
        assert_eq!(
            state.players.get(PlayerId(2)).unwrap().diplomatic_favor,
            1000
        );
    }
    assert_eq!(
        serde_json::to_string(&game).unwrap(),
        serde_json::to_string(&replay).unwrap()
    );
}
#[test]
fn special_ballot_price_bounds_and_refunds_follow_saved_speed() {
    let sponsor = PlayerId(0);
    let actor = PlayerId(1);
    let other = PlayerId(2);
    for (speed, cost) in [(GameSpeed::Quick, 6), (GameSpeed::Marathon, 30)] {
        let (rules, mut game) = fixture_with_speed(speed);
        c::disaster(&mut game, sponsor);
        command(
            &rules,
            &mut game,
            0,
            EmergencyCommand::Propose { opportunity: 0 },
        );
        assert_eq!(game.players.get(sponsor).unwrap().diplomatic_favor, 970);
        game.active_player = actor;
        game.players.get_mut(actor).unwrap().diplomatic_favor = cost;
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        let ballot = |approve, votes| {
            EngineCommand::System(SystemCommand::Congress(Command::Emergency(
                EmergencyCommand::Vote {
                    competition: 0,
                    approve,
                    votes,
                },
            )))
        };
        let view = sim.player_view().unwrap();
        let family = view
            .congress_options()
            .into_iter()
            .find(|family| matches!(family.choices, ActionFamily::CongressInvitation(_)))
            .unwrap();
        let json = serde_json::to_string(&family).unwrap();
        let restored: Family = serde_json::from_str(&json).unwrap();
        let ActionFamily::CongressInvitation(options) = &restored.choices else {
            panic!("expected a special session invitation family");
        };
        assert_eq!(options.max_votes, 2);
        assert_eq!(options.price.cost(2), i64::from(cost));
        for (count, accepted) in [(0, false), (1, true), (2, true), (3, false)] {
            assert_eq!(restored.choices.contains(&ballot(false, count)), accepted);
            assert_eq!(view.allows(&ballot(false, count)).unwrap(), accepted);
            assert_eq!(sim.validate(actor, &ballot(false, count)).is_ok(), accepted);
        }
        assert!(sim.execute(actor, ballot(false, 3)).is_err());
        assert_eq!(sim.game.players.get(actor).unwrap().diplomatic_favor, cost);
        sim.execute(actor, ballot(false, 2)).unwrap();
        assert_eq!(sim.game.players.get(actor).unwrap().diplomatic_favor, 0);
        let snapshot = sim.snapshot_json().unwrap();
        let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        let mut invalid = replay.game.clone();
        let saved_ballot = invalid.systems.congress.competitions[0]
            .ballots
            .get_mut(&actor)
            .unwrap();
        assert_eq!((saved_ballot.cost, saved_ballot.favor_before), (cost, cost));
        saved_ballot.cost -= 1;
        assert!(Simulator::new(sim.rules.clone(), invalid).is_err());
        for state in [&mut sim, &mut replay] {
            assert_eq!(state.game.active_player, other);
            state.execute(other, ballot(true, 3)).unwrap();
            assert!(state.game.systems.congress.competitions[0].started);
            assert_eq!(
                state.game.players.get(actor).unwrap().diplomatic_favor,
                cost
            );
        }
        assert_eq!(
            sim.snapshot_json().unwrap(),
            replay.snapshot_json().unwrap()
        );
    }
}
#[test]
fn rejected_special_session_and_aid_commands_preserve_state() {
    let (rules, mut game) = fixture();
    let rules = Arc::new(rules);
    let sponsor = PlayerId(0);
    let donor = PlayerId(1);
    let assert_rejected = |game: &Game, cmd: EmergencyCommand, expected: &str| {
        let actor = game.active_player;
        let command = c::Command::Emergency(cmd);
        let mut direct = game.clone();
        let before = serde_json::to_value(&direct).unwrap();
        assert_eq!(
            c::apply(&rules, &mut direct, actor, command.clone()),
            [format!("rejected Congress emergency: {expected}")]
        );
        assert_eq!(serde_json::to_value(&direct).unwrap(), before);

        let mut sim = Simulator::new(rules.clone(), game.clone()).unwrap();
        let before = sim.snapshot_json().unwrap();
        let command = EngineCommand::System(SystemCommand::Congress(command));
        let error = c6_sim::engine::Error::Invalid(expected.into());
        assert_eq!(sim.validate(actor, &command), Err(error.clone()));
        assert_eq!(sim.execute(actor, command).unwrap_err(), error);
        assert_eq!(sim.snapshot_json().unwrap(), before);
    };

    game.active_player = sponsor;
    c::disaster(&mut game, sponsor);
    assert_rejected(
        &game,
        EmergencyCommand::Propose { opportunity: 1 },
        "unknown emergency opportunity",
    );
    command(
        &rules,
        &mut game,
        sponsor.0,
        EmergencyCommand::Propose { opportunity: 0 },
    );

    game.active_player = donor;
    let vote = |competition, votes| EmergencyCommand::Vote {
        competition,
        approve: true,
        votes,
    };
    assert_rejected(
        &game,
        vote(1, 1),
        "Special Session voting is closed for this emergency",
    );
    assert_rejected(&game, vote(0, 0), "invalid or unaffordable emergency votes");
    assert_rejected(
        &game,
        vote(0, u32::MAX),
        "invalid or unaffordable emergency votes",
    );
    for actor in [donor.0, 2] {
        command(
            &rules,
            &mut game,
            actor,
            EmergencyCommand::Respond {
                competition: 0,
                join: true,
            },
        );
    }

    game.active_player = donor;
    let aid = |gold| EmergencyCommand::SendAid {
        competition: 0,
        gold,
    };
    let aid_error = "aid unavailable or unaffordable";
    assert_rejected(&game, aid(50_001), aid_error);
    game.players
        .get_mut(sponsor)
        .unwrap()
        .gold
        .set_cents(i32::MAX);
    assert_rejected(&game, aid(1), aid_error);
    game.players
        .get_mut(sponsor)
        .unwrap()
        .gold
        .set_cents(50_000);
    game.systems.congress.competitions[0]
        .scores
        .insert(donor, i64::MAX);
    assert_rejected(&game, aid(1), aid_error);
}

#[test]
fn full_aid_domain_conserves_gold_for_unsampled_fixed_point_contribution() {
    let (rules, mut game) = fixture();
    c::disaster(&mut game, PlayerId(0));
    command(
        &rules,
        &mut game,
        0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    for actor in [1, 2] {
        command(
            &rules,
            &mut game,
            actor,
            EmergencyCommand::Respond {
                competition: 0,
                join: true,
            },
        );
    }
    let member = PlayerId(1);
    game.active_player = member;
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let contribution = EngineCommand::System(SystemCommand::Congress(c::Command::Emergency(
        EmergencyCommand::SendAid {
            competition: 0,
            gold: 1234,
        },
    )));
    let view = sim.player_view().unwrap();
    let families = view.optional_congress_options();
    assert_eq!(families.len(), 1);
    let ActionFamily::CongressAid(options) = &families[0].choices else {
        panic!("expected an aid contribution family");
    };
    assert!(options.contains(1234));
    assert!(view.allows(&contribution).unwrap());
    let total: i32 = sim.game.players.iter().map(|(_, p)| p.gold.cents()).sum();
    sim.execute(member, contribution).unwrap();
    let mut game = sim.game;
    assert_eq!(
        total,
        game.players
            .iter()
            .map(|(_, p)| p.gold.cents())
            .sum::<i32>()
    );
    assert_eq!(
        game.systems.congress.competitions[0].scores[&PlayerId(1)],
        12_340
    );
    let recipient = PlayerId(0);
    let member = PlayerId(1);
    assert!(c::send_aid_project_allowed(&game, member));
    assert!(!c::send_aid_project_allowed(&game, recipient));
    let recipient_gold = game.players.get(recipient).unwrap().gold.cents();
    c::send_aid_project_completed(&mut game, recipient);
    c::send_aid_project_completed(&mut game, member);
    assert_eq!(
        game.systems.congress.competitions[0].scores[&member],
        212_340
    );
    assert_eq!(
        game.players.get(recipient).unwrap().gold.cents(),
        recipient_gold + 20_000
    );
    assert!(
        c::validate(
            &rules,
            &game,
            PlayerId(0),
            &c::Command::Emergency(EmergencyCommand::SendAid {
                competition: 0,
                gold: 1
            })
        )
        .is_err()
    );
    assert!(
        c::validate(
            &rules,
            &game,
            PlayerId(1),
            &c::Command::Emergency(EmergencyCommand::SendAid {
                competition: 0,
                gold: 0
            })
        )
        .is_err()
    );
}

#[test]
fn aid_variants_use_stock_brackets_for_validated_members() {
    for military in [false, true] {
        let (rules, mut game) = fixture();
        let beneficiary = PlayerId(0);
        let first = PlayerId(1);
        let second = PlayerId(2);
        for actor in [first, second] {
            let player = game.players.get_mut(actor).unwrap();
            player.civilization = "england".into();
            player.leader = "victoria".into();
        }
        if military {
            game.diplomacy.relation_mut(beneficiary, first).at_war = true;
            c6_sim::diplomacy::add_grievances(&mut game, beneficiary, first, 200, "test");
            c::war_declared(&mut game, beneficiary, first, 0);
        } else {
            c::disaster(&mut game, beneficiary);
        }
        command(
            &rules,
            &mut game,
            beneficiary.0,
            EmergencyCommand::Propose { opportunity: 0 },
        );
        for actor in [first, second] {
            command(
                &rules,
                &mut game,
                actor.0,
                EmergencyCommand::Respond {
                    competition: 0,
                    join: true,
                },
            );
        }
        let competition = &game.systems.congress.competitions[0];
        assert!(competition.started && competition.prepared_electorate);
        assert!(competition.kind.aid());
        for actor in [first, second] {
            c::send_aid_project_completed(&mut game, actor);
        }
        let before: Vec<_> = game
            .players
            .iter()
            .map(|(_, p)| (p.diplomatic_victory_points, p.diplomatic_favor))
            .collect();
        if military {
            game.players.get_mut(beneficiary).unwrap().alive = false;
            game.turn += 1;
            c::on_round(&rules, &mut game);
            assert!(!game.systems.congress.competitions[0].resolved);
            game.turn += 1;
            assert!(game.turn < game.systems.congress.competitions[0].deadline);
        } else {
            game.turn = game.systems.congress.competitions[0].deadline;
        }
        c::on_round(&rules, &mut game);
        assert!(game.systems.congress.competitions[0].resolved);
        assert_eq!(
            game.systems.congress.competitions[0].deadline,
            game.turn - 1
        );
        for ((actor, player), (points, favor)) in game.players.iter().zip(before) {
            let (expected_points, expected_favor) = match actor {
                PlayerId(1) => (2, 100),
                PlayerId(2) => (2, 50),
                _ => (0, 0),
            };
            assert_eq!(player.diplomatic_victory_points, points + expected_points);
            assert_eq!(player.diplomatic_favor, favor + expected_favor);
        }
        game.active_player = first;
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let view = sim.player_view().unwrap();
        let result = view.congress_emergencies().next().unwrap();
        assert!(result.resolved);
        assert_eq!(result.deadline, sim.game.turn - 1);
        let end = result.deadline;
        let game = &mut sim.game;
        game.players.get_mut(beneficiary).unwrap().alive = true;
        if military {
            // The same beneficiary remains locked out against a different aggressor.
            game.diplomacy.relation_mut(beneficiary, second).at_war = true;
            c6_sim::diplomacy::add_grievances(game, beneficiary, second, 200, "test");
        }
        for (turn, expected_opportunities) in [(end + 29, 1), (end + 30, 2)] {
            game.turn = turn;
            if military {
                c::war_declared(game, beneficiary, second, 0);
            } else {
                c::disaster(game, beneficiary);
            }
            assert_eq!(
                game.systems.congress.opportunities.len(),
                expected_opportunities
            );
        }
    }
}

#[test]
fn rejected_stock_aid_cooldown_starts_on_the_creation_turn() {
    let (rules, mut game) = fixture();
    let recipient = PlayerId(0);
    let created = game.turn;
    c::disaster(&mut game, recipient);
    command(
        &rules,
        &mut game,
        recipient.0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    for actor in [1, 2] {
        command(
            &rules,
            &mut game,
            actor,
            EmergencyCommand::Respond {
                competition: 0,
                join: false,
            },
        );
    }
    assert!(game.turn > created);
    let rejected = &game.systems.congress.competitions[0];
    assert!(rejected.resolved && !rejected.started);
    assert_eq!(rejected.deadline, created);
    for (turn, expected_opportunities) in [(created + 29, 1), (created + 30, 2)] {
        game.turn = turn;
        c::disaster(&mut game, recipient);
        assert_eq!(
            game.systems.congress.opportunities.len(),
            expected_opportunities
        );
    }
}

#[test]
fn aid_and_favor_use_the_same_sample_before_the_next_owner_activation() {
    let (rules, mut game) = fixture_with_speed(GameSpeed::Online);
    let recipient = PlayerId(0);
    let member = PlayerId(1);
    let outsider = PlayerId(2);
    c::disaster(&mut game, recipient);
    command(
        &rules,
        &mut game,
        recipient.0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    for (actor, approve, votes) in [(member, true, 2), (outsider, false, 1)] {
        command(
            &rules,
            &mut game,
            actor.0,
            EmergencyCommand::Vote {
                competition: 0,
                approve,
                votes,
            },
        );
    }
    game.systems.congress.competitions[0].deadline = game.turn + 2;
    game.active_player = recipient;
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let member_favor = sim.game.players.get(member).unwrap().diplomatic_favor;
    c6_sim::environment::record_resource_burn(&mut sim.game, member, "coal", 2);
    crate::owner_activation::next_activation(&mut sim, recipient);

    let sample = c6_sim::environment::carbon_round_sample(&sim.game).unwrap();
    assert_eq!(sample.changes[&member], 13);
    assert_eq!(sample.mean, 4);
    let competition = &sim.game.systems.congress.competitions[0];
    assert_eq!(competition.scores[&member], -3_000);
    assert!(!competition.resolved);
    assert_eq!(
        sim.game.players.get(member).unwrap().diplomatic_favor,
        member_favor - 3
    );

    c6_sim::environment::record_resource_burn(&mut sim.game, member, "coal", 2);
    crate::owner_activation::next_activation(&mut sim, recipient);
    let competition = &sim.game.systems.congress.competitions[0];
    assert_eq!(competition.scores[&member], -3_000);
    assert!(competition.resolved);
    assert!(!c::send_aid_project_allowed(&sim.game, member));
    sim.game.active_player = member;
    let view = sim.player_view().unwrap();
    assert!(
        view.optional_congress_options()
            .iter()
            .all(|family| !matches!(family.choices, ActionFamily::CongressAid(_)))
    );
    let contribution = EngineCommand::System(SystemCommand::Congress(c::Command::Emergency(
        EmergencyCommand::SendAid {
            competition: 0,
            gold: 1,
        },
    )));
    assert!(!view.allows(&contribution).unwrap());
    assert_eq!(
        sim.game.players.get(member).unwrap().diplomatic_favor,
        member_favor - 6
    );
}

#[test]
fn aid_round_uses_single_precision_before_truncating_whole_score() {
    let (rules, mut game) = fixture();
    let member = PlayerId(1);
    game.systems.environment.speed_percent = 1;
    game.systems
        .environment
        .emissions
        .insert(member, 157_286_420);
    game.systems.congress.competitions.push(Competition {
        kind: EmergencyKind::Aid {
            victim: PlayerId(0),
        },
        invited: vec![member],
        prepared_electorate: false,
        responses: [(member, true)].into(),
        scores: Default::default(),
        deadline: game.turn + 1,
        started: true,
        resolved: false,
        ballots: Default::default(),
        opens: game.turn - 1,
        announced: true,
        last_scored_turn: game.turn - 1,
        away_turns: 0,
        previous_open_borders: Default::default(),
    });
    c::on_round(&rules, &mut game);

    let sample = c6_sim::environment::carbon_round_sample(&game).unwrap();
    assert_eq!(sample.changes[&member] - sample.mean, 10_485_762);
    assert_eq!(
        game.systems.congress.competitions[0].scores[&member],
        -4_194_305_000
    );
}

#[test]
fn recipient_private_treasury_does_not_change_advertised_aid_space() {
    let (rules, mut game) = fixture();
    c::disaster(&mut game, PlayerId(0));
    command(
        &rules,
        &mut game,
        0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    for actor in [1, 2] {
        command(
            &rules,
            &mut game,
            actor,
            EmergencyCommand::Respond {
                competition: 0,
                join: true,
            },
        );
    }
    let donor = PlayerId(1);
    game.active_player = donor;
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let aid = EngineCommand::System(SystemCommand::Congress(c::Command::Emergency(
        EmergencyCommand::SendAid {
            competition: 0,
            gold: 1,
        },
    )));
    let advertised = |sim: &Simulator| {
        let view = sim.player_view().unwrap();
        assert!(view.allows(&aid).unwrap());
        let space = view.action_space().unwrap();
        assert!(matches!(
            space.availability(&aid),
            Some(c6_sim::action_space::Availability::Conditional { .. })
        ));
        serde_json::to_value(view.optional_congress_options()).unwrap()
    };
    assert!(sim.validate(donor, &aid).is_ok());
    let before = advertised(&sim);
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(i32::MAX);
    assert_eq!(advertised(&sim), before);
    assert!(sim.validate(donor, &aid).is_err());
}

fn enact(
    rules: &c6_sim::rules::Ruleset,
    game: &mut Game,
    resolution: Resolution,
    target: Target,
    side: Side,
) {
    game.phase = Phase::WorldCongress(c6_sim::congress::VotingSession::Regular);
    game.systems.congress.session = Some(Session {
        opened: game.turn,
        participants: vec![PlayerId(0), PlayerId(1), PlayerId(2)],
        agenda: vec![Agenda {
            resolution,
            ballots: Default::default(),
        }],
    });
    for actor in 0..3 {
        let command = c::Command::Vote {
            agenda: 0,
            side,
            target: target.clone(),
            votes: 1,
        };
        c::validate(rules, game, PlayerId(actor), &command).unwrap();
        c::apply(rules, game, PlayerId(actor), command);
    }
}
#[test]
fn enacted_arms_and_energy_change_authoritative_stock_and_production() {
    let (rules, mut game) = fixture();
    game.world.era = Era::Atomic;
    let arsenal = game.systems.air.arsenals.entry(PlayerId(1)).or_default();
    arsenal.nuclear = 3;
    arsenal.thermonuclear = 1;
    enact(
        &rules,
        &mut game,
        Resolution::ArmsControl,
        Target::Player(PlayerId(1)),
        Side::A,
    );
    for actor in 0..3 {
        let arsenal = &game.systems.air.arsenals[&PlayerId(actor)];
        assert_eq!((arsenal.nuclear, arsenal.thermonuclear), (3, 1));
    }
    enact(
        &rules,
        &mut game,
        Resolution::ArmsControl,
        Target::Player(PlayerId(1)),
        Side::B,
    );
    assert_eq!(game.systems.air.arsenals[&PlayerId(1)].nuclear, 0);
    assert_eq!(game.systems.air.arsenals[&PlayerId(0)].nuclear, 3);
    let key = "coal_power_plant";
    assert!(rules.buildings.contains_key(key));
    enact(
        &rules,
        &mut game,
        Resolution::GlobalEnergyTreaty,
        Target::Building(key.into()),
        Side::A,
    );
    let item = Production::Building(key.into());
    assert_eq!(c::production_percent(&rules, &game, &item), 100);
    enact(
        &rules,
        &mut game,
        Resolution::GlobalEnergyTreaty,
        Target::Building(key.into()),
        Side::B,
    );
    assert!(!c::production_allowed(&rules, &game, &item));
    game.turn = game.systems.congress.active.last().unwrap().expires;
    assert!(c::production_allowed(&rules, &game, &item));
}
#[test]
fn staged_scored_lifecycle_preserves_deadlines_and_mechanical_prizes() {
    let (rules, mut game) = fixture();
    let before: Vec<_> = game
        .players
        .iter()
        .map(|(_, p)| p.diplomatic_victory_points)
        .collect();
    assert!(Resolution::ScoredCompetition(ScoredKind::WorldsFair).supported());
    game.systems.congress.scored.push(ScoredCompetition {
        kind: ScoredKind::WorldsFair,
        opened: game.turn,
        deadline: game.turn + 30,
        members: vec![PlayerId(0), PlayerId(1), PlayerId(2)],
        scores: [(PlayerId(0), 0), (PlayerId(1), 0), (PlayerId(2), 0)]
            .into_iter()
            .collect(),
        last_scored_turn: game.turn,
        resolved: false,
    });
    assert_eq!(
        before,
        game.players
            .iter()
            .map(|(_, p)| p.diplomatic_victory_points)
            .collect::<Vec<_>>()
    );
    assert_eq!(game.systems.congress.scored.len(), 1);
    c::on_gp_points(
        &mut game,
        PlayerId(0),
        c6_sim::culture::Class::Scientist,
        1000,
    );
    c::on_gp_points(&mut game, PlayerId(1), c6_sim::culture::Class::Writer, 500);
    let chosen = rules
        .civics
        .iter()
        .find(|(key, d)| {
            !game.players.get(PlayerId(1)).unwrap().civics.contains(*key)
                && d.prerequisites
                    .iter()
                    .all(|k| game.players.get(PlayerId(1)).unwrap().civics.contains(k))
        })
        .unwrap()
        .0
        .clone();
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .civic_research
        .selected = Some(chosen.clone().into());
    let deadline = game.systems.congress.scored[0].deadline;
    game.turn = deadline - 1;
    c::on_round(&rules, &mut game);
    assert!(!game.systems.congress.scored[0].resolved);
    let saved = serde_json::to_string(&game).unwrap();
    let mut replay: Game = serde_json::from_str(&saved).unwrap();
    for state in [&mut game, &mut replay] {
        state.turn = deadline;
        c::on_round(&rules, state);
        assert!(state.systems.congress.scored[0].resolved);
        assert_eq!(
            state
                .players
                .get(PlayerId(0))
                .unwrap()
                .diplomatic_victory_points,
            1
        );
        assert_eq!(c::great_person_cost_credit(state, PlayerId(0)), 10000);
        assert!(
            state
                .players
                .get(PlayerId(1))
                .unwrap()
                .civics
                .contains(&chosen)
        );
        assert_eq!(
            state
                .players
                .get(PlayerId(2))
                .unwrap()
                .diplomatic_victory_points,
            0
        );
    }
    assert_eq!(
        serde_json::to_string(&game).unwrap(),
        serde_json::to_string(&replay).unwrap()
    );
}
#[test]
fn scheduled_special_session_never_supplies_policy_votes() {
    let (rules, mut game) = fixture();
    c::disaster(&mut game, PlayerId(0));
    let proposal = EngineCommand::System(SystemCommand::Congress(c::Command::Emergency(
        EmergencyCommand::Propose { opportunity: 0 },
    )));
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), PlayerId(0));
    assert!(view.allows(&proposal).unwrap());
    sim.execute(PlayerId(0), proposal.clone()).unwrap();
    assert!(sim.game.systems.congress.competitions.is_empty());
    let view = sim.player_view().unwrap();
    assert!(view.congress_options().is_empty());
    assert!(view.congress_emergencies().next().is_none());

    sim.game.turn += 1;
    c::on_round(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert!(view.congress_options().is_empty());
    assert!(view.congress_emergencies().next().is_none());

    assert!(c::open_voting(&sim.rules, &mut sim.game, &mut Vec::new()));
    sim.execute(
        PlayerId(0),
        EngineCommand::System(SystemCommand::Congress(c::Command::Emergency(
            EmergencyCommand::Respond {
                competition: 0,
                join: true,
            },
        ))),
    )
    .unwrap();
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), PlayerId(1));
    assert!(view.optional_congress_options().is_empty());
    assert_eq!(view.congress_resolution(0), None);
    assert!(!view.allows(&proposal).unwrap());
    assert_eq!(
        view.congress_options()
            .iter()
            .filter(|family| matches!(family.choices, ActionFamily::CongressInvitation(_)))
            .count(),
        1
    );
    assert_eq!(view.congress_emergencies().count(), 1);
    let competition = &sim.game.systems.congress.competitions[0];
    assert!(!competition.started);
    assert!(competition.responses.is_empty());
    assert!(competition.ballots[&PlayerId(0)].approve);
    assert!(c::pending_decision(&sim.rules, &sim.game, PlayerId(1)).is_some());
}
#[test]
fn religious_opportunity_keeps_the_sponsor_roster_through_diplomacy_changes() {
    let (rules, mut game) = fixture();
    let victim = PlayerId(0);
    let sponsor = PlayerId(1);
    let aggressor = PlayerId(2);
    let city = game.cities.insert(City {
        owner: victim,
        founder: victim,
        population: 4,
        ..Default::default()
    });
    let lost_faith = game.world.religions.insert(Religion {
        founder: victim,
        holy_city: Some(city),
        ..Default::default()
    });
    let imposed_faith = game.world.religions.insert(Religion {
        founder: aggressor,
        ..Default::default()
    });
    let sponsor_faith = game.world.religions.insert(Religion {
        founder: sponsor,
        ..Default::default()
    });
    game.players.get_mut(victim).unwrap().religion = Some(lost_faith);
    game.players.get_mut(sponsor).unwrap().religion = Some(sponsor_faith);
    game.players.get_mut(sponsor).unwrap().met.remove(&victim);
    c6_sim::religion::force_majority(&mut game, city, lost_faith);
    c6_sim::religion::force_majority(&mut game, city, imposed_faith);
    assert_eq!(
        game.systems.congress.opportunities[0].eligible_proposers,
        [victim, sponsor]
    );
    let request = c::Command::Emergency(EmergencyCommand::Propose { opportunity: 0 });
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let available = |sim: &Simulator| {
        let view = sim.player_view().unwrap();
        let proposal = EngineCommand::System(SystemCommand::Congress(request.clone()));
        let advertised = view
            .optional_congress_options()
            .iter()
            .any(|family| family.choices.contains(&proposal));
        assert_eq!(advertised, view.allows(&proposal).unwrap());
        assert_eq!(
            advertised,
            c::validate(&sim.rules, &sim.game, view.player(), &request).is_ok()
        );
        advertised
    };
    assert!(available(&sim));
    sim.game.active_player = aggressor;
    assert!(!available(&sim));
    sim.game.active_player = sponsor;
    assert!(available(&sim));
    sim.game
        .players
        .get_mut(sponsor)
        .unwrap()
        .met
        .remove(&aggressor);
    assert!(!available(&sim));
    sim.game
        .players
        .get_mut(sponsor)
        .unwrap()
        .met
        .insert(aggressor);
    sim.game
        .diplomacy
        .relation_mut(sponsor, aggressor)
        .friendship = true;
    assert!(available(&sim));
    assert_eq!(
        sim.game.systems.congress.opportunities[0].eligible_proposers,
        [victim, sponsor]
    );
    sim.game
        .diplomacy
        .relation_mut(sponsor, aggressor)
        .friendship = false;

    c6_sim::religion::force_majority(&mut sim.game, city, lost_faith);
    assert!(available(&sim));
    c6_sim::religion::force_majority(&mut sim.game, city, imposed_faith);
    assert_eq!(sim.game.systems.congress.opportunities.len(), 1);
    let before = sim.game.players.get(sponsor).unwrap().diplomatic_favor;
    command(
        &sim.rules,
        &mut sim.game,
        sponsor.0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    assert_eq!(
        sim.game.players.get(sponsor).unwrap().diplomatic_favor,
        before - 30
    );
    assert_eq!(
        sim.game.systems.congress.competitions[0].invited,
        vec![victim, sponsor]
    );
    assert_eq!(sim.player_view().unwrap().player(), victim);
    assert!(!available(&sim));
}

#[test]
fn rejected_religious_emergency_retires_ten_turns_after_its_trigger() {
    let (rules, mut game) = fixture_with_speed(GameSpeed::Online);
    let [victim, sponsor, target] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    let city = game.cities.insert(City {
        owner: victim,
        founder: victim,
        population: 4,
        ..Default::default()
    });
    let old = game.world.religions.insert(Religion {
        founder: victim,
        holy_city: Some(city),
        ..Default::default()
    });
    game.world.religions.insert(Religion {
        founder: sponsor,
        ..Default::default()
    });
    let imposed = game.world.religions.insert(Religion {
        founder: target,
        ..Default::default()
    });
    let retrigger = |game: &mut Game| {
        c6_sim::religion::force_majority(game, city, old);
        c6_sim::religion::force_majority(game, city, imposed);
    };
    let trigger_turn = game.turn;
    retrigger(&mut game);
    assert_eq!(game.systems.congress.opportunities.len(), 1);
    game.turn += 4;
    command(
        &rules,
        &mut game,
        victim.0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    for actor in [victim, sponsor] {
        command(
            &rules,
            &mut game,
            actor.0,
            EmergencyCommand::Respond {
                competition: 0,
                join: false,
            },
        );
    }
    assert!(game.systems.congress.competitions[0].resolved);
    assert!(!game.systems.congress.competitions[0].started);

    // An old resolved competition has no saved trigger or retirement history.
    let mut old_snapshot = serde_json::to_value(&game).unwrap();
    old_snapshot["systems"]["congress"]
        .as_object_mut()
        .unwrap()
        .remove("stock_emergencies");
    let mut legacy: Game = serde_json::from_value(old_snapshot).unwrap();
    c::validate_state(&rules, &legacy).unwrap();
    retrigger(&mut legacy);
    assert_eq!(legacy.systems.congress.opportunities.len(), 2);

    game.turn = trigger_turn + 9;
    c::on_round(&rules, &mut game);
    retrigger(&mut game);
    assert_eq!(game.systems.congress.opportunities.len(), 1);
    game.turn += 1;
    retrigger(&mut game);
    assert_eq!(game.systems.congress.opportunities.len(), 1);
    c::on_round(&rules, &mut game);
    retrigger(&mut game);
    assert_eq!(game.systems.congress.opportunities.len(), 2);
}

#[test]
fn city_state_emergency_retires_on_the_round_after_its_deadline() {
    let (rules, mut game) = fixture_with_speed(GameSpeed::Quick);
    let [first, second, target] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    let city_state = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    let city = game.cities.insert(City {
        owner: target,
        founder: city_state,
        ..Default::default()
    });
    game.players.get_mut(city_state).unwrap().capital_identity =
        Some(c6_sim::capital::CapitalIdentity {
            first_founded_plot: PlotId(0),
            domination_city: city,
        });
    for actor in [first, second] {
        game.players
            .get_mut(actor)
            .unwrap()
            .envoys
            .insert(city_state, 1);
    }
    let retrigger = |game: &mut Game| c::city_captured(&rules, game, city, city_state, target);
    retrigger(&mut game);
    command(
        &rules,
        &mut game,
        first.0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    for actor in [first, second] {
        command(
            &rules,
            &mut game,
            actor.0,
            EmergencyCommand::Respond {
                competition: 0,
                join: true,
            },
        );
    }
    let deadline = game.turn + 26;
    assert_eq!(game.systems.congress.competitions[0].deadline, deadline);

    let snapshot = serde_json::to_string(&game).unwrap();
    let mut averted: Game = serde_json::from_str(&snapshot).unwrap();
    c::validate_state(&rules, &averted).unwrap();
    averted.cities.get_mut(city).unwrap().owner = city_state;
    averted.turn += 1;
    let events = c::on_round(&rules, &mut averted);
    assert!(events.iter().any(|event| event == "Emergency averted"));
    let competition = &averted.systems.congress.competitions[0];
    assert!(competition.resolved);
    assert!(!competition.started);
    assert_eq!(competition.responses.get(&first), Some(&true));
    assert!(competition.scores.is_empty());
    assert!(averted.systems.congress.emergency_results.is_empty());
    assert!(
        !averted
            .diplomacy
            .relation(first, target)
            .is_some_and(|r| r.at_war)
    );
    averted.cities.get_mut(city).unwrap().owner = target;
    retrigger(&mut averted);
    assert_eq!(averted.systems.congress.opportunities.len(), 1);
    averted.turn += 1;
    c::on_round(&rules, &mut averted);
    retrigger(&mut averted);
    assert_eq!(averted.systems.congress.opportunities.len(), 2);

    let mut empty: Game = serde_json::from_str(&snapshot).unwrap();
    for actor in [first, second] {
        empty.players.get_mut(actor).unwrap().alive = false;
    }
    empty.turn += 1;
    let events = c::on_round(&rules, &mut empty);
    let competition = &empty.systems.congress.competitions[0];
    assert!(competition.resolved);
    assert!(!competition.started);
    assert!(empty.systems.congress.emergency_results.is_empty());
    assert!(!events.iter().any(|event| event == "Emergency averted"));

    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert!(game.systems.congress.competitions[0].started);
    assert!(!game.systems.congress.competitions[0].resolved);
    game.turn = deadline - 1;
    c::on_round(&rules, &mut game);
    assert!(!game.systems.congress.competitions[0].resolved);
    game.turn = deadline;
    c::on_round(&rules, &mut game);
    assert!(game.systems.congress.competitions[0].resolved);
    assert!(!game.systems.congress.emergency_results[0].members_won);
    retrigger(&mut game);
    assert_eq!(game.systems.congress.opportunities.len(), 1);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    retrigger(&mut game);
    assert_eq!(game.systems.congress.opportunities.len(), 2);
}

#[test]
fn religious_emergency_needs_sixteen_actual_consecutive_rounds() {
    let (rules, mut game) = fixture();
    let city = game.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        population: 4,
        ..Default::default()
    });
    let old = game.world.religions.insert(Religion {
        founder: PlayerId(0),
        holy_city: Some(city),
        ..Default::default()
    });
    let new = game.world.religions.insert(Religion {
        founder: PlayerId(2),
        ..Default::default()
    });
    game.players.get_mut(PlayerId(0)).unwrap().religion = Some(old);
    let third = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        ..Default::default()
    });
    game.players.get_mut(PlayerId(1)).unwrap().religion = Some(third);
    c6_sim::religion::force_majority(&mut game, city, old);
    c6_sim::religion::force_majority(&mut game, city, new);
    command(
        &rules,
        &mut game,
        0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    for actor in [0, 1] {
        command(
            &rules,
            &mut game,
            actor,
            EmergencyCommand::Respond {
                competition: 0,
                join: true,
            },
        );
    }
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert!(
        !game
            .diplomacy
            .relation(PlayerId(1), PlayerId(2))
            .is_some_and(|relation| relation.at_war)
    );
    c::record_emergency_contribution(&mut game, PlayerId(1), PlayerId(2), 1);
    c6_sim::religion::force_majority(&mut game, city, old);
    for _ in 0..15 {
        game.turn += 1;
        c::on_round(&rules, &mut game);
    }
    assert!(!game.systems.congress.competitions[0].resolved);
    let before = game.players.get(PlayerId(1)).unwrap().diplomatic_favor;
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert!(game.systems.congress.competitions[0].resolved);
    assert_eq!(
        game.players.get(PlayerId(1)).unwrap().diplomatic_favor,
        before + 100
    );
}

#[test]
fn aid_target_ballot_is_one_sided_and_cannot_start_an_emergency_without_invitee_support() {
    let (rules, mut game) = fixture();
    let target = PlayerId(0);
    let invitee = PlayerId(1);
    let outsider = PlayerId(2);
    game.players.get_mut(target).unwrap().met.remove(&target);
    game.players.get_mut(invitee).unwrap().met.remove(&target);
    c::disaster(&mut game, target);
    c::apply(
        &rules,
        &mut game,
        target,
        c::Command::Emergency(EmergencyCommand::Propose { opportunity: 0 }),
    );
    let mut queued = serde_json::to_value(&game).unwrap();
    queued["systems"]["congress"]["queued_emergencies"][0]["invited"] =
        serde_json::json!([outsider]);
    let mut game: Game = serde_json::from_value(queued).unwrap();
    game.turn += 1;
    c::on_round(&rules, &mut game);
    game.players.get_mut(invitee).unwrap().met.insert(target);
    game.players.get_mut(outsider).unwrap().met.remove(&target);
    assert!(c::open_voting(&rules, &mut game, &mut Vec::new()));
    assert_eq!(game.systems.congress.competitions[0].invited, [invitee]);

    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let vote = |approve, votes| {
        EngineCommand::System(SystemCommand::Congress(c::Command::Emergency(
            EmergencyCommand::Vote {
                competition: 0,
                approve,
                votes,
            },
        )))
    };
    let respond = |join| {
        EngineCommand::System(SystemCommand::Congress(c::Command::Emergency(
            EmergencyCommand::Respond {
                competition: 0,
                join,
            },
        )))
    };
    let view = sim.player_view().unwrap();
    let families = view.congress_options();
    let family = families
        .iter()
        .find(|family| matches!(family.choices, ActionFamily::CongressInvitation(_)))
        .unwrap();
    for (approve, allowed) in [(false, false), (true, true)] {
        assert_eq!(family.choices.contains(&vote(approve, 4)), allowed);
        assert_eq!(view.allows(&vote(approve, 4)).unwrap(), allowed);
        assert_eq!(view.allows(&respond(approve)).unwrap(), allowed);
        assert_eq!(sim.validate(target, &vote(approve, 4)).is_ok(), allowed);
    }
    let mut rng = sim.game.rng.policy.clone();
    for _ in 0..12 {
        let sampled = family.choices.sample(&mut rng).unwrap();
        assert!(matches!(
            sampled,
            EngineCommand::System(SystemCommand::Congress(c::Command::Emergency(
                EmergencyCommand::Vote { approve: true, .. }
            )))
        ));
    }
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(target, vote(false, 4)).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let favor = sim.game.players.get(target).unwrap().diplomatic_favor;
    sim.execute(target, vote(true, 4)).unwrap();
    assert_eq!(sim.game.active_player, invitee);
    let c = &sim.game.systems.congress.competitions[0];
    assert!(c.ballots[&target].approve);
    assert!(c.responses.is_empty());
    assert!(c.scores.is_empty());

    let snapshot = sim.snapshot_json().unwrap();
    let mut invalid = sim.game.clone();
    invalid.systems.congress.competitions[0]
        .ballots
        .get_mut(&target)
        .unwrap()
        .approve = false;
    assert!(Simulator::new(sim.rules.clone(), invalid).is_err());
    let mut invalid = sim.game.clone();
    invalid.systems.congress.competitions[0]
        .responses
        .insert(target, true);
    assert!(Simulator::new(sim.rules.clone(), invalid).is_err());
    let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
    sim.execute(invitee, vote(false, 1)).unwrap();
    let c = &sim.game.systems.congress.competitions[0];
    assert!(c.resolved);
    assert!(!c.started);
    assert!(c.scores.is_empty());
    assert_eq!(
        sim.game.players.get(target).unwrap().diplomatic_favor,
        favor
    );
    let mut invalid = sim.game.clone();
    invalid.systems.congress.competitions[0]
        .ballots
        .remove(&invitee);
    assert!(Simulator::new(sim.rules, invalid).is_err());
}

#[test]
fn older_open_special_session_preserves_its_voter_and_cast_ballot() {
    let (rules, mut game) = fixture();
    let target = PlayerId(0);
    let invitee = PlayerId(1);
    let other = PlayerId(2);
    c::disaster(&mut game, target);
    c::apply(
        &rules,
        &mut game,
        target,
        c::Command::Emergency(EmergencyCommand::Propose { opportunity: 0 }),
    );
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert!(c::open_voting(&rules, &mut game, &mut Vec::new()));
    let vote = |approve, votes| {
        c::Command::Emergency(EmergencyCommand::Vote {
            competition: 0,
            approve,
            votes,
        })
    };
    c::apply(&rules, &mut game, other, vote(false, 1));
    game.active_player = invitee;
    game.players.get_mut(invitee).unwrap().met.remove(&target);
    let rng = game.rng.clone();
    let mut old = serde_json::to_value(&game).unwrap();
    old["systems"]["congress"]["competitions"][0]
        .as_object_mut()
        .unwrap()
        .remove("prepared_electorate");

    let game: Game = serde_json::from_value(old).unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    assert_eq!(sim.game.active_player, invitee);
    assert_eq!(sim.game.rng, rng);
    assert!(c::validate(&sim.rules, &sim.game, target, &vote(true, 1)).is_err());
    sim.execute(
        invitee,
        EngineCommand::System(SystemCommand::Congress(vote(true, 2))),
    )
    .unwrap();
    let c = &sim.game.systems.congress.competitions[0];
    assert!(c.started);
    assert!(!c.responses[&other]);
    assert_eq!(c.ballots[&other].votes, 1);
}

#[test]
fn military_aid_invites_the_aggressor_and_contact_is_with_the_beneficiary() {
    let (rules, mut game) = fixture();
    let beneficiary = PlayerId(0);
    let aggressor = PlayerId(1);
    let third = PlayerId(2);
    game.players.get_mut(aggressor).unwrap().team = Some(4);
    game.players.get_mut(beneficiary).unwrap().team = Some(4);
    game.players.get_mut(third).unwrap().met.remove(&aggressor);
    game.players
        .get_mut(beneficiary)
        .unwrap()
        .met
        .remove(&beneficiary);
    game.diplomacy.relation_mut(beneficiary, aggressor).at_war = true;
    c6_sim::diplomacy::add_grievances(&mut game, beneficiary, aggressor, 200, "test");
    c::war_declared(&mut game, beneficiary, aggressor, 0);
    command(
        &rules,
        &mut game,
        beneficiary.0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    let c = &game.systems.congress.competitions[0];
    assert!(matches!(c.kind, EmergencyKind::MilitaryAid { .. }));
    assert_eq!(c.invited, [aggressor, third]);
    assert!(c.ballots[&beneficiary].approve);
    assert!(!c.responses.contains_key(&beneficiary));
}

#[test]
fn religious_emergency_targets_the_religion_founder_even_if_another_player_converted_the_city() {
    let (rules, mut game) = fixture();
    let victim = PlayerId(0);
    let converter = PlayerId(1);
    let founder = PlayerId(2);
    let city = game.cities.insert(City {
        owner: victim,
        founder: victim,
        population: 4,
        ..Default::default()
    });
    let old = game.world.religions.insert(Religion {
        founder: victim,
        holy_city: Some(city),
        ..Default::default()
    });
    let imposed = game.world.religions.insert(Religion {
        founder,
        ..Default::default()
    });
    game.world.religions.insert(Religion {
        founder: converter,
        ..Default::default()
    });
    game.players.get_mut(converter).unwrap().religion = Some(imposed);
    c6_sim::religion::force_majority(&mut game, city, old);
    c6_sim::religion::force_majority_by(&mut game, converter, city, imposed);
    assert_eq!(
        game.systems.congress.opportunities[0].kind.aggressor(),
        Some(founder)
    );
    let proposal = c::Command::Emergency(EmergencyCommand::Propose { opportunity: 0 });
    c::validate(&rules, &game, victim, &proposal).unwrap();
    c::apply(&rules, &mut game, victim, proposal);
    let mut invalid = serde_json::to_value(&game).unwrap();
    invalid["systems"]["congress"]["queued_emergencies"][0]["kind"]["Religious"]["religion"] =
        serde_json::json!(u32::MAX);
    let invalid: Game = serde_json::from_value(invalid).unwrap();
    assert_eq!(
        c::validate_state(&rules, &invalid),
        Err("pending Special Session request has no valid voting target".into())
    );
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert!(c::open_voting(&rules, &mut game, &mut Vec::new()));
    assert_eq!(
        game.systems.congress.competitions[0].invited,
        [victim, converter]
    );
    for (actor, approve, allowed) in [
        (founder, true, false),
        (founder, false, true),
        (converter, true, true),
        (converter, false, true),
    ] {
        let order = c::Command::Emergency(EmergencyCommand::Vote {
            competition: 0,
            approve,
            votes: 1,
        });
        assert_eq!(c::validate(&rules, &game, actor, &order).is_ok(), allowed);
    }
}

#[test]
fn holy_city_loss_uses_the_last_majority_after_a_gap_and_the_current_city_owner() {
    let (rules, mut game) = fixture();
    let [owner, third_party, target] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        population: 5,
        ..Default::default()
    });
    let own = game.world.religions.insert(Religion {
        founder: owner,
        holy_city: Some(city),
        ..Default::default()
    });
    let incoming = game.world.religions.insert(Religion {
        founder: target,
        ..Default::default()
    });
    c6_sim::religion::force_majority(&mut game, city, own);
    // Both religions have two followers, below half of the city's population.
    c6_sim::religion::add_pressure(&mut game, city, incoming, 1_500);
    assert_eq!(
        c6_sim::religion::majority(game.cities.get(city).unwrap()),
        None
    );
    c6_sim::religion::add_pressure(&mut game, city, incoming, 0);
    assert_eq!(game.systems.religion.last_majority[&city], own);
    assert!(game.systems.congress.opportunities.is_empty());

    let state = serde_json::to_value(&game).unwrap();
    let mut restored: Game = serde_json::from_value(state).unwrap();
    restored.world.religions.insert(Religion {
        founder: third_party,
        ..Default::default()
    });
    let mut captured = restored.clone();
    captured.cities.get_mut(city).unwrap().owner = third_party;
    c6_sim::religion::force_majority(&mut captured, city, incoming);
    assert!(captured.systems.congress.opportunities.is_empty());

    let mut too_few = game;
    c6_sim::religion::force_majority(&mut too_few, city, incoming);
    assert!(too_few.systems.congress.opportunities.is_empty());

    c6_sim::religion::force_majority(&mut restored, city, incoming);
    assert_eq!(restored.systems.congress.opportunities.len(), 1);
    let proposal = c::Command::Emergency(EmergencyCommand::Propose { opportunity: 0 });
    assert!(c::validate(&rules, &restored, third_party, &proposal).is_ok());
}

#[test]
fn legacy_stock_aid_enrollment_uses_saved_score_keys() {
    let (rules, mut game) = fixture();
    let [recipient, former, enrolled] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    c::disaster(&mut game, recipient);
    command(
        &rules,
        &mut game,
        recipient.0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    for actor in [former, enrolled] {
        command(
            &rules,
            &mut game,
            actor.0,
            EmergencyCommand::Respond {
                competition: 0,
                join: true,
            },
        );
    }
    let contest = &mut game.systems.congress.competitions[0];
    contest.scores.remove(&former);
    assert_eq!(contest.responses.get(&former), Some(&true));
    let mut save = serde_json::to_value(game).unwrap();
    save["systems"]["congress"]
        .as_object_mut()
        .unwrap()
        .remove("stock_aid_members")
        .unwrap();
    let game: Game = serde_json::from_value(save).unwrap();
    c::validate_state(&rules, &game).unwrap();
    assert!(!c::send_aid_project_allowed(&game, former));
    assert!(c::send_aid_project_allowed(&game, enrolled));

    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let view = sim.player_view().unwrap();
    let aid = view.congress_emergencies().next().unwrap();
    assert_eq!(aid.members, [enrolled]);
    assert_eq!(
        aid.standings.unwrap()[&enrolled],
        CompetitionStanding::Unranked
    );
}
