//! Public-rule regressions for the approximate simulator, not native parity.
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, Simulator,
    content::stock_ruleset,
    diplomacy::{self as d, AllianceKind, CasusBelli, Terms},
    engine::GameEvent,
    ids::*,
    model::*,
    research::{self, ResearchKind},
    research_boosts::{self as boosts, Historical},
    rock_bands,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;
const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const C: PlayerId = PlayerId(2);
fn fixture() -> Simulator {
    fixture_with_city_states(0)
}
fn fixture_with_city_states(city_states: u32) -> Simulator {
    let rules = Arc::new(stock_ruleset());
    let mut game = new_game(
        &rules,
        GameConfig {
            seed: 37,
            width: 24,
            height: 16,
            major_players: 3,
            city_states,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, p) in game.players.iter_mut() {
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        p.leader = Some(LeaderKind::Trajan);
        p.met.extend([A, B, C]);
        p.diplomatic_favor = 100;
    }
    Simulator::new(rules, game).unwrap()
}
fn act(s: &mut Simulator, who: PlayerId, cmd: d::Command) {
    d::apply_checked(&s.rules, &mut s.game, who, cmd).unwrap();
}
fn has(s: &Simulator, who: PlayerId, key: ResearchKey) -> bool {
    boosts::eligible(&s.rules, &s.game, who)
        .iter()
        .any(|b| b.key == key)
}
fn count(s: &Simulator, who: PlayerId, event: Historical) -> u32 {
    s.game
        .systems
        .research_boosts
        .players
        .get(&who)
        .and_then(|h| h.counters.get(&event))
        .copied()
        .unwrap_or(0)
}
fn propose(s: &mut Simulator, terms: Terms) -> u32 {
    let offer = s.game.systems.diplomacy.offers.len() as u32;
    act(
        s,
        A,
        d::Command::Propose {
            target: B,
            give: terms.clone(),
            receive: terms,
            duration: 30,
        },
    );
    offer
}
fn alliance(s: &mut Simulator, kind: AllianceKind) {
    for who in [A, B] {
        s.game
            .players
            .get_mut(who)
            .unwrap()
            .civics
            .insert(CivicId::CivilService);
    }
    let friendship = propose(
        s,
        Terms {
            friendship: true,
            ..Default::default()
        },
    );
    act(
        s,
        B,
        d::Command::Respond {
            offer: friendship,
            accept: true,
        },
    );
    let offer = propose(
        s,
        Terms {
            alliance: Some(kind),
            ..Default::default()
        },
    );
    assert!(!has(s, A, ResearchKey::Technology(TechnologyId::Chemistry)));
    act(
        s,
        B,
        d::Command::Respond {
            offer,
            accept: true,
        },
    );
}
fn replay(s: &Simulator) -> Simulator {
    Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap()
}
#[test]
fn chemistry_consumes_real_level_advance_of_any_alliance_for_both_partners() {
    for kind in [AllianceKind::Research, AllianceKind::Cultural] {
        let mut s = fixture();
        alliance(&mut s, kind);
        assert!(!has(
            &s,
            A,
            ResearchKey::Technology(TechnologyId::Chemistry)
        ));
        let key = Diplomacy::key(A, B);
        s.game
            .systems
            .diplomacy
            .alliances
            .get_mut(&key)
            .unwrap()
            .experience = 7900;
        let before_rng = serde_json::to_string(&s.game.rng).unwrap();
        s.game.turn += 1;
        d::on_round(&s.rules, &mut s.game);
        assert_eq!(serde_json::to_string(&s.game.rng).unwrap(), before_rng);
        for who in [A, B] {
            assert_eq!(count(&s, who, Historical::AllianceLevelTwo), 1);
            assert!(has(
                &s,
                who,
                ResearchKey::Technology(TechnologyId::Chemistry)
            ));
        }
        assert!(!has(
            &s,
            C,
            ResearchKey::Technology(TechnologyId::Chemistry)
        ));
        let mut r = replay(&s);
        for run in [&mut s, &mut r] {
            run.game.turn += 1;
            d::on_round(&run.rules, &mut run.game);
            assert_eq!(count(run, A, Historical::AllianceLevelTwo), 1);
            // Historical achievement remains after expiry; it is not inferred
            // from whichever alliance currently occupies the pair's record.
            run.game
                .systems
                .diplomacy
                .alliances
                .get_mut(&key)
                .unwrap()
                .until = run.game.turn;
            for who in [A, B] {
                boosts::apply(&run.rules, &mut run.game, who);
                assert!(
                    run.game
                        .players
                        .get(who)
                        .unwrap()
                        .boosted_techs
                        .contains(&TechnologyId::Chemistry)
                );
                assert!(!has(
                    run,
                    who,
                    ResearchKey::Technology(TechnologyId::Chemistry)
                ));
            }
        }
        assert_eq!(s.snapshot_json().unwrap(), r.snapshot_json().unwrap());
    }
}
#[test]
fn an_expired_level_one_does_not_award_chemistry() {
    let mut s = fixture();
    alliance(&mut s, AllianceKind::Economic);
    s.game
        .systems
        .diplomacy
        .alliances
        .get_mut(&Diplomacy::key(A, B))
        .unwrap()
        .until = s.game.turn;
    d::on_round(&s.rules, &mut s.game);
    assert!(!has(
        &s,
        A,
        ResearchKey::Technology(TechnologyId::Chemistry)
    ));
    assert_eq!(count(&s, A, Historical::AllianceLevelTwo), 0);
}
fn denounce(s: &mut Simulator) {
    act(s, A, d::Command::Denounce { target: B });
    s.game.turn += 5;
}
#[test]
fn nationalism_uses_selected_casus_not_cyrus_penalty_or_defensive_participation() {
    for casus in [
        CasusBelli::Surprise,
        CasusBelli::Formal,
        CasusBelli::Retribution,
    ] {
        let mut s = fixture();
        s.game.players.get_mut(A).unwrap().civilization =
            Some(PlayerCivilization::Major(CivilizationKind::Persia));
        s.game.players.get_mut(A).unwrap().leader = Some(LeaderKind::Cyrus);
        denounce(&mut s);
        if casus == CasusBelli::Retribution {
            s.game
                .players
                .get_mut(A)
                .unwrap()
                .civics
                .insert(CivicId::EarlyEmpire);
            d::record_diplomatic_incident(&mut s.game, B, A, d::PromiseKind::StopSpying);
            act(
                &mut s,
                A,
                d::Command::RequestPromise {
                    target: B,
                    kind: d::PromiseKind::StopSpying,
                },
            );
            act(
                &mut s,
                B,
                d::Command::RespondPromise {
                    promise: 0,
                    accept: true,
                },
            );
            d::record_diplomatic_incident(&mut s.game, B, A, d::PromiseKind::StopSpying);
        }
        let command = d::Command::DeclareWar {
            target: B,
            casus_belli: casus,
        };
        let rng = serde_json::to_string(&s.game.rng).unwrap();
        act(&mut s, A, command.clone());
        assert_eq!(serde_json::to_string(&s.game.rng).unwrap(), rng);
        let qualifies = casus == CasusBelli::Retribution;
        assert_eq!(
            has(&s, A, ResearchKey::Civic(CivicId::Nationalism)),
            qualifies
        );
        assert!(!has(&s, B, ResearchKey::Civic(CivicId::Nationalism)));
        assert!(!has(&s, C, ResearchKey::Civic(CivicId::Nationalism)));
        assert!(has(&s, B, ResearchKey::Civic(CivicId::DefensiveTactics)));
        let saved = s.snapshot_json().unwrap();
        assert!(d::apply_checked(&s.rules, &mut s.game, A, command).is_err());
        assert_eq!(s.snapshot_json().unwrap(), saved);
        assert_eq!(
            count(&s, A, Historical::WarDeclaredWithCasusBelli),
            u32::from(qualifies)
        );
        let mut r = replay(&s);
        for run in [&mut s, &mut r] {
            boosts::apply(&run.rules, &mut run.game, A);
        }
        assert_eq!(s.snapshot_json().unwrap(), r.snapshot_json().unwrap());
    }
}
fn found(s: &mut Simulator) -> CityId {
    crate::founding::found_first_city(s, A);
    s.game.players.get(A).unwrap().cities[0]
}
#[test]
fn purchased_band_awards_unselected_credit_and_replays_purchase_rng_once() {
    let mut s = fixture();
    let city = found(&mut s);
    let player = s.game.players.get_mut(A).unwrap();
    player.civics.insert(CivicId::ColdWar);
    player.faith = 500000.into();
    configuration_fixture::repair(&mut s, A);
    let invalid = rock_bands::Command::Purchase {
        city: CityId(u32::MAX),
        name: "Public Rules".into(),
    };
    let before = s.snapshot_json().unwrap();
    let rejection = rock_bands::validate(&s.rules, &s.game, A, &invalid).unwrap_err();
    assert_eq!(
        s.execute(A, Command::System(SystemCommand::RockBand(invalid.clone())))
            .unwrap_err(),
        c6_sim::engine::Error::Invalid(rejection.clone())
    );
    assert_eq!(
        rock_bands::apply(&s.rules, &mut s.game, A, invalid),
        [format!("rejected Rock Band command: {rejection}")]
    );
    assert_eq!(s.snapshot_json().unwrap(), before);

    let mut r = replay(&s);
    let command = Command::System(SystemCommand::RockBand(rock_bands::Command::Purchase {
        city,
        name: "Public Rules".into(),
    }));
    assert_eq!(
        research::full_cost(
            &s.rules,
            &s.game,
            ResearchKind::Civic,
            &ResearchKey::Civic(CivicId::DigitalDemocracy)
        ),
        Some(360_000)
    );
    let price = rock_bands::purchase_cost(&s.rules, &s.game, A);
    let deployment =
        c6_sim::query::deployment_plot(&s.rules, &s.game, city, UnitKind::RockBand).unwrap();
    let mut expected_rng = s.game.rng.clone();
    for upper in (1..=12).rev() {
        expected_rng.gameplay.below(upper).unwrap();
    }
    for run in [&mut s, &mut r] {
        let report = run.execute(A, command.clone()).unwrap();
        assert_eq!(
            report
                .events
                .iter()
                .filter(|e| e.as_str() == "Research boost: digital_democracy")
                .count(),
            1
        );
        let p = run.game.players.get(A).unwrap();
        assert_eq!(p.faith.hundredths(), 500000 - price);
        let bands = &run.game.systems.culture.rock_bands;
        let (&unit, band) = bands.bands.iter().next().unwrap();
        assert_eq!(p.unit_construction_counts[&UnitKind::RockBand], 1);
        assert_eq!(band.offered.len(), 3);
        assert_eq!(run.game.units.get(unit).unwrap().plot, deployment);
        assert_eq!(
            run.game.units.get(unit).unwrap().movement,
            c6_sim::MovementPoints::ZERO
        );
        assert_eq!(run.game.rng, expected_rng);
        assert!(p.boosted_civics.contains(&CivicId::DigitalDemocracy));
        assert_eq!(
            p.civic_research
                .invested(&ResearchKey::Civic(CivicId::DigitalDemocracy)),
            143_400
        );
        assert_ne!(
            p.civic_research.selected,
            Some(CivicId::DigitalDemocracy.into())
        );
        assert!(!has(run, B, ResearchKey::Civic(CivicId::DigitalDemocracy)));
        assert!(!has(run, A, ResearchKey::Civic(CivicId::DigitalDemocracy)));
    }
    assert_eq!(s.snapshot_json().unwrap(), r.snapshot_json().unwrap());
    let mut loaded = replay(&s);
    let unit = *loaded
        .game
        .systems
        .culture
        .rock_bands
        .bands
        .keys()
        .next()
        .unwrap();
    let prior = loaded
        .game
        .players
        .get(A)
        .unwrap()
        .civic_research
        .invested(&ResearchKey::Civic(CivicId::DigitalDemocracy));
    loaded.game.world.era = Era::Future;
    loaded
        .execute(
            A,
            Command::System(SystemCommand::RockBand(rock_bands::Command::Name {
                unit,
                name: "Still Playing".into(),
            })),
        )
        .unwrap();
    assert_eq!(
        loaded
            .game
            .players
            .get(A)
            .unwrap()
            .civic_research
            .invested(&ResearchKey::Civic(CivicId::DigitalDemocracy)),
        prior
    );
}
#[test]
fn band_presence_is_current_ownership_and_does_not_infer_from_purchase_history() {
    let key = &ResearchKey::Civic(CivicId::DigitalDemocracy);
    let visible_ownership = |s: &Simulator| {
        let mut diagnostic = Simulator {
            rules: s.rules.clone(),
            game: s.game.clone(),
        };
        for actor in [A, B] {
            diagnostic
                .game
                .players
                .get_mut(actor)
                .unwrap()
                .boosted_civics
                .remove(&key.civic().unwrap());
        }
        [A, B].map(|actor| has(&diagnostic, actor, *key))
    };
    let mut s = fixture();
    let city = found(&mut s);
    let p = s.game.players.get_mut(A).unwrap();
    p.civics.insert(CivicId::ColdWar);
    p.faith = 500000.into();
    let cmd = rock_bands::Command::Purchase {
        city,
        name: "Owned".into(),
    };
    rock_bands::validate(&s.rules, &s.game, A, &cmd).unwrap();
    rock_bands::apply(&s.rules, &mut s.game, A, cmd);
    assert!(ResearchKind::Civic.boosted(s.game.players.get(A).unwrap(), key));
    assert_eq!(visible_ownership(&s), [true, false]);
    let unit = *s
        .game
        .systems
        .culture
        .rock_bands
        .bands
        .keys()
        .next()
        .unwrap();
    c6_sim::engine::transfer_unit(&s.rules, &mut s.game, unit, B).unwrap();
    assert!(ResearchKind::Civic.boosted(s.game.players.get(B).unwrap(), key));
    assert_eq!(visible_ownership(&s), [false, true]);
    s.game.active_player = B;
    let mut restored = replay(&s);
    for run in [&mut s, &mut restored] {
        run.execute(B, Command::DisbandUnit { unit }).unwrap();
        assert!(
            !run.game
                .systems
                .culture
                .rock_bands
                .bands
                .contains_key(&unit)
        );
    }
    assert!(ResearchKind::Civic.boosted(s.game.players.get(B).unwrap(), key));
    assert_eq!(visible_ownership(&s), [false, false]);
    assert_eq!(
        s.game.players.get(A).unwrap().unit_construction_counts[&UnitKind::RockBand],
        1
    );
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    replay(&s);
}
#[test]
fn chemistry_boost_completes_paused_research_and_emits_the_shared_callback_once() {
    let mut s = fixture();
    alliance(&mut s, AllianceKind::Military);
    s.game
        .systems
        .diplomacy
        .alliances
        .get_mut(&Diplomacy::key(A, B))
        .unwrap()
        .experience = 7900;
    let cost = research::full_cost(
        &s.rules,
        &s.game,
        ResearchKind::Technology,
        &ResearchKey::Technology(TechnologyId::Chemistry),
    )
    .unwrap();
    let p = s.game.players.get_mut(A).unwrap();
    p.technologies.extend(
        s.rules.technologies[&ResearchKey::Technology(TechnologyId::Chemistry)]
            .prerequisites
            .iter()
            .filter_map(|key| key.technology()),
    );
    p.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    p.research.investments.insert(
        ResearchKey::Technology(TechnologyId::Chemistry),
        cost * 70 / 100,
    );
    p.research
        .investments
        .insert(ResearchKey::Technology(TechnologyId::Pottery), 100);
    s.game.turn += 1;
    d::on_round(&s.rules, &mut s.game);
    let rng = serde_json::to_string(&s.game.rng).unwrap();
    boosts::apply(&s.rules, &mut s.game, A);
    boosts::apply(&s.rules, &mut s.game, A);
    let p = s.game.players.get(A).unwrap();
    assert!(p.technologies.contains(&TechnologyId::Chemistry));
    assert_eq!(
        p.research.selected,
        Some(ResearchKey::Technology(TechnologyId::Pottery))
    );
    assert_eq!(
        p.research
            .invested(&ResearchKey::Technology(TechnologyId::Pottery)),
        100
    );
    assert_eq!(p.research.overflow, 0);
    assert_eq!(s.game.flow.pending_events.iter().filter(|e| matches!(e, GameEvent::ResearchCompleted { actor: A, key, civic: false } if key == &ResearchKey::Technology(TechnologyId::Chemistry))).count(), 1);
    assert_eq!(serde_json::to_string(&s.game.rng).unwrap(), rng);
}

#[test]
fn supplied_research_scope_and_custom_unavailability_remain_authoritative() {
    let mut s = fixture();
    alliance(&mut s, AllianceKind::Research);
    s.game
        .systems
        .diplomacy
        .alliances
        .get_mut(&Diplomacy::key(A, B))
        .unwrap()
        .experience = 7900;
    s.game.turn += 1;
    d::on_round(&s.rules, &mut s.game);
    let rules = Arc::make_mut(&mut s.rules);
    let def = rules
        .technologies
        .remove(&TechnologyId::Chemistry.into())
        .unwrap();
    rules.technologies.insert(TechnologyId::Mining.into(), def);
    assert!(!has(
        &s,
        A,
        ResearchKey::Technology(TechnologyId::Chemistry)
    ));
    assert!(!has(&s, A, ResearchKey::Technology(TechnologyId::Mining)));
    assert!(
        !boosts::apply(&s.rules, &mut s.game, A)
            .iter()
            .any(|b| b.key == ResearchKey::Technology(TechnologyId::Chemistry))
    );
    assert!(matches!(
        boosts::catalog::condition(&ResearchKey::Technology(TechnologyId::Mining), false),
        boosts::Condition::Unavailable(_)
    ));

    let rules = Arc::make_mut(&mut s.rules);
    let mut def = rules.technologies[&ResearchKey::Technology(TechnologyId::Mining)].clone();
    def.boost_description = "Custom description".into();
    rules
        .technologies
        .insert(ResearchKey::Technology(TechnologyId::Chemistry), def);
    assert!(has(&s, A, ResearchKey::Technology(TechnologyId::Chemistry)));
    assert!(!has(&s, A, ResearchKey::Technology(TechnologyId::Mining)));
    assert!(
        boosts::apply(&s.rules, &mut s.game, A)
            .iter()
            .any(|b| b.key == ResearchKey::Technology(TechnologyId::Chemistry))
    );
}

#[test]
fn accepted_joint_war_credits_only_new_declarers_and_never_an_offer_or_decline() {
    let mut s = fixture();
    let city = found(&mut s);
    let own = s.game.world.religions.insert(Religion {
        founder: A,
        ..Default::default()
    });
    let foreign = s.game.world.religions.insert(Religion {
        founder: C,
        ..Default::default()
    });
    s.game.players.get_mut(A).unwrap().religion = Some(own);
    s.game.players.get_mut(C).unwrap().religion = Some(foreign);
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .civics
        .insert(CivicId::DiplomaticService);
    for who in [A, B] {
        s.game
            .players
            .get_mut(who)
            .unwrap()
            .civics
            .insert(CivicId::ForeignTrade);
    }
    d::record_conversion(&mut s.game, C, city);
    act(&mut s, A, d::Command::Denounce { target: C });
    s.game.turn += 5;
    act(
        &mut s,
        A,
        d::Command::DeclareWar {
            target: C,
            casus_belli: CasusBelli::HolyWar,
        },
    );
    assert_eq!(count(&s, A, Historical::WarDeclaredWithCasusBelli), 1);
    let terms = Terms {
        joint_wars: vec![C],
        joint_war_casus: [(C, CasusBelli::HolyWar)].into(),
        ..Default::default()
    };
    let offer = propose(&mut s, terms.clone());
    assert!(!has(&s, B, ResearchKey::Civic(CivicId::Nationalism)));
    act(
        &mut s,
        B,
        d::Command::Respond {
            offer,
            accept: false,
        },
    );
    assert!(!has(&s, B, ResearchKey::Civic(CivicId::Nationalism)));
    let offer = propose(&mut s, terms.clone());
    act(
        &mut s,
        B,
        d::Command::Respond {
            offer,
            accept: true,
        },
    );
    for who in [A, B] {
        assert_eq!(count(&s, who, Historical::WarDeclaredWithCasusBelli), 1);
        assert!(has(&s, who, ResearchKey::Civic(CivicId::Nationalism)));
    }
    assert!(!has(&s, C, ResearchKey::Civic(CivicId::Nationalism)));
    // Reaffirming an existing joint war cannot fabricate a fresh declaration.
    let offer = propose(&mut s, terms);
    act(
        &mut s,
        B,
        d::Command::Respond {
            offer,
            accept: true,
        },
    );
    for who in [A, B] {
        assert_eq!(count(&s, who, Historical::WarDeclaredWithCasusBelli), 1);
    }
}

#[test]
fn war_against_an_npc_city_state_does_not_invent_a_qualifying_casus() {
    let mut s = fixture_with_city_states(1);
    let npc = PlayerId(3);
    s.game.players.get_mut(A).unwrap().met.insert(npc);
    s.game.players.get_mut(npc).unwrap().met.insert(A);
    assert_eq!(s.game.players.get(npc).unwrap().kind, PlayerKind::CityState);
    act(
        &mut s,
        A,
        d::Command::DeclareWar {
            target: npc,
            casus_belli: CasusBelli::Surprise,
        },
    );
    assert!(c6_sim::systems::is_at_war(&s.game, A, npc));
    assert_eq!(count(&s, npc, Historical::DeclarationOfWarReceived), 1);
    assert_eq!(count(&s, A, Historical::WarDeclaredWithCasusBelli), 0);
    for who in [A, npc] {
        assert!(!has(&s, who, ResearchKey::Civic(CivicId::Nationalism)));
    }
}
