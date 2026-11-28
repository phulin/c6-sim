//! Independent approximate public-profile Congress lifecycle tests; no native parity claim.
use c6_sim::model::ResourceKind;
use c6_sim::{
    action_space::ActionFamily,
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
    c6_sim::environment::record_resource_burn(&mut sim.game, member, ResourceKind::Coal, 2);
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

    c6_sim::environment::record_resource_burn(&mut sim.game, member, ResourceKind::Coal, 2);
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
            !game
                .players
                .get(PlayerId(1))
                .unwrap()
                .civics
                .contains(&key.civic().unwrap())
                && d.prerequisites.iter().all(|k| {
                    game.players
                        .get(PlayerId(1))
                        .unwrap()
                        .civics
                        .contains(&k.civic().unwrap())
                })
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
                .contains(&chosen.civic().unwrap())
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
