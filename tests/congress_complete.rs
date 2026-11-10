//! Independent approximate public-profile Congress lifecycle tests; no native parity claim.
use c6_sim::{
    congress::{self as c, *},
    content::stock_ruleset,
    ids::*,
    model::*,
    setup::{GameConfig, new_game},
};
fn fixture() -> (c6_sim::rules::Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.turn = 10;
    for (_, p) in game.players.iter_mut() {
        p.era = Era::Modern;
        p.gold = 50000;
        p.diplomatic_favor = 1000;
        p.met.extend([PlayerId(0), PlayerId(1), PlayerId(2)]);
    }
    (rules, game)
}
fn command(rules: &c6_sim::rules::Ruleset, game: &mut Game, actor: u32, command: EmergencyCommand) {
    let command = c::Command::Emergency(command);
    c::validate(rules, game, PlayerId(actor), &command).unwrap();
    c::apply(rules, game, PlayerId(actor), command);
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
    let before = game.rng.clone();
    let options = c::observe(&rules, &game, PlayerId(1));
    assert!(options.invitations[0].contains_votes(7));
    assert_eq!(
        serde_json::to_string(&before).unwrap(),
        serde_json::to_string(&game.rng).unwrap()
    );
    command(
        &rules,
        &mut game,
        1,
        EmergencyCommand::Vote {
            competition: 0,
            approve: true,
            votes: 7,
        },
    );
    assert_eq!(game.players.get(PlayerId(1)).unwrap().diplomatic_favor, 790);
    assert!(
        c::observe(&rules, &game, PlayerId(1))
            .invitations
            .is_empty()
    );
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
    let options = c::observe(&rules, &game, PlayerId(1));
    assert_eq!(options.aid.len(), 1);
    assert!(options.aid[0].contains(1234));
    let total: i32 = game.players.iter().map(|(_, p)| p.gold).sum();
    command(
        &rules,
        &mut game,
        1,
        EmergencyCommand::SendAid {
            competition: 0,
            gold: 1234,
        },
    );
    assert_eq!(total, game.players.iter().map(|(_, p)| p.gold).sum::<i32>());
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
    let view = c::observe(&rules, &game, PlayerId(1));
    let space = c::action_options_from_view(&view, 1000);
    game.players.get_mut(PlayerId(0)).unwrap().gold = i32::MAX;
    let after = c::observe(&rules, &game, PlayerId(1));
    assert_eq!(
        serde_json::to_string(&view).unwrap(),
        serde_json::to_string(&after).unwrap()
    );
    assert_eq!(
        serde_json::to_string(&space).unwrap(),
        serde_json::to_string(&c::action_options_from_view(&after, 1000)).unwrap()
    );
    assert!(
        c::validate(
            &rules,
            &game,
            PlayerId(1),
            &c::Command::Emergency(EmergencyCommand::SendAid {
                competition: 0,
                gold: 1
            })
        )
        .is_err()
    );
}
