use super::city_state_opening::found_city_state_capital;
use super::configuration_fixture;
use c6_sim::model::DistrictKind;
use c6_sim::{
    content::stock_ruleset,
    diplomacy::{
        self as d, Alliance, AllianceKind, CasusBelli, Command, Grievance, OfferOutcome,
        PromiseKind, Terms,
    },
    engine::Simulator,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game) {
    fixture_at_speed(GameSpeed::Standard)
}
fn fixture_at_speed(game_speed: GameSpeed) -> (Ruleset, Game) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 3,
            city_states: 1,
            barbarians: false,
            game_speed,
            ..GameConfig::default()
        },
    )
    .unwrap();
    g.turn = 0;
    g.systems.environment.carbon = Default::default();
    for a in 0..4 {
        let p = g.players.get_mut(PlayerId(a)).unwrap();
        p.gold.set_cents(100000);
        p.diplomatic_favor = 100;
        p.civics.extend(
            [
                "civil_service",
                "diplomatic_service",
                "defensive_tactics",
                "nationalism",
                "mobilization",
                "early_empire",
                "ideology",
                "foreign_trade",
            ]
            .map(String::from),
        );
        p.civic_research
            .investments
            .retain(|key, _| !p.civics.contains(key));
        p.met.extend((0..4).filter(|b| *b != a).map(PlayerId));
    }
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    found_city_state_capital(&mut sim, PlayerId(3));
    (Arc::unwrap_or_clone(sim.rules), sim.game)
}
fn round_trip(sim: &mut Simulator) {
    let snapshot = sim.snapshot_json().unwrap();
    *sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
}
fn simulator_for(rules: &Arc<Ruleset>, game: &Game, actor: PlayerId) -> Simulator {
    let mut game = game.clone();
    game.active_player = actor;
    Simulator {
        rules: Arc::clone(rules),
        game,
    }
}
fn advance_diplomacy(sim: &mut Simulator, turn: u32) {
    while sim.game.turn < turn {
        sim.game.turn += 1;
        d::on_round(&sim.rules, &mut sim.game);
    }
}
fn act(r: &Ruleset, g: &mut Game, a: u32, c: Command) {
    d::apply_checked(r, g, PlayerId(a), c).unwrap();
}
fn deal(r: &Ruleset, g: &mut Game, give: Terms, receive: Terms, duration: u32) {
    let id = g.systems.diplomacy.offers.len() as u32;
    act(
        r,
        g,
        0,
        Command::Propose {
            target: PlayerId(1),
            give,
            receive,
            duration,
        },
    );
    act(
        r,
        g,
        1,
        Command::Respond {
            offer: id,
            accept: true,
        },
    );
}
fn city(g: &mut Game, owner: u32, founder: u32, plot: u32) -> CityId {
    let owner = PlayerId(owner);
    let id = g.cities.insert(City {
        owner,
        founder: PlayerId(founder),
        plot: PlotId(plot),
        population: 4,
        loyalty: 100,
        hp: 200,
        territory: [PlotId(plot)].into(),
        ..City::default()
    });
    g.players.get_mut(owner).unwrap().cities.push(id);
    let p = g.board.get_mut(PlotId(plot)).unwrap();
    p.city = Some(id);
    p.owner = Some(owner);
    id
}
#[test]
fn directed_grievances_offset_decay_by_world_era_and_pause_at_war() {
    let (r, mut g) = fixture();
    d::add_grievances(&mut g, PlayerId(0), PlayerId(1), 100, "test");
    d::add_grievances(&mut g, PlayerId(1), PlayerId(0), 30, "reply");
    assert_eq!(d::grievances(&g, PlayerId(0), PlayerId(1)), 70);
    assert_eq!(d::grievances(&g, PlayerId(1), PlayerId(0)), 0);
    g.world.era = Era::Renaissance;
    g.turn = 1;
    d::on_round(&r, &mut g);
    assert_eq!(d::grievances(&g, PlayerId(0), PlayerId(1)), 63);
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    g.turn = 2;
    d::on_round(&r, &mut g);
    assert_eq!(d::grievances(&g, PlayerId(0), PlayerId(1)), 63);
}

#[test]
fn grievance_decay_applies_once_to_the_net_balance_of_a_legacy_pair() {
    let (rules, mut game) = fixture();
    game.turn = 1;
    let (victim, offender) = (PlayerId(1), PlayerId(0));
    for (victim, offender, remaining) in [(victim, offender, 60), (offender, victim, 55)] {
        game.systems.diplomacy.grievances.push(Grievance {
            victim,
            offender,
            turn: game.turn,
            remaining,
            reason: "legacy grievance".into(),
        });
    }
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    round_trip(&mut sim);
    assert_eq!(d::grievances(&sim.game, victim, offender), 5);
    sim.game.turn += 1;
    d::on_round(&sim.rules, &mut sim.game);
    assert_eq!(d::grievances(&sim.game, victim, offender), 0);
    assert_eq!(d::grievances(&sim.game, offender, victim), 0);
    assert_eq!(sim.game.systems.diplomacy.grievances.len(), 2);
    assert!(
        sim.game
            .systems
            .diplomacy
            .grievances
            .iter()
            .all(|g| g.turn == 1 && g.reason == "legacy grievance")
    );
    d::add_grievances(&mut sim.game, offender, victim, 3, "new transgression");
    assert_eq!(d::grievances(&sim.game, offender, victim), 3);
    round_trip(&mut sim);
}

#[test]
fn grievance_decay_requires_contact_between_two_majors() {
    let (rules, mut game) = fixture();
    let (victim, offender, city_state) = (PlayerId(0), PlayerId(1), PlayerId(3));
    game.players.get_mut(victim).unwrap().met.remove(&offender);
    game.players.get_mut(offender).unwrap().met.remove(&victim);
    d::add_grievances(&mut game, victim, offender, 40, "pre-contact grievance");
    d::add_grievances(&mut game, city_state, offender, 40, "city-state grievance");
    game.turn += 1;
    d::on_round(&rules, &mut game);
    assert_eq!(d::grievances(&game, victim, offender), 40);
    assert_eq!(d::grievances(&game, city_state, offender), 40);

    game.players.get_mut(victim).unwrap().met.insert(offender);
    game.turn += 1;
    d::on_round(&rules, &mut game);
    assert!(d::grievances(&game, victim, offender) < 40);
    assert_eq!(d::grievances(&game, city_state, offender), 40);
}

#[test]
fn grievance_decay_uses_world_era_at_every_game_speed() {
    let (victim, offender) = (PlayerId(0), PlayerId(1));
    for speed in [
        GameSpeed::Online,
        GameSpeed::Quick,
        GameSpeed::Standard,
        GameSpeed::Epic,
        GameSpeed::Marathon,
    ] {
        let (rules, mut game) = fixture_at_speed(speed);
        game.players.get_mut(victim).unwrap().era = Era::Information;
        d::add_grievances(&mut game, victim, offender, 100, "test grievance");
        let mut balance = 100;
        for (era, rate) in [
            (Era::Ancient, 10),
            (Era::Classical, 9),
            (Era::Medieval, 8),
            (Era::Renaissance, 7),
            (Era::Industrial, 6),
            (Era::Modern, 5),
            (Era::Atomic, 4),
            (Era::Information, 3),
            (Era::Future, 2),
        ] {
            game.world.era = era;
            game.turn += 1;
            d::on_round(&rules, &mut game);
            balance -= rate;
            assert_eq!(
                d::grievances(&game, victim, offender),
                balance,
                "{speed:?} {era:?}"
            );
        }
    }
}

#[test]
fn grievance_decay_can_grow_and_attach_an_unheld_original_capital_balance() {
    let (rules, mut game) = fixture();
    let (victim, offender) = (PlayerId(0), PlayerId(1));
    game.world.era = Era::Future;
    let capital = city(&mut game, offender.0, victim.0, 15);
    game.players.get_mut(victim).unwrap().capital_identity =
        Some(c6_sim::capital::CapitalIdentity {
            first_founded_plot: PlotId(15),
            domination_city: capital,
        });
    let key = c6_sim::model::Diplomacy::key(victim, offender);
    for (turn, amount) in [(1, 3), (2, 4)] {
        game.turn = turn;
        d::on_round(&rules, &mut game);
        let balance = game.systems.diplomacy.grievance_balances[&key];
        assert_eq!(balance.amount, amount);
        assert_eq!(balance.holder, None);
        assert_eq!(d::grievances(&game, victim, offender), 0);
        assert_eq!(d::grievances(&game, offender, victim), 0);
        assert!(game.systems.diplomacy.grievances.is_empty());
    }
    d::add_grievances(&mut game, victim, offender, 6, "award after growth");
    assert_eq!(d::grievances(&game, victim, offender), 10);
    game.turn = 3;
    d::on_round(&rules, &mut game);
    assert_eq!(d::grievances(&game, victim, offender), 11);
    d::add_grievances(&mut game, offender, victim, 11, "equal counterclaim");
    assert_eq!(d::grievances(&game, victim, offender), 0);
    assert_eq!(d::grievances(&game, offender, victim), 0);
    let balance = game.systems.diplomacy.grievance_balances[&key];
    assert_eq!(balance.amount, 0);
    assert_eq!(balance.holder, Some(victim));
    game.turn = 4;
    d::on_round(&rules, &mut game);
    assert_eq!(d::grievances(&game, victim, offender), 3);
    assert_eq!(
        game.systems
            .diplomacy
            .grievances
            .iter()
            .map(|g| (g.turn, g.remaining))
            .collect::<Vec<_>>(),
        [(2, 6), (3, 11)]
    );
}

#[test]
fn grievance_decay_uses_the_offender_policy_and_established_ibrahim_and_holder_agenda() {
    let (rules, mut game) = fixture();
    let (victim, offender) = (PlayerId(0), PlayerId(1));
    game.world.era = Era::Information;
    let capital = city(&mut game, victim.0, victim.0, 15);
    let holder = game.players.get_mut(victim).unwrap();
    holder.capital = Some(capital);
    holder.leader = "gorgo".into();
    let debtor = game.players.get_mut(offender).unwrap();
    debtor.government = "democracy".into();
    debtor.civics.insert("democracy".into());
    debtor.policies = ["cyber_warfare".into()].into_iter().collect();
    debtor.governors.push(Governor {
        kind: "ibrahim".into(),
        city: Some(capital),
        promotions: ["capou_agha".into()].into(),
        established_turn: 3,
        ..Default::default()
    });
    game.systems
        .environment
        .eras
        .entry(offender)
        .or_default()
        .age = c6_sim::environment::Age::Dark;
    assert!(c6_sim::ordinary_content::grievances_do_not_decay(
        &rules, &game, offender
    ));
    d::add_grievances(&mut game, victim, offender, 100, "test grievance");
    game.turn = 1;
    d::on_round(&rules, &mut game);
    assert_eq!(d::grievances(&game, victim, offender), 100);
    game.players.get_mut(offender).unwrap().policies = Default::default();
    game.turn = 2;
    d::on_round(&rules, &mut game);
    assert_eq!(d::grievances(&game, victim, offender), 94);
    game.turn = 3;
    d::on_round(&rules, &mut game);
    assert_eq!(d::grievances(&game, victim, offender), 86);
}

#[test]
fn grievance_decay_respects_a_retained_war_in_an_older_snapshot() {
    let (rules, mut game) = fixture();
    let (victim, offender) = (PlayerId(0), PlayerId(1));
    d::add_grievances(&mut game, victim, offender, 40, "test grievance");
    game.players.get_mut(victim).unwrap().alive = false;
    game.diplomacy.relation_mut(victim, offender).at_war = true;
    game.turn += 1;
    d::on_round(&rules, &mut game);
    assert_eq!(d::grievances(&game, victim, offender), 40);
    game.diplomacy.relation_mut(victim, offender).at_war = false;
    game.turn += 1;
    d::on_round(&rules, &mut game);
    assert_eq!(d::grievances(&game, victim, offender), 30);
}

#[test]
fn luxury_lease_returns_and_cannot_be_resold() {
    let (r, mut g) = fixture();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .resources
        .insert("silk".into(), 2);
    deal(
        &r,
        &mut g,
        Terms {
            luxuries: [("silk".into(), 1)].into(),
            ..Terms::default()
        },
        Terms::default(),
        10,
    );
    assert_eq!(
        c6_sim::resources::luxury_availability(&r, &g, PlayerId(0))["silk"],
        1
    );
    assert_eq!(
        c6_sim::resources::luxury_availability(&r, &g, PlayerId(1))["silk"],
        1
    );
    assert!(
        d::validate(
            &r,
            &g,
            PlayerId(1),
            &Command::Propose {
                target: PlayerId(2),
                give: Terms {
                    luxuries: [("silk".into(), 1)].into(),
                    ..Terms::default()
                },
                receive: Terms::default(),
                duration: 10
            }
        )
        .is_err()
    );
    g.turn = 29;
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    super::owner_activation::next_activation(&mut sim, PlayerId(0));
    assert_eq!(
        sim.game.players.get(PlayerId(0)).unwrap().resources["silk"],
        2
    );
    assert!(
        !c6_sim::resources::luxury_availability(&sim.rules, &sim.game, PlayerId(1))
            .contains_key("silk")
    );
}
#[test]
fn acceptance_of_multiple_items_is_atomic_and_rechecks() {
    let (r, mut g) = fixture();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .resources
        .insert("iron".into(), 10);
    act(
        &r,
        &mut g,
        0,
        Command::Propose {
            target: PlayerId(1),
            give: Terms {
                gold: 1000,
                resources: [("iron".into(), 10)].into(),
                diplomatic_favor: 20,
                ..Terms::default()
            },
            receive: Terms {
                gold: 500,
                ..Terms::default()
            },
            duration: 30,
        },
    );
    g.players.get_mut(PlayerId(0)).unwrap().diplomatic_favor = 19;
    let mut expected = g.clone();
    expected.systems.diplomacy.offers[0].resolved = true;
    expected.systems.diplomacy.offers[0].outcome = Some(d::OfferOutcome::Unavailable);
    d::apply_checked(
        &r,
        &mut g,
        PlayerId(1),
        Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    // Consent resolves the offer, but an unavailable basket changes no assets or other state.
    assert_eq!(
        serde_json::to_value(&expected).unwrap(),
        serde_json::to_value(&g).unwrap()
    );
}
#[test]
fn advanced_war_types_enforce_civics_and_actual_predicates() {
    for casus in [
        CasusBelli::HolyWar,
        CasusBelli::Reconquest,
        CasusBelli::Colonial,
        CasusBelli::TerritorialExpansion,
        CasusBelli::Retribution,
        CasusBelli::Ideological,
    ] {
        let (r, mut g) = fixture();
        act(
            &r,
            &mut g,
            0,
            Command::Denounce {
                target: PlayerId(1),
            },
        );
        g.turn = 5;
        let c = Command::DeclareWar {
            target: PlayerId(1),
            casus_belli: casus,
        };
        assert!(
            d::validate(&r, &g, PlayerId(0), &c).is_err(),
            "{casus:?} must require its predicate"
        );
        match casus {
            CasusBelli::HolyWar => {
                g.players.get_mut(PlayerId(0)).unwrap().religion = Some(ReligionId(0));
                g.players.get_mut(PlayerId(1)).unwrap().religion = Some(ReligionId(1));
                let id = city(&mut g, 0, 0, 5);
                d::record_conversion(&mut g, PlayerId(1), id);
            }
            CasusBelli::Reconquest => {
                let id = city(&mut g, 1, 0, 5);
                let city = g.cities.get_mut(id).unwrap();
                city.occupied = true;
                city.owner_before_occupation = Some(PlayerId(0));
            }
            CasusBelli::Colonial => {
                g.players.get_mut(PlayerId(0)).unwrap().era = Era::Medieval;
            }
            CasusBelli::TerritorialExpansion => {
                city(&mut g, 0, 0, 1);
                city(&mut g, 0, 0, 2);
                city(&mut g, 1, 1, 3);
                city(&mut g, 1, 1, 4);
            }
            CasusBelli::Retribution => {
                d::record_diplomatic_incident(
                    &mut g,
                    PlayerId(1),
                    PlayerId(0),
                    PromiseKind::StopSpying,
                );
                act(
                    &r,
                    &mut g,
                    0,
                    Command::RequestPromise {
                        target: PlayerId(1),
                        kind: PromiseKind::StopSpying,
                    },
                );
                act(
                    &r,
                    &mut g,
                    1,
                    Command::RespondPromise {
                        promise: 0,
                        accept: true,
                    },
                );
                d::record_diplomatic_incident(
                    &mut g,
                    PlayerId(1),
                    PlayerId(0),
                    PromiseKind::StopSpying,
                );
            }
            CasusBelli::Ideological => {
                g.players.get_mut(PlayerId(0)).unwrap().government = "democracy".into();
                g.players.get_mut(PlayerId(0)).unwrap().government_history =
                    c6_sim::government::initial_history(
                        &g.players.get_mut(PlayerId(0)).unwrap().government,
                    );
                g.players
                    .get_mut(PlayerId(0))
                    .unwrap()
                    .last_adopted_government_by_tier = c6_sim::government::initial_tier_history(
                    &r,
                    &g.players.get_mut(PlayerId(0)).unwrap().government,
                );
                g.players.get_mut(PlayerId(1)).unwrap().government = "communism".into();
                g.players.get_mut(PlayerId(1)).unwrap().government_history =
                    c6_sim::government::initial_history(
                        &g.players.get_mut(PlayerId(1)).unwrap().government,
                    );
                g.players
                    .get_mut(PlayerId(1))
                    .unwrap()
                    .last_adopted_government_by_tier = c6_sim::government::initial_tier_history(
                    &r,
                    &g.players.get_mut(PlayerId(1)).unwrap().government,
                );
            }
            _ => unreachable!(),
        };
        assert!(d::validate(&r, &g, PlayerId(0), &c).is_ok(), "{casus:?}");
        act(&r, &mut g, 0, c);
        assert!(
            g.diplomacy
                .relation(PlayerId(0), PlayerId(1))
                .unwrap()
                .at_war
        );
    }
}
#[test]
fn alliances_gain_levels_keep_experience_and_apply_typed_benefits() {
    let (r, mut g) = fixture();
    g.diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .friendship = true;
    let t = Terms {
        alliance: Some(AllianceKind::Research),
        ..Terms::default()
    };
    deal(&r, &mut g, t.clone(), t, 30);
    let key = Diplomacy::key(PlayerId(0), PlayerId(1));
    g.systems
        .diplomacy
        .alliances
        .get_mut(&key)
        .unwrap()
        .experience = 7900;
    g.turn = 1;
    d::on_round(&r, &mut g);
    assert_eq!(
        d::alliance(&g, PlayerId(0), PlayerId(1)).unwrap().level(),
        2
    );
    assert_eq!(
        d::alliance_trade_yields(&g, PlayerId(0), PlayerId(1)).science,
        200
    );
    assert_eq!(
        d::alliance_incoming_yields(&g, PlayerId(1), PlayerId(0)).science,
        100
    );
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("writing".into());
    g.turn = 30;
    d::on_round(&r, &mut g);
    let ally = g.players.get(PlayerId(1)).unwrap();
    assert!(ally.boosted_techs.contains("writing"));
    assert_eq!(ally.research.invested("writing"), 1900);

    let a = g.systems.diplomacy.alliances.get_mut(&key).unwrap();
    a.experience = 24000;
    a.kind = AllianceKind::Military;
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(2)).at_war = true;
    g.diplomacy.relation_mut(PlayerId(1), PlayerId(2)).at_war = true;
    assert_eq!(d::alliance_combat_bonus(&g, PlayerId(0), PlayerId(2)), 5);
    assert!(d::alliance_free_promotion(&g, PlayerId(0)));
    assert!(d::alliance_shared_visibility(&g, PlayerId(0), PlayerId(1)));
}
#[test]
fn missions_are_pending_and_participant_views_exclude_other_deals() {
    use c6_sim::{espionage, trade::TradeRoute};

    let (r, mut g) = fixture();
    let r = Arc::new(r);
    act(
        &r,
        &mut g,
        0,
        Command::SendMission {
            target: PlayerId(1),
            embassy: false,
        },
    );
    assert_eq!(d::diplomatic_visibility(&g, PlayerId(0), PlayerId(1)), 0);
    let stranger = simulator_for(&r, &g, PlayerId(2));
    assert!(
        stranger
            .player_view()
            .unwrap()
            .diplomatic_offer(0)
            .is_none()
    );
    act(
        &r,
        &mut g,
        1,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert_eq!(d::diplomatic_visibility(&g, PlayerId(0), PlayerId(1)), 1);
    assert_eq!(d::diplomatic_visibility(&g, PlayerId(1), PlayerId(0)), 0);
    let stranger = simulator_for(&r, &g, PlayerId(2));
    let view = stranger.player_view().unwrap();
    assert!(view.diplomatic_missions(PlayerId(0)).next().is_none());
    assert!(view.diplomatic_missions(PlayerId(1)).next().is_none());
    let snapshot = serde_json::to_string(&g).unwrap();
    let restored: Game = serde_json::from_str(&snapshot).unwrap();
    let missions = |game| {
        let sim = simulator_for(&r, game, PlayerId(0));
        let view = sim.player_view().unwrap();
        let records: Vec<_> = view.diplomatic_missions(PlayerId(1)).collect();
        assert_eq!(records.len(), 1);
        assert_eq!(
            view.diplomatic_offer(0).unwrap().outcome,
            Some(OfferOutcome::Accepted)
        );
        serde_json::to_value(records).unwrap()
    };
    assert_eq!(missions(&g), missions(&restored));

    let observer = PlayerId(0);
    let target = PlayerId(1);
    let origin = city(&mut g, observer.0, observer.0, 200);
    let destination = city(&mut g, target.0, target.0, 201);
    let trader = g.units.insert(Unit {
        owner: observer,
        kind: "trader".into(),
        plot: PlotId(200),
        hp: 100,
        ..Unit::default()
    });
    g.players.get_mut(observer).unwrap().units.push(trader);
    g.trade_routes.insert(TradeRoute {
        owner: observer,
        origin,
        destination,
        trader,
        path: vec![PlotId(200), PlotId(201)],
        path_domains: vec![],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    });
    assert_eq!(d::diplomatic_visibility(&g, observer, target), 2);
    assert_eq!(d::diplomatic_visibility(&g, target, observer), 0);

    let friendship = Terms {
        friendship: true,
        ..Terms::default()
    };
    deal(&r, &mut g, friendship.clone(), friendship, 30);
    assert_eq!(d::diplomatic_visibility(&g, observer, target), 2);

    let spy = g.units.insert(Unit {
        owner: observer,
        kind: "spy".into(),
        hp: 100,
        ..Unit::default()
    });
    g.players.get_mut(observer).unwrap().units.push(spy);
    g.systems.espionage.spies.insert(
        spy,
        espionage::Spy {
            owner: observer,
            level: 2,
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            status: espionage::MissionState::Active {
                city: destination,
                owner: target,
                mission: espionage::Mission::ListeningPost,
                district: None,
                due: g.turn + 8,
            },
            intel: vec![],
        },
    );
    assert_eq!(d::diplomatic_visibility(&g, observer, target), 4);

    let alliance = Terms {
        alliance: Some(AllianceKind::Research),
        ..Terms::default()
    };
    deal(&r, &mut g, alliance.clone(), alliance, 30);
    let until = d::alliance(&g, observer, target).unwrap().until;
    // The agreement can be queried before the ongoing Spy mission is reconciled.
    assert_eq!(d::diplomatic_visibility(&g, observer, target), 3);
    assert_eq!(d::diplomatic_visibility(&g, target, observer), 1);
    espionage::reconcile(&r, &mut g);

    g.turn = until - 1;
    assert_eq!(d::diplomatic_visibility(&g, observer, target), 3);
    assert_eq!(d::diplomatic_visibility(&g, target, observer), 1);
    g.turn = until;
    d::on_round(&r, &mut g);
    assert_eq!(d::diplomatic_visibility(&g, observer, target), 2);
    assert_eq!(d::diplomatic_visibility(&g, target, observer), 0);
}
#[test]
fn captive_spy_can_be_exchanged_for_gold_and_favor() {
    let (r, mut g) = fixture();
    let spy = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "spy".into(),
        hp: 100,
        ..Unit::default()
    });
    g.players.get_mut(PlayerId(1)).unwrap().units.push(spy);
    g.systems.espionage.spies.insert(
        spy,
        c6_sim::espionage::Spy {
            owner: PlayerId(1),
            level: 1,
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            status: c6_sim::espionage::MissionState::Captured {
                captor: PlayerId(0),
            },
            intel: vec![],
        },
    );
    deal(
        &r,
        &mut g,
        Terms {
            prisoners: vec![spy],
            ..Terms::default()
        },
        Terms {
            gold: 1000,
            diplomatic_favor: 10,
            ..Terms::default()
        },
        30,
    );
    assert_eq!(
        g.systems.espionage.spies[&spy].status,
        c6_sim::espionage::MissionState::Home
    );
    assert_eq!(g.players.get(PlayerId(0)).unwrap().gold.cents(), 101000);
}
#[test]
fn promises_refund_refusal_and_track_breaches() {
    let (r, mut g) = fixture();
    d::record_diplomatic_incident(&mut g, PlayerId(1), PlayerId(0), PromiseKind::StopSettling);
    act(
        &r,
        &mut g,
        0,
        Command::RequestPromise {
            target: PlayerId(1),
            kind: PromiseKind::StopSettling,
        },
    );
    assert_eq!(g.players.get(PlayerId(0)).unwrap().diplomatic_favor, 70);
    act(
        &r,
        &mut g,
        1,
        Command::RespondPromise {
            promise: 0,
            accept: false,
        },
    );
    assert_eq!(g.players.get(PlayerId(0)).unwrap().diplomatic_favor, 100);
    assert_eq!(d::grievances(&g, PlayerId(0), PlayerId(1)), 25);
}

fn diplomatic_engine_fixture() -> (Ruleset, Game) {
    let (r, mut g) = fixture();
    g.turn = 1;
    for actor in [PlayerId(0), PlayerId(1)] {
        let player = g.players.get_mut(actor).unwrap();
        player.civics.insert("code_of_laws".into());
        player.civic_research.selected = None;
        player
            .policies
            .extend(["discipline", "urban_planning"].map(String::from));
    }
    (r, g)
}

#[test]
fn stock_teammates_cannot_declare_surprise_or_formal_war_on_each_other() {
    use c6_sim::{
        action_space::Availability,
        engine::{Command as EngineCommand, Error},
        systems::{SystemCommand, is_at_war},
    };

    let (rules, mut game) = diplomatic_engine_fixture();
    let rules = Arc::new(rules);
    let (actor, target) = (PlayerId(0), PlayerId(1));
    game.turn = 6;
    game.systems.diplomacy.denouncements.insert(
        d::directed_key(actor, target),
        d::Denouncement {
            by: actor,
            since: 1,
            until: 31,
        },
    );

    for (teams, blocked) in [
        ([Some(0), Some(0)], true),
        ([Some(0), Some(1)], false),
        ([Some(0), None], false),
        ([None, None], false),
    ] {
        let mut game = game.clone();
        for (player, team) in [actor, target].into_iter().zip(teams) {
            game.players.get_mut(player).unwrap().team = team;
        }
        let mut sim = Simulator::new(Arc::clone(&rules), game).unwrap();
        for (from, to) in [(actor, target), (target, actor)] {
            sim.game.active_player = from;
            for casus_belli in [CasusBelli::Surprise, CasusBelli::Formal] {
                let order = Command::DeclareWar {
                    target: to,
                    casus_belli,
                };
                let command = EngineCommand::System(SystemCommand::Diplomacy(order.clone()));
                let view = sim.player_view().unwrap();
                assert_eq!(
                    view.diplomatic_availability(&order),
                    (!blocked).then_some(Availability::Known)
                );
                assert_eq!(view.action_space().unwrap().contains(&command), !blocked);
                assert_eq!(sim.validate(from, &command).is_err(), blocked);
                if blocked {
                    assert!(matches!(
                        sim.execute(from, command),
                        Err(Error::Invalid(reason)) if reason == "cannot declare war on a teammate"
                    ));
                    assert!(!is_at_war(&sim.game, from, to));
                }
            }
        }
    }
}

#[test]
fn stock_teammates_cannot_denounce_each_other() {
    use c6_sim::{
        action_space::Availability,
        engine::{Command as EngineCommand, Error},
        systems::SystemCommand,
    };

    let (rules, mut game) = diplomatic_engine_fixture();
    let rules = Arc::new(rules);
    let (actor, target) = (PlayerId(0), PlayerId(1));
    game.players.get_mut(actor).unwrap().team = Some(0);
    for (team, blocked) in [(Some(0), true), (Some(1), false), (None, false)] {
        game.players.get_mut(target).unwrap().team = team;
        let mut sim = Simulator::new(Arc::clone(&rules), game.clone()).unwrap();
        for (from, to) in [(actor, target), (target, actor)] {
            sim.game.active_player = from;
            let order = Command::Denounce { target: to };
            let command = EngineCommand::System(SystemCommand::Diplomacy(order.clone()));
            let view = sim.player_view().unwrap();
            assert_eq!(
                view.diplomatic_availability(&order),
                (!blocked).then_some(Availability::Known)
            );
            assert_eq!(view.action_space().unwrap().contains(&command), !blocked);
            assert_eq!(sim.validate(from, &command).is_err(), blocked);
            if blocked {
                assert!(matches!(
                    sim.execute(from, command),
                    Err(Error::Invalid(reason)) if reason == "cannot denounce this player"
                ));
                assert!(sim.game.systems.diplomacy.denouncements.is_empty());
            }
        }
    }
}

#[test]
fn stock_teammates_cannot_propose_declared_friendship() {
    use c6_sim::{
        action_space::ActionFamily, engine::Command as EngineCommand, systems::SystemCommand,
    };

    let (rules, mut game) = diplomatic_engine_fixture();
    let rules = Arc::new(rules);
    let (actor, target) = (PlayerId(0), PlayerId(1));
    game.players.get_mut(actor).unwrap().team = Some(0);
    let give = Terms {
        friendship: true,
        ..Terms::default()
    };
    let order = Command::Propose {
        target,
        receive: give.clone(),
        give,
        duration: 30,
    };
    let command = EngineCommand::System(SystemCommand::Diplomacy(order.clone()));
    for (team, expected) in [(Some(0), false), (Some(1), true), (None, true)] {
        game.players.get_mut(target).unwrap().team = team;
        let sim = Simulator::new(Arc::clone(&rules), game.clone()).unwrap();
        let view = sim.player_view().unwrap();
        let families = view.diplomatic_peer_options(target);
        let deal = families
            .iter()
            .find_map(|family| match &family.choices {
                ActionFamily::NegotiatedDeal(deal) => Some(deal),
                _ => None,
            })
            .unwrap();
        assert_eq!(deal.give.friendship, expected);
        assert_eq!(deal.receive.friendship, expected);
        assert_eq!(view.diplomatic_availability(&order).is_some(), expected);
        assert_eq!(sim.validate(actor, &command).is_ok(), expected);
    }
}

#[test]
fn stock_teammate_friendship_satisfies_typed_alliance_prerequisite() {
    use c6_sim::{
        action_space::ActionFamily, engine::Command as EngineCommand, systems::SystemCommand,
    };

    let (rules, mut game) = diplomatic_engine_fixture();
    let rules = Arc::new(rules);
    let (actor, target) = (PlayerId(0), PlayerId(1));
    game.players.get_mut(actor).unwrap().team = Some(0);
    let kinds = [
        AllianceKind::Research,
        AllianceKind::Cultural,
        AllianceKind::Economic,
        AllianceKind::Religious,
        AllianceKind::Military,
    ];
    for (team, civil_service, available) in [
        (Some(0), true, true),
        (Some(0), false, false),
        (Some(1), true, false),
        (None, true, false),
    ] {
        let mut game = game.clone();
        game.players.get_mut(target).unwrap().team = team;
        if !civil_service {
            game.players
                .get_mut(actor)
                .unwrap()
                .civics
                .remove("civil_service");
        }
        let sim = Simulator::new(Arc::clone(&rules), game).unwrap();
        let view = sim.player_view().unwrap();
        assert!(view.diplomatic_alliance(target).is_none());
        let families = view.diplomatic_peer_options(target);
        let deal = families
            .iter()
            .find_map(|family| match &family.choices {
                ActionFamily::NegotiatedDeal(deal) => Some(deal),
                _ => None,
            })
            .unwrap();
        let expected = if available { kinds.as_slice() } else { &[] };
        assert_eq!(deal.give.alliances, expected);
        assert_eq!(deal.receive.alliances, expected);
        for kind in kinds {
            let give = Terms {
                alliance: Some(kind),
                ..Terms::default()
            };
            let order = Command::Propose {
                target,
                receive: give.clone(),
                give,
                duration: 30,
            };
            let command = EngineCommand::System(SystemCommand::Diplomacy(order.clone()));
            assert_eq!(view.diplomatic_availability(&order).is_some(), available);
            assert_eq!(sim.validate(actor, &command).is_ok(), available);
            if available {
                let mut sim = simulator_for(&rules, &sim.game, actor);
                sim.execute(actor, command).unwrap();
                sim.game.active_player = target;
                sim.execute(
                    target,
                    EngineCommand::System(SystemCommand::Diplomacy(Command::Respond {
                        offer: 0,
                        accept: true,
                    })),
                )
                .unwrap();
                let view = sim.player_view().unwrap();
                assert_eq!(view.diplomatic_alliance(actor).unwrap().kind, kind);
            }
        }
    }
}

fn exchange_diplomatic_missions(rules: &Ruleset, game: &mut Game, a: PlayerId, b: PlayerId) {
    for (from, target, embassy) in [(a, b, false), (b, a, true)] {
        let offer = game.systems.diplomacy.offers.len() as u32;
        act(
            rules,
            game,
            from.0,
            Command::SendMission { target, embassy },
        );
        act(
            rules,
            game,
            target.0,
            Command::Respond {
                offer,
                accept: true,
            },
        );
    }
}

#[test]
fn engine_denouncement_ends_both_missions_and_opens_a_formal_war_window() {
    use c6_sim::{
        action_space::Availability, engine::Command as EngineCommand, systems::SystemCommand,
    };

    let (r, mut g) = diplomatic_engine_fixture();
    let actor = PlayerId(0);
    let target = PlayerId(1);
    exchange_diplomatic_missions(&r, &mut g, actor, target);
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    let since = sim.game.turn;
    let denounce =
        |target| EngineCommand::System(SystemCommand::Diplomacy(Command::Denounce { target }));
    let formal = |target| {
        EngineCommand::System(SystemCommand::Diplomacy(Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Formal,
        }))
    };
    assert_eq!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&denounce(target)),
        Some(&Availability::Known)
    );
    for (from, to) in [(actor, target), (target, actor)] {
        assert_eq!(d::diplomatic_visibility(&sim.game, from, to), 1);
    }

    let report = sim.execute(actor, denounce(target)).unwrap();
    assert_eq!(report.events[0], "Diplomatic action completed");
    assert!(sim.game.systems.diplomacy.missions.is_empty());
    assert_eq!(d::grievances(&sim.game, target, actor), 25);
    assert_eq!(sim.game.systems.diplomacy.denouncements.len(), 1);
    for (from, to) in [(actor, target), (target, actor)] {
        assert_eq!(d::diplomatic_visibility(&sim.game, from, to), 0);
        sim.game.active_player = from;
        let view = sim.player_view().unwrap();
        let mut records = view.diplomatic_denouncements(to);
        let record = records.next().unwrap();
        assert!(records.next().is_none());
        assert_eq!(
            (record.by, record.since, record.until),
            (actor, since, since + 30)
        );
    }
    sim.game.active_player = PlayerId(2);
    let third_party = sim.player_view().unwrap();
    assert!(
        third_party
            .known_players()
            .all(|(peer, _)| third_party.diplomatic_denouncements(peer).next().is_none())
    );

    for (from, to) in [(actor, target), (target, actor)] {
        sim.game.active_player = from;
        for (elapsed, mature) in [(4, false), (5, true), (29, true), (30, false)] {
            sim.game.turn = since + elapsed;
            assert_eq!(sim.validate(from, &formal(to)).is_ok(), mature);
            assert_eq!(
                sim.player_view()
                    .unwrap()
                    .action_space()
                    .unwrap()
                    .contains(&formal(to)),
                mature
            );
        }
        sim.game.turn = since + 5;
        assert_eq!(sim.validate(from, &denounce(to)).is_ok(), from == target);
        assert_eq!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&denounce(to)),
            from == target
        );
    }
}

#[test]
fn denouncement_checks_expiry_before_changing_missions_or_grievances() {
    use c6_sim::{
        action_space::Availability,
        engine::{Command as EngineCommand, Error},
        systems::SystemCommand,
    };

    let (r, mut g) = diplomatic_engine_fixture();
    let actor = PlayerId(0);
    let target = PlayerId(1);
    exchange_diplomatic_missions(&r, &mut g, actor, target);
    g.turn = u32::MAX - 29;
    g.world.turn_limit = u32::MAX;
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    let command = Command::Denounce { target };
    let engine_command = EngineCommand::System(SystemCommand::Diplomacy(command.clone()));
    let snapshot = sim.snapshot_json().unwrap();
    let reason = "denouncement expiry exceeds the supported turn range";
    assert_eq!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&engine_command),
        None
    );
    assert_eq!(
        d::validate(&sim.rules, &sim.game, actor, &command).unwrap_err(),
        reason
    );
    assert_eq!(
        d::apply(&sim.rules, &mut sim.game, actor, command.clone()),
        [format!("denouncement rejected: {reason}")]
    );
    assert_eq!(
        d::apply_checked(&sim.rules, &mut sim.game, actor, command).unwrap_err(),
        reason
    );
    assert_eq!(
        sim.execute(actor, engine_command.clone()).unwrap_err(),
        Error::Invalid(reason.into())
    );
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);

    sim.game.turn -= 1;
    assert_eq!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&engine_command),
        Some(&Availability::Known)
    );
    sim.execute(actor, engine_command).unwrap();
    assert_eq!(
        sim.game.systems.diplomacy.denouncements[&d::directed_key(actor, target)].until,
        u32::MAX
    );
}

#[test]
fn promise_request_checks_expiry_before_spending_favor() {
    use c6_sim::{
        action_space::ActionFamily,
        engine::{Command as EngineCommand, Error},
        systems::SystemCommand,
    };

    let (r, mut g) = diplomatic_engine_fixture();
    g.turn = u32::MAX - 29;
    g.world.turn_limit = u32::MAX;
    let requester = PlayerId(0);
    let responder = PlayerId(1);
    let kind = PromiseKind::StopSettling;
    d::record_diplomatic_incident(&mut g, responder, requester, kind);
    let request = Command::RequestPromise {
        target: responder,
        kind,
    };
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let reason = "promise expiry exceeds the supported turn range";
    assert_eq!(
        d::apply_checked(&sim.rules, &mut sim.game, requester, request.clone()).unwrap_err(),
        reason
    );
    assert_eq!(
        d::apply(&sim.rules, &mut sim.game, requester, request.clone()),
        [format!("promise request rejected: {reason}")]
    );
    let families = sim
        .player_view()
        .unwrap()
        .diplomatic_peer_options(responder);
    assert!(!families.into_iter().any(|family| {
        matches!(family.choices, ActionFamily::Diplomacy(commands) if commands.contains(&request))
    }));
    let engine_request = EngineCommand::System(SystemCommand::Diplomacy(request));
    assert_eq!(
        sim.execute(requester, engine_request).unwrap_err(),
        Error::Invalid(reason.into())
    );
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
}

#[test]
fn promise_responses_check_actor_and_refunds_saturate() {
    use c6_sim::{engine::Command as EngineCommand, systems::SystemCommand};

    let (r, mut g) = diplomatic_engine_fixture();
    let requester = PlayerId(0);
    let responder = PlayerId(1);
    let kind = PromiseKind::StopSettling;
    d::record_diplomatic_incident(&mut g, responder, requester, kind);
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    let report = sim
        .execute(
            requester,
            EngineCommand::System(SystemCommand::Diplomacy(Command::RequestPromise {
                target: responder,
                kind,
            })),
        )
        .unwrap();
    assert_eq!(report.events[0], "Diplomatic action completed");
    let stranger = simulator_for(&sim.rules, &sim.game, PlayerId(2));
    assert!(
        stranger
            .player_view()
            .unwrap()
            .diplomatic_promise(0)
            .is_none()
    );
    let view = sim.player_view().unwrap();
    let pending = view.diplomatic_promise(0).unwrap();
    assert_eq!(
        (pending.by, pending.to, pending.source_occurrence),
        (responder, requester, 1)
    );
    assert_eq!(pending.expires, 31);
    let refusal = Command::RespondPromise {
        promise: 0,
        accept: false,
    };
    let snapshot = sim.snapshot_json().unwrap();
    assert_eq!(
        d::apply(&sim.rules, &mut sim.game, requester, refusal.clone()),
        ["promise response rejected: no pending promise request"]
    );
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);

    sim.game
        .players
        .get_mut(requester)
        .unwrap()
        .diplomatic_favor = i32::MAX - 1;
    sim.game.active_player = responder;
    sim.execute(
        responder,
        EngineCommand::System(SystemCommand::Diplomacy(refusal)),
    )
    .unwrap();
    let view = sim.player_view().unwrap();
    let refused = view.diplomatic_promise(0).unwrap();
    assert_eq!(refused.accepted, Some(false));
    assert_eq!(refused.expires, 31);
    assert_eq!(d::grievances(&sim.game, requester, responder), 25);
    assert_eq!(
        sim.game.players.get(requester).unwrap().diplomatic_favor,
        i32::MAX
    );

    d::record_diplomatic_incident(&mut sim.game, responder, requester, kind);
    act(
        &sim.rules,
        &mut sim.game,
        requester.0,
        Command::RequestPromise {
            target: responder,
            kind,
        },
    );
    sim.game
        .players
        .get_mut(requester)
        .unwrap()
        .diplomatic_favor = i32::MAX - 1;
    sim.game.turn = 31;
    d::on_round(&sim.rules, &mut sim.game);
    assert!(sim.game.systems.diplomacy.promises[1].refunded);
    assert_eq!(
        sim.game.players.get(requester).unwrap().diplomatic_favor,
        i32::MAX
    );
}

#[test]
fn military_defense_pact_is_precommitted_treaty_response() {
    let (r, mut g) = fixture();
    g.systems.diplomacy.alliances.insert(
        Diplomacy::key(PlayerId(1), PlayerId(2)),
        Alliance {
            a: PlayerId(1),
            b: PlayerId(2),
            kind: AllianceKind::Research,
            experience: 0,
            until: 30,
            boost_elapsed: 0,
        },
    );
    g.diplomacy.relation_mut(PlayerId(1), PlayerId(2)).alliance = true;
    act(
        &r,
        &mut g,
        0,
        Command::DeclareWar {
            target: PlayerId(1),
            casus_belli: CasusBelli::Surprise,
        },
    );
    assert!(c6_sim::systems::is_at_war(&g, PlayerId(0), PlayerId(2)));
    assert_eq!(d::grievances(&g, PlayerId(0), PlayerId(2)), 0);
}
#[test]
fn liberation_protectorate_and_golden_war_predicates_are_real_state() {
    for casus in [
        CasusBelli::Liberation,
        CasusBelli::Protectorate,
        CasusBelli::GoldenAge,
    ] {
        let (r, mut g) = fixture();
        act(
            &r,
            &mut g,
            0,
            Command::Denounce {
                target: PlayerId(1),
            },
        );
        g.turn = 5;
        let c = Command::DeclareWar {
            target: PlayerId(1),
            casus_belli: casus,
        };
        assert!(d::validate(&r, &g, PlayerId(0), &c).is_err());
        match casus {
            CasusBelli::Liberation => {
                g.diplomacy
                    .relation_mut(PlayerId(0), PlayerId(2))
                    .friendship = true;
                let city = city(&mut g, 1, 2, 6);
                d::record_city_capture(&mut g, PlayerId(1), city, PlayerId(2));
            }
            CasusBelli::Protectorate => {
                g.players
                    .get_mut(PlayerId(0))
                    .unwrap()
                    .envoys
                    .insert(PlayerId(3), 3);
                g.diplomacy.relation_mut(PlayerId(1), PlayerId(3)).at_war = true;
            }
            CasusBelli::GoldenAge => {
                let era = g.systems.environment.eras.get_mut(&PlayerId(0)).unwrap();
                era.age = c6_sim::environment::Age::Golden;
                era.dedications
                    .insert(c6_sim::environment::Dedication::ToArms);
            }
            _ => unreachable!(),
        }
        assert!(d::validate(&r, &g, PlayerId(0), &c).is_ok(), "{casus:?}");
    }
}
#[test]
fn joint_war_requires_one_mature_denouncement_and_both_external_commitments() {
    let (r, mut g) = fixture();
    act(
        &r,
        &mut g,
        0,
        Command::Denounce {
            target: PlayerId(2),
        },
    );
    g.turn = 5;
    let t = Terms {
        joint_wars: vec![PlayerId(2)],
        ..Terms::default()
    };
    act(
        &r,
        &mut g,
        0,
        Command::Propose {
            target: PlayerId(1),
            give: t.clone(),
            receive: t,
            duration: 30,
        },
    );
    assert!(!c6_sim::systems::is_at_war(&g, PlayerId(0), PlayerId(2)));
    act(
        &r,
        &mut g,
        1,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    for partner in [PlayerId(0), PlayerId(1)] {
        assert!(c6_sim::systems::is_at_war(&g, partner, PlayerId(2)));
    }
}
#[test]
fn reciprocal_great_work_exchange_uses_vacated_slots_atomically() {
    use c6_sim::culture::{Slot, Work, WorkKind};
    let (r, mut g) = fixture();
    let a = city(&mut g, 0, 0, 5);
    let b = city(&mut g, 1, 1, 6);
    for (owner, city) in [(PlayerId(0), a), (PlayerId(1), b)] {
        g.players.get_mut(owner).unwrap().capital = Some(city);
    }
    let slot_a = Slot {
        city: a,
        building: "palace".into(),
        index: 0,
    };
    let slot_b = Slot {
        city: b,
        building: "palace".into(),
        index: 0,
    };
    for (i, slot) in [slot_a.clone(), slot_b.clone()].into_iter().enumerate() {
        g.systems.culture.works.push(Work {
            name: format!("work{i}"),
            creator: format!("author{i}"),
            kind: WorkKind::Writing,
            era: Era::Classical,
            origin: PlayerId(i as u32),
            location: slot.into(),
        });
    }
    deal(
        &r,
        &mut g,
        Terms {
            great_works: vec![d::WorkTransfer {
                work: 0,
                destination: slot_b.clone(),
            }],
            ..Terms::default()
        },
        Terms {
            great_works: vec![d::WorkTransfer {
                work: 1,
                destination: slot_a.clone(),
            }],
            ..Terms::default()
        },
        30,
    );
    assert_eq!(g.systems.culture.works[0].location, slot_b);
    assert_eq!(g.systems.culture.works[1].location, slot_a);
}
#[test]
fn all_five_alliance_kinds_have_distinct_effects() {
    let (r, mut g) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let cs = PlayerId(3);
    let key = Diplomacy::key(a, b);
    let c = city(&mut g, 0, 0, 5);
    g.systems.diplomacy.alliances.insert(
        key,
        Alliance {
            a,
            b,
            kind: AllianceKind::Cultural,
            experience: 24000,
            until: 100,
            boost_elapsed: 0,
        },
    );
    assert!(d::alliance_no_pressure(&g, a, b));
    assert_eq!(d::alliance_trade_yields(&g, a, b).culture, 200);
    assert_eq!(
        d::alliance_culture_sharing(&g, a, b, 10000, 10000),
        (1000, 2000)
    );
    g.systems.diplomacy.alliances.get_mut(&key).unwrap().kind = AllianceKind::Economic;
    g.players.get_mut(b).unwrap().envoys.insert(cs, 3);
    assert_eq!(d::alliance_trade_yields(&g, a, b).gold, 400);
    assert_eq!(d::alliance_envoy_points(&g, a), 1);
    assert!(d::alliance_shared_suzerain(&g, a, cs));
    let own = g.world.religions.insert(Religion {
        founder: a,
        name: "first".into(),
        ..Religion::default()
    });
    let other = g.world.religions.insert(Religion {
        founder: b,
        name: "second".into(),
        ..Religion::default()
    });
    let third = g.world.religions.insert(Religion {
        founder: PlayerId(2),
        name: "third".into(),
        ..Religion::default()
    });
    g.players.get_mut(a).unwrap().religion = Some(own);
    g.players.get_mut(b).unwrap().religion = Some(other);
    g.cities
        .get_mut(c)
        .unwrap()
        .religion_followers
        .insert(other, 2);
    g.systems.diplomacy.alliances.get_mut(&key).unwrap().kind = AllianceKind::Religious;
    assert_eq!(d::alliance_trade_yields(&g, a, b).faith, 200);
    assert_eq!(d::alliance_religious_faith(&g, a), 200);
    assert_eq!(d::alliance_religious_combat_bonus(&g, a, third), 10);
    assert_eq!(d::alliance_religious_combat_bonus(&g, a, other), 0);
    g.cities
        .get_mut(c)
        .unwrap()
        .religion_followers
        .insert(own, 3);
    assert!(d::alliance_blocks_religious_pressure(&g, c, other));
    g.systems.diplomacy.alliances.get_mut(&key).unwrap().kind = AllianceKind::Research;
    g.players.get_mut(a).unwrap().research.selected = Some("writing".into());
    g.players
        .get_mut(b)
        .unwrap()
        .technologies
        .insert("writing".into());
    assert_eq!(d::alliance_science_percent(&g, a), 10);
    g.systems.diplomacy.alliances.get_mut(&key).unwrap().kind = AllianceKind::Military;
    g.diplomacy.relation_mut(a, PlayerId(2)).at_war = true;
    g.diplomacy.relation_mut(b, PlayerId(2)).at_war = true;
    assert_eq!(d::alliance_combat_bonus(&g, a, PlayerId(2)), 5);
    use c6_sim::production_rules::{
        ProductionFactKind, ProductionRuleSource, adapter::unit_production_breakdown,
    };
    let rate = unit_production_breakdown(&r, &g, c, "warrior", 100).unwrap();
    assert!(rate.contributions.iter().any(|contribution| {
        contribution.source == ProductionRuleSource::Mechanic(ProductionFactKind::AlliedCommonWar)
            && contribution.percent == 15
    }));
    assert!(d::alliance_free_promotion(&g, a));
}
#[test]
fn mission_proposals_cannot_bypass_one_pending_offer_and_withdrawal() {
    let (r, mut g) = fixture();
    let command = Command::SendMission {
        target: PlayerId(1),
        embassy: false,
    };
    act(&r, &mut g, 0, command.clone());
    assert!(d::validate(&r, &g, PlayerId(0), &command).is_err());
    act(&r, &mut g, 0, Command::Withdraw { offer: 0 });
    assert!(
        d::validate(
            &r,
            &g,
            PlayerId(1),
            &Command::Respond {
                offer: 0,
                accept: true
            }
        )
        .is_err()
    );
    assert!(d::validate(&r, &g, PlayerId(0), &command).is_ok());
    assert!(g.systems.diplomacy.missions.is_empty());
}

fn assert_offer_rejected(sim: &mut Simulator, actor: PlayerId, command: Command, reason: &str) {
    use c6_sim::{
        engine::{Command as EngineCommand, Error},
        systems::SystemCommand,
    };

    let snapshot = sim.snapshot_json().unwrap();
    assert_eq!(
        d::apply(&sim.rules, &mut sim.game, actor, command.clone()),
        [format!("diplomatic offer command rejected: {reason}")]
    );
    assert_eq!(
        d::apply_checked(&sim.rules, &mut sim.game, actor, command.clone()).unwrap_err(),
        reason
    );
    let engine_command = EngineCommand::System(SystemCommand::Diplomacy(command));
    assert_eq!(
        sim.validate(actor, &engine_command).unwrap_err(),
        Error::Invalid(reason.into())
    );
    assert_eq!(
        sim.execute(actor, engine_command).unwrap_err(),
        Error::Invalid(reason.into())
    );
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
}

#[test]
fn mission_offers_require_a_representable_response_window() {
    use c6_sim::{
        action_space::Availability, engine::Command as EngineCommand, systems::SystemCommand,
    };

    let (r, mut g) = diplomatic_engine_fixture();
    g.turn = u32::MAX - 10;
    g.world.turn_limit = u32::MAX;
    let proposer = PlayerId(0);
    let target = PlayerId(1);
    let sim = Simulator::new(Arc::new(r), g).unwrap();
    let availability = |sim: &Simulator, command: &Command| {
        sim.player_view().unwrap().diplomatic_availability(command)
    };
    for (embassy, fee) in [(false, 2_500), (true, 5_000)] {
        let command = Command::SendMission { target, embassy };
        let mut late_game = sim.game.clone();
        late_game.turn += 1;
        let mut late_sim = Simulator::new(sim.rules.clone(), late_game).unwrap();
        let reason = "diplomatic offer expiry exceeds the supported turn range";
        assert_eq!(availability(&late_sim, &command), None);
        assert_eq!(
            d::validate(&late_sim.rules, &late_sim.game, proposer, &command).unwrap_err(),
            reason
        );
        assert_offer_rejected(&mut late_sim, proposer, command.clone(), reason);

        let mut boundary_sim = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
        assert_eq!(
            availability(&boundary_sim, &command),
            Some(Availability::Known)
        );
        let engine_command = EngineCommand::System(SystemCommand::Diplomacy(command));
        boundary_sim.validate(proposer, &engine_command).unwrap();
        let report = boundary_sim.execute(proposer, engine_command).unwrap();
        assert_eq!(report.events[0], "Diplomatic action completed");
        let offer = &boundary_sim.game.systems.diplomacy.offers[0];
        assert_eq!(offer.expires, u32::MAX);
        assert_eq!(offer.give.delegation, !embassy);
        assert_eq!(offer.give.embassy, embassy);
        assert_eq!(offer.receive, Terms::default());
        assert_eq!(
            boundary_sim
                .game
                .players
                .get(proposer)
                .unwrap()
                .gold
                .cents(),
            100_000
        );
        assert!(boundary_sim.game.systems.diplomacy.missions.is_empty());

        act(
            &boundary_sim.rules,
            &mut boundary_sim.game,
            target.0,
            Command::Respond {
                offer: 0,
                accept: true,
            },
        );
        let state = &boundary_sim.game.systems.diplomacy;
        assert_eq!(state.offers[0].outcome, Some(OfferOutcome::Accepted));
        assert_eq!(state.missions.len(), 1);
        assert_eq!(
            state.missions[&d::directed_key(proposer, target)].embassy,
            embassy
        );
        assert_eq!(
            boundary_sim
                .game
                .players
                .get(proposer)
                .unwrap()
                .gold
                .cents(),
            100_000 - fee
        );
        assert_eq!(
            boundary_sim.game.players.get(target).unwrap().gold.cents(),
            100_000
        );
    }
}

#[test]
fn offer_proposals_check_bilateral_terms_and_leave_counterpart_assets_conditional() {
    use c6_sim::{
        action_space::ActionFamily, engine::Command as EngineCommand, systems::SystemCommand,
    };

    let (r, mut g) = diplomatic_engine_fixture();
    let proposer = PlayerId(0);
    let target = PlayerId(1);
    g.players.get_mut(target).unwrap().gold.set_cents(0);
    let proposal = |give| Command::Propose {
        target,
        give,
        receive: Terms {
            gold: 100,
            ..Terms::default()
        },
        duration: 10,
    };
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    assert_offer_rejected(
        &mut sim,
        proposer,
        proposal(Terms {
            friendship: true,
            ..Terms::default()
        }),
        "mutual treaty terms must match",
    );
    let command = proposal(Terms::default());
    let mut late_game = sim.game.clone();
    late_game.turn = u32::MAX - 9;
    late_game.world.turn_limit = u32::MAX;
    let mut late_sim = Simulator::new(sim.rules.clone(), late_game).unwrap();
    assert!(
        !late_sim
            .player_view()
            .unwrap()
            .diplomatic_peer_options(target)
            .iter()
            .any(|family| matches!(&family.choices, ActionFamily::NegotiatedDeal(_)))
    );
    assert_offer_rejected(
        &mut late_sim,
        proposer,
        command.clone(),
        "diplomatic offer expiry exceeds the supported turn range",
    );

    let mut standalone = sim.game.clone();
    let standalone_events = d::apply(&sim.rules, &mut standalone, proposer, command.clone());
    let engine_command = EngineCommand::System(SystemCommand::Diplomacy(command.clone()));
    sim.validate(proposer, &engine_command).unwrap();
    let report = sim.execute(proposer, engine_command).unwrap();
    assert_eq!(standalone_events, ["Diplomatic action completed"]);
    assert_eq!(report.events[0], standalone_events[0]);
    let stored = &sim.game.systems.diplomacy.offers[0];
    assert_eq!(
        serde_json::to_value(stored).unwrap(),
        serde_json::to_value(&standalone.systems.diplomacy.offers[0]).unwrap()
    );
    assert_eq!(stored.expires, 11);
    assert_eq!(stored.receive.gold, 100);
    assert_eq!(sim.game.players.get(target).unwrap().gold.cents(), 0);
    assert_offer_rejected(
        &mut sim,
        proposer,
        command,
        "an offer is already pending for this pair",
    );
}

#[test]
fn pending_offers_enforce_response_and_withdrawal_authority() {
    use c6_sim::{engine::Command as EngineCommand, systems::SystemCommand};

    let (r, mut g) = diplomatic_engine_fixture();
    let proposer = PlayerId(0);
    for target in [PlayerId(1), PlayerId(2)] {
        act(
            &r,
            &mut g,
            proposer.0,
            Command::Propose {
                target,
                give: Terms {
                    gold: 100,
                    ..Terms::default()
                },
                receive: Terms::default(),
                duration: 10,
            },
        );
    }
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    for (offer, reason) in [
        (0, "offer is not pending for this player"),
        (u32::MAX, "unknown offer"),
    ] {
        assert_offer_rejected(
            &mut sim,
            proposer,
            Command::Respond {
                offer,
                accept: false,
            },
            reason,
        );
    }

    sim.game.turn = 10;
    let withdrawal = Command::Withdraw { offer: 0 };
    let mut standalone = sim.game.clone();
    let events = d::apply(&sim.rules, &mut standalone, proposer, withdrawal.clone());
    let report = sim
        .execute(
            proposer,
            EngineCommand::System(SystemCommand::Diplomacy(withdrawal)),
        )
        .unwrap();
    assert_eq!(events, ["Diplomatic action completed"]);
    assert_eq!(report.events[0], events[0]);
    assert_eq!(
        standalone.systems.diplomacy.offers[0].outcome,
        Some(OfferOutcome::Withdrawn)
    );
    assert_eq!(
        sim.game.systems.diplomacy.offers[0].outcome,
        Some(OfferOutcome::Withdrawn)
    );

    sim.game.turn = 11;
    assert_offer_rejected(
        &mut sim,
        proposer,
        Command::Withdraw { offer: 1 },
        "no pending own offer",
    );
    d::on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.game.systems.diplomacy.offers[1].outcome,
        Some(OfferOutcome::Expired)
    );
}

#[test]
fn pending_city_disposition_cannot_be_bypassed_with_a_gift() {
    let (r, mut g) = fixture();
    let c = city(&mut g, 0, 1, 5);
    g.systems.pending_captures.insert(
        c,
        c6_sim::systems::PendingCapture {
            captor: PlayerId(0),
            previous_owner: PlayerId(1),
        },
    );
    assert!(
        d::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Propose {
                target: PlayerId(1),
                give: Terms {
                    cities: vec![c],
                    ..Terms::default()
                },
                receive: Terms::default(),
                duration: 30
            }
        )
        .is_err()
    );
}
#[test]
fn installment_affordability_includes_existing_obligations_and_expiry() {
    let (r, mut g) = fixture();
    g.turn = 1;
    stock_deal_income(&r, &mut g, PlayerId(0), 100);
    g.players.get_mut(PlayerId(0)).unwrap().gold.set_cents(3000);
    deal(
        &r,
        &mut g,
        Terms {
            gold_per_turn: 100,
            ..Terms::default()
        },
        Terms::default(),
        10,
    );
    let duplicate = Command::Propose {
        target: PlayerId(2),
        give: Terms {
            gold_per_turn: 100,
            ..Terms::default()
        },
        receive: Terms::default(),
        duration: 10,
    };
    assert!(d::validate(&r, &g, PlayerId(0), &duplicate).is_err());
    g.turn = 31;
    assert!(d::validate(&r, &g, PlayerId(0), &duplicate).is_err());
    let mut s = Simulator::new(Arc::new(r), g).unwrap();
    s.game.active_player = PlayerId(1);
    super::owner_activation::next_activation(&mut s, PlayerId(1));
    assert!(d::validate(&s.rules, &s.game, PlayerId(0), &duplicate).is_ok());
}
#[test]
fn fresh_combat_points_decay_at_the_next_owner_activation() {
    let (r, mut g) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let key = d::directed_key(a, b);
    g.diplomacy.relation_mut(a, b).at_war = true;
    d::record_combat(&r, &mut g, a, b, true, false);
    assert_eq!(g.systems.diplomacy.weariness_by_war[&key], 32);
    g.turn = 1;
    d::on_round(&r, &mut g);
    assert_eq!(g.systems.diplomacy.weariness_by_war[&key], 32);
    d::settle_war_weariness(&mut g, b);
    assert_eq!(g.systems.diplomacy.weariness_by_war[&key], 32);
    d::settle_war_weariness(&mut g, a);
    assert!(!g.systems.diplomacy.weariness_by_war.contains_key(&key));
}

#[test]
fn accepted_war_obligations_use_complete_war_lifecycle_and_preserve_peace_locks() {
    let (r, mut g) = fixture();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .resources
        .insert("silk".into(), 1);
    stock_deal_income(&r, &mut g, PlayerId(0), 300);
    deal(
        &r,
        &mut g,
        Terms {
            luxuries: [("silk".into(), 1)].into(),
            open_borders: true,
            gold_per_turn: 100,
            ..Terms::default()
        },
        Terms::default(),
        10,
    );
    assert!(g.systems.diplomacy.gold_installments[&0].registered);
    d::enact_war_obligation(&mut g, PlayerId(0), PlayerId(1)).unwrap();
    assert!(g.systems.diplomacy.gold_installments[&0].registered);
    assert!(!d::has_open_borders(&r, &g, PlayerId(0), PlayerId(1)));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().resources["silk"], 1);
    assert!(
        g.systems
            .diplomacy
            .wars
            .contains_key(&Diplomacy::key(PlayerId(0), PlayerId(1)))
    );
    assert_eq!(d::grievances(&g, PlayerId(1), PlayerId(0)), 0);
    d::peace_after_liberation(&mut g, PlayerId(0), PlayerId(1));
    assert!(d::enact_war_obligation(&mut g, PlayerId(0), PlayerId(1)).is_err());
    assert!(!c6_sim::systems::is_at_war(&g, PlayerId(0), PlayerId(1)));
}
#[test]
fn open_borders_respect_early_empire_and_directional_ownership() {
    let (r, mut g) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    g.players.get_mut(a).unwrap().civics.remove("early_empire");
    assert!(d::has_open_borders(&r, &g, a, b));
    assert!(!d::has_open_borders(&r, &g, b, a));
    let proposal = Command::Propose {
        target: b,
        give: Terms {
            open_borders: true,
            ..Terms::default()
        },
        receive: Terms::default(),
        duration: 30,
    };
    assert!(d::validate(&r, &g, a, &proposal).is_err());
    g.players
        .get_mut(a)
        .unwrap()
        .civics
        .insert("early_empire".into());
    assert!(d::validate(&r, &g, a, &proposal).is_ok());
    assert!(!d::has_open_borders(&r, &g, PlayerId(3), a));
    g.players.get_mut(a).unwrap().civics.remove("early_empire");
    assert!(d::has_open_borders(&r, &g, PlayerId(3), a));
}
#[test]
fn advanced_joint_casus_requires_only_one_qualified_partner() {
    let (r, mut g) = fixture();
    let religion = g.world.religions.insert(Religion {
        founder: PlayerId(0),
        ..Religion::default()
    });
    let enemy = g.world.religions.insert(Religion {
        founder: PlayerId(2),
        ..Religion::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().religion = Some(religion);
    g.players.get_mut(PlayerId(2)).unwrap().religion = Some(enemy);
    let c = city(&mut g, 0, 0, 5);
    d::record_conversion(&mut g, PlayerId(2), c);
    act(
        &r,
        &mut g,
        0,
        Command::Denounce {
            target: PlayerId(2),
        },
    );
    g.turn = 5;
    let t = Terms {
        joint_wars: vec![PlayerId(2)],
        joint_war_casus: [(PlayerId(2), CasusBelli::HolyWar)].into(),
        ..Terms::default()
    };
    deal(&r, &mut g, t.clone(), t, 30);
    assert_eq!(
        g.systems.diplomacy.wars[&Diplomacy::key(PlayerId(1), PlayerId(2))].casus_belli,
        CasusBelli::HolyWar
    );
    assert_eq!(d::grievances(&g, PlayerId(2), PlayerId(1)), 50);
}
#[test]
fn joining_an_ongoing_war_inherits_its_casus_without_fabricating_a_denouncement() {
    let (r, mut g) = fixture();
    act(
        &r,
        &mut g,
        0,
        Command::DeclareWar {
            target: PlayerId(2),
            casus_belli: CasusBelli::Surprise,
        },
    );
    let t = Terms {
        joint_wars: vec![PlayerId(2)],
        ..Terms::default()
    };
    deal(&r, &mut g, t.clone(), t, 30);
    assert_eq!(
        g.systems.diplomacy.wars[&Diplomacy::key(PlayerId(1), PlayerId(2))].casus_belli,
        CasusBelli::Surprise
    );
    assert!(g.systems.diplomacy.denouncements.is_empty());
}
#[test]
fn reconquest_requires_occupation_and_ignores_peaceful_city_transfers() {
    let (r, mut g) = fixture();
    let gifted = city(&mut g, 1, 0, 5);
    act(
        &r,
        &mut g,
        0,
        Command::Denounce {
            target: PlayerId(1),
        },
    );
    g.turn = 5;
    let reconquest = Command::DeclareWar {
        target: PlayerId(1),
        casus_belli: CasusBelli::Reconquest,
    };
    assert!(d::validate(&r, &g, PlayerId(0), &reconquest).is_err());
    d::record_city_capture(&mut g, PlayerId(1), gifted, PlayerId(0));
    assert!(d::validate(&r, &g, PlayerId(0), &reconquest).is_err());
    let captured = g.cities.get_mut(gifted).unwrap();
    captured.occupied = true;
    captured.owner_before_occupation = Some(PlayerId(0));
    assert!(d::validate(&r, &g, PlayerId(0), &reconquest).is_ok());
}
#[test]
fn old_capture_gossip_does_not_reveal_a_later_hidden_recapture() {
    let (r, mut g) = fixture();
    let r = Arc::new(r);
    act(
        &r,
        &mut g,
        2,
        Command::SendMission {
            target: PlayerId(0),
            embassy: false,
        },
    );
    act(
        &r,
        &mut g,
        0,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    let c = city(&mut g, 0, 1, 5);
    d::on_game_event(
        &r,
        &mut g,
        &c6_sim::engine::GameEvent::CityCaptured {
            actor: PlayerId(0),
            city: c,
            previous_owner: PlayerId(1),
        },
    );
    let assert_disclosed_capture = |game: &Game| {
        let witness = simulator_for(&r, game, PlayerId(2));
        let view = witness.player_view().unwrap();
        let reports: Vec<_> = view.conquest_reports().collect();
        assert_eq!(reports.len(), 1);
        assert_eq!((reports[0].city, reports[0].conqueror), (c, PlayerId(0)));
        let gossip: Vec<_> = view
            .diplomatic_gossip()
            .filter(|entry| matches!(entry.kind, d::GossipKind::CityCaptured { .. }))
            .collect();
        assert_eq!(gossip.len(), 1);
        assert_eq!(gossip[0].subject, PlayerId(0));
        assert!(
            serde_json::to_value(gossip[0])
                .unwrap()
                .get("recipients")
                .is_none()
        );
    };
    assert_disclosed_capture(&g);
    g.turn = 1;
    c6_sim::engine::transfer_city(&r, &mut g, c, PlayerId(1)).unwrap();
    d::on_game_event(
        &r,
        &mut g,
        &c6_sim::engine::GameEvent::CityCaptured {
            actor: PlayerId(1),
            city: c,
            previous_owner: PlayerId(0),
        },
    );
    assert_eq!(g.systems.diplomacy.conquests.len(), 2);
    assert_disclosed_capture(&g);
}
#[test]
fn pending_friendship_revalidates_a_later_denouncement() {
    let (r, mut g) = fixture();
    let terms = Terms {
        friendship: true,
        ..Terms::default()
    };
    act(
        &r,
        &mut g,
        0,
        Command::Propose {
            target: PlayerId(1),
            give: terms.clone(),
            receive: terms,
            duration: 30,
        },
    );
    act(
        &r,
        &mut g,
        1,
        Command::Denounce {
            target: PlayerId(0),
        },
    );
    let mut expected = g.clone();
    expected.systems.diplomacy.offers[0].resolved = true;
    expected.systems.diplomacy.offers[0].outcome = Some(d::OfferOutcome::Unavailable);
    d::apply_checked(
        &r,
        &mut g,
        PlayerId(1),
        Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    // Consent resolves the offer, but an unavailable basket changes no assets or other state.
    assert_eq!(
        serde_json::to_value(&expected).unwrap(),
        serde_json::to_value(&g).unwrap()
    );
}
#[test]
fn troop_promises_allow_ten_turns_to_withdraw_then_detect_stationary_violations() {
    let (r, mut g) = fixture();
    city(&mut g, 0, 0, 5);
    let unit = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "warrior".into(),
        plot: PlotId(6),
        hp: 100,
        ..Unit::default()
    });
    g.players.get_mut(PlayerId(1)).unwrap().units.push(unit);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .insert(PlotId(6));
    d::record_diplomatic_incident(&mut g, PlayerId(1), PlayerId(0), PromiseKind::MoveTroops);
    act(
        &r,
        &mut g,
        0,
        Command::RequestPromise {
            target: PlayerId(1),
            kind: PromiseKind::MoveTroops,
        },
    );
    act(
        &r,
        &mut g,
        1,
        Command::RespondPromise {
            promise: 0,
            accept: true,
        },
    );
    d::record_promise_offense(&mut g, PlayerId(1), PlayerId(0), PromiseKind::MoveTroops);
    assert!(g.systems.diplomacy.promises[0].broken.is_none());
    g.turn = 10;
    d::on_round(&r, &mut g);
    assert_eq!(g.systems.diplomacy.promises[0].broken, Some(10));
}
#[test]
fn receiving_a_denouncement_also_starts_the_formal_war_clock() {
    let (r, mut g) = fixture();
    act(
        &r,
        &mut g,
        1,
        Command::Denounce {
            target: PlayerId(0),
        },
    );
    let formal = Command::DeclareWar {
        target: PlayerId(1),
        casus_belli: CasusBelli::Formal,
    };
    g.turn = 4;
    assert!(d::validate(&r, &g, PlayerId(0), &formal).is_err());
    g.turn = 5;
    assert!(d::validate(&r, &g, PlayerId(0), &formal).is_ok());
    assert!(
        !g.systems
            .diplomacy
            .denouncements
            .contains_key(&d::directed_key(PlayerId(0), PlayerId(1)))
    );
}
#[test]
fn a_broken_promise_can_justify_formal_war_without_an_extra_denouncement() {
    let (r, mut g) = fixture();
    d::record_diplomatic_incident(&mut g, PlayerId(1), PlayerId(0), PromiseKind::StopSpying);
    act(
        &r,
        &mut g,
        0,
        Command::RequestPromise {
            target: PlayerId(1),
            kind: PromiseKind::StopSpying,
        },
    );
    act(
        &r,
        &mut g,
        1,
        Command::RespondPromise {
            promise: 0,
            accept: true,
        },
    );
    d::record_diplomatic_incident(&mut g, PlayerId(1), PlayerId(0), PromiseKind::StopSpying);
    assert!(
        d::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::DeclareWar {
                target: PlayerId(1),
                casus_belli: CasusBelli::Formal
            }
        )
        .is_ok()
    );
}
#[test]
fn stock_free_city_capture_requires_an_occupation_to_justify_reconquest() {
    let (r, mut g) = fixture();
    let free = g.players.insert(Player {
        name: "Free Cities".into(),
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Player::default()
    });
    let c = city(&mut g, 1, 0, 5);
    act(
        &r,
        &mut g,
        0,
        Command::Denounce {
            target: PlayerId(1),
        },
    );
    g.turn = 5;
    d::record_city_capture(&mut g, PlayerId(1), c, free);
    assert!(
        d::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::DeclareWar {
                target: PlayerId(1),
                casus_belli: CasusBelli::Reconquest
            }
        )
        .is_err()
    );
    assert_eq!(d::grievances(&g, PlayerId(2), PlayerId(1)), 0);
}
fn decision_fixture(rules: &Ruleset, game: &Game, actor: PlayerId) -> Simulator {
    let mut game = game.clone();
    game.active_player = actor;
    let mut sim = Simulator {
        rules: rules.clone().into(),
        game,
    };
    configuration_fixture::repair(&mut sim, actor);
    sim
}

fn diplomatic_options(
    view: &c6_sim::player_view::PlayerView<'_>,
) -> Vec<c6_sim::action_space::Family> {
    view.diplomatic_scopes()
        .flat_map(|scope| view.diplomatic_scope_options(scope))
        .collect()
}

#[test]
fn diplomatic_options_ignore_undisclosed_counterpart_assets_and_civics() {
    let (r, g) = fixture();
    let mut sim = decision_fixture(&r, &g, PlayerId(0));
    let before = sim.game.rng.clone();
    let a = diplomatic_options(&sim.player_view().unwrap());
    assert!(!a.is_empty());
    let peer = sim.game.players.get_mut(PlayerId(1)).unwrap();
    peer.gold.set_cents(1);
    peer.diplomatic_favor = 0;
    peer.resources.insert("iron".into(), 200);
    peer.civics.clear();
    let b = diplomatic_options(&sim.player_view().unwrap());
    assert_eq!(
        serde_json::to_value(a).unwrap(),
        serde_json::to_value(b).unwrap()
    );
    assert_eq!(sim.game.rng, before);
}
#[test]
fn negotiated_options_keep_own_budgets_exact_and_foreign_amounts_unknown() {
    use c6_sim::action_space::{ActionFamily, Knowledge};
    let (r, g) = fixture();
    let sim = decision_fixture(&r, &g, PlayerId(0));
    let families = sim
        .player_view()
        .unwrap()
        .diplomatic_peer_options(PlayerId(1));
    let deal = families
        .iter()
        .find_map(|f| match &f.choices {
            ActionFamily::NegotiatedDeal(d) if d.target == PlayerId(1) => Some(d),
            _ => None,
        })
        .unwrap();
    assert!(matches!(deal.give.budget, Knowledge::Known(_)));
    assert!(matches!(deal.receive.gold.maximum, Knowledge::Unknown));
    assert!(matches!(deal.receive.cities, Knowledge::Unknown));
    assert!(!deal.contains(&Command::Propose {
        target: PlayerId(1),
        give: Terms {
            gold_per_turn: 100000,
            ..Terms::default()
        },
        receive: Terms::default(),
        duration: 30
    }));
    assert!(deal.contains(&Command::Propose {
        target: PlayerId(1),
        give: Terms {
            gold: 1000,
            ..Terms::default()
        },
        receive: Terms::default(),
        duration: 30
    }));
    let mut rng = c6_sim::rng::Rng::new(13);
    for _ in 0..32 {
        let command = deal.sample(&mut rng).unwrap();
        assert!(deal.contains(&command));
        let Command::Propose { give, receive, .. } = command else {
            unreachable!()
        };
        assert_eq!(give.gold % 100, 0);
        assert_eq!(receive.gold % 100, 0);
    }
}
#[test]
fn negotiated_ranges_and_proposals_use_saved_speed() {
    use c6_sim::action_space::{ActionFamily, Availability};

    let actor = PlayerId(0);
    let peer = PlayerId(1);
    for (speed, min, max) in [
        (GameSpeed::Online, 5, 15),
        (GameSpeed::Quick, 6, 20),
        (GameSpeed::Standard, 10, 30),
        (GameSpeed::Epic, 15, 45),
        (GameSpeed::Marathon, 30, 90),
    ] {
        let (r, mut g) = fixture_at_speed(speed);
        stock_deal_income(&r, &mut g, actor, 300);
        let g = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
        let sim = decision_fixture(&r, &g, actor);
        let before = sim.snapshot_json().unwrap();
        let view = sim.player_view().unwrap();
        let families = view.diplomatic_peer_options(peer);
        let deal = families
            .iter()
            .find_map(|family| match &family.choices {
                ActionFamily::NegotiatedDeal(deal) if deal.target == peer => Some(deal),
                _ => None,
            })
            .unwrap();
        assert_eq!((deal.duration.min, deal.duration.max), (min, max));

        for terms in [
            Terms {
                friendship: true,
                ..Terms::default()
            },
            Terms {
                open_borders: true,
                ..Terms::default()
            },
        ] {
            let proposal = Command::Propose {
                target: peer,
                give: terms.clone(),
                receive: terms,
                duration: deal.duration.max,
            };
            assert!(deal.contains(&proposal));
            assert!(matches!(
                view.diplomatic_availability(&proposal),
                Some(Availability::Conditional { .. })
            ));
            assert!(d::validate(&r, &g, actor, &proposal).is_ok());
        }

        for (duration, valid) in [(min - 1, false), (min, true), (max, true), (max + 1, false)] {
            let proposal = Command::Propose {
                target: peer,
                give: Terms {
                    gold: 100,
                    ..Terms::default()
                },
                receive: Terms::default(),
                duration,
            };
            assert_eq!(deal.contains(&proposal), valid);
            assert_eq!(d::validate(&r, &g, actor, &proposal).is_ok(), valid);
        }
        for open_borders in [false, true] {
            let proposal = Command::Propose {
                target: peer,
                give: Terms {
                    gold_per_turn: 100,
                    open_borders,
                    ..Terms::default()
                },
                receive: Terms::default(),
                duration: d::GOLD_PER_TURN_DURATION,
            };
            let valid = !open_borders || max >= d::GOLD_PER_TURN_DURATION;
            assert_eq!(deal.contains(&proposal), valid);
            assert_eq!(d::validate(&r, &g, actor, &proposal).is_ok(), valid);
        }
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }
}

#[test]
fn epic_deal_gold_expires_after_30_turns_and_preserves_longer_open_borders() {
    use c6_sim::action_space::ActionFamily;

    let (r, mut g) = fixture_at_speed(GameSpeed::Epic);
    g.turn = 1;
    let sender = PlayerId(0);
    let receiver = PlayerId(1);
    let income_city = stock_deal_income(&r, &mut g, sender, 300);
    g.players.get_mut(sender).unwrap().gold.set_cents(3_000);
    let initial_receiver_gold = g.players.get(receiver).unwrap().gold.cents();
    let proposal = |gold_per_turn| Command::Propose {
        target: receiver,
        give: Terms {
            gold_per_turn,
            open_borders: true,
            ..Terms::default()
        },
        receive: Terms::default(),
        duration: 45,
    };
    let sim = decision_fixture(&r, &g, sender);
    let families = sim.player_view().unwrap().diplomatic_peer_options(receiver);
    let menu = families
        .iter()
        .find_map(|family| match &family.choices {
            ActionFamily::NegotiatedDeal(deal) if deal.target == receiver => Some(deal),
            _ => None,
        })
        .unwrap();
    assert!(!menu.contains(&proposal(101)));
    assert!(d::validate(&r, &g, sender, &proposal(101)).is_err());
    assert!(menu.contains(&proposal(100)));
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    act(&sim.rules, &mut sim.game, sender.0, proposal(100));
    assert_eq!(sim.game.systems.diplomacy.offers[0].expires, 11);
    round_trip(&mut sim);
    advance_diplomacy(&mut sim, 4);
    assert_eq!(sim.game.players.get(sender).unwrap().gold.cents(), 3_000);
    act(
        &sim.rules,
        &mut sim.game,
        receiver.0,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert_eq!(
        sim.game.systems.diplomacy.offers[0].outcome,
        Some(OfferOutcome::Accepted)
    );
    assert!(
        sim.game
            .systems
            .diplomacy
            .treaties
            .iter()
            .all(|treaty| treaty.until == 49)
    );
    for participant in [sender, receiver] {
        sim.game.active_player = participant;
        let view = sim.player_view().unwrap();
        let schedule = view.diplomatic_gold_installments(0).unwrap();
        assert_eq!(schedule.until(), 34);
        assert!(schedule.registered);
        let terms: Vec<_> = view.diplomatic_treaties(0).collect();
        assert_eq!(terms.len(), 2);
        assert!(terms.iter().all(|direction| direction.until == 49));
    }
    sim.game.active_player = PlayerId(2);
    let outsider = sim.player_view().unwrap();
    assert!(outsider.diplomatic_treaties(0).next().is_none());
    assert!(outsider.diplomatic_gold_installments(0).is_none());
    sim.game.active_player = sender;
    let mut invalid = sim.game.clone();
    invalid
        .systems
        .diplomacy
        .gold_installments
        .get_mut(&0)
        .unwrap()
        .enacted -= 1;
    assert!(Simulator::new(sim.rules.clone(), invalid).is_err());

    remove_stock_deal_income(&mut sim.game, income_city);
    while sim.game.turn < 33 {
        super::owner_activation::next_activation(&mut sim, sender);
    }
    assert_eq!(sim.game.players.get(sender).unwrap().gold.cents(), 100);
    assert!(d::has_open_borders(&sim.rules, &sim.game, sender, receiver));
    round_trip(&mut sim);
    super::owner_activation::next_activation(&mut sim, sender);
    assert_eq!(sim.game.players.get(sender).unwrap().gold.cents(), 0);
    assert!(d::has_open_borders(&sim.rules, &sim.game, sender, receiver));
    assert!(!sim.game.systems.diplomacy.gold_installments[&0].registered);
    round_trip(&mut sim);
    super::owner_activation::next_activation(&mut sim, sender);
    assert_eq!(
        sim.game.players.get(receiver).unwrap().gold.cents(),
        initial_receiver_gold + 3_000
    );
    while sim.game.turn < 44 {
        super::owner_activation::next_activation(&mut sim, sender);
    }
    assert!(!d::has_open_borders(
        &sim.rules, &sim.game, sender, receiver
    ));
    assert!(sim.game.systems.diplomacy.gold_installments.is_empty());
}

#[test]
fn unrelated_player_expires_due_gold_only_in_wholly_expired_deals() {
    for open_borders in [false, true] {
        check_unrelated_player_expiration(open_borders);
    }
}

fn check_unrelated_player_expiration(open_borders: bool) {
    let (rules, mut game) = fixture_at_speed(GameSpeed::Epic);
    game.turn = 1;
    let first = PlayerId(0);
    let payer = PlayerId(1);
    let recipient = PlayerId(2);
    let income_city = stock_deal_income(&rules, &mut game, payer, 300);
    act(
        &rules,
        &mut game,
        payer.0,
        Command::Propose {
            target: recipient,
            give: Terms {
                gold_per_turn: 100,
                open_borders,
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 45,
        },
    );
    act(
        &rules,
        &mut game,
        recipient.0,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    remove_stock_deal_income(&mut game, income_city);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    while sim.game.turn < 31 {
        super::owner_activation::next_activation(&mut sim, first);
    }
    assert_eq!(
        sim.game.systems.diplomacy.treaties.is_empty(),
        !open_borders
    );
    assert_eq!(
        sim.game
            .systems
            .diplomacy
            .gold_installments
            .contains_key(&0),
        open_borders
    );
    assert_eq!(sim.game.players.get(payer).unwrap().gold.cents(), 97_000);
    assert_eq!(
        sim.game.players.get(recipient).unwrap().gold.cents(),
        103_000
    );
    round_trip(&mut sim);
    super::owner_activation::next_activation(&mut sim, first);
    assert_eq!(
        sim.game.players.get(payer).unwrap().gold.cents(),
        if open_borders { 96_900 } else { 97_000 }
    );
    assert_eq!(
        sim.game.players.get(recipient).unwrap().gold.cents(),
        103_000
    );
    if open_borders {
        assert!(!sim.game.systems.diplomacy.gold_installments[&0].registered);
    }
}

#[test]
fn synthesized_mission_offers_scale_but_the_response_window_stays_ten_rounds() {
    for (speed, duration, embassy, fee) in [
        (GameSpeed::Online, 15, false, 2_500),
        (GameSpeed::Marathon, 90, true, 5_000),
    ] {
        let (r, mut g) = fixture_at_speed(speed);
        g.turn = 1;
        let mut sim = Simulator::new(Arc::new(r), g).unwrap();
        for target in [PlayerId(1), PlayerId(2)] {
            act(
                &sim.rules,
                &mut sim.game,
                0,
                Command::SendMission { target, embassy },
            );
        }
        assert!(
            sim.game
                .systems
                .diplomacy
                .offers
                .iter()
                .all(|offer| offer.duration == duration && offer.expires == 11)
        );
        round_trip(&mut sim);
        advance_diplomacy(&mut sim, 10);
        act(
            &sim.rules,
            &mut sim.game,
            1,
            Command::Respond {
                offer: 0,
                accept: true,
            },
        );
        assert_eq!(
            sim.game.systems.diplomacy.offers[0].outcome,
            Some(OfferOutcome::Accepted)
        );
        assert_eq!(
            sim.game.players.get(PlayerId(0)).unwrap().gold.cents(),
            100_000 - fee
        );
        let mission =
            &sim.game.systems.diplomacy.missions[&d::directed_key(PlayerId(0), PlayerId(1))];
        assert_eq!(mission.embassy, embassy);
        advance_diplomacy(&mut sim, 11);
        assert_eq!(
            sim.game.systems.diplomacy.offers[1].outcome,
            Some(OfferOutcome::Expired)
        );
    }
}

#[test]
fn carried_forward_offer_honors_its_stored_duration() {
    let (r, mut g) = fixture();
    g.turn = 1;
    let proposal = Command::Propose {
        target: PlayerId(1),
        give: Terms {
            open_borders: true,
            ..Terms::default()
        },
        receive: Terms::default(),
        duration: 30,
    };
    act(&r, &mut g, 0, proposal.clone());
    g.systems.environment.speed_percent = GameSpeed::Online.percent();
    let rules = Arc::new(r);
    let mut invalid = g.clone();
    invalid.systems.diplomacy.offers[0].duration = 31;
    assert!(Simulator::new(rules.clone(), invalid).is_err());

    let mut sim = Simulator::new(rules, g).unwrap();
    round_trip(&mut sim);
    act(
        &sim.rules,
        &mut sim.game,
        1,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert_eq!(
        sim.game.systems.diplomacy.offers[0].outcome,
        Some(OfferOutcome::Accepted)
    );
    assert!(
        sim.game
            .systems
            .diplomacy
            .treaties
            .iter()
            .all(|treaty| treaty.until == 31)
    );
    assert!(d::validate(&sim.rules, &sim.game, PlayerId(0), &proposal).is_err());
}

#[test]
fn offer_responses_have_explicit_knowledge_classification() {
    use c6_sim::action_space::{ActionFamily, Availability};
    let (r, mut g) = fixture();
    act(
        &r,
        &mut g,
        1,
        Command::Propose {
            target: PlayerId(0),
            give: Terms {
                gold: 1000,
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 30,
        },
    );
    let sim = decision_fixture(&r, &g, PlayerId(0));
    let families = sim.player_view().unwrap().diplomatic_offer_options(0);
    for (accept, known) in [(false, true), (true, false)] {
        assert!(families.iter().any(|f|matches!(&f.choices,ActionFamily::Diplomacy(commands) if commands.contains(&Command::Respond{offer:0,accept})) && matches!(f.availability,Availability::Known)==known));
    }
}
#[test]
fn known_finite_diplomacy_choices_validate() {
    use c6_sim::action_space::{ActionFamily, Availability};
    let (r, mut g) = fixture();
    city(&mut g, 0, 0, 5);
    g.players.get_mut(PlayerId(0)).unwrap().governor_titles = 2;
    g.players.get_mut(PlayerId(0)).unwrap().unassigned_envoys = 1;
    let sim = decision_fixture(&r, &g, PlayerId(0));
    let options = diplomatic_options(&sim.player_view().unwrap());
    let mut tested = 0;
    for f in options {
        if f.availability == Availability::Known
            && let ActionFamily::Diplomacy(commands) = f.choices
        {
            for c in commands {
                assert!(d::validate(&r, &g, PlayerId(0), &c).is_ok(), "{c:?}");
                tested += 1;
            }
        }
    }
    assert!(tested > 10);
}
#[test]
fn major_peace_deal_family_requires_public_war_and_nine_elapsed_quick_turns() {
    use c6_sim::action_space::ActionFamily;
    let (r, mut g) = fixture_at_speed(GameSpeed::Quick);
    let actor = PlayerId(0);
    let target = PlayerId(1);
    let peace_deal = |g: &Game| {
        decision_fixture(&r, g, actor)
            .player_view()
            .unwrap()
            .diplomatic_peer_options(target)
            .into_iter()
            .find_map(|family| match family.choices {
                ActionFamily::NegotiatedDeal(deal)
                    if deal.target == target && deal.peace_required =>
                {
                    Some(deal)
                }
                _ => None,
            })
    };
    assert!(peace_deal(&g).is_none());
    act(
        &r,
        &mut g,
        actor.0,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Surprise,
        },
    );
    g.turn = 8;
    assert!(peace_deal(&g).is_none());
    g.turn = 9;
    let deal = peace_deal(&g).unwrap();
    assert_eq!((deal.duration.min, deal.duration.max), (6, 20));
    let terms = Terms {
        peace: true,
        ..Terms::default()
    };
    let peace = Command::Propose {
        target,
        give: terms.clone(),
        receive: terms,
        duration: deal.duration.max,
    };
    assert!(deal.contains(&peace));
    act(&r, &mut g, actor.0, peace);
    act(
        &r,
        &mut g,
        target.0,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert_eq!(g.diplomacy.relation(actor, target).unwrap().peace_until, 18);
    assert!(g.systems.diplomacy.treaties.is_empty());
}

#[test]
fn city_state_make_peace_and_redeclaration_use_the_game_speed() {
    use c6_sim::{
        action_space::{ActionFamily, Availability},
        engine::Command as EngineCommand,
        systems::SystemCommand,
    };

    let actor = PlayerId(0);
    let city_state = PlayerId(3);
    let peace = Command::MakePeace { city_state };
    let declare = Command::DeclareWar {
        target: city_state,
        casus_belli: CasusBelli::Surprise,
    };
    let engine_peace = EngineCommand::System(SystemCommand::Diplomacy(peace.clone()));
    for (speed, wait) in [
        (GameSpeed::Online, 8),
        (GameSpeed::Quick, 9),
        (GameSpeed::Standard, 10),
        (GameSpeed::Epic, 15),
        (GameSpeed::Marathon, 25),
    ] {
        let (rules, mut game) = fixture_at_speed(speed);
        game.turn = 12;
        act(&rules, &mut game, actor.0, declare.clone());
        game.turn += wait - 1;
        let mut sim = decision_fixture(&rules, &game, actor);
        assert!(!sim.player_view().unwrap().allows(&engine_peace).unwrap());
        assert!(sim.execute(actor, engine_peace.clone()).is_err());

        sim.game.turn += 1;
        let view = sim.player_view().unwrap();
        assert!(view.allows(&engine_peace).unwrap());
        assert_eq!(
            view.diplomatic_availability(&peace),
            Some(Availability::Known)
        );
        let families = view.diplomatic_peer_options(city_state);
        assert!(
            families
                .iter()
                .any(|family| family.choices.contains(&engine_peace))
        );
        assert!(
            !families
                .iter()
                .any(|family| matches!(family.choices, ActionFamily::NegotiatedDeal(_)))
        );
        sim.execute(actor, engine_peace.clone()).unwrap();
        assert_eq!(sim.game.active_player, actor);
        let redeclaration_turn = 12 + 2 * wait;
        assert_eq!(
            sim.game
                .diplomacy
                .relation(actor, city_state)
                .unwrap()
                .peace_until,
            redeclaration_turn
        );
        sim.game.turn = redeclaration_turn - 1;
        assert_eq!(
            sim.player_view().unwrap().diplomatic_availability(&declare),
            None
        );
        assert!(d::validate(&rules, &sim.game, actor, &declare).is_err());
        sim.game.turn = redeclaration_turn;
        assert_eq!(
            sim.player_view().unwrap().diplomatic_availability(&declare),
            Some(Availability::Known)
        );
        assert!(d::validate(&rules, &sim.game, actor, &declare).is_ok());
    }
}

#[test]
fn city_state_make_peace_uses_current_suzerain_even_when_unknown() {
    let (rules, mut game) = fixture();
    let (actor, suzerain, city_state) = (PlayerId(0), PlayerId(1), PlayerId(3));
    let peace = Command::MakePeace { city_state };
    act(
        &rules,
        &mut game,
        actor.0,
        Command::DeclareWar {
            target: city_state,
            casus_belli: CasusBelli::Surprise,
        },
    );
    act(
        &rules,
        &mut game,
        suzerain.0,
        Command::DeclareWar {
            target: actor,
            casus_belli: CasusBelli::Surprise,
        },
    );
    game.players
        .get_mut(suzerain)
        .unwrap()
        .envoys
        .insert(city_state, 3);
    game.players.get_mut(actor).unwrap().met.remove(&suzerain);
    let key = Diplomacy::key(actor, city_state);
    assert!(!game.systems.diplomacy.aligned_wars.contains_key(&key));

    let mut sim = decision_fixture(&rules, &game, actor);
    for war in [
        Some(d::WarKind::CasusBelli),
        Some(d::WarKind::Suzerain),
        None,
    ] {
        if let Some(kind) = war {
            sim.game.systems.diplomacy.wars.get_mut(&key).unwrap().kind = kind;
        } else {
            sim.game.systems.diplomacy.wars.remove(&key);
        }
        assert_eq!(
            sim.player_view().unwrap().diplomatic_availability(&peace),
            None
        );
        assert_eq!(
            d::validate(&rules, &sim.game, actor, &peace).unwrap_err(),
            "city-state cannot conclude peace against its suzerain's war alignment"
        );
    }

    sim.game
        .players
        .get_mut(suzerain)
        .unwrap()
        .envoys
        .remove(&city_state);
    assert!(d::validate(&rules, &sim.game, actor, &peace).is_ok());
    sim.game.systems.diplomacy.wars.insert(
        key,
        d::War {
            aggressor: city_state,
            started: game.turn,
            casus_belli: CasusBelli::Surprise,
            kind: d::WarKind::Suzerain,
        },
    );
    assert!(d::validate(&rules, &sim.game, actor, &peace).is_ok());

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .met
        .remove(&city_state);
    assert_eq!(
        sim.player_view().unwrap().diplomatic_availability(&peace),
        None
    );
    assert!(d::validate(&rules, &sim.game, actor, &peace).is_err());
}

#[test]
fn stock_city_state_offers_from_older_saves_remain_answerable_and_revalidate() {
    let (rules, mut game) = fixture();
    let (actor, suzerain, city_state) = (PlayerId(0), PlayerId(1), PlayerId(3));
    act(
        &rules,
        &mut game,
        actor.0,
        Command::DeclareWar {
            target: city_state,
            casus_belli: CasusBelli::Surprise,
        },
    );
    game.turn = 10;
    let give = Terms {
        gold: 500,
        peace: true,
        ..Terms::default()
    };
    let receive = Terms {
        peace: true,
        ..Terms::default()
    };
    let proposal = Command::Propose {
        target: city_state,
        give: give.clone(),
        receive: receive.clone(),
        duration: 10,
    };
    assert!(
        d::validate(&rules, &game, actor, &proposal)
            .unwrap_err()
            .contains("Make Peace")
    );
    assert_eq!(
        decision_fixture(&rules, &game, actor)
            .player_view()
            .unwrap()
            .diplomatic_availability(&proposal),
        None
    );
    let mut blocked = game.clone();
    let legacy_offer = d::Offer {
        proposer: actor,
        target: city_state,
        give,
        receive,
        alliance_renewal: None,
        duration: 10,
        expires: 20,
        resolved: false,
        outcome: None,
    };
    game.systems.diplomacy.offers.push(legacy_offer.clone());
    let response = Command::Respond {
        offer: 0,
        accept: true,
    };
    assert!(
        decision_fixture(&rules, &game, city_state)
            .player_view()
            .unwrap()
            .diplomatic_availability(&response)
            .is_some()
    );
    blocked
        .players
        .get_mut(suzerain)
        .unwrap()
        .envoys
        .insert(city_state, 3);
    act(
        &rules,
        &mut blocked,
        suzerain.0,
        Command::DeclareWar {
            target: actor,
            casus_belli: CasusBelli::Surprise,
        },
    );
    // A live Suzerain War declaration would invalidate an existing offer.
    blocked.systems.diplomacy.offers.push(legacy_offer);
    act(&rules, &mut blocked, city_state.0, response.clone());
    assert_eq!(
        blocked.systems.diplomacy.offers[0].outcome,
        Some(OfferOutcome::Unavailable)
    );
    assert!(c6_sim::systems::is_at_war(&blocked, actor, city_state));
    assert_eq!(blocked.players.get(actor).unwrap().gold.cents(), 100_000);

    act(&rules, &mut game, city_state.0, response);
    assert_eq!(
        game.systems.diplomacy.offers[0].outcome,
        Some(OfferOutcome::Accepted)
    );
    assert!(!c6_sim::systems::is_at_war(&game, actor, city_state));
    assert_eq!(game.players.get(actor).unwrap().gold.cents(), 99_500);
    assert_eq!(game.players.get(city_state).unwrap().gold.cents(), 100_500);
}

#[test]
fn city_state_make_peace_clears_raw_occupation_and_checks_following_city_states() {
    let (rules, mut game) = fixture();
    let (actor, city_state) = (PlayerId(0), PlayerId(3));
    act(
        &rules,
        &mut game,
        actor.0,
        Command::DeclareWar {
            target: city_state,
            casus_belli: CasusBelli::Surprise,
        },
    );
    game.turn = 10;
    // Adding the followers after the declaration lets us seed a recent
    // independent war and a peaceful pair alongside the Suzerain War.
    let add_city_state = |game: &mut Game| {
        let follower = game.players.insert(Player {
            kind: PlayerKind::CityState,
            alive: true,
            ..Player::default()
        });
        game.players
            .get_mut(actor)
            .unwrap()
            .envoys
            .insert(follower, 3);
        follower
    };
    let follower = add_city_state(&mut game);
    let recent = add_city_state(&mut game);
    let peaceful = add_city_state(&mut game);
    for (other, kind) in [
        (follower, d::WarKind::Suzerain),
        (recent, d::WarKind::CasusBelli),
    ] {
        game.diplomacy.relation_mut(city_state, other).at_war = true;
        game.systems.diplomacy.wars.insert(
            Diplomacy::key(city_state, other),
            d::War {
                aggressor: other,
                started: game.turn,
                casus_belli: CasusBelli::Surprise,
                kind,
            },
        );
    }
    let city_a = city(&mut game, actor.0, city_state.0, 5);
    let city_b = game.players.get(city_state).unwrap().cities[0];
    for (id, occupier, victim) in [(city_a, actor, city_state), (city_b, city_state, actor)] {
        game.cities.get_mut(id).unwrap().occupied = true;
        game.systems.diplomacy.occupations.insert(
            id,
            d::Occupation {
                occupier,
                victim,
                grievances: 0,
            },
        );
    }
    let flags = [
        d::directed_key(actor, city_state),
        d::directed_key(city_state, actor),
    ]
    .into();
    game.systems.diplomacy.grievance_occupations = Some(flags);
    let previous_flags = game.systems.diplomacy.grievance_occupations.clone();
    act(
        &rules,
        &mut game,
        actor.0,
        Command::MakePeace { city_state },
    );
    for id in [city_a, city_b] {
        assert!(!game.cities.get(id).unwrap().occupied);
        assert!(!game.systems.diplomacy.occupations.contains_key(&id));
    }
    assert_eq!(game.systems.diplomacy.grievance_occupations, previous_flags);
    assert!(!c6_sim::systems::is_at_war(&game, city_state, follower));
    assert!(c6_sim::systems::is_at_war(&game, city_state, recent));
    assert!(game.diplomacy.relation(city_state, peaceful).is_none());
}

#[path = "support/government.rs"]
mod government_fixture;
#[test]
fn stock_installment_receipts_are_suspended_during_the_recipients_anarchy() {
    let (r, mut g) = fixture();
    g.turn = 1;
    government_fixture::enter(&r, &mut g, PlayerId(1));
    let income_city = stock_deal_income(&r, &mut g, PlayerId(0), 300);
    let before_a = g.players.get(PlayerId(0)).unwrap().gold.cents();
    let before_b = g.players.get(PlayerId(1)).unwrap().gold.cents();
    deal(
        &r,
        &mut g,
        Terms {
            gold: 1000,
            gold_per_turn: 100,
            ..Default::default()
        },
        Terms::default(),
        10,
    );
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().gold.cents(),
        before_a - 1000
    );
    assert_eq!(
        g.players.get(PlayerId(1)).unwrap().gold.cents(),
        before_b + 1000
    );
    remove_stock_deal_income(&mut g, income_city);
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    super::owner_activation::next_activation(&mut sim, PlayerId(0));
    assert_eq!(
        sim.game.players.get(PlayerId(0)).unwrap().gold.cents(),
        before_a - 1100
    );
    assert_eq!(
        sim.game.players.get(PlayerId(1)).unwrap().gold.cents(),
        before_b + 1000
    );
    assert!(sim.game.players.get(PlayerId(1)).unwrap().in_anarchy());
}

fn stock_deal_income(rules: &Ruleset, game: &mut Game, owner: PlayerId, gold: i32) -> CityId {
    use c6_sim::{
        modifier::{Condition, Effect, Modifier, Target},
        yields::Yields,
    };
    let settler = game.players.get(owner).unwrap().units[0];
    let plot = game.units.get(settler).unwrap().plot;
    let id = city(game, owner.0, owner.0, plot.0);
    let district = game.districts.insert(District {
        city: id,
        kind: DistrictKind::CityCenter,
        plot,
        ..District::default()
    });
    c6_sim::fortifications::initialize_district(rules, game, district);
    let river = game.board.get(plot).unwrap().river;
    *game.board.get_mut(plot).unwrap() = Plot {
        city: Some(id),
        district: Some(district),
        owner: Some(owner),
        terrain: Terrain::Grassland,
        river,
        ..Plot::default()
    };
    let city = game.cities.get_mut(id).unwrap();
    city.population = 1;
    city.districts.push(district);
    city.modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::FlatYields(Yields {
            gold,
            ..Yields::ZERO
        }),
    });
    id
}

fn remove_stock_deal_income(game: &mut Game, source: CityId) {
    let city = game.cities.remove(source).unwrap();
    game.districts.remove(city.districts[0]);
    let tile = game.board.get_mut(city.plot).unwrap();
    tile.city = None;
    tile.district = None;
    tile.owner = None;
    game.players
        .get_mut(city.owner)
        .unwrap()
        .cities
        .retain(|&id| id != source);
}

#[test]
fn stock_whole_gold_deal_preserves_both_treasury_remainders() {
    let (rules, mut game) = fixture();
    let payer = PlayerId(0);
    let recipient = PlayerId(1);
    game.players.get_mut(payer).unwrap().gold = Treasury::from_stock_q8(256 + 3);
    game.players.get_mut(recipient).unwrap().gold = Treasury::from_stock_q8(1);
    deal(
        &rules,
        &mut game,
        Terms {
            gold: 100,
            ..Terms::default()
        },
        Terms::default(),
        30,
    );
    assert_eq!(
        game.players.get(payer).unwrap().gold,
        Treasury::from_stock_q8(3)
    );
    assert_eq!(
        game.players.get(recipient).unwrap().gold,
        Treasury::from_stock_q8(256 + 1)
    );
}

#[test]
fn stock_whole_gold_deal_credits_signed_treasury_and_saturates_at_q8_limit() {
    use c6_sim::{Command as EngineCommand, systems::SystemCommand};

    let (recipient, sender) = (PlayerId(0), PlayerId(1));
    for (opening_q8, closing_q8) in [(-1, 255), (i32::MAX - 1, i32::MAX)] {
        let (rules, mut game) = fixture();
        game.players.get_mut(sender).unwrap().gold = Treasury::from_stock_q8(256 + 3);
        game.players.get_mut(recipient).unwrap().gold = Treasury::from_stock_q8(opening_q8);
        let proposal = Command::Propose {
            target: sender,
            give: Terms::default(),
            receive: Terms {
                gold: 100,
                ..Terms::default()
            },
            duration: 30,
        };
        let sim = decision_fixture(&rules, &game, recipient);
        let view = sim.player_view().unwrap();
        let command = EngineCommand::System(SystemCommand::Diplomacy(proposal.clone()));
        assert!(view.allows(&command).unwrap());
        assert!(view.action_space().unwrap().contains(&command));
        act(&rules, &mut game, recipient.0, proposal);
        act(
            &rules,
            &mut game,
            sender.0,
            Command::Respond {
                offer: 0,
                accept: true,
            },
        );
        assert_eq!(
            game.systems.diplomacy.offers[0].outcome,
            Some(OfferOutcome::Accepted)
        );
        assert_eq!(
            game.players.get(sender).unwrap().gold,
            Treasury::from_stock_q8(3)
        );
        assert_eq!(
            game.players.get(recipient).unwrap().gold,
            Treasury::from_stock_q8(closing_q8)
        );
    }
}

#[test]
fn stock_whole_gold_deal_revalidates_sender_floor_before_transferring_assets() {
    let (rules, mut game) = fixture();
    let (sender, recipient) = (PlayerId(0), PlayerId(1));
    let proposal = Command::Propose {
        target: recipient,
        give: Terms {
            gold: 200,
            diplomatic_favor: 5,
            ..Terms::default()
        },
        receive: Terms::default(),
        duration: 30,
    };
    game.players.get_mut(sender).unwrap().gold = Treasury::from_stock_q8(2 * 256 - 1);
    assert!(d::validate(&rules, &game, sender, &proposal).is_err());
    game.players.get_mut(sender).unwrap().gold = Treasury::from_stock_q8(2 * 256);
    act(&rules, &mut game, sender.0, proposal);

    game.players.get_mut(sender).unwrap().gold = Treasury::from_stock_q8(2 * 256 - 1);
    let mut expected = game.clone();
    expected.systems.diplomacy.offers[0].resolved = true;
    expected.systems.diplomacy.offers[0].outcome = Some(OfferOutcome::Unavailable);
    act(
        &rules,
        &mut game,
        recipient.0,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert_eq!(
        serde_json::to_value(game).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
}

#[test]
fn stock_city_gold_combines_native_modifiers_before_forecast_and_tax() {
    use c6_sim::{
        modifier::{Condition, Effect, Modifier, Target},
        setup::{DifficultySettings, GameDifficulty},
        yields::Yields,
    };
    let (rules, mut game) = fixture();
    game.turn = 1;
    let actor = PlayerId(0);
    let city = stock_deal_income(&rules, &mut game, actor, 350);
    let amenities = c6_sim::query::amenities(&rules, &game, city);
    game.cities.get_mut(city).unwrap().amenities_bonus -= amenities;
    let base_cents = c6_sim::query::city_yields(&rules, &game, city).gold;
    assert!(base_cents > 0 && base_cents % 25 == 0, "{base_cents}");
    game.world.difficulty = Some(DifficultySettings {
        level: GameDifficulty::Prince,
        human_player: PlayerId(1),
    });
    let state = game.cities.get_mut(city).unwrap();
    state.set_loyalty_units(50 * City::LOYALTY_SCALE + City::LOYALTY_SCALE / 2);
    state.modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::YieldPercent(Yields {
            gold: 15,
            ..Yields::ZERO
        }),
    });
    game.players.get_mut(actor).unwrap().gold.set_cents(0);

    // +20 from Prince, +15 from the city modifier and -50 from Loyalty.
    let base_q8 = base_cents * 256 / 100;
    let expected_q8 = base_q8 + base_q8 * -15 / 100;
    let expected_cents = expected_q8 * 100 / 256;
    assert_eq!(
        c6_sim::query::city_yields(&rules, &game, city).gold,
        expected_cents
    );
    let projected = decision_fixture(&rules, &game, actor);
    assert_eq!(
        projected
            .player_view()
            .unwrap()
            .diplomatic_terms_budget()
            .gold_per_turn_limit,
        Some(expected_q8 / 256 * 100)
    );

    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    super::owner_activation::next_activation(&mut sim, actor);
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold,
        Treasury::from_stock_q8(expected_q8)
    );
}

#[test]
fn stock_anarchy_suppresses_treasury_gross_and_keeps_city_siphon_deductions() {
    let (rules, mut game) = fixture();
    game.turn = 1;
    let actor = PlayerId(0);
    let city = stock_deal_income(&rules, &mut game, actor, 425);
    let whole_gold = c6_sim::query::city_yields(&rules, &game, city).gold / 100;
    assert!(whole_gold > 0);

    let opening_raw = 20 * 256 + 1;
    government_fixture::enter(&rules, &mut game, actor);
    game.players.get_mut(actor).unwrap().gold = Treasury::from_stock_q8(opening_raw);
    let mut espionage = serde_json::to_value(&game.systems.espionage).unwrap();
    espionage["siphon_debt"] = serde_json::json!({
        (city.0.to_string()): { "owner": actor, "gold": 30 },
    });
    game.systems.espionage = serde_json::from_value(espionage).unwrap();

    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    super::owner_activation::next_activation(&mut sim, actor);
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold,
        Treasury::from_stock_q8(opening_raw - whole_gold * 256)
    );
}

#[test]
fn stock_gold_per_turn_uses_current_income_and_pays_the_recipient_through_bankruptcy() {
    let (rules, mut game) = fixture();
    game.turn = 1;
    let payer = PlayerId(0);
    let recipient = PlayerId(1);
    game.world.difficulty = Some(c6_sim::setup::DifficultySettings {
        level: c6_sim::setup::GameDifficulty::Deity,
        human_player: payer,
    });
    let city = stock_deal_income(&rules, &mut game, payer, 500);
    game.players.get_mut(payer).unwrap().gold.set_cents(0);
    let rules = Arc::new(rules);
    let view = decision_fixture(&rules, &game, payer);
    let budget = view.player_view().unwrap().diplomatic_terms_budget();
    let limit = budget.gold_per_turn_limit.unwrap();
    assert!(limit >= 300);
    let proposal = |gold_per_turn| Command::Propose {
        target: recipient,
        give: Terms {
            gold_per_turn,
            ..Terms::default()
        },
        receive: Terms::default(),
        duration: 30,
    };
    for (amount, valid) in [(limit, true), (limit - 1, false), (limit + 100, false)] {
        assert_eq!(
            d::validate(&rules, &game, payer, &proposal(amount)).is_ok(),
            valid
        );
    }
    act(&rules, &mut game, payer.0, proposal(limit));
    act(
        &rules,
        &mut game,
        recipient.0,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert_eq!(
        game.systems.diplomacy.offers[0].outcome,
        Some(OfferOutcome::Accepted)
    );
    assert_eq!(game.players.get(payer).unwrap().gold.cents(), 0);
    assert_eq!(game.players.get(recipient).unwrap().gold.cents(), 100_000);
    game.cities.get_mut(city).unwrap().modifiers.clear();

    let mut sim = Simulator::new(rules, game).unwrap();
    round_trip(&mut sim);
    super::owner_activation::next_activation(&mut sim, payer);
    assert_eq!(sim.game.players.get(payer).unwrap().gold.cents(), 0);
    assert!(sim.game.systems.bankruptcy.last_shortfall[&payer] > 0);
    assert_eq!(
        sim.game.players.get(recipient).unwrap().gold.cents(),
        100_000 + limit
    );
    assert!(sim.game.systems.diplomacy.gold_installments[&0].registered);
}

#[test]
fn stock_gold_per_turn_checks_registered_installments_in_the_next_offer() {
    let (rules, mut game) = fixture();
    game.turn = 1;
    let payer = PlayerId(0);
    let recipient = PlayerId(1);
    stock_deal_income(&rules, &mut game, payer, 500);
    let rules = Arc::new(rules);
    let budget = |game: &Game| {
        let view = decision_fixture(&rules, game, payer);
        view.player_view().unwrap().diplomatic_terms_budget()
    };
    let limit = budget(&game).gold_per_turn_limit.unwrap();
    deal(
        &rules,
        &mut game,
        Terms {
            gold_per_turn: limit,
            ..Terms::default()
        },
        Terms::default(),
        30,
    );
    assert_eq!(budget(&game).gold_per_turn_limit, Some(0));
    game.turn = 31;
    assert_eq!(budget(&game).gold_per_turn_limit, Some(0));
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    sim.game.active_player = recipient;
    super::owner_activation::next_activation(&mut sim, recipient);
    assert!(sim.game.systems.diplomacy.gold_installments.is_empty());
    assert!(budget(&sim.game).gold_per_turn_limit.unwrap() > 0);
}

#[test]
fn stock_luxury_export_persists_when_source_is_lost_and_war_waits_for_cleanup() {
    use c6_sim::resources::{luxury_availability, luxury_export_capacity};

    let (rules, mut game) = fixture();
    game.turn = 1;
    let exporter = PlayerId(0);
    let importer = PlayerId(1);
    let income_city = stock_deal_income(&rules, &mut game, exporter, 300);
    game.players
        .get_mut(exporter)
        .unwrap()
        .resources
        .insert("silk".into(), 1);
    deal(
        &rules,
        &mut game,
        Terms {
            gold_per_turn: 100,
            luxuries: [("silk".into(), 1)].into(),
            ..Terms::default()
        },
        Terms::default(),
        30,
    );
    remove_stock_deal_income(&mut game, income_city);
    game.players
        .get_mut(exporter)
        .unwrap()
        .resources
        .remove("silk");
    assert!(d::reconcile_luxury_leases(&rules, &mut game).is_empty());
    assert_eq!(luxury_availability(&rules, &game, importer)["silk"], 1);
    assert_eq!(luxury_export_capacity(&rules, &game, exporter)["silk"], 0);
    d::enact_war_obligation(&mut game, exporter, importer).unwrap();
    assert_eq!(game.players.get(importer).unwrap().gold.cents(), 100_000);
    assert_eq!(luxury_availability(&rules, &game, importer)["silk"], 1);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    round_trip(&mut sim);
    super::owner_activation::next_activation(&mut sim, exporter);
    assert_eq!(
        sim.game.players.get(importer).unwrap().gold.cents(),
        100_100
    );
    assert_eq!(
        sim.game.players.get(exporter).unwrap().gold.cents(),
        100_000
    );
    assert!(sim.game.systems.diplomacy.treaties.is_empty());
    assert!(!luxury_availability(&sim.rules, &sim.game, importer).contains_key("silk"));
    assert!(!luxury_export_capacity(&sim.rules, &sim.game, exporter).contains_key("silk"));
}

#[test]
fn stock_ongoing_deal_survives_elimination_and_expires_at_a_third_partys_checkpoint() {
    use c6_sim::resources::luxury_availability;

    let (rules, mut game) = fixture();
    game.turn = 1;
    let outsider = PlayerId(0);
    let payer = PlayerId(1);
    let recipient = PlayerId(2);
    let income_city = stock_deal_income(&rules, &mut game, payer, 300);
    game.players
        .get_mut(payer)
        .unwrap()
        .resources
        .insert("silk".into(), 1);
    act(
        &rules,
        &mut game,
        payer.0,
        Command::Propose {
            target: recipient,
            give: Terms {
                gold_per_turn: 200,
                luxuries: [("silk".into(), 1)].into(),
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 10,
        },
    );
    act(
        &rules,
        &mut game,
        recipient.0,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    // Remove the fixture income source so disbanding the last unit defeats the payer.
    remove_stock_deal_income(&mut game, income_city);
    let player = game.players.get_mut(payer).unwrap();
    player.resources.remove("silk");
    game.active_player = payer;
    d::enact_war_obligation(&mut game, payer, recipient).unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    configuration_fixture::repair(&mut sim, payer);
    for unit in sim.game.players.get(payer).unwrap().units.clone() {
        sim.execute(payer, c6_sim::Command::DisbandUnit { unit })
            .unwrap();
    }
    assert!(!sim.game.players.get(payer).unwrap().alive);
    assert!(!c6_sim::systems::is_at_war(&sim.game, payer, recipient));
    assert_eq!(
        sim.game.players.get(recipient).unwrap().gold.cents(),
        100_200
    );
    assert_eq!(
        luxury_availability(&sim.rules, &sim.game, recipient)["silk"],
        1
    );
    sim.game.active_player = outsider;
    sim.game.turn = 29;
    super::owner_activation::next_activation(&mut sim, outsider);
    assert_eq!(sim.game.turn, 30);
    assert_eq!(
        sim.game.players.get(recipient).unwrap().gold.cents(),
        100_400
    );
    assert_eq!(sim.game.players.get(payer).unwrap().gold.cents(), 100_000);
    assert_eq!(
        luxury_availability(&sim.rules, &sim.game, recipient)["silk"],
        1
    );
    super::owner_activation::next_activation(&mut sim, outsider);
    assert_eq!(sim.game.turn, 31);
    assert_eq!(
        sim.game.players.get(recipient).unwrap().gold.cents(),
        100_600
    );
    assert!(sim.game.systems.diplomacy.treaties.is_empty());
    assert!(!luxury_availability(&sim.rules, &sim.game, recipient).contains_key("silk"));
    super::owner_activation::next_activation(&mut sim, outsider);
    assert_eq!(
        sim.game.players.get(recipient).unwrap().gold.cents(),
        100_600
    );
}

#[test]
fn quick_open_borders_expire_before_the_same_deals_luxury() {
    use c6_sim::resources::luxury_availability;

    let (rules, mut game) = fixture_at_speed(GameSpeed::Quick);
    game.turn = 1;
    let giver = PlayerId(0);
    let receiver = PlayerId(1);
    for actor in [giver, receiver] {
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("early_empire".into());
    }
    game.players
        .get_mut(giver)
        .unwrap()
        .resources
        .insert("silk".into(), 1);
    deal(
        &rules,
        &mut game,
        Terms {
            open_borders: true,
            luxuries: [("silk".into(), 1)].into(),
            ..Terms::default()
        },
        Terms::default(),
        20,
    );
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    sim.game.turn = 25;
    assert!(d::has_open_borders(&sim.rules, &sim.game, giver, receiver));
    super::owner_activation::next_activation(&mut sim, giver);
    assert_eq!(sim.game.turn, 26);
    assert!(!d::has_open_borders(&sim.rules, &sim.game, giver, receiver));
    assert_eq!(
        luxury_availability(&sim.rules, &sim.game, receiver)["silk"],
        1
    );
    round_trip(&mut sim);
    sim.game.turn = 30;
    super::owner_activation::next_activation(&mut sim, giver);
    assert!(!luxury_availability(&sim.rules, &sim.game, receiver).contains_key("silk"));
    assert!(sim.game.systems.diplomacy.treaties.is_empty());
}

#[test]
fn successful_stock_enactment_sweeps_an_expired_luxury_deal() {
    use c6_sim::resources::luxury_availability;

    let (rules, mut game) = fixture();
    game.turn = 1;
    let giver = PlayerId(0);
    let receiver = PlayerId(1);
    let outsider = PlayerId(2);
    game.players
        .get_mut(giver)
        .unwrap()
        .resources
        .insert("silk".into(), 1);
    deal(
        &rules,
        &mut game,
        Terms {
            luxuries: [("silk".into(), 1)].into(),
            ..Terms::default()
        },
        Terms::default(),
        10,
    );
    game.turn = 31;
    // Old saves have an accepted offer and both treaty baskets but no luxury registration.
    game.systems.diplomacy.gold_installments.clear();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    round_trip(&mut sim);
    assert_eq!(
        luxury_availability(&sim.rules, &sim.game, receiver)["silk"],
        1
    );
    act(
        &sim.rules,
        &mut sim.game,
        outsider.0,
        Command::Propose {
            target: receiver,
            give: Terms {
                gold: 100,
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 30,
        },
    );
    act(
        &sim.rules,
        &mut sim.game,
        receiver.0,
        Command::Respond {
            offer: 1,
            accept: true,
        },
    );
    assert_eq!(
        sim.game.players.get(receiver).unwrap().gold.cents(),
        100_100
    );
    assert!(sim.game.systems.diplomacy.treaties.is_empty());
    assert!(!luxury_availability(&sim.rules, &sim.game, receiver).contains_key("silk"));
}
