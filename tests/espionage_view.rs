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
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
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
        let tile = g.board.get_mut(plot).unwrap();
        tile.city = Some(city);
        tile.owner = Some(owner);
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
    let mut o = c6_sim::visibility::observe(r, g, actor).unwrap();
    o.domains.diplomacy = Some(c6_sim::diplomacy::observe_with_rules(r, g, actor));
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

#[test]
fn shared_assessment_agrees_on_commitments_duplicates_and_custom_restrictions() {
    let (r, mut g, spy, _, away, district) = fixture();
    let actor = PlayerId(0);
    establish(&r, &mut g, spy, away);
    let command = Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(district),
    };
    assert!(choices(&r, &g, actor).contains(&command));
    assert!(espionage::validate(&r, &g, actor, &command).is_ok());
    let other = g.units.insert(g.units.get(spy).unwrap().clone());
    g.players.get_mut(actor).unwrap().units.push(other);
    let mut duplicate = g.systems.espionage.spies[&spy].clone();
    duplicate.status = MissionState::Active {
        city: away,
        owner: PlayerId(1),
        mission: Mission::SiphonFunds,
        district: Some(district),
        due: g.turn + 8,
    };
    g.systems.espionage.spies.insert(other, duplicate);
    assert!(!choices(&r, &g, actor).contains(&command));
    assert_eq!(
        espionage::validate(&r, &g, actor, &command).unwrap_err(),
        "mission already assigned in this city"
    );
    g.systems.espionage.spies.get_mut(&other).unwrap().status = MissionState::Home;
    g.systems.congress.active.push(c6_sim::congress::Enactment {
        resolution: c6_sim::congress::Resolution::EspionagePact,
        side: c6_sim::congress::Side::B,
        target: c6_sim::congress::Target::Mission(Mission::SiphonFunds),
        expires: g.turn + 20,
    });
    assert!(!choices(&r, &g, actor).contains(&command));
    assert!(espionage::validate(&r, &g, actor, &command).is_err());
}

#[test]
fn observed_control_changes_suppress_missions_but_unseen_changes_remain_conditional() {
    let (r, mut g, spy, _, away, _) = fixture();
    let actor = PlayerId(0);
    establish(&r, &mut g, spy, away);
    let command = Command::Start {
        spy,
        mission: Mission::GainSources,
        district: None,
    };
    let before = c6_sim::visibility::observe(&r, &g, actor).unwrap();
    g.cities.get_mut(away).unwrap().owner = actor;
    assert_eq!(
        espionage::validate(&r, &g, actor, &command).unwrap_err(),
        "city control changed"
    );
    // The unchanged observer view cannot reveal a hidden transfer.
    let old_options = espionage::action_options(&r, &before);
    assert!(old_options.iter().any(|f| matches!(&f.choices, c6_sim::action_space::ActionFamily::Espionage(c) if c.contains(&command))));
    assert!(!choices(&r, &g, actor).contains(&command));
}

#[test]
fn engine_prepared_mission_and_snapshot_continuation_keep_rng_and_effects() {
    use c6_sim::{Command as EngineCommand, Simulator, systems::SystemCommand};
    let r = stock_ruleset();
    let g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(std::sync::Arc::new(r), g).unwrap();
    for actor in [PlayerId(0), PlayerId(1)] {
        sim.game.active_player = actor;
        let settler = sim
            .game
            .units
            .iter()
            .find(|(_, u)| u.owner == actor && u.kind == "settler")
            .unwrap()
            .0;
        sim.execute(
            actor,
            EngineCommand::FoundCity {
                settler,
                name: format!("City {}", actor.0),
            },
        )
        .unwrap();
    }
    sim.game.active_player = PlayerId(0);
    let away = sim.game.players.get(PlayerId(1)).unwrap().capital.unwrap();
    let home = sim.game.players.get(PlayerId(0)).unwrap().capital.unwrap();
    let host_plot = sim.game.cities.get(away).unwrap().plot;
    let district_plot = *sim
        .game
        .cities
        .get(away)
        .unwrap()
        .territory
        .iter()
        .find(|&&p| p != host_plot)
        .unwrap();
    let district = sim.game.districts.insert(District {
        city: away,
        kind: "commercial_hub".into(),
        plot: district_plot,
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(away)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(district_plot).unwrap().district = Some(district);
    let spy = sim.game.units.insert(Unit {
        owner: PlayerId(0),
        kind: "spy".into(),
        plot: sim.game.cities.get(home).unwrap().plot,
        hp: 100,
        ..Default::default()
    });
    let actor = sim.game.players.get_mut(PlayerId(0)).unwrap();
    actor.units.push(spy);
    actor.met.insert(PlayerId(1));
    actor
        .known_plots
        .insert(host_plot, sim.game.board.get(host_plot).unwrap().clone());
    establish(&sim.rules, &mut sim.game, spy, away);
    let snapshot = sim.snapshot_json().unwrap();
    let mut loaded = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let rng = serde_json::to_value(&sim.game.rng).unwrap();
    let command = EngineCommand::System(SystemCommand::Espionage(Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(district),
    }));
    sim.execute(PlayerId(0), command.clone()).unwrap();
    loaded.execute(PlayerId(0), command).unwrap();
    assert_eq!(rng, serde_json::to_value(&sim.game.rng).unwrap());
    assert!(
        matches!(sim.game.systems.espionage.spies[&spy].status, MissionState::Active { mission: Mission::SiphonFunds, district: Some(d), .. } if d == district)
    );
    for _ in 0..8 {
        sim.game.turn += 1;
        loaded.game.turn += 1;
        espionage::on_player_turn(&sim.rules, &mut sim.game, PlayerId(0));
        espionage::on_player_turn(&loaded.rules, &mut loaded.game, PlayerId(0));
    }
    assert_eq!(
        serde_json::to_value(&sim.game).unwrap(),
        serde_json::to_value(&loaded.game).unwrap()
    );
}

#[test]
fn friendship_and_alliance_restrictions_agree_without_revealing_hidden_targets() {
    let (r, mut g, spy, _, away, district) = fixture();
    let actor = PlayerId(0);
    establish(&r, &mut g, spy, away);
    g.diplomacy.relation_mut(actor, PlayerId(1)).friendship = true;
    let unrest = Command::Start {
        spy,
        mission: Mission::FomentUnrest,
        district: None,
    };
    let base = c6_sim::visibility::observe(&r, &g, actor).unwrap();
    assert!(base.domains.diplomacy.is_none());
    assert!(espionage::action_options(&r, &base).iter().any(|f|
        matches!(&f.choices, c6_sim::action_space::ActionFamily::Espionage(commands) if commands.contains(&unrest))
        && matches!(f.availability, c6_sim::action_space::Availability::Conditional { .. })
    ));
    assert!(!choices(&r, &g, actor).contains(&unrest));
    assert!(espionage::validate(&r, &g, actor, &unrest).is_err());
    // Reconnaissance authorizes an attempt even when the unseen district has vanished.
    g.districts.remove(district);
    let attempt = Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(district),
    };
    assert!(choices(&r, &g, actor).contains(&attempt));
    assert!(espionage::validate(&r, &g, actor, &attempt).is_ok());
    g.diplomacy.relation_mut(actor, PlayerId(1)).alliance = true;
    assert!(!choices(&r, &g, actor).contains(&attempt));
    assert!(espionage::validate(&r, &g, actor, &attempt).is_err());
    let travel = Command::Travel { spy, city: away };
    assert!(!choices(&r, &g, actor).contains(&travel));
    assert!(espionage::validate(&r, &g, actor, &travel).is_err());
}

#[test]
fn engine_prepared_travel_matches_domain_effects_and_rng_for_a_fresh_spy() {
    use c6_sim::{Command as EngineCommand, Simulator, systems::SystemCommand};
    let (r, g, spy, _, away, _) = fixture();
    let mut expected = g.clone();
    let command = Command::Travel { spy, city: away };
    espionage::validate(&r, &expected, PlayerId(0), &command).unwrap();
    espionage::apply(&r, &mut expected, PlayerId(0), command.clone());
    let mut sim = Simulator {
        rules: std::sync::Arc::new(r),
        game: g,
    };
    sim.execute(
        PlayerId(0),
        EngineCommand::System(SystemCommand::Espionage(command)),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&sim.game.systems.espionage).unwrap(),
        serde_json::to_value(&expected.systems.espionage).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&sim.game.rng).unwrap(),
        serde_json::to_value(&expected.rng).unwrap()
    );
    assert!(
        matches!(sim.game.systems.espionage.spies[&spy].status, MissionState::Traveling { city, owner: PlayerId(1), .. } if city == away)
    );
}

#[test]
fn city_state_suzerainty_and_city_center_guard_choices_share_admission() {
    let (r, mut g, spy, home, away, _) = fixture();
    let actor = PlayerId(0);
    let center = g.districts.insert(District {
        city: home,
        kind: "city_center".into(),
        plot: PlotId(0),
        ..Default::default()
    });
    g.cities.get_mut(home).unwrap().districts.push(center);
    establish(&r, &mut g, spy, home);
    let guard = Command::Start {
        spy,
        mission: Mission::Counterspy,
        district: Some(center),
    };
    assert!(choices(&r, &g, actor).contains(&guard));
    assert!(espionage::validate(&r, &g, actor, &guard).is_ok());
    g.players.get_mut(PlayerId(1)).unwrap().kind = PlayerKind::CityState;
    g.systems.diplomacy.city_states.insert(
        PlayerId(1),
        c6_sim::diplomacy::CityState {
            identity: c6_sim::diplomacy::CityStateIdentity::Geneva,
            category: c6_sim::diplomacy::CityStateCategory::Scientific,
            quests: Default::default(),
        },
    );
    establish(&r, &mut g, spy, away);
    let scandal = Command::Start {
        spy,
        mission: Mission::FabricateScandal,
        district: None,
    };
    assert!(choices(&r, &g, actor).contains(&scandal));
    assert!(espionage::validate(&r, &g, actor, &scandal).is_ok());
    g.players
        .get_mut(actor)
        .unwrap()
        .envoys
        .insert(PlayerId(1), 3);
    assert!(!choices(&r, &g, actor).contains(&scandal));
    assert!(espionage::validate(&r, &g, actor, &scandal).is_err());
}

#[test]
fn many_fogged_agents_enumerate_only_mission_shaped_targets() {
    let (r, mut g, spy, _, away, district) = fixture();
    establish(&r, &mut g, spy, away);
    let mut o = c6_sim::visibility::observe(&r, &g, PlayerId(0)).unwrap();
    o.cities.clear();
    for n in 1000..11000 {
        o.known_tiles.insert(PlotId(n), Plot::default());
    }
    let mut agent = o.espionage.agents[&spy].clone();
    agent.intel = (1000..1256)
        .map(|n| espionage::DistrictIntel {
            district: DistrictId(n),
            kind: "unrelated_district".into(),
        })
        .collect();
    agent.intel.push(espionage::DistrictIntel {
        district,
        kind: "commercial_hub".into(),
    });
    o.espionage.agents.clear();
    for n in 0..32 {
        o.espionage.agents.insert(UnitId(1000 + n), agent.clone());
    }
    // Remove the original unit's automatic fresh-spy candidate.
    o.units.clear();
    let options = espionage::action_options(&r, &o);
    let starts: Vec<_> = options
        .iter()
        .flat_map(|f| match &f.choices {
            c6_sim::action_space::ActionFamily::Espionage(commands) => commands.as_slice(),
            _ => &[],
        })
        .filter(|c| matches!(c, Command::Start { .. }))
        .collect();
    assert_eq!(starts.len(), 32 * 5);
    assert_eq!(starts.iter().filter(|c| matches!(c, Command::Start { mission: Mission::SiphonFunds, district: Some(d), .. } if *d == district)).count(), 32);
    assert_eq!(
        serde_json::to_value(&options).unwrap(),
        serde_json::to_value(espionage::action_options(&r, &o)).unwrap()
    );
}
