use c6_sim::model::DistrictKind;
use c6_sim::{
    action_space::Availability,
    content::stock_ruleset,
    diplomacy::{self as d, CasusBelli, Command, GovernorKind, Promotion, Terms},
    engine::Simulator,
    environment::{Event as EnvironmentEvent, HistoricMoment},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    yields::Yields,
};
use std::sync::Arc;

#[path = "support/city_state_opening.rs"]
mod city_state_opening;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/owner_activation.rs"]
mod owner_activation;

fn fixture() -> (Ruleset, Game) {
    fixture_with_barbarians(false)
}

fn fixture_with_barbarians(barbarians: bool) -> (Ruleset, Game) {
    fixture_with_rules(stock_ruleset(), barbarians)
}

fn fixture_with_rules(rules: Ruleset, barbarians: bool) -> (Ruleset, Game) {
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let city_state = PlayerId(2);
    if sim.game.players.get(city_state).unwrap().capital.is_none() {
        city_state_opening::found_city_state_capital(&mut sim, city_state);
    }
    let (rules, mut game) = (Arc::unwrap_or_clone(sim.rules), sim.game);
    game.turn = 0;
    game.systems.environment.carbon = Default::default();
    for a in [PlayerId(0), PlayerId(1), PlayerId(2)] {
        for b in [PlayerId(0), PlayerId(1), PlayerId(2)] {
            if a != b {
                game.players.get_mut(a).unwrap().met.insert(b);
            }
        }
    }
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(10000);
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .gold
        .set_cents(10000);
    (rules, game)
}
fn act(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) {
    d::validate(rules, game, actor, &cmd).unwrap();
    d::apply(rules, game, actor, cmd);
}
fn advance_owner_to(rules: &Ruleset, game: &mut Game, owner: PlayerId, turn: u32) {
    while game.turn < turn {
        game.turn += 1;
        c6_sim::systems::on_player_turn(rules, game, owner);
    }
}
fn city(game: &mut Game, owner: PlayerId, plot: PlotId, population: u32) -> CityId {
    let id = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population,
        loyalty: 100,
        territory: [plot].into(),
        ..City::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(id);
    let p = game.board.get_mut(plot).unwrap();
    p.owner = Some(owner);
    p.city = Some(id);
    id
}

fn moments(game: &Game, actor: PlayerId) -> Vec<(HistoricMoment, i32)> {
    game.systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            EnvironmentEvent::HistoricMoment {
                player,
                moment,
                points,
            } if *player == actor => Some((moment.clone(), *points)),
            _ => None,
        })
        .collect()
}
#[test]
fn offers_require_acceptance_and_gold_outlasts_quick_open_borders() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};
    let (rules, mut game) = fixture();
    game.systems.environment.speed_percent = 67;
    game.turn = 1;
    let a = PlayerId(0);
    let b = PlayerId(1);
    let payer_plot = game
        .units
        .get(game.players.get(a).unwrap().units[0])
        .unwrap()
        .plot;
    let income = city(&mut game, a, payer_plot, 1);
    game.cities
        .get_mut(income)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::FlatYields(Yields {
                gold: 500,
                ..Yields::ZERO
            }),
        });
    // Both sides must unlock border agreements; the assertions exercise a grant,
    // rather than the freely open borders of the pre-Early-Empire game.
    for actor in [a, b] {
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("early_empire".into());
    }
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: Terms {
                gold: 1000,
                gold_per_turn: 100,
                open_borders: true,
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 10,
        },
    );
    assert_eq!(game.players.get(a).unwrap().gold.cents(), 10000);
    assert!(!d::has_open_borders(&rules, &game, a, b));
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert_eq!(game.players.get(a).unwrap().gold.cents(), 9000);
    assert!(d::has_open_borders(&rules, &game, a, b));
    assert!(!d::has_open_borders(&rules, &game, b, a));
    assert_eq!(game.players.get(b).unwrap().gold.cents(), 11_000);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    for _ in 0..25 {
        owner_activation::next_activation(&mut sim, a);
    }
    assert!(!d::has_open_borders(&sim.rules, &sim.game, a, b));
    assert!(sim.game.systems.diplomacy.gold_installments[&0].registered);
    assert_eq!(sim.game.players.get(b).unwrap().gold.cents(), 13_500);
    for _ in 0..5 {
        owner_activation::next_activation(&mut sim, a);
    }
    assert_eq!(sim.game.players.get(b).unwrap().gold.cents(), 14_000);
    owner_activation::next_activation(&mut sim, a);
    assert_eq!(sim.game.players.get(b).unwrap().gold.cents(), 14_000);
    assert!(sim.game.systems.diplomacy.gold_installments.is_empty());
}
#[test]
fn acceptance_closes_an_offer_when_the_recipient_has_no_stockpile_room() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    game.players
        .get_mut(a)
        .unwrap()
        .resources
        .insert("iron".into(), 10);
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: Terms {
                gold: 9000,
                resources: [("iron".into(), 10)].into(),
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 30,
        },
    );
    let cap = c6_sim::ordinary_content::resource_stockpile_capacity(&rules, &game, b);
    game.players
        .get_mut(b)
        .unwrap()
        .resources
        .insert("iron".into(), cap);
    let mut expected = game.clone();
    expected.systems.diplomacy.offers[0].resolved = true;
    expected.systems.diplomacy.offers[0].outcome = Some(d::OfferOutcome::Unavailable);
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert_eq!(
        serde_json::to_value(&expected).unwrap(),
        serde_json::to_value(&game).unwrap()
    );
    assert_eq!(game.players.get(a).unwrap().gold.cents(), 10000);
}

#[test]
fn strategic_trade_uses_available_offer_stock_and_settles_the_accepted_quote() {
    use c6_sim::action_space::{ActionFamily, Knowledge};
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let seller = game.players.get_mut(a).unwrap();
    seller.resources.insert("iron".into(), 15);
    seller.reserved_resources.insert("iron".into(), 6);
    let offer_options = |sim: &Simulator, target| {
        sim.player_view()
            .unwrap()
            .diplomatic_peer_options(target)
            .into_iter()
            .find_map(|family| match family.choices {
                ActionFamily::NegotiatedDeal(options) if options.target == target => Some(options),
                _ => None,
            })
            .expect("negotiated deal options")
    };
    let cap = c6_sim::ordinary_content::resource_stockpile_capacity(&rules, &game, b);
    let recipient = game.players.get_mut(b).unwrap();
    recipient.resources.insert("iron".into(), cap);
    recipient.reserved_resources.insert("iron".into(), 1);
    game.active_player = b;
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    assert!(matches!(
        offer_options(&sim, a).receive.resources["iron"].maximum,
        Knowledge::Known(1)
    ));
    sim.game.active_player = a;
    let proposal = Command::Propose {
        target: b,
        give: Terms {
            resources: [("iron".into(), 10)].into(),
            ..Terms::default()
        },
        receive: Terms::default(),
        duration: 30,
    };
    assert!(d::validate(&sim.rules, &sim.game, a, &proposal).is_err());
    assert!(!offer_options(&sim, b).contains(&proposal));
    sim.game
        .players
        .get_mut(a)
        .unwrap()
        .resources
        .insert("iron".into(), 16);
    assert!(offer_options(&sim, b).contains(&proposal));
    let Simulator { rules, mut game } = sim;
    act(&rules, &mut game, a, proposal);

    // The recipient has room for one. The accepted quantity still settles in full.
    game.players
        .get_mut(a)
        .unwrap()
        .resources
        .insert("iron".into(), 2);
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    let seller = game.players.get(a).unwrap();
    assert_eq!(
        (seller.resources["iron"], seller.reserved_resources["iron"]),
        (0, 6)
    );
    let recipient = game.players.get(b).unwrap();
    assert_eq!(
        (
            recipient.resources["iron"],
            recipient.reserved_resources["iron"]
        ),
        (cap + 10, 1)
    );
    assert_eq!(
        game.systems.diplomacy.offers[0].outcome,
        Some(d::OfferOutcome::Accepted)
    );
}

#[test]
fn authored_strategic_deal_settles_installed_and_named_balances() {
    let mut rules = stock_ruleset();
    let (mut rules, mut game) = fixture_with_rules(rules, false);
    let a = PlayerId(0);
    let b = PlayerId(1);
    // Rules may add resources after the stored balance catalog was built.
    let ore = rules.resources["iron"].clone();
    rules.resources.insert("custom_ore".into(), ore);
    let seller = game.players.get_mut(a).unwrap();
    seller.resources.insert("iron".into(), 10);
    seller.resources.insert("custom_ore".into(), 8);
    let buyer = game.players.get_mut(b).unwrap();
    buyer.resources = serde_json::from_str(r#"{"niter":9}"#).unwrap();

    let give = Terms {
        resources: [("iron".into(), 4), ("custom_ore".into(), 2)].into(),
        ..Terms::default()
    };
    let receive = Terms {
        resources: [("niter".into(), 3)].into(),
        ..Terms::default()
    };
    d::apply_checked(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: give.clone(),
            receive: receive.clone(),
            duration: 30,
        },
    )
    .unwrap();
    d::apply_checked(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();

    let seller = &game.players.get(a).unwrap().resources;
    let buyer = &game.players.get(b).unwrap().resources;
    assert_eq!(
        (seller["custom_ore"], seller["iron"], seller["niter"]),
        (6, 6, 3)
    );
    assert_eq!(
        (buyer["custom_ore"], buyer["iron"], buyer["niter"]),
        (2, 4, 6)
    );
    let offer = &game.systems.diplomacy.offers[0];
    assert_eq!(offer.outcome, Some(d::OfferOutcome::Accepted));
    assert_eq!(offer.give, give);
    assert_eq!(offer.receive, receive);
}

#[test]
fn governors_establish_promote_and_lose_effects_when_reassigned() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let first = city(&mut game, a, PlotId(1), 3);
    let second = city(&mut game, a, PlotId(2), 2);
    game.players.get_mut(a).unwrap().governor_titles = 4;
    act(
        &rules,
        &mut game,
        a,
        Command::AppointGovernor {
            kind: GovernorKind::Pingala,
            city: first,
        },
    );
    act(
        &rules,
        &mut game,
        a,
        Command::PromoteGovernor {
            kind: GovernorKind::Pingala,
            promotion: Promotion::Researcher,
        },
    );
    let base = Yields {
        science: 1000,
        ..Yields::ZERO
    };
    assert_eq!(
        d::modify_city_yields(&rules, &game, first, base).science,
        1000
    );
    advance_owner_to(&rules, &mut game, a, 5);
    assert_eq!(
        d::modify_city_yields(&rules, &game, first, base).science,
        1300
    );
    act(
        &rules,
        &mut game,
        a,
        Command::AssignGovernor {
            kind: GovernorKind::Pingala,
            city: Some(second),
        },
    );
    assert_eq!(
        d::modify_city_yields(&rules, &game, first, base).science,
        1000
    );
    assert_eq!(
        d::modify_city_yields(&rules, &game, second, base).science,
        1000
    );
    advance_owner_to(&rules, &mut game, a, 10);
    assert_eq!(
        d::modify_city_yields(&rules, &game, second, base).science,
        1200
    );
    assert!(
        d::validate(
            &rules,
            &game,
            a,
            &Command::AssignGovernor {
                kind: GovernorKind::Pingala,
                city: Some(second)
            }
        )
        .is_err()
    );
}
#[test]
fn garrison_commander_loyalty_uses_current_ownership_and_wrapped_range() {
    let (rules, mut game) = fixture();
    let owner = PlayerId(0);
    let rival = PlayerId(1);
    let wrapped_plot = PlotId(game.board.width - 1);
    let host = city(&mut game, owner, PlotId(0), 3);
    let wrapped = city(&mut game, owner, wrapped_plot, 3);
    let at_limit = city(&mut game, owner, PlotId(9), 3);
    let too_far = city(&mut game, owner, PlotId(10), 3);
    let foreign = city(&mut game, rival, PlotId(1), 3);
    game.players.get_mut(owner).unwrap().governor_titles = 2;
    act(
        &rules,
        &mut game,
        owner,
        Command::AppointGovernor {
            kind: GovernorKind::Victor,
            city: host,
        },
    );
    act(
        &rules,
        &mut game,
        owner,
        Command::PromoteGovernor {
            kind: GovernorKind::Victor,
            promotion: Promotion::GarrisonCommander,
        },
    );

    let loyalty = |game: &Game, city| {
        let breakdown = d::loyalty_breakdown(&rules, game, city);
        (breakdown.governor, breakdown.governor_auras)
    };
    advance_owner_to(&rules, &mut game, owner, 2);
    assert_eq!(loyalty(&game, host), (8, 0));
    assert_eq!(loyalty(&game, wrapped), (0, 0));
    advance_owner_to(&rules, &mut game, owner, 3);
    assert_eq!(loyalty(&game, host), (8, 4));
    assert_eq!(loyalty(&game, wrapped), (0, 4));
    assert_eq!(loyalty(&game, at_limit), (0, 4));
    assert_eq!(loyalty(&game, too_far), (0, 0));
    assert_eq!(loyalty(&game, foreign), (0, 0));

    c6_sim::engine::transfer_city(&rules, &mut game, wrapped, rival).unwrap();
    assert_eq!(loyalty(&game, wrapped), (0, 0));
    c6_sim::engine::transfer_city(&rules, &mut game, host, rival).unwrap();
    assert_eq!(loyalty(&game, host), (0, 0));
    assert_eq!(loyalty(&game, at_limit), (0, 0));
}
#[test]
fn emissary_loyalty_from_city_state_excludes_host_and_appointing_owner() {
    let (rules, mut game) = fixture();
    let owner = PlayerId(0);
    let rival = PlayerId(1);
    let city_state = PlayerId(2);
    let host = game.players.get(city_state).unwrap().cities[0];
    let host_plot = game.cities.get(host).unwrap().plot;
    let plots = game.board.neighbors(host_plot);
    let own = city(&mut game, owner, plots[0], 3);
    let foreign = city(&mut game, rival, plots[1], 3);
    let player = game.players.get_mut(owner).unwrap();
    player.governor_titles = 2;
    player
        .known_plots
        .insert(host_plot, game.board.get(host_plot).unwrap().clone());
    act(
        &rules,
        &mut game,
        owner,
        Command::AppointGovernor {
            kind: GovernorKind::Amani,
            city: host,
        },
    );
    act(
        &rules,
        &mut game,
        owner,
        Command::PromoteGovernor {
            kind: GovernorKind::Amani,
            promotion: Promotion::Emissary,
        },
    );

    let loyalty = |game: &Game, city| {
        let breakdown = d::loyalty_breakdown(&rules, game, city);
        (breakdown.governor, breakdown.governor_auras)
    };
    advance_owner_to(&rules, &mut game, owner, 4);
    assert_eq!(loyalty(&game, foreign), (0, 0));
    advance_owner_to(&rules, &mut game, owner, 5);
    assert_eq!(loyalty(&game, host), (0, 0));
    assert_eq!(loyalty(&game, own), (0, 0));
    assert_eq!(loyalty(&game, foreign), (0, -2));

    act(
        &rules,
        &mut game,
        owner,
        Command::DeclareWar {
            target: city_state,
            casus_belli: CasusBelli::Surprise,
        },
    );
    assert_eq!(loyalty(&game, foreign), (0, 0));
}
#[test]
fn rebellion_preserves_city_and_district_identity_then_defection_is_external() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let weak = city(&mut game, a, PlotId(5), 1);
    let _strong = city(&mut game, b, PlotId(6), 30);
    let district = game.districts.insert(District {
        city: weak,
        kind: DistrictKind::Campus,
        plot: PlotId(7),
        ..District::default()
    });
    game.cities.get_mut(weak).unwrap().districts.push(district);
    game.cities.get_mut(weak).unwrap().loyalty = 1;
    assert!(d::loyalty_change(&rules, &game, weak) < 0);
    d::settle_city_loyalty(&rules, &mut game, weak);
    let free = game.cities.get(weak).unwrap().owner;
    assert_eq!(game.players.get(free).unwrap().kind, PlayerKind::FreeCities);
    assert_eq!(game.cities.get(weak).unwrap().districts, vec![district]);
    assert_eq!(game.districts.get(district).unwrap().city, weak);
    game.cities.get_mut(weak).unwrap().loyalty = 0;
    d::settle_city_loyalty(&rules, &mut game, weak);
    assert_eq!(
        game.systems
            .diplomacy
            .defections
            .get(&weak)
            .map(|i| i.recipient),
        Some(b)
    );
    assert_eq!(game.cities.get(weak).unwrap().owner, b);
    assert_eq!(
        game.systems.diplomacy.defections[&weak].previous_owner,
        free
    );
    act(
        &rules,
        &mut game,
        b,
        Command::RespondDefection {
            city: weak,
            accept: true,
        },
    );
    assert_eq!(game.cities.get(weak).unwrap().owner, b);
}
#[test]
fn envoy_threshold_and_amani_ties_are_deterministic() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let cs = PlayerId(2);
    let state_city = game.players.get(cs).unwrap().cities[0];
    let plot = game.cities.get(state_city).unwrap().plot;
    game.players
        .get_mut(b)
        .unwrap()
        .known_plots
        .insert(plot, game.board.get(plot).unwrap().clone());
    game.players.get_mut(b).unwrap().governor_titles = 1;
    game.players.get_mut(b).unwrap().envoys.insert(cs, 1);
    act(
        &rules,
        &mut game,
        b,
        Command::AppointGovernor {
            kind: GovernorKind::Amani,
            city: state_city,
        },
    );
    assert_eq!(d::suzerain(&game, cs), None);
    advance_owner_to(&rules, &mut game, b, 4);
    game.turn += 1;
    c6_sim::systems::on_player_turn(&rules, &mut game, a);
    assert_eq!(d::effective_envoys(&game, b, cs), 1);
    assert_eq!(d::suzerain(&game, cs), None);
    c6_sim::systems::on_player_turn(&rules, &mut game, b);
    assert_eq!(d::effective_envoys(&game, b, cs), 3);
    assert_eq!(d::suzerain(&game, cs), Some(b));
    game.players.get_mut(a).unwrap().envoys.insert(cs, 3);
    assert_eq!(d::suzerain(&game, cs), None);
}
#[test]
fn suzerain_can_overtake_an_earlier_tie_after_amani_establishes() {
    let (_, mut game) = fixture();
    let (a, b, cs) = (PlayerId(0), PlayerId(1), PlayerId(2));
    for rival in [a, b] {
        game.players.get_mut(rival).unwrap().envoys.insert(cs, 4);
    }
    let host = game.players.get(cs).unwrap().cities[0];
    let contender = game.players.insert(Player {
        kind: PlayerKind::Major,
        alive: true,
        envoys: [(cs, 1)].into(),
        governors: vec![Governor {
            kind: "amani".into(),
            city: Some(host),
            promotions: ["puppeteer".into()].into(),
            established_turn: 5,
            ..Governor::default()
        }],
        ..Player::default()
    });
    game.turn = 4;
    assert_eq!(d::suzerain(&game, cs), None);

    game.turn = 5;
    assert_eq!(d::effective_envoys(&game, contender, cs), 6);
    assert_eq!(d::suzerain(&game, cs), Some(contender));
    game.players.get_mut(b).unwrap().envoys.insert(cs, 6);
    assert_eq!(d::suzerain(&game, cs), None);
}
#[test]
fn stock_reconquest_uses_the_occupation_flag_after_peace_and_in_fog() {
    let (rules, mut game) = fixture();
    let (actor, target, third_party) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let plot = game
        .board
        .ids()
        .find(|&plot| {
            game.board.get(plot).unwrap().city.is_none()
                && !game.players.get(actor).unwrap().visible.contains(&plot)
        })
        .unwrap();
    let home = game
        .board
        .ids()
        .find(|&candidate| {
            game.board.get(candidate).unwrap().city.is_none()
                && game
                    .board
                    .distance(candidate, plot)
                    .is_some_and(|distance| distance > 5)
        })
        .unwrap();
    city(&mut game, actor, home, 3);
    let captured = city(&mut game, target, plot, 3);
    game.cities.get_mut(captured).unwrap().founder = actor;
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("defensive_tactics".into());
    act(&rules, &mut game, actor, Command::Denounce { target });
    game.turn = 5;
    let order = Command::DeclareWar {
        target,
        casus_belli: CasusBelli::Reconquest,
    };
    let engine_order =
        c6_sim::Command::System(c6_sim::systems::SystemCommand::Diplomacy(order.clone()));
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };

    configuration_fixture::repair(&mut sim, actor);

    let check = |sim: &Simulator, expected| {
        let view = sim.player_view().unwrap();
        assert!(!sim.game.players.get(actor).unwrap().visible.contains(&plot));
        assert_eq!(view.diplomatic_availability(&order), expected);
        assert_eq!(view.allows(&engine_order).unwrap(), expected.is_some());
        assert_eq!(
            view.diplomatic_scope_options(d::DecisionScope::Relationship(target))
                .into_iter()
                .find(|family| family.choices.contains(&engine_order))
                .map(|family| family.availability),
            expected
        );
        assert_eq!(
            d::validate(&sim.rules, &sim.game, actor, &order).is_ok(),
            expected.is_some()
        );
    };

    check(&sim, None);
    d::record_city_capture(&mut sim.game, target, captured, actor);
    check(&sim, None);

    let city = sim.game.cities.get_mut(captured).unwrap();
    city.founder = third_party;
    city.occupied = true;
    city.owner_before_occupation = Some(third_party);
    check(&sim, None);

    let city = sim.game.cities.get_mut(captured).unwrap();
    city.owner_before_occupation = Some(actor);
    check(&sim, Some(Availability::Known));

    let city = sim.game.cities.get_mut(captured).unwrap();
    city.occupied = false;
    check(&sim, None);

    act(
        &sim.rules,
        &mut sim.game,
        target,
        Command::DeclareWar {
            target: actor,
            casus_belli: CasusBelli::Surprise,
        },
    );
    sim.game.systems.pending_captures.insert(
        captured,
        c6_sim::systems::PendingCapture {
            captor: target,
            previous_owner: actor,
        },
    );
    sim.game.active_player = target;
    sim.execute(
        target,
        c6_sim::Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
            city: captured,
            disposition: c6_sim::systems::CaptureDisposition::Keep,
        }),
    )
    .unwrap();
    assert!(sim.game.cities.get(captured).unwrap().occupied);

    sim.game.turn = 15;
    let peace = Terms {
        peace: true,
        ..Terms::default()
    };
    accept_border_agreement(
        &sim.rules,
        &mut sim.game,
        actor,
        target,
        peace.clone(),
        peace,
        10,
    );
    assert!(!sim.game.cities.get(captured).unwrap().occupied);

    sim.game.active_player = actor;
    sim.game.turn = 40;
    check(&sim, None);
    act(
        &sim.rules,
        &mut sim.game,
        actor,
        Command::Denounce { target },
    );
    check(&sim, None);
    sim.game.turn += 5;
    check(&sim, Some(Availability::Known));
    sim.execute(actor, engine_order).unwrap();
    assert!(c6_sim::systems::is_at_war(&sim.game, actor, target));
}

#[test]
fn formal_war_waits_five_turns_and_peace_requires_ten_turns() {
    let (rules, mut game) = fixture_with_barbarians(true);
    let a = PlayerId(0);
    let b = PlayerId(1);
    let home = city(&mut game, a, PlotId(1), 3);
    let amenities = c6_sim::query::amenities(&rules, &game, home);
    act(&rules, &mut game, a, Command::Denounce { target: b });
    let war = Command::DeclareWar {
        target: b,
        casus_belli: CasusBelli::Formal,
    };
    assert!(d::validate(&rules, &game, a, &war).is_err());
    game.turn = 5;
    act(&rules, &mut game, a, war);
    use c6_sim::research_boosts::Historical;
    assert_eq!(
        history_count(&game, b, Historical::DeclarationOfWarReceived),
        1
    );
    assert_eq!(
        history_count(&game, a, Historical::DeclarationOfWarReceived),
        0
    );
    assert_eq!(
        history_count(&game, a, Historical::WarDeclaredWithCasusBelli),
        0
    );
    let peace = Command::Propose {
        target: b,
        give: Terms {
            peace: true,
            ..Terms::default()
        },
        receive: Terms {
            peace: true,
            ..Terms::default()
        },
        duration: 10,
    };
    assert!(d::validate(&rules, &game, a, &peace).is_err());
    game.turn = 15;
    game.systems
        .diplomacy
        .weariness_by_war
        .extend([(d::directed_key(a, b), 2450), (d::directed_key(b, a), 400)]);
    d::settle_war_weariness(&mut game, a);
    game.systems
        .diplomacy
        .weariness_battle_plots
        .extend([(a, PlotId(1)), (b, PlotId(1))]);
    let mut liberated = game.clone();
    d::peace_after_liberation(&mut liberated, a, b);
    assert_eq!(liberated.systems.diplomacy.weariness[&a], 400);
    assert_eq!(liberated.systems.diplomacy.weariness[&b], 0);
    assert_eq!(
        liberated.systems.diplomacy.weariness_battle_plots,
        [(a, PlotId(1))].into()
    );
    act(&rules, &mut game, a, peace);
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert!(!c6_sim::systems::is_at_war(&game, a, b));
    assert_eq!(game.systems.diplomacy.weariness[&a], 400);
    assert_eq!(game.systems.diplomacy.weariness[&b], 0);
    assert_eq!(
        game.systems.diplomacy.weariness_battle_plots,
        [(a, PlotId(1))].into()
    );
    assert!(
        d::validate(
            &rules,
            &game,
            a,
            &Command::DeclareWar {
                target: b,
                casus_belli: CasusBelli::Surprise
            }
        )
        .is_err()
    );
    assert_eq!(c6_sim::query::amenities(&rules, &game, home), amenities - 2);
    let barbarians = game
        .players
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian && p.alive)
        .unwrap()
        .0;
    assert!(c6_sim::systems::is_at_war(&game, a, barbarians));
    game.turn += 1;
    d::on_round(&rules, &mut game);
    assert_eq!(game.systems.diplomacy.weariness[&a], 400);
    d::settle_war_weariness(&mut game, a);
    assert_eq!(game.systems.diplomacy.weariness[&a], 200);
    assert_eq!(c6_sim::query::amenities(&rules, &game, home), amenities);
}

#[test]
fn citystate_quest_completion_awards_exactly_one_envoy() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let cs = PlayerId(2);
    let tech = rules.technologies.keys().next().unwrap().clone();
    act(
        &rules,
        &mut game,
        cs,
        Command::IssueQuest {
            target: a,
            quest: d::Quest::Research(tech.clone()),
        },
    );
    assert!(
        d::validate(
            &rules,
            &game,
            cs,
            &Command::IssueQuest {
                target: a,
                quest: d::Quest::TradeRoute
            }
        )
        .is_err()
    );
    game.players.get_mut(a).unwrap().technologies.insert(tech);
    game.turn = 1;
    d::on_round(&rules, &mut game);
    assert_eq!(d::effective_envoys(&game, a, cs), 1);
    game.turn = 2;
    d::on_round(&rules, &mut game);
    assert_eq!(d::effective_envoys(&game, a, cs), 1);
}
#[test]
fn friendship_and_alliance_expire_without_allowing_early_war() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    // Civil Service enables alliances in both empires. Early Empire ensures
    // expired alliance access is tested against closed ordinary borders.
    for actor in [a, b] {
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .extend(["early_empire".into(), "civil_service".into()]);
    }
    let terms = Terms {
        friendship: true,
        ..Terms::default()
    };
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: terms.clone(),
            receive: terms,
            duration: 10,
        },
    );
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert!(
        d::validate(
            &rules,
            &game,
            a,
            &Command::DeclareWar {
                target: b,
                casus_belli: CasusBelli::Surprise
            }
        )
        .is_err()
    );
    let terms = Terms {
        alliance: Some(d::AllianceKind::Research),
        ..Terms::default()
    };
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: terms.clone(),
            receive: terms,
            duration: 10,
        },
    );
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 1,
            accept: true,
        },
    );
    for partner in [a, b] {
        assert_eq!(
            history_count(
                &game,
                partner,
                c6_sim::research_boosts::Historical::AllianceFormed
            ),
            1
        );
        assert_eq!(
            history_count(
                &game,
                partner,
                c6_sim::research_boosts::Historical::AllianceLevelTwo
            ),
            0
        );
    }
    assert!(d::has_open_borders(&rules, &game, a, b));
    assert!(d::has_open_borders(&rules, &game, b, a));
    for turn in 1..=30 {
        game.turn = turn;
        d::on_round(&rules, &mut game);
    }
    assert!(d::has_open_borders(&rules, &game, a, b));
    assert!(d::has_open_borders(&rules, &game, b, a));
    let declare_war = Command::DeclareWar {
        target: b,
        casus_belli: CasusBelli::Surprise,
    };
    assert!(d::validate(&rules, &game, a, &declare_war).is_err());

    game.turn = 31;
    d::on_round(&rules, &mut game);
    assert!(!d::has_open_borders(&rules, &game, a, b));
    assert!(!d::has_open_borders(&rules, &game, b, a));
    assert!(d::validate(&rules, &game, a, &declare_war).is_ok());
}

#[test]
fn envoy_tiers_are_local_and_geneva_modifies_recurring_empire_science() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let cs = PlayerId(2);
    // This test concerns Geneva, independent of the configured roster's first
    // identity (Akkad in the complete ordinary city-state catalog).
    let state = game.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.identity = d::CityStateIdentity::Geneva;
    state.category = d::CityStateCategory::Scientific;
    game.players.get_mut(cs).unwrap().civilization = "geneva".into();
    game.players.get_mut(cs).unwrap().name = "Geneva".into();
    let capital = city(&mut game, a, PlotId(1), 2);
    game.players.get_mut(a).unwrap().capital = Some(capital);
    let campus = game.districts.insert(District {
        city: capital,
        kind: DistrictKind::Campus,
        plot: PlotId(2),
        buildings: ["library".into()].into(),
        ..District::default()
    });
    game.cities.get_mut(capital).unwrap().districts.push(campus);
    game.players.get_mut(a).unwrap().envoys.insert(cs, 1);
    assert_eq!(d::city_yields(&rules, &game, capital).science, 200);
    // Ethiopia-pack tiers attach +1/+2/+3 to the corresponding buildings.
    // These flat envoy tiers remain city-local. Geneva's peaceful +15%
    // composes once at the recurring empire Science boundary after suzerainty.
    game.districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .install("university".into());
    game.players.get_mut(a).unwrap().envoys.insert(cs, 3);
    assert_eq!(d::city_yields(&rules, &game, capital).science, 400);
    assert_eq!(
        c6_sim::query::city_yields(&rules, &game, capital).science,
        1700
    );
    assert_eq!(
        c6_sim::query::recurring_science_percent(&rules, &game, a),
        15
    );
    // Geneva adds 652 Q8 units to 4352. The resulting 5004 Q8 is 1954 hundredths.
    assert_eq!(
        c6_sim::query::player_recurring_science(&rules, &game, a),
        1954
    );
    game.districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .install("research_lab".into());
    game.players.get_mut(a).unwrap().envoys.insert(cs, 6);
    assert_eq!(d::city_yields(&rules, &game, capital).science, 700);
    // The Research Lab and its envoy tier bring the base to 7680 Q8.
    assert_eq!(
        c6_sim::query::city_yields(&rules, &game, capital).science,
        3000
    );
    assert_eq!(
        c6_sim::query::player_recurring_science(&rules, &game, a),
        3450
    );

    game.diplomacy.relation_mut(a, PlayerId(1)).at_war = true;
    assert_eq!(d::city_yields(&rules, &game, capital).science, 700);
    assert_eq!(
        c6_sim::query::recurring_science_percent(&rules, &game, a),
        0
    );
    assert_eq!(
        c6_sim::query::player_recurring_science(&rules, &game, a),
        c6_sim::query::city_yields(&rules, &game, capital).science
    );
}

#[test]
fn training_and_harvest_hooks_follow_establishment_and_promotions() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let first = city(&mut game, a, PlotId(1), 3);
    let second = city(&mut game, a, PlotId(2), 3);
    game.players.get_mut(a).unwrap().governor_titles = 3;
    act(
        &rules,
        &mut game,
        a,
        Command::AppointGovernor {
            kind: GovernorKind::Magnus,
            city: first,
        },
    );
    act(
        &rules,
        &mut game,
        a,
        Command::PromoteGovernor {
            kind: GovernorKind::Magnus,
            promotion: Promotion::Provision,
        },
    );
    act(
        &rules,
        &mut game,
        a,
        Command::AppointGovernor {
            kind: GovernorKind::Liang,
            city: second,
        },
    );
    assert_eq!(d::harvest_percent(&game, first), 0);
    assert_eq!(d::builder_charges(&game, second), 0);
    advance_owner_to(&rules, &mut game, a, 5);
    assert_eq!(d::harvest_percent(&game, first), 50);
    assert_eq!(d::builder_charges(&game, second), 1);
    assert!(!d::settler_consumes_population(&game, first));
}

#[test]
fn direct_citystate_peace_restores_envoy_access_without_reparations_or_a_ballot() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let cs = PlayerId(2);
    let home = city(&mut game, a, PlotId(1), 2);
    let state = game.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.category = d::CityStateCategory::Scientific;
    let state_city = game.players.get(cs).unwrap().cities[0];
    let plot = game.cities.get(state_city).unwrap().plot;
    let attacker = game.players.get_mut(a).unwrap();
    attacker.capital = Some(home);
    attacker.governor_titles = 1;
    attacker
        .known_plots
        .insert(plot, game.board.get(plot).unwrap().clone());
    attacker.envoys.insert(cs, 3);
    attacker.unassigned_envoys = 1;
    game.players.get_mut(b).unwrap().envoys.insert(cs, 5);
    act(
        &rules,
        &mut game,
        a,
        Command::AppointGovernor {
            kind: GovernorKind::Amani,
            city: state_city,
        },
    );
    advance_owner_to(&rules, &mut game, a, 5);
    assert_eq!(d::effective_envoys(&game, a, cs), 5);
    assert_eq!(d::suzerain(&game, cs), None);
    assert_eq!(d::city_yields(&rules, &game, home).science, 100);

    act(
        &rules,
        &mut game,
        a,
        Command::DeclareWar {
            target: cs,
            casus_belli: CasusBelli::Surprise,
        },
    );
    let attacker = game.players.get(a).unwrap();
    assert!(!attacker.envoys.contains_key(&cs));
    assert_eq!(attacker.unassigned_envoys, 1);
    assert_eq!(attacker.governors[0].city, None);
    assert_eq!(d::effective_envoys(&game, a, cs), 0);
    assert_eq!(d::effective_envoys(&game, b, cs), 5);
    assert_eq!(d::suzerain(&game, cs), Some(b));
    assert_eq!(d::grievances(&game, b, a), 50);
    assert_eq!(d::city_yields(&rules, &game, home).science, 0);
    assert!(d::validate(&rules, &game, a, &Command::SendEnvoy { city_state: cs }).is_err());
    let sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let envoy = Command::SendEnvoy { city_state: cs };
    assert_eq!(
        sim.player_view().unwrap().diplomatic_availability(&envoy),
        None
    );
    let Simulator { rules, mut game } = sim;

    game.turn = 15;
    let peace = Command::MakePeace { city_state: cs };
    let key = Diplomacy::key(a, cs);
    game.systems.diplomacy.weariness_by_war.extend([
        (d::directed_key(a, cs), 4_800),
        (d::directed_key(cs, a), 2_500),
    ]);
    let gold = [a, cs].map(|player| game.players.get(player).unwrap().gold);
    let grievances = d::grievances(&game, b, a);
    let sim = Simulator { rules, game };
    let before = sim.snapshot_json().unwrap();
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), a);
    assert_eq!(
        view.diplomatic_availability(&peace),
        Some(Availability::Known)
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);

    let Simulator { rules, mut game } = sim;
    d::apply_checked(&rules, &mut game, a, peace).unwrap();
    assert_eq!(game.active_player, a);
    assert!(game.systems.diplomacy.offers.is_empty());
    assert!(game.systems.diplomacy.treaties.is_empty());
    assert!(!game.systems.diplomacy.wars.contains_key(&key));
    assert_eq!(game.diplomacy.relation(a, cs).unwrap().peace_until, 25);
    assert_eq!(
        game.systems.diplomacy.weariness_by_war[&d::directed_key(a, cs)],
        2_800
    );
    assert_eq!(
        game.systems.diplomacy.weariness_by_war[&d::directed_key(cs, a)],
        500
    );
    assert_eq!(
        [a, cs].map(|player| game.players.get(player).unwrap().gold),
        gold
    );
    assert_eq!(d::grievances(&game, b, a), grievances);
    assert!(!c6_sim::systems::is_at_war(&game, a, cs));
    assert_eq!(d::effective_envoys(&game, a, cs), 0);
    assert_eq!(d::city_yields(&rules, &game, home).science, 0);
    act(&rules, &mut game, a, Command::SendEnvoy { city_state: cs });
    assert_eq!(d::effective_envoys(&game, a, cs), 1);
    assert_eq!(d::city_yields(&rules, &game, home).science, 100);
}

#[test]
fn aligned_citystate_war_retains_envoys_and_peace_restores_their_yields() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let cs = PlayerId(2);
    let home = city(&mut game, a, PlotId(1), 2);
    let state = game.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.category = d::CityStateCategory::Scientific;
    let attacker = game.players.get_mut(a).unwrap();
    attacker.capital = Some(home);
    attacker.envoys.insert(cs, 2);
    game.players.get_mut(b).unwrap().envoys.insert(cs, 3);
    assert_eq!(d::city_yields(&rules, &game, home).science, 100);
    act(
        &rules,
        &mut game,
        a,
        Command::DeclareWar {
            target: b,
            casus_belli: CasusBelli::Surprise,
        },
    );
    assert!(c6_sim::systems::is_at_war(&game, a, cs));
    let key = Diplomacy::key(a, cs);
    assert_eq!(game.systems.diplomacy.wars[&key].aggressor, cs);
    assert_eq!(game.systems.diplomacy.aligned_wars[&key], b);
    assert_eq!(game.players.get(a).unwrap().envoys[&cs], 2);
    assert_eq!(d::suzerain(&game, cs), Some(b));
    assert_eq!(d::city_yields(&rules, &game, home).science, 0);
    game.systems.diplomacy.weariness_by_war.extend([
        (d::directed_key(a, b), 5_800),
        (d::directed_key(b, a), 4_800),
    ]);

    let mut displaced = game.clone();
    displaced.players.get_mut(a).unwrap().unassigned_envoys = 1;
    act(
        &rules,
        &mut displaced,
        a,
        Command::SendEnvoy { city_state: cs },
    );
    assert!(c6_sim::systems::is_at_war(&displaced, a, b));
    assert!(!c6_sim::systems::is_at_war(&displaced, a, cs));
    assert_eq!(
        displaced.systems.diplomacy.weariness_by_war[&d::directed_key(a, b)],
        5_800
    );

    game.turn = 10;
    let peace = Terms {
        peace: true,
        ..Terms::default()
    };
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: peace.clone(),
            receive: peace,
            duration: 10,
        },
    );
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert!(!c6_sim::systems::is_at_war(&game, a, cs));
    assert_eq!(game.systems.diplomacy.weariness[&a], 3_800);
    assert_eq!(game.systems.diplomacy.weariness[&b], 2_800);
    assert_eq!(game.players.get(a).unwrap().envoys[&cs], 2);
    assert_eq!(d::city_yields(&rules, &game, home).science, 100);
    assert!(
        !moments(&game, a)
            .iter()
            .any(|(moment, _)| { matches!(moment, HistoricMoment::EnemyCityStatePacified { .. }) })
    );
    game.turn += 1;
    d::on_round(&rules, &mut game);
    d::settle_war_weariness(&mut game, a);
    assert_eq!(game.systems.diplomacy.weariness[&a], 3_600);
}

#[test]
fn first_suzerain_is_worldwide_per_city_state_and_obsolete_after_classical() {
    for era in [Era::Classical, Era::Medieval] {
        let (rules, mut game) = fixture();
        let (a, b, cs) = (PlayerId(0), PlayerId(1), PlayerId(2));
        game.world.era = era;
        d::grant_envoys(&rules, &mut game, a, cs, 1);
        let host = game.players.get(cs).unwrap().cities[0];
        let plot = game.cities.get(host).unwrap().plot;
        let seen_plot = game.board.get(plot).unwrap().clone();
        let actor = game.players.get_mut(a).unwrap();
        actor.known_plots.insert(plot, seen_plot);
        actor.governor_titles = 1;
        act(
            &rules,
            &mut game,
            a,
            Command::AppointGovernor {
                kind: GovernorKind::Amani,
                city: host,
            },
        );
        assert_eq!(d::suzerain(&game, cs), None);
        let moment = HistoricMoment::CityStateFirstSuzerain { city_state: cs };
        assert!(!moments(&game, a).contains(&(moment.clone(), 2)));
        let score = game.players.get(a).unwrap().era_score;

        advance_owner_to(&rules, &mut game, a, 5);
        d::on_round(&rules, &mut game);
        assert_eq!(d::suzerain(&game, cs), Some(a));
        assert_eq!(game.players.get(a).unwrap().envoys[&cs], 1);
        let expected = if era == Era::Classical { 2 } else { 0 };
        assert_eq!(game.players.get(a).unwrap().era_score, score + expected);
        assert_eq!(
            moments(&game, a).contains(&(moment.clone(), 2)),
            expected > 0
        );
        assert!(
            game.systems
                .environment
                .world_firsts
                .contains("city-state-first-suzerain:2")
        );

        let mut resumed: Game =
            serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        d::grant_envoys(&rules, &mut resumed, b, cs, 4);
        assert_eq!(d::suzerain(&resumed, cs), Some(b));
        assert!(!moments(&resumed, b).contains(&(moment.clone(), 2)));
        d::grant_envoys(&rules, &mut resumed, a, cs, 2);
        assert_eq!(d::suzerain(&resumed, cs), Some(a));
        assert_eq!(
            moments(&resumed, a)
                .iter()
                .filter(|(entry, _)| *entry == moment)
                .count(),
            usize::from(expected > 0)
        );
    }
}

#[test]
fn envoys_pacify_and_return_active_enemy_levies_on_each_real_transition() {
    use c6_sim::{
        engine::{Command as EngineCommand, Simulator},
        systems::SystemCommand,
    };
    use std::sync::Arc;

    let (rules, mut game) = fixture();
    game.turn = 1;
    let (a, b, cs) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let pacification_moments = |game: &Game| {
        moments(game, a)
            .into_iter()
            .filter(|(moment, _)| {
                matches!(
                    moment,
                    HistoricMoment::EnemyCityStatePacified { .. }
                        | HistoricMoment::LeviedArmyStandsDown { .. }
                )
            })
            .collect::<Vec<_>>()
    };
    let era_score_without_discoveries = |game: &Game| {
        // Becoming Suzerain can reveal natural wonders and continents in the same action.
        let discovery_score: i32 = moments(game, a)
            .into_iter()
            .filter_map(|(moment, points)| {
                matches!(
                    moment,
                    HistoricMoment::NaturalWonder { .. } | HistoricMoment::Continent { .. }
                )
                .then_some(points)
            })
            .sum();
        game.players.get(a).unwrap().era_score - discovery_score
    };
    d::grant_envoys(&rules, &mut game, b, cs, 5);
    d::grant_envoys(&rules, &mut game, a, cs, 3);
    game.players.get_mut(a).unwrap().unassigned_envoys = 4;
    place_levy_on_open_plots(&mut game, cs);
    let warrior = game.players.get(cs).unwrap().units[0];
    let levy = Command::LevyArmy { city_state: cs };
    let levy_price = d::levy_price(&rules, &game, b, cs);
    assert!(levy_price > 0);
    game.players
        .get_mut(b)
        .unwrap()
        .gold
        .set_cents(2 * levy_price + 1);
    act(&rules, &mut game, b, levy.clone());
    act(
        &rules,
        &mut game,
        a,
        Command::DeclareWar {
            target: b,
            casus_belli: CasusBelli::Surprise,
        },
    );
    assert!(c6_sim::systems::is_at_war(&game, a, cs));
    let envoy = Command::SendEnvoy { city_state: cs };
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let engine_envoy = EngineCommand::System(SystemCommand::Diplomacy(envoy.clone()));
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.diplomatic_availability(&envoy),
        Some(Availability::Known)
    );
    assert!(
        view.diplomatic_peer_options(cs)
            .iter()
            .any(|family| family.choices.contains(&engine_envoy))
    );
    let first_score = era_score_without_discoveries(&sim.game);
    sim.execute(a, engine_envoy.clone()).unwrap();
    assert!(c6_sim::systems::is_at_war(&sim.game, a, cs));
    assert_eq!(era_score_without_discoveries(&sim.game), first_score);
    assert_eq!(sim.game.units.get(warrior).unwrap().owner, b);
    sim.execute(a, engine_envoy.clone()).unwrap();
    assert_eq!(d::suzerain(&sim.game, cs), None);
    assert!(!c6_sim::systems::is_at_war(&sim.game, a, cs));
    assert!(c6_sim::systems::is_at_war(&sim.game, a, b));
    assert_eq!(sim.game.players.get(a).unwrap().envoys[&cs], 5);
    assert_eq!(sim.game.players.get(b).unwrap().envoys[&cs], 5);
    assert_eq!(sim.game.units.get(warrior).unwrap().owner, cs);
    let pacified = HistoricMoment::EnemyCityStatePacified {
        city_state: cs,
        former_suzerain: b,
    };
    let stand_down = HistoricMoment::LeviedArmyStandsDown {
        city_state: cs,
        former_suzerain: b,
    };
    assert_eq!(
        pacification_moments(&sim.game),
        [(pacified.clone(), 2), (stand_down.clone(), 2)]
    );

    d::grant_envoys(&sim.rules, &mut sim.game, b, cs, 1);
    assert!(c6_sim::systems::is_at_war(&sim.game, a, cs));
    act(&sim.rules, &mut sim.game, b, levy);
    assert_eq!(sim.game.players.get(b).unwrap().gold.cents(), 1);
    let mut expired = sim.game.clone();
    expire_test_levy(&sim.rules, &mut expired, cs);
    d::apply_checked(&sim.rules, &mut expired, a, envoy).unwrap();
    assert_eq!(
        pacification_moments(&expired),
        [
            (pacified.clone(), 2),
            (stand_down.clone(), 2),
            (pacified.clone(), 2)
        ]
    );
    assert_eq!(expired.units.get(warrior).unwrap().owner, cs);

    sim.execute(a, engine_envoy.clone()).unwrap();
    sim.execute(a, engine_envoy).unwrap();
    d::advance_levies(&sim.rules, &mut sim.game);
    assert_eq!(d::suzerain(&sim.game, cs), Some(a));
    assert_eq!(
        pacification_moments(&sim.game),
        [
            (pacified.clone(), 2),
            (stand_down.clone(), 2),
            (pacified, 2),
            (stand_down, 2)
        ]
    );
    assert_eq!(era_score_without_discoveries(&sim.game), first_score + 8);
}

fn expire_test_levy(rules: &Ruleset, game: &mut Game, city_state: PlayerId) {
    game.systems
        .diplomacy
        .levies
        .last_mut()
        .unwrap()
        .stock_turns_remaining = Some(1);
    assert_eq!(d::on_player_turn(rules, game, city_state).len(), 1);
}

fn place_levy_on_open_plots(game: &mut Game, city_state: PlayerId) {
    let units = game.players.get(city_state).unwrap().units.clone();
    let plots: Vec<_> = game
        .board
        .ids()
        .filter(|&plot| {
            let tile = game.board.get(plot).unwrap();
            tile.owner.is_none()
                && c6_sim::query::is_passable_land(tile)
                && game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .take(units.len())
        .collect();
    for (id, plot) in units.into_iter().zip(plots) {
        game.units.get_mut(id).unwrap().plot = plot;
    }
}

#[test]
fn army_levy_scores_each_purchase_with_a_six_tile_wartime_threshold() {
    let (rules, mut game) = fixture();
    let (a, b, cs) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let state_plot = game
        .cities
        .get(game.players.get(cs).unwrap().cities[0])
        .unwrap()
        .plot;
    let free_plot_at = |distance| {
        (0..game.board.plots.len() as u32)
            .map(PlotId)
            .find(|&id| {
                game.board.get(id).is_some_and(|plot| plot.city.is_none())
                    && game.board.distance(id, state_plot) == Some(distance)
            })
            .unwrap()
    };
    let near = free_plot_at(6);
    let far = free_plot_at(7);
    let home = free_plot_at(1);
    city(&mut game, b, far, 1);
    let taj = city(&mut game, a, home, 1);
    game.world.wonders.insert("taj_mahal".into(), taj);
    d::grant_envoys(&rules, &mut game, a, cs, 3);
    game.players.get_mut(a).unwrap().gold.set_cents(50_000);
    place_levy_on_open_plots(&mut game, cs);
    let score = game.players.get(a).unwrap().era_score;
    act(
        &rules,
        &mut game,
        a,
        Command::DeclareWar {
            target: b,
            casus_belli: CasusBelli::Surprise,
        },
    );
    let levy = Command::LevyArmy { city_state: cs };
    act(&rules, &mut game, a, levy.clone());
    assert!(d::apply_checked(&rules, &mut game, a, levy.clone()).is_err());
    assert_eq!(game.players.get(a).unwrap().era_score, score + 1);
    game.turn = 30;
    expire_test_levy(&rules, &mut game, cs);
    city(&mut game, b, near, 1);
    act(&rules, &mut game, a, levy.clone());
    assert_eq!(game.players.get(a).unwrap().era_score, score + 4);
    game.turn = 60;
    expire_test_levy(&rules, &mut game, cs);
    d::peace_after_liberation(&mut game, a, b);
    act(&rules, &mut game, a, levy);
    assert_eq!(game.players.get(a).unwrap().era_score, score + 5);
    let levy_scores: Vec<_> = moments(&game, a)
        .into_iter()
        .filter_map(|(moment, points)| match moment {
            HistoricMoment::CityStateArmyLevied {
                city_state,
                near_enemy,
            } if city_state == cs => Some((near_enemy, points)),
            _ => None,
        })
        .collect();
    assert_eq!(levy_scores, [(false, 1), (true, 2), (false, 1)]);
}

#[test]
fn citystate_war_obligation_retains_the_enrolled_majors_envoys() {
    let (_, mut game) = fixture();
    let major = PlayerId(0);
    let cs = PlayerId(2);
    game.players.get_mut(major).unwrap().envoys.insert(cs, 2);
    d::enact_war_obligation(&mut game, major, cs).unwrap();
    assert!(c6_sim::systems::is_at_war(&game, major, cs));
    assert_eq!(game.players.get(major).unwrap().envoys[&cs], 2);
}

#[test]
fn combat_war_weariness_changes_city_amenities_and_happiness_until_decay() {
    use c6_sim::{
        MovementPoints,
        city_economy::{self, HappinessLevel},
        engine::{AttackMode, AttackTarget, Command as EngineCommand, Simulator},
        production::ProductionWork,
        query,
    };

    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let neutral = game.players.get(PlayerId(2)).unwrap().cities[0];
    let unowned_land = |plot| {
        game.board.get(plot).is_some_and(|p| {
            p.owner.is_none()
                && query::is_passable_land(p)
                && game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
    };
    let (from, battle) = game
        .board
        .ids()
        .filter(|&plot| unowned_land(plot))
        .find_map(|from| {
            game.board
                .neighbors(from)
                .into_iter()
                .find(|&plot| unowned_land(plot))
                .map(|battle| (from, battle))
        })
        .unwrap();
    let mut city_sites: Vec<_> = game
        .board
        .ids()
        .filter(|&plot| plot != from && plot != battle && unowned_land(plot))
        .collect();
    city_sites.sort_by_key(|&plot| game.board.distance(plot, battle).unwrap());
    let far = city(&mut game, a, *city_sites.last().unwrap(), 2);
    let near = city(&mut game, a, city_sites[0], 3);
    let near_city = game.cities.get_mut(near).unwrap();
    near_city.housing_bonus = 20;
    near_city.amenities_bonus = 2;
    for plot in [from, battle] {
        game.players.get_mut(a).unwrap().visible.insert(plot);
    }
    let mut insert_unit = |owner, kind: &str, plot| {
        let id = game.units.insert(Unit {
            owner,
            kind: kind.into(),
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            attacks_remaining: 1,
            ..Unit::default()
        });
        game.players.get_mut(owner).unwrap().units.push(id);
        id
    };
    let attacker = insert_unit(a, "archer", from);
    let defender = insert_unit(b, "warrior", battle);
    act(
        &rules,
        &mut game,
        a,
        Command::DeclareWar {
            target: b,
            casus_belli: CasusBelli::Surprise,
        },
    );
    for _ in 0..14 {
        d::record_combat(&rules, &mut game, a, b, true, false);
    }
    assert_eq!(game.systems.diplomacy.weariness[&a], 448);
    assert_eq!(query::amenities(&rules, &game, near), 0);
    assert_eq!(
        query::happiness(&rules, &game, near),
        HappinessLevel::Content
    );
    let yields = query::city_yields(&rules, &game, near);
    let neutral_amenities = query::amenities(&rules, &game, neutral);
    assert_eq!(d::loyalty_breakdown(&rules, &game, near).happiness, 0);
    assert_eq!(city_economy::growth_percent(&rules, &game, near), 100);

    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(
        a,
        EngineCommand::Attack {
            mode: AttackMode::Ranged,
            attacker,
            target: AttackTarget::Unit(defender),
        },
    )
    .unwrap();
    let (rules, mut game) = (sim.rules, sim.game);
    assert_eq!(game.systems.diplomacy.weariness[&a], 480);
    assert_eq!(game.systems.diplomacy.weariness_battle_plots[&a], battle);
    assert_eq!(d::war_weariness_city_amenities(&game, near), 0);

    d::settle_war_weariness(&mut game, a);
    assert_eq!(game.systems.diplomacy.weariness[&a], 430);
    assert_eq!(d::war_weariness_city_amenities(&game, near), -1);
    assert_eq!(d::war_weariness_city_amenities(&game, far), 0);
    assert_eq!(query::amenities(&rules, &game, near), -1);
    assert_eq!(
        query::happiness(&rules, &game, near),
        HappinessLevel::Displeased
    );
    assert_eq!(query::amenities(&rules, &game, neutral), neutral_amenities);
    assert_eq!(yields.production, 100);
    let displeased_production = ProductionWork::from_raw_q8(256 * 90 / 100).hundredths();
    assert_eq!(
        query::city_yields(&rules, &game, near),
        Yields {
            food: yields.food,
            production: displeased_production,
            ..yields.scale_percent(90)
        }
    );
    assert_eq!(city_economy::growth_percent(&rules, &game, near), 85);
    assert_eq!(d::loyalty_breakdown(&rules, &game, near).happiness, -3);

    let serialized = serde_json::to_vec(&game).unwrap();
    let mut restored: Game = serde_json::from_slice(&serialized).unwrap();
    assert_eq!(d::war_weariness_city_amenities(&restored, near), -1);
    d::validate_state(&rules, &restored).unwrap();
    restored
        .systems
        .diplomacy
        .weariness_battle_plots
        .insert(a, PlotId(u32::MAX));
    assert_eq!(
        d::validate_state(&rules, &restored).unwrap_err(),
        "invalid war weariness battle location"
    );

    game.turn = 1;
    d::on_round(&rules, &mut game);
    assert_eq!(game.systems.diplomacy.weariness[&a], 430);
    d::settle_war_weariness(&mut game, a);
    assert_eq!(game.systems.diplomacy.weariness[&a], 380);
    assert_eq!(query::amenities(&rules, &game, near), 0);
    assert_eq!(query::city_yields(&rules, &game, near), yields);
    assert_eq!(city_economy::growth_percent(&rules, &game, near), 100);
    assert_eq!(d::loyalty_breakdown(&rules, &game, near).happiness, 0);
}

#[test]
fn war_weariness_allocates_opponent_tiers_before_pooling_and_uses_owner_slots() {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 5,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let [a, b, c, d, e] = [0, 1, 2, 3, 4].map(PlayerId);
    game.players.get_mut(a).unwrap().met.extend([b, c, d, e]);
    for opponent in [b, d] {
        game.diplomacy.relation_mut(a, opponent).at_war = true;
    }
    let cities = [(b, 5), (c, 3), (d, 10), (e, 1), (a, 4), (a, 4)]
        .into_iter()
        .enumerate()
        .map(|(index, (founder, population))| {
            let city = city(&mut game, a, PlotId(index as u32 + 1), population);
            game.cities.get_mut(city).unwrap().founder = founder;
            city
        })
        .collect::<Vec<_>>();
    // Put the later CityId in the earlier owner slot and place combat near the other city.
    game.players.get_mut(a).unwrap().cities.swap(4, 5);
    let balances = [(b, 2850), (c, 2200), (d, 449)];
    for (opponent, points) in balances {
        game.systems
            .diplomacy
            .weariness_by_war
            .insert(d::directed_key(a, opponent), points);
    }
    game.systems
        .diplomacy
        .weariness_battle_plots
        .insert(a, PlotId(5));
    let penalties = |game: &Game| {
        cities
            .iter()
            .map(|&city| d::war_weariness_city_amenities(game, city))
            .collect::<Vec<_>>()
    };
    assert_eq!(penalties(&game), [0; 6]);

    d::settle_war_weariness(&mut game, a);
    for (opponent, expected) in [(b, 2800), (c, 2000), (d, 399)] {
        assert_eq!(
            game.systems.diplomacy.weariness_by_war[&d::directed_key(a, opponent)],
            expected
        );
    }
    assert_eq!(penalties(&game), [-6, -3, 0, -2, 0, -1]);
    assert_eq!(d::war_weariness_amenities(&game, a), -12);

    let saved = serde_json::to_vec(&game).unwrap();
    let mut restored: Game = serde_json::from_slice(&saved).unwrap();
    assert_eq!(penalties(&restored), [-6, -3, 0, -2, 0, -1]);
    d::peace_after_liberation(&mut restored, a, b);
    assert_eq!(
        restored.systems.diplomacy.weariness_by_war[&d::directed_key(a, b)],
        800
    );
    assert_eq!(
        restored.systems.diplomacy.weariness_by_war[&d::directed_key(a, c)],
        2000
    );
    assert_eq!(penalties(&restored), [-6, -3, 0, -2, 0, -1]);

    c6_sim::engine::transfer_city(&rules, &mut restored, cities[0], b).unwrap();
    assert_eq!(penalties(&restored), [0, -3, 0, -2, 0, -1]);

    restored.players.get_mut(a).unwrap().met.remove(&c);
    restored.players.get_mut(d).unwrap().alive = false;
    d::settle_war_weariness(&mut restored, a);
    assert_eq!(
        restored.systems.diplomacy.weariness_by_war[&d::directed_key(a, c)],
        2000
    );
    assert_eq!(
        restored.systems.diplomacy.weariness_by_war[&d::directed_key(a, d)],
        399
    );
    assert_eq!(penalties(&restored), [0, -3, -3, 0, 0, 0]);
}

fn history_count(game: &Game, actor: PlayerId, event: c6_sim::research_boosts::Historical) -> u32 {
    game.systems
        .research_boosts
        .players
        .get(&actor)
        .and_then(|h| h.counters.get(&event))
        .copied()
        .unwrap_or(0)
}

#[test]
fn geneva_recurring_science_credits_the_preview_once_on_actual_turn_and_resume() {
    use c6_sim::{
        engine::{Command as EngineCommand, Simulator},
        query,
    };
    use std::sync::Arc;
    let mut rules = stock_ruleset();
    rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 1,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            victory_conditions: VictoryConditions::from_enabled(
                VictoryKind::ALL
                    .into_iter()
                    .filter(|&kind| kind != VictoryKind::Domination),
            ),
            ..Default::default()
        },
    )
    .unwrap();
    let actor = PlayerId(0);
    let cs = PlayerId(1);
    let state = game.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.identity = d::CityStateIdentity::Geneva;
    state.category = d::CityStateCategory::Scientific;
    game.players.get_mut(cs).unwrap().civilization = "geneva".into();
    game.players.get_mut(cs).unwrap().name = "Geneva".into();
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    let found = s
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|c| matches!(c, EngineCommand::FoundCity { .. }))
        .unwrap();
    s.execute(actor, found).unwrap();
    let city = s.game.players.get(actor).unwrap().cities[0];
    s.execute(
        actor,
        EngineCommand::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    s.execute(
        actor,
        EngineCommand::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    s.game.players.get_mut(actor).unwrap().envoys.insert(cs, 3);
    s.game.players.get_mut(actor).unwrap().met.insert(cs);
    s.game.players.get_mut(cs).unwrap().met.insert(actor);
    let local = query::city_yields(&s.rules, &s.game, city).science;
    let rng = s.game.rng.clone();
    let expected = query::player_recurring_science(&s.rules, &s.game, actor);
    assert_eq!(expected, local * 115 / 100);
    assert!(expected > local);
    assert_eq!(s.game.rng, rng);
    let invested = |sim: &Simulator| {
        sim.game
            .players
            .get(actor)
            .unwrap()
            .research
            .invested("pottery")
    };
    let before = invested(&s);
    let mut resumed =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    let free_cities = s
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    for (ending, next, credit) in [
        (actor, cs, 0),
        (cs, free_cities, 0),
        (free_cities, actor, expected),
    ] {
        let report = s.execute(ending, EngineCommand::EndTurn).unwrap();
        let replay = resumed.execute(ending, EngineCommand::EndTurn).unwrap();
        assert_eq!(report.next_player, Some(next));
        assert_eq!(replay.next_player, Some(next));
        assert_eq!(invested(&s) - before, credit);
        assert_eq!(invested(&resumed) - before, credit);
        assert_eq!(report.events, replay.events);
    }
    assert_eq!(s.game.rng, resumed.game.rng);
    assert_eq!(s.snapshot_json().unwrap(), resumed.snapshot_json().unwrap());
}

fn border_expiry_fixture() -> (Ruleset, Game) {
    let (rules, mut game) = fixture();
    game.board = c6_sim::hex::Board::new(
        8,
        5,
        true,
        Plot {
            terrain: Terrain::Mountain,
            ..Plot::default()
        },
    );
    game.units = Default::default();
    game.cities = Default::default();
    game.districts = Default::default();
    game.world = Default::default();
    game.systems = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.capital = None;
        player.capital_identity = None;
        player
            .civics
            .extend(["early_empire".into(), "civil_service".into()]);
    }
    (rules, game)
}

fn border_plot(game: &mut Game, at: u32, owner: Option<PlayerId>, terrain: Terrain) {
    let tile = game.board.get_mut(PlotId(at)).unwrap();
    tile.owner = owner;
    tile.terrain = terrain;
}

fn border_unit(game: &mut Game, owner: PlayerId, at: u32, kind: &str) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        plot: PlotId(at),
        kind: kind.into(),
        hp: 100,
        movement: c6_sim::MovementPoints::from_quarters(5),
        attacks_remaining: 1,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn accept_border_agreement(
    rules: &Ruleset,
    game: &mut Game,
    from: PlayerId,
    to: PlayerId,
    give: Terms,
    receive: Terms,
    duration: u32,
) {
    let offer = game.systems.diplomacy.offers.len() as u32;
    act(
        rules,
        game,
        from,
        Command::Propose {
            target: to,
            give,
            receive,
            duration,
        },
    );
    act(
        rules,
        game,
        to,
        Command::Respond {
            offer,
            accept: true,
        },
    );
}

fn open_borders_terms() -> Terms {
    Terms {
        open_borders: true,
        ..Terms::default()
    }
}

#[test]
fn war_declaration_relocates_surface_units_and_recalls_active_trade() {
    use c6_sim::{query, trade};

    let (rules, mut game) = border_expiry_fixture();
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    for plot in [8, 9, 10, 11] {
        border_plot(&mut game, plot, Some(defender), Terrain::Grassland);
    }
    border_plot(&mut game, 12, None, Terrain::Grassland);
    border_plot(&mut game, 15, None, Terrain::Grassland);
    border_plot(&mut game, 17, Some(attacker), Terrain::Grassland);
    border_plot(&mut game, 18, Some(attacker), Terrain::Grassland);
    let origin = city(&mut game, attacker, PlotId(18), 2);
    let destination = city(&mut game, defender, PlotId(10), 2);
    let warrior = border_unit(&mut game, attacker, 8, "warrior");
    let missionary = border_unit(&mut game, attacker, 11, "missionary");
    let spy = border_unit(&mut game, attacker, 10, "spy");
    let defender_unit = border_unit(&mut game, defender, 17, "warrior");
    let idle_trader = border_unit(&mut game, attacker, 11, "trader");
    let trader = border_unit(&mut game, attacker, 9, "trader");
    let route = game.trade_routes.insert(trade::TradeRoute {
        owner: attacker,
        origin,
        destination,
        trader,
        path: vec![PlotId(18), PlotId(9), PlotId(10)],
        path_domains: vec![],
        path_index: 1,
        returning: false,
        elapsed_turns: 1,
        started_turn: None,
    });
    let prepared = game.units.get_mut(warrior).unwrap();
    prepared.fortified = true;
    prepared.fortified_turns = 2;
    prepared.standing_order = StandingOrder::MoveTo {
        destination: PlotId(9),
        allow_attack: false,
    };
    let movement = prepared.movement;
    accept_border_agreement(
        &rules,
        &mut game,
        defender,
        attacker,
        open_borders_terms(),
        open_borders_terms(),
        30,
    );

    game.players.get_mut(attacker).unwrap().discovered =
        [PlotId(8), PlotId(12), PlotId(15), PlotId(18)].into();
    game.players.get_mut(defender).unwrap().discovered =
        [PlotId(12), PlotId(15), PlotId(17)].into();
    let rng = game.rng.clone();
    let events = d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    assert!(
        events.iter().any(|event| event.contains("expelled")),
        "{events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| event == "Diplomatic action completed")
    );
    assert!(c6_sim::systems::is_at_war(&game, attacker, defender));
    assert!(!d::has_open_borders(&rules, &game, defender, attacker));
    let relocated = game.units.get(warrior).unwrap();
    assert_eq!(relocated.plot, PlotId(15));
    assert_eq!(relocated.movement, movement);
    assert_eq!(relocated.attacks_remaining, 1);
    assert!(relocated.needs_orders());
    assert!(!relocated.fortified);
    assert_eq!(relocated.fortified_turns, 0);
    assert_eq!(game.units.get(missionary).unwrap().plot, PlotId(11));
    assert_eq!(game.units.get(spy).unwrap().plot, PlotId(10));
    assert_eq!(game.units.get(defender_unit).unwrap().plot, PlotId(17));
    assert_eq!(game.units.get(idle_trader).unwrap().plot, PlotId(11));
    assert!(!game.trade_routes.contains(route));
    let returned = game.units.get(trader).unwrap();
    assert_eq!(returned.plot, PlotId(18));
    assert_eq!(returned.movement, c6_sim::MovementPoints::ZERO);
    assert_eq!(game.rng, rng);
    assert_eq!(game.board.distance(relocated.plot, PlotId(8)), Some(1));
    assert!(query::can_enter(&rules, &game, warrior, PlotId(8)));
}

#[test]
fn war_declaration_reports_a_blocked_landing_before_and_after_early_empire() {
    let (rules, mut game) = border_expiry_fixture();
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    for plot in [8, 9] {
        border_plot(&mut game, plot, Some(defender), Terrain::Coast);
    }
    border_plot(&mut game, 15, None, Terrain::Grassland);
    let galley = border_unit(&mut game, attacker, 8, "galley");
    let declaration = Command::DeclareWar {
        target: defender,
        casus_belli: CasusBelli::Surprise,
    };
    let mut early = game.clone();
    early
        .players
        .get_mut(defender)
        .unwrap()
        .civics
        .remove("early_empire");
    let events = d::apply_checked(&rules, &mut early, attacker, declaration.clone()).unwrap();
    assert!(events.iter().any(|event| event.contains("no legal tile")));
    assert_eq!(early.units.get(galley).unwrap().plot, PlotId(8));

    accept_border_agreement(
        &rules,
        &mut game,
        defender,
        attacker,
        open_borders_terms(),
        Terms::default(),
        30,
    );
    let events = d::apply_checked(&rules, &mut game, attacker, declaration).unwrap();
    assert_eq!(
        events,
        [
            "War declaration left no legal tile for a displaced unit",
            "Diplomatic action completed",
        ]
    );
    assert!(c6_sim::systems::is_at_war(&game, attacker, defender));
    assert_eq!(game.units.get(galley).unwrap().plot, PlotId(8));
}

fn stock_war_displacement_board(width: u32, height: u32) -> (Ruleset, Game) {
    let (rules, mut game) = border_expiry_fixture();
    game.turn = 1;
    game.world.turn_limit = 500;
    game.board = c6_sim::hex::Board::new(
        width,
        height,
        false,
        Plot {
            terrain: Terrain::Mountain,
            ..Plot::default()
        },
    );
    for (_, player) in game.players.iter_mut() {
        player.civics.remove("early_empire");
        player.known_cliff_edges = Default::default();
        player.known_plots = Default::default();
        player.discovered.clear();
        player.visible = Default::default();
    }
    (rules, game)
}

#[test]
fn checked_stock_war_declaration_expels_both_sides_in_declarer_order_before_early_empire() {
    use c6_sim::{engine::Command as EngineCommand, systems::SystemCommand};

    let (rules, mut game) = stock_war_displacement_board(8, 3);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 10, Some(defender), Terrain::Grassland);
    border_plot(&mut game, 11, None, Terrain::Grassland);
    border_plot(&mut game, 12, Some(attacker), Terrain::Grassland);
    border_plot(&mut game, 13, None, Terrain::Grassland);
    let defender_unit = border_unit(&mut game, defender, 12, "warrior");
    let attacker_unit = border_unit(&mut game, attacker, 10, "warrior");
    for (player, plots) in [(attacker, [10, 11, 12]), (defender, [11, 12, 13])] {
        game.players
            .get_mut(player)
            .unwrap()
            .discovered
            .extend(plots.map(PlotId));
    }
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    configuration_fixture::repair(&mut sim, attacker);
    let report = sim
        .execute(
            attacker,
            EngineCommand::System(SystemCommand::DeclareWar { target: defender }),
        )
        .unwrap();

    assert!(c6_sim::systems::is_at_war(&sim.game, attacker, defender));
    assert_eq!(sim.game.units.get(attacker_unit).unwrap().plot, PlotId(11));
    assert_eq!(sim.game.units.get(defender_unit).unwrap().plot, PlotId(13));
    assert_eq!(
        report
            .events
            .iter()
            .filter(|event| event.as_str() == "A unit was expelled after a war declaration")
            .count(),
        2
    );
}

#[test]
fn stock_war_declaration_against_a_city_state_expels_ordinary_units_on_both_sides() {
    let (rules, mut game) = stock_war_displacement_board(8, 3);
    let (attacker, city_state) = (PlayerId(0), PlayerId(2));
    border_plot(&mut game, 10, Some(city_state), Terrain::Grassland);
    border_plot(&mut game, 11, None, Terrain::Grassland);
    border_plot(&mut game, 12, Some(attacker), Terrain::Grassland);
    border_plot(&mut game, 13, None, Terrain::Grassland);
    let attacker_unit = border_unit(&mut game, attacker, 10, "warrior");
    let city_state_unit = border_unit(&mut game, city_state, 12, "warrior");
    let missionary = border_unit(&mut game, attacker, 10, "missionary");
    let trader = border_unit(&mut game, attacker, 10, "trader");
    for (player, plots) in [(attacker, [10, 11]), (city_state, [12, 13])] {
        game.players
            .get_mut(player)
            .unwrap()
            .discovered
            .extend(plots.map(PlotId));
    }

    d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: city_state,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();
    assert!(c6_sim::systems::is_at_war(&game, attacker, city_state));
    assert_eq!(game.units.get(attacker_unit).unwrap().plot, PlotId(11));
    assert_eq!(game.units.get(city_state_unit).unwrap().plot, PlotId(13));
    assert_eq!(game.units.get(missionary).unwrap().plot, PlotId(10));
    assert_eq!(game.units.get(trader).unwrap().plot, PlotId(10));
}

#[test]
fn stock_war_expulsion_prefers_a_revealed_same_area_landing() {
    let (rules, mut game) = stock_war_displacement_board(9, 5);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 20, None, Terrain::Grassland);
    border_plot(&mut game, 21, None, Terrain::Grassland);
    border_plot(&mut game, 22, Some(defender), Terrain::Grassland);
    border_plot(&mut game, 23, None, Terrain::Coast);
    border_plot(&mut game, 31, Some(defender), Terrain::Grassland);
    let horseman = border_unit(&mut game, attacker, 22, "horseman");
    let prepared = game.units.get_mut(horseman).unwrap();
    prepared.movement = c6_sim::MovementPoints::from_whole(3);
    prepared.movement_start = Some(c6_sim::MovementPoints::from_whole(4));
    prepared.standing_order = StandingOrder::Sleep;
    prepared.fortified = true;
    prepared.fortified_turns = 2;
    let player = game.players.get_mut(attacker).unwrap();
    player.technologies.insert("shipbuilding".into());
    player.discovered.extend([20, 22, 23, 31].map(PlotId));
    let declaration = Command::DeclareWar {
        target: defender,
        casus_belli: CasusBelli::Surprise,
    };
    let mut coast_only = game.clone();
    coast_only
        .players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .remove(&PlotId(20));
    d::apply_checked(&rules, &mut coast_only, attacker, declaration.clone()).unwrap();
    let embarked = coast_only.units.get(horseman).unwrap();
    assert_eq!(embarked.plot, PlotId(23));
    assert!(embarked.embarked);
    assert_eq!(embarked.movement, c6_sim::MovementPoints::from_whole(2));
    assert_eq!(
        embarked.movement_start,
        Some(c6_sim::MovementPoints::from_whole(4))
    );
    assert_eq!(embarked.standing_order, StandingOrder::None);
    assert!(!embarked.fortified);
    assert_eq!(embarked.fortified_turns, 0);
    assert_eq!(embarked.attacks_remaining, 1);

    d::apply_checked(&rules, &mut game, attacker, declaration).unwrap();
    let landed = game.units.get(horseman).unwrap();
    assert_eq!(landed.plot, PlotId(20));
    assert!(!landed.embarked);
    assert_eq!(landed.movement, c6_sim::MovementPoints::from_whole(3));
}

#[test]
fn stock_war_naval_expulsion_prefers_open_sea_over_a_nearer_lake() {
    let (rules, mut game) = stock_war_displacement_board(16, 5);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 35, Some(defender), Terrain::Grassland);
    city(&mut game, defender, PlotId(35), 1);
    border_plot(&mut game, 34, None, Terrain::Coast);
    for plot in 37..=46 {
        border_plot(&mut game, plot, None, Terrain::Coast);
    }
    border_plot(&mut game, 37, Some(defender), Terrain::Coast);
    border_plot(&mut game, 52, None, Terrain::Coast);
    let galley = border_unit(&mut game, attacker, 35, "galley");
    let declaration = Command::DeclareWar {
        target: defender,
        casus_belli: CasusBelli::Surprise,
    };

    let mut nearby_sea = game.clone();
    nearby_sea
        .players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([34, 35, 52].map(PlotId));
    d::apply_checked(&rules, &mut nearby_sea, attacker, declaration.clone()).unwrap();
    assert_eq!(nearby_sea.units.get(galley).unwrap().plot, PlotId(52));

    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([34, 35, 39].map(PlotId));
    d::apply_checked(&rules, &mut game, attacker, declaration).unwrap();
    assert_eq!(game.units.get(galley).unwrap().plot, PlotId(34));
}

#[test]
fn stock_war_naval_expulsion_uses_native_ring_order_for_lake_fallback() {
    let (rules, mut game) = stock_war_displacement_board(9, 5);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 22, Some(defender), Terrain::Grassland);
    city(&mut game, defender, PlotId(22), 1);
    border_plot(&mut game, 12, None, Terrain::Coast);
    border_plot(&mut game, 31, None, Terrain::Coast);
    let galley = border_unit(&mut game, attacker, 22, "galley");
    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([12, 22, 31].map(PlotId));

    d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();
    assert_eq!(game.units.get(galley).unwrap().plot, PlotId(31));
}

#[test]
fn stock_war_expulsion_reveals_a_landing_for_the_next_owner_slot() {
    let (rules, mut game) = stock_war_displacement_board(14, 3);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    let (first_origin, first_landing, second_landing, second_origin) = (15, 17, 19, 22);
    for plot in [first_origin, 16, 18, second_origin] {
        border_plot(&mut game, plot, Some(defender), Terrain::Grassland);
    }
    for plot in [first_landing, second_landing] {
        border_plot(&mut game, plot, None, Terrain::Grassland);
    }
    let first = border_unit(&mut game, attacker, first_origin, "warrior");
    let second = border_unit(&mut game, attacker, second_origin, "warrior");
    let (first_landing, second_landing) = (PlotId(first_landing), PlotId(second_landing));
    game.board.get_mut(second_landing).unwrap().resource = Some("iron".into());
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let player = game.players.get(attacker).unwrap();
    assert!(player.discovered.contains(&first_landing));
    assert!(!player.discovered.contains(&second_landing));

    d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    assert_eq!(game.units.get(first).unwrap().plot, first_landing);
    assert_eq!(game.units.get(second).unwrap().plot, second_landing);
    let player = game.players.get(attacker).unwrap();
    assert!(player.discovered.contains(&second_landing));
    let remembered = &player.known_plots[&second_landing];
    assert_eq!(remembered.terrain, Terrain::Grassland);
    assert_eq!(remembered.resource, None);
}

#[test]
fn stock_war_expulsion_processes_reused_owner_slots_before_later_slots() {
    let (rules, mut game) = stock_war_displacement_board(8, 3);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 10, Some(defender), Terrain::Grassland);
    border_plot(&mut game, 11, None, Terrain::Grassland);
    border_plot(&mut game, 12, Some(defender), Terrain::Grassland);
    border_plot(&mut game, 13, None, Terrain::Grassland);
    let retired = border_unit(&mut game, attacker, 12, "warrior");
    let older = border_unit(&mut game, attacker, 12, "warrior");
    game.units.remove(retired).unwrap();
    let player = game.players.get_mut(attacker).unwrap();
    player.units.retain(|&id| id != retired);
    player.discovered.extend([10, 11, 12, 13].map(PlotId));
    let replacement = border_unit(&mut game, attacker, 10, "warrior");
    assert!(replacement > older);

    d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();
    assert_eq!(game.units.get(replacement).unwrap().plot, PlotId(11));
    assert_eq!(game.units.get(older).unwrap().plot, PlotId(13));
}

#[test]
fn stock_war_expulsion_keeps_partial_escort_placement_and_the_link() {
    use c6_sim::tactics;

    let (rules, mut game) = stock_war_displacement_board(8, 3);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 11, None, Terrain::Grassland);
    border_plot(&mut game, 12, Some(defender), Terrain::Grassland);
    let warrior = border_unit(&mut game, attacker, 12, "warrior");
    let builder = border_unit(&mut game, attacker, 12, "builder");
    border_unit(&mut game, attacker, 11, "warrior");
    tactics::apply(
        &rules,
        &mut game,
        attacker,
        tactics::Command::LinkEscortFrom {
            unit: builder,
            target: warrior,
        },
    );
    assert_eq!(tactics::escort_members(&game, warrior), [builder, warrior]);
    let waiting = game.units.get_mut(warrior).unwrap();
    waiting.standing_order = StandingOrder::Fortify;
    waiting.fortified = true;
    waiting.fortified_turns = 2;
    game.units.get_mut(builder).unwrap().standing_order = StandingOrder::Sleep;
    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([11, 12].map(PlotId));

    d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    let waiting = game.units.get(warrior).unwrap();
    assert_eq!(waiting.plot, PlotId(12));
    assert_eq!(waiting.standing_order, StandingOrder::None);
    assert!(waiting.fortified);
    assert_eq!(waiting.fortified_turns, 2);
    let moved = game.units.get(builder).unwrap();
    assert_eq!(moved.plot, PlotId(11));
    assert_eq!(moved.standing_order, StandingOrder::Sleep);
    assert_eq!(tactics::escort_members(&game, warrior), [builder, warrior]);
    tactics::validate_state(&rules, &game).unwrap();
}

#[test]
fn stock_war_expulsion_resets_fortification_for_an_escort_member_already_at_the_landing() {
    use c6_sim::tactics;

    let (rules, mut game) = stock_war_displacement_board(8, 3);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 11, None, Terrain::Grassland);
    border_plot(&mut game, 12, Some(defender), Terrain::Grassland);
    let warrior = border_unit(&mut game, attacker, 12, "warrior");
    let builder = border_unit(&mut game, attacker, 12, "builder");
    tactics::apply(
        &rules,
        &mut game,
        attacker,
        tactics::Command::LinkEscort {
            military: warrior,
            civilian: builder,
        },
    );
    let stationed = game.units.get_mut(warrior).unwrap();
    stationed.plot = PlotId(11);
    stationed.standing_order = StandingOrder::Fortify;
    stationed.fortified = true;
    stationed.fortified_turns = 2;
    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([11, 12].map(PlotId));

    let events = d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    let stationed = game.units.get(warrior).unwrap();
    assert_eq!(stationed.plot, PlotId(11));
    assert_eq!(stationed.standing_order, StandingOrder::Fortify);
    assert!(!stationed.fortified);
    assert_eq!(stationed.fortified_turns, 0);
    assert_eq!(game.units.get(builder).unwrap().plot, PlotId(11));
    assert_eq!(tactics::escort_members(&game, builder), [warrior, builder]);
    assert_eq!(
        events
            .iter()
            .filter(|event| event.as_str() == "A unit was expelled after a war declaration")
            .count(),
        1
    );
}

#[test]
fn stock_war_expulsion_applies_landing_improvement_fortification() {
    let (rules, mut game) = stock_war_displacement_board(8, 3);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    let landing = PlotId(11);
    let origin = PlotId(12);
    border_plot(&mut game, landing.0, None, Terrain::Grassland);
    border_plot(&mut game, origin.0, Some(defender), Terrain::Grassland);
    let warrior = border_unit(&mut game, attacker, origin.0, "warrior");
    game.units.get_mut(warrior).unwrap().fortified_turns = 1;
    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([landing, origin]);

    for (pillaged, expected) in [(false, 2), (true, 0)] {
        let mut game = game.clone();
        game.board.get_mut(landing).unwrap().improvement = Some(Improvement {
            kind: "fort".into(),
            pillaged,
        });
        d::apply_checked(
            &rules,
            &mut game,
            attacker,
            Command::DeclareWar {
                target: defender,
                casus_belli: CasusBelli::Surprise,
            },
        )
        .unwrap();
        let unit = game.units.get(warrior).unwrap();
        assert_eq!(unit.plot, landing);
        assert_eq!(unit.fortified_turns, expected, "pillaged = {pillaged}");
    }
}

#[test]
fn stock_war_expulsion_uses_native_plot_order_for_equal_scores() {
    let (rules, mut game) = stock_war_displacement_board(9, 5);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 12, None, Terrain::Grassland);
    border_plot(&mut game, 21, None, Terrain::Grassland);
    border_plot(&mut game, 22, Some(defender), Terrain::Grassland);
    let warrior = border_unit(&mut game, attacker, 22, "warrior");
    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([12, 21, 22].map(PlotId));

    d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();
    assert_eq!(game.units.get(warrior).unwrap().plot, PlotId(21));
}

#[test]
fn stock_war_expulsion_searches_through_distance_ten_and_retains_a_unit_without_a_landing() {
    let (rules, mut game) = stock_war_displacement_board(13, 3);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 13, Some(defender), Terrain::Grassland);
    border_plot(&mut game, 23, None, Terrain::Grassland);
    border_plot(&mut game, 24, None, Terrain::Grassland);
    let warrior = border_unit(&mut game, attacker, 13, "warrior");
    game.units.get_mut(warrior).unwrap().standing_order = StandingOrder::Fortify;
    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([13, 23, 24].map(PlotId));
    let declaration = Command::DeclareWar {
        target: defender,
        casus_belli: CasusBelli::Surprise,
    };
    let mut blocked = game.clone();
    blocked
        .players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .remove(&PlotId(23));
    let events = d::apply_checked(&rules, &mut blocked, attacker, declaration.clone()).unwrap();
    let standing = blocked.units.get(warrior).unwrap();
    assert_eq!(standing.plot, PlotId(13));
    assert_eq!(standing.standing_order, StandingOrder::Fortify);
    assert_eq!(standing.hp, 100);
    assert!(events.iter().any(|event| event.contains("no legal tile")));

    d::apply_checked(&rules, &mut game, attacker, declaration).unwrap();
    assert_eq!(game.units.get(warrior).unwrap().plot, PlotId(23));
}

fn team_war_fixture() -> (Ruleset, Game, [PlayerId; 2], [PlayerId; 2]) {
    let (rules, mut game) = stock_war_displacement_board(9, 5);
    let mut template = game.players.get(PlayerId(0)).unwrap().clone();
    template.met.clear();
    let source = [PlayerId(1), game.players.insert(template.clone())];
    let target = [PlayerId(0), game.players.insert(template)];
    for (team, members) in [(8, source), (4, target)] {
        for member in members {
            let player = game.players.get_mut(member).unwrap();
            player.team = Some(team);
            player.met.clear();
        }
    }
    game.players
        .get_mut(source[1])
        .unwrap()
        .met
        .insert(target[1]);
    game.players
        .get_mut(target[1])
        .unwrap()
        .met
        .insert(source[1]);
    (rules, game, source, target)
}

#[test]
fn stock_team_war_replays_each_living_cross_team_pair_in_order() {
    use c6_sim::engine::GameEvent;

    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    let mut dead_source = game.players.get(actor).unwrap().clone();
    dead_source.alive = false;
    let dead_source = game.players.insert(dead_source);
    let mut dead_target = game.players.get(target).unwrap().clone();
    dead_target.alive = false;
    let dead_target = game.players.insert(dead_target);
    let mut unaffiliated = game.players.get(target).unwrap().clone();
    unaffiliated.team = None;
    let unaffiliated = game.players.insert(unaffiliated);

    let repeat = Diplomacy::key(actor, target_mate);
    game.diplomacy.relation_mut(actor, target_mate).at_war = true;
    game.systems.diplomacy.wars.insert(
        repeat,
        d::War {
            aggressor: target_mate,
            started: 0,
            casus_belli: CasusBelli::Surprise,
            kind: d::WarKind::DefensivePact,
        },
    );
    game.diplomacy.relation_mut(source_mate, target).peace_until = 40;

    act(&rules, &mut game, actor, Command::Denounce { target });
    game.turn = 6;
    d::apply_checked(
        &rules,
        &mut game,
        actor,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Formal,
        },
    )
    .unwrap();

    let expected = [
        (source_mate, target_mate),
        (source_mate, target),
        (actor, target_mate),
        (actor, target),
    ];
    let declarations: Vec<_> = game
        .flow
        .pending_events
        .iter()
        .filter_map(|event| match event {
            GameEvent::WarDeclared { actor, target } => Some((*actor, *target)),
            _ => None,
        })
        .collect();
    assert_eq!(declarations, expected);
    assert_eq!(game.systems.diplomacy.wars.len(), expected.len());
    let war_grievances: Vec<_> = game
        .systems
        .diplomacy
        .grievances
        .iter()
        .filter(|grievance| grievance.reason == "war declaration")
        .map(|grievance| (grievance.offender, grievance.victim, grievance.remaining))
        .collect();
    assert_eq!(
        war_grievances,
        expected.map(|(source, target)| (source, target, 100))
    );
    for (source, target) in expected {
        assert!(c6_sim::systems::is_at_war(&game, source, target));
        assert!(game.players.get(source).unwrap().met.contains(&target));
        assert!(game.players.get(target).unwrap().met.contains(&source));
        let war = &game.systems.diplomacy.wars[&Diplomacy::key(source, target)];
        assert_eq!(war.aggressor, source);
        assert_eq!(war.started, game.turn);
        assert_eq!(war.casus_belli, CasusBelli::Formal);
        assert_eq!(war.kind, d::WarKind::CasusBelli);
    }
    for (a, b) in [
        (actor, source_mate),
        (target, target_mate),
        (dead_source, target),
        (actor, dead_target),
        (actor, unaffiliated),
        (actor, PlayerId(2)),
    ] {
        assert!(!c6_sim::systems::is_at_war(&game, a, b));
    }
}

#[test]
fn stock_team_war_relocates_between_pair_updates() {
    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    game.diplomacy.relation_mut(actor, target_mate).at_war = true;
    for (plot, owner) in [
        (10, Some(target_mate)),
        (11, Some(target)),
        (12, None),
        (19, Some(source_mate)),
        (34, Some(actor)),
        (35, None),
    ] {
        border_plot(&mut game, plot, owner, Terrain::Grassland);
    }
    let outgoing = border_unit(&mut game, source_mate, 10, "warrior");
    // This unit takes the first unit's vacated plot before the next war pair.
    let returning = border_unit(&mut game, target_mate, 19, "warrior");
    let incoming = border_unit(&mut game, target_mate, 34, "warrior");
    for (player, plots) in [
        (source_mate, [10, 11, 12].as_slice()),
        (target_mate, &[10, 19, 34, 35]),
    ] {
        game.players
            .get_mut(player)
            .unwrap()
            .discovered
            .extend(plots.iter().copied().map(PlotId));
    }

    let events = d::apply_checked(
        &rules,
        &mut game,
        actor,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    assert_eq!(game.units.get(outgoing).unwrap().plot, PlotId(12));
    assert_eq!(game.units.get(returning).unwrap().plot, PlotId(10));
    assert_eq!(game.units.get(incoming).unwrap().plot, PlotId(35));
    assert_eq!(
        events
            .iter()
            .filter(|event| event.as_str() == "A unit was expelled after a war declaration")
            .count(),
        4
    );
}

fn establish_team_war_suzerain(
    rules: &Ruleset,
    game: &mut Game,
    suzerain: PlayerId,
    city_state: PlayerId,
    other_majors: [PlayerId; 3],
) {
    game.players.get_mut(city_state).unwrap().team = Some(city_state.0 + 32);
    for player in [suzerain].into_iter().chain(other_majors) {
        game.players.get_mut(player).unwrap().met.insert(city_state);
        d::on_players_met(rules, game, player, city_state);
    }
    d::grant_envoys(rules, game, suzerain, city_state, 2);
    assert_eq!(d::suzerain(game, city_state), Some(suzerain));
}

#[test]
fn stock_team_war_replays_both_first_contact_suzerain_declarations() {
    use c6_sim::engine::GameEvent;

    let (rules, mut game) = stock_war_displacement_board(9, 5);
    let [suzerain, enemy, city_state] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    for id in [suzerain, enemy, city_state] {
        game.players.get_mut(id).unwrap().team = Some(id.0);
    }
    game.players.get_mut(city_state).unwrap().met.remove(&enemy);
    game.players.get_mut(enemy).unwrap().met.remove(&city_state);
    d::on_players_met(&rules, &mut game, suzerain, city_state);
    d::grant_envoys(&rules, &mut game, suzerain, city_state, 2);
    assert_eq!(d::suzerain(&game, city_state), Some(suzerain));

    let declaration = Command::DeclareWar {
        target: enemy,
        casus_belli: CasusBelli::Surprise,
    };
    let declarations = |game: &Game| {
        game.flow
            .pending_events
            .iter()
            .filter_map(|event| match event {
                GameEvent::WarDeclared { actor, target } => Some((*actor, *target)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    let mut standalone = game.clone();
    act(&rules, &mut standalone, suzerain, declaration.clone());
    assert_eq!(
        declarations(&standalone),
        [
            (city_state, enemy),
            (city_state, enemy),
            (city_state, enemy),
            (suzerain, enemy),
        ]
    );
    assert!(
        standalone
            .players
            .get(enemy)
            .unwrap()
            .met
            .contains(&city_state)
    );
    assert!(
        standalone
            .players
            .get(city_state)
            .unwrap()
            .met
            .contains(&enemy)
    );
    let key = Diplomacy::key(city_state, enemy);
    let war = &standalone.systems.diplomacy.wars[&key];
    assert_eq!(war.aggressor, city_state);
    assert_eq!(war.kind, d::WarKind::Suzerain);
    assert_eq!(standalone.systems.diplomacy.aligned_wars[&key], suzerain);

    let mut enemy_teammate = game.players.get(enemy).unwrap().clone();
    enemy_teammate.met.clear();
    let enemy_teammate = game.players.insert(enemy_teammate);
    act(&rules, &mut game, suzerain, declaration);
    assert_eq!(
        declarations(&game),
        [
            (city_state, enemy),
            // This forced pair first meets before the Suzerain fights the teammate.
            (city_state, enemy_teammate),
            (city_state, enemy),
            (city_state, enemy_teammate),
            (city_state, enemy),
            (city_state, enemy_teammate),
            (suzerain, enemy),
            (city_state, enemy),
            (city_state, enemy_teammate),
            (suzerain, enemy_teammate),
        ]
    );
    assert!(
        game.players
            .get(enemy_teammate)
            .unwrap()
            .met
            .contains(&city_state)
    );
    assert!(
        game.players
            .get(city_state)
            .unwrap()
            .met
            .contains(&enemy_teammate)
    );
    assert!(c6_sim::systems::is_at_war(
        &game,
        city_state,
        enemy_teammate
    ));
}

#[test]
fn stock_team_war_aligns_a_suzerains_city_state_before_a_later_pair_relocates() {
    let (rules, mut game, [suzerain, actor], [visitor, target]) = team_war_fixture();
    let city_state = PlayerId(2);
    game.turn = 35;
    for player in [visitor, target] {
        game.players
            .get_mut(player)
            .unwrap()
            .civics
            .insert("early_empire".into());
    }
    establish_team_war_suzerain(
        &rules,
        &mut game,
        suzerain,
        city_state,
        [actor, visitor, target],
    );

    let origin = PlotId(10);
    let city_state_landing = PlotId(11);
    let unowned_landing = PlotId(12);
    for (plot, owner) in [
        (origin, Some(actor)),
        (city_state_landing, Some(city_state)),
        (unowned_landing, None),
    ] {
        border_plot(&mut game, plot.0, owner, Terrain::Grassland);
    }
    let warrior = border_unit(&mut game, visitor, origin.0, "warrior");
    game.players.get_mut(visitor).unwrap().discovered.extend([
        origin,
        city_state_landing,
        unowned_landing,
    ]);
    assert!(d::has_open_borders(&rules, &game, actor, visitor));
    assert!(!c6_sim::query::can_enter(
        &rules,
        &game,
        warrior,
        city_state_landing
    ));

    act(
        &rules,
        &mut game,
        actor,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Surprise,
        },
    );

    assert!(c6_sim::systems::is_at_war(&game, city_state, visitor));
    // The first war pair makes this tile eligible before the third pair expels the warrior.
    assert_eq!(game.units.get(warrior).unwrap().plot, city_state_landing);
}

#[test]
fn stock_team_war_repeats_nested_suzerain_wars_between_opposing_city_states() {
    use c6_sim::engine::GameEvent;

    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    let source_city_state = PlayerId(2);
    let mut city_state = game.players.get(source_city_state).unwrap().clone();
    city_state.met.clear();
    let target_city_state = game.players.insert(city_state);
    establish_team_war_suzerain(
        &rules,
        &mut game,
        source_mate,
        source_city_state,
        [actor, target_mate, target],
    );
    establish_team_war_suzerain(
        &rules,
        &mut game,
        target_mate,
        target_city_state,
        [actor, source_mate, target],
    );

    act(
        &rules,
        &mut game,
        actor,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Surprise,
        },
    );

    let declarations: Vec<_> = game
        .flow
        .pending_events
        .iter()
        .filter_map(|event| match event {
            GameEvent::WarDeclared { actor, target } => Some((*actor, *target)),
            _ => None,
        })
        .collect();
    assert_eq!(
        declarations,
        [
            (target_city_state, source_city_state),
            (source_city_state, target_mate),
            (source_city_state, target),
            (source_city_state, target_city_state),
            (target_city_state, source_mate),
            (target_city_state, actor),
            (source_mate, target_mate),
            (target_city_state, source_city_state),
            (source_city_state, target_mate),
            (source_city_state, target),
            (source_mate, target),
            (source_city_state, target_city_state),
            (target_city_state, source_mate),
            (target_city_state, actor),
            (actor, target_mate),
            (actor, target),
        ]
    );
    let key = Diplomacy::key(source_city_state, target_city_state);
    let war = &game.systems.diplomacy.wars[&key];
    assert!(c6_sim::systems::is_at_war(
        &game,
        source_city_state,
        target_city_state
    ));
    assert_eq!(war.kind, d::WarKind::Suzerain);
    assert_eq!(war.aggressor, source_city_state);
    assert_eq!(game.systems.diplomacy.aligned_wars[&key], source_mate);
}

#[test]
fn stock_team_war_is_unavailable_while_another_cross_team_pair_is_friendly() {
    use c6_sim::systems::SystemCommand;

    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    game.active_player = actor;
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    configuration_fixture::repair(&mut sim, actor);
    let declaration = Command::DeclareWar {
        target,
        casus_belli: CasusBelli::Surprise,
    };
    let order = c6_sim::Command::System(SystemCommand::Diplomacy(declaration.clone()));
    let check = |sim: &Simulator, available: bool| {
        let view = sim.player_view().unwrap();
        assert_eq!(
            view.diplomatic_availability(&declaration),
            available.then_some(Availability::Known)
        );
        assert_eq!(view.allows(&order).unwrap(), available);
        assert_eq!(
            view.diplomatic_scope_options(d::DecisionScope::Relationship(target))
                .iter()
                .any(|family| family.choices.contains(&order)),
            available
        );
        assert_eq!(
            d::validate(&sim.rules, &sim.game, actor, &declaration).is_ok(),
            available
        );
    };
    check(&sim, true);
    sim.game
        .diplomacy
        .relation_mut(source_mate, target_mate)
        .friendship = true;
    check(&sim, false);
    assert!(
        d::apply_checked(&sim.rules, &mut sim.game, actor, declaration.clone())
            .unwrap_err()
            .contains("Declared Friendship or Alliance")
    );
    assert!(sim.game.systems.diplomacy.wars.is_empty());
    sim.game
        .diplomacy
        .relation_mut(source_mate, target_mate)
        .friendship = false;
    sim.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(source_mate, target_mate),
        d::Alliance {
            a: source_mate,
            b: target_mate,
            kind: d::AllianceKind::Economic,
            experience: 0,
            until: sim.game.turn + 5,
            boost_elapsed: 0,
        },
    );
    check(&sim, false);
    sim.game.players.get_mut(target_mate).unwrap().alive = false;
    check(&sim, true);
}

#[test]
fn stock_team_war_with_either_selected_seat_unassigned_stays_bilateral() {
    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    game.diplomacy
        .relation_mut(source_mate, target_mate)
        .friendship = true;
    for unassigned in [actor, target] {
        let mut game = game.clone();
        game.players.get_mut(unassigned).unwrap().team = None;

        d::apply_checked(
            &rules,
            &mut game,
            actor,
            Command::DeclareWar {
                target,
                casus_belli: CasusBelli::Surprise,
            },
        )
        .unwrap();

        assert!(c6_sim::systems::is_at_war(&game, actor, target));
        assert!(!c6_sim::systems::is_at_war(&game, source_mate, target));
        assert!(!c6_sim::systems::is_at_war(&game, actor, target_mate));
        assert_eq!(game.systems.diplomacy.wars.len(), 1);
    }
}

#[test]
fn team_war_skips_defeated_team_members() {
    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    game.players.get_mut(source_mate).unwrap().alive = false;

    d::apply_checked(
        &rules,
        &mut game,
        actor,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    assert!(c6_sim::systems::is_at_war(&game, actor, target));
    assert!(!c6_sim::systems::is_at_war(&game, source_mate, target));
    assert!(c6_sim::systems::is_at_war(&game, actor, target_mate));
    assert!(!c6_sim::systems::is_at_war(&game, source_mate, target_mate));
    assert_eq!(game.systems.diplomacy.wars.len(), 2);
}

#[test]
fn accepted_joint_war_expels_only_newly_declaring_partners() {
    let (rules, mut game) = border_expiry_fixture();
    let (first, second, defender) = (PlayerId(0), PlayerId(1), PlayerId(2));
    game.players.get_mut(defender).unwrap().kind = PlayerKind::Major;
    let next_defender = game
        .players
        .insert(game.players.get(defender).unwrap().clone());
    border_plot(&mut game, 0, Some(next_defender), Terrain::Grassland);
    for plot in [8, 9] {
        border_plot(&mut game, plot, Some(defender), Terrain::Grassland);
    }
    for plot in [15, 17] {
        border_plot(&mut game, plot, None, Terrain::Grassland);
    }
    let first_unit = border_unit(&mut game, first, 8, "warrior");
    let second_unit = border_unit(&mut game, second, 9, "warrior");
    for partner in [first, second] {
        let player = game.players.get_mut(partner).unwrap();
        player.civics.insert("foreign_trade".into());
        player.met.insert(next_defender);
        accept_border_agreement(
            &rules,
            &mut game,
            defender,
            partner,
            open_borders_terms(),
            Terms::default(),
            30,
        );
    }
    act(
        &rules,
        &mut game,
        first,
        Command::Denounce { target: defender },
    );
    act(
        &rules,
        &mut game,
        first,
        Command::Denounce {
            target: next_defender,
        },
    );
    game.turn = 5;

    for second_at_war in [false, true] {
        let mut game = game.clone();
        if second_at_war {
            game.diplomacy.relation_mut(second, defender).at_war = true;
        }
        let terms = Terms {
            joint_wars: vec![defender, next_defender],
            ..Terms::default()
        };
        let offer = game.systems.diplomacy.offers.len() as u32;
        act(
            &rules,
            &mut game,
            first,
            Command::Propose {
                target: second,
                give: terms.clone(),
                receive: terms,
                duration: 30,
            },
        );
        assert_eq!(game.units.get(first_unit).unwrap().plot, PlotId(8));
        assert_eq!(game.units.get(second_unit).unwrap().plot, PlotId(9));
        let events = d::apply_checked(
            &rules,
            &mut game,
            second,
            Command::Respond {
                offer,
                accept: true,
            },
        )
        .unwrap();

        assert_eq!(
            events
                .iter()
                .filter(|&event| event == "A unit was expelled after a war declaration")
                .count(),
            if second_at_war { 1 } else { 2 }
        );
        assert_eq!(game.units.get(first_unit).unwrap().plot, PlotId(15));
        let second_plot = if second_at_war { PlotId(9) } else { PlotId(17) };
        assert_eq!(game.units.get(second_unit).unwrap().plot, second_plot);
        assert!(c6_sim::systems::is_at_war(&game, first, defender));
        assert!(c6_sim::systems::is_at_war(&game, second, defender));
        assert!(c6_sim::systems::is_at_war(&game, first, next_defender));
        assert!(c6_sim::systems::is_at_war(&game, second, next_defender));
    }
}

#[test]
fn early_empire_completion_enforces_the_researchers_borders_before_the_next_decision() {
    use c6_sim::{
        engine::{Command as EngineCommand, Error as EngineError, ResolutionPhase, Simulator},
        query,
        research::{self, ResearchKind},
    };
    use std::sync::Arc;

    let rules = Arc::new(stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let (owner, visitor, enemy) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let mut sim = Simulator::new(rules, game).unwrap();
    let found = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|command| matches!(command, EngineCommand::FoundCity { .. }))
        .unwrap();
    sim.execute(owner, found).unwrap();
    let city = sim.game.players.get(owner).unwrap().capital.unwrap();
    let capital = sim.game.cities.get(city).unwrap();
    let mut outskirts = capital
        .territory
        .iter()
        .copied()
        .filter(|&plot| plot != capital.plot);
    let inside = outskirts.next().unwrap();
    let religious_plot = outskirts.next().unwrap();
    let enemy_plot = outskirts.next().unwrap();
    let outside = sim
        .game
        .board
        .neighbors(inside)
        .into_iter()
        .find(|&plot| {
            sim.game.board.get(plot).unwrap().owner.is_none()
                && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    for plot in [inside, religious_plot, enemy_plot, outside] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.hills = false;
    }
    let warrior = border_unit(&mut sim.game, visitor, inside.0, "warrior");
    let missionary = border_unit(&mut sim.game, visitor, religious_plot.0, "missionary");
    let invader = border_unit(&mut sim.game, enemy, enemy_plot.0, "warrior");
    sim.game.diplomacy.relation_mut(owner, enemy).at_war = true;
    let player = sim.game.players.get_mut(owner).unwrap();
    for civic in ["code_of_laws", "foreign_trade"] {
        player.civics.insert(civic.into());
        player.civic_research.investments.remove(civic);
    }
    let cost = research::remaining_cost(
        &sim.rules,
        &sim.game,
        owner,
        ResearchKind::Civic,
        "early_empire",
    )
    .unwrap();
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .civic_research
        .investments
        .insert("early_empire".into(), cost - 1);
    for command in [
        EngineCommand::SetPolicies {
            policies: vec!["discipline".into(), "urban_planning".into()],
        },
        EngineCommand::ChooseResearch {
            technology: "pottery".into(),
        },
        EngineCommand::ChooseCivic {
            civic: "early_empire".into(),
        },
        EngineCommand::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    ] {
        sim.execute(owner, command).unwrap();
    }
    assert!(query::can_enter(&sim.rules, &sim.game, warrior, inside));
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, inside);
    let report = sim.execute(owner, EngineCommand::EndTurn).unwrap();
    assert_eq!(report.next_player, Some(visitor));
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, inside);

    for actor in [visitor, enemy] {
        assert_eq!(sim.game.active_player, actor);
        sim.execute(
            actor,
            EngineCommand::ChooseResearch {
                technology: "pottery".into(),
            },
        )
        .unwrap();
        if actor == visitor {
            sim.execute(actor, EngineCommand::EndTurn).unwrap();
        }
    }
    // The new round can draw from the RNG. Compare the same activation with
    // the visitor's Warrior already outside the borders.
    let mut control_game = sim.game.clone();
    control_game.units.get_mut(warrior).unwrap().plot = outside;
    let mut control = Simulator::new(sim.rules.clone(), control_game).unwrap();
    let finish_round = |sim: &mut Simulator| {
        let next = sim.execute(enemy, EngineCommand::EndTurn).unwrap();
        let free_cities = next.next_player.unwrap();
        assert_eq!(
            sim.game.players.get(free_cities).unwrap().kind,
            PlayerKind::FreeCities
        );
        sim.execute(free_cities, EngineCommand::EndTurn).unwrap()
    };
    let control_report = finish_round(&mut control);
    let report = finish_round(&mut sim);
    assert_eq!(report.next_player, Some(owner));
    let completed = report
        .events
        .iter()
        .position(|event| event == "Completed civic early_empire")
        .unwrap();
    assert!(
        report.events[completed + 1..]
            .iter()
            .any(|event| event == "A unit was expelled after Early Empire closed the borders")
    );
    assert!(
        control_report
            .events
            .iter()
            .all(|event| event != "A unit was expelled after Early Empire closed the borders")
    );
    assert_eq!(sim.game.rng, control.game.rng);
    assert_eq!(sim.game.units.get(missionary).unwrap().plot, religious_plot);
    assert_eq!(sim.game.units.get(invader).unwrap().plot, enemy_plot);
    assert_eq!(sim.player_view().unwrap().player(), owner);
    assert_eq!(sim.game.flow.phase, ResolutionPhase::Decisions);
    assert!(sim.game.flow.pending_events.is_empty());
    let position = sim.game.units.get(warrior).unwrap().plot;
    assert_eq!(sim.game.board.distance(position, inside), Some(1));
    assert_ne!(sim.game.board.get(position).unwrap().owner, Some(owner));

    sim.execute(
        owner,
        EngineCommand::ChooseCivic {
            civic: "craftsmanship".into(),
        },
    )
    .unwrap();
    let report = sim.execute(owner, EngineCommand::EndTurn).unwrap();
    assert_eq!(report.next_player, Some(visitor));
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), visitor);
    assert!(!view.known_player(owner).unwrap().open_borders);
    assert!(d::has_open_borders(&sim.rules, &sim.game, visitor, owner));
    assert_eq!(view.owned_unit(warrior).unwrap().plot, position);
    let reentry = EngineCommand::MoveUnit {
        unit: warrior,
        to: inside,
    };
    assert!(!view.move_unit_destinations(warrior).contains(&inside));
    assert!(!view.allows(&reentry).unwrap());
    assert!(matches!(
        sim.validate(visitor, &reentry),
        Err(EngineError::Invalid(reason)) if reason == "destination is impassable, closed, or occupied"
    ));
}

#[test]
fn stock_open_borders_expiry_uses_revealed_axial_landings_after_settlement() {
    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    let outsider = PlayerId(2);
    game.players.get_mut(outsider).unwrap().kind = PlayerKind::Major;
    let giver = game
        .players
        .insert(game.players.get(owner).unwrap().clone());
    game.players.get_mut(outsider).unwrap().met.insert(giver);
    border_plot(&mut game, 8, Some(owner), Terrain::Grassland);
    border_plot(&mut game, 9, Some(visitor), Terrain::Grassland);
    for at in [0, 15] {
        border_plot(&mut game, at, None, Terrain::Grassland);
    }
    let unit = border_unit(&mut game, visitor, 8, "warrior");
    let reverse = border_unit(&mut game, owner, 9, "warrior");
    let missionary = border_unit(&mut game, visitor, 8, "missionary");
    game.players.get_mut(visitor).unwrap().discovered = [PlotId(0), PlotId(15)].into();
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        30,
    );
    game.turn = 1;
    accept_border_agreement(
        &rules,
        &mut game,
        visitor,
        owner,
        open_borders_terms(),
        Terms::default(),
        30,
    );
    game.turn = 30;
    d::on_round(&rules, &mut game);
    assert!(d::has_open_borders(&rules, &game, owner, visitor));
    assert_eq!(game.units.get(unit).unwrap().plot, PlotId(8));

    let rng = game.rng.clone();
    let events = enact_gift_for_open_borders_settlement(&rules, &mut game, giver, outsider);
    assert!(
        events
            .iter()
            .any(|event| event == "A unit was expelled after Open Borders expired")
    );
    assert!(!d::has_open_borders(&rules, &game, owner, visitor));
    assert!(d::has_open_borders(&rules, &game, visitor, owner));
    assert_eq!(game.units.get(unit).unwrap().plot, PlotId(15));
    assert_eq!(game.units.get(reverse).unwrap().plot, PlotId(9));
    assert_eq!(game.units.get(missionary).unwrap().plot, PlotId(8));
    assert_eq!(game.rng, rng);
}

#[test]
fn stock_open_borders_expiry_defers_until_the_last_directional_grant() {
    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 8, Some(owner), Terrain::Grassland);
    border_plot(&mut game, 15, None, Terrain::Grassland);
    let unit = border_unit(&mut game, visitor, 8, "warrior");
    game.players.get_mut(visitor).unwrap().discovered = [PlotId(15)].into();
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        30,
    );
    // The policy command rejects a redundant grant. Retain the older deal
    // while arranging a fixture with two references to the same access.
    let older = std::mem::take(&mut game.systems.diplomacy.treaties);
    game.turn = 1;
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        30,
    );
    game.systems.diplomacy.treaties.splice(..0, older);

    game.turn = 30;
    let events = enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    assert!(events.iter().all(|event| !event.contains("expelled")));
    assert!(d::has_open_borders(&rules, &game, owner, visitor));
    assert_eq!(game.units.get(unit).unwrap().plot, PlotId(8));

    game.turn = 31;
    let mut at_war = game.clone();
    at_war.world.turn_limit = 500;
    at_war.diplomacy.relation_mut(owner, visitor).at_war = true;
    let mut allied = game.clone();
    allied.diplomacy.relation_mut(owner, visitor).alliance = true;
    let events = enact_gift_for_open_borders_settlement(&rules, &mut allied, owner, visitor);
    assert!(events.iter().all(|event| !event.contains("expelled")));
    assert!(d::has_open_borders(&rules, &allied, owner, visitor));
    assert_eq!(allied.units.get(unit).unwrap().plot, PlotId(8));

    let mut teammates = game.clone();
    for id in [owner, visitor] {
        teammates.players.get_mut(id).unwrap().team = Some(0);
    }
    let events = enact_gift_for_open_borders_settlement(&rules, &mut teammates, owner, visitor);
    assert!(events.iter().all(|event| !event.contains("expelled")));
    assert!(teammates.systems.diplomacy.treaties.is_empty());
    assert_eq!(teammates.units.get(unit).unwrap().plot, PlotId(8));

    let mut early = game.clone();
    early
        .players
        .get_mut(owner)
        .unwrap()
        .civics
        .remove("early_empire");
    enact_gift_for_open_borders_settlement(&rules, &mut early, owner, visitor);
    assert_eq!(early.units.get(unit).unwrap().plot, PlotId(15));

    let events = enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    assert!(
        events
            .iter()
            .any(|event| event == "A unit was expelled after Open Borders expired")
    );
    assert!(!d::has_open_borders(&rules, &game, owner, visitor));
    assert_eq!(game.units.get(unit).unwrap().plot, PlotId(15));

    for (side, at) in [(owner, 17), (visitor, 28)] {
        border_plot(&mut at_war, at, Some(side), Terrain::Grassland);
        border_unit(&mut at_war, side, at, "settler");
    }
    for (_, player) in at_war.players.iter_mut() {
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
    }
    let mut sim = Simulator::new(Arc::new(rules), at_war).unwrap();
    owner_activation::next_activation(&mut sim, owner);
    assert!(sim.game.systems.diplomacy.treaties.is_empty());
    assert_eq!(sim.game.units.get(unit).unwrap().plot, PlotId(8));
}

#[test]
fn stock_open_borders_expiry_moves_units_after_each_grant_is_revoked() {
    let (rules, mut game) = border_expiry_fixture();
    let (first_owner, visitor, second_owner) = (PlayerId(0), PlayerId(1), PlayerId(2));
    game.players.get_mut(second_owner).unwrap().kind = PlayerKind::Major;
    for (plot, owner) in [
        (8, Some(first_owner)),
        (15, Some(second_owner)),
        (0, None),
        (14, None),
    ] {
        border_plot(&mut game, plot, owner, Terrain::Grassland);
    }
    let unit = border_unit(&mut game, visitor, 8, "warrior");
    game.players.get_mut(visitor).unwrap().discovered = [PlotId(0), PlotId(14), PlotId(15)].into();

    for (grantors, expected_plot, expected_expulsions) in [
        ([first_owner, second_owner], PlotId(14), 2),
        ([second_owner, first_owner], PlotId(0), 1),
    ] {
        let mut game = game.clone();
        for owner in grantors {
            accept_border_agreement(
                &rules,
                &mut game,
                owner,
                visitor,
                open_borders_terms(),
                Terms::default(),
                30,
            );
        }
        game.turn = 30;
        let events =
            enact_gift_for_open_borders_settlement(&rules, &mut game, first_owner, visitor);
        assert_eq!(game.units.get(unit).unwrap().plot, expected_plot);
        assert_eq!(
            events
                .iter()
                .filter(|&event| event == "A unit was expelled after Open Borders expired")
                .count(),
            expected_expulsions,
        );
    }
}

#[test]
fn stock_open_borders_expiry_keeps_units_without_a_revealed_landing() {
    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 8, Some(owner), Terrain::Grassland);
    border_plot(&mut game, 13, None, Terrain::Grassland);
    let unit = border_unit(&mut game, visitor, 8, "warrior");
    game.players.get_mut(visitor).unwrap().discovered = [PlotId(8)].into();
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        30,
    );
    let before = serde_json::to_value(game.units.get(unit).unwrap()).unwrap();

    game.turn = 30;
    let events = enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    assert!(events.iter().all(|event| !event.contains("expelled")));
    assert!(!d::has_open_borders(&rules, &game, owner, visitor));
    assert_eq!(
        serde_json::to_value(game.units.get(unit).unwrap()).unwrap(),
        before
    );
}

fn enact_gift_for_open_borders_settlement(
    rules: &Ruleset,
    game: &mut Game,
    from: PlayerId,
    to: PlayerId,
) -> Vec<String> {
    let offer = game.systems.diplomacy.offers.len() as u32;
    act(
        rules,
        game,
        from,
        Command::Propose {
            target: to,
            give: Terms {
                gold: 100,
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 30,
        },
    );
    d::apply_checked(
        rules,
        game,
        to,
        Command::Respond {
            offer,
            accept: true,
        },
    )
    .unwrap()
}

#[test]
fn open_borders_expiry_is_directional_with_wrapped_stable_landing_slots() {
    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    for at in [8, 16] {
        border_plot(&mut game, at, Some(owner), Terrain::Grassland);
    }
    border_plot(&mut game, 17, Some(visitor), Terrain::Grassland);
    for at in [13, 15, 31] {
        border_plot(&mut game, at, None, Terrain::Grassland);
    }
    let first = border_unit(&mut game, visitor, 8, "warrior");
    let second = border_unit(&mut game, visitor, 16, "warrior");
    let reverse = border_unit(&mut game, owner, 17, "warrior");
    let missionary = border_unit(&mut game, visitor, 8, "missionary");
    let prepared = game.units.get_mut(first).unwrap();
    prepared.fortified = true;
    prepared.fortified_turns = 2;
    prepared.standing_order = StandingOrder::MoveTo {
        destination: PlotId(17),
        allow_attack: false,
    };
    let movement = prepared.movement;
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        10,
    );
    game.turn = 1;
    accept_border_agreement(
        &rules,
        &mut game,
        visitor,
        owner,
        open_borders_terms(),
        Terms::default(),
        20,
    );

    game.players.get_mut(visitor).unwrap().discovered =
        [PlotId(8), PlotId(15), PlotId(16), PlotId(31)].into();
    game.turn = 29;
    d::on_round(&rules, &mut game);
    assert_eq!(game.units.get(first).unwrap().plot, PlotId(8));
    let rng = game.rng.clone();
    game.turn = 30;
    enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    let relocated = game.units.get(first).unwrap();
    assert_eq!(relocated.plot, PlotId(15));
    assert_eq!(game.units.get(second).unwrap().plot, PlotId(31));
    assert_eq!(game.units.get(reverse).unwrap().plot, PlotId(17));
    assert_eq!(game.units.get(missionary).unwrap().plot, PlotId(8));
    assert_eq!(relocated.movement, movement);
    assert_eq!(relocated.attacks_remaining, 1);
    assert_eq!(relocated.activity, UnitActivity::Active);
    assert!(relocated.needs_orders());
    assert!(!relocated.fortified);
    assert_eq!(relocated.fortified_turns, 0);
    assert_eq!(game.rng, rng);
}

#[test]
fn open_borders_expiry_respects_overlapping_directional_and_alliance_access() {
    let (rules, mut game) = border_expiry_fixture();
    let (a, b) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 8, Some(a), Terrain::Grassland);
    border_plot(&mut game, 9, Some(b), Terrain::Grassland);
    border_plot(&mut game, 10, None, Terrain::Grassland);
    border_plot(&mut game, 15, None, Terrain::Grassland);
    let a_unit = border_unit(&mut game, a, 9, "warrior");
    let b_unit = border_unit(&mut game, b, 8, "warrior");
    accept_border_agreement(
        &rules,
        &mut game,
        a,
        b,
        open_borders_terms(),
        Terms::default(),
        20,
    );
    game.turn = 1;
    accept_border_agreement(
        &rules,
        &mut game,
        b,
        a,
        open_borders_terms(),
        Terms::default(),
        10,
    );
    let friendship = Terms {
        friendship: true,
        ..Terms::default()
    };
    accept_border_agreement(&rules, &mut game, a, b, friendship.clone(), friendship, 20);
    let alliance = Terms {
        alliance: Some(d::AllianceKind::Research),
        ..Terms::default()
    };
    accept_border_agreement(&rules, &mut game, a, b, alliance.clone(), alliance, 15);

    for owner in [a, b] {
        game.players.get_mut(owner).unwrap().discovered =
            [PlotId(8), PlotId(9), PlotId(10), PlotId(15)].into();
    }
    let expiry = game.systems.diplomacy.alliances[&Diplomacy::key(a, b)].until;
    game.turn = 30;
    enact_gift_for_open_borders_settlement(&rules, &mut game, a, b);
    assert!(d::has_open_borders(&rules, &game, a, b));
    assert!(d::has_open_borders(&rules, &game, b, a));
    assert_eq!(game.units.get(a_unit).unwrap().plot, PlotId(9));
    assert_eq!(game.units.get(b_unit).unwrap().plot, PlotId(8));
    game.turn = expiry;
    d::on_round(&rules, &mut game);
    assert!(!d::has_open_borders(&rules, &game, b, a));
    assert!(!d::has_open_borders(&rules, &game, a, b));
}

#[test]
fn open_borders_expiry_uses_individual_slots_when_an_escort_cannot_land_together() {
    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    game.players
        .get_mut(visitor)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    border_plot(&mut game, 8, Some(owner), Terrain::Grassland);
    border_plot(&mut game, 9, None, Terrain::Grassland);
    border_plot(&mut game, 15, None, Terrain::Coast);
    let military = border_unit(&mut game, visitor, 8, "warrior");
    let civilian = border_unit(&mut game, visitor, 8, "builder");
    let land_blocker = border_unit(&mut game, visitor, 9, "builder");
    let water_blocker = border_unit(&mut game, visitor, 15, "warrior");
    game.units.get_mut(water_blocker).unwrap().embarked = true;
    c6_sim::tactics::apply(
        &rules,
        &mut game,
        visitor,
        c6_sim::tactics::Command::LinkEscort { military, civilian },
    );
    assert_eq!(c6_sim::tactics::escort(&game, military), Some(civilian));
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        10,
    );

    game.players.get_mut(visitor).unwrap().discovered = [PlotId(8), PlotId(9), PlotId(15)].into();
    let mut common_slot = game.clone();
    common_slot.units.get_mut(water_blocker).unwrap().plot = PlotId(9);
    common_slot.board.get_mut(PlotId(9)).unwrap().terrain = Terrain::Coast;
    common_slot.units.get_mut(land_blocker).unwrap().embarked = true;
    common_slot.turn = 30;
    enact_gift_for_open_borders_settlement(&rules, &mut common_slot, owner, visitor);
    for id in [military, civilian] {
        let unit = common_slot.units.get(id).unwrap();
        assert_eq!(unit.plot, PlotId(15));
        assert!(unit.embarked);
    }
    assert_eq!(
        c6_sim::tactics::escort(&common_slot, military),
        Some(civilian)
    );
    c6_sim::tactics::validate_state(&rules, &common_slot).unwrap();

    game.turn = 30;
    enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    assert_eq!(game.units.get(military).unwrap().plot, PlotId(9));
    assert!(!game.units.get(military).unwrap().embarked);
    assert_eq!(game.units.get(civilian).unwrap().plot, PlotId(15));
    assert!(game.units.get(civilian).unwrap().embarked);
    assert_eq!(c6_sim::tactics::escort(&game, military), None);
    assert_eq!(c6_sim::tactics::escort(&game, civilian), None);
    c6_sim::tactics::validate_state(&rules, &game).unwrap();
}

#[test]
fn open_borders_expiry_keeps_a_unit_when_no_legal_tile_exists() {
    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 8, Some(owner), Terrain::Coast);
    border_plot(&mut game, 9, None, Terrain::Ocean);
    border_plot(&mut game, 15, None, Terrain::Grassland);
    game.players.get_mut(visitor).unwrap().discovered = [PlotId(8), PlotId(9), PlotId(15)].into();
    let galley = border_unit(&mut game, visitor, 8, "galley");
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        10,
    );
    game.turn = 30;
    let events = enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    assert!(events.iter().all(|event| !event.contains("expelled")));
    assert_eq!(game.units.get(galley).unwrap().plot, PlotId(8));
    assert!(!d::has_open_borders(&rules, &game, owner, visitor));
}

#[test]
fn open_borders_expiry_reconciles_aircraft_on_an_expelled_carrier() {
    use c6_sim::air::{self, Aircraft, Base};

    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 8, Some(owner), Terrain::Coast);
    border_plot(&mut game, 9, Some(visitor), Terrain::Coast);
    border_plot(&mut game, 15, None, Terrain::Coast);
    let carrier = border_unit(&mut game, visitor, 8, "aircraft_carrier");
    let fighter = border_unit(&mut game, visitor, 8, "fighter");
    let reverse = border_unit(&mut game, owner, 9, "galley");
    let base = Base::Carrier(carrier);
    game.systems
        .air
        .aircraft
        .insert(fighter, Aircraft { base, patrol: None });
    air::validate_state(&rules, &game).unwrap();
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        open_borders_terms(),
        10,
    );

    for actor in [owner, visitor] {
        game.players.get_mut(actor).unwrap().discovered = [PlotId(8), PlotId(9), PlotId(15)].into();
    }
    game.turn = 30;
    enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    assert_eq!(game.units.get(carrier).unwrap().plot, PlotId(15));
    assert_eq!(game.units.get(reverse).unwrap().plot, PlotId(8));
    let aircraft = game.units.get(fighter).unwrap();
    assert_eq!(aircraft.plot, PlotId(15));
    assert_eq!(aircraft.activity, UnitActivity::Idle);
    assert_eq!(game.systems.air.aircraft[&fighter].base, base);
    air::validate_state(&rules, &game).unwrap();
}

#[test]
fn border_expulsion_checks_the_support_slot_for_a_three_unit_escort() {
    use c6_sim::tactics;

    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 8, Some(owner), Terrain::Grassland);
    border_plot(&mut game, 9, None, Terrain::Grassland);
    border_plot(&mut game, 15, None, Terrain::Grassland);
    let military = border_unit(&mut game, visitor, 8, "warrior");
    let civilian = border_unit(&mut game, visitor, 8, "builder");
    let support = border_unit(&mut game, visitor, 8, "battering_ram");
    border_unit(&mut game, visitor, 9, "battering_ram");
    for companion in [civilian, support] {
        tactics::apply(
            &rules,
            &mut game,
            visitor,
            tactics::Command::LinkEscort {
                military,
                civilian: companion,
            },
        );
    }
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        10,
    );
    game.players.get_mut(visitor).unwrap().discovered = [PlotId(8), PlotId(9), PlotId(15)].into();
    game.turn = 30;
    let members = vec![military, civilian, support];

    let mut split = game.clone();
    border_unit(&mut split, visitor, 15, "battering_ram");
    enact_gift_for_open_borders_settlement(&rules, &mut split, owner, visitor);
    for member in [military, civilian] {
        assert_eq!(split.units.get(member).unwrap().plot, PlotId(9));
    }
    assert_eq!(split.units.get(support).unwrap().plot, PlotId(8));
    assert!(
        members
            .iter()
            .all(|&member| tactics::escort_members(&split, member).is_empty())
    );
    tactics::validate_state(&rules, &split).unwrap();

    enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    for &member in &members {
        assert_eq!(game.units.get(member).unwrap().plot, PlotId(15));
        assert_eq!(tactics::escort_members(&game, member), members);
    }
    tactics::validate_state(&rules, &game).unwrap();
}
