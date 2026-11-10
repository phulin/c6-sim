use c6_sim::{
    content::stock_ruleset,
    diplomacy::{self as d, Alliance, AllianceKind, CasusBelli, Command, PromiseKind, Terms},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
fn fixture() -> (Ruleset, Game) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 3,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    g.turn = 0;
    for a in 0..4 {
        let p = g.players.get_mut(PlayerId(a)).unwrap();
        p.gold = 100000;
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
        p.met.extend((0..4).filter(|b| *b != a).map(PlayerId));
    }
    (r, g)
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
    assert_eq!(g.players.get(PlayerId(0)).unwrap().resources["silk"], 1);
    assert_eq!(g.players.get(PlayerId(1)).unwrap().resources["silk"], 1);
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
    g.turn = 10;
    d::on_round(&r, &mut g);
    assert_eq!(g.players.get(PlayerId(0)).unwrap().resources["silk"], 2);
    assert_eq!(g.players.get(PlayerId(1)).unwrap().resources["silk"], 0);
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
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .resources
        .insert("iron".into(), 9);
    let before = serde_json::to_value(&g).unwrap();
    assert!(
        d::apply_checked(
            &r,
            &mut g,
            PlayerId(1),
            Command::Respond {
                offer: 0,
                accept: true
            }
        )
        .is_err()
    );
    assert_eq!(before, serde_json::to_value(&g).unwrap());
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
                city(&mut g, 1, 0, 5);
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
                g.players.get_mut(PlayerId(1)).unwrap().government = "communism".into();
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
fn missions_are_pending_and_directional_observations_exclude_other_deals() {
    let (r, mut g) = fixture();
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
    assert!(d::observe(&g, PlayerId(2)).offers.is_empty());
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
    assert!(d::observe(&g, PlayerId(2)).missions.is_empty());
    let snapshot = serde_json::to_string(&g).unwrap();
    let restored: Game = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(
        serde_json::to_value(d::observe(&g, PlayerId(0))).unwrap(),
        serde_json::to_value(d::observe(&restored, PlayerId(0))).unwrap()
    );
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
    assert_eq!(g.players.get(PlayerId(0)).unwrap().gold, 101000);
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
                city(&mut g, 1, 2, 6);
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
fn razing_does_not_double_count_the_original_occupation() {
    let (_r, mut g) = fixture();
    let id = city(&mut g, 0, 1, 5);
    let previous_city = city(&mut g, 1, 1, 6);
    let _ = previous_city;
    d::record_city_capture(&mut g, PlayerId(0), id, PlayerId(1), false);
    assert_eq!(d::grievances(&g, PlayerId(1), PlayerId(0)), 20);
    d::record_city_capture(&mut g, PlayerId(0), id, PlayerId(1), true);
    assert_eq!(d::grievances(&g, PlayerId(1), PlayerId(0)), 60);
    assert!(!g.systems.diplomacy.occupations.contains_key(&id));
}
#[test]
fn reciprocal_great_work_exchange_uses_vacated_slots_atomically() {
    use c6_sim::culture::{Slot, Work, WorkKind};
    let (r, mut g) = fixture();
    let a = city(&mut g, 0, 0, 5);
    let b = city(&mut g, 1, 1, 6);
    for id in [a, b] {
        g.cities.get_mut(id).unwrap().capital = true;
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
            location: slot,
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
    let (_r, mut g) = fixture();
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
    g.players.get_mut(a).unwrap().researching = Some("writing".into());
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
    assert_eq!(d::alliance_unit_production_percent(&g, a), 15);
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
