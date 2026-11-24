use super::configuration_fixture;
use c6_sim::{
    Command, Simulator,
    action_space::{self, ActionFamily},
    content::stock_ruleset,
    diplomacy::{self as d, CasusBelli, Terms},
    ids::PlayerId,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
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
        player.gold.set_cents(100000);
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
fn options(sim: &Simulator) -> Vec<action_space::Family> {
    sim.player_view().unwrap().diplomatic_peer_options(PARTNER)
}

fn admits(sim: &Simulator, command: &Command) -> bool {
    sim.player_view().unwrap().allows(command).unwrap()
}

fn assert_menu_admitted(sim: &Simulator) {
    for family in options(sim) {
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
        assert!(!admits(&sim, &stale));
        assert_menu_admitted(&sim);
        assert!(sim.execute(ACTOR, stale).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }
}

#[test]
fn peaceful_contact_and_civic_boundaries_and_canada_are_shared() {
    let mut sim = fixture();
    let formal = proposal(ENEMY, CasusBelli::Formal);
    assert!(admits(&sim, &formal));
    assert_menu_admitted(&sim);
    sim.game.players.get_mut(ACTOR).unwrap().met.remove(&ENEMY);
    assert!(!admits(&sim, &formal));
    sim.game.players.get_mut(ACTOR).unwrap().met.insert(ENEMY);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .civics
        .remove("foreign_trade");
    assert!(!admits(&sim, &formal));
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .civics
        .insert("foreign_trade".into());
    sim.game.players.get_mut(ENEMY).unwrap().civilization = "canada".into();
    assert!(!admits(&sim, &proposal(ENEMY, CasusBelli::Surprise)));
    assert!(admits(&sim, &formal));
    sim.game.players.get_mut(ACTOR).unwrap().civilization = "canada".into();
    assert!(!admits(&sim, &proposal(CS, CasusBelli::Formal)));
    assert_menu_admitted(&sim);
}

#[test]
fn peace_lock_expiry_and_existing_war_keep_their_distinct_contracts() {
    let mut sim = fixture();
    sim.game.turn = 5;
    sim.game.diplomacy.relation_mut(ACTOR, ENEMY).peace_until = 5;
    let command = proposal(ENEMY, CasusBelli::Formal);
    assert!(admits(&sim, &command));
    sim.game.diplomacy.relation_mut(ACTOR, ENEMY).at_war = true;
    assert!(admits(&sim, &command));
    assert_menu_admitted(&sim);
}

#[test]
fn recipient_private_contact_civics_and_treaties_do_not_filter_proposals() {
    let mut sim = fixture();
    let baseline = serde_json::to_value(options(&sim)).unwrap();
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
    assert_eq!(baseline, serde_json::to_value(options(&sim)).unwrap());
    let command = proposal(ENEMY, CasusBelli::Formal);
    assert!(admits(&sim, &command));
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
fn joint_war_options_are_pure_and_stable_after_reload() {
    let sim = fixture();
    let before = sim.snapshot_json().unwrap();
    assert_menu_admitted(&sim);
    assert!(admits(&sim, &proposal(ENEMY, CasusBelli::Formal)));
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let loaded = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    assert_eq!(
        serde_json::to_value(options(&sim)).unwrap(),
        serde_json::to_value(options(&loaded)).unwrap()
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
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(plot));
    assert_eq!(view.known_plot(plot).unwrap().owner, Some(CS));
    assert!(view.known_player(CS).is_none());
    assert!(view.diplomatic_peer_options(CS).is_empty());
    let command = proposal(CS, CasusBelli::Protectorate);
    assert!(!view.allows(&command).unwrap());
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
    assert!(!admits(&sim, &proposal(CS, CasusBelli::Formal)));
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
            prepared_electorate: false,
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
    assert!(!admits(&sim, &proposal(ENEMY, CasusBelli::Formal)));
    assert_menu_admitted(&sim);
}

#[test]
fn pending_offer_and_stale_acceptance_preserve_the_consent_protocol() {
    let mut sim = fixture();
    let command = proposal(ENEMY, CasusBelli::Formal);
    sim.execute(ACTOR, command.clone()).unwrap();
    assert!(!admits(&sim, &command));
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
    assert!(admits(&sim, &command));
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
    assert!(!admits(&peaceful, &command));
    let before = peaceful.snapshot_json().unwrap();
    assert!(peaceful.execute(ACTOR, command).is_err());
    assert_eq!(peaceful.snapshot_json().unwrap(), before);
}

#[test]
fn scoped_peer_and_deal_options_match_decision_and_leave_foreign_assets_unknown() {
    let mut sim = fixture();
    let actor = sim.game.players.get_mut(ACTOR).unwrap();
    actor.civics.insert("early_empire".into());
    actor.resources.insert("iron".into(), 10);
    sim.game.players.get_mut(PARTNER).unwrap().gold.set_cents(0);

    let owned = sim.player_view().unwrap().action_space().unwrap();
    let rules = sim.rules.clone();
    let session = sim.decision_session();
    let view = session.player_view().unwrap();
    let borrowed = view.diplomatic_peer_options(PARTNER);
    for choice in &borrowed {
        if let ActionFamily::Diplomacy(commands) = &choice.choices {
            for command in commands {
                let engine = Command::System(SystemCommand::Diplomacy(command.clone()));
                assert!(view.allows(&engine).unwrap());
                assert_eq!(owned.availability(&engine), Some(&choice.availability));
            }
        }
    }
    let negotiated = |families: &[action_space::Family]| {
        families.iter().find_map(|family| match &family.choices {
            ActionFamily::NegotiatedDeal(deal) if deal.target == PARTNER => {
                Some(serde_json::to_value(deal).unwrap())
            }
            _ => None,
        })
    };
    assert_eq!(negotiated(&borrowed), negotiated(&owned.families));
    assert!(negotiated(&borrowed).is_some());

    let mut deal = d::Command::Propose {
        target: PARTNER,
        give: Terms {
            gold: 100,
            resources: [("iron".into(), 4)].into(),
            ..Default::default()
        },
        receive: Terms {
            gold: 7000,
            open_borders: true,
            ..Default::default()
        },
        duration: 10,
    };
    let admission = |view: &c6_sim::player_view::PlayerView<'_>, deal: &d::Command| {
        let command = Command::System(SystemCommand::Diplomacy(deal.clone()));
        let admission = view.diplomatic_availability(deal);
        assert_eq!(view.allows(&command).unwrap(), admission.is_some());
        assert_eq!(owned.availability(&command), admission.as_ref());
        admission
    };
    assert!(matches!(
        admission(&view, &deal),
        Some(action_space::Availability::Conditional { .. })
    ));

    for give_gold in [true, false] {
        let mut fractional = deal.clone();
        let d::Command::Propose { give, receive, .. } = &mut fractional else {
            unreachable!()
        };
        let basket = if give_gold { give } else { receive };
        basket.gold += 1;
        assert_eq!(admission(&view, &fractional), None);
        assert_eq!(
            d::validate(&rules, session.game(), ACTOR, &fractional),
            Err("Lump-sum Gold must be offered in whole Gold".into())
        );
    }

    let d::Command::Propose { ref mut give, .. } = deal else {
        unreachable!()
    };
    give.gold_per_turn = i32::MAX;
    assert_eq!(admission(&view, &deal), None);

    let joint = proposal(ENEMY, CasusBelli::Formal);
    assert!(view.allows(&joint).unwrap());
    assert!(owned.contains(&joint));
}
