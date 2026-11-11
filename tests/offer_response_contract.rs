//! Recipient-owned offers are actionable independently of directional map discovery.
use c6_sim::{
    Command as EngineCommand, Simulator,
    action_space::{ActionFamily, Availability},
    content::stock_ruleset,
    diplomacy::{self as d, Command, OfferOutcome, Terms},
    ids::PlayerId,
    model::Game,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game) {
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
    // Only the sender has discovered the recipient, exactly as in the replay failure.
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .met
        .insert(PlayerId(0));
    game.players.get_mut(PlayerId(1)).unwrap().gold = 10000;
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .met
        .remove(&PlayerId(1));
    propose(&rules, &mut game, PlayerId(1), PlayerId(0));
    (rules, game)
}
fn propose(rules: &Ruleset, game: &mut Game, from: PlayerId, to: PlayerId) {
    d::apply_checked(
        rules,
        game,
        from,
        Command::Propose {
            target: to,
            give: Terms {
                gold: 100,
                ..Default::default()
            },
            receive: Terms::default(),
            duration: 10,
        },
    )
    .unwrap();
}
fn responses(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<(Command, Availability)> {
    let mut obs = c6_sim::visibility::observe_with_rules(rules, game, actor).unwrap();
    obs.domains.diplomacy = Some(d::observe_with_rules(rules, game, actor));
    let obs = serde_json::from_str(&serde_json::to_string(&obs).unwrap()).unwrap();
    d::action_options(rules, &obs)
        .into_iter()
        .flat_map(|f| match f.choices {
            ActionFamily::Diplomacy(commands) => commands
                .into_iter()
                .filter(|c| matches!(c, Command::Respond { .. }))
                .map(|c| (c, f.availability.clone()))
                .collect(),
            _ => vec![],
        })
        .collect()
}
#[test]
fn asymmetric_contact_receipt_grants_both_responses_through_transport_and_engine() {
    let (rules, game) = fixture();
    let rng = game.rng.clone();
    let choices = responses(&rules, &game, PlayerId(0));
    assert_eq!(choices.len(), 2);
    assert_eq!(game.rng, rng);
    assert!(choices.iter().any(|(c, a)| *c
        == Command::Respond {
            offer: 0,
            accept: false
        }
        && *a == Availability::Known));
    for (command, _) in choices {
        let mut sim = Simulator::new(Arc::new(rules.clone()), game.clone()).unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        sim = Simulator::from_snapshot_json(Arc::new(rules.clone()), &snapshot).unwrap();
        sim.execute(
            PlayerId(0),
            EngineCommand::System(SystemCommand::Diplomacy(command.clone())),
        )
        .unwrap();
        let accept = matches!(command, Command::Respond { accept: true, .. });
        assert_eq!(
            sim.game.systems.diplomacy.offers[0].outcome,
            Some(if accept {
                OfferOutcome::Accepted
            } else {
                OfferOutcome::Declined
            })
        );
        assert_eq!(
            sim.game.players.get(PlayerId(1)).unwrap().gold,
            if accept { 9900 } else { 10000 }
        );
        assert!(responses(&rules, &sim.game, PlayerId(0)).is_empty());
        assert!(d::validate(&rules, &sim.game, PlayerId(0), &command).is_err());
    }
}
#[test]
fn withdrawals_expiry_counteroffers_and_nonrecipient_privacy() {
    let (rules, mut game) = fixture();
    assert!(responses(&rules, &game, PlayerId(1)).is_empty());
    assert!(responses(&rules, &game, PlayerId(2)).is_empty());
    let stranger = d::observe_with_rules(&rules, &game, PlayerId(2));
    assert!(stranger.offers.is_empty());
    assert!(stranger.eligibility.pending_offer_responses.is_empty());
    for actor in [PlayerId(1), PlayerId(2)] {
        for accept in [false, true] {
            assert!(
                d::validate(&rules, &game, actor, &Command::Respond { offer: 0, accept }).is_err()
            );
        }
    }
    d::apply_checked(
        &rules,
        &mut game,
        PlayerId(1),
        Command::Withdraw { offer: 0 },
    )
    .unwrap();
    assert!(responses(&rules, &game, PlayerId(0)).is_empty());
    propose(&rules, &mut game, PlayerId(1), PlayerId(0));
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .met
        .insert(PlayerId(1));
    game.players.get_mut(PlayerId(0)).unwrap().gold = 1000;
    propose(&rules, &mut game, PlayerId(0), PlayerId(1));
    // Opposite directional offers are independent; each recipient gets only its own.
    assert_eq!(responses(&rules, &game, PlayerId(0)).len(), 2);
    assert_eq!(responses(&rules, &game, PlayerId(1)).len(), 2);
    d::apply_checked(
        &rules,
        &mut game,
        PlayerId(1),
        Command::Respond {
            offer: 2,
            accept: false,
        },
    )
    .unwrap();
    assert_eq!(responses(&rules, &game, PlayerId(0)).len(), 2);
    game.turn = game.systems.diplomacy.offers[1].expires;
    assert!(responses(&rules, &game, PlayerId(0)).is_empty());
    assert!(
        d::validate(
            &rules,
            &game,
            PlayerId(0),
            &Command::Respond {
                offer: 1,
                accept: false
            }
        )
        .is_err()
    );
    d::on_round(&rules, &mut game);
    assert_eq!(
        game.systems.diplomacy.offers[1].outcome,
        Some(OfferOutcome::Expired)
    );
}
#[test]
fn acceptance_rechecks_assets_without_leaking_foreign_inventory() {
    let (rules, mut game) = fixture();
    let before = serde_json::to_value(responses(&rules, &game, PlayerId(0))).unwrap();
    game.players.get_mut(PlayerId(1)).unwrap().gold = 0;
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .resources
        .insert("iron".into(), 999);
    assert_eq!(
        before,
        serde_json::to_value(responses(&rules, &game, PlayerId(0))).unwrap()
    );
    let mut expected = game.clone();
    expected.systems.diplomacy.offers[0].resolved = true;
    expected.systems.diplomacy.offers[0].outcome = Some(OfferOutcome::Unavailable);
    let messages = d::apply_checked(
        &rules,
        &mut game,
        PlayerId(0),
        Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    assert!(messages.iter().any(|m| m.contains("unavailable")));
    assert_eq!(
        serde_json::to_value(game).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
}
#[test]
fn eliminated_issuer_cannot_advertise_or_accept_response() {
    let (rules, mut game) = fixture();
    game.players.get_mut(PlayerId(1)).unwrap().alive = false;
    assert!(responses(&rules, &game, PlayerId(0)).is_empty());
    for accept in [false, true] {
        assert!(
            d::validate(
                &rules,
                &game,
                PlayerId(0),
                &Command::Respond { offer: 0, accept }
            )
            .is_err()
        );
    }
}
