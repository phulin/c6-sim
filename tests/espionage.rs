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
        capital: true,
        hp: 200,
        ..Default::default()
    });
    let away = g.cities.insert(City {
        owner: b,
        founder: b,
        plot: PlotId(5),
        population: 5,
        capital: true,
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
    assert_eq!(g.systems.espionage.spies[&spy].sources_until, g.turn + 24);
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
            Mission::SiphonFunds => assert_eq!(g.players.get(PlayerId(1)).unwrap().gold, 5000),
            Mission::StealTechBoost => {
                let player = g.players.get(PlayerId(0)).unwrap();
                assert!(player.boosted_techs.contains("pottery"));
                assert_eq!(
                    player.research.invested("pottery"),
                    r.technologies["pottery"].cost * 40 / 100
                );
            }
            Mission::SabotageProduction => {
                assert!(g.districts.get(d).unwrap().pillaged);
                assert_eq!(c6_sim::production::progress(&g, away), 0);
            }
            Mission::BreachDam => assert_eq!(g.cities.get(away).unwrap().population, 4),
            Mission::RecruitPartisans => assert!(g.units.len() > unit_count),
            _ => assert!(g.districts.get(d).unwrap().pillaged),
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
    let probability = espionage::success_probability(&g, spy, Mission::StealTechBoost, Some(d));
    g.systems.espionage.spies.get_mut(&defender).unwrap().level = 3;
    assert_eq!(
        probability,
        espionage::success_probability(&g, spy, Mission::StealTechBoost, Some(d)),
        "estimated probability must not disclose counterspy rank"
    );
    assert!(
        !espionage::observe(&g, PlayerId(0))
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
        .insert("amphitheater".into());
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
        },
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
    assert_eq!(g.systems.culture.works[0].location.city, home);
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
