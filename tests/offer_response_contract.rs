//! Recipient-owned offers are actionable independently of directional map discovery.
use c6_sim::model::DistrictKind;
use c6_sim::{
    Command as EngineCommand, MovementPoints, Simulator,
    action_space::{ActionFamily, Availability},
    air::{Aircraft, Base},
    content::stock_ruleset,
    diplomacy::{self as d, Command, OfferOutcome, Terms},
    engine::Error,
    espionage::{MissionState, Spy},
    hex::Board,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, District, Game, Plot, StandingOrder, Terrain, Unit},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    trade::TradeRoute,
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
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .gold
        .set_cents(10000);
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
    let mut game = game.clone();
    game.active_player = actor;
    let sim = Simulator {
        rules: Arc::new(rules.clone()),
        game,
    };
    let view = sim.player_view().unwrap();
    view.diplomatic_scopes()
        .filter_map(|scope| match scope {
            d::DecisionScope::Offer(offer) => Some(offer),
            _ => None,
        })
        .flat_map(|offer| view.diplomatic_offer_options(offer))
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

fn engine_response(offer: u32, accept: bool) -> EngineCommand {
    EngineCommand::System(SystemCommand::Diplomacy(Command::Respond { offer, accept }))
}

fn assert_rejected(sim: &mut Simulator, actor: PlayerId, command: EngineCommand, error: Error) {
    let snapshot = sim.snapshot_json().unwrap();
    let rng = sim.game.rng.clone();
    assert_eq!(sim.validate(actor, &command), Err(error.clone()));
    assert_eq!(sim.execute(actor, command).unwrap_err(), error);
    assert_eq!(sim.game.rng, rng);
    assert!(
        sim.snapshot_json().unwrap() == snapshot,
        "rejected response changed the snapshot"
    );
}

#[test]
fn asymmetric_contact_receipt_grants_both_responses_through_view_and_engine() {
    let (rules, game) = fixture();
    let rng = game.rng.clone();
    let recipient = Simulator {
        rules: Arc::new(rules.clone()),
        game: game.clone(),
    };
    let view = recipient.player_view().unwrap();
    assert_eq!(view.diplomatic_offer(0).unwrap().proposer, PlayerId(1));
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
            sim.game.players.get(PlayerId(1)).unwrap().gold.cents(),
            if accept { 9900 } else { 10000 }
        );
        assert!(responses(&rules, &sim.game, PlayerId(0)).is_empty());
        assert!(d::validate(&rules, &sim.game, PlayerId(0), &command).is_err());
        assert_eq!(sim.game.rng, rng);
        assert_rejected(
            &mut sim,
            PlayerId(0),
            engine_response(0, accept),
            Error::Invalid("offer is not pending for this player".into()),
        );
    }
}

#[test]
fn checked_response_rejects_wrong_actor_unknown_offer_and_expired_offer_without_mutation() {
    let (rules, game) = fixture();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let not_pending = Error::Invalid("offer is not pending for this player".into());
    for accept in [false, true] {
        sim.game.active_player = PlayerId(0);
        assert_rejected(
            &mut sim,
            PlayerId(1),
            engine_response(0, accept),
            Error::WrongPlayer,
        );
        assert_rejected(
            &mut sim,
            PlayerId(0),
            engine_response(u32::MAX, accept),
            Error::Invalid("unknown offer".into()),
        );
        sim.game.active_player = PlayerId(2);
        assert_rejected(
            &mut sim,
            PlayerId(2),
            engine_response(0, accept),
            not_pending.clone(),
        );
    }
    sim.game.active_player = PlayerId(0);
    sim.game.turn = sim.game.systems.diplomacy.offers[0].expires;
    for accept in [false, true] {
        assert_rejected(
            &mut sim,
            PlayerId(0),
            engine_response(0, accept),
            not_pending.clone(),
        );
    }
}

#[test]
fn accepted_response_applies_both_baskets_and_charges_mission_fee_once() {
    let (rules, mut game) = fixture();
    let proposer = PlayerId(1);
    let recipient = PlayerId(0);
    d::apply_checked(&rules, &mut game, proposer, Command::Withdraw { offer: 0 }).unwrap();
    let sender = game.players.get_mut(proposer).unwrap();
    sender.diplomatic_favor = 10;
    sender.resources.insert("iron".into(), 8);
    let receiver = game.players.get_mut(recipient).unwrap();
    receiver.gold.set_cents(1000);
    receiver.diplomatic_favor = 3;
    receiver.resources.insert("iron".into(), 2);
    receiver.resources.insert("horses".into(), 5);
    let give = Terms {
        gold: 700,
        diplomatic_favor: 6,
        resources: [("iron".into(), 5)].into(),
        delegation: true,
        ..Default::default()
    };
    let receive = Terms {
        gold: 200,
        diplomatic_favor: 2,
        resources: [("iron".into(), 2), ("horses".into(), 4)].into(),
        ..Default::default()
    };
    d::apply_checked(
        &rules,
        &mut game,
        proposer,
        Command::Propose {
            target: recipient,
            give: give.clone(),
            receive: receive.clone(),
            duration: 10,
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let rng = sim.game.rng.clone();
    sim.execute(recipient, engine_response(1, true)).unwrap();
    assert_eq!(sim.game.rng, rng);
    let sender = sim.game.players.get(proposer).unwrap();
    let receiver = sim.game.players.get(recipient).unwrap();
    assert_eq!((sender.gold.cents(), receiver.gold.cents()), (7000, 1500));
    assert_eq!((sender.diplomatic_favor, receiver.diplomatic_favor), (6, 7));
    assert_eq!(
        (sender.resources["iron"], receiver.resources["iron"]),
        (5, 5)
    );
    assert_eq!(
        (sender.resources["horses"], receiver.resources["horses"]),
        (4, 1)
    );
    let state = &sim.game.systems.diplomacy;
    assert_eq!(state.offers[1].outcome, Some(OfferOutcome::Accepted));
    let mission = &state.missions[&d::directed_key(proposer, recipient)];
    assert!(!mission.embassy);
    assert!(state.treaties.is_empty());
    assert_eq!(state.offers[1].give, give);
    assert_eq!(state.offers[1].receive, receive);
}

#[test]
fn withdrawals_expiry_counteroffers_and_nonrecipient_privacy() {
    let (rules, mut game) = fixture();
    assert!(responses(&rules, &game, PlayerId(1)).is_empty());
    assert!(responses(&rules, &game, PlayerId(2)).is_empty());
    let mut stranger_game = game.clone();
    stranger_game.active_player = PlayerId(2);
    let stranger = Simulator {
        rules: Arc::new(rules.clone()),
        game: stranger_game,
    };
    let view = stranger.player_view().unwrap();
    assert!(view.diplomatic_offer(0).is_none());
    assert!(
        !view
            .diplomatic_scopes()
            .any(|scope| scope == d::DecisionScope::Offer(0))
    );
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
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(1000);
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
    game.players.get_mut(PlayerId(1)).unwrap().gold.set_cents(0);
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
    let mut sim = Simulator::new(Arc::new(rules.clone()), game.clone()).unwrap();
    // Settle the initial contact's Writing boost before isolating the response.
    let unit = sim.game.players.get(PlayerId(0)).unwrap().units[0];
    sim.execute(PlayerId(0), EngineCommand::SkipUnit { unit })
        .unwrap();
    let mut expected_engine = sim.game.clone();
    expected_engine.systems.diplomacy.offers[0].resolved = true;
    expected_engine.systems.diplomacy.offers[0].outcome = Some(OfferOutcome::Unavailable);
    let expected_snapshot = Simulator::new(Arc::clone(&sim.rules), expected_engine)
        .unwrap()
        .snapshot_json()
        .unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let rng = sim.game.rng.clone();
    let command = engine_response(0, true);
    sim.validate(PlayerId(0), &command).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    let report = sim.execute(PlayerId(0), command).unwrap();
    assert_eq!(sim.game.rng, rng);
    assert!(report.events.iter().any(|m| m.contains("unavailable")));
    assert!(
        sim.snapshot_json().unwrap() == expected_snapshot,
        "unavailable consent changed the snapshot beyond recording the offer outcome"
    );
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

fn city_deal_fixture() -> (Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.board = Board::new(
        8,
        5,
        true,
        Plot {
            terrain: Terrain::Mountain,
            ..Plot::default()
        },
    );
    game.units = Default::default();
    game.systems = Default::default();
    for (id, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
        player.civic_research = Default::default();
        player.civics.extend([
            "code_of_laws".into(),
            "foreign_trade".into(),
            "early_empire".into(),
        ]);
        player
            .policies
            .extend(["discipline".into(), "urban_planning".into()]);
        player.met.extend(
            [PlayerId(0), PlayerId(1), PlayerId(2)]
                .into_iter()
                .filter(|&p| p != id),
        );
    }
    (rules, game)
}

fn deal_city(game: &mut Game, owner: PlayerId, center: u32, other_plots: &[u32]) -> CityId {
    let plot = PlotId(center);
    let territory = std::iter::once(center)
        .chain(other_plots.iter().copied())
        .map(PlotId);
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        territory: territory.clone().collect(),
        population: 4,
        hp: 200,
        loyalty: 100,
        ..City::default()
    });
    let district = game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::CityCenter,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    game.players.get_mut(owner).unwrap().cities.push(city);
    for id in territory {
        let tile = game.board.get_mut(id).unwrap();
        tile.owner = Some(owner);
        tile.terrain = Terrain::Grassland;
    }
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.district = Some(district);
    city
}

fn deal_unit(game: &mut Game, owner: PlayerId, plot: u32, kind: &str) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        plot: PlotId(plot),
        kind: kind.into(),
        hp: 100,
        movement: MovementPoints::from_quarters(5),
        attacks_remaining: 1,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn prefer_first_city_fallback(game: &mut Game) -> PlotId {
    // Wheat gives this second-ring plot priority outside both returning cities' first rings.
    let plot = PlotId(3);
    let tile = game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.resource = Some("wheat".into());
    plot
}

fn accept_city_deal(
    rules: Ruleset,
    mut game: Game,
    give: Terms,
    receive: Terms,
    starter_draws: u32,
) -> (Game, Vec<String>) {
    let offer = game.systems.diplomacy.offers.len() as u32;
    d::apply_checked(
        &rules,
        &mut game,
        PlayerId(1),
        Command::Propose {
            target: PlayerId(0),
            give,
            receive,
            duration: 10,
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let mut rng = sim.game.rng.clone();
    for _ in 0..starter_draws {
        rng.gameplay.next_u64();
    }
    let report = sim
        .execute(PlayerId(0), engine_response(offer, true))
        .unwrap();
    assert_eq!(
        sim.game.systems.diplomacy.offers[offer as usize].outcome,
        Some(OfferOutcome::Accepted)
    );
    assert_eq!(sim.game.rng, rng);
    c6_sim::validation::validate_game(&sim.rules, &sim.game).unwrap();
    (sim.game, report.events)
}

#[test]
fn reciprocal_city_deal_checks_final_ownership_and_same_deal_open_borders() {
    let (rules, mut game) = city_deal_fixture();
    let (recipient, proposer, visitor) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let first = deal_city(&mut game, proposer, 9, &[10]);
    // Keep the returned city's garrison plot outside the second city's first ring.
    let second = deal_city(&mut game, proposer, 19, &[18]);
    let returned = deal_city(&mut game, recipient, 24, &[25]);
    let fallback = prefer_first_city_fallback(&mut game);
    let first_garrison = deal_unit(&mut game, proposer, 9, "warrior");
    let second_garrison = deal_unit(&mut game, proposer, 19, "warrior");
    let recipient_unit = deal_unit(&mut game, recipient, 10, "warrior");
    let missionary = deal_unit(&mut game, visitor, 10, "missionary");
    let idle_trader = deal_unit(&mut game, recipient, 25, "trader");
    let expelled = deal_unit(&mut game, recipient, 25, "warrior");
    let unit = game.units.get_mut(expelled).unwrap();
    unit.fortified = true;
    unit.fortified_turns = 2;
    unit.standing_order = StandingOrder::Sleep;
    let movement = unit.movement;

    // Plot 18 forces the first city to claim the Wheat. Plot 17 blocks the returned city.
    let (game, events) = accept_city_deal(
        rules,
        game,
        Terms {
            cities: vec![first, second],
            ..Terms::default()
        },
        Terms {
            cities: vec![returned],
            open_borders: true,
            ..Terms::default()
        },
        2,
    );

    for (city, owner) in [
        (first, recipient),
        (second, recipient),
        (returned, proposer),
    ] {
        assert_eq!(game.cities.get(city).unwrap().owner, owner);
    }
    assert!(
        game.cities
            .get(first)
            .unwrap()
            .territory
            .contains(&fallback)
    );
    for (id, plot) in [
        (first_garrison, 9),
        (second_garrison, 19),
        (recipient_unit, 10),
        (missionary, 10),
        (idle_trader, 25),
        (expelled, 18),
    ] {
        assert_eq!(game.units.get(id).unwrap().plot, PlotId(plot));
    }
    let unit = game.units.get(expelled).unwrap();
    assert_eq!(unit.movement, movement);
    assert_eq!(unit.attacks_remaining, 1);
    assert!(unit.needs_orders());
    assert!(!unit.fortified);
    assert_eq!(unit.fortified_turns, 0);
    assert_eq!(
        events
            .iter()
            .filter(|event| event.contains("expelled after a city transfer"))
            .count(),
        1
    );
}

#[test]
fn city_peace_deal_excludes_hostile_visitors_only_on_transferred_plots() {
    let (rules, mut game) = city_deal_fixture();
    let (recipient, proposer, third_party) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let transferred = deal_city(&mut game, proposer, 9, &[10, 11, 18, 19, 27]);
    let retained = deal_city(&mut game, proposer, 28, &[8, 31]);
    deal_city(&mut game, recipient, 4, &[12, 25]);
    let third_party_city = deal_city(&mut game, third_party, 26, &[]);
    game.players.get_mut(third_party).unwrap().capital = Some(third_party_city);
    for plot in [18, 19, 25] {
        game.board.get_mut(PlotId(plot)).unwrap().terrain = Terrain::Coast;
    }
    for enemy in [proposer, third_party] {
        d::apply_checked(
            &rules,
            &mut game,
            recipient,
            Command::DeclareWar {
                target: enemy,
                casus_belli: d::CasusBelli::Surprise,
            },
        )
        .unwrap();
    }
    d::apply_checked(
        &rules,
        &mut game,
        proposer,
        Command::Propose {
            target: third_party,
            give: Terms {
                open_borders: true,
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 20,
        },
    )
    .unwrap();
    d::apply_checked(
        &rules,
        &mut game,
        third_party,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    game.turn += 10;
    let garrison = deal_unit(&mut game, proposer, 9, "warrior");
    let enemy = deal_unit(&mut game, third_party, 10, "warrior");
    let unrelated = deal_unit(&mut game, third_party, 31, "warrior");
    let carrier = deal_unit(&mut game, third_party, 18, "aircraft_carrier");
    let fighter = deal_unit(&mut game, third_party, 18, "fighter");
    let base = Base::Carrier(carrier);
    game.systems
        .air
        .aircraft
        .insert(fighter, Aircraft { base, patrol: None });

    let trader = deal_unit(&mut game, third_party, 27, "trader");
    let route = game.trade_routes.insert(TradeRoute {
        owner: third_party,
        origin: third_party_city,
        destination: retained,
        trader,
        path: vec![PlotId(26), PlotId(27), PlotId(28)],
        path_domains: Vec::new(),
        path_index: 1,
        returning: false,
        elapsed_turns: 1,
        started_turn: None,
    });
    let spy = deal_unit(&mut game, third_party, 9, "spy");
    game.systems.espionage.spies.insert(
        spy,
        Spy {
            owner: third_party,
            level: 0,
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            status: MissionState::Ready {
                city: transferred,
                owner: proposer,
            },
            intel: Vec::new(),
        },
    );

    // The retained city's Plot 8 blocks one adjacent claim.
    let (game, events) = accept_city_deal(
        rules,
        game,
        Terms {
            cities: vec![transferred],
            peace: true,
            ..Terms::default()
        },
        Terms {
            peace: true,
            ..Terms::default()
        },
        1,
    );

    assert!(!c6_sim::systems::is_at_war(&game, recipient, proposer));
    assert!(c6_sim::systems::is_at_war(&game, recipient, third_party));
    for (id, plot) in [
        (garrison, 8),
        (enemy, 12),
        (unrelated, 31),
        (carrier, 25),
        (fighter, 25),
        (trader, 27),
        (spy, 26),
    ] {
        assert_eq!(
            game.units.get(id).unwrap().plot,
            PlotId(plot),
            "unit {id:?}"
        );
    }
    assert_eq!(game.systems.air.aircraft[&fighter].base, base);
    assert_eq!(c6_sim::trade::unit_route(&game, trader), Some(route));
    assert_eq!(
        game.systems.espionage.spies[&spy].status,
        MissionState::Ready {
            city: third_party_city,
            owner: third_party,
        }
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.contains("expelled after a city transfer"))
            .count(),
        3
    );
}

#[test]
fn stock_city_deal_keeps_its_luxury_and_access_when_the_source_transfers() {
    let (rules, mut game) = city_deal_fixture();
    let (recipient, proposer) = (PlayerId(0), PlayerId(1));
    let transferred = deal_city(&mut game, proposer, 9, &[]);
    let returned = deal_city(&mut game, recipient, 17, &[]);
    let fallback = prefer_first_city_fallback(&mut game);
    game.board.get_mut(PlotId(17)).unwrap().resource = Some("diamonds".into());
    let garrison = deal_unit(&mut game, proposer, 9, "warrior");

    // Plot 17 forces the first city to claim the Wheat. Its borders block three adjacent
    // claims of the returning city at Plot 17.
    let (game, events) = accept_city_deal(
        rules,
        game,
        Terms {
            cities: vec![transferred],
            ..Terms::default()
        },
        Terms {
            cities: vec![returned],
            luxuries: [("diamonds".into(), 1)].into(),
            open_borders: true,
            ..Terms::default()
        },
        4,
    );

    let city = game.cities.get(transferred).unwrap();
    assert_eq!(city.owner, recipient);
    assert!(city.territory.contains(&fallback));
    assert_eq!(game.cities.get(returned).unwrap().owner, proposer);
    assert_eq!(game.systems.diplomacy.treaties.len(), 2);
    assert_eq!(game.units.get(garrison).unwrap().plot, PlotId(9));
    assert!(
        !events
            .iter()
            .any(|event| event.contains("luxury source unavailable"))
    );
    assert!(
        !events
            .iter()
            .any(|event| event.contains("expelled after a city transfer"))
    );
}

#[test]
fn borrowed_offer_query_is_scoped_to_one_participant_owned_id() {
    let (rules, game) = fixture();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let actor = PlayerId(0);
    let sender = PlayerId(1);
    let expected = responses(&sim.rules, &sim.game, actor);
    let session = sim.decision_session();
    let view = session.player_view().unwrap();
    assert_eq!(view.player(), actor);
    assert!(view.known_player(sender).is_none());
    assert!(view.diplomatic_peer_options(sender).is_empty());
    assert!(view.diplomatic_offer_options(u32::MAX).is_empty());
    let scopes: Vec<_> = view.diplomatic_scopes().collect();
    assert_eq!(scopes, [d::DecisionScope::Offer(0)]);
    let options = view.diplomatic_scope_options(scopes[0]);
    assert_eq!(options.len(), 2);
    for (command, availability) in expected {
        assert_eq!(
            view.diplomatic_availability(&command),
            Some(availability.clone())
        );
        let command = EngineCommand::System(SystemCommand::Diplomacy(command));
        assert!(options.iter().any(|family| {
            family.availability == availability && family.choices.contains(&command)
        }));
        assert!(view.allows(&command).unwrap());
    }
    drop(session);
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    sim.game.active_player = PlayerId(2);
    let session = sim.decision_session();
    let stranger = session.player_view().unwrap();
    assert!(!stranger.diplomatic_scopes().any(|scope| scope == scopes[0]));
    assert!(stranger.diplomatic_scope_options(scopes[0]).is_empty());
    assert!(stranger.diplomatic_offer_options(0).is_empty());
    assert!(!stranger.allows(&engine_response(0, false)).unwrap());
}
