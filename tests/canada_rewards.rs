//! Independent public-rule completion rewards, not native parity.
use c6_sim::{
    civilization::{Ability, traits::Trait},
    congress::{self as c, Competition, EmergencyKind, ScoredCompetition, ScoredKind},
    content::stock_ruleset,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};

fn fixture() -> (Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 32,
            height: 20,
            major_players: 8,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.turn = 20;
    game.systems.congress.last_session = 20;
    for (_, p) in game.players.iter_mut() {
        p.civilization = "canada".into();
        p.leader = "wilfrid_laurier".into();
        p.diplomatic_favor = 0;
        p.gold.set_cents(100_000);
    }
    let religion = game.world.religions.insert(Religion {
        founder: PlayerId(6),
        name: "Test religion".into(),
        ..Default::default()
    });
    assert_eq!(religion, ReligionId(0));
    game.players.get_mut(PlayerId(6)).unwrap().religion = Some(religion);
    (rules, game)
}
fn scored(game: &mut Game, kind: ScoredKind, deadline: u32, scores: &[i64]) {
    game.systems.congress.scored.push(ScoredCompetition {
        kind,
        opened: 19,
        deadline,
        members: (0..8).map(PlayerId).collect(),
        scores: scores
            .iter()
            .enumerate()
            .map(|(i, &s)| (PlayerId(i as u32), s))
            .collect(),
        last_scored_turn: game.turn,
        resolved: false,
    });
}
fn peace(game: &mut Game) {
    scored(game, ScoredKind::NobelPeace, 100, &[0; 8]);
}
fn favor(game: &Game, id: u32) -> i32 {
    game.players.get(PlayerId(id)).unwrap().diplomatic_favor
}
fn peace_score(game: &Game, id: u32) -> i64 {
    game.systems
        .congress
        .scored
        .iter()
        .find(|s| s.kind == ScoredKind::NobelPeace)
        .unwrap()
        .scores[&PlayerId(id)]
}
fn emergency(game: &mut Game, kind: EmergencyKind, scores: &[i64]) {
    game.systems.congress.competitions.push(Competition {
        kind,
        invited: (0..scores.len() as u32).map(PlayerId).collect(),
        prepared_electorate: false,
        responses: (0..scores.len() as u32)
            .map(|i| (PlayerId(i), true))
            .collect(),
        scores: scores
            .iter()
            .enumerate()
            .map(|(i, &s)| (PlayerId(i as u32), s))
            .collect(),
        deadline: 21,
        started: true,
        resolved: false,
        ballots: Default::default(),
        opens: 19,
        announced: true,
        last_scored_turn: game.turn,
        away_turns: 0,
        previous_open_borders: Default::default(),
    });
}
fn city(game: &mut Game, owner: u32) -> CityId {
    let plot = game
        .units
        .get(game.players.get(PlayerId(owner)).unwrap().units[0])
        .unwrap()
        .plot;
    let id = game.cities.insert(City {
        owner: PlayerId(owner),
        founder: PlayerId(owner),
        plot,
        population: 1,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    game.players
        .get_mut(PlayerId(owner))
        .unwrap()
        .cities
        .push(id);
    game.board.get_mut(plot).unwrap().city = Some(id);
    game.board.get_mut(plot).unwrap().owner = Some(PlayerId(owner));
    id
}

#[test]
fn scored_tiers_use_installed_trait_and_score_rewards_after_sampling() {
    let (mut rules, mut game) = fixture();
    // Same reward tiers, custom identity inherits the installed trait. Leader name is immaterial.
    let custom = rules.civilizations["canada"].clone();
    rules
        .civilizations
        .insert("custom_peacemaker".into(), custom);
    game.players.get_mut(PlayerId(2)).unwrap().civilization = "custom_peacemaker".into();
    game.players.get_mut(PlayerId(1)).unwrap().civilization = "england".into();
    game.players.get_mut(PlayerId(1)).unwrap().leader = "victoria".into();
    peace(&mut game);
    scored(
        &mut game,
        ScoredKind::ClimateAccords,
        21,
        &[80, 70, 60, 50, 40, 30, 20, 0],
    );
    game.turn = 21;
    c::on_round(&rules, &mut game);
    // Gold includes silver; silver=100 source, bronze=50 source. Rank > half and zero get none.
    for (id, expected) in [(0, 200), (1, 100), (2, 100), (3, 100), (4, 0), (7, 0)] {
        assert_eq!(favor(&game, id), expected);
        assert_eq!(peace_score(&game, id), 0);
    }
    assert_eq!(
        game.players
            .get(PlayerId(0))
            .unwrap()
            .diplomatic_victory_points,
        2
    );
    let snapshot = serde_json::to_string(&game).unwrap();
    c::on_round(&rules, &mut game);
    assert_eq!(serde_json::to_string(&game).unwrap(), snapshot);
    for actor in [PlayerId(0), PlayerId(1)] {
        c6_sim::systems::on_player_turn(&rules, &mut game, actor);
        assert_eq!(peace_score(&game, actor.0), 0);
    }
    c::on_round(&rules, &mut game);
    assert_eq!(peace_score(&game, 0), 0);
    assert_eq!(peace_score(&game, 1), 0);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(peace_score(&game, 0), 200_000);
    assert_eq!(peace_score(&game, 1), 100_000);
}

#[test]
fn removing_trait_changes_pending_payout_without_stored_eligibility() {
    let (mut rules, mut game) = fixture();
    scored(
        &mut game,
        ScoredKind::WorldGames,
        21,
        &[80, 70, 60, 50, 40, 30, 20, 0],
    );
    rules
        .civilizations
        .get_mut("canada")
        .unwrap()
        .abilities
        .retain(|a| !matches!(a, Ability::Rule(Trait::FourFacesPeace)));
    game.turn = 21;
    c::on_round(&rules, &mut game);
    assert_eq!(favor(&game, 0), 50);
    assert_eq!(favor(&game, 1), 50);
    assert_eq!(favor(&game, 2), 0); // bronze has tourism, no invented favor
}

#[test]
fn favor_cap_reports_only_the_real_gain_to_nobel_peace() {
    let (rules, mut game) = fixture();
    game.players.get_mut(PlayerId(0)).unwrap().diplomatic_favor = i32::MAX - 17;
    game.players.get_mut(PlayerId(1)).unwrap().diplomatic_favor = i32::MAX;
    for actor in [PlayerId(0), PlayerId(1)] {
        c6_sim::systems::on_player_turn(&rules, &mut game, actor);
    }
    c::on_round(&rules, &mut game);
    peace(&mut game);
    scored(
        &mut game,
        ScoredKind::ClimateAccords,
        21,
        &[80, 70, 0, 0, 0, 0, 0, 0],
    );
    game.turn = 21;
    c::on_round(&rules, &mut game);
    assert_eq!(favor(&game, 0), i32::MAX);
    assert_eq!(peace_score(&game, 0), 0);
    for actor in [PlayerId(0), PlayerId(1)] {
        c6_sim::systems::on_player_turn(&rules, &mut game, actor);
    }
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(peace_score(&game, 0), 17_000);
    assert_eq!(peace_score(&game, 1), 0);
}

#[test]
fn aid_medals_double_gold_silver_and_bronze_favor_after_real_donations() {
    for military in [false, true] {
        let (rules, mut game) = fixture();
        peace(&mut game);
        let kind = if military {
            EmergencyKind::MilitaryAid {
                victim: PlayerId(7),
                aggressor: PlayerId(6),
            }
        } else {
            EmergencyKind::Aid {
                victim: PlayerId(7),
            }
        };
        emergency(&mut game, kind, &[0; 7]);
        for (id, gold) in [(0, 800), (1, 700), (2, 600), (3, 500), (4, 400)] {
            let cmd = c::Command::Emergency(c::EmergencyCommand::SendAid {
                competition: 0,
                gold,
            });
            c::validate(&rules, &game, PlayerId(id), &cmd).unwrap();
            c::apply(&rules, &mut game, PlayerId(id), cmd);
        }
        game.turn = 21;
        c::on_round(&rules, &mut game);
        for (id, expected) in [(0, 200), (1, 200), (2, 100), (3, 100), (4, 0), (5, 0)] {
            assert_eq!(favor(&game, id), expected);
            assert_eq!(peace_score(&game, id), 0);
        }
        assert_eq!(
            game.players
                .get(PlayerId(0))
                .unwrap()
                .diplomatic_victory_points,
            2
        );
        assert!(game.systems.congress.competitions[0].resolved);
    }
}

#[test]
fn successful_armed_and_religious_members_get_bonus_only_with_contribution() {
    for religious in [false, true] {
        let (rules, mut game) = fixture();
        peace(&mut game);
        let city = city(&mut game, 7);
        let kind = if religious {
            EmergencyKind::Religious {
                victim: PlayerId(7),
                aggressor: PlayerId(6),
                city,
                religion: ReligionId(0),
            }
        } else {
            EmergencyKind::Military {
                victim: PlayerId(7),
                aggressor: PlayerId(6),
                city,
            }
        };
        emergency(&mut game, kind, &[10, 0]);
        if religious {
            game.systems.congress.competitions[0].away_turns = 16;
        }
        c::on_round(&rules, &mut game);
        assert!(game.systems.congress.competitions[0].resolved);
        assert_eq!(favor(&game, 0), 200);
        assert_eq!(favor(&game, 1), 0);
        assert_eq!(favor(&game, 6), 0);
        assert_eq!(peace_score(&game, 0), 0);
    }
}

#[test]
fn failed_members_get_nothing_and_successful_target_defense_doubles() {
    for religious in [false, true] {
        let (rules, mut game) = fixture();
        peace(&mut game);
        let city = city(&mut game, 6);
        let kind = if religious {
            EmergencyKind::Religious {
                victim: PlayerId(7),
                aggressor: PlayerId(6),
                city,
                religion: ReligionId(0),
            }
        } else {
            EmergencyKind::Military {
                victim: PlayerId(7),
                aggressor: PlayerId(6),
                city,
            }
        };
        emergency(&mut game, kind, &[10, 0]);
        game.turn = 21;
        c::on_round(&rules, &mut game);
        assert_eq!(favor(&game, 0), 0);
        assert_eq!(favor(&game, 6), 400);
        assert_eq!(peace_score(&game, 6), 0);
        c::on_round(&rules, &mut game);
        assert_eq!(favor(&game, 6), 400);
    }
}

#[test]
fn ordinary_favor_and_rejected_ballot_refunds_never_double() {
    let (rules, mut game) = fixture();
    peace(&mut game);
    c::add_favor(&mut game, PlayerId(0), 37);
    c::add_favor(&mut game, PlayerId(0), -10);
    c::add_favor(&mut game, PlayerId(0), 0);
    assert_eq!(favor(&game, 0), 27);
    assert_eq!(peace_score(&game, 0), 0);
    emergency(
        &mut game,
        EmergencyKind::Aid {
            victim: PlayerId(7),
        },
        &[0; 3],
    );
    let e = &mut game.systems.congress.competitions[0];
    e.started = false;
    e.responses.clear();
    game.phase = Phase::WorldCongress(c::VotingSession::Special { agenda: vec![0] });
    game.players.get_mut(PlayerId(0)).unwrap().diplomatic_favor = 100;
    for (id, approve, votes) in [(0, true, 2), (1, false, 1), (2, false, 2)] {
        game.players.get_mut(PlayerId(id)).unwrap().diplomatic_favor = 100;
        let cmd = c::Command::Emergency(c::EmergencyCommand::Vote {
            competition: 0,
            approve,
            votes,
        });
        c::validate(&rules, &game, PlayerId(id), &cmd).unwrap();
        c::apply(&rules, &mut game, PlayerId(id), cmd);
    }
    assert!(game.systems.congress.competitions[0].resolved);
    assert_eq!(favor(&game, 0), 100); // ten spent, ten refunded
    assert_eq!(favor(&game, 2), 90); // ten spent, no refund on winning side
    assert_eq!(peace_score(&game, 0), 0);
}

#[test]
fn serialized_pending_rewards_continue_identically_without_repayment() {
    let (rules, mut game) = fixture();
    peace(&mut game);
    emergency(
        &mut game,
        EmergencyKind::Aid {
            victim: PlayerId(7),
        },
        &[80, 70, 60, 50, 40, 30, 0],
    );
    scored(
        &mut game,
        ScoredKind::ClimateAccords,
        21,
        &[80, 70, 60, 50, 40, 30, 20, 0],
    );
    let mut loaded: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    for g in [&mut game, &mut loaded] {
        g.turn = 21;
        c::on_round(&rules, g);
        assert_eq!(favor(g, 0), 400);
        assert_eq!(peace_score(g, 0), 0);
        c6_sim::systems::on_player_turn(&rules, g, PlayerId(0));
    }
    assert_eq!(
        serde_json::to_string(&game).unwrap(),
        serde_json::to_string(&loaded).unwrap()
    );
    let mut after: Game = serde_json::from_str(&serde_json::to_string(&loaded).unwrap()).unwrap();
    after.turn += 1;
    c::on_round(&rules, &mut after);
    assert_eq!(favor(&after, 0), 400);
    assert_eq!(peace_score(&after, 0), 400_000);
}
