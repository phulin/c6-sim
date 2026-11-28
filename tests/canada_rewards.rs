//! Independent public-rule completion rewards, not native parity.
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::{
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
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Canada));
        p.leader = Some(LeaderKind::WilfridLaurier);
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
fn failed_members_get_nothing_and_successful_target_defense_doubles() {
    for religious in [false, true] {
        // Share the fixture and Peace Score setup, then fork for the two
        // emergency outcomes that use different cities and turn states.
        let (rules, mut common) = fixture();
        peace(&mut common);

        let mut game = common.clone();
        let defended_city = city(&mut game, 6);
        let kind = if religious {
            EmergencyKind::Religious {
                victim: PlayerId(7),
                aggressor: PlayerId(6),
                city: defended_city,
                religion: ReligionId(0),
            }
        } else {
            EmergencyKind::Military {
                victim: PlayerId(7),
                aggressor: PlayerId(6),
                city: defended_city,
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

        // A contributing member gets the award when the emergency succeeds;
        // noncontributors and the target receive none.
        let mut member_game = common;
        let city = city(&mut member_game, 7);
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
        emergency(&mut member_game, kind, &[10, 0]);
        if religious {
            member_game.systems.congress.competitions[0].away_turns = 16;
        }
        c::on_round(&rules, &mut member_game);
        assert!(member_game.systems.congress.competitions[0].resolved);
        assert_eq!(favor(&member_game, 0), 200);
        assert_eq!(favor(&member_game, 1), 0);
        assert_eq!(favor(&member_game, 6), 0);
        assert_eq!(peace_score(&member_game, 0), 0);
    }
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
