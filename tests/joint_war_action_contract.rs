#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, Simulator,
    action_space::{self, ActionFamily},
    content::stock_ruleset,
    diplomacy::{self as d, CasusBelli, Terms},
    ids::PlayerId,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};

const ACTOR: PlayerId = PlayerId(0);
const PARTNER: PlayerId = PlayerId(1);
const ENEMY: PlayerId = PlayerId(2);
const CS: PlayerId = PlayerId(3);

fn fixture() -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 1,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    for a in [ACTOR, PARTNER, ENEMY, CS] {
        let player = game.players.get_mut(a).unwrap();
        player.civics.insert("foreign_trade".into());
        player.civic_research.investments.remove("foreign_trade");
        player.gold = 100000;
        player
            .met
            .extend([ACTOR, PARTNER, ENEMY, CS].into_iter().filter(|b| *b != a));
    }
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    for actor in [ACTOR, PARTNER, ENEMY] {
        sim.game.active_player = actor;
        configuration_fixture::repair(&mut sim, actor);
    }
    sim.game.active_player = ACTOR;
    sim
}
fn proposal(enemy: PlayerId, casus: CasusBelli) -> Command {
    let terms = Terms {
        joint_wars: vec![enemy],
        joint_war_casus: [(enemy, casus)].into(),
        ..Default::default()
    };
    Command::System(SystemCommand::Diplomacy(d::Command::Propose {
        target: PARTNER,
        give: terms.clone(),
        receive: terms,
        duration: 10,
    }))
}
fn space(sim: &Simulator) -> action_space::ActionSpace {
    action_space::from_observation(
        &sim.rules,
        &visibility::observe_with_rules(&sim.rules, &sim.game, ACTOR).unwrap(),
    )
}
fn assert_menu_admitted(sim: &Simulator) {
    for family in space(sim).families {
        if let ActionFamily::NegotiatedDeal(options) = family.choices {
            for option in &options.give.joint_wars {
                for &casus in &option.casus {
                    let terms = Terms {
                        joint_wars: vec![option.target],
                        joint_war_casus: [(option.target, casus)].into(),
                        ..Default::default()
                    };
                    let cmd = d::Command::Propose {
                        target: options.target,
                        give: terms.clone(),
                        receive: terms,
                        duration: 10,
                    };
                    d::validate(&sim.rules, &sim.game, ACTOR, &cmd).unwrap();
                }
            }
        }
    }
}

#[test]
fn own_friendship_alliance_and_peace_lock_never_offer_joint_war() {
    for kind in 0..3 {
        let mut sim = fixture();
        let relation = sim.game.diplomacy.relation_mut(ACTOR, ENEMY);
        match kind {
            0 => relation.friendship = true,
            1 => relation.alliance = true,
            _ => relation.peace_until = sim.game.turn + 1,
        }
        let before = sim.snapshot_json().unwrap();
        let stale = proposal(ENEMY, CasusBelli::Formal);
        assert!(!space(&sim).contains(&stale));
        assert_menu_admitted(&sim);
        assert!(sim.execute(ACTOR, stale).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }
}

#[test]
fn peaceful_contact_and_civic_boundaries_and_canada_are_shared() {
    let mut sim = fixture();
    let formal = proposal(ENEMY, CasusBelli::Formal);
    assert!(space(&sim).contains(&formal));
    assert_menu_admitted(&sim);
    sim.game.players.get_mut(ACTOR).unwrap().met.remove(&ENEMY);
    assert!(!space(&sim).contains(&formal));
    sim.game.players.get_mut(ACTOR).unwrap().met.insert(ENEMY);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .civics
        .remove("foreign_trade");
    assert!(!space(&sim).contains(&formal));
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .civics
        .insert("foreign_trade".into());
    sim.game.players.get_mut(ENEMY).unwrap().civilization = "canada".into();
    assert!(!space(&sim).contains(&proposal(ENEMY, CasusBelli::Surprise)));
    assert!(space(&sim).contains(&formal));
    sim.game.players.get_mut(ACTOR).unwrap().civilization = "canada".into();
    assert!(!space(&sim).contains(&proposal(CS, CasusBelli::Formal)));
    assert_menu_admitted(&sim);
}

#[test]
fn peace_lock_expiry_and_existing_war_keep_their_distinct_contracts() {
    let mut sim = fixture();
    sim.game.turn = 5;
    sim.game.diplomacy.relation_mut(ACTOR, ENEMY).peace_until = 5;
    let command = proposal(ENEMY, CasusBelli::Formal);
    assert!(space(&sim).contains(&command));
    sim.game.diplomacy.relation_mut(ACTOR, ENEMY).at_war = true;
    assert!(space(&sim).contains(&command));
    assert_menu_admitted(&sim);
}

#[test]
fn recipient_private_contact_civics_and_treaties_do_not_filter_proposals() {
    let mut sim = fixture();
    let baseline = serde_json::to_value(
        d::observe(&sim.rules, &sim.game, ACTOR)
            .eligibility
            .joint_war_commitments,
    )
    .unwrap();
    sim.game
        .players
        .get_mut(PARTNER)
        .unwrap()
        .met
        .remove(&ENEMY);
    sim.game
        .players
        .get_mut(PARTNER)
        .unwrap()
        .civics
        .remove("foreign_trade");
    sim.game.diplomacy.relation_mut(PARTNER, ENEMY).friendship = true;
    assert_eq!(
        baseline,
        serde_json::to_value(
            d::observe(&sim.rules, &sim.game, ACTOR)
                .eligibility
                .joint_war_commitments
        )
        .unwrap()
    );
    let command = proposal(ENEMY, CasusBelli::Formal);
    assert!(space(&sim).contains(&command));
    sim.execute(ACTOR, command).unwrap();
    sim.game.active_player = PARTNER;
    let rng = sim.game.rng.clone();
    sim.execute(
        PARTNER,
        Command::System(SystemCommand::Diplomacy(d::Command::Respond {
            offer: 0,
            accept: true,
        })),
    )
    .unwrap();
    assert!(!c6_sim::systems::is_at_war(&sim.game, ACTOR, ENEMY));
    assert_eq!(
        serde_json::to_value(&sim.game.rng).unwrap(),
        serde_json::to_value(rng).unwrap()
    );
    assert_eq!(
        sim.game.systems.diplomacy.offers[0].outcome,
        Some(d::OfferOutcome::Unavailable)
    );
}

#[test]
fn projection_is_pure_and_historical_missing_grant_is_conservative() {
    let sim = fixture();
    let before = sim.snapshot_json().unwrap();
    assert_menu_admitted(&sim);
    let mut observation = visibility::observe_with_rules(&sim.rules, &sim.game, ACTOR).unwrap();
    let view = observation.domains.diplomacy.as_mut().unwrap();
    let mut old = serde_json::to_value(&view.eligibility).unwrap();
    old.as_object_mut().unwrap().remove("joint_war_commitments");
    view.eligibility = serde_json::from_value(old).unwrap();
    assert!(
        !action_space::from_observation(&sim.rules, &observation)
            .contains(&proposal(ENEMY, CasusBelli::Formal))
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let loaded = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    assert_eq!(
        serde_json::to_value(space(&sim)).unwrap(),
        serde_json::to_value(space(&loaded)).unwrap()
    );
}

#[test]
fn visible_city_state_border_without_contact_does_not_authorize_a_joint_war() {
    // First CLI failure: turn 132, actor 0 proposed to 3 against visible player 5
    // with Protectorate casus, although actor 0 had never met player 5.
    let mut sim = fixture();
    sim.game.turn = 132;
    sim.game.players.get_mut(ACTOR).unwrap().met.remove(&CS);
    let plot = *sim
        .game
        .players
        .get(ACTOR)
        .unwrap()
        .visible
        .iter()
        .next()
        .unwrap();
    sim.game.board.get_mut(plot).unwrap().owner = Some(CS);
    let known = sim.game.board.get(plot).unwrap().clone();
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .known_plots
        .insert(plot, known);
    let observation = visibility::observe_with_rules(&sim.rules, &sim.game, ACTOR).unwrap();
    assert!(observation.known_players.contains_key(&CS));
    assert!(
        !observation
            .domains
            .diplomacy
            .as_ref()
            .unwrap()
            .eligibility
            .peers
            .contains_key(&CS)
    );
    let command = proposal(CS, CasusBelli::Protectorate);
    assert!(!action_space::from_observation(&sim.rules, &observation).contains(&command));
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ACTOR, command).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert_menu_admitted(&sim);
}

#[test]
fn suzerainty_and_active_emergency_membership_block_owned_commitments() {
    let mut sim = fixture();
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .envoys
        .insert(CS, 3);
    assert_eq!(d::suzerain(&sim.game, CS), Some(ACTOR));
    assert!(!space(&sim).contains(&proposal(CS, CasusBelli::Formal)));
    let city = sim
        .game
        .players
        .get(ENEMY)
        .unwrap()
        .capital
        .unwrap_or_default();
    sim.game
        .systems
        .congress
        .competitions
        .push(c6_sim::congress::Competition {
            kind: c6_sim::congress::EmergencyKind::Military {
                victim: ACTOR,
                aggressor: PARTNER,
                city,
            },
            invited: vec![ACTOR, ENEMY],
            responses: [(ACTOR, true), (ENEMY, true)].into(),
            scores: Default::default(),
            deadline: sim.game.turn + 10,
            started: true,
            resolved: false,
            ballots: Default::default(),
            opens: sim.game.turn,
            announced: true,
            last_scored_turn: sim.game.turn,
            away_turns: 0,
            previous_open_borders: Default::default(),
        });
    assert!(!space(&sim).contains(&proposal(ENEMY, CasusBelli::Formal)));
    assert_menu_admitted(&sim);
}

#[test]
fn pending_offer_and_stale_acceptance_preserve_the_consent_protocol() {
    let mut sim = fixture();
    let command = proposal(ENEMY, CasusBelli::Formal);
    sim.execute(ACTOR, command.clone()).unwrap();
    assert!(!space(&sim).contains(&command));
    sim.game.diplomacy.relation_mut(PARTNER, ENEMY).peace_until = sim.game.turn + 10;
    sim.game.active_player = PARTNER;
    let mut expected = sim.game.clone();
    expected.systems.diplomacy.offers[0].resolved = true;
    expected.systems.diplomacy.offers[0].outcome = Some(d::OfferOutcome::Unavailable);
    sim.execute(
        PARTNER,
        Command::System(SystemCommand::Diplomacy(d::Command::Respond {
            offer: 0,
            accept: true,
        })),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&sim.game).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
}

#[test]
fn own_ongoing_war_without_contact_remains_an_admissible_commitment() {
    // City-state alignment can establish an actor-owned war without map contact.
    let mut sim = fixture();
    sim.game.players.get_mut(ACTOR).unwrap().met.remove(&CS);
    sim.game.diplomacy.relation_mut(ACTOR, CS).at_war = true;
    let command = proposal(CS, CasusBelli::Formal);
    assert!(!sim.game.players.get(ACTOR).unwrap().met.contains(&CS));
    let before = sim.snapshot_json().unwrap();
    assert!(space(&sim).contains(&command));
    assert_menu_admitted(&sim);
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.execute(ACTOR, command.clone()).unwrap();
    assert_eq!(sim.game.systems.diplomacy.offers.len(), 1);

    let mut peaceful = fixture();
    peaceful
        .game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .met
        .remove(&CS);
    assert!(!space(&peaceful).contains(&command));
    let before = peaceful.snapshot_json().unwrap();
    assert!(peaceful.execute(ACTOR, command).is_err());
    assert_eq!(peaceful.snapshot_json().unwrap(), before);
}
