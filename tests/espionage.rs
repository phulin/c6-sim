#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    espionage::{self, Command, EscapeRoute, Mission, MissionState, Promotion},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
fn fixture() -> (Ruleset, Game, UnitId, CityId, CityId, DistrictId) {
    let mut r = stock_ruleset();
    espionage::install_rules(&mut r);
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: true,
            ..Default::default()
        },
    )
    .unwrap();
    g.units = Default::default();
    g.cities = Default::default();
    g.districts = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.cities.clear();
        p.capital = None;
    }
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() { player.known_cliff_edges.clear(); }
    for p in &mut g.board.plots {
        *p = Plot::default();
    }
    let a = PlayerId(0);
    let b = PlayerId(1);
    let home = g.cities.insert(City {
        owner: a,
        founder: a,
        plot: PlotId(0),
        population: 5,
        loyalty: 100,
        hp: 200,
        ..Default::default()
    });
    let away = g.cities.insert(City {
        owner: b,
        founder: b,
        plot: PlotId(5),
        population: 5,
        loyalty: 100,
        hp: 200,
        ..Default::default()
    });
    for (owner, city, plot) in [(a, home, PlotId(0)), (b, away, PlotId(5))] {
        let p = g.players.get_mut(owner).unwrap();
        p.cities.push(city);
        p.capital = Some(city);
        g.board.get_mut(plot).unwrap().city = Some(city);
    }
    let p = g.players.get_mut(a).unwrap();
    p.civics.insert("diplomatic_service".into());
    p.met.insert(b);
    p.known_plots
        .insert(PlotId(5), g.board.get(PlotId(5)).unwrap().clone());
    let spy = g.units.insert(Unit {
        owner: a,
        kind: "spy".into(),
        plot: PlotId(0),
        hp: 100,
        ..Default::default()
    });
    g.players.get_mut(a).unwrap().units.push(spy);
    let district = g.districts.insert(District {
        city: away,
        kind: "commercial_hub".into(),
        plot: PlotId(6),
        ..Default::default()
    });
    g.cities.get_mut(away).unwrap().districts.push(district);
    g.board.get_mut(PlotId(6)).unwrap().district = Some(district);
    (r, g, spy, home, away, district)
}
fn act(r: &Ruleset, g: &mut Game, actor: PlayerId, c: Command) {
    espionage::validate(r, g, actor, &c).unwrap();
    espionage::apply(r, g, actor, c);
}
fn establish(r: &Ruleset, g: &mut Game, spy: UnitId, city: CityId) {
    act(r, g, PlayerId(0), Command::Travel { spy, city });
    g.turn += 3;
    espionage::on_player_turn(r, g, PlayerId(0));
}
fn force_success(g: &mut Game) {
    for n in 0..1000 {
        let mut rng = c6_sim::rng::Rng::new(n);
        if rng.below(100).unwrap() < 5 {
            g.rng.gameplay = c6_sim::rng::Rng::new(n);
            return;
        }
    }
    panic!()
}
#[test]
fn travel_sources_cap_pure_queries_and_snapshot() {
    let (r, mut g, spy, _, away, d) = fixture();
    assert!(!espionage::can_produce_spy(&g, PlayerId(0)));
    let before = g.rng.clone();
    let _ = espionage::legal_commands(&r, &g, PlayerId(0));
    assert_eq!(g.rng, before);
    assert!(
        espionage::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Start {
                spy,
                mission: Mission::SiphonFunds,
                district: Some(d)
            }
        )
        .is_err()
    );
    establish(&r, &mut g, spy, away);
    assert_eq!(g.rng, before);
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::GainSources,
            district: None,
        },
    );
    g.turn += 7;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(g.systems.espionage.spies[&spy].sources_until, 0);
    g.turn += 1;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(
        espionage::observe(&r, &g, PlayerId(0)).agents[&spy].sources_until,
        g.turn + 24
    );
    assert_eq!(g.rng, before);
    let encoded = serde_json::to_string(&g).unwrap();
    let loaded: Game = serde_json::from_str(&encoded).unwrap();
    espionage::validate_state(&r, &loaded).unwrap();
    assert_eq!(
        espionage::legal_commands(&r, &g, PlayerId(0)),
        espionage::legal_commands(&r, &loaded, PlayerId(0))
    );
}
#[test]
fn mission_effects_rng_and_promotion() {
    for (kind, mission) in [
        ("commercial_hub", Mission::SiphonFunds),
        ("campus", Mission::StealTechBoost),
        ("industrial_zone", Mission::SabotageProduction),
        ("spaceport", Mission::DisruptRocketry),
        ("dam", Mission::BreachDam),
        ("neighborhood", Mission::RecruitPartisans),
    ] {
        let (r, mut g, spy, _, away, d) = fixture();
        g.districts.get_mut(d).unwrap().kind = kind.into();
        match mission {
            Mission::SiphonFunds => {
                g.districts
                    .get_mut(d)
                    .unwrap()
                    .buildings
                    .install("market".into());
            }
            Mission::SabotageProduction => {
                g.districts
                    .get_mut(d)
                    .unwrap()
                    .buildings
                    .extend(["workshop".into(), "factory".into()]);
            }
            Mission::BreachDam => {
                g.board.get_mut(PlotId(6)).unwrap().river = true;
                g.board.get_mut(PlotId(5)).unwrap().river = true;
                let covert = g.units.get_mut(spy).unwrap();
                covert.plot = PlotId(5);
                covert.hp = 20;
            }
            _ => {}
        }
        let expected_gold = (c6_sim::query::city_yields(&r, &g, away).gold * 8).clamp(0, 15_000);
        g.players.get_mut(PlayerId(1)).unwrap().gold = 15000;
        g.players
            .get_mut(PlayerId(1))
            .unwrap()
            .technologies
            .insert("pottery".into());
        c6_sim::production::select(
            &r,
            &mut g,
            away,
            c6_sim::model::Production::Unit("warrior".into()),
        )
        .unwrap();
        c6_sim::production::add(&r, &mut g, away, 9000).unwrap();
        establish(&r, &mut g, spy, away);
        act(
            &r,
            &mut g,
            PlayerId(0),
            Command::Start {
                spy,
                mission,
                district: Some(d),
            },
        );
        force_success(&mut g);
        let before = g.rng.clone();
        let unit_count = g.units.len();
        g.turn += 8;
        let events = espionage::on_player_turn(&r, &mut g, PlayerId(0));
        assert!(
            events.iter().any(|e| e.contains("success=true")),
            "{events:?}"
        );
        assert_ne!(g.rng, before);
        assert_eq!(g.systems.espionage.spies[&spy].level, 1);
        match mission {
            Mission::SiphonFunds => assert_eq!(
                g.players.get(PlayerId(1)).unwrap().gold,
                15_000 - expected_gold
            ),
            Mission::StealTechBoost => {
                let player = g.players.get(PlayerId(0)).unwrap();
                assert!(player.boosted_techs.contains("pottery"));
                assert_eq!(
                    player.research.invested("pottery"),
                    r.technologies["pottery"].cost * 40 / 100
                );
            }
            Mission::SabotageProduction => {
                assert!(!g.districts.get(d).unwrap().pillaged);
                let district = g.districts.get(d).unwrap();
                assert!(district.operating_buildings().next().is_none());
                assert_eq!(
                    district
                        .buildings
                        .pillaged()
                        .map(String::as_str)
                        .collect::<Vec<_>>(),
                    ["factory", "workshop"]
                );
                assert_eq!(c6_sim::production::progress(&g, away), 9000);
            }
            Mission::BreachDam => {
                assert_eq!(g.cities.get(away).unwrap().population, 4);
                assert_eq!(g.units.get(spy).unwrap().hp, 20);
            }
            Mission::RecruitPartisans => {
                assert!(g.units.len() > unit_count);
                assert!(g.districts.get(d).unwrap().pillaged);
                assert!(
                    g.units
                        .iter()
                        .filter(|(id, _)| *id != spy)
                        .all(|(_, unit)| r.units[&unit.kind].class
                            == c6_sim::rules::UnitClass::AntiCavalry)
                );
            }
            _ => {
                assert!(g.districts.get(d).unwrap().pillaged);
                assert_eq!(c6_sim::production::progress(&g, away), 9000);
            }
        }
    }
}
#[test]
fn fog_reconnaissance_counterspy_and_control_cleanup() {
    let (r, mut g, spy, home, away, d) = fixture();
    let before = espionage::legal_commands(&r, &g, PlayerId(0));
    g.districts.get_mut(d).unwrap().kind = "campus".into();
    assert_eq!(before, espionage::legal_commands(&r, &g, PlayerId(0)));
    establish(&r, &mut g, spy, away);
    let eligible = espionage::legal_commands(&r, &g, PlayerId(0));
    assert!(eligible.contains(&Command::Start {
        spy,
        mission: Mission::StealTechBoost,
        district: Some(d)
    }));
    assert!(!eligible.contains(&Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(d)
    }));
    let defender = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "spy".into(),
        plot: PlotId(5),
        hp: 100,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(1)).unwrap().units.push(defender);
    act(
        &r,
        &mut g,
        PlayerId(1),
        Command::Travel {
            spy: defender,
            city: away,
        },
    );
    g.turn += 3;
    espionage::on_player_turn(&r, &mut g, PlayerId(1));
    act(
        &r,
        &mut g,
        PlayerId(1),
        Command::Start {
            spy: defender,
            mission: Mission::Counterspy,
            district: Some(d),
        },
    );
    let probability = espionage::success_probability(&r, &g, spy, Mission::StealTechBoost, Some(d));
    g.systems.espionage.spies.get_mut(&defender).unwrap().level = 3;
    assert_eq!(
        probability,
        espionage::success_probability(&r, &g, spy, Mission::StealTechBoost, Some(d)),
        "estimated probability must not disclose counterspy rank"
    );
    assert!(
        !espionage::observe(&r, &g, PlayerId(0))
            .agents
            .contains_key(&defender)
    );
    g.cities.get_mut(away).unwrap().owner = PlayerId(0);
    espionage::reconcile(&r, &mut g);
    assert_eq!(g.systems.espionage.spies[&spy].status, MissionState::Home);
    assert!(espionage::validate(&r, &g, PlayerId(0), &Command::Travel { spy, city: home }).is_ok());
}
#[test]
fn pending_escape_capture_release_and_promote_are_external() {
    let (r, mut g, spy, _, away, _) = fixture();
    establish(&r, &mut g, spy, away);
    let s = g.systems.espionage.spies.get_mut(&spy).unwrap();
    s.status = MissionState::EscapeChoice {
        city: away,
        captor: PlayerId(1),
    };
    let state = g.rng.clone();
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(state, g.rng);
    assert!(espionage::validate(&r, &g, PlayerId(0), &Command::Recall { spy }).is_err());
    // Pick a deterministic roll producing capture for the foot route.
    for seed in 0..10000 {
        let mut rng = c6_sim::rng::Rng::new(seed);
        let n = rng.below(100).unwrap();
        if (80..95).contains(&n) {
            g.rng.gameplay = c6_sim::rng::Rng::new(seed);
            break;
        }
    }
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Escape {
            spy,
            route: EscapeRoute::Foot,
        },
    );
    assert_eq!(
        g.systems.espionage.spies[&spy].status,
        MissionState::Captured {
            captor: PlayerId(1)
        }
    );
    assert!(espionage::validate(&r, &g, PlayerId(0), &Command::Release { spy }).is_err());
    act(&r, &mut g, PlayerId(1), Command::Release { spy });
    let s = g.systems.espionage.spies.get_mut(&spy).unwrap();
    s.level = 1;
    s.promotion_pending = true;
    s.promotion_offers.insert(Promotion::AceDriver);
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Promote {
            spy,
            promotion: Promotion::AceDriver,
        },
    );
    assert!(
        g.systems.espionage.spies[&spy]
            .promotions
            .contains(&Promotion::AceDriver)
    );
    assert!(
        espionage::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Promote {
                spy,
                promotion: Promotion::Seduction
            }
        )
        .is_err()
    );
}
#[test]
fn heist_moves_work_to_compatible_empty_slot_and_listening_post_expires() {
    let (r, mut g, spy, home, away, d) = fixture();
    g.districts.get_mut(d).unwrap().kind = "theater_square".into();
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("amphitheater".into());
    let own_d = g.districts.insert(District {
        city: home,
        kind: "city_center".into(),
        plot: PlotId(0),
        buildings: ["palace".into()].into(),
        ..Default::default()
    });
    g.cities.get_mut(home).unwrap().districts.push(own_d);
    g.systems.culture.works.push(c6_sim::culture::Work {
        name: "Stolen writing".into(),
        creator: "Writer".into(),
        kind: c6_sim::culture::WorkKind::Writing,
        era: Era::Classical,
        origin: PlayerId(1),
        location: c6_sim::culture::Slot {
            city: away,
            building: "amphitheater".into(),
            index: 0,
        }.into(),
    });
    establish(&r, &mut g, spy, away);
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::GreatWorkHeist,
            district: Some(d),
        },
    );
    force_success(&mut g);
    g.turn += 8;
    let events = espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert!(
        events.iter().any(|e| e.contains("success=true")),
        "{events:?}"
    );
    assert_eq!(g.systems.culture.works[0].location.slot().unwrap().city, home);
    g.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::Ready {
        city: away,
        owner: PlayerId(1),
    };
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::ListeningPost,
            district: None,
        },
    );
    assert_eq!(
        espionage::diplomatic_visibility(&g, PlayerId(0), PlayerId(1)),
        1
    );
    assert_eq!(
        c6_sim::query::diplomatic_combat_bonus(&g, PlayerId(0), PlayerId(1)),
        3
    );
    g.turn += 8;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(
        espionage::diplomatic_visibility(&g, PlayerId(0), PlayerId(1)),
        0
    );
}
#[test]
fn defenders_reduce_actual_success_and_detection_yields_pending_choice() {
    let (r, mut g, spy, _, away, d) = fixture();
    g.districts.get_mut(d).unwrap().kind = "campus".into();
    g.players
        .get_mut(PlayerId(1))
        .unwrap()
        .technologies
        .insert("pottery".into());
    establish(&r, &mut g, spy, away);
    let defender = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "spy".into(),
        plot: PlotId(5),
        hp: 100,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(1)).unwrap().units.push(defender);
    act(
        &r,
        &mut g,
        PlayerId(1),
        Command::Travel {
            spy: defender,
            city: away,
        },
    );
    g.turn += 3;
    espionage::on_player_turn(&r, &mut g, PlayerId(1));
    act(
        &r,
        &mut g,
        PlayerId(1),
        Command::Start {
            spy: defender,
            mission: Mission::Counterspy,
            district: Some(d),
        },
    );
    g.systems.espionage.spies.get_mut(&defender).unwrap().level = 3;
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::StealTechBoost,
            district: Some(d),
        },
    );
    for seed in 0..10000 {
        let mut rng = c6_sim::rng::Rng::new(seed);
        let n = rng.below(100).unwrap();
        let detection = rng.below(100).unwrap();
        if (5..35).contains(&n) && detection < 60 {
            g.rng.gameplay = c6_sim::rng::Rng::new(seed);
            break;
        }
    }
    let mut no_guard = g.clone();
    no_guard.systems.espionage.spies.remove(&defender);
    g.turn += 8;
    no_guard.turn += 8;
    let events = espionage::on_player_turn(&r, &mut g, PlayerId(0));
    espionage::on_player_turn(&r, &mut no_guard, PlayerId(0));
    assert!(
        !g.players
            .get(PlayerId(0))
            .unwrap()
            .boosted_techs
            .contains("pottery"),
        "{events:?}"
    );
    assert!(
        no_guard
            .players
            .get(PlayerId(0))
            .unwrap()
            .boosted_techs
            .contains("pottery")
    );
    assert!(matches!(
        g.systems.espionage.spies[&spy].status,
        MissionState::EscapeChoice { .. }
    ));
}
#[test]
fn spy_production_unlock_cost_queue_and_completion_recheck() {
    let (r, mut g, spy, home, away, _) = fixture();
    assert_eq!(r.units["spy"].cost, 22500);
    assert_eq!(r.units["spy"].gold_cost, 0);
    assert_eq!(r.units["spy"].faith_cost, 0);
    let item = Production::Unit("spy".into());
    assert!(c6_sim::query::can_produce(&r, &g, home, &item).is_err());
    g.units.remove(spy);
    g.players.get_mut(PlayerId(0)).unwrap().units.clear();
    assert!(c6_sim::query::can_produce(&r, &g, home, &item).is_ok());
    g.cities.get_mut(home).unwrap().production = Some(item.clone());
    assert!(espionage::can_produce_spy_in_city(&g, PlayerId(0), home));
    assert!(!espionage::can_produce_spy(&g, PlayerId(0)));
    g.cities.get_mut(away).unwrap().owner = PlayerId(0);
    assert!(!espionage::can_produce_spy_in_city(&g, PlayerId(0), away));
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .remove("diplomatic_service");
    assert!(!espionage::can_produce_spy_in_city(&g, PlayerId(0), home));
}
#[test]
fn research_history_records_effect_success_and_defender_kills_only() {
    use c6_sim::research_boosts::Historical;
    fn count(g: &Game, player: PlayerId, kind: Historical) -> u32 {
        g.systems
            .research_boosts
            .players
            .get(&player)
            .and_then(|h| h.counters.get(&kind))
            .copied()
            .unwrap_or(0)
    }
    let (r, mut g, spy, _, away, district) = fixture();
    establish(&r, &mut g, spy, away);
    assert_eq!(count(&g, PlayerId(0), Historical::SpySucceeded), 0);
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::GainSources,
            district: None,
        },
    );
    g.turn += 8;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(count(&g, PlayerId(0), Historical::SpySucceeded), 0);
    // A passed RNG check with no available funds is a failed effect, not a success.
    g.players.get_mut(PlayerId(1)).unwrap().gold = 0;
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::SiphonFunds,
            district: Some(district),
        },
    );
    assert_eq!(count(&g, PlayerId(0), Historical::SpySucceeded), 0);
    force_success(&mut g);
    g.turn += 8;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(count(&g, PlayerId(0), Historical::SpySucceeded), 0);
    g.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::Ready {
        city: away,
        owner: PlayerId(1),
    };
    g.players.get_mut(PlayerId(1)).unwrap().gold = 5000;
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("market".into());
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::SiphonFunds,
            district: Some(district),
        },
    );
    force_success(&mut g);
    g.turn += 8;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(count(&g, PlayerId(0), Historical::SpySucceeded), 1);
    assert_eq!(count(&g, PlayerId(1), Historical::SpySucceeded), 0);
    g.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::EscapeChoice {
        city: away,
        captor: PlayerId(1),
    };
    let before = g.rng.clone();
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(g.rng, before);
    assert_eq!(count(&g, PlayerId(1), Historical::SpyKilled), 0);
    for seed in 0..10000 {
        let mut rng = c6_sim::rng::Rng::new(seed);
        if rng.below(100).unwrap() >= 95 {
            g.rng.gameplay = c6_sim::rng::Rng::new(seed);
            break;
        }
    }
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Escape {
            spy,
            route: EscapeRoute::Foot,
        },
    );
    assert!(!g.units.contains(spy));
    assert_eq!(count(&g, PlayerId(1), Historical::SpyKilled), 1);
    assert_eq!(count(&g, PlayerId(0), Historical::SpyKilled), 0);
}

#[test]
fn city_sources_and_mission_clocks_apply_to_the_correct_owner_and_scope() {
    let (mut r, mut g, spy, home, away, district) = fixture();
    let actor = PlayerId(0);
    let second = g.units.insert(g.units.get(spy).unwrap().clone());
    g.players.get_mut(actor).unwrap().units.push(second);
    g.systems.environment.speed_percent = 200;
    g.players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert("machiavellianism".into());
    configuration_fixture::neutral_government(&mut r, &mut g, actor, [0, 0, 1, 0]);
    for agent in [spy, second] {
        act(
            &r,
            &mut g,
            actor,
            Command::Travel {
                spy: agent,
                city: away,
            },
        );
        assert!(
            matches!(g.systems.espionage.spies[&agent].status, MissionState::Traveling { due, .. } if due == g.turn + 6)
        );
    }
    g.turn += 6;
    espionage::on_player_turn(&r, &mut g, actor);
    let start = Command::Start {
        spy,
        mission: Mission::GainSources,
        district: None,
    };
    act(&r, &mut g, actor, start);
    assert!(
        matches!(g.systems.espionage.spies[&spy].status, MissionState::Active { due, .. } if due == g.turn + 12)
    );
    assert!(
        espionage::validate(
            &r,
            &g,
            actor,
            &Command::Start {
                spy: second,
                mission: Mission::GainSources,
                district: None
            }
        )
        .is_err()
    );
    let before =
        espionage::success_probability(&r, &g, second, Mission::SiphonFunds, Some(district));
    assert_eq!(before, 50);
    g.turn += 12;
    espionage::on_player_turn(&r, &mut g, actor);
    assert_eq!(
        espionage::success_probability(&r, &g, second, Mission::SiphonFunds, Some(district)),
        74
    );
    act(&r, &mut g, actor, Command::Recall { spy });
    assert_eq!(
        espionage::observe(&r, &g, actor).agents[&second].sources_until,
        g.turn + 48
    );
    act(&r, &mut g, actor, Command::Travel { spy, city: home });
    g.turn += 2;
    espionage::on_player_turn(&r, &mut g, actor);
    act(
        &r,
        &mut g,
        actor,
        Command::Start {
            spy,
            mission: Mission::Counterspy,
            district: None,
        },
    );
    assert!(
        matches!(g.systems.espionage.spies[&spy].status, MissionState::Active { due, .. } if due == g.turn + 24)
    );
}

#[test]
fn governor_recovery_keeps_promotions_and_requires_external_reassignment() {
    let (r, mut g, spy, _, away, _) = fixture();
    let defender = PlayerId(1);
    g.players
        .get_mut(defender)
        .unwrap()
        .governors
        .push(Governor {
            kind: "amani".into(),
            city: Some(away),
            promotions: ["local_informants".into()].into(),
            established_turn: 0,
            established_departures: Default::default(),
        });
    g.cities.get_mut(away).unwrap().governor = Some("amani".into());
    establish(&r, &mut g, spy, away);
    let actor = PlayerId(0);
    let before = espionage::success_probability(&r, &g, spy, Mission::NeutralizeGovernor, None);
    assert_eq!(before, 37);
    let mission = Command::Start {
        spy,
        mission: Mission::NeutralizeGovernor,
        district: None,
    };
    act(&r, &mut g, actor, mission);
    force_success(&mut g);
    g.turn += 8;
    espionage::on_player_turn(&r, &mut g, actor);
    let governor = &g.players.get(defender).unwrap().governors[0];
    assert!(governor.city.is_none());
    assert_eq!(governor.established_turn, g.turn + 7);
    assert!(governor.promotions.contains("local_informants"));
    assert_eq!(c6_sim::diplomacy::spy_defense_levels(&g, away), 0);
    let assign = c6_sim::diplomacy::Command::AssignGovernor {
        kind: c6_sim::diplomacy::GovernorKind::Amani,
        city: Some(away),
    };
    assert!(c6_sim::diplomacy::validate(&r, &g, defender, &assign).is_err());
    g.turn += 7;
    assert!(c6_sim::diplomacy::validate(&r, &g, defender, &assign).is_ok());
    assert!(c6_sim::diplomacy::established_governor(&g, away).is_none());
}

#[test]
fn scandal_targets_one_ranked_rival_and_supports_city_state_deployment() {
    let (r, mut g, spy, _, away, _) = fixture();
    let actor = PlayerId(0);
    let host = PlayerId(1);
    g.players.get_mut(host).unwrap().kind = PlayerKind::CityState;
    let rival = g.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        envoys: [(host, 8)].into(),
        ..Default::default()
    });
    let other = g.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        envoys: [(host, 6)].into(),
        ..Default::default()
    });
    establish(&r, &mut g, spy, away);
    assert!(
        espionage::validate(
            &r,
            &g,
            actor,
            &Command::Start {
                spy,
                mission: Mission::GainSources,
                district: None
            }
        )
        .is_err()
    );
    act(
        &r,
        &mut g,
        actor,
        Command::Start {
            spy,
            mission: Mission::FabricateScandal,
            district: None,
        },
    );
    force_success(&mut g);
    g.turn += 15;
    espionage::on_player_turn(&r, &mut g, actor);
    assert_eq!(g.players.get(rival).unwrap().envoys[&host], 8);
    g.turn += 1;
    espionage::on_player_turn(&r, &mut g, actor);
    assert_eq!(g.players.get(rival).unwrap().envoys[&host], 5);
    assert_eq!(g.players.get(other).unwrap().envoys[&host], 6);
}

#[test]
fn interception_credit_and_chancery_science_settle_only_after_escape_choice() {
    let (r, mut g, spy, _, away, d) = fixture();
    let attacker = PlayerId(0);
    let defender = PlayerId(1);
    g.districts.get_mut(d).unwrap().kind = "campus".into();
    let chancery = g.districts.insert(District {
        city: away,
        kind: "diplomatic_quarter".into(),
        plot: PlotId(7),
        buildings: ["chancery".into()].into(),
        ..Default::default()
    });
    g.cities.get_mut(away).unwrap().districts.push(chancery);
    let guard = g.units.insert(Unit {
        owner: defender,
        kind: "spy".into(),
        plot: PlotId(5),
        hp: 100,
        ..Default::default()
    });
    g.players.get_mut(defender).unwrap().units.push(guard);
    establish(&r, &mut g, spy, away);
    act(
        &r,
        &mut g,
        defender,
        Command::Travel {
            spy: guard,
            city: away,
        },
    );
    g.turn += 1;
    espionage::on_player_turn(&r, &mut g, defender);
    act(
        &r,
        &mut g,
        defender,
        Command::Start {
            spy: guard,
            mission: Mission::Counterspy,
            district: Some(d),
        },
    );
    act(
        &r,
        &mut g,
        attacker,
        Command::Start {
            spy,
            mission: Mission::StealTechBoost,
            district: Some(d),
        },
    );
    let seed = (0..1000)
        .find(|&seed| {
            let mut rng = c6_sim::rng::Rng::new(seed);
            rng.below(100).unwrap() >= 95 && rng.below(100).unwrap() < 60
        })
        .unwrap();
    g.rng.gameplay = c6_sim::rng::Rng::new(seed);
    g.turn += 8;
    espionage::on_player_turn(&r, &mut g, attacker);
    assert!(matches!(
        g.systems.espionage.spies[&spy].status,
        MissionState::EscapeChoice { .. }
    ));
    assert_eq!(g.systems.espionage.spies[&guard].level, 0);
    assert_eq!(g.players.get(defender).unwrap().research.overflow, 0);
    assert!(
        !espionage::observe(&r, &g, attacker)
            .agents
            .contains_key(&guard)
    );
    let mut g: Game = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
    espionage::validate_state(&r, &g).unwrap();
    let seed = (0..1000)
        .find(|&seed| (80..95).contains(&c6_sim::rng::Rng::new(seed).below(100).unwrap()))
        .unwrap();
    g.rng.gameplay = c6_sim::rng::Rng::new(seed);
    act(
        &r,
        &mut g,
        attacker,
        Command::Escape {
            spy,
            route: EscapeRoute::Foot,
        },
    );
    assert_eq!(g.players.get(defender).unwrap().research.overflow, 5000);
    let s = &g.systems.espionage.spies[&guard];
    assert_eq!(s.level, 1);
    assert_eq!(s.promotion_offers.len(), 3);
    assert!(s.promotion_pending);
    assert!(matches!(
        g.systems.espionage.spies[&spy].status,
        MissionState::Captured { .. }
    ));
}

#[test]
fn foment_unrest_triggers_ordinary_rebellion_at_zero_loyalty() {
    let (r, mut g, spy, _, away, _) = fixture();
    let actor = PlayerId(0);
    g.cities.get_mut(away).unwrap().loyalty = 15;
    establish(&r, &mut g, spy, away);
    act(
        &r,
        &mut g,
        actor,
        Command::Start {
            spy,
            mission: Mission::FomentUnrest,
            district: None,
        },
    );
    force_success(&mut g);
    g.turn += 8;
    let events = espionage::on_player_turn(&r, &mut g, actor);
    let city = g.cities.get(away).unwrap();
    assert_eq!(
        g.players.get(city.owner).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(city.loyalty, 100);
    assert_eq!(g.systems.espionage.spies[&spy].status, MissionState::Home);
    assert!(events.iter().any(|s| s.contains("rebelled")));
}

#[test]
fn standard_spy_cards_apply_through_policy_loadouts_and_hide_defender_cryptography() {
    use c6_sim::Simulator;
    let (rules, mut game, spy, home, away, district) = fixture();
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    let p = game.players.get_mut(actor).unwrap();
    p.government = "democracy".into();
    p.government_history = c6_sim::government::initial_history(&p.government);
    p.last_adopted_government_by_tier = c6_sim::government::initial_tier_history(&rules, &p.government);
    p.civics
        .extend(["cold_war", "nuclear_program", "cultural_hegemony"].map(String::from));
    let p = game.players.get_mut(defender).unwrap();
    p.government = "democracy".into();
    p.government_history = c6_sim::government::initial_history(&p.government);
    p.last_adopted_government_by_tier = c6_sim::government::initial_tier_history(&rules, &p.government);
    p.civics.insert("cold_war".into());
    p.technologies
        .extend(["pottery", "animal_husbandry"].map(String::from));
    game.districts.get_mut(district).unwrap().kind = "campus".into();
    establish(&rules, &mut game, spy, away);
    let mut sim = Simulator {
        rules: std::sync::Arc::new(rules),
        game,
    };
    let mission = Mission::StealTechBoost;
    assert_eq!(
        espionage::success_probability(&sim.rules, &sim.game, spy, mission, Some(district)),
        37
    );
    configuration_fixture::select(&mut sim,
        actor,
        &[
                "cryptography",
                "machiavellianism",
                "nuclear_espionage",
                "future_counter_science",
            ],
    );
    assert_eq!(
        espionage::success_probability(&sim.rules, &sim.game, spy, mission, Some(district)),
        50
    );
    assert!(espionage::observe(&sim.rules, &sim.game, actor).unrestricted_promotions);
    sim.game.cities.get_mut(home).unwrap().production = Some(Production::Unit("spy".into()));
    assert_eq!(
        c6_sim::query::production_yield(&sim.rules, &sim.game, home, 100),
        150
    );
    let mut protected = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    protected.game.active_player = defender;
    configuration_fixture::select(&mut protected, defender, &["cryptography"]);
    // Both comparison arms use the same installed neutral fixture definitions.
    sim.rules = protected
        .rules.clone();
    let query_rules = sim.rules.clone();
    let estimate = |game: &Game| {
        espionage::success_probability(&query_rules, game, spy, mission, Some(district))
    };
    assert_eq!(estimate(&protected.game), estimate(&sim.game));
    assert_eq!(
        serde_json::to_value(espionage::observe(&protected.rules, &protected.game, actor)).unwrap(),
        serde_json::to_value(espionage::observe(&sim.rules, &sim.game, actor)).unwrap()
    );
    let seed = (0..1000)
        .find(|&seed| {
            let mut rng = c6_sim::rng::Rng::new(seed);
            // The defender's Cryptography moves the 50% estimate two steps down to 25%.
            if rng.below(100) != Some(25) {
                return false;
            }
            rng.below(2).unwrap();
            rng.below(100).unwrap() >= 20
        })
        .unwrap();
    for game in [&mut sim.game, &mut protected.game] {
        act(
            &sim.rules,
            game,
            actor,
            Command::Start {
                spy,
                mission,
                district: Some(district),
            },
        );
        assert!(
            matches!(game.systems.espionage.spies[&spy].status, MissionState::Active { due, .. } if due == game.turn + 6)
        );
        game.rng.gameplay = c6_sim::rng::Rng::new(seed);
        game.turn += 6;
        espionage::on_player_turn(&sim.rules, game, actor);
    }
    let boosted = |game: &Game| {
        let p = game.players.get(actor).unwrap();
        ["pottery", "animal_husbandry"]
            .into_iter()
            .filter(|key| p.boosted_techs.contains(*key))
            .count()
    };
    assert_eq!(boosted(&sim.game), 2);
    assert_eq!(boosted(&protected.game), 0);
    let mut failure_rng = c6_sim::rng::Rng::new(seed);
    failure_rng.below(100).unwrap();
    failure_rng.below(100).unwrap();
    assert_eq!(protected.game.rng.gameplay, failure_rng);
    let agent = &sim.game.systems.espionage.spies[&spy];
    let outside_sample = espionage::PROMOTIONS
        .into_iter()
        .find(|promotion| !agent.promotion_offers.contains(promotion))
        .unwrap();
    assert!(
        espionage::validate(
            &sim.rules,
            &sim.game,
            actor,
            &Command::Promote {
                spy,
                promotion: outside_sample
            }
        )
        .is_ok()
    );
}
