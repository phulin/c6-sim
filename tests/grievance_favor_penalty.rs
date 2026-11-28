use c6_sim::model::CivilizationKind;
use c6_sim::model::GovernmentKind;
use c6_sim::model::LeaderKind;
use c6_sim::{
    civilization::CivilizationSelection,
    congress::{self, EmergencyCommand, ScoredCompetition, ScoredKind},
    diplomacy::add_grievances,
    ids::PlayerId,
    model::Game,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game_with_roster},
    systems,
};

const OWNER: PlayerId = PlayerId(0);
const FIRST: PlayerId = PlayerId(1);
const SECOND: PlayerId = PlayerId(2);
const THIRD: PlayerId = PlayerId(3);
const CITY_STATE: PlayerId = PlayerId(4);

fn fixture() -> (Ruleset, Game) {
    let rules = Ruleset::stock();
    let rome = CivilizationSelection {
        civilization: CivilizationKind::Rome,
        leader: LeaderKind::Trajan,
    };
    let mut game = new_game_with_roster(
        &rules,
        GameConfig {
            major_players: 4,
            city_states: 1,
            barbarians: false,
            ..Default::default()
        },
        &[rome.clone(), rome.clone(), rome.clone(), rome],
    )
    .unwrap();
    game.turn = 10;
    for (id, player) in game.players.iter_mut() {
        player.diplomatic_favor = 100;
        player.met.extend(
            [OWNER, FIRST, SECOND, THIRD]
                .into_iter()
                .filter(|&p| p != id),
        );
    }
    (rules, game)
}

fn settle_favor(rules: &Ruleset, game: &mut Game) -> i32 {
    let before = game.players.get(OWNER).unwrap().diplomatic_favor;
    congress::on_round(rules, game);
    game.players.get(OWNER).unwrap().diplomatic_favor - before
}

#[test]
fn grievance_favor_deduction_at_threshold_ramp_and_cap() {
    let (rules, mut game) = fixture();
    game.systems.environment.speed_percent = GameSpeed::Online.percent();
    for (grievances, deduction) in [
        (199, 0),
        (200, 0),
        (249, 0),
        (250, 1),
        (299, 1),
        (300, 2),
        (699, 9),
        (700, 10),
        (2000, 10),
    ] {
        game.systems.diplomacy.grievances.clear();
        game.systems.diplomacy.grievance_balances.clear();
        add_grievances(&mut game, FIRST, OWNER, grievances, "test transgression");
        assert_eq!(
            settle_favor(&rules, &mut game),
            -deduction,
            "{grievances} Grievances"
        );
        game.turn += 1;
    }
}

#[test]
fn grievance_favor_offsets_signed_balances_across_living_majors() {
    let (rules, mut game) = fixture();
    game.players.get_mut(OWNER).unwrap().met.remove(&SECOND);
    game.players.get_mut(SECOND).unwrap().met.remove(&OWNER);
    game.players.get_mut(OWNER).unwrap().team = Some(0);
    game.players.get_mut(THIRD).unwrap().team = Some(0);
    game.diplomacy.relation_mut(OWNER, FIRST).at_war = true;

    add_grievances(&mut game, FIRST, OWNER, 450, "wartime transgression");
    add_grievances(&mut game, OWNER, FIRST, 50, "reciprocal balance");
    add_grievances(&mut game, OWNER, SECOND, 100, "credit against unmet major");
    add_grievances(&mut game, OWNER, THIRD, 50, "credit against teammate");
    add_grievances(&mut game, CITY_STATE, OWNER, 1000, "city-state creditor");

    assert_eq!(settle_favor(&rules, &mut game), -1);
    game.turn += 1;
    game.players.get_mut(SECOND).unwrap().alive = false;
    assert_eq!(settle_favor(&rules, &mut game), -3);
    game.turn += 1;
    game.players.get_mut(FIRST).unwrap().alive = false;
    assert_eq!(settle_favor(&rules, &mut game), 0);
}

#[test]
fn grievance_deduction_composes_with_favor_income_and_nobel_scoring() {
    let (rules, mut game) = fixture();
    game.players.get_mut(OWNER).unwrap().government = Some(GovernmentKind::Democracy);
    game.systems.environment.emissions.insert(OWNER, 4_000);
    game.systems.congress.scored.push(ScoredCompetition {
        kind: ScoredKind::NobelPeace,
        opened: game.turn,
        deadline: game.turn + 10,
        members: vec![OWNER],
        scores: [(OWNER, 0)].into(),
        last_scored_turn: game.turn,
        resolved: false,
    });

    game.players.get_mut(OWNER).unwrap().diplomatic_favor = 0;
    systems::on_player_turn(&rules, &mut game, OWNER);

    add_grievances(&mut game, FIRST, OWNER, 250, "test transgression");
    assert_eq!(settle_favor(&rules, &mut game), 1);
    assert_eq!(game.systems.congress.scored[0].scores[&OWNER], 0);
    systems::on_player_turn(&rules, &mut game, OWNER);

    game.turn += 1;
    add_grievances(&mut game, FIRST, OWNER, 100, "further transgression");
    assert_eq!(settle_favor(&rules, &mut game), 0);

    game.turn += 1;
    game.players.get_mut(OWNER).unwrap().diplomatic_favor = 1;
    add_grievances(&mut game, FIRST, OWNER, 200, "further transgression");
    assert_eq!(settle_favor(&rules, &mut game), -1);
    assert_eq!(game.players.get(OWNER).unwrap().diplomatic_favor, 0);
    assert_eq!(game.systems.congress.scored[0].scores[&OWNER], 1_000);
}

fn apply_emergency(rules: &Ruleset, game: &mut Game, actor: PlayerId, command: EmergencyCommand) {
    let command = congress::Command::Emergency(command);
    congress::validate(rules, game, actor, &command).unwrap();
    congress::apply(rules, game, actor, command);
}

#[test]
fn aid_round_penalties_follow_enrollment_and_emergency_kind() {
    for (military, first_round) in [(false, -33_000), (true, -200_000)] {
        let (rules, mut game) = fixture();
        game.turn = 15;
        game.world.era = c6_sim::model::Era::Medieval;
        add_grievances(&mut game, SECOND, OWNER, 250, "competitor transgression");
        add_grievances(&mut game, OWNER, THIRD, 250, "credit against another major");
        add_grievances(&mut game, FIRST, THIRD, 250, "another transgression");
        if military {
            game.diplomacy.relation_mut(FIRST, THIRD).at_war = true;
            congress::war_declared(&mut game, FIRST, THIRD, 0);
        } else {
            congress::disaster(&mut game, FIRST);
        }
        apply_emergency(
            &rules,
            &mut game,
            FIRST,
            EmergencyCommand::Propose { opportunity: 0 },
        );
        game.turn += 1;
        congress::on_round(&rules, &mut game);
        assert!(congress::open_voting(&rules, &mut game, &mut Vec::new()));
        apply_emergency(
            &rules,
            &mut game,
            FIRST,
            EmergencyCommand::Respond {
                competition: 0,
                join: true,
            },
        );
        let invited = game.systems.congress.competitions[0].invited.clone();
        for actor in invited {
            apply_emergency(
                &rules,
                &mut game,
                actor,
                EmergencyCommand::Respond {
                    competition: 0,
                    join: actor != THIRD,
                },
            );
        }
        assert_eq!(game.systems.congress.competitions[0].scores[&OWNER], 0);

        game.systems.environment.speed_percent = GameSpeed::Online.percent();
        game.systems.environment.emissions =
            [(OWNER, 6_000), (FIRST, 4_000), (THIRD, -1_500)].into();
        game.diplomacy.relation_mut(OWNER, FIRST).at_war = true;
        congress::on_round(&rules, &mut game);
        // The already published opening-round sample stays available after the ballots.
        assert_eq!(game.systems.congress.competitions[0].scores[&OWNER], 0);
        let opening_score = game.systems.congress.competitions[0].scores[&OWNER];
        game.turn += 1;
        congress::on_round(&rules, &mut game);
        congress::on_round(&rules, &mut game);
        let sample = c6_sim::environment::carbon_round_sample(&game).unwrap();
        assert_eq!(
            sample.changes,
            [(OWNER, 12), (FIRST, 8), (SECOND, 0), (THIRD, -3)].into()
        );
        assert_eq!(sample.mean, 4);
        let scores = &game.systems.congress.competitions[0].scores;
        assert_eq!(scores[&OWNER], opening_score + first_round);
        assert!(!scores.contains_key(&FIRST));
        assert_eq!(scores[&SECOND], 0);
        assert!(!scores.contains_key(&THIRD));

        // The old war relation cannot count against a member after the recipient dies.
        game.players.get_mut(FIRST).unwrap().alive = false;
        game.turn += 1;
        congress::on_round(&rules, &mut game);
        assert_eq!(
            game.systems.congress.competitions[0].scores[&OWNER],
            opening_score + first_round
        );

        game.players.get_mut(FIRST).unwrap().alive = true;
        game.systems.environment.emissions.insert(OWNER, 100_000);
        game.turn = game.systems.congress.competitions[0].deadline;
        congress::on_round(&rules, &mut game);
        let competition = &game.systems.congress.competitions[0];
        assert!(competition.resolved);
        assert_eq!(competition.scores[&OWNER], opening_score + first_round);
    }
}
