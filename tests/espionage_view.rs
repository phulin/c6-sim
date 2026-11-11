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
        hp: 200,
        ..Default::default()
    });
    let away = g.cities.insert(City {
        owner: b,
        founder: b,
        plot: PlotId(5),
        population: 5,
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
fn choices(r: &Ruleset, g: &Game, actor: PlayerId) -> Vec<Command> {
    let o = c6_sim::visibility::observe(r, g, actor).unwrap();
    espionage::action_options(r, &o)
        .into_iter()
        .flat_map(|f| {
            if let c6_sim::action_space::ActionFamily::Espionage(commands) = f.choices {
                commands
            } else {
                vec![]
            }
        })
        .collect()
}
#[test]
fn current_spy_decisions_include_remembered_travel_counterspy_and_promotions() {
    let (r, mut g, spy, home, away, district) = fixture();
    assert!(
        !g.players
            .get(PlayerId(0))
            .unwrap()
            .visible
            .contains(&PlotId(5))
    );
    assert!(choices(&r, &g, PlayerId(0)).contains(&Command::Travel { spy, city: away }));
    let owned_district = g.districts.insert(District {
        city: home,
        kind: "campus".into(),
        plot: PlotId(1),
        ..Default::default()
    });
    g.cities
        .get_mut(home)
        .unwrap()
        .districts
        .push(owned_district);
    establish(&r, &mut g, spy, home);
    let own = choices(&r, &g, PlayerId(0));
    assert!(own.contains(&Command::Recall { spy }));
    assert!(own.contains(&Command::Start {
        spy,
        mission: Mission::Counterspy,
        district: Some(owned_district)
    }));
    assert!(!own.iter().any(|c| matches!(
        c,
        Command::Start {
            mission: Mission::SiphonFunds,
            ..
        }
    )));
    act(&r, &mut g, PlayerId(0), Command::Travel { spy, city: away });
    g.turn += 3;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    let s = g.systems.espionage.spies.get_mut(&spy).unwrap();
    s.level = 1;
    s.promotion_pending = true;
    s.promotion_offers = [
        Promotion::AceDriver,
        Promotion::Polygraph,
        Promotion::Surveillance,
    ]
    .into();
    let foreign = choices(&r, &g, PlayerId(0));
    assert!(foreign.contains(&Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(district)
    }));
    assert!(foreign.contains(&Command::Start {
        spy,
        mission: Mission::GainSources,
        district: None
    }));
    assert!(foreign.contains(&Command::Start {
        spy,
        mission: Mission::ListeningPost,
        district: None
    }));
    assert_eq!(
        foreign
            .iter()
            .filter(|c| matches!(c, Command::Promote { .. }))
            .count(),
        3
    );
    assert!(foreign.contains(&Command::Promote {
        spy,
        promotion: Promotion::AceDriver
    }));
    assert!(!foreign.iter().any(|c| matches!(
        c,
        Command::Start {
            mission: Mission::Counterspy,
            ..
        }
    )));
}

#[test]
fn escape_routes_and_release_use_only_observed_state_and_tag_the_obligation() {
    let (r, mut g, spy, _, away, _) = fixture();
    for (plot, kind) in [(PlotId(7), "harbor"), (PlotId(8), "aerodrome")] {
        let d = g.districts.insert(District {
            city: away,
            kind: kind.into(),
            plot,
            ..Default::default()
        });
        g.cities.get_mut(away).unwrap().districts.push(d);
    }
    establish(&r, &mut g, spy, away);
    g.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::EscapeChoice {
        city: away,
        captor: PlayerId(1),
    };
    let o = c6_sim::visibility::observe(&r, &g, PlayerId(0)).unwrap();
    let families = espionage::action_options(&r, &o);
    assert!(
        families
            .iter()
            .any(|f| f.resolves == vec![c6_sim::engine::Obligation::SpyEscape(spy)])
    );
    let commands = choices(&r, &g, PlayerId(0));
    for route in [
        EscapeRoute::Foot,
        EscapeRoute::Vehicle,
        EscapeRoute::Boat,
        EscapeRoute::Air,
    ] {
        let escape = Command::Escape { spy, route };
        assert!(commands.contains(&escape));
        assert!(espionage::validate(&r, &g, PlayerId(0), &escape).is_ok());
    }
    assert!(!commands.contains(&Command::Recall { spy }));
    assert!(!commands.iter().any(|c| matches!(
        c,
        Command::Travel { .. } | Command::Start { .. } | Command::Promote { .. }
    )));
    g.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::Captured {
        captor: PlayerId(1),
    };
    assert!(choices(&r, &g, PlayerId(0)).is_empty());
    assert_eq!(choices(&r, &g, PlayerId(1)), vec![Command::Release { spy }]);
}

#[test]
fn counterspy_changes_do_not_change_view_options_or_rng_and_snapshots_continue() {
    let (r, mut g, spy, _, away, district) = fixture();
    establish(&r, &mut g, spy, away);
    let o = c6_sim::visibility::observe(&r, &g, PlayerId(0)).unwrap();
    let baseline = serde_json::to_value(espionage::action_options(&r, &o)).unwrap();
    let defender = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "spy".into(),
        plot: PlotId(5),
        hp: 100,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(1)).unwrap().units.push(defender);
    let mut guard = g.systems.espionage.spies[&spy].clone();
    guard.owner = PlayerId(1);
    guard.level = 3;
    guard.promotions = [Promotion::Seduction].into();
    guard.status = MissionState::Active {
        city: away,
        owner: PlayerId(1),
        mission: Mission::Counterspy,
        district: Some(district),
        due: g.turn + 16,
    };
    g.systems.espionage.spies.insert(defender, guard);
    g.players.get_mut(PlayerId(1)).unwrap().gold = 999999;
    let before = serde_json::to_value(&g).unwrap();
    let o = c6_sim::visibility::observe(&r, &g, PlayerId(0)).unwrap();
    assert_eq!(
        baseline,
        serde_json::to_value(espionage::action_options(&r, &o)).unwrap()
    );
    assert_eq!(
        before,
        serde_json::to_value(&g).unwrap(),
        "queries do not mutate game or RNG"
    );
    let loaded: Game = serde_json::from_value(before).unwrap();
    let loaded_view = c6_sim::visibility::observe(&r, &loaded, PlayerId(0)).unwrap();
    assert_eq!(
        baseline,
        serde_json::to_value(espionage::action_options(&r, &loaded_view)).unwrap()
    );
}
