use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
#[path = "support/owner_activation.rs"]
mod owner_activation;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use c6_sim::{
    action_space::{ActionFamily, Availability},
    air::{self, Base, Command, Device, Launcher, Target},
    content::stock_ruleset,
    diplomacy,
    engine::{Command as Core, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;
fn history(game: &Game, owner: u32, event: c6_sim::research_boosts::Historical) -> u32 {
    game.systems
        .research_boosts
        .players
        .get(&PlayerId(owner))
        .and_then(|h| h.counters.get(&event))
        .copied()
        .unwrap_or(0)
}
fn fixture() -> (Ruleset, Game) {
    fixture_with_players(2)
}
fn fixture_with_players(major_players: u32) -> (Ruleset, Game) {
    fixture_with_city_states(major_players, 0)
}
fn fixture_with_city_states(major_players: u32, city_states: u32) -> (Ruleset, Game) {
    let mut r = stock_ruleset();
    air::install_rules(&mut r);
    let mut g = new_game(
        &r,
        GameConfig {
            major_players,
            city_states,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.units = Default::default();
    g.cities = Default::default();
    g.districts = Default::default();
    g.systems.air = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.resources.insert("uranium".into(), 100);
        p.cities.clear();
        p.capital = None;
        p.capital_identity = None;
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    g.board.cliff_edges.clear();
    g.board.clear_rivers();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.systems.geography = Default::default();
    for p in &mut g.board.plots {
        *p = Plot::default();
    }
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (r, g)
}
fn unit(g: &mut Game, owner: u32, kind: &str, plot: u32) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot: PlotId(plot),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(10),
        attacks_remaining: 1,
        charges: 3,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn city(g: &mut Game, owner: u32, plot: u32) -> CityId {
    let id = g.cities.insert(City {
        owner: PlayerId(owner),
        founder: PlayerId(owner),
        plot: PlotId(plot),
        population: 8,
        hp: 200,
        territory: [PlotId(plot)].into(),
        ..Default::default()
    });
    legacy_fortifications::perimeter(g, id);
    g.players.get_mut(PlayerId(owner)).unwrap().cities.push(id);
    g.board.get_mut(PlotId(plot)).unwrap().city = Some(id);
    g.board.get_mut(PlotId(plot)).unwrap().owner = Some(PlayerId(owner));
    id
}
fn act(r: &Ruleset, g: &mut Game, c: Command) {
    air::validate(r, g, PlayerId(0), &c).unwrap();
    air::apply(r, g, PlayerId(0), c);
}
fn stock_silo(game: &mut Game) {
    let tile = game.board.get_mut(PlotId(0)).unwrap();
    tile.owner = Some(PlayerId(0));
    tile.improvement = Some(Improvement {
        kind: "missile_silo".into(),
        pillaged: false,
    });
    for project in [
        "manhattan_project",
        "operation_ivy",
        "build_nuclear_device",
        "build_thermonuclear_device",
    ] {
        air::on_project_completed(game, PlayerId(0), project);
    }
}
fn silo_launch(device: Device) -> Command {
    Command::Launch {
        launcher: Launcher::MissileSilo(PlotId(0)),
        device,
        plot: PlotId(3),
    }
}
fn engine_silo_launch(device: Device) -> Core {
    Core::System(SystemCommand::Air(silo_launch(device)))
}
fn nuclear_sim(rules: Ruleset, mut game: Game) -> Simulator {
    game.players.get_mut(PlayerId(0)).unwrap().research.selected = Some("pottery".into());
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .civic_research
        .selected = Some("code_of_laws".into());
    Simulator::new(Arc::new(rules), game).unwrap()
}
#[test]
fn capacity_rebase_carrier_transport_capture_and_snapshot() {
    let (r, mut g) = fixture();
    let home = city(&mut g, 0, 0);
    let carrier = unit(&mut g, 0, "aircraft_carrier", 2);
    let plane = unit(&mut g, 0, "fighter", 0);
    air::reconcile(&r, &mut g);
    assert_eq!(g.systems.air.aircraft[&plane].base, Base::City(home));
    assert!(!air::can_deploy(&r, &g, PlayerId(0), PlotId(0)));
    act(
        &r,
        &mut g,
        Command::Rebase {
            unit: plane,
            base: Base::Carrier(carrier),
        },
    );
    assert_eq!(g.units.get(plane).unwrap().plot, PlotId(2));
    assert_eq!(
        g.units.get(plane).unwrap().movement,
        c6_sim::MovementPoints::from_whole(0)
    );
    g.units.get_mut(carrier).unwrap().plot = PlotId(3);
    air::reconcile(&r, &mut g);
    assert_eq!(g.units.get(plane).unwrap().plot, PlotId(3));
    air::validate_state(&r, &g).unwrap();
    let json = serde_json::to_vec(&g).unwrap();
    let round: Game = serde_json::from_slice(&json).unwrap();
    assert_eq!(
        round.systems.air.aircraft[&plane],
        g.systems.air.aircraft[&plane]
    );
    g.units.get_mut(carrier).unwrap().owner = PlayerId(1);
    air::reconcile(&r, &mut g);
    assert!(!g.units.contains(plane));
    assert!(!g.systems.air.aircraft.contains_key(&plane));
}

#[test]
fn rebase_from_patrol_spends_movement_and_publishes_carrier_arrival() {
    let (mut sim, home, _) = recovery_fixture();
    let actor = PlayerId(0);
    let destination = PlotId(2);
    sim.game.board.get_mut(destination).unwrap().terrain = Terrain::Coast;
    let carrier = unit(&mut sim.game, actor.0, "aircraft_carrier", destination.0);
    let base = Base::Carrier(carrier);
    let plane = unit(&mut sim.game, actor.0, "fighter", 0);
    air::reconcile(&sim.rules, &mut sim.game);
    let patrol = PlotId(1);
    act(
        &sim.rules,
        &mut sim.game,
        Command::Patrol {
            unit: plane,
            plot: patrol,
        },
    );
    assert_eq!(sim.game.systems.air.aircraft[&plane].base, Base::City(home));
    assert_eq!(sim.game.systems.air.aircraft[&plane].patrol, Some(patrol));
    let aircraft = sim.game.units.get_mut(plane).unwrap();
    aircraft.movement = c6_sim::MovementPoints::ONE;
    aircraft.activity = UnitActivity::Idle;
    aircraft.standing_order = StandingOrder::Sleep;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&destination);

    let order = Core::System(SystemCommand::Air(Command::Rebase { unit: plane, base }));
    let view = sim.player_view().unwrap();
    assert!(view.allows(&order).unwrap());
    assert!(!view.is_visible(destination));
    sim.validate(actor, &order).unwrap();
    let rng = sim.game.rng.clone();
    let report = sim.execute(actor, order).unwrap();
    assert_eq!(report.next_player, Some(actor));
    assert!(report.movement.is_none());
    assert_eq!(
        report
            .events
            .iter()
            .filter(|event| event.as_str() == "air operation completed (approximate rules)")
            .count(),
        1
    );
    assert_eq!(
        sim.game.systems.air.aircraft[&plane],
        air::Aircraft { base, patrol: None }
    );
    let aircraft = sim.game.units.get(plane).unwrap();
    assert_eq!(aircraft.plot, destination);
    assert!(aircraft.movement.is_empty());
    assert_eq!(aircraft.activity, UnitActivity::Active);
    assert_eq!(
        aircraft.standing_order,
        StandingOrder::Waiting {
            activity: WaitingActivity::Heal,
            operation: None,
        }
    );
    assert_eq!(aircraft.recovery_eligible, Some(false));
    assert_eq!(aircraft.attacks_remaining, 1);
    assert_eq!(sim.game.rng, rng);
    assert!(sim.player_view().unwrap().is_visible(destination));
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn stock_rebase_uses_modified_range_and_actual_location_without_a_parent() {
    let (mut sim, _, _) = recovery_fixture();
    let actor = PlayerId(0);
    sim.game.board = c6_sim::hex::Board::new(40, 8, true, Plot::default());
    let plane = unit(&mut sim.game, actor.0, "fighter", 2);
    let destination = city(&mut sim.game, actor.0, 34);
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("fighter")
        .unwrap()
        .movement = 3;
    let unit = sim.game.units.get_mut(plane).unwrap();
    unit.movement = c6_sim::MovementPoints::from_quarters(1);
    unit.movement_start = Some(c6_sim::MovementPoints::from_whole(3));
    unit.attacks_remaining = 0;
    let order = Core::System(SystemCommand::Air(Command::Rebase {
        unit: plane,
        base: Base::City(destination),
    }));
    assert_eq!(sim.game.board.distance(PlotId(2), PlotId(34)), Some(8));
    assert!(sim.validate(actor, &order).is_err());
    assert!(!sim.player_view().unwrap().allows(&order).unwrap());
    sim.game
        .units
        .get_mut(plane)
        .unwrap()
        .training_movement_bonus = 1;
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    assert!(
        sim.player_view()
            .unwrap()
            .air_options(plane)
            .iter()
            .any(|family| { family.choices.contains(&order) })
    );
    sim.execute(actor, order).unwrap();
    let unit = sim.game.units.get(plane).unwrap();
    assert_eq!(unit.plot, PlotId(34));
    assert_eq!(unit.attacks_remaining, 0);
    assert!(unit.movement.is_empty());
    assert_eq!(
        unit.movement_start,
        Some(c6_sim::MovementPoints::from_whole(3))
    );
    assert_eq!(
        sim.game.systems.air.aircraft[&plane].base,
        Base::City(destination)
    );
}

#[test]
fn stock_aircraft_can_operate_from_a_removed_or_foreign_rebuilt_airstrip() {
    let (mut sim, home, _) = recovery_fixture();
    let actor = PlayerId(0);
    let foreign = PlayerId(1);
    let strip = PlotId(10);
    let base = Base::Airstrip(strip);
    let definition = sim.rules.units.get("fighter").unwrap();
    let deploy_range = definition.movement as u32;
    let station = PlotId(strip.0 + deploy_range);
    let redeploy = PlotId(strip.0 - deploy_range);
    let outside_deploy_range = PlotId(station.0 + 1);
    let target_plot = PlotId(station.0 + definition.range);
    let launch_plot = PlotId(strip.0 - 3);
    let tile = sim.game.board.get_mut(strip).unwrap();
    tile.owner = Some(actor);
    tile.improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    sim.game
        .cities
        .get_mut(home)
        .unwrap()
        .territory
        .insert(strip);
    let fighter = unit(&mut sim.game, actor.0, "fighter", strip.0);
    let bomber = unit(&mut sim.game, actor.0, "bomber", strip.0);
    let engineer = unit(&mut sim.game, actor.0, "military_engineer", strip.0);
    unit(&mut sim.game, foreign.0, "warrior", target_plot.0);
    unit(&mut sim.game, actor.0, "scout", target_plot.0 - 1);
    unit(&mut sim.game, actor.0, "scout", redeploy.0);
    for project in ["manhattan_project", "build_nuclear_device"] {
        air::on_project_completed(&mut sim.game, actor, project);
    }
    air::reconcile(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.air.aircraft[&fighter].base, base);
    assert_eq!(sim.game.systems.air.aircraft[&bomber].base, base);
    // The fighter deployed before this activation, while its Airstrip was intact.
    sim.game.units.get_mut(fighter).unwrap().plot = station;
    sim.game
        .systems
        .air
        .aircraft
        .get_mut(&fighter)
        .unwrap()
        .patrol = Some(station);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .discovered
        .insert(launch_plot);
    sim.execute(actor, Core::RemoveImprovement { builder: engineer })
        .unwrap();
    assert!(sim.game.board.get(strip).unwrap().improvement.is_none());

    let removed: Game = serde_json::from_slice(&serde_json::to_vec(&sim.game).unwrap()).unwrap();
    for foreign_rebuilt in [false, true] {
        sim.game = removed.clone();
        if foreign_rebuilt {
            sim.game.board.get_mut(strip).unwrap().improvement = Some(Improvement {
                kind: "airstrip".into(),
                pillaged: false,
            });
            sim.game.systems.air.airstrip_owners.insert(strip, foreign);
            assert_eq!(sim.game.improvement_owner(strip), Some(foreign));
            c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        }
        air::validate_state(&sim.rules, &sim.game).unwrap();
        assert_eq!(sim.game.board.distance(strip, redeploy), Some(deploy_range));
        assert!(sim.game.board.distance(station, redeploy).unwrap() > deploy_range);
        assert_eq!(
            sim.game.board.distance(station, outside_deploy_range),
            Some(1)
        );
        assert!(
            sim.game.board.distance(strip, target_plot).unwrap()
                > sim.rules.units.get("fighter").unwrap().range
        );

        let patrol = Command::Patrol {
            unit: fighter,
            plot: redeploy,
        };
        let strike = Command::Strike {
            unit: fighter,
            target: Target::Plot(target_plot),
        };
        let launch = Command::Launch {
            launcher: Launcher::Bomber(bomber),
            device: Device::Nuclear,
            plot: launch_plot,
        };
        for (id, command, allowed) in [
            (fighter, patrol.clone(), true),
            (
                fighter,
                Command::Patrol {
                    unit: fighter,
                    plot: outside_deploy_range,
                },
                false,
            ),
            (fighter, Command::ReturnToBase { unit: fighter }, false),
            (
                fighter,
                Command::Rebase {
                    unit: fighter,
                    base,
                },
                false,
            ),
            (fighter, strike.clone(), true),
            (bomber, launch.clone(), true),
        ] {
            assert_air_order(&sim, id, &command, allowed);
        }

        let mut deploying = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        deploying
            .execute(actor, Core::System(SystemCommand::Air(patrol)))
            .unwrap();
        assert_eq!(deploying.game.units.get(fighter).unwrap().plot, redeploy);
        assert_eq!(
            deploying.game.systems.air.aircraft[&fighter].patrol,
            Some(redeploy)
        );

        sim.execute(actor, Core::System(SystemCommand::Air(strike)))
            .unwrap();
        let surviving_fighter = sim.game.units.get(fighter).unwrap();
        assert_eq!(surviving_fighter.plot, station);
        assert_eq!(surviving_fighter.activity, UnitActivity::Attacked);
        assert!(surviving_fighter.movement.is_empty());
        assert_eq!(
            sim.game.systems.air.aircraft[&fighter],
            air::Aircraft {
                base,
                patrol: Some(station)
            }
        );

        sim.execute(actor, Core::System(SystemCommand::Air(launch)))
            .unwrap();
        assert_eq!(sim.game.systems.air.detonations, 1);
        assert_eq!(sim.game.systems.air.arsenals[&actor].nuclear, 0);
        assert_eq!(sim.game.units.get(bomber).unwrap().plot, strip);
        assert!(air::fallout_at(&sim.game, launch_plot));
    }
}

#[test]
fn stock_air_attacks_require_a_ready_aircraft_but_no_operational_parent() {
    let actor = PlayerId(0);
    let (mut sim, home, enemy) = recovery_fixture();
    let field = aerodrome(&mut sim.game, home, PlotId(1));
    sim.game.districts.get_mut(field).unwrap().pillaged = true;
    let fighter = unit(&mut sim.game, actor.0, "fighter", 1);
    let bomber = unit(&mut sim.game, actor.0, "bomber", 0);
    unit(&mut sim.game, actor.0, "scout", 3);
    sim.game.systems.air.aircraft.insert(
        fighter,
        air::Aircraft {
            base: Base::Aerodrome(field),
            patrol: None,
        },
    );
    assert!(!air::base_access(
        &sim.rules,
        &sim.game,
        actor,
        Base::Aerodrome(field)
    ));
    assert!(!sim.game.systems.air.aircraft.contains_key(&bomber));
    for project in ["manhattan_project", "build_nuclear_device"] {
        air::on_project_completed(&mut sim.game, actor, project);
    }
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let strike = Command::Strike {
        unit: fighter,
        target: Target::Plot(sim.game.cities.get(enemy).unwrap().plot),
    };
    let bomber_strike = Command::Strike {
        unit: bomber,
        target: Target::Plot(sim.game.cities.get(enemy).unwrap().plot),
    };
    let launch = Command::Launch {
        launcher: Launcher::Bomber(bomber),
        device: Device::Nuclear,
        plot: PlotId(4),
    };
    sim.game.units.get_mut(bomber).unwrap().hp = 49;
    assert_air_order(&sim, bomber, &launch, false);
    assert_air_order(&sim, bomber, &bomber_strike, true);
    sim.game.units.get_mut(bomber).unwrap().hp = 100;
    assert_air_order(&sim, bomber, &launch, true);
    assert_air_order(&sim, fighter, &strike, true);

    sim.execute(actor, Core::System(SystemCommand::Air(launch)))
        .unwrap();
    assert_eq!(sim.game.systems.air.detonations, 1);
    assert_eq!(
        sim.game.systems.air.aircraft[&bomber].base,
        Base::City(home)
    );
}

#[test]
fn stock_rebase_keeps_same_plot_patrol_eligibility_and_resolves_district_first() {
    let (mut sim, home, _) = recovery_fixture();
    let actor = PlayerId(0);
    let destination = PlotId(1);
    let aerodrome = aerodrome(&mut sim.game, home, destination);
    let carrier = unit(&mut sim.game, actor.0, "aircraft_carrier", destination.0);
    let plane = unit(&mut sim.game, actor.0, "fighter", 0);
    air::reconcile(&sim.rules, &mut sim.game);
    act(
        &sim.rules,
        &mut sim.game,
        Command::Patrol {
            unit: plane,
            plot: destination,
        },
    );
    let unit = sim.game.units.get_mut(plane).unwrap();
    unit.hp = 60;
    unit.movement = c6_sim::MovementPoints::ONE;
    unit.attacks_remaining = 0;
    unit.recovery_eligible = Some(true);
    let rebase = |base| Core::System(SystemCommand::Air(Command::Rebase { unit: plane, base }));
    let wrong = rebase(Base::Carrier(carrier));
    assert!(!sim.player_view().unwrap().allows(&wrong).unwrap());
    assert!(sim.validate(actor, &wrong).is_err());
    let order = rebase(Base::Aerodrome(aerodrome));
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    sim.execute(actor, order).unwrap();
    assert_eq!(
        sim.game.systems.air.aircraft[&plane],
        air::Aircraft {
            base: Base::Aerodrome(aerodrome),
            patrol: None,
        }
    );
    let unit = sim.game.units.get(plane).unwrap();
    assert_eq!(unit.plot, destination);
    assert_eq!(unit.recovery_eligible, Some(true));
    assert_eq!(unit.attacks_remaining, 0);
    assert!(unit.movement.is_empty());
    assert_eq!(
        unit.standing_order,
        StandingOrder::Waiting {
            activity: WaitingActivity::Heal,
            operation: None,
        }
    );
}

#[test]
fn rebase_rechecks_remembered_airfields_before_committing_an_order() {
    let (mut sim, _, _) = recovery_fixture();
    Arc::make_mut(&mut sim.rules).id = "authored-shared-airfields".into();
    sim.game.ruleset_id = sim.rules.id.clone();
    let actor = PlayerId(0);
    let foreign = PlayerId(1);
    let destination = PlotId(3);
    let tile = sim.game.board.get_mut(destination).unwrap();
    tile.improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    let remembered = tile.clone();
    let plane = unit(&mut sim.game, actor.0, "fighter", 0);
    air::reconcile(&sim.rules, &mut sim.game);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.visible.remove(&destination);
    player.known_plots.remove(&destination);
    let rebase = Command::Rebase {
        unit: plane,
        base: Base::Airstrip(destination),
    };
    let order = Core::System(SystemCommand::Air(rebase.clone()));
    let rejected = |sim: &mut Simulator, message: &str| {
        let before = serde_json::to_vec(&sim.game).unwrap();
        assert!(!sim.player_view().unwrap().allows(&order).unwrap());
        assert_eq!(
            air::validate(&sim.rules, &sim.game, actor, &rebase),
            Err(message.into())
        );
        let error = c6_sim::engine::Error::Invalid(message.into());
        assert_eq!(sim.validate(actor, &order), Err(error.clone()));
        assert_eq!(sim.execute(actor, order.clone()).unwrap_err(), error);
        assert_eq!(
            air::apply(&sim.rules, &mut sim.game, actor, rebase.clone()),
            [message]
        );
        assert!(
            serde_json::to_vec(&sim.game).unwrap() == before,
            "rejected Rebase changed game state"
        );
    };

    rejected(&mut sim, "airstrip is not known as an available base");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(destination, remembered.clone());
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    sim.validate(actor, &order).unwrap();

    sim.game.board.get_mut(destination).unwrap().improvement = None;
    rejected(&mut sim, "invalid air base");
    *sim.game.board.get_mut(destination).unwrap() = remembered;

    let blocker = unit(&mut sim.game, foreign.0, "warrior", destination.0);
    assert!(!c6_sim::visibility::unit_visible(
        &sim.rules, &sim.game, actor, blocker
    ));
    rejected(&mut sim, "rebase capacity, access or range failed");

    sim.game.diplomacy.relation_mut(actor, foreign).at_war = false;
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    for _ in 0..3 {
        let occupant = unit(&mut sim.game, foreign.0, "biplane", destination.0);
        assert!(!c6_sim::visibility::unit_visible(
            &sim.rules, &sim.game, actor, occupant
        ));
    }
    air::reconcile(&sim.rules, &mut sim.game);
    rejected(&mut sim, "rebase capacity, access or range failed");
}

#[test]
fn patrol_intercepts_and_queries_preserve_rng() {
    let (r, mut g) = fixture();
    city(&mut g, 0, 0);
    city(&mut g, 1, 4);
    let bomber = unit(&mut g, 0, "bomber", 0);
    let fighter = unit(&mut g, 1, "fighter", 4);
    let target = unit(&mut g, 1, "warrior", 3);
    air::reconcile(&r, &mut g);
    let c = Command::Patrol {
        unit: fighter,
        plot: PlotId(3),
    };
    air::validate(&r, &g, PlayerId(1), &c).unwrap();
    air::apply(&r, &mut g, PlayerId(1), c);
    g.units.get_mut(bomber).unwrap().hp = 1;
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let before = sim.game.rng.clone();
    let commands = air_orders(&sim, bomber);
    assert!(commands.contains(&Command::Strike {
        unit: bomber,
        target: Target::Plot(PlotId(3))
    }));
    assert_eq!(before, sim.game.rng);
    act(
        &sim.rules,
        &mut sim.game,
        Command::Strike {
            unit: bomber,
            target: Target::Unit(target),
        },
    );
    assert_ne!(before.gameplay, sim.game.rng.gameplay);
    assert_eq!(before.map, sim.game.rng.map);
    assert_eq!(before.policy, sim.game.rng.policy);
    use c6_sim::research_boosts::Historical::*;
    assert_eq!(history(&sim.game, 0, AircraftUsedInCombat), 1);
    assert_eq!(history(&sim.game, 1, AircraftUsedInCombat), 1);
    assert_eq!(history(&sim.game, 0, FighterKill), 0);
    assert_eq!(history(&sim.game, 1, FighterKill), 1);
    assert!(sim.game.units.get(target).is_none_or(|u| u.hp < 100));
    assert!(!sim.game.units.contains(bomber));
    air::on_player_turn(&sim.rules, &mut sim.game, PlayerId(1));
}

#[test]
fn allied_patrol_is_offered_and_recalls_when_the_alliance_expires() {
    let (mut rules, mut game) = fixture();
    let (actor, ally) = (PlayerId(0), PlayerId(1));
    let home = city(&mut game, actor.0, 0);
    let destination = city(&mut game, ally.0, 2);
    let plot = game.cities.get(destination).unwrap().plot;
    let fighter = unit(&mut game, actor.0, "fighter", 0);
    air::reconcile(&rules, &mut game);
    for (player, other, city) in [(actor, ally, home), (ally, actor, destination)] {
        let state = game.players.get_mut(player).unwrap();
        state.met.insert(other);
        state.research.selected = Some("pottery".into());
        state.civic_research.selected = Some("code_of_laws".into());
        state.gold.set_cents(10_000);
        state.resources.insert("aluminum".into(), 10);
        game.cities.get_mut(city).unwrap().loyalty = 100;
        c6_sim::production::select(&rules, &mut game, city, Production::Unit("warrior".into()))
            .unwrap();
        configuration_fixture::repair_state(&mut rules, &mut game, player);
    }
    let key = Diplomacy::key(actor, ally);
    let expires = game.turn + 1;
    game.diplomacy.relation_mut(actor, ally).at_war = false;
    game.systems.diplomacy.alliances.insert(
        key,
        diplomacy::Alliance {
            a: actor,
            b: ally,
            kind: diplomacy::AllianceKind::Research,
            experience: 0,
            until: expires,
            boost_elapsed: 0,
        },
    );
    c6_sim::visibility::refresh_visibility(&rules, &mut game);

    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let patrol = Command::Patrol {
        unit: fighter,
        plot,
    };
    let order = Core::System(SystemCommand::Air(patrol.clone()));
    let rebase = Core::System(SystemCommand::Air(Command::Rebase {
        unit: fighter,
        base: Base::City(destination),
    }));
    let view = sim.player_view().unwrap();
    assert!(view.allows(&order).unwrap());
    assert!(!view.allows(&rebase).unwrap());
    assert!(sim.validate(actor, &rebase).is_err());
    assert!(air_orders(&sim, fighter).contains(&patrol));

    // Remembered allied ownership does not provide a destination through fog.
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&plot);
    assert!(!sim.player_view().unwrap().allows(&order).unwrap());
    let before = serde_json::to_vec(&sim.game).unwrap();
    let message = "fighter patrol needs a visible owned, neutral or allied destination in range";
    let error = c6_sim::engine::Error::Invalid(message.into());
    assert_eq!(
        air::validate(&sim.rules, &sim.game, actor, &patrol),
        Err(message.into())
    );
    assert_eq!(sim.validate(actor, &order), Err(error.clone()));
    assert_eq!(sim.execute(actor, order.clone()).unwrap_err(), error);
    assert_eq!(
        air::apply(&sim.rules, &mut sim.game, actor, patrol.clone()),
        [message]
    );
    assert!(
        serde_json::to_vec(&sim.game).unwrap() == before,
        "rejected Patrol changed game state"
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(plot);

    let before = sim.game.rng.clone();
    let fighter_unit = sim.game.units.get_mut(fighter).unwrap();
    fighter_unit.activity = UnitActivity::Idle;
    fighter_unit.standing_order = StandingOrder::Sleep;
    let report = sim.execute(actor, order.clone()).unwrap();
    assert_eq!(sim.game.units.get(fighter).unwrap().plot, plot);
    assert!(sim.game.units.get(fighter).unwrap().movement.is_empty());
    let fighter_unit = sim.game.units.get(fighter).unwrap();
    assert_eq!(fighter_unit.activity, UnitActivity::Active);
    assert_eq!(fighter_unit.standing_order, StandingOrder::None);
    assert_eq!(fighter_unit.attacks_remaining, 1);
    assert!(report.movement.is_none());
    assert_eq!(
        report.events.first().map(String::as_str),
        Some("air operation completed (approximate rules)")
    );
    assert_eq!(
        sim.game.systems.air.aircraft[&fighter].base,
        Base::City(home)
    );
    assert_eq!(sim.game.systems.air.aircraft[&fighter].patrol, Some(plot));
    assert_eq!(sim.game.rng, before);

    sim.execute(actor, Core::EndTurn).unwrap();
    assert_eq!(sim.game.systems.air.aircraft[&fighter].patrol, Some(plot));
    sim.execute(ally, Core::EndTurn).unwrap();
    let report = end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.turn, expires);
    assert_eq!(sim.game.active_player, actor);
    assert_eq!(
        sim.game.units.get(fighter).map(|unit| unit.plot),
        Some(PlotId(0)),
        "round settlement events: {:?}",
        report.events,
    );
    assert_eq!(
        sim.game.systems.air.aircraft[&fighter].base,
        Base::City(home)
    );
    assert_eq!(sim.game.systems.air.aircraft[&fighter].patrol, None);
    assert!(diplomacy::has_open_borders(
        &sim.rules, &sim.game, ally, actor
    ));
    assert!(!sim.player_view().unwrap().allows(&order).unwrap());
    assert!(!air_orders(&sim, fighter).contains(&patrol));
    assert!(sim.execute(actor, order).is_err());
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

fn assert_return_to_base_offer(sim: &Simulator, unit: UnitId, expected: Option<Availability>) {
    let recall = Command::ReturnToBase { unit };
    let order = Core::System(SystemCommand::Air(recall.clone()));
    let view = sim.player_view().unwrap();
    assert_eq!(view.allows(&order).unwrap(), expected.is_some());
    let assert_family = |families: Vec<c6_sim::action_space::Family>| {
        let offers: Vec<_> = families
            .into_iter()
            .filter_map(|family| match family.choices {
                ActionFamily::Air(commands) if commands.contains(&recall) => {
                    Some(family.availability)
                }
                _ => None,
            })
            .collect();
        assert_eq!(offers, expected.as_slice());
    };
    assert_family(view.air_options(unit));
    assert_family(view.action_space().unwrap().families);
}

#[test]
fn return_to_base_rechecks_home_access_and_preserves_remaining_movement() {
    let (mut sim, _, _) = recovery_fixture();
    Arc::make_mut(&mut sim.rules).id = "authored-shared-airfields".into();
    sim.game.ruleset_id = sim.rules.id.clone();
    let actor = PlayerId(0);
    let home = PlotId(1);
    sim.game.board.get_mut(home).unwrap().improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    let fighter = unit(&mut sim.game, actor.0, "biplane", home.0);
    air::reconcile(&sim.rules, &mut sim.game);
    act(
        &sim.rules,
        &mut sim.game,
        Command::Patrol {
            unit: fighter,
            plot: PlotId(3),
        },
    );
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let return_to_base = Command::ReturnToBase { unit: fighter };
    let order = Core::System(SystemCommand::Air(return_to_base.clone()));
    let conditional = Availability::Conditional {
        reason: "Concealed occupants or changes outside current sight may prevent returning to the airbase".into(),
    };
    assert!(sim.game.units.get(fighter).unwrap().movement.is_empty());
    assert_return_to_base_offer(&sim, fighter, Some(conditional.clone()));

    // Model the decision boundary with an enemy on the original airfield.
    let blocker = unit(&mut sim.game, 1, "ranger", home.0);
    assert!(c6_sim::visibility::unit_visible(
        &sim.rules, &sim.game, actor, blocker
    ));
    assert_return_to_base_offer(&sim, fighter, None);
    sim.game
        .units
        .get_mut(blocker)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    assert!(!c6_sim::visibility::unit_visible(
        &sim.rules, &sim.game, actor, blocker
    ));
    assert_return_to_base_offer(&sim, fighter, Some(conditional.clone()));

    // The patrol remembers the Airstrip after its plot leaves sight.
    let player = sim.game.players.get_mut(actor).unwrap();
    assert!(player.visible.remove(&home));
    assert!(player.known_plots[&home].improvement.is_some());
    assert_return_to_base_offer(&sim, fighter, Some(conditional.clone()));
    let mut hidden_changes = sim.game.clone();
    hidden_changes.board.get_mut(home).unwrap().improvement = None;
    assert_return_to_base_offer(
        &Simulator {
            rules: sim.rules.clone(),
            game: hidden_changes,
        },
        fighter,
        Some(conditional),
    );

    let before = serde_json::to_vec(&sim.game).unwrap();
    let message = "aircraft's airbase is inaccessible";
    let error = c6_sim::engine::Error::Invalid(message.into());
    assert_eq!(
        air::validate(&sim.rules, &sim.game, actor, &return_to_base),
        Err(message.into())
    );
    assert_eq!(sim.validate(actor, &order), Err(error.clone()));
    assert_eq!(sim.execute(actor, order.clone()).unwrap_err(), error);
    assert_eq!(
        air::apply(&sim.rules, &mut sim.game, actor, return_to_base.clone()),
        [message]
    );
    assert!(
        serde_json::to_vec(&sim.game).unwrap() == before,
        "rejected Return to Base changed game state"
    );

    sim.game.units.get_mut(blocker).unwrap().plot = PlotId(4);
    let rng = sim.game.rng.clone();
    for movement in [c6_sim::MovementPoints::ZERO, c6_sim::MovementPoints::ONE] {
        let mut trial = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        let aircraft = trial.game.units.get_mut(fighter).unwrap();
        aircraft.movement = movement;
        aircraft.activity = UnitActivity::Idle;
        aircraft.standing_order = StandingOrder::Sleep;
        let mut direct = trial.game.clone();
        let events = air::apply(&trial.rules, &mut direct, actor, return_to_base.clone());
        assert_eq!(events, ["air operation completed (approximate rules)"]);
        let report = trial.execute(actor, order.clone()).unwrap();
        assert!(report.movement.is_none());
        assert!(report.events.starts_with(&events));
        for game in [&trial.game, &direct] {
            let aircraft = game.units.get(fighter).unwrap();
            assert_eq!(aircraft.plot, home);
            assert_eq!(aircraft.movement, movement);
            assert_eq!(aircraft.activity, UnitActivity::Active);
            assert_eq!(aircraft.standing_order, StandingOrder::None);
            assert_eq!(aircraft.attacks_remaining, 1);
            assert_eq!(
                game.systems.air.aircraft[&fighter],
                air::Aircraft {
                    base: Base::Airstrip(home),
                    patrol: None,
                }
            );
            assert_eq!(game.rng, rng);
            air::validate_state(&trial.rules, game).unwrap();
        }
    }
}

#[test]
fn return_to_base_omits_a_disclosed_pillaged_aerodrome() {
    let (mut sim, city, _) = recovery_fixture();
    Arc::make_mut(&mut sim.rules).id = "authored-shared-airfields".into();
    sim.game.ruleset_id = sim.rules.id.clone();
    let actor = sim.game.active_player;
    let home = PlotId(1);
    let aerodrome = aerodrome(&mut sim.game, city, home);
    let fighter = unit(&mut sim.game, actor.0, "fighter", home.0);
    air::reconcile(&sim.rules, &mut sim.game);
    let patrol = Command::Patrol {
        unit: fighter,
        plot: PlotId(2),
    };
    sim.execute(actor, Core::System(SystemCommand::Air(patrol)))
        .unwrap();
    let recall = Command::ReturnToBase { unit: fighter };
    let order = Core::System(SystemCommand::Air(recall));
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    assert!(sim.validate(actor, &order).is_ok());

    // Model a damaged parent before authored airfield reconciliation.
    sim.game.districts.get_mut(aerodrome).unwrap().pillaged = true;
    let before = serde_json::to_vec(&sim.game).unwrap();
    assert_return_to_base_offer(&sim, fighter, None);
    assert!(sim.validate(actor, &order).is_err());
    assert!(sim.execute(actor, order).is_err());
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
}

#[test]
fn stock_manual_return_rebases_to_the_paired_parent() {
    let (mut sim, home, _) = recovery_fixture();
    let actor = sim.game.active_player;
    let home_plot = PlotId(1);
    let field = aerodrome(&mut sim.game, home, home_plot);
    let base = Base::Aerodrome(field);
    let fighter = unit(&mut sim.game, actor.0, "fighter", home_plot.0);
    let bomber = unit(&mut sim.game, actor.0, "bomber", home_plot.0);
    let station = PlotId(3);
    air::reconcile(&sim.rules, &mut sim.game);
    sim.execute(
        actor,
        Core::System(SystemCommand::Air(Command::Patrol {
            unit: fighter,
            plot: station,
        })),
    )
    .unwrap();
    let recall = Command::ReturnToBase { unit: fighter };
    let rebase = Command::Rebase {
        unit: fighter,
        base,
    };
    let order = Core::System(SystemCommand::Air(rebase.clone()));
    assert_air_order(&sim, fighter, &rebase, false);

    recover_next_activation(&mut sim);
    assert_eq!(
        sim.game.systems.air.aircraft[&fighter].patrol,
        Some(station)
    );
    assert!(!sim.game.units.get(fighter).unwrap().movement.is_empty());
    assert_return_to_base_offer(&sim, fighter, None);
    let recall_order = Core::System(SystemCommand::Air(recall.clone()));
    let reason = "use Rebase to return aircraft to their base under stock rules";
    let before = serde_json::to_vec(&sim.game).unwrap();
    let error = c6_sim::engine::Error::Invalid(reason.into());
    assert_eq!(sim.validate(actor, &recall_order), Err(error.clone()));
    assert_eq!(sim.execute(actor, recall_order).unwrap_err(), error);
    assert_eq!(
        air::apply(&sim.rules, &mut sim.game, actor, recall),
        [reason]
    );
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
    assert_eq!(sim.game.systems.air.aircraft[&bomber].base, base);
    assert_air_order(&sim, fighter, &rebase, true);

    // Model a pillaged Aerodrome before the next owner activation evacuates it.
    sim.game.districts.get_mut(field).unwrap().pillaged = true;
    assert_air_order(&sim, fighter, &rebase, false);
    sim.game.districts.get_mut(field).unwrap().pillaged = false;

    let rng = sim.game.rng.clone();
    let attacks_remaining = sim.game.units.get(fighter).unwrap().attacks_remaining;
    sim.execute(actor, order).unwrap();
    assert_eq!(
        sim.game.systems.air.aircraft[&fighter],
        air::Aircraft { base, patrol: None }
    );
    let unit = sim.game.units.get(fighter).unwrap();
    assert_eq!(unit.plot, home_plot);
    assert!(unit.movement.is_empty());
    assert_eq!(unit.attacks_remaining, attacks_remaining);
    assert_eq!(
        unit.standing_order,
        StandingOrder::Waiting {
            activity: WaitingActivity::Heal,
            operation: None
        }
    );
    assert_eq!(sim.game.rng, rng);
    assert_air_order(&sim, fighter, &rebase, false);
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn stock_rebase_commits_airstrip_pairing_when_a_foreign_civilian_blocks_landing() {
    for paired in [false, true] {
        let (mut sim, home, _) = recovery_fixture();
        let actor = PlayerId(0);
        let foreign = PlayerId(1);
        sim.game.diplomacy.relation_mut(actor, foreign).at_war = false;
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut("fighter")
            .unwrap()
            .movement = 2;
        let strip = PlotId(1);
        let base = Base::Airstrip(strip);
        let station = PlotId(2);
        let alternate_plot = PlotId(6);
        assert_eq!(sim.game.board.distance(station, alternate_plot), Some(4));
        assert_eq!(sim.game.board.distance(strip, alternate_plot), Some(5));
        let alternate = Base::Aerodrome(aerodrome(&mut sim.game, home, alternate_plot));
        let tile = sim.game.board.get_mut(strip).unwrap();
        tile.owner = Some(actor);
        tile.improvement = Some(Improvement {
            kind: "airstrip".into(),
            pillaged: false,
        });
        sim.game
            .cities
            .get_mut(home)
            .unwrap()
            .territory
            .insert(strip);
        let start = if paired { strip } else { PlotId(0) };
        let fighter = unit(&mut sim.game, actor.0, "fighter", start.0);
        air::reconcile(&sim.rules, &mut sim.game);
        assert_eq!(
            sim.game.systems.air.aircraft[&fighter].base,
            if paired { base } else { Base::City(home) }
        );
        sim.execute(
            actor,
            Core::System(SystemCommand::Air(Command::Patrol {
                unit: fighter,
                plot: station,
            })),
        )
        .unwrap();
        let blocker = unit(&mut sim.game, foreign.0, "builder", strip.0);
        let order = Command::Rebase {
            unit: fighter,
            base,
        };
        sim.game.units.get_mut(fighter).unwrap().movement = c6_sim::MovementPoints::ONE;
        let before = sim.game.units.get(fighter).unwrap().clone();
        let station_entries = sim.game.units.ids_at_plot_in_entry_order(station);
        let rng = sim.game.rng.clone();
        assert_air_order(&sim, fighter, &order, true);
        let report = sim
            .execute(actor, Core::System(SystemCommand::Air(order.clone())))
            .unwrap();
        assert_eq!(
            report.events.first().map(String::as_str),
            Some("air operation completed (approximate rules)")
        );
        assert!(report.movement.is_none());
        assert_eq!(sim.game.rng, rng);
        assert_eq!(
            sim.game.systems.air.aircraft[&fighter],
            air::Aircraft { base, patrol: None }
        );
        let after = sim.game.units.get(fighter).unwrap();
        assert_eq!(after.plot, station);
        assert_eq!(
            sim.game.units.ids_at_plot_in_entry_order(station),
            station_entries
        );
        assert_eq!(after.attacks_remaining, before.attacks_remaining);
        assert_eq!(after.recovery_eligible, before.recovery_eligible);
        assert_eq!(after.activity, before.activity);
        assert!(after.movement.is_empty());
        assert_eq!(
            after.standing_order,
            StandingOrder::Waiting {
                activity: WaitingActivity::Heal,
                operation: None
            }
        );
        assert!(
            !sim.game
                .units
                .ids_at_plot_in_entry_order(strip)
                .contains(&fighter)
        );
        assert_air_order(&sim, fighter, &order, false);

        sim = replay_landlocked_aircraft_fixture(&mut sim);
        assert_eq!(sim.game.units.get(fighter).unwrap().plot, station);
        assert_eq!(sim.game.units.get(blocker).unwrap().plot, strip);
        let mut invalid: serde_json::Value =
            serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
        let air = &mut invalid["game"]["systems"]["air"];
        if paired {
            air["failed_rebase_landings"][fighter.0.to_string()] =
                serde_json::json!(alternate_plot);
        } else {
            air.as_object_mut()
                .unwrap()
                .remove("failed_rebase_landings");
        }
        assert!(Simulator::from_snapshot_json(sim.rules.clone(), &invalid.to_string()).is_err());
        recover_next_activation(&mut sim);
        assert_eq!(sim.game.units.get(fighter).unwrap().plot, station);
        disband_rebase_blocker(&mut sim, blocker);
        assert_eq!(sim.game.units.get(fighter).unwrap().plot, station);
        assert_air_order(&sim, fighter, &order, false);
        let alternate_order = Command::Rebase {
            unit: fighter,
            base: alternate,
        };
        assert_air_order(&sim, fighter, &alternate_order, true);
        sim.execute(actor, Core::System(SystemCommand::Air(alternate_order)))
            .unwrap();
        assert_eq!(sim.game.units.get(fighter).unwrap().plot, alternate_plot);
        assert_eq!(sim.game.systems.air.aircraft[&fighter].base, alternate);
        let saved: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
        assert!(
            saved["game"]["systems"]["air"]
                .get("failed_rebase_landings")
                .is_none()
        );
    }
}

#[test]
fn stock_occupied_airstrip_evacuates_aircraft_after_a_failed_rebase_landing() {
    let (mut sim, home, _) = recovery_fixture();
    let actor = PlayerId(0);
    let origin = PlotId(0);
    let occupied = PlotId(1);
    let alternate = PlotId(3);
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("fighter")
        .unwrap()
        .movement = 1;
    assert_eq!(sim.game.board.distance(origin, alternate), Some(3));
    assert_eq!(sim.game.board.distance(occupied, alternate), Some(2));
    for plot in [occupied, alternate] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.improvement = Some(Improvement {
            kind: "airstrip".into(),
            pillaged: false,
        });
        sim.game
            .cities
            .get_mut(home)
            .unwrap()
            .territory
            .insert(plot);
    }
    let fighter = unit(&mut sim.game, actor.0, "fighter", origin.0);
    unit(&mut sim.game, actor.0, "warrior", alternate.0);
    let blocker = unit(&mut sim.game, 1, "ranger", occupied.0);
    sim.game
        .units
        .get_mut(blocker)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    air::reconcile(&sim.rules, &mut sim.game);
    assert!(!c6_sim::visibility::unit_visible(
        &sim.rules, &sim.game, actor, blocker
    ));
    let order = Command::Rebase {
        unit: fighter,
        base: Base::Airstrip(occupied),
    };
    assert_air_order(&sim, fighter, &order, true);
    sim.execute(actor, Core::System(SystemCommand::Air(order)))
        .unwrap();
    assert_eq!(sim.game.units.get(fighter).unwrap().plot, origin);
    assert_eq!(
        sim.game.systems.air.aircraft[&fighter].base,
        Base::Airstrip(occupied)
    );
    recover_next_activation(&mut sim);
    assert_eq!(sim.game.units.get(fighter).unwrap().plot, alternate);
    assert_eq!(
        sim.game.systems.air.aircraft[&fighter].base,
        Base::Airstrip(alternate)
    );
    assert!(sim.game.units.get(fighter).unwrap().movement.is_empty());
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn stock_carrier_movement_transports_aircraft_after_a_failed_rebase_landing() {
    let (mut sim, _, _) = recovery_fixture();
    let actor = PlayerId(0);
    let foreign = PlayerId(1);
    sim.game.diplomacy.relation_mut(actor, foreign).at_war = false;
    let origin = PlotId(0);
    let harbor = PlotId(1);
    let destination = PlotId(2);
    for plot in [harbor, destination] {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    let carrier = unit(&mut sim.game, actor.0, "aircraft_carrier", harbor.0);
    let fighter = unit(&mut sim.game, actor.0, "fighter", origin.0);
    let blocker = unit(&mut sim.game, foreign.0, "galley", harbor.0);
    air::reconcile(&sim.rules, &mut sim.game);
    let base = Base::Carrier(carrier);
    let order = Command::Rebase {
        unit: fighter,
        base,
    };
    assert_air_order(&sim, fighter, &order, true);
    sim.execute(actor, Core::System(SystemCommand::Air(order)))
        .unwrap();
    assert_eq!(sim.game.systems.air.aircraft[&fighter].base, base);
    assert_eq!(sim.game.units.get(fighter).unwrap().plot, origin);

    sim = replay_landlocked_aircraft_fixture(&mut sim);
    disband_rebase_blocker(&mut sim, blocker);
    assert_eq!(sim.game.units.get(fighter).unwrap().plot, origin);
    unlock_aircraft_upgrade(&mut sim, actor, "jet_fighter");
    let fighter = upgrade_replacement::upgrade(&mut sim, actor, fighter);
    assert_eq!(sim.game.units.get(fighter).unwrap().plot, origin);
    assert_eq!(sim.game.systems.air.aircraft[&fighter].base, base);
    let before = sim.game.units.get(fighter).unwrap().clone();
    let report = sim
        .execute(
            actor,
            Core::MoveUnit {
                unit: carrier,
                to: destination,
            },
        )
        .unwrap();
    assert_eq!(
        report.movement.unwrap().result,
        c6_sim::engine::MovementResult::Moved { to: destination }
    );
    let after = sim.game.units.get(fighter).unwrap();
    assert_eq!(after.plot, destination);
    assert_eq!(after.movement, before.movement);
    assert_eq!(after.recovery_eligible, before.recovery_eligible);
    assert_eq!(sim.game.systems.air.aircraft[&fighter].base, base);
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

fn disband_rebase_blocker(sim: &mut Simulator, blocker: UnitId) {
    sim.execute(PlayerId(0), Core::EndTurn).unwrap();
    sim.execute(PlayerId(1), Core::DisbandUnit { unit: blocker })
        .unwrap();
    sim.execute(PlayerId(1), Core::EndTurn).unwrap();
    end_free_cities_turn(sim);
}

#[test]
fn patrol_reconciles_when_ownership_of_its_tile_changes() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let home = city(&mut game, actor.0, 0);
    let fighter = unit(&mut game, actor.0, "fighter", 0);
    let plot = PlotId(2);
    air::reconcile(&rules, &mut game);
    act(
        &rules,
        &mut game,
        Command::Patrol {
            unit: fighter,
            plot,
        },
    );

    game.board.get_mut(plot).unwrap().owner = Some(actor);
    air::reconcile(&rules, &mut game);
    assert_eq!(game.systems.air.aircraft[&fighter].patrol, Some(plot));
    game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    unit(&mut game, 1, "warrior", plot.0);
    air::validate_state(&rules, &game).unwrap();
    air::reconcile(&rules, &mut game);
    assert_eq!(game.units.get(fighter).unwrap().plot, PlotId(0));
    assert!(game.units.get(fighter).unwrap().movement.is_empty());
    assert_eq!(game.systems.air.aircraft[&fighter].base, Base::City(home));
    assert_eq!(game.systems.air.aircraft[&fighter].patrol, None);
    air::validate_state(&rules, &game).unwrap();
}

#[test]
fn antiair_is_automatic_without_policy_command() {
    let (r, mut g) = fixture();
    city(&mut g, 0, 0);
    let bomber = unit(&mut g, 0, "bomber", 0);
    let target = unit(&mut g, 1, "warrior", 3);
    unit(&mut g, 1, "mobile_sam", 4);
    air::reconcile(&r, &mut g);
    act(
        &r,
        &mut g,
        Command::Strike {
            unit: bomber,
            target: Target::Unit(target),
        },
    );
    assert!(g.units.get(bomber).is_none_or(|u| u.hp < 100));
    use c6_sim::research_boosts::Historical::*;
    assert_eq!(history(&g, 0, AircraftUsedInCombat), 1);
    assert_eq!(history(&g, 0, FighterKill), 0);

    let (r, mut g) = fixture();
    city(&mut g, 0, 0);
    let fighter = unit(&mut g, 0, "fighter", 0);
    let target = unit(&mut g, 1, "tank", 3);
    air::reconcile(&r, &mut g);
    let mut expected = g.rng.clone();
    expected.gameplay.below(11);
    act(
        &r,
        &mut g,
        Command::Strike {
            unit: fighter,
            target: Target::Unit(target),
        },
    );
    assert!(g.units.contains(target));
    assert_eq!(history(&g, 0, FighterKill), 0);
    assert_eq!(g.rng, expected);
    g.units.get_mut(target).unwrap().hp = 1;
    g.units.get_mut(fighter).unwrap().movement = c6_sim::MovementPoints::from_whole(10);
    g.units.get_mut(fighter).unwrap().attacks_remaining = 1;
    expected.gameplay.below(11);
    act(
        &r,
        &mut g,
        Command::Strike {
            unit: fighter,
            target: Target::Unit(target),
        },
    );
    assert!(!g.units.contains(target));
    assert_eq!(history(&g, 0, AircraftUsedInCombat), 2);
    assert_eq!(history(&g, 0, FighterKill), 1);
    assert_eq!(g.rng, expected);
}

#[test]
fn stock_air_strikes_apply_terrain_defense_only_without_anti_air() {
    let (rules, mut game) = fixture();
    let plot = PlotId(3);
    city(&mut game, 0, 0);
    let fighter = unit(&mut game, 0, "fighter", 0);
    game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(0);

    for (kind, base_defense, has_anti_air) in [("infantry", 75, false), ("mobile_sam", 100, true)] {
        let mut scenario = game.clone();
        let target = unit(&mut scenario, 1, kind, plot.0);
        air::reconcile(&rules, &mut scenario);
        let mut expected_rng = scenario.rng.clone();
        let roll = 24 + expected_rng.gameplay.below(12).unwrap();
        let retaliation = if has_anti_air {
            24 + expected_rng.gameplay.below(12).unwrap() as i32
        } else {
            0
        };

        for (hills, improvement, turns, bonus) in [
            (false, None, 0, 0),
            (false, Some(false), 0, 4),
            (true, Some(false), 2, 13),
            (true, Some(true), 2, 9),
        ] {
            let mut trial = scenario.clone();
            let tile = trial.board.get_mut(plot).unwrap();
            tile.hills = hills;
            tile.improvement = improvement.map(|pillaged| Improvement {
                kind: "fort".into(),
                pillaged,
            });
            trial.units.get_mut(target).unwrap().fortified_turns = turns;
            let defense = base_defense + if has_anti_air { 0 } else { bonus };
            act(
                &rules,
                &mut trial,
                Command::Strike {
                    unit: fighter,
                    target: Target::Unit(target),
                },
            );
            assert_eq!(
                trial.units.get(target).unwrap().hp,
                100 - c6_sim::tactics::combat_damage(100 - defense, roll),
                "kind={kind}, hills={hills}, improvement={improvement:?}, turns={turns}"
            );
            assert_eq!(trial.units.get(fighter).unwrap().hp, 100 - retaliation);
            assert_eq!(trial.rng, expected_rng);
        }
    }
}

#[test]
fn nuclear_projects_stock_blast_radius_fallout_cleanup_and_decay() {
    let (r, mut g) = fixture();
    assert!(air::validate_project(&g, PlayerId(0), "build_nuclear_device").is_err());
    air::on_project_completed(&mut g, PlayerId(0), "manhattan_project");
    assert!(air::validate_project(&g, PlayerId(0), "build_nuclear_device").is_ok());
    assert!(air::validate_project(&g, PlayerId(0), "manhattan_project").is_err());
    air::on_project_completed(&mut g, PlayerId(0), "build_nuclear_device");
    let enemy_city = city(&mut g, 1, 3);
    let center = g.board.get_mut(PlotId(3)).unwrap();
    center.road = c6_sim::RouteTier::Ancient;
    center.resource = Some("diamonds".into());
    let mine = g.board.get_mut(PlotId(4)).unwrap();
    mine.road = c6_sim::RouteTier::Ancient;
    mine.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    let luxuries = |game: &Game| c6_sim::resources::connected_luxuries(&r, game, PlayerId(1));
    assert_eq!(luxuries(&g)["diamonds"], 1);
    let religion = g.world.religions.insert(Religion::default());
    g.cities
        .get_mut(enemy_city)
        .unwrap()
        .religious_pressure
        .insert(religion, 100000);
    g.cities
        .get_mut(enemy_city)
        .unwrap()
        .religion_followers
        .insert(religion, 8);
    let dead = unit(&mut g, 1, "warrior", 4);
    let safe = unit(&mut g, 1, "warrior", 5);
    let p = g.board.get_mut(PlotId(0)).unwrap();
    p.owner = Some(PlayerId(0));
    p.improvement = Some(Improvement {
        kind: "missile_silo".into(),
        pillaged: false,
    });
    let cmd = Command::Launch {
        launcher: Launcher::MissileSilo(PlotId(0)),
        device: Device::Nuclear,
        plot: PlotId(3),
    };
    let blast_rng = g.rng.clone();
    act(&r, &mut g, cmd.clone());
    assert_eq!(g.rng, blast_rng);
    assert_eq!(
        history(
            &g,
            0,
            c6_sim::research_boosts::Historical::NuclearDeviceDetonated
        ),
        1
    );

    assert_eq!(g.systems.air.arsenals[&PlayerId(0)].nuclear, 0);
    assert!(air::validate(&r, &g, PlayerId(0), &cmd).is_err());
    assert!(!g.units.contains(dead));
    assert!(g.units.contains(safe));
    assert_eq!(g.cities.get(enemy_city).unwrap().population, 8);
    assert_eq!(
        g.cities.get(enemy_city).unwrap().religion_followers[&religion],
        8
    );
    assert_eq!(g.cities.get(enemy_city).unwrap().hp, 0);
    assert!(air::fallout_at(&g, PlotId(4)));
    let mine = g.board.get(PlotId(4)).unwrap();
    assert!(mine.route_is_pillaged());
    assert!(mine.improvement.as_ref().unwrap().pillaged);
    assert!(air::fallout_at(&g, PlotId(2)));
    assert!(!g.board.get(PlotId(2)).unwrap().route_pillaged);
    assert!(!luxuries(&g).contains_key("diamonds"));
    assert!(!air::fallout_at(&g, PlotId(5)));
    assert_eq!(diplomacy::grievances(&g, PlayerId(1), PlayerId(0)), 250);
    g.board.get_mut(PlotId(3)).unwrap().owner = Some(PlayerId(0));
    let cleanup = unit(&mut g, 0, "builder", 3);
    let before = g.rng.clone();
    act(&r, &mut g, Command::CleanFallout { unit: cleanup });
    assert!(!air::fallout_at(&g, PlotId(3)));
    let center = g.board.get_mut(PlotId(3)).unwrap();
    center.owner = Some(PlayerId(1));
    assert!(center.route_is_pillaged());
    assert_eq!(luxuries(&g)["diamonds"], 1);
    assert_eq!(g.units.get(cleanup).unwrap().charges, 2);
    assert_eq!(g.rng, before);
    g.turn += 10;
    air::on_round(&r, &mut g);
    assert!(g.systems.air.fallout.is_empty());
    air::validate_state(&r, &g).unwrap();

    // An intercepted bomber spends its device but never records a detonation.
    let (r, mut g) = fixture();
    city(&mut g, 0, 0);
    city(&mut g, 1, 3);
    let bomber = unit(&mut g, 0, "bomber", 0);
    g.units.get_mut(bomber).unwrap().hp = 50;
    unit(&mut g, 1, "mobile_sam", 4);
    air::reconcile(&r, &mut g);
    air::on_project_completed(&mut g, PlayerId(0), "manhattan_project");
    air::on_project_completed(&mut g, PlayerId(0), "build_nuclear_device");
    let mut expected = g.rng.clone();
    expected.gameplay.below(12);
    act(
        &r,
        &mut g,
        Command::Launch {
            launcher: Launcher::Bomber(bomber),
            device: Device::Nuclear,
            plot: PlotId(3),
        },
    );
    assert_eq!(g.systems.air.arsenals[&PlayerId(0)].nuclear, 0);
    assert_eq!(g.systems.air.detonations, 0);
    assert_eq!(
        history(
            &g,
            0,
            c6_sim::research_boosts::Historical::NuclearDeviceDetonated
        ),
        0
    );
    assert_eq!(
        history(
            &g,
            0,
            c6_sim::research_boosts::Historical::AircraftUsedInCombat
        ),
        1
    );
    assert_eq!(g.rng, expected);
    let state = &g.systems.diplomacy;
    assert_eq!(state.weariness[&PlayerId(0)], 240);
    assert_eq!(state.weariness[&PlayerId(1)], 32);
}
#[test]
fn nuclear_population_loss_uses_workers_and_specialists_outside_the_city_center() {
    let (rules, mut game) = fixture();
    stock_silo(&mut game);
    let city = city(&mut game, 1, 5);
    let campus_plot = PlotId(2);
    let contaminated = PlotId(3);
    let farm = PlotId(4);
    for plot in [campus_plot, contaminated, farm] {
        game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
        game.cities.get_mut(city).unwrap().territory.insert(plot);
    }
    game.cities
        .get_mut(city)
        .unwrap()
        .worked_plots
        .extend([contaminated, farm]);
    let mut campus = District {
        city,
        plot: campus_plot,
        kind: DistrictKind::Campus,
        ..Default::default()
    };
    for building in ["library", "university"] {
        campus.buildings.install(building.into());
    }
    let campus = game.districts.insert(campus);
    game.board.get_mut(campus_plot).unwrap().district = Some(campus);
    game.cities.get_mut(city).unwrap().districts.push(campus);
    game.systems
        .city_economy
        .cities
        .entry(city)
        .or_default()
        .specialists
        .insert(campus, 2);
    game.systems
        .air
        .fallout
        .insert(contaminated, game.turn + 20);
    let religion = game.world.religions.insert(Religion::default());
    let c = game.cities.get_mut(city).unwrap();
    c.religious_pressure.insert(religion, 100_000);
    c.religion_followers.insert(religion, 8);
    c.workforce = Some(c6_sim::city_economy::Workforce {
        unassigned: 4,
        ..Default::default()
    });
    let mut low = game.clone();
    let low_city = low.cities.get_mut(city).unwrap();
    low_city.population = 3;
    low_city.workforce.as_mut().unwrap().unassigned = 0;
    low_city.religion_followers.insert(religion, 3);

    act(&rules, &mut game, silo_launch(Device::Nuclear));
    let c = game.cities.get(city).unwrap();
    assert_eq!(c.population, 5);
    assert_eq!(c.religion_followers[&religion], 5);
    assert_eq!(c.hp, 200);
    assert_eq!(game.systems.air.fallout[&contaminated], game.turn + 20);
    assert!(game.districts.get(campus).unwrap().pillaged);
    assert!(
        game.districts
            .get(campus)
            .unwrap()
            .buildings
            .is_pillaged("library")
    );

    act(&rules, &mut low, silo_launch(Device::Nuclear));
    assert_eq!(low.cities.get(city).unwrap().population, 3);
    c6_sim::city_economy::validate_state(&rules, &low).unwrap();
}

#[test]
fn nuclear_damage_preserves_deposits_and_orders_at_other_districts() {
    let (rules, mut game) = fixture();
    stock_silo(&mut game);
    let city = city(&mut game, 1, 5);
    let plot = PlotId(4);
    let mut campus = District {
        city,
        plot,
        kind: DistrictKind::Campus,
        ..Default::default()
    };
    campus.buildings.install("library".into());
    let campus = game.districts.insert(campus);
    game.board.get_mut(plot).unwrap().district = Some(campus);
    game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    let c = game.cities.get_mut(city).unwrap();
    c.districts.push(campus);
    c.territory.insert(plot);
    let project = Production::Project("campus_research_grants".into());
    let unit = Production::Unit("warrior".into());
    let monument = Production::Building("monument".into());
    let lab = Production::Building("research_lab".into());
    let library = Production::Building("library".into());
    c.production = Some(project.clone());
    c.production_bank.queue = vec![
        library.clone(),
        unit.clone(),
        project.clone(),
        monument.clone(),
        lab.clone(),
    ]
    .into();
    for item in [
        unit.clone(),
        monument.clone(),
        library.clone(),
        project.clone(),
    ] {
        c.production_bank
            .investments
            .push(c6_sim::production::ProductionInvestment {
                item,
                invested: 500.into(),
                completion_overflow: None,
                upfront_resources: Default::default(),
                pending_unit_carbon_payer: None,
                started_turn: game.turn,
            });
    }
    let mut center_hit = game.clone();
    let (water, mountain) = (PlotId(2), PlotId(3));
    for (plot, terrain, improvement) in [
        (water, Terrain::Coast, "fishing_boats"),
        (mountain, Terrain::Mountain, "ski_resort"),
    ] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = terrain;
        tile.resource = Some("uranium".into());
        tile.road = c6_sim::RouteTier::Railroad;
        tile.improvement = Some(Improvement {
            kind: improvement.into(),
            pillaged: false,
        });
    }
    game.world.co2 = 827;
    game.systems.environment.speed_percent = 300;
    act(&rules, &mut game, silo_launch(Device::Nuclear));
    let c = game.cities.get(city).unwrap();
    assert_eq!(c.production, None);
    assert_eq!(
        c.production_bank.queue,
        vec![unit.clone(), monument.clone(), lab]
    );
    assert!(c.production_bank.investment(&library).is_none());
    assert!(c.production_bank.investment(&project).is_none());
    assert_eq!(c.production_bank.invested(&unit), 500);
    for (plot, pillaged) in [(water, true), (mountain, false)] {
        let tile = game.board.get(plot).unwrap();
        assert_eq!(tile.resource.as_deref(), Some("uranium"));
        assert!(tile.route_is_pillaged());
        assert_eq!(tile.improvement.as_ref().unwrap().pillaged, pillaged);
        assert_eq!(game.systems.air.fallout[&plot], game.turn + 10);
    }
    assert_eq!(game.world.co2, 827);

    act(&rules, &mut center_hit, silo_launch(Device::Thermonuclear));
    assert_eq!(center_hit.cities.get(city).unwrap().production, None);
    assert!(
        center_hit
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .queue
            .is_empty()
    );
    assert_eq!(
        center_hit
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&unit),
        500
    );
    assert_eq!(
        center_hit
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&monument),
        500
    );
    assert_eq!(
        center_hit.systems.air.fallout[&PlotId(5)],
        center_hit.turn + 20
    );
}

#[test]
fn nuclear_damage_hits_all_unit_layers_without_splash_weariness() {
    use c6_sim::espionage::{Journey, MissionState, Spy};
    let (rules, mut game) = fixture_with_players(3);
    let actor = PlayerId(0);
    let ally = PlayerId(2);
    let home = city(&mut game, 0, 8);
    let allied_home = city(&mut game, 2, 9);
    let target = city(&mut game, 1, 3);
    game.players.get_mut(actor).unwrap().capital = Some(home);
    game.players.get_mut(ally).unwrap().capital = Some(allied_home);
    game.diplomacy.relation_mut(actor, ally).alliance = true;
    stock_silo(&mut game);
    game.systems.tactics.strongest_ranged.insert(actor, 200);
    let robot = unit(&mut game, 1, "giant_death_robot", 3);
    let support = unit(&mut game, 0, "battering_ram", 3);
    let religious = unit(&mut game, 1, "missionary", 4);
    let trader = unit(&mut game, 1, "trader", 2);
    let mut agents = Vec::new();
    for (owner, raw_plot, status) in [
        (
            actor,
            8,
            MissionState::Ready {
                city: target,
                owner: PlayerId(1),
            },
        ),
        (
            ally,
            3,
            MissionState::Ready {
                city: target,
                owner: PlayerId(1),
            },
        ),
        (
            PlayerId(1),
            7,
            MissionState::Ready {
                city: target,
                owner: PlayerId(1),
            },
        ),
        (actor, 3, MissionState::Home),
    ] {
        let id = unit(&mut game, owner.0, "spy", raw_plot);
        game.systems.espionage.spies.insert(
            id,
            Spy {
                owner,
                level: 0,
                promotions: Default::default(),
                promotion_pending: false,
                sources_until: 0,
                promotion_offers: Default::default(),
                status,
                intel: Vec::new(),
            },
        );
        agents.push(id);
    }
    let mut control = game.clone();
    control.units.remove(robot);
    act(&rules, &mut control, silo_launch(Device::Nuclear));
    act(&rules, &mut game, silo_launch(Device::Nuclear));
    assert_eq!(game.units.get(robot).unwrap().hp, 50);
    for id in [support, religious, trader, agents[2]] {
        assert!(!game.units.contains(id));
    }
    assert_eq!(
        game.systems.diplomacy.weariness,
        control.systems.diplomacy.weariness
    );
    assert_eq!(
        game.systems.espionage.spies[&agents[3]].status,
        MissionState::Home
    );
    air::on_player_turn(&rules, &mut game, actor);
    air::on_player_turn(&rules, &mut game, ally);
    assert_eq!(game.units.get(agents[3]).unwrap().hp, 100);
    for (id, city, owner) in [(agents[0], home, actor), (agents[1], allied_home, ally)] {
        assert_eq!(game.units.get(id).unwrap().hp, 100);
        assert_eq!(
            game.systems.espionage.spies[&id].status,
            MissionState::Traveling {
                city,
                owner,
                due: game.turn + 1,
                journey: Some(Journey::StockDeployment),
            }
        );
        game.turn += 1;
        c6_sim::espionage::on_player_turn(&rules, &mut game, owner);
        assert_eq!(
            game.systems.espionage.spies[&id].status,
            MissionState::Ready { city, owner }
        );
        game.turn -= 1;
    }
}

#[test]
fn nuclear_spy_evacuation_returns_on_owner_opening_after_reload() {
    use c6_sim::espionage::{Command as SpyCommand, Journey, Mission, MissionState, Spy};

    let (mut rules, mut game) = fixture();
    let owner = PlayerId(0);
    let enemy = PlayerId(1);
    let home = city(&mut game, owner.0, 9);
    let target = city(&mut game, enemy.0, 5);
    let hit = PlotId(3);
    let district = game.districts.insert(District {
        city: target,
        kind: DistrictKind::CommercialHub,
        plot: hit,
        ..Default::default()
    });
    let destination = game.cities.get_mut(target).unwrap();
    destination.districts.push(district);
    destination.territory.insert(hit);
    let tile = game.board.get_mut(hit).unwrap();
    tile.owner = Some(enemy);
    tile.district = Some(district);
    rules.technologies.get_mut("pottery").unwrap().cost = 100_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 100_000;
    for (actor, capital) in [(owner, home), (enemy, target)] {
        game.cities.get_mut(capital).unwrap().loyalty = 100;
        let player = game.players.get_mut(actor).unwrap();
        player.capital = Some(capital);
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    stock_silo(&mut game);
    let spy = unit(&mut game, owner.0, "spy", hit.0);
    game.systems.espionage.spies.insert(
        spy,
        Spy {
            owner,
            level: 0,
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Vec::new(),
            status: MissionState::Active {
                city: target,
                owner: enemy,
                mission: Mission::SiphonFunds,
                district: Some(district),
                due: game.turn + 8,
            },
            intel: Vec::new(),
        },
    );
    let mut sim = nuclear_sim(rules, game);
    let due = sim.game.turn + 1;
    let counterspy = Core::System(SystemCommand::Espionage(SpyCommand::Start {
        spy,
        mission: Mission::Counterspy,
        district: None,
    }));
    sim.execute(owner, engine_silo_launch(Device::Nuclear))
        .unwrap();
    let traveling = MissionState::Traveling {
        city: home,
        owner,
        due,
        journey: Some(Journey::StockDeployment),
    };
    assert_eq!(sim.player_view().unwrap().spy_status(spy), Some(&traveling));
    assert!(!sim.player_view().unwrap().allows(&counterspy).unwrap());
    let scout = Production::Unit("scout".into());
    sim.execute(
        owner,
        Core::SetProduction {
            city: home,
            production: scout.clone(),
        },
    )
    .unwrap();
    let cost = c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, home, &scout).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, home, cost).unwrap();
    sim.execute(owner, Core::EndTurn).unwrap();
    assert_eq!((sim.game.turn, sim.game.active_player), (due - 1, enemy));
    assert_eq!(sim.game.systems.espionage.spies[&spy].status, traveling);
    sim.execute(
        enemy,
        Core::SetProduction {
            city: target,
            production: scout.clone(),
        },
    )
    .unwrap();

    let saved = sim.snapshot_json().unwrap();
    let mut legacy: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let espionage = legacy["game"]["systems"]["espionage"]
        .as_object_mut()
        .unwrap();
    assert_eq!(
        espionage.remove("stock_deployment_order"),
        Some(serde_json::json!([spy]))
    );
    espionage.get_mut("spies").unwrap()[spy.0.to_string()]["status"]["Traveling"]
        .as_object_mut()
        .unwrap()
        .remove("journey");
    assert_eq!(
        legacy["game"]["units"]["detached_owner_units"],
        serde_json::json!([spy])
    );
    let mut loaded = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    let mut legacy = Simulator::from_snapshot_json(sim.rules.clone(), &legacy.to_string()).unwrap();

    let established = format!("spy {} established", spy.0);
    let produced = format!("City {} completed scout", home.0);
    for candidate in [&mut sim, &mut loaded, &mut legacy] {
        let report = candidate.execute(enemy, Core::EndTurn).unwrap();
        assert!(!report.events.contains(&established));
        let report = end_free_cities_turn(candidate);
        assert_eq!(
            (candidate.game.turn, candidate.game.active_player),
            (due, owner)
        );
        let view = candidate.player_view().unwrap();
        assert_eq!(
            view.spy_status(spy),
            Some(&MissionState::Ready { city: home, owner })
        );
        assert!(view.allows(&counterspy).unwrap());
        let position = |message: &str| {
            report
                .events
                .iter()
                .position(|event| event == message)
                .unwrap()
        };
        assert!(position(&established) < position(&produced));
        assert_eq!(
            report
                .events
                .iter()
                .filter(|event| *event == &established)
                .count(),
            1
        );
        let game = serde_json::to_value(&candidate.game).unwrap();
        assert_eq!(game["units"]["detached_owner_units"], serde_json::json!([]));
        assert!(
            game["units"]["owner_rosters"]["0"]["slots"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!(spy))
        );
        assert!(
            game["systems"]["espionage"]
                .get("stock_deployment_order")
                .is_none()
        );
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        loaded.snapshot_json().unwrap()
    );
    assert_eq!(
        sim.snapshot_json().unwrap(),
        legacy.snapshot_json().unwrap()
    );
    sim.execute(
        owner,
        Core::SetProduction {
            city: home,
            production: scout,
        },
    )
    .unwrap();
    let report = sim.execute(owner, Core::EndTurn).unwrap();
    assert!(!report.events.contains(&established));
}

#[test]
fn nuclear_pillage_disables_palace_yields_and_preserves_its_great_work_slot() {
    use c6_sim::{capital, culture, query, tactics};
    let (rules, mut game) = fixture();
    stock_silo(&mut game);
    let owner = PlayerId(1);
    let city = city(&mut game, owner.0, 3);
    game.cities.get_mut(city).unwrap().loyalty = 100;
    let player = game.players.get_mut(owner).unwrap();
    player.capital = Some(city);
    player.civilization = "rome".into();
    player.leader = "trajan".into();
    assert!(capital::has_operational_palace(&game, city));
    act(&rules, &mut game, silo_launch(Device::Nuclear));
    assert!(capital::has_palace(&game, city));
    assert!(!capital::has_operational_palace(&game, city));
    assert!(
        culture::slots(&game, city)
            .iter()
            .any(|slot| slot.building == "palace")
    );

    let mut intact = game.clone();
    intact.players.get_mut(owner).unwrap().palace_pillaged = false;
    assert_eq!(
        query::housing(&rules, &intact, city) - query::housing(&rules, &game, city),
        1
    );
    assert_eq!(
        query::amenities(&rules, &intact, city) - query::amenities(&rules, &game, city),
        2
    );
    assert!(
        query::city_yields(&rules, &intact, city).gold
            > query::city_yields(&rules, &game, city).gold
    );

    assert_eq!(
        tactics::city_defense_strength(&rules, &intact, city)
            - tactics::city_defense_strength(&rules, &game, city),
        3
    );
    let center = game.board.get(PlotId(3)).unwrap().district.unwrap();
    tactics::complete_repair(&rules, &mut game, tactics::RepairTarget::District(center));
    assert!(!capital::has_operational_palace(&game, city));
    let saved = serde_json::to_string(&game).unwrap();
    let loaded: Game = serde_json::from_str(&saved).unwrap();
    assert!(!capital::has_operational_palace(&loaded, city));
}

#[test]
fn nuclear_wonder_pillage_suspends_modifiers_and_tourism_and_preserves_the_claim() {
    use c6_sim::{culture, query};
    let (rules, mut game) = fixture();
    stock_silo(&mut game);
    let actor = PlayerId(1);
    let city = city(&mut game, actor.0, 5);
    game.cities.get_mut(city).unwrap().loyalty = 100;
    let plot = PlotId(4);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(actor);
    tile.wonder = Some("great_library".into());
    game.cities.get_mut(city).unwrap().territory.insert(plot);
    game.world.wonders.insert("great_library".into(), city);
    let slot = culture::Slot {
        city,
        building: "great_library".into(),
        index: 0,
    };
    game.systems.culture.works.push(culture::Work {
        name: "Fixture manuscript".into(),
        creator: "Fixture writer".into(),
        kind: culture::WorkKind::Writing,
        era: Era::Classical,
        origin: actor,
        location: slot.clone().into(),
    });
    let yields = |game: &Game| query::city_yields(&rules, game, city);
    let science = yields(&game).science;
    let tourism = culture::tourism(&rules, &game, actor);
    let writing_culture = culture::city_yields(&rules, &game, city).culture;
    assert!(writing_culture > 0);

    act(&rules, &mut game, silo_launch(Device::Nuclear));
    assert!(yields(&game).science < science);
    let remaining_tourism = culture::tourism(&rules, &game, actor);
    assert!(remaining_tourism > 0 && remaining_tourism < tourism);
    assert!(culture::slots(&game, city).contains(&slot));
    assert_eq!(
        culture::city_yields(&rules, &game, city).culture,
        writing_culture
    );
    assert_eq!(game.world.wonders.get("great_library"), Some(&city));
    assert!(c6_sim::ordinary_content::wonder_previously_built(
        &game,
        "great_library"
    ));
    assert_eq!(
        game.board.get(plot).unwrap().wonder.as_deref(),
        Some("great_library")
    );
    let state = serde_json::to_string(&game).unwrap();
    let loaded: Game = serde_json::from_str(&state).unwrap();
    assert!(loaded.world.pillaged_wonders.contains("great_library"));
    assert_eq!(yields(&loaded).science, yields(&game).science);
    assert_eq!(culture::tourism(&rules, &loaded, actor), remaining_tourism);
}

#[test]
fn thermonuclear_radius_and_fog_are_explicit() {
    let (r, mut g) = fixture();
    for k in [
        "manhattan_project",
        "operation_ivy",
        "build_thermonuclear_device",
    ] {
        air::on_project_completed(&mut g, PlayerId(0), k)
    }
    let sub = unit(&mut g, 0, "nuclear_submarine", 0);
    let edge = unit(&mut g, 1, "warrior", 5);
    let out = unit(&mut g, 1, "warrior", 6);
    let cmd = Command::Launch {
        launcher: Launcher::NuclearSubmarine(sub),
        device: Device::Thermonuclear,
        plot: PlotId(3),
    };
    let player = g.players.get_mut(PlayerId(0)).unwrap();
    player.visible.remove(&PlotId(3));
    player.discovered.remove(&PlotId(3));
    assert!(air::validate(&r, &g, PlayerId(0), &cmd).is_err());
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .discovered
        .insert(PlotId(3));
    let close = Command::Launch {
        launcher: Launcher::NuclearSubmarine(sub),
        device: Device::Thermonuclear,
        plot: PlotId(2),
    };
    assert!(air::validate(&r, &g, PlayerId(0), &close).is_err());
    act(&r, &mut g, cmd);
    assert!(!g.units.contains(edge));
    assert!(g.units.contains(out));
    assert_eq!(g.systems.air.fallout[&PlotId(5)], g.turn + 20);
}

#[test]
fn thermonuclear_inner_ring_can_damage_allied_units_without_declaring_war() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let ally = PlayerId(1);
    let relation = game.diplomacy.relation_mut(actor, ally);
    relation.at_war = false;
    relation.alliance = true;
    stock_silo(&mut game);
    let casualty = unit(&mut game, ally.0, "warrior", 4);
    assert!(air::validate(&rules, &game, actor, &silo_launch(Device::Nuclear)).is_err());
    act(&rules, &mut game, silo_launch(Device::Thermonuclear));
    assert!(!game.units.contains(casualty));
    assert!(game.diplomacy.relation(actor, ally).unwrap().alliance);
    assert!(!c6_sim::systems::is_at_war(&game, actor, ally));
    assert_eq!(diplomacy::grievances(&game, ally, actor), 0);
}

#[test]
fn nuclear_launch_settles_direct_wars_and_uses_the_original_blast_footprint() {
    use c6_sim::research_boosts::Historical::DeclarationOfWarReceived;
    let (rules, mut game) = fixture_with_city_states(3, 2);
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    let trader_owner = PlayerId(2);
    let city_state = PlayerId(3);
    let aligned_city_state = PlayerId(4);
    let relation = game.diplomacy.relation_mut(actor, defender);
    relation.at_war = false;
    relation.open_borders = true;
    let destination = city(&mut game, actor.0, 1);
    let target = city(&mut game, defender.0, 3);
    let origin = city(&mut game, trader_owner.0, 7);
    city(&mut game, city_state.0, 4);
    city(&mut game, aligned_city_state.0, 15);
    let attacker = game.players.get_mut(actor).unwrap();
    attacker.envoys.insert(city_state, 2);
    attacker.envoys.insert(aligned_city_state, 1);
    game.players
        .get_mut(defender)
        .unwrap()
        .envoys
        .insert(aligned_city_state, 3);
    let trader = unit(&mut game, trader_owner.0, "trader", 5);
    let route = game.trade_routes.insert(TradeRoute {
        owner: trader_owner,
        origin,
        destination,
        trader,
        path: (1..=7).rev().map(PlotId).collect(),
        path_domains: vec![],
        path_index: 2,
        returning: false,
        elapsed_turns: 2,
        started_turn: None,
    });
    let give = diplomacy::Terms::default();
    let receive = diplomacy::Terms {
        open_borders: true,
        ..Default::default()
    };
    game.systems.diplomacy.offers.push(diplomacy::Offer {
        proposer: actor,
        target: defender,
        give: give.clone(),
        receive: receive.clone(),
        alliance_renewal: None,
        duration: 10,
        expires: game.turn + 10,
        resolved: true,
        outcome: Some(diplomacy::OfferOutcome::Accepted),
    });
    for (from, to, terms) in [(actor, defender, give), (defender, actor, receive)] {
        game.systems.diplomacy.treaties.push(diplomacy::Treaty {
            agreement: 0,
            from,
            to,
            terms,
            until: game.turn + 10,
        });
    }
    let mission = diplomacy::directed_key(actor, defender);
    game.systems.diplomacy.missions.insert(
        mission,
        diplomacy::DiplomaticMission {
            from: actor,
            to: defender,
            embassy: false,
        },
    );
    game.systems
        .diplomacy
        .city_states
        .get_mut(&city_state)
        .unwrap()
        .quests
        .insert(actor, diplomacy::Quest::TradeRoute);
    stock_silo(&mut game);
    let mut sim = nuclear_sim(rules, game);
    let report = sim
        .execute(actor, engine_silo_launch(Device::Thermonuclear))
        .unwrap();
    assert!(report.movement.is_none());
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "air operation completed (approximate rules)")
    );

    let game = &sim.game;
    let state = &game.systems.diplomacy;
    for victim in [defender, city_state] {
        assert!(c6_sim::systems::is_at_war(game, actor, victim));
        let war = &state.wars[&Diplomacy::key(actor, victim)];
        assert_eq!(
            (war.aggressor, war.started, war.casus_belli),
            (actor, game.turn, diplomacy::CasusBelli::Formal)
        );
        assert_eq!(diplomacy::grievances(game, victim, actor), 500);
        assert_eq!(diplomacy::grievances(game, actor, victim), 0);
        assert_eq!(history(game, victim.0, DeclarationOfWarReceived), 1);
        assert!(state.gossip.iter().any(|gossip| gossip.subject == actor && matches!(gossip.kind, diplomacy::GossipKind::WarDeclared { target } if target == victim)));
    }
    assert_eq!(
        state.aligned_wars[&Diplomacy::key(actor, aligned_city_state)],
        defender
    );
    let envoys = &game.players.get(actor).unwrap().envoys;
    assert!(!envoys.contains_key(&city_state));
    assert_eq!(envoys[&aligned_city_state], 1);
    assert_eq!(diplomacy::grievances(game, aligned_city_state, actor), 0);
    assert!(state.quest_war_suspended.contains(&(city_state, actor)));
    assert!(!state.city_states[&city_state].quests.contains_key(&actor));
    assert!(
        !game
            .diplomacy
            .relation(actor, defender)
            .unwrap()
            .open_borders
    );
    assert!(!diplomacy::has_open_borders(
        &sim.rules, game, defender, actor
    ));
    assert_eq!(state.treaties.len(), 2);
    assert!(!state.missions.contains_key(&mission));
    assert!(!game.trade_routes.contains(route));
    assert!(!game.units.contains(trader));
    assert!(!c6_sim::systems::is_at_war(game, actor, trader_owner));
    assert!(!state.weariness_battle_plots.contains_key(&trader_owner));
    assert_eq!(game.cities.get(target).unwrap().population, 8);
    assert!(
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).is_ok()
    );
}

#[test]
fn nuclear_launch_against_an_existing_war_preserves_its_aggressor_start_and_casus() {
    use c6_sim::research_boosts::Historical::DeclarationOfWarReceived;
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    game.diplomacy.relation_mut(actor, defender).at_war = false;
    game.players.get_mut(defender).unwrap().met.insert(actor);
    game.world.era = Era::Atomic;
    stock_silo(&mut game);
    city(&mut game, defender.0, 3);
    unit(&mut game, actor.0, "scout", 1);
    let mut sim = nuclear_sim(rules, game);
    sim.game
        .players
        .get_mut(defender)
        .unwrap()
        .research
        .selected = Some("pottery".into());
    sim.game
        .players
        .get_mut(defender)
        .unwrap()
        .civic_research
        .selected = Some("code_of_laws".into());
    sim.game.active_player = defender;
    sim.execute(
        defender,
        Core::System(SystemCommand::Diplomacy(diplomacy::Command::DeclareWar {
            target: actor,
            casus_belli: diplomacy::CasusBelli::Surprise,
        })),
    )
    .unwrap();
    let started = sim.game.turn;
    sim.game.turn += 3;
    sim.game.active_player = actor;
    let declarations = sim.game.systems.diplomacy.gossip.len();

    sim.execute(actor, engine_silo_launch(Device::Nuclear))
        .unwrap();

    let war = &sim.game.systems.diplomacy.wars[&Diplomacy::key(actor, defender)];
    assert_eq!(
        (war.aggressor, war.started, war.casus_belli),
        (defender, started, diplomacy::CasusBelli::Surprise)
    );
    assert_eq!(sim.game.systems.diplomacy.gossip.len(), declarations);
    assert_eq!(history(&sim.game, defender.0, DeclarationOfWarReceived), 0);
    assert_eq!(sim.game.systems.diplomacy.weariness[&actor], 12 * 52);
    assert_eq!(diplomacy::grievances(&sim.game, defender, actor), 100);
}

#[test]
fn nuclear_launch_preserves_direct_and_defensive_peace_locks() {
    use c6_sim::congress::{Competition, EmergencyKind};
    let (rules, mut game) = fixture_with_players(5);
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    let protected_ally = PlayerId(2);
    let unprotected_ally = PlayerId(3);
    let emergency_target = PlayerId(4);
    game.diplomacy.relation_mut(actor, defender).at_war = false;
    city(&mut game, defender.0, 3);
    let emergency_city = city(&mut game, emergency_target.0, 15);
    for member in [actor, protected_ally] {
        game.diplomacy.relation_mut(member, emergency_target).at_war = true;
    }
    for ally in [protected_ally, unprotected_ally] {
        game.systems.diplomacy.alliances.insert(
            Diplomacy::key(defender, ally),
            diplomacy::Alliance {
                a: defender,
                b: ally,
                kind: diplomacy::AllianceKind::Military,
                experience: 0,
                until: game.turn + 10,
                boost_elapsed: 0,
            },
        );
        game.diplomacy.relation_mut(defender, ally).alliance = true;
    }
    game.systems.congress.competitions.push(Competition {
        kind: EmergencyKind::Military {
            victim: actor,
            aggressor: emergency_target,
            city: emergency_city,
        },
        invited: vec![actor, protected_ally],
        prepared_electorate: false,
        responses: [(actor, true), (protected_ally, true)].into(),
        scores: Default::default(),
        deadline: game.turn + 10,
        started: true,
        resolved: false,
        ballots: Default::default(),
        opens: game.turn,
        announced: true,
        last_scored_turn: game.turn,
        away_turns: 0,
        previous_open_borders: Default::default(),
    });
    stock_silo(&mut game);
    unit(&mut game, actor.0, "scout", 1);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = nuclear_sim(rules, game);
    let command = engine_silo_launch(Device::Nuclear);
    let hidden_plot = PlotId(4);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&hidden_plot);
    let launcher = Launcher::MissileSilo(PlotId(0));
    let launch_options = |view: &c6_sim::player_view::PlayerView<'_>| {
        view.air_launch_options(launcher)
            .into_iter()
            .map(|family| {
                let c6_sim::action_space::ActionFamily::Air(commands) = family.choices else {
                    unreachable!();
                };
                (commands, family.availability)
            })
            .collect::<Vec<_>>()
    };
    let offered = launch_options(&sim.player_view().unwrap());
    assert!(
        offered
            .iter()
            .any(|(choices, _)| choices.contains(&silo_launch(Device::Nuclear)))
    );
    let protected_unit = unit(&mut sim.game, protected_ally.0, "warrior", hidden_plot.0);
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(hidden_plot));
    assert!(
        view.entity_knowledge()
            .is_none_or(|knowledge| { knowledge.units.current(protected_unit).is_none() })
    );
    assert_eq!(launch_options(&view), offered);
    assert!(view.allows(&command).unwrap());
    let before = sim.snapshot_json().unwrap();
    assert_eq!(
        sim.execute(actor, command.clone()).unwrap_err(),
        c6_sim::engine::Error::Invalid(
            "nuclear blast would violate protected diplomatic relationship".into()
        ),
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.game.units.get_mut(protected_unit).unwrap().plot = PlotId(5);

    let mut direct = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
    let exposed_ally = unit(&mut direct.game, unprotected_ally.0, "warrior", 2);
    direct.execute(actor, command.clone()).unwrap();
    let direct_war = &direct.game.systems.diplomacy.wars[&Diplomacy::key(actor, unprotected_ally)];
    assert_eq!(direct_war.aggressor, actor);
    assert!(!direct.game.units.contains(exposed_ally));

    sim.execute(actor, command).unwrap();

    assert!(c6_sim::systems::is_at_war(&sim.game, actor, defender));
    assert!(!c6_sim::systems::is_at_war(
        &sim.game,
        actor,
        protected_ally
    ));
    assert!(c6_sim::systems::is_at_war(
        &sim.game,
        actor,
        unprotected_ally
    ));
    let war = &sim.game.systems.diplomacy.wars[&Diplomacy::key(actor, unprotected_ally)];
    assert_eq!(war.aggressor, unprotected_ally);
    assert!(sim.game.units.contains(protected_unit));
}

#[test]
fn nuclear_war_weariness_uses_the_target_owner_and_ignores_blast_casualties() {
    let (rules, mut game) = fixture_with_players(3);
    let launcher = PlayerId(0);
    let neighbor = PlayerId(1);
    let defender = PlayerId(2);
    game.world.era = Era::Atomic;
    stock_silo(&mut game);
    for plot in [PlotId(3), PlotId(4)] {
        game.board.get_mut(plot).unwrap().owner = Some(defender);
    }
    let casualty = unit(&mut game, defender.0, "warrior", 4);
    let launch_war = diplomacy::directed_key(launcher, defender);
    let neighbor_war = diplomacy::directed_key(launcher, neighbor);

    let mut single = game.clone();
    act(&rules, &mut single, silo_launch(Device::Nuclear));
    assert!(!single.units.contains(casualty));
    let state = &single.systems.diplomacy;
    assert_eq!(state.weariness[&launcher], 624);
    assert!(!state.weariness.contains_key(&defender));
    assert_eq!(state.weariness_battle_plots[&launcher], PlotId(3));
    assert!(!state.weariness_battle_plots.contains_key(&defender));
    assert_eq!(state.weariness_by_war[&launch_war], 624);

    let second_casualty = unit(&mut game, defender.0, "warrior", 5);
    let neighbor_casualty = unit(&mut game, neighbor.0, "warrior", 3);
    let mut unowned_target = game.clone();
    act(&rules, &mut game, silo_launch(Device::Thermonuclear));
    assert!(!game.units.contains(second_casualty));
    assert!(!game.units.contains(neighbor_casualty));
    let state = &game.systems.diplomacy;
    assert_eq!(state.weariness[&launcher], 624);
    assert!(!state.weariness.contains_key(&defender));
    assert!(!state.weariness.contains_key(&neighbor));
    assert_eq!(state.weariness_by_war[&launch_war], 624);
    assert!(!state.weariness_by_war.contains_key(&neighbor_war));

    unowned_target.board.get_mut(PlotId(3)).unwrap().owner = None;
    act(
        &rules,
        &mut unowned_target,
        silo_launch(Device::Thermonuclear),
    );
    let state = &unowned_target.systems.diplomacy;
    assert!(state.weariness_by_war.is_empty());
}
#[test]
fn blocked_and_detonated_launches_use_the_war_type_at_the_result() {
    let (rules, mut game) = fixture_with_players(3);
    let launcher = PlayerId(0);
    let defender = PlayerId(1);
    let neutral = PlayerId(2);
    game.diplomacy.relation_mut(launcher, defender).at_war = false;
    game.world.era = Era::Atomic;
    game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(0);
    game.systems.tactics.strongest_ranged.insert(launcher, 80);
    stock_silo(&mut game);
    city(&mut game, defender.0, 3);
    let sam = unit(&mut game, neutral.0, "mobile_sam", 4);
    let mut detonation = game.clone();
    detonation.units.get_mut(sam).unwrap().plot = PlotId(8);
    let mut expected = game.rng.clone();
    expected.gameplay.below(12);
    let mut sim = nuclear_sim(rules.clone(), game);
    sim.execute(launcher, engine_silo_launch(Device::Nuclear))
        .unwrap();
    let game = &sim.game;
    assert_eq!(game.rng, expected);
    assert_eq!(game.systems.air.arsenals[&launcher].nuclear, 0);
    assert_eq!(game.systems.air.detonations, 0);
    assert!(game.units.contains(sam));
    let state = &game.systems.diplomacy;
    assert!(!state.wars.contains_key(&Diplomacy::key(launcher, defender)));
    assert!(!c6_sim::systems::is_at_war(game, launcher, defender));
    assert_eq!(diplomacy::grievances(game, defender, launcher), 0);
    assert_eq!(state.weariness[&launcher], 192);
    assert_eq!(state.weariness[&defender], 32);
    assert!(!state.weariness.contains_key(&neutral));

    let mut sim = nuclear_sim(rules, detonation);
    sim.execute(launcher, engine_silo_launch(Device::Nuclear))
        .unwrap();
    let state = &sim.game.systems.diplomacy;
    assert_eq!(sim.game.systems.air.detonations, 1);
    assert_eq!(
        state.wars[&Diplomacy::key(launcher, defender)].kind,
        diplomacy::WarKind::Nuclear
    );
    assert_eq!(state.weariness[&launcher], 624);
    assert!(!state.weariness.contains_key(&defender));
    assert!(!state.weariness.contains_key(&neutral));
}

fn assert_missile_delivery(rules: &Ruleset, game: &mut Game, launch: Command, intercepted: bool) {
    let Command::Launch { device, plot, .. } = launch else {
        panic!("expected a launch command");
    };
    let rng = game.rng.clone();
    act(rules, game, launch);
    let arsenal = &game.systems.air.arsenals[&PlayerId(0)];
    assert_eq!(arsenal.nuclear, u32::from(device == Device::Thermonuclear));
    assert_eq!(arsenal.thermonuclear, u32::from(device == Device::Nuclear));
    assert_eq!(game.systems.air.detonations, u32::from(!intercepted));
    assert_eq!(air::fallout_at(game, plot), !intercepted);
    assert_eq!(game.rng, rng);
}

#[test]
fn authored_silo_uses_the_strongest_living_owned_ranged_unit() {
    let (mut rules, mut game) = fixture();
    rules.id = "authored-missile-strength".into();
    stock_silo(&mut game);
    unit(&mut game, 1, "anti_air_gun", 4);
    rules.units.get_mut("field_cannon").unwrap().ranged = 200;
    rules.units.get_mut("rocket_artillery").unwrap().bombard = 200;
    unit(&mut game, 0, "rocket_artillery", 8);
    unit(&mut game, 1, "field_cannon", 9);
    let dead = unit(&mut game, 0, "field_cannon", 10);
    game.units.get_mut(dead).unwrap().hp = 0;
    game.systems
        .tactics
        .strongest_ranged
        .insert(PlayerId(0), 200);
    let gun = unit(&mut game, 0, "machine_gun", 11);
    unit(&mut game, 0, "slinger", 12);

    for (ranged, formation, intercepted) in [(89, 1, true), (90, 1, false), (85, 3, false)] {
        rules.units.get_mut("machine_gun").unwrap().ranged = ranged;
        let mut candidate = game.clone();
        candidate
            .systems
            .tactics
            .units
            .entry(gun)
            .or_default()
            .formation = formation;
        assert_missile_delivery(
            &rules,
            &mut candidate,
            silo_launch(Device::Nuclear),
            intercepted,
        );
    }
}

#[test]
fn authored_submarine_uses_its_ranged_strength_against_surface_defenses() {
    let (mut rules, mut game) = fixture();
    rules.id = "authored-missile-strength".into();
    stock_silo(&mut game);
    game.board.get_mut(PlotId(6)).unwrap().terrain = Terrain::Coast;
    let sub = unit(&mut game, 0, "nuclear_submarine", 6);
    rules.units.get_mut("machine_gun").unwrap().ranged = 200;
    unit(&mut game, 0, "machine_gun", 8);

    for device in [Device::Nuclear, Device::Thermonuclear] {
        for (defender, formation, intercepted) in [
            ("anti_air_gun", 1, false),
            ("battleship", 1, false),
            ("mobile_sam", 1, true),
            ("mobile_sam", 3, false),
            ("missile_cruiser", 3, true),
        ] {
            let mut candidate = game.clone();
            if matches!(defender, "battleship" | "missile_cruiser") {
                candidate.board.get_mut(PlotId(4)).unwrap().terrain = Terrain::Coast;
            }
            unit(&mut candidate, 1, defender, 4);
            candidate
                .systems
                .tactics
                .units
                .entry(sub)
                .or_default()
                .formation = formation;
            assert_missile_delivery(
                &rules,
                &mut candidate,
                Command::Launch {
                    launcher: Launcher::NuclearSubmarine(sub),
                    device,
                    plot: PlotId(3),
                },
                intercepted,
            );
            let launcher = candidate.units.get(sub).unwrap();
            assert_eq!(launcher.attacks_remaining, 0);
            assert!(launcher.movement.is_empty());
        }
    }
}

#[test]
fn authored_missile_defense_uses_the_strongest_battery_with_same_owner_support() {
    let (mut rules, mut game) = fixture_with_players(3);
    rules.id = "authored-missile-strength".into();
    stock_silo(&mut game);
    game.board.get_mut(PlotId(4)).unwrap().terrain = Terrain::Coast;
    game.board.get_mut(PlotId(6)).unwrap().terrain = Terrain::Coast;
    let sub = unit(&mut game, 0, "nuclear_submarine", 6);
    let launch = Command::Launch {
        launcher: Launcher::NuclearSubmarine(sub),
        device: Device::Nuclear,
        plot: PlotId(3),
    };

    for (owner, kind, embarked, ranged, intercepted) in [
        (1, "destroyer", false, 103, true),
        (1, "destroyer", false, 105, false),
        (2, "destroyer", false, 103, false),
        (1, "anti_air_gun", true, 103, true),
    ] {
        rules.units.get_mut("nuclear_submarine").unwrap().ranged = ranged;
        let mut candidate = game.clone();
        let supporter = unit(&mut candidate, owner, kind, 4);
        candidate.units.get_mut(supporter).unwrap().embarked = embarked;
        unit(&mut candidate, 1, "mobile_sam", 3);
        assert_missile_delivery(&rules, &mut candidate, launch.clone(), intercepted);
    }
}

#[test]
fn authored_missile_defense_requires_a_surface_battery_covering_the_strike_center() {
    let (mut rules, mut game) = fixture();
    rules.id = "authored-missile-strength".into();
    stock_silo(&mut game);
    let launch = silo_launch(Device::Thermonuclear);
    let outside = unit(&mut game, 1, "mobile_sam", 1);
    let embarked = unit(&mut game, 1, "mobile_sam", 4);
    game.board.get_mut(PlotId(4)).unwrap().terrain = Terrain::Coast;
    game.units.get_mut(embarked).unwrap().embarked = true;
    city(&mut game, 1, 6);
    let fighter = unit(&mut game, 1, "jet_fighter", 6);
    air::reconcile(&rules, &mut game);
    let patrol = Command::Patrol {
        unit: fighter,
        plot: PlotId(3),
    };
    air::validate(&rules, &game, PlayerId(1), &patrol).unwrap();
    air::apply(&rules, &mut game, PlayerId(1), patrol);

    let mut covered = game.clone();
    covered.units.get_mut(outside).unwrap().plot = PlotId(2);
    assert_missile_delivery(&rules, &mut covered, launch.clone(), true);
    assert_missile_delivery(&rules, &mut game, launch, false);
    assert!(!game.units.contains(outside));
    assert!(!game.units.contains(embarked));
}

#[test]
fn stock_silo_rolls_one_damage_check_and_prefers_the_impact_plot() {
    let (rules, mut game) = fixture();
    stock_silo(&mut game);
    game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(0);
    let launcher = PlayerId(0);
    game.systems.tactics.strongest_ranged.insert(launcher, 80);
    let adjacent = unit(&mut game, 1, "mobile_sam", 4);
    let mut center = game.clone();
    unit(&mut center, 1, "anti_air_gun", 3);
    let mut expected = game.rng.clone();
    expected.gameplay.below(12);
    act(&rules, &mut game, silo_launch(Device::Nuclear));
    act(&rules, &mut center, silo_launch(Device::Nuclear));
    assert_eq!(game.rng, expected);
    assert_eq!(center.rng, expected);
    assert_eq!(game.systems.air.detonations, 0);
    assert_eq!(center.systems.air.detonations, 1);
    assert!(game.units.contains(adjacent));
}

#[test]
fn stock_submarine_checks_starting_hull_without_applying_missile_damage() {
    let (rules, mut game) = fixture();
    stock_silo(&mut game);
    game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(0);
    game.board.get_mut(PlotId(6)).unwrap().terrain = Terrain::Coast;
    let sub = unit(&mut game, 0, "nuclear_submarine", 6);
    let launch = Command::Launch {
        launcher: Launcher::NuclearSubmarine(sub),
        device: Device::Nuclear,
        plot: PlotId(3),
    };
    let mut unopposed = game.clone();
    unopposed.units.get_mut(sub).unwrap().hp = 49;
    assert!(air::validate(&rules, &unopposed, PlayerId(0), &launch).is_err());
    unopposed.units.get_mut(sub).unwrap().hp = 50;
    assert_missile_delivery(&rules, &mut unopposed, launch.clone(), false);
    assert_eq!(unopposed.units.get(sub).unwrap().hp, 50);

    unit(&mut game, 1, "anti_air_gun", 4);
    let mut expected = game.rng.clone();
    expected.gameplay.below(12);
    for (hp, detonations) in [(100, 1), (80, 0)] {
        let mut candidate = game.clone();
        candidate.units.get_mut(sub).unwrap().hp = hp;
        act(&rules, &mut candidate, launch.clone());
        assert_eq!(candidate.rng, expected);
        assert_eq!(candidate.systems.air.detonations, detonations);
        assert_eq!(candidate.units.get(sub).unwrap().hp, hp);
        assert_eq!(candidate.units.get(sub).unwrap().attacks_remaining, 0);
    }
    for (draw, detonations) in [(10, 1), (11, 0)] {
        let seed = (0..)
            .find(|&seed| c6_sim::rng::Rng::stock_gameplay(seed).below(12) == Some(draw))
            .unwrap();
        let mut candidate = game.clone();
        candidate.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(seed);
        let mut expected = candidate.rng.clone();
        expected.gameplay.below(12);
        act(&rules, &mut candidate, launch.clone());
        assert_eq!(candidate.rng, expected);
        assert_eq!(candidate.systems.air.detonations, detonations);
        assert_eq!(candidate.units.get(sub).unwrap().hp, 100);
    }
}

#[test]
fn air_weariness_counts_the_striker_loss_against_only_the_principal_target() {
    let (rules, mut game) = fixture_with_players(3);
    let attacker = PlayerId(0);
    let defender = PlayerId(1);
    let interceptor = PlayerId(2);
    let home = city(&mut game, attacker.0, 0);
    let target = city(&mut game, defender.0, 3);
    let bomber = unit(&mut game, attacker.0, "bomber", 0);
    game.units.get_mut(bomber).unwrap().hp = 1;
    game.systems.air.aircraft.insert(
        bomber,
        air::Aircraft {
            base: Base::City(home),
            patrol: None,
        },
    );
    unit(&mut game, interceptor.0, "mobile_sam", 4);
    act(
        &rules,
        &mut game,
        Command::Strike {
            unit: bomber,
            target: Target::City(target),
        },
    );
    assert!(!game.units.contains(bomber));
    let balances = &game.systems.diplomacy.weariness_by_war;
    assert_eq!(balances.len(), 2);
    assert_eq!(balances[&diplomacy::directed_key(attacker, defender)], 80);
    assert_eq!(balances[&diplomacy::directed_key(defender, attacker)], 32);
}

#[test]
fn nuclear_war_weariness_for_an_unmapped_war_can_charge_both_principals() {
    let (rules, mut game) = fixture();
    let launcher = PlayerId(0);
    let defender = PlayerId(1);
    game.world.era = Era::Atomic;
    stock_silo(&mut game);
    let mut empty = game.clone();
    act(&rules, &mut empty, silo_launch(Device::Nuclear));
    assert_eq!(empty.systems.air.detonations, 1);
    assert!(empty.systems.diplomacy.weariness.is_empty());

    let city = city(&mut game, defender.0, 3);
    act(&rules, &mut game, silo_launch(Device::Nuclear));
    assert_eq!(game.cities.get(city).unwrap().population, 8);
    let state = &game.systems.diplomacy;
    assert_eq!(state.weariness[&launcher], 192);
    assert_eq!(state.weariness[&defender], 32);
}
#[test]
fn nuclear_war_weariness_uses_persistent_directed_balances() {
    let (rules, mut game) = fixture_with_players(3);
    let launcher = PlayerId(0);
    let other_war = PlayerId(1);
    let defender = PlayerId(2);
    game.world.era = Era::Atomic;
    stock_silo(&mut game);
    let home = city(&mut game, launcher.0, 1);
    game.board.get_mut(PlotId(3)).unwrap().owner = Some(defender);
    game.players
        .get_mut(launcher)
        .unwrap()
        .met
        .extend([other_war, defender]);
    let declare_war = diplomacy::Command::DeclareWar {
        target: defender,
        casus_belli: diplomacy::CasusBelli::Surprise,
    };
    diplomacy::validate(&rules, &game, launcher, &declare_war).unwrap();
    diplomacy::apply(&rules, &mut game, launcher, declare_war);

    for _ in 0..6 {
        diplomacy::record_combat(&rules, &mut game, launcher, other_war, true, false);
    }
    diplomacy::record_combat(&rules, &mut game, launcher, defender, true, false);
    assert_eq!(game.systems.diplomacy.weariness[&launcher], 584);
    act(&rules, &mut game, silo_launch(Device::Nuclear));
    let state = &game.systems.diplomacy;
    assert_eq!(state.weariness[&launcher], 1_208);
    assert_eq!(
        state.weariness_by_war[&diplomacy::directed_key(launcher, defender)],
        104 + 624,
    );
    let other_key = diplomacy::directed_key(launcher, other_war);
    let defender_key = diplomacy::directed_key(launcher, defender);
    assert_eq!(diplomacy::war_weariness_city_amenities(&game, home), 0);

    game.turn += 1;
    diplomacy::on_round(&rules, &mut game);
    assert_eq!(game.systems.diplomacy.weariness_by_war[&other_key], 480);
    diplomacy::settle_war_weariness(&mut game, launcher);
    assert_eq!(game.systems.diplomacy.weariness_by_war[&other_key], 430);
    assert_eq!(game.systems.diplomacy.weariness_by_war[&defender_key], 678);
    assert_eq!(diplomacy::war_weariness_city_amenities(&game, home), -2);
    // The two remaining fractions each fall below 400, even though their sum does not.
    for _ in 0..6 {
        game.turn += 1;
        diplomacy::settle_war_weariness(&mut game, launcher);
    }
    assert_eq!(game.systems.diplomacy.weariness[&launcher], 508);
    assert_eq!(diplomacy::war_weariness_city_amenities(&game, home), 0);
}
#[test]
fn city_production_unlocks_and_builds_device_through_engine() {
    use c6_sim::engine::{Command as Core, Simulator};
    use std::sync::Arc;
    let rules = Arc::new(stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let actor = sim.game.active_player;
    sim.execute(
        actor,
        Core::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    let settler = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&id| sim.game.units.get(id).unwrap().kind == "settler")
        .unwrap();
    sim.execute(
        actor,
        Core::FoundCity {
            settler,
            name: "Atomic test".into(),
        },
    )
    .unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("nuclear_fission".into());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("uranium".into(), 100);
    sim.execute(
        actor,
        Core::SetProduction {
            city,
            production: Production::Project("manhattan_project".into()),
        },
    )
    .unwrap();
    c6_sim::production::add(
        &rules,
        &mut sim.game,
        city,
        rules.projects["manhattan_project"].cost,
    )
    .unwrap();
    owner_activation::next_activation(&mut sim, actor);
    assert!(sim.game.systems.air.arsenals[&actor].manhattan);
    let initial_uranium = sim.game.players.get(actor).unwrap().resources["uranium"];
    sim.execute(
        actor,
        Core::SetProduction {
            city,
            production: Production::Project("build_nuclear_device".into()),
        },
    )
    .unwrap();
    c6_sim::production::add(
        &rules,
        &mut sim.game,
        city,
        rules.projects["build_nuclear_device"].cost,
    )
    .unwrap();
    owner_activation::next_activation(&mut sim, actor);
    assert_eq!(sim.game.systems.air.arsenals[&actor].nuclear, 1);
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources["uranium"],
        initial_uranium - 10
    );
    let json = sim.snapshot_json().unwrap();
    let loaded = Simulator::from_snapshot_json(rules, &json).unwrap();
    assert_eq!(loaded.game.systems.air.arsenals[&actor].nuclear, 1);
    assert_eq!(loaded.game.rng, sim.game.rng);
}
#[test]
fn device_projects_reserve_shared_stock_and_spend_at_first_update() {
    use c6_sim::{
        action_space::Availability,
        engine,
        player_view::{ConstructionCategory, ConstructionMethod},
        production, query,
    };

    for (speed_percent, nuclear_cost, thermonuclear_cost) in [(67, 6, 13), (300, 30, 60)] {
        let (rules, mut game) = fixture();
        game.systems.environment.speed_percent = speed_percent;
        let first = city(&mut game, 0, 0);
        let second = city(&mut game, 0, 5);
        let actor = game.active_player;
        air::on_project_completed(&mut game, actor, "manhattan_project");
        air::on_project_completed(&mut game, actor, "operation_ivy");
        let total = nuclear_cost + thermonuclear_cost;
        let player = game.players.get_mut(actor).unwrap();
        player
            .technologies
            .extend(["nuclear_fission".into(), "nuclear_fusion".into()]);
        player.resources.insert("uranium".into(), total - 1);
        let mut sim = nuclear_sim(rules, game);
        let balances = |sim: &Simulator| {
            let p = sim.game.players.get(actor).unwrap();
            (p.resources["uranium"], p.reserved_resources["uranium"])
        };
        let nuclear = Production::Project("build_nuclear_device".into());
        let thermonuclear = Production::Project("build_thermonuclear_device".into());
        let lists_thermonuclear = |sim: &Simulator, city| {
            sim.player_view()
                .unwrap()
                .construction_candidates(
                    city,
                    ConstructionCategory::Projects,
                    ConstructionMethod::Select,
                )
                .unwrap()
                .iter()
                .any(|(item, choice)| {
                    item == &thermonuclear
                        && !matches!(choice.availability, Availability::Unconfirmed { .. })
                })
        };
        sim.execute(
            actor,
            Core::SetProduction {
                city: first,
                production: nuclear.clone(),
            },
        )
        .unwrap();
        assert_eq!(balances(&sim), (total - 1, nuclear_cost));
        let order = Core::SetProduction {
            city: second,
            production: thermonuclear.clone(),
        };
        let before = sim.snapshot_json().unwrap();
        assert!(!lists_thermonuclear(&sim, second));
        assert!(
            sim.player_view()
                .unwrap()
                .assess_construction(second, &thermonuclear, ConstructionMethod::Select,)
                .is_err()
        );
        assert!(sim.execute(actor, order.clone()).is_err());
        let replace = Core::SetProduction {
            city: first,
            production: thermonuclear.clone(),
        };
        assert!(!lists_thermonuclear(&sim, first));
        assert!(sim.execute(actor, replace).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);

        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert("uranium".into(), total);
        assert!(lists_thermonuclear(&sim, second));
        assert!(
            sim.player_view()
                .unwrap()
                .assess_construction(second, &thermonuclear, ConstructionMethod::Select,)
                .is_ok()
        );
        sim.execute(actor, order).unwrap();
        assert_eq!(balances(&sim), (total, total));

        let footprint =
            |sim: &Simulator| c6_sim::environment::cumulative_carbon_footprint(&sim.game, actor);
        let cost = query::production_cost_in_city(&sim.rules, &sim.game, first, &nuclear).unwrap();
        production::add(&sim.rules, &mut sim.game, first, 0).unwrap();
        assert_eq!(balances(&sim), (thermonuclear_cost, thermonuclear_cost));
        assert_eq!(
            footprint(&sim),
            i64::from(nuclear_cost) * 768 / i64::from(speed_percent) * 100 / 1000
        );
        let saved = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
        production::add(&sim.rules, &mut sim.game, first, cost).unwrap();
        assert_eq!(
            balances(&sim),
            (
                thermonuclear_cost - nuclear_cost,
                thermonuclear_cost - nuclear_cost
            )
        );
        assert!(engine::complete_city_production(
            &sim.rules,
            &mut sim.game,
            first,
            &mut Vec::new()
        ));
        assert_eq!(
            balances(&sim),
            (
                thermonuclear_cost - nuclear_cost,
                (thermonuclear_cost - 2 * nuclear_cost).max(0)
            )
        );

        let cost =
            query::production_cost_in_city(&sim.rules, &sim.game, second, &thermonuclear).unwrap();
        production::add(&sim.rules, &mut sim.game, second, cost).unwrap();
        assert_eq!(balances(&sim), (0, 0));
        let raw = i64::from(2 * nuclear_cost + thermonuclear_cost) * 768;
        assert_eq!(footprint(&sim), raw / i64::from(speed_percent) * 100 / 1000);
        assert!(engine::complete_city_production(
            &sim.rules,
            &mut sim.game,
            second,
            &mut Vec::new()
        ));
        let arsenal = &sim.game.systems.air.arsenals[&actor];
        assert_eq!((arsenal.nuclear, arsenal.thermonuclear), (1, 1));
    }
}

#[test]
fn unaffordable_project_head_releases_other_production_reservations() {
    use c6_sim::production::QueueEdit;

    let (rules, mut game) = fixture();
    let first = city(&mut game, 0, 0);
    let second = city(&mut game, 0, 5);
    let actor = game.active_player;
    air::on_project_completed(&mut game, actor, "manhattan_project");
    air::on_project_completed(&mut game, actor, "operation_ivy");
    let player = game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend(["nuclear_fission".into(), "nuclear_fusion".into()]);
    player.resources.insert("uranium".into(), 10);
    let mut sim = nuclear_sim(rules, game);
    sim.execute(
        actor,
        Core::SetProduction {
            city: first,
            production: Production::Project("build_nuclear_device".into()),
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Core::SetProduction {
            city: second,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    let alternative = Production::Building("monument".into());
    for item in [
        Production::Project("build_thermonuclear_device".into()),
        alternative.clone(),
    ] {
        sim.execute(
            actor,
            Core::EditProductionQueue {
                city: second,
                edit: QueueEdit::Append { item },
            },
        )
        .unwrap();
    }
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.reserved_resources["uranium"], 10);
    sim.execute(
        actor,
        Core::EditProductionQueue {
            city: second,
            edit: QueueEdit::RemoveActive,
        },
    )
    .unwrap();
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.reserved_resources["uranium"], 0);
    assert_eq!(player.resources["uranium"], 10);
    assert_eq!(
        sim.game.cities.get(second).unwrap().production.as_ref(),
        Some(&alternative)
    );
}

#[test]
fn airstrip_capacity_and_base_pillage_destroy_unhoused_aircraft() {
    let (rules, mut game) = fixture();
    let p = game.board.get_mut(PlotId(0)).unwrap();
    p.owner = Some(PlayerId(0));
    p.improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    let first = unit(&mut game, 0, "fighter", 0);
    let second = unit(&mut game, 0, "bomber", 0);
    let third = unit(&mut game, 0, "biplane", 0);
    let overflow = unit(&mut game, 0, "fighter", 0);
    air::reconcile(&rules, &mut game);
    assert!(
        game.units.contains(first) && game.units.contains(second) && game.units.contains(third)
    );
    assert!(!game.units.contains(overflow));
    assert!(!air::can_deploy(&rules, &game, PlayerId(0), PlotId(0)));
    air::validate_state(&rules, &game).unwrap();
    game.board
        .get_mut(PlotId(0))
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    air::reconcile(&rules, &mut game);
    air::validate_state(&rules, &game).unwrap();
    assert_eq!(game.systems.air.aircraft.len(), 3);
    air::on_player_turn(&rules, &mut game, PlayerId(0));
    assert!(game.systems.air.aircraft.is_empty());
    assert!(
        !game.units.contains(first) && !game.units.contains(second) && !game.units.contains(third)
    );
}

fn aerodrome(g: &mut Game, city: CityId, plot: PlotId) -> DistrictId {
    let owner = g.cities.get(city).unwrap().owner;
    let id = g.districts.insert(District {
        city,
        kind: DistrictKind::Aerodrome,
        plot,
        ..Default::default()
    });
    let city = g.cities.get_mut(city).unwrap();
    city.districts.push(id);
    city.territory.insert(plot);
    let tile = g.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.district = Some(id);
    id
}

fn airport(g: &mut Game, owner: u32, center: u32, plot: u32) -> DistrictId {
    let city = city(g, owner, center);
    let id = aerodrome(g, city, PlotId(plot));
    let buildings = &mut g.districts.get_mut(id).unwrap().buildings;
    buildings.install("hangar".into());
    buildings.install("airport".into());
    id
}

fn recovery_fixture() -> (Simulator, CityId, CityId) {
    let (mut rules, mut game) = fixture();
    let home = city(&mut game, 0, 0);
    let enemy = city(&mut game, 1, 4);
    rules.technologies.get_mut("pottery").unwrap().cost = 100_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 100_000;
    for (_, p) in game.players.iter_mut() {
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
        p.resources.insert("oil".into(), 50);
        p.resources.insert("aluminum".into(), 50);
        p.gold.set_cents(100_000);
    }
    for city in [home, enemy] {
        game.cities.get_mut(city).unwrap().loyalty = 100;
        c6_sim::production::select(&rules, &mut game, city, Production::Unit("settler".into()))
            .unwrap();
    }
    (
        Simulator {
            rules: rules.into(),
            game,
        },
        home,
        enemy,
    )
}

fn unlock_aircraft_upgrade(sim: &mut Simulator, actor: PlayerId, target: &str) {
    let requirements = &sim.rules.units[target].requirements;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.extend(requirements.technology.clone());
    player.civics.extend(requirements.civic.clone());
    player.resources.remove("aluminum");
    configuration_fixture::repair(sim, actor);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
}

#[test]
fn stock_based_aircraft_upgrade_stays_with_its_parent_without_aluminum() {
    let actor = PlayerId(0);
    for (kind, target, gold) in [
        ("fighter", "jet_fighter", 27_000),
        ("bomber", "jet_bomber", 29_000),
    ] {
        let (mut sim, home, _) = recovery_fixture();
        let aerodrome_plot = PlotId(1);
        let aerodrome = aerodrome(&mut sim.game, home, aerodrome_plot);
        let coast = PlotId(2);
        let tile = sim.game.board.get_mut(coast).unwrap();
        tile.owner = Some(actor);
        tile.terrain = Terrain::Coast;
        sim.game
            .cities
            .get_mut(home)
            .unwrap()
            .territory
            .insert(coast);
        let carrier = unit(&mut sim.game, actor.0, "aircraft_carrier", coast.0);
        let city_plot = sim.game.cities.get(home).unwrap().plot;
        let bases = [
            (Base::City(home), city_plot),
            (Base::Aerodrome(aerodrome), aerodrome_plot),
            (Base::Carrier(carrier), coast),
        ];
        let aircraft = bases.map(|(base, plot)| {
            let old = unit(&mut sim.game, actor.0, kind, plot.0);
            (base, plot, old)
        });
        let carrier_sibling = unit(&mut sim.game, actor.0, "fighter", coast.0);
        air::reconcile(&sim.rules, &mut sim.game);
        unlock_aircraft_upgrade(&mut sim, actor, target);

        for (base, plot, old) in aircraft {
            let basing = air::Aircraft { base, patrol: None };
            assert_eq!(sim.game.systems.air.aircraft[&old], basing);
            let order = Core::UpgradeUnit { unit: old };
            let view = sim.player_view().unwrap();
            assert!(view.allows(&order).unwrap());
            sim.validate(actor, &order).unwrap();
            let upgrade = view.upgrade_option(old).unwrap();
            assert_eq!(upgrade.target, target);
            assert_eq!(upgrade.quote.resource, None);
            assert_eq!(upgrade.quote.gold, gold);
            let before = sim.game.players.get(actor).unwrap().gold.cents();

            let id = upgrade_replacement::upgrade(&mut sim, actor, old);
            let successor = sim.game.units.get(id).unwrap();
            assert_eq!(successor.kind, target);
            assert_eq!(successor.plot, plot);
            assert!(successor.movement.is_empty());
            assert_eq!(sim.game.systems.air.aircraft.get(&id), Some(&basing));
            assert!(!sim.game.systems.air.aircraft.contains_key(&old));
            if base == Base::Carrier(carrier) {
                assert!(sim.game.systems.air.attachment_order.ends_with(&[id]));
                assert_eq!(sim.game.systems.air.aircraft[&carrier_sibling], basing);
            }
            let player = sim.game.players.get(actor).unwrap();
            assert_eq!(player.gold.cents(), before - gold);
            assert_eq!(player.available_resource("aluminum"), 0);
        }

        air::validate_state(&sim.rules, &sim.game).unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        assert_eq!(
            restored.game.systems.air.aircraft,
            sim.game.systems.air.aircraft
        );
        assert_eq!(
            restored.game.systems.air.attachment_order,
            sim.game.systems.air.attachment_order
        );
    }
}

#[test]
fn stock_biplane_upgrade_pays_for_the_new_strategic_resource() {
    let (mut sim, home, _) = recovery_fixture();
    let actor = PlayerId(0);
    let old = unit(&mut sim.game, actor.0, "biplane", 0);
    air::reconcile(&sim.rules, &mut sim.game);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civilization = "arabia".into();
    player.leader = sim.rules.civilizations["arabia"]
        .default_leader
        .clone()
        .into();
    unlock_aircraft_upgrade(&mut sim, actor, "fighter");
    let order = Core::UpgradeUnit { unit: old };
    assert!(!sim.player_view().unwrap().allows(&order).unwrap());
    assert!(sim.validate(actor, &order).is_err());

    let player = sim.game.players.get_mut(actor).unwrap();
    player.resources.insert("aluminum".into(), 1);
    let oil = player.available_resource("oil");
    let view = sim.player_view().unwrap();
    assert!(view.allows(&order).unwrap());
    let upgrade = view.upgrade_option(old).unwrap();
    assert_eq!(upgrade.target, "fighter");
    let payment = upgrade.quote.resource.unwrap();
    assert_eq!(payment.resource, "aluminum");
    assert_eq!(payment.amount, 1);

    let id = upgrade_replacement::upgrade(&mut sim, actor, old);
    assert_eq!(sim.game.units.get(id).unwrap().kind, "fighter");
    assert_eq!(sim.game.systems.air.aircraft[&id].base, Base::City(home));
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.available_resource("aluminum"), 0);
    assert_eq!(player.available_resource("oil"), oil);
}

#[test]
fn stock_fighter_upgrade_uses_territory_at_the_patrol_plot() {
    let (mut sim, home, _) = recovery_fixture();
    let actor = PlayerId(0);
    let old = unit(&mut sim.game, actor.0, "fighter", 0);
    let patrol = PlotId(1);
    air::reconcile(&sim.rules, &mut sim.game);
    act(
        &sim.rules,
        &mut sim.game,
        Command::Patrol {
            unit: old,
            plot: patrol,
        },
    );
    sim.game.units.get_mut(old).unwrap().movement = c6_sim::MovementPoints::ONE;
    unlock_aircraft_upgrade(&mut sim, actor, "jet_fighter");
    let order = Core::UpgradeUnit { unit: old };

    for owner in [None, Some(PlayerId(1))] {
        sim.game.board.get_mut(patrol).unwrap().owner = owner;
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let before = sim.snapshot_json().unwrap();
        let view = sim.player_view().unwrap();
        assert!(view.upgrade_option(old).is_none());
        assert!(!view.allows(&order).unwrap());
        assert!(sim.validate(actor, &order).is_err());
        let error = sim.execute(actor, order.clone()).unwrap_err();
        assert!(error.to_string().contains("friendly territory"), "{error}");
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }

    sim.game.board.get_mut(patrol).unwrap().owner = Some(actor);
    sim.game
        .cities
        .get_mut(home)
        .unwrap()
        .territory
        .insert(patrol);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.reserved_resources.insert("aluminum".into(), 1);
    assert_eq!(player.available_resource("aluminum"), -1);
    let before = sim.snapshot_json().unwrap();
    let view = sim.player_view().unwrap();
    assert!(view.upgrade_option(old).is_none());
    assert!(!view.allows(&order).unwrap());
    assert!(sim.validate(actor, &order).is_err());
    let error = sim.execute(actor, order.clone()).unwrap_err();
    assert!(error.to_string().contains("strategic stock"), "{error}");
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .reserved_resources
        .remove("aluminum");

    let view = sim.player_view().unwrap();
    assert_eq!(view.upgrade_option(old).unwrap().target, "jet_fighter");
    assert!(view.allows(&order).unwrap());
    sim.validate(actor, &order).unwrap();
    let id = upgrade_replacement::upgrade(&mut sim, actor, old);
    assert_eq!(sim.game.units.get(id).unwrap().plot, patrol);
    assert_eq!(
        sim.game.systems.air.aircraft[&id],
        air::Aircraft {
            base: Base::City(home),
            patrol: Some(patrol),
        }
    );
    assert!(sim.game.units.get(id).unwrap().movement.is_empty());
    assert!(!sim.game.systems.air.aircraft.contains_key(&old));
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn stock_fighter_upgrade_retains_parent_when_the_patrol_plot_refuses_placement() {
    let (mut sim, home, _) = recovery_fixture();
    let actor = PlayerId(0);
    let coast = PlotId(2);
    sim.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    let carrier = unit(&mut sim.game, actor.0, "aircraft_carrier", coast.0);
    let old = unit(&mut sim.game, actor.0, "fighter", coast.0);
    let sibling = unit(&mut sim.game, actor.0, "fighter", coast.0);
    let patrol = PlotId(1);
    air::reconcile(&sim.rules, &mut sim.game);
    act(
        &sim.rules,
        &mut sim.game,
        Command::Patrol {
            unit: old,
            plot: patrol,
        },
    );
    let tile = sim.game.board.get_mut(patrol).unwrap();
    tile.owner = Some(actor);
    tile.terrain = Terrain::Mountain;
    sim.game
        .cities
        .get_mut(home)
        .unwrap()
        .territory
        .insert(patrol);
    let old_state = sim.game.units.get_mut(old).unwrap();
    old_state.movement = c6_sim::MovementPoints::ONE;
    old_state.hp = 67;
    unlock_aircraft_upgrade(&mut sim, actor, "jet_fighter");

    let order = Core::UpgradeUnit { unit: old };
    let view = sim.player_view().unwrap();
    let quoted_gold = view.upgrade_option(old).unwrap().quote.gold;
    assert!(view.allows(&order).unwrap());
    sim.validate(actor, &order).unwrap();
    let before = sim.game.players.get(actor).unwrap().gold.cents();
    sim.execute(actor, order).unwrap();
    assert!(!sim.game.units.contains(old));
    assert!(!sim.game.systems.air.aircraft.contains_key(&old));

    let id = *sim.game.systems.air.attachment_order.last().unwrap();
    assert_eq!(
        sim.game.systems.air.aircraft[&id],
        air::Aircraft {
            base: Base::Carrier(carrier),
            patrol: Some(patrol),
        }
    );
    assert!(!sim.game.units.contains(id));
    assert!(sim.player_view().unwrap().owned_unit(id).is_none());
    assert_eq!(sim.game.systems.air.attachment_order, [sibling, id]);
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.gold.cents(), before - quoted_gold);
    assert_eq!(player.available_resource("aluminum"), 0);
    assert!(!air::can_deploy(&sim.rules, &sim.game, actor, coast));

    let farther_coast = PlotId(20);
    let range = sim.rules.units["jet_fighter"].movement as u32;
    assert!(sim.game.board.distance(farther_coast, patrol).unwrap() > range);
    sim.game.board.get_mut(farther_coast).unwrap().terrain = Terrain::Coast;
    sim.game.units.get_mut(carrier).unwrap().plot = farther_coast;
    air::reconcile(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.units.get(sibling).unwrap().plot, farther_coast);
    assert!(!sim.game.units.contains(id));

    let snapshot = sim.snapshot_json().unwrap();
    let saved: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let registration = &saved["game"]["units"]["unplaced"][id.0.to_string()];
    assert_eq!(registration["kind"], "jet_fighter");
    assert_eq!(registration["upgrade"]["hp"], 67);
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        restored.game.systems.air.aircraft,
        sim.game.systems.air.aircraft
    );
    assert!(!restored.game.units.contains(id));
}

fn upgrade_plotless_fighter(sim: &mut Simulator, home: CityId, base: Base, plot: PlotId) -> UnitId {
    let owner = PlayerId(0);
    let patrol = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&plot| plot.0 > 4)
        .unwrap();
    let old = unit(&mut sim.game, owner.0, "fighter", plot.0);
    air::reconcile(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.air.aircraft[&old].base, base);
    act(
        &sim.rules,
        &mut sim.game,
        Command::Patrol {
            unit: old,
            plot: patrol,
        },
    );
    let tile = sim.game.board.get_mut(patrol).unwrap();
    tile.terrain = Terrain::Mountain;
    tile.owner = Some(owner);
    sim.game
        .cities
        .get_mut(home)
        .unwrap()
        .territory
        .insert(patrol);
    let fighter = sim.game.units.get_mut(old).unwrap();
    fighter.movement = c6_sim::MovementPoints::ONE;
    fighter.hp = 67;
    fighter.experience = 20;
    fighter.promotions.insert("dogfighting".into());
    unlock_aircraft_upgrade(sim, owner, "jet_fighter");
    sim.execute(owner, Core::UpgradeUnit { unit: old }).unwrap();
    let id = *sim.game.systems.air.attachment_order.last().unwrap();
    assert_ne!(id, old);
    assert!(!sim.game.units.contains(id));
    assert_eq!(
        sim.game.systems.air.aircraft[&id],
        air::Aircraft {
            base,
            patrol: Some(patrol)
        }
    );
    id
}

fn pillaged_aerodrome_with_plotless_fighter() -> (Simulator, CityId, UnitId) {
    let (mut sim, home, _) = recovery_fixture();
    let actor = PlayerId(0);
    let field_plot = PlotId(1);
    let field = aerodrome(&mut sim.game, home, field_plot);
    unit(&mut sim.game, actor.0, "biplane", 0);
    let id = upgrade_plotless_fighter(&mut sim, home, Base::Aerodrome(field), field_plot);
    sim.game.districts.get_mut(field).unwrap().pillaged = true;
    (sim, home, id)
}

#[test]
fn stock_plotless_aircraft_without_an_evacuation_slot_is_lost_during_owner_activation() {
    let (mut sim, _, id) = pillaged_aerodrome_with_plotless_fighter();
    let mut replay = replay_landlocked_aircraft_fixture(&mut sim);

    for sim in [&mut sim, &mut replay] {
        recover_next_activation(sim);
        assert!(!sim.game.systems.air.aircraft.contains_key(&id));
        assert!(sim.player_view().unwrap().owned_unplaced_unit(id).is_none());
        assert_held_plotless_fighter(sim, id);
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

fn replay_landlocked_aircraft_fixture(sim: &mut Simulator) -> Simulator {
    for (_, city) in sim.game.cities.iter_mut() {
        city.naval_access = Some(false);
    }
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap()
}

fn assert_held_plotless_fighter(sim: &Simulator, id: UnitId) {
    let units = serde_json::to_value(&sim.game.units).unwrap();
    assert!(
        units["owner_rosters"]["0"]["slots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|slot| slot["id"] == serde_json::json!(id)
                && slot["unplaced"]["kind"] == "jet_fighter")
    );
}

#[test]
fn stock_plotless_aircraft_rebases_to_an_available_carrier_during_owner_activation() {
    let (mut sim, _, id) = pillaged_aerodrome_with_plotless_fighter();
    let destination = PlotId(3);
    sim.game.board.get_mut(destination).unwrap().terrain = Terrain::Coast;
    let carrier = unit(&mut sim.game, 0, "aircraft_carrier", destination.0);
    let mut saved: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let registration = &mut saved["game"]["units"]["unplaced"][id.0.to_string()];
    registration["original_owner"] = serde_json::json!(PlayerId(1));
    let slot = saved["game"]["units"]["owner_rosters"]["0"]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .position(|entry| *entry == serde_json::json!(id))
        .unwrap();
    let snapshot = serde_json::to_string(&saved).unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    recover_next_activation(&mut sim);
    assert_eq!(
        sim.game.systems.air.aircraft[&id],
        air::Aircraft {
            base: Base::Carrier(carrier),
            patrol: None
        }
    );
    let view = sim.player_view().unwrap();
    let unit = view.owned_unit(id).unwrap();
    assert_eq!(unit.plot, destination);
    assert_eq!(unit.hp, 67);
    assert_eq!(unit.experience, 20);
    assert!(unit.promotions.contains("dogfighting"));
    assert!(unit.movement.is_empty());
    assert_eq!(unit.attacks_remaining, 1);
    assert_eq!(
        unit.standing_order,
        StandingOrder::Waiting {
            activity: WaitingActivity::Heal,
            operation: None,
        }
    );
    assert!(sim.player_view().unwrap().owned_unplaced_unit(id).is_none());
    assert_eq!(
        sim.game.units.ids_at_plot_in_entry_order(destination),
        [carrier, id]
    );
    let units = serde_json::to_value(&sim.game.units).unwrap();
    assert_eq!(
        units["owner_rosters"]["0"]["slots"][slot],
        serde_json::json!(id)
    );
    assert_eq!(
        units["slots"][id.index()]["original_owner"],
        serde_json::json!(PlayerId(1))
    );
    air::validate_state(&sim.rules, &sim.game).unwrap();
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn stock_plotless_aircraft_keeps_the_first_pairing_when_rebase_placement_is_refused() {
    let (mut sim, home, id) = pillaged_aerodrome_with_plotless_fighter();
    let destination = PlotId(2);
    let field = aerodrome(&mut sim.game, home, destination);
    sim.game.board.get_mut(destination).unwrap().terrain = Terrain::Mountain;
    let coast = PlotId(3);
    sim.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    unit(&mut sim.game, 0, "aircraft_carrier", coast.0);
    recover_next_activation(&mut sim);

    assert_eq!(
        sim.game.systems.air.aircraft[&id],
        air::Aircraft {
            base: Base::Aerodrome(field),
            patrol: None
        }
    );
    assert!(!sim.game.units.contains(id));
    let view = sim.player_view().unwrap();
    let registration = view.owned_unplaced_unit(id).unwrap();
    assert_eq!(registration.movement, Some(c6_sim::MovementPoints::ZERO));
    assert_eq!(registration.attacks_remaining, Some(1));
    assert_eq!(registration.hp, 67);
    air::validate_state(&sim.rules, &sim.game).unwrap();
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn stock_plotless_aircraft_can_rebase_onto_a_hostile_occupied_owned_aerodrome() {
    let (mut sim, home, id) = pillaged_aerodrome_with_plotless_fighter();
    let destination = PlotId(2);
    let field = aerodrome(&mut sim.game, home, destination);
    unit(&mut sim.game, 1, "warrior", destination.0);
    recover_next_activation(&mut sim);

    assert_eq!(
        sim.game.systems.air.aircraft[&id].base,
        Base::Aerodrome(field)
    );
    assert_eq!(sim.game.units.get(id).unwrap().plot, destination);
    assert!(!air::base_access(
        &sim.rules,
        &sim.game,
        PlayerId(0),
        Base::Aerodrome(field)
    ));
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn stock_city_transfer_evacuates_plotless_aircraft_for_the_former_owner() {
    let (mut sim, home, _) = recovery_fixture();
    let old_owner = PlayerId(0);
    let recipient = PlayerId(1);
    let origin = PlotId(1);
    let district = aerodrome(&mut sim.game, home, origin);
    let destination = PlotId(3);
    let refuge = city(&mut sim.game, old_owner.0, destination.0);
    let fighter = upgrade_plotless_fighter(&mut sim, home, Base::Aerodrome(district), origin);
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, home, recipient).unwrap();
    assert_eq!(sim.game.cities.get(home).unwrap().owner, recipient);
    let aircraft = &sim.game.systems.air.aircraft[&fighter];
    assert_eq!(aircraft.base, Base::City(refuge));
    assert_eq!(aircraft.patrol, None);
    let unit = sim.game.units.get(fighter).unwrap();
    assert_eq!(unit.owner, old_owner);
    assert_eq!(unit.plot, destination);
    assert_eq!(unit.hp, 67);
    assert!(unit.movement.is_empty());
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn stock_plotless_aircraft_is_lost_with_its_carrier_even_with_an_open_base() {
    let (mut sim, home, _) = recovery_fixture();
    let actor = PlayerId(0);
    let coast = PlotId(2);
    sim.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    let carrier = unit(&mut sim.game, actor.0, "aircraft_carrier", coast.0);
    let fighter = upgrade_plotless_fighter(&mut sim, home, Base::Carrier(carrier), coast);
    let command = Core::DisbandUnit { unit: carrier };
    let mut replay = replay_landlocked_aircraft_fixture(&mut sim);
    let rng = sim.game.rng.clone();
    let units = serde_json::to_value(&sim.game.units).unwrap();
    let carrier_slot = units["owner_rosters"]["0"]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .position(|entry| *entry == serde_json::json!(carrier))
        .unwrap();

    for sim in [&mut sim, &mut replay] {
        sim.execute(actor, command.clone()).unwrap();
        assert!(!sim.game.units.contains(carrier));
        assert!(!sim.game.units.contains(fighter));
        assert!(!sim.game.systems.air.aircraft.contains_key(&fighter));
        assert!(!sim.game.systems.air.attachment_order.contains(&fighter));
        assert!(
            sim.player_view()
                .unwrap()
                .owned_unplaced_unit(fighter)
                .is_none()
        );
        assert!(air::can_deploy(&sim.rules, &sim.game, actor, PlotId(0)));
        assert_held_plotless_fighter(sim, fighter);
        let units = serde_json::to_value(&sim.game.units).unwrap();
        assert!(units["owner_rosters"]["0"]["slots"][carrier_slot].is_null());
        assert_eq!(sim.game.rng, rng);
        air::validate_state(&sim.rules, &sim.game).unwrap();
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

fn end_free_cities_turn(sim: &mut Simulator) -> c6_sim::engine::Report {
    let free_cities = sim.game.active_player;
    assert_eq!(
        sim.game.players.get(free_cities).unwrap().kind,
        c6_sim::model::PlayerKind::FreeCities
    );
    sim.execute(free_cities, Core::EndTurn).unwrap()
}

fn recover_next_activation(sim: &mut Simulator) {
    sim.execute(PlayerId(0), Core::EndTurn).unwrap();
    sim.execute(PlayerId(1), Core::EndTurn).unwrap();
    end_free_cities_turn(sim);
    assert_eq!(sim.game.active_player, PlayerId(0));
}

#[test]
fn aircraft_recovery_uses_physical_plot_and_preserves_carried_rest() {
    let (mut sim, home, enemy) = recovery_fixture();
    let actor = PlayerId(0);
    aerodrome(&mut sim.game, home, PlotId(1));
    for (plot, owner) in [(PlotId(2), Some(actor)), (PlotId(3), None)] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = owner;
        tile.improvement = Some(Improvement {
            kind: "airstrip".into(),
            pillaged: false,
        });
        if owner.is_some() {
            sim.game
                .cities
                .get_mut(home)
                .unwrap()
                .territory
                .insert(plot);
        }
    }
    let carrier = unit(&mut sim.game, 0, "aircraft_carrier", 0);
    let neutral_water = sim
        .game
        .board
        .neighbors(PlotId(0))
        .into_iter()
        .find(|plot| plot.0 > 4)
        .unwrap();
    let friendly_water = sim
        .game
        .board
        .neighbors(neutral_water)
        .into_iter()
        .find(|plot| plot.0 > 4)
        .unwrap();
    let hostile_water = sim
        .game
        .board
        .neighbors(friendly_water)
        .into_iter()
        .find(|&plot| plot.0 > 4 && plot != neutral_water)
        .unwrap();
    for (plot, owner, city) in [
        (neutral_water, None, None),
        (friendly_water, Some(actor), Some(home)),
        (hostile_water, Some(PlayerId(1)), Some(enemy)),
    ] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Coast;
        tile.owner = owner;
        if let Some(city) = city {
            sim.game
                .cities
                .get_mut(city)
                .unwrap()
                .territory
                .insert(plot);
        }
    }
    let center = unit(&mut sim.game, 0, "fighter", 0);
    let field = unit(&mut sim.game, 0, "fighter", 1);
    let owned_strip = unit(&mut sim.game, 0, "fighter", 2);
    let neutral_strip = unit(&mut sim.game, 0, "fighter", 3);
    let cargo = unit(&mut sim.game, 0, "fighter", 0);
    for aircraft in [center, field, owned_strip, neutral_strip, cargo] {
        sim.game.units.get_mut(aircraft).unwrap().hp = 55;
    }
    sim.game.systems.air.aircraft.insert(
        cargo,
        air::Aircraft {
            base: Base::Carrier(carrier),
            patrol: None,
        },
    );
    air::reconcile(&sim.rules, &mut sim.game);

    recover_next_activation(&mut sim);
    for (aircraft, hp) in [
        (center, 75),
        (field, 70),
        (owned_strip, 70),
        (neutral_strip, 65),
        (cargo, 75),
    ] {
        assert_eq!(sim.game.units.get(aircraft).unwrap().hp, hp);
    }
    for (to, hp) in [
        (neutral_water, 65),
        (friendly_water, 70),
        (hostile_water, 60),
    ] {
        sim.game.units.get_mut(cargo).unwrap().hp = 55;
        sim.execute(actor, Core::MoveUnit { unit: carrier, to })
            .unwrap();
        let aircraft = sim.game.units.get(cargo).unwrap();
        assert_eq!(aircraft.plot, to);
        assert_eq!(aircraft.activity, UnitActivity::Idle);
        assert_eq!(aircraft.recovery_eligible, Some(true));
        recover_next_activation(&mut sim);
        assert_eq!(sim.game.units.get(cargo).unwrap().hp, hp);
    }

    let aircraft = sim.game.units.get_mut(field).unwrap();
    aircraft.hp = 90;
    recover_next_activation(&mut sim);
    assert_eq!(sim.game.units.get(field).unwrap().hp, 100);
}

#[test]
fn ground_crews_preserves_recovery_after_deployment_and_rebase() {
    let (mut sim, home, _) = recovery_fixture();
    let field = aerodrome(&mut sim.game, home, PlotId(1));
    let pillaged_airfield = aerodrome(&mut sim.game, home, PlotId(3));
    sim.game
        .districts
        .get_mut(pillaged_airfield)
        .unwrap()
        .pillaged = true;
    let regular = unit(&mut sim.game, 0, "biplane", 1);
    let promoted = unit(&mut sim.game, 0, "biplane", 1);
    sim.game
        .units
        .get_mut(promoted)
        .unwrap()
        .promotions
        .insert("ground_crews".into());
    for aircraft in [regular, promoted] {
        sim.game.units.get_mut(aircraft).unwrap().hp = 55;
    }
    air::reconcile(&sim.rules, &mut sim.game);
    for (unit, plot) in [(regular, PlotId(2)), (promoted, PlotId(3))] {
        act(&sim.rules, &mut sim.game, Command::Patrol { unit, plot });
        assert_eq!(
            sim.game.units.get(unit).unwrap().recovery_eligible,
            Some(unit == promoted)
        );
    }
    recover_next_activation(&mut sim);
    assert_eq!(sim.game.units.get(promoted).unwrap().hp, 70);
    assert_eq!(
        sim.game.units.get(regular).unwrap().recovery_eligible,
        Some(false)
    );
    assert_eq!(
        sim.game.units.get(promoted).unwrap().recovery_eligible,
        Some(true)
    );
    // The old activation reset could leave this flag set on a regular patrol.
    sim.game.units.get_mut(regular).unwrap().recovery_eligible = Some(true);
    recover_next_activation(&mut sim);
    assert_eq!(sim.game.units.get(promoted).unwrap().hp, 85);
    assert_eq!(sim.game.units.get(regular).unwrap().hp, 55);

    let actor = PlayerId(0);
    sim.execute(
        actor,
        Core::System(SystemCommand::Air(Command::Rebase {
            unit: regular,
            base: Base::Aerodrome(field),
        })),
    )
    .unwrap();
    sim.execute(
        actor,
        Core::System(SystemCommand::Air(Command::Rebase {
            unit: promoted,
            base: Base::City(home),
        })),
    )
    .unwrap();
    sim.game.units.get_mut(promoted).unwrap().hp = 55;
    recover_next_activation(&mut sim);
    assert_eq!(sim.game.units.get(regular).unwrap().hp, 55);
    assert_eq!(sim.game.units.get(promoted).unwrap().hp, 75);
    recover_next_activation(&mut sim);
    assert_eq!(sim.game.units.get(regular).unwrap().hp, 70);
    assert_eq!(sim.game.units.get(promoted).unwrap().hp, 95);
    assert_eq!(
        sim.game.units.get(promoted).unwrap().standing_order,
        StandingOrder::Waiting {
            activity: WaitingActivity::Heal,
            operation: None,
        }
    );
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&Core::WakeUnit { unit: promoted })
            .unwrap()
    );
    recover_next_activation(&mut sim);
    assert_eq!(sim.game.units.get(promoted).unwrap().hp, 100);
    assert!(sim.game.units.get(promoted).unwrap().needs_orders());
}

#[test]
fn ground_crews_preserves_recovery_after_offensive_strike() {
    let (mut sim, home, _) = recovery_fixture();
    let actor = PlayerId(0);
    aerodrome(&mut sim.game, home, PlotId(1));
    let regular = unit(&mut sim.game, 0, "biplane", 1);
    let promoted = unit(&mut sim.game, 0, "biplane", 1);
    sim.game
        .units
        .get_mut(promoted)
        .unwrap()
        .promotions
        .insert("ground_crews".into());
    air::reconcile(&sim.rules, &mut sim.game);
    for (fighter, target_plot, eligible) in [(regular, 2, false), (promoted, 3, true)] {
        let target = unit(&mut sim.game, 1, "warrior", target_plot);
        sim.execute(
            actor,
            Core::System(SystemCommand::Air(Command::Strike {
                unit: fighter,
                target: Target::Unit(target),
            })),
        )
        .unwrap();
        let aircraft = sim.game.units.get_mut(fighter).unwrap();
        assert_eq!(aircraft.recovery_eligible, Some(eligible));
        aircraft.hp = 55;
    }
    recover_next_activation(&mut sim);
    assert_eq!(sim.game.units.get(regular).unwrap().hp, 55);
    assert_eq!(sim.game.units.get(promoted).unwrap().hp, 70);
}

#[test]
fn defensive_patrol_combat_preserves_ground_crews_recovery() {
    for attack_kind in ["interception", "dogfight", "city ranged"] {
        let (mut sim, home, enemy) = recovery_fixture();
        let actor = PlayerId(0);
        let hostile = PlayerId(1);
        aerodrome(&mut sim.game, home, PlotId(1));
        let patrol = unit(&mut sim.game, 0, "biplane", 1);
        let target = unit(&mut sim.game, 0, "warrior", 1);
        let fighter = unit(&mut sim.game, 1, "biplane", 4);
        let center = sim.game.board.get(PlotId(4)).unwrap().district.unwrap();
        sim.game
            .districts
            .get_mut(center)
            .unwrap()
            .buildings
            .set_pillaged("ancient_walls", false);
        sim.game
            .units
            .get_mut(patrol)
            .unwrap()
            .promotions
            .insert("ground_crews".into());
        air::reconcile(&sim.rules, &mut sim.game);
        act(
            &sim.rules,
            &mut sim.game,
            Command::Patrol {
                unit: patrol,
                plot: PlotId(2),
            },
        );
        recover_next_activation(&mut sim);
        assert_eq!(
            sim.game.units.get(patrol).unwrap().activity,
            UnitActivity::Idle
        );
        sim.execute(actor, Core::EndTurn).unwrap();
        let strike = |target| {
            Core::System(SystemCommand::Air(Command::Strike {
                unit: fighter,
                target,
            }))
        };
        let order = match attack_kind {
            "interception" => strike(Target::Unit(target)),
            "dogfight" => strike(Target::Unit(patrol)),
            "city ranged" => Core::System(SystemCommand::Tactics(
                c6_sim::tactics::Command::CityRangedAttack {
                    city: enemy,
                    target: patrol,
                },
            )),
            _ => unreachable!(),
        };
        sim.execute(hostile, order).unwrap();
        let aircraft = sim.game.units.get(patrol).unwrap();
        assert_eq!(aircraft.activity, UnitActivity::Attacked, "{attack_kind}");
        assert_eq!(aircraft.recovery_eligible, Some(true), "{attack_kind}");
        let hp = aircraft.hp;
        assert!(hp < 100, "{attack_kind}");
        sim.execute(hostile, Core::EndTurn).unwrap();
        end_free_cities_turn(&mut sim);
        assert_eq!(
            sim.game.units.get(patrol).unwrap().hp,
            (hp + 10).min(100),
            "{attack_kind}"
        );
    }
}

#[test]
fn aircraft_recovery_preserves_funding_support_and_tactical_maintenance() {
    for (stock, expected) in [(0, [40, 40]), (1, [75, 40])] {
        let (mut sim, home, _) = recovery_fixture();
        aerodrome(&mut sim.game, home, PlotId(1));
        let promoted = unit(&mut sim.game, 0, "bomber", 1);
        let regular = unit(&mut sim.game, 0, "bomber", 1);
        unit(&mut sim.game, 0, "medic", 1);
        sim.game
            .units
            .get_mut(promoted)
            .unwrap()
            .promotions
            .insert("tactical_maintenance".into());
        sim.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .resources
            .insert("aluminum".into(), stock);
        air::reconcile(&sim.rules, &mut sim.game);
        for (bomber, target_plot) in [(promoted, 2), (regular, 3)] {
            let target = unit(&mut sim.game, 1, "warrior", target_plot);
            act(
                &sim.rules,
                &mut sim.game,
                Command::Strike {
                    unit: bomber,
                    target: Target::Unit(target),
                },
            );
            sim.game.units.get_mut(bomber).unwrap().hp = 40;
        }
        recover_next_activation(&mut sim);
        assert_eq!(
            [promoted, regular].map(|id| sim.game.units.get(id).unwrap().hp),
            expected
        );
    }
}

fn airfield_occupation_fixture() -> (Simulator, CityId, UnitId) {
    let (rules, mut game) = fixture();
    let attacker_city = city(&mut game, 0, 4);
    let home = city(&mut game, 1, 2);
    let raider = unit(&mut game, 0, "warrior", 0);
    for (_, p) in game.players.iter_mut() {
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
    }
    for city in [attacker_city, home] {
        game.cities.get_mut(city).unwrap().loyalty = 100;
        c6_sim::production::select(&rules, &mut game, city, Production::Unit("settler".into()))
            .unwrap();
    }
    (
        Simulator {
            rules: rules.into(),
            game,
        },
        home,
        raider,
    )
}

#[test]
fn occupied_aerodrome_closes_arrivals_and_evacuates_during_owner_activation() {
    let (mut sim, home, raider) = airfield_occupation_fixture();
    let actor = PlayerId(0);
    let owner = PlayerId(1);
    let to = PlotId(1);
    let district = aerodrome(&mut sim.game, home, to);
    let field = Base::Aerodrome(district);
    let carrier_plot = PlotId(3);
    sim.game.board.get_mut(carrier_plot).unwrap().terrain = Terrain::Coast;
    let carrier = unit(&mut sim.game, owner.0, "aircraft_carrier", carrier_plot.0);
    unit(&mut sim.game, owner.0, "biplane", carrier_plot.0);
    let first = unit(&mut sim.game, owner.0, "biplane", to.0);
    let second = unit(&mut sim.game, owner.0, "biplane", to.0);
    air::reconcile(&sim.rules, &mut sim.game);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let step = Core::MoveUnit { unit: raider, to };
    assert!(sim.player_view().unwrap().allows(&step).unwrap());
    let rng = sim.game.rng.clone();
    let report = sim.execute(actor, step).unwrap();
    assert_eq!(
        report.movement.unwrap().result,
        c6_sim::engine::MovementResult::Moved { to }
    );
    assert_eq!(sim.game.units.get(raider).unwrap().experience, 0);
    assert_eq!(sim.game.rng, rng);
    assert_eq!(sim.game.systems.air.aircraft[&first].base, field);
    assert_eq!(sim.game.systems.air.aircraft[&second].base, field);
    assert!(!sim.game.districts.get(district).unwrap().pillaged);
    assert!(!air::base_access(&sim.rules, &sim.game, owner, field));
    assert!(!air::base_access(&sim.rules, &sim.game, actor, field));
    assert_eq!(
        c6_sim::query::deployment_plot(&sim.rules, &sim.game, home, "biplane"),
        Some(PlotId(2))
    );
    air::validate_state(&sim.rules, &sim.game).unwrap();
    sim.execute(actor, Core::EndTurn).unwrap();
    let aircraft = sim.game.units.get(first).unwrap();
    assert_eq!(aircraft.plot, carrier_plot);
    assert_eq!(aircraft.hp, 100);
    assert!(aircraft.movement.is_empty());
    assert_eq!(aircraft.recovery_eligible, Some(false));
    assert_eq!(
        sim.game.systems.air.aircraft[&first].base,
        Base::Carrier(carrier)
    );
    assert!(!sim.game.units.contains(second));

    sim.game.units.get_mut(first).unwrap().movement = c6_sim::MovementPoints::ONE;
    let rebase = Command::Rebase {
        unit: first,
        base: field,
    };
    assert!(air::validate(&sim.rules, &sim.game, owner, &rebase).is_err());
    let rebase_order = Core::System(SystemCommand::Air(rebase.clone()));
    let rebase_advertised = |sim: &mut Simulator| {
        let active = std::mem::replace(&mut sim.game.active_player, owner);
        let advertised = sim
            .player_view()
            .unwrap()
            .air_options(first)
            .iter()
            .any(|family| family.choices.contains(&rebase_order));
        sim.game.active_player = active;
        advertised
    };
    assert!(!rebase_advertised(&mut sim));

    sim.execute(owner, Core::EndTurn).unwrap();
    end_free_cities_turn(&mut sim);
    sim.execute(
        actor,
        Core::MoveUnit {
            unit: raider,
            to: PlotId(0),
        },
    )
    .unwrap();
    assert!(air::validate(&sim.rules, &sim.game, owner, &rebase).is_ok());
    assert!(rebase_advertised(&mut sim));
    assert_eq!(
        c6_sim::query::deployment_plot(&sim.rules, &sim.game, home, "biplane"),
        Some(to)
    );
}

#[test]
fn occupied_airstrip_evacuates_aircraft_in_attachment_order_after_rebase_and_reload() {
    let (mut sim, _, raider) = airfield_occupation_fixture();
    let attacker = PlayerId(0);
    let owner = PlayerId(1);
    let strip = PlotId(1);
    let base = Base::Airstrip(strip);
    let tile = sim.game.board.get_mut(strip).unwrap();
    tile.owner = Some(owner);
    tile.improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    let carrier_plot = PlotId(3);
    sim.game.board.get_mut(carrier_plot).unwrap().terrain = Terrain::Coast;
    let carrier = unit(&mut sim.game, owner.0, "aircraft_carrier", carrier_plot.0);
    let occupied_slot = unit(&mut sim.game, owner.0, "biplane", carrier_plot.0);
    let returning = unit(&mut sim.game, owner.0, "biplane", strip.0);
    let oldest = unit(&mut sim.game, owner.0, "biplane", strip.0);
    let other = unit(&mut sim.game, owner.0, "biplane", strip.0);
    air::reconcile(&sim.rules, &mut sim.game);

    for (id, command) in [
        (
            returning,
            Command::Rebase {
                unit: returning,
                base: Base::Carrier(carrier),
            },
        ),
        (
            returning,
            Command::Rebase {
                unit: returning,
                base,
            },
        ),
        (
            oldest,
            Command::Patrol {
                unit: oldest,
                plot: strip,
            },
        ),
        (oldest, Command::Rebase { unit: oldest, base }),
    ] {
        sim.game.units.get_mut(id).unwrap().movement = c6_sim::MovementPoints::ONE;
        air::validate(&sim.rules, &sim.game, owner, &command).unwrap();
        air::apply(&sim.rules, &mut sim.game, owner, command);
    }

    let mut snapshot = serde_json::to_value(&sim.game).unwrap();
    let aircraft_slots = [returning, oldest, other].map(|id| {
        let slot = snapshot["units"]["owner_rosters"]["1"]["slots"]
            .as_array()
            .unwrap()
            .iter()
            .position(|live| *live == serde_json::json!(id))
            .unwrap();
        (id, slot)
    });
    let loaded = serde_json::from_value(snapshot.clone()).unwrap();
    snapshot["systems"]["air"]
        .as_object_mut()
        .unwrap()
        .remove("attachment_order")
        .unwrap();
    let legacy = serde_json::from_value(snapshot).unwrap();
    for invalid_id in [oldest, raider] {
        let mut invalid = sim.game.clone();
        invalid.systems.air.attachment_order.push(invalid_id);
        assert_eq!(
            air::validate_state(&sim.rules, &invalid),
            Err("invalid aircraft attachment order".into())
        );
    }
    for (game, survivor) in [
        (sim.game.clone(), oldest),
        (loaded, oldest),
        (legacy, returning),
    ] {
        sim.game = game;
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(
            attacker,
            Core::MoveUnit {
                unit: raider,
                to: strip,
            },
        )
        .unwrap();
        sim.execute(attacker, Core::EndTurn).unwrap();

        for id in [occupied_slot, survivor] {
            assert_eq!(
                sim.game.systems.air.aircraft[&id].base,
                Base::Carrier(carrier)
            );
        }
        let lost = aircraft_slots.into_iter().filter(|(id, _)| *id != survivor);
        let units = serde_json::to_value(&sim.game.units).unwrap();
        let roster = &units["owner_rosters"]["1"];
        for (id, slot) in lost.clone() {
            assert!(!sim.game.units.contains(id));
            assert!(
                !sim.game
                    .units
                    .ids_at_plot_in_entry_order(strip)
                    .contains(&id)
            );
            assert!(!sim.game.systems.air.aircraft.contains_key(&id));
            assert!(!sim.game.systems.air.attachment_order.contains(&id));
            assert_eq!(roster["slots"][slot]["id"], serde_json::json!(id));
            assert_eq!(roster["slots"][slot]["unit"]["kind"], "biplane");
            assert!(
                !roster["released"]
                    .as_array()
                    .unwrap()
                    .contains(&serde_json::json!(slot))
            );
        }
        air::validate_state(&sim.rules, &sim.game).unwrap();

        let turn = sim.game.turn;
        sim.execute(owner, Core::EndTurn).unwrap();
        end_free_cities_turn(&mut sim);
        assert_eq!(sim.game.turn, turn + 1);
        let units = serde_json::to_value(&sim.game.units).unwrap();
        let roster = &units["owner_rosters"]["1"];
        for (_, slot) in lost {
            assert!(roster["slots"][slot].is_null());
            assert!(
                roster["released"]
                    .as_array()
                    .unwrap()
                    .contains(&serde_json::json!(slot))
            );
        }
    }
}

#[test]
fn an_airstrip_occupation_on_a_standing_route_evacuates_its_distant_patrol() {
    let (mut sim, _, raider) = airfield_occupation_fixture();
    let owner = PlayerId(1);
    let to = PlotId(1);
    let base = Base::Airstrip(to);
    let tile = sim.game.board.get_mut(to).unwrap();
    tile.owner = Some(owner);
    tile.improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    let destination = PlotId(3);
    sim.game.board.get_mut(destination).unwrap().terrain = Terrain::Coast;
    let carrier = unit(&mut sim.game, owner.0, "aircraft_carrier", destination.0);
    let patrol = unit(&mut sim.game, owner.0, "biplane", to.0);
    air::reconcile(&sim.rules, &mut sim.game);
    let patrol_plot = sim
        .game
        .board
        .neighbors(to)
        .into_iter()
        .find(|plot| ![PlotId(0), PlotId(2), PlotId(4)].contains(plot))
        .unwrap();
    let order = Command::Patrol {
        unit: patrol,
        plot: patrol_plot,
    };
    air::validate(&sim.rules, &sim.game, owner, &order).unwrap();
    air::apply(&sim.rules, &mut sim.game, owner, order);
    assert_eq!(
        sim.game.systems.air.aircraft[&patrol].patrol,
        Some(patrol_plot)
    );
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        PlayerId(0),
        Core::MoveTo {
            unit: raider,
            destination: to,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(raider).unwrap().plot, to);
    assert_eq!(
        sim.game.systems.air.aircraft[&patrol].patrol,
        Some(patrol_plot)
    );
    sim.execute(PlayerId(0), Core::EndTurn).unwrap();
    assert_eq!(
        sim.game.systems.air.aircraft[&patrol].base,
        Base::Carrier(carrier)
    );
    assert_eq!(sim.game.systems.air.aircraft[&patrol].patrol, None);
    assert_eq!(sim.game.units.get(patrol).unwrap().plot, destination);
    assert!(!air::base_access(&sim.rules, &sim.game, owner, base));
}

#[test]
fn an_airfield_does_not_override_patrol_carrier_or_garrison_blockers() {
    let (mut sim, home, raider) = airfield_occupation_fixture();
    let actor = PlayerId(0);
    let owner = PlayerId(1);
    let to = PlotId(1);
    let field = Base::Aerodrome(aerodrome(&mut sim.game, home, to));
    let plane = unit(&mut sim.game, owner.0, "biplane", to.0);
    let guard = unit(&mut sim.game, owner.0, "warrior", to.0);
    air::reconcile(&sim.rules, &mut sim.game);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let step = Core::MoveUnit { unit: raider, to };
    let blocked = |sim: &mut Simulator| {
        assert!(!sim.player_view().unwrap().allows(&step).unwrap());
        assert!(sim.execute(actor, step.clone()).is_err());
        assert_eq!(sim.game.units.get(raider).unwrap().plot, PlotId(0));
    };
    blocked(&mut sim);
    sim.game.units.get_mut(guard).unwrap().plot = PlotId(2);
    let order = Command::Patrol {
        unit: plane,
        plot: to,
    };
    air::validate(&sim.rules, &sim.game, owner, &order).unwrap();
    air::apply(&sim.rules, &mut sim.game, owner, order);
    blocked(&mut sim);

    let carrier = unit(&mut sim.game, owner.0, "aircraft_carrier", to.0);
    sim.game.systems.air.aircraft.insert(
        plane,
        air::Aircraft {
            base: Base::Carrier(carrier),
            patrol: None,
        },
    );
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    let carrier_plane = view
        .entity_knowledge()
        .unwrap()
        .units
        .current(plane)
        .unwrap();
    assert!(!carrier_plane.patrolling);
    assert!(!carrier_plane.grounded_at_airfield);
    assert!(!c6_sim::tactics::hostile_entry_allowed(
        &sim.rules, &sim.game, raider, plane
    ));
    blocked(&mut sim);
    assert!(air::base_access(&sim.rules, &sim.game, owner, field));
}

fn recruitment_fixture() -> (Simulator, CityId, PlotId) {
    let (rules, mut game) = fixture();
    let actor = game.active_player;
    let center = PlotId(0);
    let home = city(&mut game, actor.0, center.0);
    let other = game.board.ids().last().unwrap();
    city(&mut game, 1, other.0);
    let far_aerodrome = game
        .board
        .ids()
        .find(|&plot| game.board.distance(center, plot) == Some(3))
        .unwrap();
    let p = game.players.get_mut(actor).unwrap();
    p.technologies.insert("flight".into());
    p.resources.insert("oil".into(), 40);
    p.gold.set_cents(2_000_000);
    p.research.selected = Some("pottery".into());
    p.civic_research.selected = Some("code_of_laws".into());
    (
        Simulator {
            rules: rules.into(),
            game,
        },
        home,
        far_aerodrome,
    )
}

fn biplane_recruitment(home: CityId) -> (Production, Core, Core) {
    let item = Production::Unit("biplane".into());
    (
        item.clone(),
        Core::SetProduction {
            city: home,
            production: item.clone(),
        },
        Core::Purchase {
            city: home,
            item,
            currency: c6_sim::engine::Currency::Gold,
        },
    )
}

fn recruitment_advertised(sim: &Simulator, command: &Core) -> bool {
    sim.player_view().unwrap().allows(command).unwrap()
}

#[test]
fn aircraft_recruitment_requires_its_own_completed_operational_aerodrome() {
    use c6_sim::{production::ConstructionStatus, query};

    let (mut sim, home, plot) = recruitment_fixture();
    let actor = sim.game.active_player;
    let (item, select, purchase) = biplane_recruitment(home);
    let another_city = city(&mut sim.game, actor.0, 7);
    let another_aerodrome = sim.game.board.neighbors(PlotId(7))[0];
    aerodrome(&mut sim.game, another_city, another_aerodrome);
    let check = |sim: &mut Simulator, expected| {
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert_eq!(
            query::can_produce(&sim.rules, &sim.game, home, &item).is_ok(),
            expected
        );
        assert_eq!(
            query::can_purchase(&sim.rules, &sim.game, home, &item, false).is_ok(),
            expected
        );
        for order in [&select, &purchase] {
            assert_eq!(recruitment_advertised(sim, order), expected, "{order:?}");
            assert_eq!(sim.validate(actor, order).is_ok(), expected, "{order:?}");
        }
    };
    check(&mut sim, false);

    let district = aerodrome(&mut sim.game, home, plot);
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    check(&mut sim, false);
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    check(&mut sim, false);
    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    sim.game.systems.air.fallout.insert(plot, sim.game.turn + 1);
    check(&mut sim, false);
    sim.game.systems.air.fallout.remove(&plot);
    check(&mut sim, true);

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove("flight");
    check(&mut sim, false);
}

#[test]
fn aircraft_training_uses_its_aerodrome_slots_even_when_the_city_center_is_free() {
    use c6_sim::{
        engine,
        production::{self, QueueEdit},
        query,
    };

    let (mut sim, home, plot) = recruitment_fixture();
    let actor = sim.game.active_player;
    let district = aerodrome(&mut sim.game, home, plot);
    let base = Base::Aerodrome(district);
    let (item, select, purchase) = biplane_recruitment(home);
    let airstrip = sim.game.board.neighbors(PlotId(0))[0];
    sim.game.board.get_mut(airstrip).unwrap().improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    let blocker = unit(&mut sim.game, 1, "warrior", plot.0);
    sim.game.diplomacy.relation_mut(actor, PlayerId(1)).at_war = false;
    assert!(sim.validate(actor, &select).is_ok());
    sim.game.diplomacy.relation_mut(actor, PlayerId(1)).at_war = true;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!recruitment_advertised(&sim, &select));
    assert!(sim.validate(actor, &select).is_err());
    sim.game.units.get_mut(blocker).unwrap().plot = sim.game.board.ids().last().unwrap();
    assert_eq!(
        query::deployment_plot(&sim.rules, &sim.game, home, "biplane"),
        Some(plot)
    );
    sim.execute(actor, select.clone()).unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, home, &item).unwrap();
    production::add(&sim.rules, &mut sim.game, home, cost).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        home,
        &mut Vec::new()
    ));
    let first = sim.game.players.get(actor).unwrap().units[0];
    assert_eq!(sim.game.units.get(first).unwrap().plot, plot);
    assert_eq!(sim.game.systems.air.aircraft[&first].base, base);
    assert!(!sim.game.units.get(first).unwrap().movement.is_empty());

    let append = Core::EditProductionQueue {
        city: home,
        edit: QueueEdit::Append { item: item.clone() },
    };
    sim.execute(actor, select.clone()).unwrap();
    sim.execute(actor, append.clone()).unwrap();
    production::add(&sim.rules, &mut sim.game, home, cost / 2).unwrap();

    let capacity = air::base_info(&sim.rules, &sim.game, base).unwrap().2;
    for _ in 1..capacity {
        sim.execute(actor, purchase.clone()).unwrap();
        let newest = *sim.game.players.get(actor).unwrap().units.last().unwrap();
        assert_eq!(sim.game.systems.air.aircraft[&newest].base, base);
        let aircraft = sim.game.units.get(newest).unwrap();
        assert_eq!(aircraft.movement, c6_sim::MovementPoints::ZERO);
        assert_eq!(aircraft.attacks_remaining, 1);
        assert_eq!(aircraft.activity, UnitActivity::Idle);
    }
    assert!(air::can_deploy(&sim.rules, &sim.game, actor, PlotId(0)));
    assert!(air::can_deploy(&sim.rules, &sim.game, actor, airstrip));
    let before = sim.game.players.get(actor).unwrap();
    let (gold, resources) = (before.gold.cents(), before.resources.clone());
    assert!(!recruitment_advertised(&sim, &append));
    assert!(sim.validate(actor, &append).is_err());

    production::add(&sim.rules, &mut sim.game, home, cost).unwrap();
    let city = sim.game.cities.get(home).unwrap();
    assert!(city.production.is_none());
    assert!(city.production_bank.queue.is_empty());
    assert_eq!(city.production_bank.invested(&item), cost / 2);

    assert!(query::can_produce(&sim.rules, &sim.game, home, &item).is_err());
    assert!(query::can_purchase(&sim.rules, &sim.game, home, &item, false).is_err());
    for order in [select, purchase, append] {
        assert!(!recruitment_advertised(&sim, &order));
        assert!(sim.execute(actor, order).is_err());
    }
    let after = sim.game.players.get(actor).unwrap();
    assert_eq!((after.gold.cents(), &after.resources), (gold, &resources));
    assert_eq!(sim.game.cities.get(home).unwrap().production, None);
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn aircraft_training_drops_invalid_orders_on_production_update_and_keeps_banked_work() {
    use c6_sim::{
        engine,
        production::{self, QueueEdit},
        query,
    };

    let (mut sim, home, plot) = recruitment_fixture();
    let actor = sim.game.active_player;
    let district = aerodrome(&mut sim.game, home, plot);
    let (item, select, _) = biplane_recruitment(home);
    let append = Core::EditProductionQueue {
        city: home,
        edit: QueueEdit::Append { item: item.clone() },
    };
    sim.execute(actor, select.clone()).unwrap();
    sim.execute(actor, append.clone()).unwrap();
    let next = Production::Building("monument".into());
    sim.execute(
        actor,
        Core::EditProductionQueue {
            city: home,
            edit: QueueEdit::Append { item: next.clone() },
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, home, &item).unwrap();
    production::add(&sim.rules, &mut sim.game, home, cost / 2).unwrap();
    let invested = sim
        .game
        .cities
        .get(home)
        .unwrap()
        .production_bank
        .investment(&item)
        .unwrap()
        .clone();
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    assert!(!recruitment_advertised(&sim, &append));
    assert!(sim.validate(actor, &append).is_err());

    let before = sim.game.players.get(actor).unwrap().resources["oil"];
    assert_eq!(
        sim.game.cities.get(home).unwrap().production.as_ref(),
        Some(&item)
    );
    owner_activation::next_activation(&mut sim, actor);
    let city = sim.game.cities.get(home).unwrap();
    assert_eq!(city.production.as_ref(), Some(&next));
    assert!(city.production_bank.queue.is_empty());
    let retained = city.production_bank.investment(&item).unwrap();
    assert_eq!(retained.invested, invested.invested);
    assert_eq!(retained.upfront_resources, invested.upfront_resources);
    assert_eq!(retained.started_turn, invested.started_turn);
    assert_eq!(city.production_bank.invested(&next), 0);
    assert!(sim.game.systems.air.aircraft.is_empty());

    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    assert!(recruitment_advertised(&sim, &select));
    sim.execute(actor, select).unwrap();
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources["oil"],
        before
    );
    production::add(
        &sim.rules,
        &mut sim.game,
        home,
        cost - invested.invested.hundredths(),
    )
    .unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        home,
        &mut Vec::new()
    ));
    assert_eq!(
        sim.game.systems.air.aircraft.values().next().unwrap().base,
        Base::Aerodrome(district)
    );
}

#[test]
fn ready_aircraft_completion_selects_a_site_without_rechecking_capacity() {
    use c6_sim::{
        engine,
        production::{self, QueueEdit},
        query,
    };

    enum AerodromeState {
        Full,
        Pillaged,
        Removed,
    }
    for state in [
        AerodromeState::Full,
        AerodromeState::Pillaged,
        AerodromeState::Removed,
    ] {
        let (mut sim, home, plot) = recruitment_fixture();
        let actor = sim.game.active_player;
        let district = aerodrome(&mut sim.game, home, plot);
        let (item, select, _) = biplane_recruitment(home);
        sim.execute(actor, select).unwrap();
        let next = Production::Building("monument".into());
        sim.execute(
            actor,
            Core::EditProductionQueue {
                city: home,
                edit: QueueEdit::Append { item: next.clone() },
            },
        )
        .unwrap();
        let cost = query::production_cost_in_city(&sim.rules, &sim.game, home, &item).unwrap();
        production::add(&sim.rules, &mut sim.game, home, cost + 100).unwrap();

        let (base, deployment_plot, occupied_slots) = match state {
            AerodromeState::Full => {
                let base = Base::Aerodrome(district);
                let (_, _, slots) = air::base_info(&sim.rules, &sim.game, base).unwrap();
                (base, plot, slots)
            }
            AerodromeState::Pillaged => {
                sim.game.districts.get_mut(district).unwrap().pillaged = true;
                (Base::City(home), PlotId(0), 1)
            }
            AerodromeState::Removed => {
                sim.game.cities.get_mut(home).unwrap().districts.clear();
                sim.game.districts.remove(district);
                sim.game.board.get_mut(plot).unwrap().district = None;
                (Base::City(home), PlotId(0), 0)
            }
        };
        for _ in 0..occupied_slots {
            let parked = unit(&mut sim.game, actor.0, "biplane", deployment_plot.0);
            sim.game
                .systems
                .air
                .aircraft
                .insert(parked, air::Aircraft { base, patrol: None });
        }
        let mut events = Vec::new();
        assert!(engine::complete_city_production(
            &sim.rules,
            &mut sim.game,
            home,
            &mut events
        ));
        let city = sim.game.cities.get(home).unwrap();
        assert_eq!(city.production.as_ref(), Some(&next));
        assert!(city.production_bank.investment(&item).is_none());
        assert_eq!(city.production_bank.invested(&next), 0);
        assert_eq!(city.production_bank.overflow, 100);
        assert_eq!(sim.game.systems.air.aircraft.len(), occupied_slots + 1);
        let trained = *sim.game.players.get(actor).unwrap().units.last().unwrap();
        assert_eq!(sim.game.systems.air.aircraft[&trained].base, base);
        assert_eq!(sim.game.units.get(trained).unwrap().plot, deployment_plot);
        assert!(
            events
                .iter()
                .any(|event| event.ends_with("completed biplane"))
        );
        air::validate_state(&sim.rules, &sim.game).unwrap();
    }
}

#[test]
fn builder_harvest_deploys_trained_aircraft_at_a_peacefully_occupied_aerodrome() {
    use c6_sim::{
        production::{self, QueueEdit},
        query,
    };

    let (mut sim, home, plot) = recruitment_fixture();
    let actor = sim.game.active_player;
    let rival = PlayerId(1);
    let district = aerodrome(&mut sim.game, home, plot);
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("hangar".into());
    for (_, city) in sim.game.cities.iter_mut() {
        city.loyalty = 100;
    }
    let (item, select, _) = biplane_recruitment(home);
    let next = Production::Building("monument".into());
    sim.execute(actor, select).unwrap();
    sim.execute(
        actor,
        Core::EditProductionQueue {
            city: home,
            edit: QueueEdit::Append { item: next.clone() },
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, home, &item).unwrap();
    production::add(&sim.rules, &mut sim.game, home, cost - 100).unwrap();
    let oil_after_credit = sim.game.players.get(actor).unwrap().resources["oil"];
    assert_eq!(oil_after_credit, 39);

    // A peaceful visitor and a full City Center do not prevent Aerodrome deployment.
    sim.game.diplomacy.relation_mut(actor, rival).at_war = false;
    assert!(diplomacy::has_open_borders(
        &sim.rules, &sim.game, actor, rival
    ));
    unit(&mut sim.game, rival.0, "builder", plot.0);
    let center = PlotId(0);
    let parked = unit(&mut sim.game, actor.0, "biplane", center.0);
    sim.game.systems.air.aircraft.insert(
        parked,
        air::Aircraft {
            base: Base::City(home),
            patrol: None,
        },
    );
    assert!(query::can_produce(&sim.rules, &sim.game, home, &item).is_ok());
    assert_eq!(
        query::deployment_plot(&sim.rules, &sim.game, home, "biplane"),
        None
    );

    let quarry = sim.game.board.neighbors(center)[0];
    let tile = sim.game.board.get_mut(quarry).unwrap();
    tile.owner = Some(actor);
    tile.resource = Some("stone".into());
    sim.game
        .cities
        .get_mut(home)
        .unwrap()
        .territory
        .insert(quarry);
    let builder = unit(&mut sim.game, actor.0, "builder", quarry.0);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("masonry".into());
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let harvest = Core::HarvestResource {
        builder,
        city: Some(home),
    };
    assert!(recruitment_advertised(&sim, &harvest));
    let mut blocked = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    // Exercise a refused Set at the chosen site with a deliberately impassable fixture.
    let original_terrain = blocked.game.board.get(plot).unwrap().terrain;
    blocked.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    let report = sim.execute(actor, harvest.clone()).unwrap();
    let blocked_report = blocked.execute(actor, harvest).unwrap();

    for completed in [&sim, &blocked] {
        let city = completed.game.cities.get(home).unwrap();
        assert_eq!(city.production.as_ref(), Some(&next));
        assert!(city.production_bank.investment(&item).is_none());
        assert!(city.production_bank.overflow.hundredths() > 0);
        assert_eq!(completed.game.systems.air.aircraft.len(), 2);
        assert_eq!(
            completed.game.players.get(actor).unwrap().resources["oil"],
            oil_after_credit
        );
    }
    let maintenance = c6_sim::unit_economy::total_gold_maintenance;
    assert_eq!(
        maintenance(&blocked.rules, &blocked.game, actor),
        maintenance(&sim.rules, &sim.game, actor)
    );
    let trained = *sim.game.players.get(actor).unwrap().units.last().unwrap();
    assert_eq!(
        sim.game.systems.air.aircraft[&trained].base,
        Base::Aerodrome(district)
    );
    assert_eq!(sim.game.units.get(trained).unwrap().plot, plot);
    assert!(
        report
            .events
            .iter()
            .any(|event| event.ends_with("completed biplane"))
    );
    air::validate_state(&sim.rules, &sim.game).unwrap();

    assert_eq!(
        blocked.game.systems.air.aircraft[&trained].base,
        Base::Aerodrome(district)
    );
    assert!(blocked.game.units.get(trained).is_none());
    let mut replay = replay_landlocked_aircraft_fixture(&mut blocked);
    let view = replay.player_view().unwrap();
    let registration = view.owned_unplaced_unit(trained).unwrap();
    assert_eq!(registration.kind, "biplane");
    assert!(
        registration
            .movement
            .is_some_and(|movement| !movement.is_empty())
    );
    assert_eq!(registration.attacks_remaining, Some(1));
    assert!(
        blocked_report
            .events
            .iter()
            .any(|event| event.contains("without a legal deployment slot"))
    );

    let destination = replay
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&id| id != quarry && replay.game.board.get(id).unwrap().city.is_none())
        .unwrap();
    replay.game.board.get_mut(destination).unwrap().terrain = Terrain::Coast;
    let carrier = unit(&mut replay.game, actor.0, "aircraft_carrier", destination.0);
    replay.game.board.get_mut(plot).unwrap().terrain = original_terrain;
    owner_activation::next_activation(&mut replay, actor);
    assert!(replay.game.units.get(trained).is_none());
    assert_eq!(
        replay.game.systems.air.aircraft[&trained].base,
        Base::Aerodrome(district)
    );
    assert_eq!(
        replay.game.players.get(actor).unwrap().resources["oil"],
        oil_after_credit - 2
    );

    replay.game.districts.get_mut(district).unwrap().pillaged = true;
    replay.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    owner_activation::next_activation(&mut replay, actor);
    assert_eq!(
        replay.game.systems.air.aircraft[&trained].base,
        Base::Carrier(carrier)
    );
    let recovered = replay.game.units.get(trained).unwrap();
    assert_eq!(recovered.plot, destination);
    assert_eq!(recovered.hp, 100);
    assert!(recovered.movement.is_empty());
    assert_eq!(recovered.attacks_remaining, 1);
    assert_eq!(recovered.training_experience_bonus(), 25);
    air::validate_state(&replay.rules, &replay.game).unwrap();
}

fn airlift_order(unit: UnitId, airport: DistrictId, plot: u32) -> Command {
    Command::Airlift {
        unit,
        airport,
        plot: PlotId(plot),
    }
}

fn air_orders(sim: &Simulator, unit: UnitId) -> Vec<Command> {
    sim.player_view()
        .unwrap()
        .air_options(unit)
        .into_iter()
        .filter(|family| !matches!(family.availability, Availability::Unconfirmed { .. }))
        .filter_map(|family| match family.choices {
            ActionFamily::Air(orders) => Some(orders),
            _ => None,
        })
        .flatten()
        .collect()
}

fn assert_air_order(sim: &Simulator, unit: UnitId, command: &Command, allowed: bool) {
    let order = Core::System(SystemCommand::Air(command.clone()));
    let view = sim.player_view().unwrap();
    assert_eq!(view.allows(&order).unwrap(), allowed, "{command:?}");
    assert_eq!(
        air_orders(sim, unit).contains(command),
        allowed,
        "{command:?}"
    );
    assert_eq!(
        sim.validate(sim.game.active_player, &order).is_ok(),
        allowed,
        "{command:?}"
    );
}

fn airlift_advertised(r: &Ruleset, g: &Game, order: &Command) -> bool {
    let Command::Airlift { unit, .. } = order else {
        unreachable!();
    };
    let sim = Simulator {
        rules: Arc::new(r.clone()),
        game: g.clone(),
    };
    air_orders(&sim, *unit).contains(order)
}

#[test]
fn airlift_covers_both_city_center_neighborhoods_without_duplicate_orders() {
    use c6_sim::{
        engine::{Command as EngineCommand, Simulator},
        systems::SystemCommand,
    };

    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    let source = airport(&mut game, 0, 2, 4);
    let destination = airport(&mut game, 0, 8, 10);
    let soldier = unit(&mut game, 0, "warrior", 1);
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);

    // Both endpoints are adjacent to their City Center and three hexes from the Aerodrome.
    let order = airlift_order(soldier, destination, 7);
    let center = airlift_order(soldier, destination, 8);
    let overlap = airlift_order(soldier, destination, 9);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let choices = air_orders(&sim, soldier);
    for expected in [&order, &center, &overlap] {
        assert_eq!(
            choices.iter().filter(|choice| *choice == expected).count(),
            1
        );
        assert!(air::validate(&sim.rules, &sim.game, actor, expected).is_ok());
    }

    let same_airport = airlift_order(soldier, source, 2);
    assert!(!choices.contains(&same_airport));
    assert!(air::validate(&sim.rules, &sim.game, actor, &same_airport).is_err());

    let mut direct = sim.game.clone();
    air::apply(&sim.rules, &mut direct, actor, order.clone());
    assert_eq!(direct.units.get(soldier).unwrap().plot, PlotId(7));
    sim.execute(actor, EngineCommand::System(SystemCommand::Air(order)))
        .unwrap();
    assert_eq!(sim.game.units.get(soldier).unwrap().plot, PlotId(7));
}

#[test]
fn airlift_applies_entry_fortification_to_each_member_at_an_intact_fort() {
    use c6_sim::{MovementPoints, tactics};

    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    let source = airport(&mut game, 0, 2, 4);
    let destination = airport(&mut game, 0, 8, 10);
    let departure = PlotId(3);
    let landing = PlotId(9);
    for (airport, plot) in [(source, departure), (destination, landing)] {
        let city = game.districts.get(airport).unwrap().city;
        game.cities.get_mut(city).unwrap().territory.insert(plot);
        game.board.get_mut(plot).unwrap().owner = Some(actor);
    }
    let soldier = unit(&mut game, 0, "warrior", departure.0);
    let builder = unit(&mut game, 0, "builder", departure.0);
    tactics::apply(
        &rules,
        &mut game,
        actor,
        tactics::Command::LinkEscort {
            military: soldier,
            civilian: builder,
        },
    );
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    let mover = game.units.get_mut(soldier).unwrap();
    mover.standing_order = StandingOrder::Fortify;
    mover.fortified = true;
    mover.fortified_turns = 1;
    let rules = Arc::new(rules);
    let order = airlift_order(soldier, destination, landing.0);
    for (pillaged, fortified_turns) in [(false, 2), (true, 0)] {
        let mut sim = Simulator {
            rules: rules.clone(),
            game: game.clone(),
        };
        sim.game.board.get_mut(landing).unwrap().improvement = Some(Improvement {
            kind: "fort".into(),
            pillaged,
        });
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert!(air_orders(&sim, soldier).contains(&order));
        sim.execute(actor, Core::System(SystemCommand::Air(order.clone())))
            .unwrap();
        for id in [soldier, builder] {
            let mover = sim.game.units.get(id).unwrap();
            assert_eq!(mover.plot, landing);
            assert_eq!(mover.movement, MovementPoints::ZERO);
            assert_eq!(mover.standing_order, StandingOrder::None);
            assert!(!mover.fortified);
            assert_eq!(
                mover.fortified_turns, fortified_turns,
                "pillaged={pillaged}"
            );
        }
    }
}

#[test]
fn airlift_is_discovered_and_transports_a_linked_land_formation_with_fractional_movement() {
    use c6_sim::{
        MovementPoints,
        engine::{GameEvent, Simulator},
        tactics,
    };
    let (mut r, mut g) = fixture();
    airport(&mut g, 0, 0, 2);
    let destination = airport(&mut g, 0, 8, 9);
    let soldier = unit(&mut g, 0, "warrior", 0);
    let civilian = unit(&mut g, 0, "builder", 0);
    let support = unit(&mut g, 0, "battering_ram", 0);
    let fighter = unit(&mut g, 0, "fighter", 9);
    air::reconcile(&r, &mut g);
    tactics::apply(
        &r,
        &mut g,
        PlayerId(0),
        tactics::Command::LinkEscort {
            military: soldier,
            civilian,
        },
    );
    tactics::apply(
        &r,
        &mut g,
        PlayerId(0),
        tactics::Command::LinkEscort {
            military: soldier,
            civilian: support,
        },
    );
    let actor = PlayerId(0);
    g.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    configuration_fixture::repair_state(&mut r, &mut g, PlayerId(0));
    let companion = g.units.get_mut(civilian).unwrap();
    companion.movement = MovementPoints::from_quarters(1);
    companion.standing_order = c6_sim::model::StandingOrder::Sleep;
    let lead = g.units.get_mut(soldier).unwrap();
    lead.movement = MovementPoints::from_quarters(1);
    lead.fortified = true;
    lead.fortified_turns = 2;
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let order = airlift_order(soldier, destination, 9);
    let rng = g.rng.clone();
    assert!(airlift_advertised(&r, &g, &order));

    // All moves emit the ordinary semantic event and leave aircraft in place.
    let mut direct = g.clone();
    air::apply(&r, &mut direct, actor, order.clone());
    for mover in [soldier, civilian, support] {
        assert!(direct.flow.pending_events.iter().any(|event| {
            matches!(event, GameEvent::UnitMoved { unit, from: PlotId(0), to: PlotId(9), .. } if *unit == mover)
        }));
    }

    let order = c6_sim::engine::Command::System(c6_sim::systems::SystemCommand::Air(order));
    let order = serde_json::from_str(&serde_json::to_string(&order).unwrap()).unwrap();
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(actor, order).unwrap();
    for id in [soldier, civilian, support] {
        let unit = sim.game.units.get(id).unwrap();
        assert_eq!(unit.plot, PlotId(9));
        assert_eq!(unit.movement, MovementPoints::ZERO);
        assert!(unit.needs_orders() && !unit.fortified && !unit.embarked);
        assert_eq!(unit.fortified_turns, 0);
        assert_eq!(
            tactics::escort_members(&sim.game, id),
            vec![soldier, civilian, support]
        );
    }
    assert_eq!(sim.game.units.get(fighter).unwrap().plot, PlotId(9));
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn airlift_requires_own_operational_airports_and_admissible_land_tiles() {
    use c6_sim::MovementPoints;
    let (mut r, mut g) = fixture();
    let actor = PlayerId(0);
    let source = airport(&mut g, 0, 0, 2);
    let destination = airport(&mut g, 0, 8, 9);
    let foreign = airport(&mut g, 1, 14, 15);
    g.board.get_mut(PlotId(18)).unwrap().improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    g.board.get_mut(PlotId(18)).unwrap().owner = Some(actor);
    g.board.get_mut(PlotId(10)).unwrap().terrain = Terrain::Mountain;
    let soldier = unit(&mut g, 0, "warrior", 0);
    let occupant = unit(&mut g, 0, "swordsman", 9);
    let ship = unit(&mut g, 0, "galley", 0);
    let trader = unit(&mut g, 0, "trader", 0);
    let prophet = unit(&mut g, 0, "great_prophet", 0);
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let order = airlift_order(soldier, destination, 8);
    let rejected = |rules: &Ruleset, game: &Game, command: &Command| {
        assert!(!airlift_advertised(rules, game, command));
        assert!(air::validate(rules, game, actor, command).is_err());
    };
    rejected(&r, &g, &order);
    g.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    configuration_fixture::repair_state(&mut r, &mut g, PlayerId(0));
    assert!(airlift_advertised(&r, &g, &order));
    rejected(&r, &g, &airlift_order(soldier, source, 2));
    rejected(&r, &g, &airlift_order(soldier, foreign, 15));
    g.diplomacy.relation_mut(actor, PlayerId(1)).at_war = false;
    g.systems.diplomacy.alliances.insert(
        Diplomacy::key(actor, PlayerId(1)),
        c6_sim::diplomacy::Alliance {
            a: actor,
            b: PlayerId(1),
            kind: c6_sim::diplomacy::AllianceKind::Military,
            experience: 10_000,
            until: g.turn + 30,
            boost_elapsed: 0,
        },
    );
    assert!(c6_sim::diplomacy::alliance(&g, actor, PlayerId(1)).is_some());
    rejected(&r, &g, &airlift_order(soldier, foreign, 15));
    rejected(&r, &g, &airlift_order(soldier, destination, 18));
    rejected(&r, &g, &airlift_order(soldier, destination, 10));
    rejected(&r, &g, &airlift_order(soldier, destination, 9));
    rejected(&r, &g, &airlift_order(ship, destination, 8));
    rejected(&r, &g, &airlift_order(trader, destination, 8));
    rejected(&r, &g, &airlift_order(prophet, destination, 8));

    g.units.get_mut(occupant).unwrap().plot = PlotId(11);
    assert!(airlift_advertised(
        &r,
        &g,
        &airlift_order(soldier, destination, 9)
    ));
    g.districts
        .get_mut(destination)
        .unwrap()
        .buildings
        .set_pillaged("airport", true);
    rejected(&r, &g, &order);
    g.districts
        .get_mut(destination)
        .unwrap()
        .buildings
        .set_pillaged("airport", false);
    g.districts.get_mut(source).unwrap().pillaged = true;
    rejected(&r, &g, &order);
    g.districts.get_mut(source).unwrap().pillaged = false;
    g.districts
        .get_mut(source)
        .unwrap()
        .buildings
        .remove("airport");
    g.board.get_mut(PlotId(0)).unwrap().improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    rejected(&r, &g, &order);
    g.districts
        .get_mut(source)
        .unwrap()
        .buildings
        .install("airport".into());
    g.players.get_mut(actor).unwrap().visible.remove(&PlotId(8));
    rejected(&r, &g, &order);
    g.players.get_mut(actor).unwrap().visible.insert(PlotId(8));
    g.units.get_mut(soldier).unwrap().movement = MovementPoints::ZERO;
    rejected(&r, &g, &order);
}

#[test]
fn airlift_lands_on_foreign_land_with_directional_open_borders() {
    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    airport(&mut game, actor.0, 0, 2);
    let destination = airport(&mut game, actor.0, 8, 9);
    let foreign = airport(&mut game, rival.0, 14, 15);
    let foreign_center = city(&mut game, rival.0, 7);
    let landing = PlotId(10);
    game.board.get_mut(landing).unwrap().owner = Some(rival);
    let soldier = unit(&mut game, actor.0, "warrior", 0);
    let archer = unit(&mut game, actor.0, "archer", 0);
    let band = unit(&mut game, actor.0, "rock_band", 0);
    let builder = unit(&mut game, actor.0, "builder", 2);
    let missionary = unit(&mut game, actor.0, "missionary", 2);
    game.systems.tactics.strongest_melee.remove(&rival);
    unit(&mut game, rival.0, "warrior", 14);
    for (_, player) in game.players.iter_mut() {
        player.civics.insert("early_empire".into());
    }
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    game.diplomacy.relation_mut(actor, rival).at_war = false;
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let order = airlift_order(soldier, destination, landing.0);
    let foreign_order = airlift_order(soldier, foreign, 15);
    let city_order = airlift_order(soldier, destination, 7);
    let assert_admission = |sim: &Simulator, choice: &Command, expected| {
        assert_eq!(
            airlift_advertised(&sim.rules, &sim.game, choice),
            expected,
            "policy choice for {choice:?}"
        );
        assert_eq!(
            sim.validate(actor, &Core::System(SystemCommand::Air(choice.clone())))
                .is_ok(),
            expected,
            "command validation for {choice:?}"
        );
    };
    assert_admission(&sim, &order, false);
    assert_admission(&sim, &airlift_order(band, destination, landing.0), true);
    sim.game.systems.diplomacy.treaties.push(diplomacy::Treaty {
        agreement: 0,
        from: actor,
        to: rival,
        terms: diplomacy::Terms {
            open_borders: true,
            ..Default::default()
        },
        until: sim.game.turn + 10,
    });
    assert_admission(&sim, &order, false);
    let treaty = sim.game.systems.diplomacy.treaties.last_mut().unwrap();
    (treaty.from, treaty.to) = (rival, actor);
    assert_admission(&sim, &order, true);
    assert_admission(&sim, &foreign_order, false);
    assert_admission(&sim, &city_order, true);
    sim.game.systems.tactics.strongest_melee.insert(rival, 10);
    assert_admission(&sim, &city_order, true);
    sim.game.systems.tactics.strongest_melee.insert(rival, 11);
    assert_admission(&sim, &city_order, false);
    let mut peaceful = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    let mut occupied = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    unit(&mut occupied.game, rival.0, "fighter", landing.0);
    assert_admission(&occupied, &order, false);
    peaceful
        .execute(actor, Core::System(SystemCommand::Air(order.clone())))
        .unwrap();
    assert_eq!(peaceful.game.units.get(soldier).unwrap().plot, landing);

    sim.game.systems.diplomacy.treaties.pop();
    sim.game.diplomacy.relation_mut(actor, rival).alliance = true;
    assert_admission(&sim, &order, true);
    assert_admission(&sim, &foreign_order, false);

    let rival_city = sim.game.districts.get(foreign).unwrap().city;
    let encampment = aerodrome(&mut sim.game, rival_city, landing);
    sim.game.districts.get_mut(encampment).unwrap().kind = DistrictKind::Encampment;
    c6_sim::fortifications::initialize_district(&sim.rules, &mut sim.game, encampment);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_admission(&sim, &order, false);
    sim.game
        .districts
        .get_mut(encampment)
        .unwrap()
        .fortification
        .as_mut()
        .unwrap()
        .inner_hp = 0;
    assert_admission(&sim, &order, false);

    let relation = sim.game.diplomacy.relation_mut(actor, rival);
    relation.alliance = false;
    relation.at_war = true;
    let ranged_district = airlift_order(archer, destination, landing.0);
    let ranged_center = airlift_order(archer, destination, 7);
    assert_admission(&sim, &order, true);
    assert_admission(&sim, &city_order, true);
    assert_admission(&sim, &ranged_district, false);
    assert_admission(&sim, &ranged_center, false);
    sim.game.districts.get_mut(encampment).unwrap().pillaged = true;
    assert_admission(&sim, &ranged_district, true);

    let departure = PlotId(1);
    sim.game.board.get_mut(departure).unwrap().owner = Some(rival);
    sim.game.units.get_mut(soldier).unwrap().plot = departure;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_admission(&sim, &city_order, true);
    sim.execute(actor, Core::System(SystemCommand::Air(city_order)))
        .unwrap();
    let unit = sim.game.units.get(soldier).unwrap();
    assert_eq!(unit.plot, departure);
    assert!(unit.movement.is_empty());

    let builder_order = airlift_order(builder, destination, 7);
    assert_admission(&sim, &builder_order, true);
    sim.execute(actor, Core::System(SystemCommand::Air(builder_order)))
        .unwrap();
    let unit = sim.game.units.get(builder).unwrap();
    assert_eq!(unit.plot, PlotId(7));
    assert!(unit.movement.is_empty());

    let missionary_order = airlift_order(missionary, destination, 7);
    assert_admission(&sim, &missionary_order, true);
    sim.execute(actor, Core::System(SystemCommand::Air(missionary_order)))
        .unwrap();
    let unit = sim.game.units.get(missionary).unwrap();
    assert_eq!(unit.plot, PlotId(7));
    assert!(unit.movement.is_empty());
    assert_eq!(sim.game.cities.get(foreign_center).unwrap().owner, rival);
}

#[test]
fn airlift_applies_great_person_stacking_to_every_landing_participant() {
    use c6_sim::{
        MovementPoints,
        culture::{Person, PersonLocation},
        tactics,
    };

    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    airport(&mut game, 0, 0, 2);
    let destination = airport(&mut game, 0, 8, 9);
    let soldier = unit(&mut game, 0, "warrior", 0);
    let builder = unit(&mut game, 0, "builder", 0);
    let missionary = unit(&mut game, 0, "missionary", 2);
    unit(&mut game, 1, "missionary", 9);
    let prophet = unit(&mut game, 0, "great_prophet", 8);
    game.systems.culture.people.push(Person {
        definition: "confucius".into(),
        owner: actor,
        charges: 0,
        location: PersonLocation::Unit(prophet),
        activations: 0,
        charge_grants: Default::default(),
    });
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);

    let allowed = |game: &Game, order: &Command, expected: bool| {
        assert_eq!(airlift_advertised(&rules, game, order), expected);
        assert_eq!(air::validate(&rules, game, actor, order).is_ok(), expected);
    };
    let builder_order = airlift_order(builder, destination, 9);
    let soldier_order = airlift_order(soldier, destination, 9);
    let foreign_order = airlift_order(soldier, destination, 10);
    allowed(&game, &airlift_order(builder, destination, 8), false);
    allowed(&game, &airlift_order(missionary, destination, 8), true);
    allowed(&game, &airlift_order(missionary, destination, 9), false);
    allowed(&game, &airlift_order(soldier, destination, 8), true);
    allowed(&game, &builder_order, true);
    allowed(&game, &foreign_order, true);

    for (definition, owner, plot) in [("euclid", actor, 9), ("homer", PlayerId(1), 10)] {
        game.systems.culture.people.push(Person {
            definition: definition.into(),
            owner,
            charges: 1,
            location: PersonLocation::OnMap {
                plot: PlotId(plot),
                embarked: false,
                movement: MovementPoints::from_whole(4),
            },
            activations: 0,
            charge_grants: Default::default(),
        });
    }
    allowed(&game, &builder_order, false);
    allowed(&game, &soldier_order, true);
    allowed(&game, &foreign_order, false);

    tactics::apply(
        &rules,
        &mut game,
        actor,
        tactics::Command::LinkEscort {
            military: soldier,
            civilian: builder,
        },
    );
    assert_eq!(tactics::escort(&game, soldier), Some(builder));
    allowed(&game, &soldier_order, false);
    allowed(&game, &builder_order, false);
    tactics::apply(
        &rules,
        &mut game,
        actor,
        tactics::Command::UnlinkEscort { unit: soldier },
    );

    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(actor, Core::System(SystemCommand::Air(soldier_order)))
        .unwrap();
    assert_eq!(sim.game.units.get(soldier).unwrap().plot, PlotId(9));
    assert_eq!(sim.game.units.get(builder).unwrap().plot, PlotId(0));
    assert_eq!(sim.game.units.get(prophet).unwrap().plot, PlotId(8));
    assert_eq!(
        sim.game.systems.culture.people[0].location,
        PersonLocation::Unit(prophet)
    );
    assert!(matches!(
        sim.game.systems.culture.people[1].location,
        PersonLocation::OnMap {
            plot: PlotId(9),
            ..
        }
    ));
}

#[test]
fn concealed_landing_blocker_does_not_change_airlift_admission() {
    let (mut r, mut g) = fixture();
    let actor = PlayerId(0);
    airport(&mut g, 0, 0, 2);
    let destination = airport(&mut g, 0, 8, 9);
    let soldier = unit(&mut g, 0, "warrior", 0);
    g.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    configuration_fixture::repair_state(&mut r, &mut g, PlayerId(0));
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let order = airlift_order(soldier, destination, 9);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let choices = air_orders(&sim, soldier);
    let hidden = unit(&mut sim.game, 1, "ranger", 9);
    sim.game
        .units
        .get_mut(hidden)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    assert!(!c6_sim::visibility::unit_visible(
        &sim.rules, &sim.game, actor, hidden
    ));
    assert!(choices.contains(&order));
    assert_eq!(air_orders(&sim, soldier), choices);
    let rng = sim.game.rng.clone();
    assert!(air::validate(&sim.rules, &sim.game, actor, &order).is_ok());
    let mut direct = sim.game.clone();
    let report = sim
        .execute(
            actor,
            c6_sim::engine::Command::System(c6_sim::systems::SystemCommand::Air(order.clone())),
        )
        .unwrap();
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "Airlift aborted: landing tile unavailable")
    );
    assert_eq!(sim.game.units.get(soldier).unwrap().plot, PlotId(0));
    assert!(sim.game.units.get(soldier).unwrap().movement.is_empty());
    assert_eq!(sim.game.rng, rng);
    assert_eq!(
        air::apply(&sim.rules, &mut direct, actor, order),
        ["Airlift aborted: landing tile unavailable"]
    );
    assert_eq!(direct.units.get(soldier).unwrap().plot, PlotId(0));
    assert!(direct.units.get(soldier).unwrap().movement.is_empty());
    assert_eq!(direct.units.get(hidden).unwrap().plot, PlotId(9));
    assert_eq!(direct.rng, rng);
}

#[test]
fn airlift_escort_attempt_uses_only_the_selected_units_movement_for_admission() {
    use c6_sim::{MovementPoints, tactics};
    let (mut r, mut g) = fixture();
    let actor = PlayerId(0);
    airport(&mut g, 0, 0, 2);
    let destination = airport(&mut g, 0, 8, 9);
    let soldier = unit(&mut g, 0, "warrior", 0);
    let civilian = unit(&mut g, 0, "builder", 0);
    tactics::apply(
        &r,
        &mut g,
        actor,
        tactics::Command::LinkEscort {
            military: soldier,
            civilian,
        },
    );
    g.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    configuration_fixture::repair_state(&mut r, &mut g, PlayerId(0));
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let order = airlift_order(civilian, destination, 9);
    g.units.get_mut(soldier).unwrap().movement = MovementPoints::ZERO;
    let exhausted = airlift_order(soldier, destination, 9);
    assert!(!airlift_advertised(&r, &g, &exhausted));
    assert!(air::validate(&r, &g, actor, &exhausted).is_err());
    assert!(airlift_advertised(&r, &g, &order));
    assert!(air::validate(&r, &g, actor, &order).is_ok());
    let mut clear = g.clone();
    air::apply(&r, &mut clear, actor, order.clone());
    assert_eq!(clear.units.get(soldier).unwrap().plot, PlotId(9));
    assert_eq!(clear.units.get(civilian).unwrap().plot, PlotId(9));

    let hidden = unit(&mut g, 1, "ranger", 9);
    g.units
        .get_mut(hidden)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    assert!(airlift_advertised(&r, &g, &order));
    air::apply(&r, &mut g, actor, order);
    for (id, peer) in [(soldier, civilian), (civilian, soldier)] {
        let unit = g.units.get(id).unwrap();
        assert_eq!(unit.plot, PlotId(0));
        assert!(unit.movement.is_empty());
        assert_eq!(tactics::escort(&g, id), Some(peer));
    }
}

#[test]
fn airlift_stops_in_insertion_order_and_saves_a_split_formation() {
    use c6_sim::{MovementPoints, action_space, engine::GameEvent, tactics};

    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    let source = airport(&mut game, 0, 0, 2);
    let destination = airport(&mut game, 0, 8, 9);
    let guarded_city = city(&mut game, 1, 7);
    let soldier = unit(&mut game, 0, "warrior", 0);
    let support = unit(&mut game, 0, "battering_ram", 0);
    let builder = unit(&mut game, 0, "builder", 0);
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let link = Core::System(SystemCommand::Tactics(tactics::Command::LinkEscortFrom {
        unit: builder,
        target: soldier,
    }));
    let view = sim.player_view().unwrap();
    assert!(view.tactical_options(builder).iter().any(|family| {
        family.availability == action_space::Availability::Known && family.choices.contains(&link)
    }));
    sim.execute(actor, link).unwrap();
    sim.execute(
        actor,
        Core::System(SystemCommand::Tactics(tactics::Command::LinkEscortFrom {
            unit: support,
            target: soldier,
        })),
    )
    .unwrap();
    let formation = [builder, soldier, support];
    assert_eq!(tactics::escort_members(&sim.game, soldier), formation);
    let json = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules, &json).unwrap();
    assert_eq!(tactics::escort_members(&sim.game, soldier), formation);

    // The Warrior is selected and passes preview, but the Builder is placed first.
    let order = airlift_order(soldier, destination, 7);
    assert!(airlift_advertised(&sim.rules, &sim.game, &order));
    let mut direct = sim.game.clone();
    let event_start = direct.flow.pending_events.len();
    assert_eq!(
        air::apply(&sim.rules, &mut direct, actor, order.clone()),
        ["Airlift stopped: landing tile unavailable"]
    );
    let moved: Vec<_> = direct
        .flow
        .pending_events
        .iter()
        .skip(event_start)
        .filter_map(|event| match event {
            GameEvent::UnitMoved { unit, from, to, .. } => Some((*unit, *from, *to)),
            _ => None,
        })
        .collect();
    assert_eq!(moved, [(builder, PlotId(0), PlotId(7))]);
    sim.execute(actor, Core::System(SystemCommand::Air(order)))
        .unwrap();
    for (id, expected) in [
        (builder, PlotId(7)),
        (soldier, PlotId(0)),
        (support, PlotId(0)),
    ] {
        let unit = sim.game.units.get(id).unwrap();
        assert_eq!(unit.plot, expected);
        assert!(unit.movement.is_empty());
        assert_eq!(tactics::escort_members(&sim.game, id), formation);
    }
    assert_eq!(
        sim.game.cities.get(guarded_city).unwrap().owner,
        PlayerId(1)
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
    tactics::cleanup(&mut sim.game);
    assert_eq!(tactics::escort_members(&sim.game, builder), formation);
    sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::ONE;
    for order in [
        Core::MoveUnit {
            unit: builder,
            to: PlotId(8),
        },
        Core::MoveTo {
            unit: builder,
            destination: PlotId(8),
        },
    ] {
        assert!(!sim.player_view().unwrap().allows(&order).unwrap());
        assert!(
            sim.validate(actor, &order)
                .unwrap_err()
                .to_string()
                .contains("same tile")
        );
    }

    // A later Airlift uses the selected member's airport even with remote, exhausted peers.
    let return_order = airlift_order(builder, source, 2);
    assert!(airlift_advertised(&sim.rules, &sim.game, &return_order));
    let mut direct = sim.game.clone();
    let event_start = direct.flow.pending_events.len();
    air::apply(&sim.rules, &mut direct, actor, return_order.clone());
    let moved: Vec<_> = direct
        .flow
        .pending_events
        .iter()
        .skip(event_start)
        .filter_map(|event| match event {
            GameEvent::UnitMoved { unit, from, to, .. } => Some((*unit, *from, *to)),
            _ => None,
        })
        .collect();
    assert_eq!(
        moved,
        [
            (builder, PlotId(7), PlotId(2)),
            (soldier, PlotId(0), PlotId(2)),
            (support, PlotId(0), PlotId(2))
        ]
    );
    sim.execute(actor, Core::System(SystemCommand::Air(return_order)))
        .unwrap();
    for id in formation {
        assert_eq!(sim.game.units.get(id).unwrap().plot, PlotId(2));
        assert!(sim.game.units.get(id).unwrap().movement.is_empty());
        assert_eq!(tactics::escort_members(&sim.game, id), formation);
    }
}

#[test]
fn embarked_land_unit_can_airlift_from_an_airport_neighborhood() {
    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    airport(&mut game, 0, 0, 2);
    let destination = airport(&mut game, 0, 8, 9);
    let builder = unit(&mut game, 0, "builder", 1);
    game.board.get_mut(PlotId(1)).unwrap().terrain = Terrain::Coast;
    game.units.get_mut(builder).unwrap().embarked = true;
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let order = airlift_order(builder, destination, 9);
    assert!(airlift_advertised(&rules, &game, &order));
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(actor, Core::System(SystemCommand::Air(order)))
        .unwrap();
    let builder = sim.game.units.get(builder).unwrap();
    assert_eq!(builder.plot, PlotId(9));
    assert!(!builder.embarked);
    assert!(builder.movement.is_empty());
}

fn clear_contamination_order(unit: UnitId) -> Core {
    Core::System(SystemCommand::Air(Command::CleanFallout { unit }))
}

fn assert_contamination_admission(sim: &Simulator, unit: UnitId, expected: bool) {
    let order = clear_contamination_order(unit);
    let view = sim.player_view().unwrap();
    assert_eq!(view.allows(&order).unwrap(), expected);
    assert_eq!(sim.validate(PlayerId(0), &order).is_ok(), expected);
    let scoped = view
        .air_scope_options(air::DecisionScope::Unit(unit))
        .into_iter()
        .any(|family| {
            family.availability == Availability::Known
                && matches!(
                    family.choices,
                    ActionFamily::Air(commands)
                        if commands.contains(&Command::CleanFallout { unit })
                )
        });
    assert_eq!(scoped, expected);
    let open = view.action_space().unwrap().families.iter().any(|family| {
        matches!(
            &family.choices,
            ActionFamily::Air(commands) if commands.contains(&Command::CleanFallout { unit })
        )
    });
    assert_eq!(open, expected);
}

#[test]
fn clear_contamination_on_foreign_and_neutral_plots_settles_build_charges() {
    use c6_sim::MovementPoints;

    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    let foreign = PlayerId(1);
    city(&mut game, actor.0, 0);
    city(&mut game, foreign.0, 6);
    game.diplomacy.relation_mut(actor, foreign).at_war = false;
    configuration_fixture::repair_state(&mut rules, &mut game, actor);

    let foreign_plot = PlotId(1);
    let neutral_plot = PlotId(2);
    game.board.get_mut(foreign_plot).unwrap().owner = Some(foreign);
    game.board.get_mut(foreign_plot).unwrap().improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: true,
    });
    let legion = unit(&mut game, actor.0, "legion", foreign_plot.0);
    let builder = unit(&mut game, actor.0, "builder", neutral_plot.0);
    let movement = MovementPoints::from_quarters(3);
    let soldier = game.units.get_mut(legion).unwrap();
    soldier.charges = 1;
    soldier.movement = movement;
    soldier.standing_order = StandingOrder::Waiting {
        activity: WaitingActivity::Sentry,
        operation: Some(WaitingOperation::Fortify),
    };
    soldier.fortified = true;
    soldier.fortified_turns = 2;
    game.units.get_mut(builder).unwrap().charges = 2;
    rules.units.get_mut("legion").unwrap().worker.clean_fallout = false;
    for plot in [foreign_plot, neutral_plot] {
        game.systems.air.fallout.insert(plot, game.turn + 2);
    }
    game.systems
        .environment
        .hazards
        .entry(foreign_plot)
        .or_default()
        .fallout_until = game.turn + 4;
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };

    assert_contamination_admission(&sim, legion, true);
    assert_contamination_admission(&sim, builder, true);
    let rng = sim.game.rng.clone();
    sim.execute(actor, clear_contamination_order(legion))
        .unwrap();
    assert!(!air::fallout_at(&sim.game, foreign_plot));
    assert_eq!(
        sim.game.systems.environment.hazards[&foreign_plot].fallout_until,
        0
    );
    assert!(
        sim.game
            .board
            .get(foreign_plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert!(air::fallout_at(&sim.game, neutral_plot));
    let soldier = sim.game.units.get(legion).unwrap();
    assert_eq!(soldier.charges, 0);
    assert_eq!(soldier.movement, movement);
    assert_eq!(soldier.standing_order, StandingOrder::None);
    assert_eq!(soldier.fortified_turns, 2);

    sim.execute(actor, clear_contamination_order(builder))
        .unwrap();
    assert!(!air::fallout_at(&sim.game, neutral_plot));
    assert_eq!(sim.game.units.get(builder).unwrap().charges, 1);
    assert_eq!(
        sim.game.units.get(builder).unwrap().movement,
        MovementPoints::ZERO
    );
    assert_eq!(sim.game.rng, rng);
    assert_contamination_admission(&sim, legion, false);
    assert_contamination_admission(&sim, builder, false);
}

#[test]
fn clear_contamination_retires_embarked_noncombat_units_on_their_final_charge() {
    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    city(&mut game, actor.0, 0);
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    let workers = [(PlotId(1), "builder"), (PlotId(2), "military_engineer")].map(|(plot, kind)| {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        game.systems.air.fallout.insert(plot, game.turn + 3);
        let id = unit(&mut game, actor.0, kind, plot.0);
        let worker = game.units.get_mut(id).unwrap();
        worker.embarked = true;
        worker.charges = 1;
        (plot, id)
    });
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };

    for (plot, id) in workers {
        assert_contamination_admission(&sim, id, true);
        sim.execute(actor, clear_contamination_order(id)).unwrap();
        assert!(!air::fallout_at(&sim.game, plot));
        assert!(!sim.game.units.contains(id));
        assert!(!sim.game.players.get(actor).unwrap().units.contains(&id));
    }
}

#[test]
fn clear_contamination_requires_current_known_fallout_and_a_build_charge() {
    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    city(&mut game, actor.0, 0);
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    let plot = PlotId(1);
    let builder = unit(&mut game, actor.0, "builder", plot.0);
    let archaeologist = unit(&mut game, actor.0, "archaeologist", plot.0);
    let prophet = unit(&mut game, actor.0, "great_prophet", plot.0);
    let foreign = unit(&mut game, 1, "builder", plot.0);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    game.systems.air.fallout.insert(plot, game.turn);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };

    assert_contamination_admission(&sim, builder, false);
    assert!(
        sim.execute(actor, clear_contamination_order(builder))
            .is_err()
    );
    assert_eq!(sim.game.units.get(builder).unwrap().charges, 3);

    sim.game.systems.air.fallout.insert(plot, sim.game.turn + 1);
    assert_contamination_admission(&sim, builder, true);
    for id in [archaeologist, prophet, foreign] {
        assert_contamination_admission(&sim, id, false);
    }
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&plot);
    let order = clear_contamination_order(builder);
    assert!(!sim.player_view().unwrap().allows(&order).unwrap());
    assert!(sim.validate(actor, &order).is_ok());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(plot);
    sim.game.units.get_mut(builder).unwrap().movement = c6_sim::MovementPoints::ZERO;
    assert_contamination_admission(&sim, builder, false);
    let worker = sim.game.units.get_mut(builder).unwrap();
    worker.movement = c6_sim::MovementPoints::ONE;
    worker.charges = 0;
    assert_contamination_admission(&sim, builder, false);
    assert!(air::fallout_at(&sim.game, plot));
}

#[test]
fn clear_contamination_preserves_authored_ownership_capability_and_charge_rules() {
    let (mut rules, mut game) = fixture();
    rules.id = "authored_clear_contamination".into();
    game.ruleset_id = rules.id.clone();
    let actor = PlayerId(0);
    let plot = PlotId(0);
    let builder = unit(&mut game, actor.0, "builder", plot.0);
    game.units.get_mut(builder).unwrap().charges = 1;
    game.systems.air.fallout.insert(plot, game.turn + 2);
    let order = Command::CleanFallout { unit: builder };
    assert!(air::validate(&rules, &game, actor, &order).is_err());

    game.board.get_mut(plot).unwrap().owner = Some(actor);
    let worker = &mut rules.units.get_mut("builder").unwrap().worker;
    worker.clean_fallout = false;
    worker.survives_last_charge = true;
    assert!(air::validate(&rules, &game, actor, &order).is_err());

    rules.units.get_mut("builder").unwrap().worker.clean_fallout = true;
    act(&rules, &mut game, order);
    assert!(!air::fallout_at(&game, plot));
    let builder = game.units.get(builder).unwrap();
    assert_eq!(builder.charges, 0);
    assert!(builder.movement.is_empty());
}

#[test]
fn scoped_air_choices_match_complete_orders_and_availability() {
    use c6_sim::action_space::{ActionFamily, Availability};
    use c6_sim::air::{BombingTarget, DecisionScope};

    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    let source = airport(&mut game, actor.0, 0, 1);
    let destination = airport(&mut game, actor.0, 6, 7);
    let enemy = city(&mut game, 1, 4);
    let bomber = unit(&mut game, actor.0, "bomber", 1);
    let fighter = unit(&mut game, actor.0, "fighter", 0);
    let soldier = unit(&mut game, actor.0, "warrior", 0);
    let cleanup = unit(&mut game, actor.0, "builder", 1);
    let ranger = unit(&mut game, 1, "ranger", 3);
    game.units
        .get_mut(ranger)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    let mine = game.board.get_mut(PlotId(3)).unwrap();
    mine.owner = Some(PlayerId(1));
    mine.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    stock_silo(&mut game);
    game.systems
        .environment
        .hazards
        .entry(PlotId(1))
        .or_default()
        .fallout_until = game.turn + 5;
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    air::reconcile(&rules, &mut game);
    assert_eq!(
        game.systems.air.aircraft[&bomber].base,
        Base::Aerodrome(source)
    );
    assert!(!c6_sim::visibility::unit_visible(
        &rules, &game, actor, ranger
    ));
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    game.players
        .get_mut(actor)
        .unwrap()
        .met
        .remove(&PlayerId(1));

    let sim = Simulator {
        rules: rules.into(),
        game,
    };
    let view = sim.player_view().unwrap();
    assert!(view.known_player(PlayerId(1)).is_none());
    assert!(c6_sim::query::at_war(&sim.game, actor, PlayerId(1)));
    let space = view.action_space().unwrap();
    let orders = |families: &[c6_sim::action_space::Family]| {
        families
            .iter()
            .flat_map(|family| {
                let commands = match &family.choices {
                    ActionFamily::Air(commands) => commands.as_slice(),
                    _ => &[],
                };
                commands
                    .iter()
                    .map(|command| (command.clone(), family.availability.clone()))
            })
            .collect::<Vec<(Command, Availability)>>()
    };
    let complete = orders(&space.families);
    let scopes = view.air_scopes();
    for scope in scopes {
        let expected = |command: &Command| match (scope, command) {
            (
                DecisionScope::Unit(id),
                Command::Airlift { unit, .. }
                | Command::Rebase { unit, .. }
                | Command::Patrol { unit, .. }
                | Command::ReturnToBase { unit }
                | Command::Pillage { unit, .. }
                | Command::Strike { unit, .. }
                | Command::CleanFallout { unit },
            ) => id == *unit,
            (
                DecisionScope::Unit(id),
                Command::Launch {
                    launcher: Launcher::Bomber(unit) | Launcher::NuclearSubmarine(unit),
                    ..
                },
            ) => id == *unit,
            (
                DecisionScope::MissileSilo(id),
                Command::Launch {
                    launcher: Launcher::MissileSilo(plot),
                    ..
                },
            ) => id == *plot,
            _ => false,
        };
        let actual = orders(&view.air_scope_options(scope));
        assert_eq!(
            actual,
            complete
                .iter()
                .filter(|(command, _)| expected(command))
                .cloned()
                .collect::<Vec<_>>()
        );
        for (command, _) in actual {
            assert!(
                view.allows(&Core::System(SystemCommand::Air(command)))
                    .unwrap()
            );
        }
    }
    let bomb = Command::Pillage {
        unit: bomber,
        target: BombingTarget::Improvement(PlotId(3)),
    };
    let strike = Command::Strike {
        unit: fighter,
        target: Target::City(enemy),
    };
    let lift = airlift_order(soldier, destination, 5);
    let rebase = Command::Rebase {
        unit: fighter,
        base: Base::Aerodrome(destination),
    };
    let cleanup = Command::CleanFallout { unit: cleanup };
    let launch = silo_launch(Device::Nuclear);
    for command in [bomb, strike, lift, rebase, cleanup, launch] {
        assert!(
            view.allows(&Core::System(SystemCommand::Air(command.clone())))
                .unwrap(),
            "{command:?}"
        );
    }
    assert!(
        !view
            .allows(&Core::System(SystemCommand::Air(Command::Strike {
                unit: fighter,
                target: Target::Unit(ranger),
            })))
            .unwrap()
    );
}

#[test]
fn authored_air_based_nuclear_submarine_keeps_its_launcher_scope() {
    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    rules.units.get_mut("nuclear_submarine").unwrap().domain = c6_sim::rules::Domain::Air;
    let home = city(&mut game, actor.0, 0);
    let submarine = unit(&mut game, actor.0, "nuclear_submarine", 0);
    for project in ["manhattan_project", "build_nuclear_device"] {
        air::on_project_completed(&mut game, actor, project);
    }
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    air::reconcile(&rules, &mut game);
    assert_eq!(game.systems.air.aircraft[&submarine].base, Base::City(home));
    c6_sim::visibility::refresh_visibility(&rules, &mut game);

    let player = game.players.get_mut(actor).unwrap();
    player.discovered.insert(PlotId(2));
    player.visible.remove(&PlotId(2));
    let sim = Simulator {
        rules: rules.into(),
        game,
    };
    let view = sim.player_view().unwrap();
    let launch = Core::System(SystemCommand::Air(Command::Launch {
        launcher: Launcher::NuclearSubmarine(submarine),
        device: Device::Nuclear,
        plot: PlotId(2),
    }));
    assert!(view.allows(&launch).unwrap());
    let too_close = Core::System(SystemCommand::Air(Command::Launch {
        launcher: Launcher::NuclearSubmarine(submarine),
        device: Device::Nuclear,
        plot: PlotId(1),
    }));
    assert!(!view.allows(&too_close).unwrap());
    assert!(view.action_space().unwrap().contains(&launch));
    assert!(
        view.air_options(submarine)
            .iter()
            .any(|family| family.choices.contains(&launch))
    );
}

#[test]
fn air_strikes_exhaust_city_walls_and_apply_original_capital_protection() {
    for (kind, protected, expected_hp) in [
        (PlayerKind::Major, true, 0),
        (PlayerKind::Barbarian, false, 0),
        (PlayerKind::Barbarian, true, 1),
    ] {
        let (rules, mut game) = fixture();
        city(&mut game, 0, 0);
        let target = city(&mut game, 1, 3);
        let actor = PlayerId(0);
        let defender = PlayerId(1);
        game.players.get_mut(actor).unwrap().kind = kind;
        let player = game.players.get_mut(defender).unwrap();
        player.capital = Some(target);
        if protected {
            player.capital_identity = Some(c6_sim::capital::CapitalIdentity {
                first_founded_plot: PlotId(3),
                domination_city: target,
            });
        }
        player.technologies.insert("steel".into());
        let state = game.cities.get_mut(target).unwrap();
        state.hp = 1;
        state.outer_defense.damage = 399;
        let bomber = unit(&mut game, 0, "bomber", 0);
        air::reconcile(&rules, &mut game);
        act(
            &rules,
            &mut game,
            Command::Strike {
                unit: bomber,
                target: Target::City(target),
            },
        );

        let state = game.cities.get(target).unwrap();
        assert_eq!(state.hp, expected_hp);
        assert_eq!(state.outer_defense.damage, 400);
        assert_eq!(state.owner, defender);
        assert!(game.systems.pending_captures.is_empty());
    }
}
