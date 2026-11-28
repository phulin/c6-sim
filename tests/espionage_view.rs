use c6_sim::model::DistrictKind;
use c6_sim::{
    action_space::{ActionFamily, Availability, Family},
    content::stock_ruleset,
    espionage::{
        self, Command, EscapeRoute, Journey, Mission, MissionState, Promotion, TravelMode,
        TravelQuote, TravelQuoteCertainty,
    },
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
        let center = g.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..Default::default()
        });
        g.cities.get_mut(city).unwrap().districts.push(center);
        let p = g.players.get_mut(owner).unwrap();
        p.cities.push(city);
        p.capital = Some(city);
        let tile = g.board.get_mut(plot).unwrap();
        tile.city = Some(city);
        tile.owner = Some(owner);
        tile.district = Some(center);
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
        movement: c6_sim::MovementPoints::ONE,
        ..Default::default()
    });
    g.players.get_mut(a).unwrap().units.push(spy);
    let district = g.districts.insert(District {
        city: away,
        kind: DistrictKind::CommercialHub,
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
    let MissionState::Traveling { due, .. } = g.systems.espionage.spies[&spy].status else {
        panic!("travel should lock a due turn");
    };
    g.turn = due;
    espionage::on_player_turn(r, g, PlayerId(0));
}
fn at_actor(rules: &Ruleset, game: &Game, actor: PlayerId) -> c6_sim::Simulator {
    let mut game = game.clone();
    game.active_player = actor;
    c6_sim::Simulator {
        rules: rules.clone().into(),
        game,
    }
}

fn families(view: &c6_sim::player_view::PlayerView<'_>) -> Vec<Family> {
    view.espionage_spies()
        .flat_map(|spy| view.espionage_options(spy))
        .collect()
}

fn orders(family: &Family) -> &[Command] {
    let ActionFamily::Espionage(orders) = &family.choices else {
        panic!("expected an espionage family");
    };
    orders
}

fn choices(r: &Ruleset, g: &Game, actor: PlayerId) -> Vec<Command> {
    families(&at_actor(r, g, actor).player_view().unwrap())
        .iter()
        .flat_map(orders)
        .cloned()
        .collect()
}

fn travel_quote(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    spy: UnitId,
    city: CityId,
) -> TravelQuote {
    at_actor(rules, game, actor)
        .player_view()
        .unwrap()
        .spy_travel_quote(spy, city)
        .unwrap()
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
        kind: DistrictKind::Campus,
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
    establish(&r, &mut g, spy, away);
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
fn stock_escape_popup_discloses_exact_completed_route_districts() {
    let (r, mut g, spy, _, away, hub) = fixture();
    let mut transports = Vec::new();
    for (plot, kind) in [
        (PlotId(7), DistrictKind::Harbor),
        (PlotId(8), DistrictKind::Aerodrome),
    ] {
        let d = g.districts.insert(District {
            city: away,
            kind: kind.into(),
            plot,
            ..Default::default()
        });
        g.cities.get_mut(away).unwrap().districts.push(d);
        transports.push(d);
    }
    establish(&r, &mut g, spy, away);
    g.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::EscapeChoice {
        city: away,
        captor: PlayerId(1),
    };
    let sim = at_actor(&r, &g, PlayerId(0));
    let view = sim.player_view().unwrap();
    let families = view.espionage_options(spy);
    assert!(
        view.obligations()
            .contains(&c6_sim::engine::Obligation::SpyEscape(spy))
    );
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
    let harbor = transports[0];
    let aerodrome = transports[1];
    g.districts.get_mut(hub).unwrap().pillaged = true;
    g.districts.get_mut(aerodrome).unwrap().construction =
        c6_sim::production::ConstructionStatus::Placed;
    g.districts.get_mut(harbor).unwrap().kind = DistrictKind::Cothon;
    let commands = choices(&r, &g, PlayerId(0));
    for (route, expected) in [
        (EscapeRoute::Foot, true),
        (EscapeRoute::Vehicle, true),
        (EscapeRoute::Boat, false),
        (EscapeRoute::Air, false),
    ] {
        let escape = Command::Escape { spy, route };
        assert_eq!(commands.contains(&escape), expected);
        assert_eq!(
            espionage::validate(&r, &g, PlayerId(0), &escape).is_ok(),
            expected
        );
    }
    g.districts.get_mut(hub).unwrap().kind = DistrictKind::Suguba;
    g.districts.get_mut(harbor).unwrap().kind = DistrictKind::RoyalNavyDockyard;
    assert_eq!(
        choices(&r, &g, PlayerId(0)),
        vec![Command::Escape {
            spy,
            route: EscapeRoute::Foot
        }]
    );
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
    let mut sim = c6_sim::Simulator {
        rules: r.into(),
        game: g,
    };
    let options = |sim: &c6_sim::Simulator| {
        let view = sim.player_view().unwrap();
        assert_eq!(view.espionage_spies().collect::<Vec<_>>(), [spy]);
        view.espionage_options(spy)
            .into_iter()
            .map(|family| {
                (
                    orders(&family).to_vec(),
                    family.availability,
                    family.resolves,
                )
            })
            .collect::<Vec<_>>()
    };
    let baseline = options(&sim);
    let defender = sim.game.units.insert(Unit {
        owner: PlayerId(1),
        kind: "spy".into(),
        plot: PlotId(5),
        hp: 100,
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .units
        .push(defender);
    let mut guard = sim.game.systems.espionage.spies[&spy].clone();
    guard.owner = PlayerId(1);
    guard.level = 3;
    guard.promotions = [Promotion::Seduction].into();
    guard.status = MissionState::Active {
        city: away,
        owner: PlayerId(1),
        mission: Mission::Counterspy,
        district: Some(district),
        due: sim.game.turn + 16,
    };
    sim.game.systems.espionage.spies.insert(defender, guard);
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .gold
        .set_cents(999999);
    let before = serde_json::to_value(&sim.game).unwrap();
    assert_eq!(baseline, options(&sim));
    assert_eq!(
        before,
        serde_json::to_value(&sim.game).unwrap(),
        "queries do not mutate game or RNG"
    );
    sim.game = serde_json::from_value(before).unwrap();
    assert_eq!(baseline, options(&sim));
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
fn ownership_by_the_spy_owner_suppresses_the_foreign_mission() {
    let (r, mut g, spy, _, away, _) = fixture();
    let actor = PlayerId(0);
    establish(&r, &mut g, spy, away);
    let command = Command::Start {
        spy,
        mission: Mission::GainSources,
        district: None,
    };
    assert!(choices(&r, &g, actor).contains(&command));
    g.cities.get_mut(away).unwrap().owner = actor;
    assert_eq!(
        espionage::validate(&r, &g, actor, &command).unwrap_err(),
        "city control changed"
    );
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
        kind: DistrictKind::CommercialHub,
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
        movement: c6_sim::MovementPoints::ONE,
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
fn recruit_partisans_blocks_both_neighborhoods_until_repair_with_no_deployment() {
    use c6_sim::{
        Command as EngineCommand, Simulator, geography,
        systems::SystemCommand,
        tactics::{RepairTarget, repair_cost},
    };
    let (rules, mut game, waiting_spy, home, away, target) = fixture();
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    let target_plot = game.districts.get(target).unwrap().plot;
    game.districts.get_mut(target).unwrap().kind = DistrictKind::Neighborhood;
    game.board.get_mut(target_plot).unwrap().district = Some(target);
    let second_plot = PlotId(4);
    let second = game.districts.insert(District {
        city: away,
        kind: DistrictKind::Neighborhood,
        plot: second_plot,
        ..Default::default()
    });
    game.cities.get_mut(away).unwrap().districts.push(second);
    game.board.get_mut(second_plot).unwrap().district = Some(second);

    let neighbors: Vec<_> = game
        .board
        .neighbors(target_plot)
        .into_iter()
        .filter(|&plot| game.board.get(plot).unwrap().city.is_none())
        .collect();
    let [occupied, wonder, water @ ..] = neighbors.as_slice() else {
        panic!("Neighborhood requires adjacent deployment blockers");
    };
    let warrior = game.units.insert(Unit {
        owner: defender,
        plot: *occupied,
        kind: "warrior".into(),
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(defender).unwrap().units.push(warrior);
    game.systems.geography.wonders.insert(
        geography::WonderId(u32::MAX),
        geography::WonderInstance {
            kind: geography::NaturalWonder::TsingyDeBemaraha,
            tiles: [*wonder].into(),
        },
    );
    for &plot in water {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }

    let active_spy = game.units.insert(Unit {
        owner: actor,
        plot: game.cities.get(home).unwrap().plot,
        kind: "spy".into(),
        hp: 100,
        movement: c6_sim::MovementPoints::ONE,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(active_spy);
    establish(&rules, &mut game, waiting_spy, away);
    establish(&rules, &mut game, active_spy, away);
    let start = |spy, district| Command::Start {
        spy,
        mission: Mission::RecruitPartisans,
        district: Some(district),
    };
    let command = |choice| EngineCommand::System(SystemCommand::Espionage(choice));
    let waiting_choices = [start(waiting_spy, target), start(waiting_spy, second)];
    let mut sim = Simulator {
        rules: std::sync::Arc::new(rules),
        game,
    };
    assert!(
        waiting_choices
            .iter()
            .all(|choice| choices(&sim.rules, &sim.game, actor).contains(choice))
    );
    sim.execute(actor, command(start(active_spy, target)))
        .unwrap();
    let MissionState::Active { due, .. } = sim.game.systems.espionage.spies[&active_spy].status
    else {
        panic!("Recruit Partisans did not begin");
    };
    sim.game.rng.gameplay = (0..1000)
        .map(c6_sim::rng::Rng::new)
        .find(|rng| rng.clone().below(216).unwrap() == 215)
        .unwrap();
    sim.game.turn = due - 1;
    assert!(espionage::on_player_turn(&sim.rules, &mut sim.game, actor).is_empty());
    assert!(!sim.game.districts.get(target).unwrap().pillaged);
    sim.game.turn = due;
    let events = espionage::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert!(
        events
            .iter()
            .any(|event| event.contains("success=true, detected=false")),
        "{events:?}"
    );
    assert!(sim.game.districts.get(target).unwrap().pillaged);
    assert!(!sim.game.districts.get(second).unwrap().pillaged);
    assert_eq!(sim.game.units.len(), 3);
    assert_eq!(sim.game.units.get(active_spy).unwrap().hp, 100);
    assert_eq!(
        sim.game.systems.espionage.spies[&active_spy].status,
        MissionState::Ready {
            city: away,
            owner: defender
        }
    );
    for refresh in [false, true] {
        if refresh {
            sim.game.turn += 1;
            espionage::on_player_turn(&sim.rules, &mut sim.game, actor);
        }
        let offered = choices(&sim.rules, &sim.game, actor);
        for choice in &waiting_choices {
            assert!(!offered.contains(choice));
            assert!(sim.execute(actor, command(choice.clone())).is_err());
        }
    }

    let repair = RepairTarget::District(target);
    sim.game.active_player = defender;
    sim.execute(
        defender,
        EngineCommand::SetProduction {
            city: away,
            production: Production::Repair(repair.clone()),
        },
    )
    .unwrap();
    let cost = repair_cost(&sim.rules, &sim.game, away, &repair).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, away, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        away,
        &mut vec![]
    ));
    assert!(!sim.game.districts.get(target).unwrap().pillaged);
    sim.game.active_player = actor;
    sim.game.turn += 1;
    espionage::on_player_turn(&sim.rules, &mut sim.game, actor);
    let offered = choices(&sim.rules, &sim.game, actor);
    for choice in waiting_choices {
        assert!(offered.contains(&choice));
        sim.validate(actor, &command(choice)).unwrap();
    }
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
    assert!(choices(&r, &g, actor).contains(&unrest));
    assert!(espionage::validate(&r, &g, actor, &unrest).is_ok());
    let mut authored_rules = r.clone();
    authored_rules.id = "authored_spy_restrictions".into();
    let mut authored_game = g.clone();
    authored_game.ruleset_id = authored_rules.id.clone();
    assert!(!choices(&authored_rules, &authored_game, actor).contains(&unrest));
    assert!(espionage::validate(&authored_rules, &authored_game, actor, &unrest).is_err());
    let attempt = Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(district),
    };
    assert!(choices(&r, &g, actor).contains(&attempt));
    assert!(espionage::validate(&r, &g, actor, &attempt).is_ok());

    // The observed choice still depends on target availability.
    let mut changed = g.clone();
    changed.districts.remove(district);
    let hidden = at_actor(&r, &changed, actor);
    let view = hidden.player_view().unwrap();
    assert!(view.espionage_options(spy).iter().any(|family| {
        orders(family).contains(&attempt)
            && matches!(family.availability, Availability::Conditional { .. })
    }));
    assert!(espionage::validate(&r, &changed, actor, &attempt).is_err());

    g.diplomacy.relation_mut(actor, PlayerId(1)).alliance = true;
    assert!(!choices(&r, &g, actor).contains(&unrest));
    assert!(espionage::validate(&r, &g, actor, &unrest).is_err());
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
    let center = g.board.get(PlotId(0)).unwrap().district.unwrap();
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
fn stock_counterspy_menu_omits_occupied_plots_but_allows_explicit_assignments() {
    let (rules, mut game, spy, home, _, _) = fixture();
    let actor = PlayerId(0);
    establish(&rules, &mut game, spy, home);
    let center_plot = game.cities.get(home).unwrap().plot;
    let center = game.board.get(center_plot).unwrap().district.unwrap();
    game.districts.get_mut(center).unwrap().pillaged = true;
    let guard = |spy, district| Command::Start {
        spy,
        mission: Mission::Counterspy,
        district,
    };
    assert!(choices(&rules, &game, actor).contains(&guard(spy, Some(center))));
    assert!(!choices(&rules, &game, actor).contains(&guard(spy, None)));

    act(&rules, &mut game, actor, guard(spy, None));
    let second = game.units.insert(Unit {
        owner: actor,
        kind: "spy".into(),
        plot: center_plot,
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(second);
    espionage::on_player_turn(&rules, &mut game, actor);
    game.systems
        .espionage
        .spies
        .get_mut(&second)
        .unwrap()
        .status = MissionState::Ready {
        city: home,
        owner: actor,
    };
    let MissionState::Active { due, .. } = game.systems.espionage.spies[&spy].status else {
        panic!("Counterspy must be active");
    };
    game.turn = due;
    let explicit = guard(second, Some(center));
    assert!(!choices(&rules, &game, actor).contains(&explicit));
    assert!(espionage::validate(&rules, &game, actor, &explicit).is_ok());
    let sim = at_actor(&rules, &game, actor);
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&engine_order(explicit.clone()))
            .unwrap()
    );

    game.systems.air.fallout.insert(center_plot, game.turn + 1);
    assert!(espionage::validate(&rules, &game, actor, &explicit).is_err());
    let sim = at_actor(&rules, &game, actor);
    assert!(
        !sim.player_view()
            .unwrap()
            .allows(&engine_order(explicit))
            .unwrap()
    );
}

#[test]
fn many_fogged_agents_enumerate_only_mission_shaped_targets() {
    let (r, mut g, spy, _, away, district) = fixture();
    establish(&r, &mut g, spy, away);
    let mut agent = g.systems.espionage.spies[&spy].clone();
    agent.intel = (1000..1256)
        .map(|n| espionage::DistrictIntel {
            district: DistrictId(n),
            kind: DistrictKind::Aerodrome,
        })
        .collect();
    agent.intel.push(espionage::DistrictIntel {
        district,
        kind: DistrictKind::CommercialHub,
    });
    let actor = PlayerId(0);
    g.players.get_mut(actor).unwrap().visible.clear();
    g.players.get_mut(actor).unwrap().known_plots.clear();
    *g.systems.espionage.spies.get_mut(&spy).unwrap() = agent.clone();
    let unit = g.units.get(spy).unwrap().clone();
    for _ in 1..32 {
        let id = g.units.insert(unit.clone());
        g.players.get_mut(actor).unwrap().units.push(id);
        g.systems.espionage.spies.insert(id, agent.clone());
    }
    let options = choices(&r, &g, actor);
    let starts: Vec<_> = options
        .iter()
        .filter(|c| matches!(c, Command::Start { .. }))
        .collect();
    assert_eq!(starts.len(), 32 * 5);
    assert_eq!(starts.iter().filter(|c| matches!(c, Command::Start { mission: Mission::SiphonFunds, district: Some(d), .. } if *d == district)).count(), 32);
    assert_eq!(options, choices(&r, &g, actor));
}

fn travel_fixture() -> (Ruleset, Game, UnitId, CityId, CityId, DistrictId) {
    let (rules, mut game, spy, home, away, commercial) = fixture();
    let actor = PlayerId(0);
    let target = PlotId(10);
    game.board.wrap_x = false;
    let previous = game.cities.get(away).unwrap().plot;
    let city_tile = std::mem::take(game.board.get_mut(previous).unwrap());
    *game.board.get_mut(target).unwrap() = city_tile.clone();
    game.cities.get_mut(away).unwrap().plot = target;
    game.districts
        .get_mut(city_tile.district.unwrap())
        .unwrap()
        .plot = target;
    let player = game.players.get_mut(actor).unwrap();
    player.known_plots.clear();
    player.visible.clear();
    player.known_plots.insert(target, city_tile);
    (rules, game, spy, home, away, commercial)
}

#[test]
fn stock_travel_forecast_uses_disclosed_destination_districts_and_game_speed() {
    use c6_sim::{Simulator, production::ConstructionStatus};

    let (rules, mut game, spy, home, away, hub) = travel_fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    game.systems.environment.speed_percent = 50;
    let harbor_plot = PlotId(11);
    let harbor = game.districts.insert(District {
        city: away,
        plot: harbor_plot,
        kind: DistrictKind::Cothon,
        pillaged: true,
        ..Default::default()
    });
    let airport_plot = PlotId(12);
    let airport = game.districts.insert(District {
        city: away,
        plot: airport_plot,
        kind: DistrictKind::Aerodrome,
        construction: ConstructionStatus::Placed,
        ..Default::default()
    });
    game.cities
        .get_mut(away)
        .unwrap()
        .districts
        .extend([harbor, airport]);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let travel = engine_order(Command::Travel { spy, city: away });
    let quote = |sim: &Simulator, city| sim.player_view().unwrap().spy_travel_quote(spy, city);
    let forecast = |mode, transport_turns, establishment_turns, certainty| {
        Some(TravelQuote {
            mode,
            transport_turns,
            establishment_turns,
            certainty,
        })
    };
    let estimate = TravelQuoteCertainty::Estimate;
    let exact = TravelQuoteCertainty::Exact;
    assert_eq!(
        quote(&sim, home),
        forecast(TravelMode::CityCenter, 2, 0, exact)
    );
    assert_eq!(
        quote(&sim, away),
        forecast(TravelMode::CityCenter, 2, 1, estimate)
    );
    assert!(sim.player_view().unwrap().allows(&travel).unwrap());

    let hub_plot = sim.game.districts.get(hub).unwrap().plot;
    sim.game.districts.get_mut(hub).unwrap().kind = DistrictKind::Suguba;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(hub_plot);
    assert_eq!(
        quote(&sim, away),
        forecast(TravelMode::CommercialHub, 1, 1, estimate)
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .extend([harbor_plot, airport_plot]);
    assert_eq!(
        quote(&sim, away),
        forecast(TravelMode::Harbor, 1, 1, estimate)
    );
    sim.game.districts.get_mut(airport).unwrap().construction = ConstructionStatus::Complete;
    assert_eq!(
        quote(&sim, away),
        forecast(TravelMode::Aerodrome, 0, 1, exact)
    );

    sim.game.players.get_mut(actor).unwrap().team = Some(1);
    sim.game.players.get_mut(rival).unwrap().team = Some(1);
    let assert_unavailable = |sim: &Simulator| {
        let view = sim.player_view().unwrap();
        assert!(quote(sim, away).is_none());
        assert!(!view.allows(&travel).unwrap());
        assert!(
            !choices(&sim.rules, &sim.game, actor).contains(&Command::Travel { spy, city: away })
        );
        assert!(sim.validate(actor, &travel).is_err());
    };
    assert_unavailable(&sim);
    assert!(quote(&sim, home).is_some());
    sim.game.players.get_mut(rival).unwrap().team = None;
    sim.game.units.get_mut(spy).unwrap().movement = c6_sim::MovementPoints::ZERO;
    assert_unavailable(&sim);
    assert!(quote(&sim, home).is_none());
}

#[test]
fn travel_quotes_use_known_road_sea_and_air_access() {
    let (mut rules, mut game, spy, home, away, _) = travel_fixture();
    rules.id = "authored-travel".into();
    game.ruleset_id = rules.id.clone();
    let actor = PlayerId(0);
    let quote = |game: &Game| travel_quote(&rules, game, actor, spy, away);
    let foot = quote(&game);
    assert_eq!(foot.mode, TravelMode::Foot);
    assert_eq!(foot.transport_turns, 2);
    assert_eq!(foot.establishment_turns, 2);

    for i in 1..10 {
        let plot = PlotId(i);
        let tile = game.board.get_mut(plot).unwrap();
        tile.road = c6_sim::RouteTier::Ancient;
        game.players
            .get_mut(actor)
            .unwrap()
            .known_plots
            .insert(plot, tile.clone());
    }
    let road = quote(&game);
    assert_eq!(road.mode, TravelMode::Road);
    assert_eq!(road.transport_turns, 1);
    game.board.get_mut(PlotId(4)).unwrap().route_pillaged = true;
    assert_eq!(quote(&game), road);
    let mut ignorant = game.clone();
    act(
        &rules,
        &mut ignorant,
        actor,
        Command::Travel { spy, city: away },
    );
    assert!(matches!(ignorant.systems.espionage.spies[&spy].status,
        MissionState::Traveling { journey: Some(Journey::WithArrival { mode, arrival_turn }), .. }
        if mode == road.mode && arrival_turn == game.turn + road.transport_turns));
    game.players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(PlotId(4));
    assert_eq!(quote(&game), foot);

    let water = game.board.width;
    for plot in [PlotId(water), PlotId(water + 10)] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Ocean;
        game.players
            .get_mut(actor)
            .unwrap()
            .known_plots
            .insert(plot, tile.clone());
    }
    assert_eq!(quote(&game), foot);
    for i in 1..10 {
        game.board.get_mut(PlotId(water + i)).unwrap().terrain = Terrain::Ocean;
    }
    assert_eq!(quote(&game), foot);
    for i in 1..10 {
        let plot = PlotId(water + i);
        let tile = game.board.get(plot).unwrap().clone();
        game.players
            .get_mut(actor)
            .unwrap()
            .known_plots
            .insert(plot, tile);
    }
    let sea = quote(&game);
    assert_eq!(sea.mode, TravelMode::Sea);
    assert_eq!(sea.transport_turns, 1);
    for (city, plot) in [(home, PlotId(11)), (away, PlotId(12))] {
        let airport = game.districts.insert(District {
            city,
            plot,
            kind: DistrictKind::Aerodrome,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(airport);
    }
    assert_eq!(quote(&game).mode, TravelMode::Sea);
    game.players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(PlotId(12));
    assert_eq!(quote(&game).mode, TravelMode::Air);
    assert!(
        at_actor(&rules, &game, PlayerId(1))
            .player_view()
            .unwrap()
            .spy_travel_quote(spy, away)
            .is_none()
    );

    let onward = PlotId(14);
    let third = game.cities.insert(City {
        plot: onward,
        owner: PlayerId(1),
        ..Default::default()
    });
    let known = game.board.get_mut(onward).unwrap();
    known.city = Some(third);
    known.owner = Some(PlayerId(1));
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(onward, known.clone());
    assert_eq!(
        travel_quote(&rules, &game, actor, spy, third).transport_turns,
        3
    );
    act(
        &rules,
        &mut game,
        actor,
        Command::Travel { spy, city: away },
    );
    game.turn += 3;
    espionage::on_player_turn(&rules, &mut game, actor);
    assert_eq!(
        travel_quote(&rules, &game, actor, spy, third).transport_turns,
        1
    );
}

#[test]
fn travel_commitment_locks_arrival_and_establishment_across_save_resume() {
    use c6_sim::{Command as EngineCommand, Simulator, systems::SystemCommand};

    let (mut rules, mut game, spy, _, away, district) = travel_fixture();
    rules.id = "authored-travel".into();
    game.ruleset_id = rules.id.clone();
    let actor = PlayerId(0);
    game.systems.environment.speed_percent = 67;
    let quote = travel_quote(&rules, &game, actor, spy, away);
    assert_eq!(
        quote,
        TravelQuote {
            mode: TravelMode::Foot,
            transport_turns: 2,
            establishment_turns: 1,
            certainty: TravelQuoteCertainty::Estimate,
        }
    );
    let start = Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(district),
    };
    let travel = Command::Travel { spy, city: away };
    let mut sim = Simulator {
        rules: std::sync::Arc::new(rules),
        game,
    };
    sim.execute(
        actor,
        EngineCommand::System(SystemCommand::Espionage(travel.clone())),
    )
    .unwrap();
    let status = sim.game.systems.espionage.spies[&spy].status.clone();
    let MissionState::Traveling {
        due,
        journey:
            Some(
                journey @ Journey::WithArrival {
                    arrival_turn: arrival,
                    ..
                },
            ),
        ..
    } = status
    else {
        panic!("{status:?}")
    };
    assert_eq!(
        serde_json::to_value(journey).unwrap(),
        serde_json::json!({"mode": "Foot", "arrival_turn": arrival})
    );
    assert_eq!(arrival, sim.game.turn + quote.transport_turns);
    assert_eq!(due, arrival + quote.establishment_turns);
    assert!(espionage::validate(&sim.rules, &sim.game, actor, &travel).is_err());

    let mut invalid = sim.game.clone();
    if let MissionState::Traveling { due, .. } = &mut invalid
        .systems
        .espionage
        .spies
        .get_mut(&spy)
        .unwrap()
        .status
    {
        *due = arrival - 1;
    }
    assert!(espionage::validate_state(&sim.rules, &invalid).is_err());

    let mut game: Game = serde_json::from_value(serde_json::to_value(sim.game).unwrap()).unwrap();
    game.systems.environment.speed_percent = 300;
    game.turn = arrival;
    espionage::on_player_turn(&sim.rules, &mut game, actor);
    assert!(matches!(game.systems.espionage.spies[&spy].status,
        MissionState::Establishing { city, due: locked, journey: leg, .. }
        if city == away && locked == due && leg == journey));
    assert!(game.systems.espionage.spies[&spy].intel.is_empty());
    assert!(!choices(&sim.rules, &game, actor).contains(&start));
    assert!(espionage::validate(&sim.rules, &game, actor, &start).is_err());
    espionage::validate_state(&sim.rules, &game).unwrap();

    let mut resumed: Game = serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
    resumed.turn = due;
    espionage::on_player_turn(&sim.rules, &mut resumed, actor);
    assert!(choices(&sim.rules, &resumed, actor).contains(&start));
    assert!(espionage::validate(&sim.rules, &resumed, actor, &start).is_ok());

    game.diplomacy.relation_mut(actor, PlayerId(1)).alliance = true;
    espionage::reconcile(&sim.rules, &mut game);
    assert_eq!(
        game.systems.espionage.spies[&spy].status,
        MissionState::Home
    );
}

#[test]
fn disguise_and_bodyguard_of_lies_waive_only_establishment() {
    use c6_sim::environment::{Age, Dedication};
    let (rules, mut game, spy, _, away, district) = travel_fixture();
    let actor = PlayerId(0);
    game.players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(game.districts.get(district).unwrap().plot);
    let quote = |game: &Game| travel_quote(&rules, game, actor, spy, away);
    espionage::on_player_turn(&rules, &mut game, actor);
    let baseline = quote(&game);
    {
        let agent = game.systems.espionage.spies.get_mut(&spy).unwrap();
        agent.level = 1;
        agent.promotions.insert(Promotion::Disguise);
    }
    let waived = TravelQuote {
        establishment_turns: 0,
        ..baseline
    };
    assert_eq!(quote(&game), waived);
    game.systems
        .espionage
        .spies
        .get_mut(&spy)
        .unwrap()
        .promotions
        .clear();
    let era = game.systems.environment.eras.entry(actor).or_default();
    era.age = Age::Golden;
    era.dedications.insert(Dedication::BodyguardOfLies);
    assert_eq!(quote(&game), waived);
    act(
        &rules,
        &mut game,
        actor,
        Command::Travel { spy, city: away },
    );
    game.turn += waived.transport_turns;
    espionage::on_player_turn(&rules, &mut game, actor);
    assert!(
        matches!(game.systems.espionage.spies[&spy].status, MissionState::Ready { city, .. } if city == away)
    );
}

#[test]
fn old_travel_snapshots_finish_at_their_original_due_turn() {
    let (rules, mut game, spy, _, away, _) = travel_fixture();
    let actor = PlayerId(0);
    espionage::on_player_turn(&rules, &mut game, actor);
    let due = game.turn + 3;
    let previous =
        serde_json::json!({"Traveling": {"city": away, "owner": PlayerId(1), "due": due}});
    game.systems.espionage.spies.get_mut(&spy).unwrap().status =
        serde_json::from_value(previous).unwrap();
    game.turn = due - 1;
    espionage::on_player_turn(&rules, &mut game, actor);
    assert!(matches!(
        game.systems.espionage.spies[&spy].status,
        MissionState::Traveling { journey: None, .. }
    ));
    game.turn = due;
    espionage::on_player_turn(&rules, &mut game, actor);
    assert!(
        matches!(game.systems.espionage.spies[&spy].status, MissionState::Ready { city, .. } if city == away)
    );
}

fn engine_order(order: Command) -> c6_sim::Command {
    c6_sim::Command::System(c6_sim::systems::SystemCommand::Espionage(order))
}

fn assert_borrowed_spy_parity(sim: &c6_sim::Simulator, spy: UnitId, denied: &[Command]) {
    let view = sim.player_view().unwrap();
    let action_space = view.action_space().unwrap();
    let expected: Vec<_> = action_space
        .families
        .iter()
        .filter_map(|family| match &family.choices {
            ActionFamily::Espionage(orders) => Some((family, orders)),
            _ => None,
        })
        .flat_map(|(family, orders)| {
            orders.iter().filter_map(|order| {
                let matches_spy = match *order {
                    Command::Travel { spy: id, .. }
                    | Command::Start { spy: id, .. }
                    | Command::Recall { spy: id }
                    | Command::Escape { spy: id, .. }
                    | Command::Promote { spy: id, .. }
                    | Command::Release { spy: id } => id == spy,
                };
                let command = engine_order(order.clone());
                (matches_spy && action_space.contains(&command)).then_some((
                    command,
                    &family.availability,
                    &family.resolves,
                ))
            })
        })
        .collect();
    let borrowed = view.espionage_options(spy);
    let actual: Vec<_> = borrowed
        .iter()
        .flat_map(|family| {
            let ActionFamily::Espionage(orders) = &family.choices else {
                panic!("expected an espionage family");
            };
            orders.iter().map(|order| {
                let command = engine_order(order.clone());
                assert!(view.allows(&command).unwrap(), "{command:?}");
                (command, &family.availability, &family.resolves)
            })
        })
        .collect();
    assert_eq!(actual, expected);
    for order in denied {
        let command = engine_order(order.clone());
        assert!(!action_space.contains(&command), "{command:?}");
        assert!(!view.allows(&command).unwrap(), "{command:?}");
    }
}

#[test]
fn borrowed_relocations_and_missions_follow_current_and_remembered_control() {
    use c6_sim::Simulator;
    use std::sync::Arc;

    let (rules, game, spy, _, away, district) = travel_fixture();
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let actor = PlayerId(0);
    let target = sim.game.cities.get(away).unwrap().plot;
    let travel = Command::Travel { spy, city: away };
    let start = Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(district),
    };
    let facts = sim
        .game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .remove(&target)
        .unwrap();
    let unknown = sim.player_view().unwrap();
    assert_eq!(unknown.espionage_spies().collect::<Vec<_>>(), [spy]);
    assert!(unknown.spy_travel_quote(spy, away).is_none());
    assert_borrowed_spy_parity(&sim, spy, &[travel.clone(), start.clone()]);

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(target);
    let current = sim.player_view().unwrap();
    assert!(current.allows(&engine_order(travel.clone())).unwrap());
    let quote = TravelQuote {
        mode: TravelMode::CityCenter,
        transport_turns: 4,
        establishment_turns: 3,
        certainty: TravelQuoteCertainty::Estimate,
    };
    assert_eq!(current.spy_travel_quote(spy, away), Some(quote));
    assert_borrowed_spy_parity(&sim, spy, std::slice::from_ref(&start));

    let player = sim.game.players.get_mut(actor).unwrap();
    player.visible.remove(&target);
    player.known_plots.insert(target, facts);
    let remembered = sim.player_view().unwrap();
    assert!(remembered.allows(&engine_order(travel.clone())).unwrap());
    assert_eq!(remembered.spy_travel_quote(spy, away), Some(quote));
    assert_borrowed_spy_parity(&sim, spy, std::slice::from_ref(&start));

    establish(&sim.rules, &mut sim.game, spy, away);
    // A transfer to a third party outside sight is unknown to the spy.
    let barbarian = sim
        .game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::Barbarian).then_some(id))
        .unwrap();
    sim.game.cities.get_mut(away).unwrap().owner = barbarian;
    sim.game.board.get_mut(target).unwrap().owner = Some(barbarian);
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&engine_order(start.clone()))
            .unwrap()
    );
    assert!(espionage::validate(&sim.rules, &sim.game, actor, &start).is_err());
    assert_borrowed_spy_parity(&sim, spy, &[]);

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(target);
    assert_borrowed_spy_parity(&sim, spy, &[travel, start]);
}

#[test]
fn borrowed_escape_and_release_respect_actor_scope_and_preemption() {
    use c6_sim::{Simulator, engine::Obligation, systems::PendingCapture};
    use std::sync::Arc;

    let (rules, mut game, spy, home, away, _) = fixture();
    let actor = PlayerId(0);
    establish(&rules, &mut game, spy, away);
    let mut prisoner = game.systems.espionage.spies[&spy].clone();
    prisoner.owner = PlayerId(1);
    prisoner.status = MissionState::Captured { captor: actor };
    let prisoner_id = game.units.insert(Unit {
        owner: PlayerId(1),
        kind: "spy".into(),
        ..Unit::default()
    });
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .units
        .push(prisoner_id);
    game.systems.espionage.spies.insert(prisoner_id, prisoner);
    let s = game.systems.espionage.spies.get_mut(&spy).unwrap();
    s.status = MissionState::EscapeChoice {
        city: away,
        captor: PlayerId(1),
    };
    let harbor = game.districts.insert(District {
        city: away,
        kind: DistrictKind::Harbor,
        plot: PlotId(7),
        ..Default::default()
    });
    game.cities.get_mut(away).unwrap().districts.push(harbor);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let foot = Command::Escape {
        spy,
        route: EscapeRoute::Foot,
    };
    let air = Command::Escape {
        spy,
        route: EscapeRoute::Air,
    };
    let release = Command::Release { spy: prisoner_id };
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.espionage_spies().collect::<Vec<_>>(),
        [spy, prisoner_id]
    );
    assert!(view.obligations().contains(&Obligation::SpyEscape(spy)));
    assert!(view.end_turn_option().is_none());
    assert_eq!(
        view.spy_escape_options(spy),
        [
            foot.clone(),
            Command::Escape {
                spy,
                route: EscapeRoute::Vehicle
            },
            Command::Escape {
                spy,
                route: EscapeRoute::Boat
            }
        ]
    );
    assert!(view.spy_escape_options(prisoner_id).is_empty());
    assert!(view.allows(&engine_order(release.clone())).unwrap());
    assert_borrowed_spy_parity(&sim, spy, &[air, Command::Release { spy }]);
    assert_borrowed_spy_parity(&sim, prisoner_id, &[Command::Recall { spy: prisoner_id }]);

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("code_of_laws".into());
    assert!(
        sim.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert_borrowed_spy_parity(&sim, spy, std::slice::from_ref(&foot));
    assert_borrowed_spy_parity(&sim, prisoner_id, std::slice::from_ref(&release));

    sim.game.systems.pending_captures.insert(
        home,
        PendingCapture {
            captor: actor,
            previous_owner: PlayerId(1),
        },
    );
    let view = sim.player_view().unwrap();
    assert!(view.obligations().contains(&Obligation::CapturedCity(home)));
    assert!(view.spy_escape_options(spy).is_empty());
    assert_borrowed_spy_parity(&sim, spy, &[foot]);
    assert_borrowed_spy_parity(&sim, prisoner_id, &[release]);
}
