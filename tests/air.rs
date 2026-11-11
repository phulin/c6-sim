use c6_sim::{
    air::{self, Base, Command, Device, Launcher, Target},
    content::stock_ruleset,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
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
    let mut r = stock_ruleset();
    air::install_rules(&mut r);
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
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
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
    }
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
        walls: 100,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().cities.push(id);
    g.board.get_mut(PlotId(plot)).unwrap().city = Some(id);
    g.board.get_mut(PlotId(plot)).unwrap().owner = Some(PlayerId(owner));
    id
}
fn act(r: &Ruleset, g: &mut Game, c: Command) {
    air::validate(r, g, PlayerId(0), &c).unwrap();
    air::apply(r, g, PlayerId(0), c);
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
fn patrol_intercepts_once_and_queries_preserve_rng() {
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
    let before = g.rng.clone();
    let commands = air::legal_commands(&r, &g, PlayerId(0));
    assert!(commands.contains(&Command::Strike {
        unit: bomber,
        target: Target::Unit(target)
    }));
    assert_eq!(before, g.rng);
    act(
        &r,
        &mut g,
        Command::Strike {
            unit: bomber,
            target: Target::Unit(target),
        },
    );
    assert_ne!(before.gameplay, g.rng.gameplay);
    assert_eq!(before.map, g.rng.map);
    assert_eq!(before.policy, g.rng.policy);
    assert!(g.systems.air.aircraft[&fighter].intercepted);
    use c6_sim::research_boosts::Historical::*;
    assert_eq!(history(&g, 0, AircraftUsedInCombat), 1);
    assert_eq!(history(&g, 1, AircraftUsedInCombat), 1);
    assert_eq!(history(&g, 0, FighterKill), 0);
    assert_eq!(history(&g, 1, FighterKill), 1);
    assert!(g.units.contains(target));
    assert!(g.units.get(bomber).is_none_or(|u| u.hp < 100));
    air::on_player_turn(&r, &mut g, PlayerId(1));
    assert!(!g.systems.air.aircraft[&fighter].intercepted);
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
fn nuclear_projects_stock_blast_radius_fallout_cleanup_and_decay() {
    let (r, mut g) = fixture();
    assert!(air::validate_project(&g, PlayerId(0), "build_nuclear_device").is_err());
    air::on_project_completed(&mut g, PlayerId(0), "manhattan_project");
    assert!(air::validate_project(&g, PlayerId(0), "build_nuclear_device").is_ok());
    assert!(air::validate_project(&g, PlayerId(0), "manhattan_project").is_err());
    air::on_project_completed(&mut g, PlayerId(0), "build_nuclear_device");
    let enemy_city = city(&mut g, 1, 3);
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
    assert_eq!(g.cities.get(enemy_city).unwrap().population, 4);
    assert_eq!(
        g.cities.get(enemy_city).unwrap().religion_followers[&religion],
        4
    );
    assert_eq!(g.cities.get(enemy_city).unwrap().hp, 1);
    assert!(air::fallout_at(&g, PlotId(4)));
    assert!(!air::fallout_at(&g, PlotId(5)));
    assert!(
        g.diplomacy
            .relation(PlayerId(0), PlayerId(1))
            .unwrap()
            .grievances
            >= 250
    );
    g.board.get_mut(PlotId(3)).unwrap().owner = Some(PlayerId(0));
    let cleanup = unit(&mut g, 0, "builder", 3);
    let before = g.rng.clone();
    act(&r, &mut g, Command::CleanFallout { unit: cleanup });
    assert!(!air::fallout_at(&g, PlotId(3)));
    assert_eq!(g.units.get(cleanup).unwrap().charges, 2);
    assert_eq!(g.rng, before);
    g.turn += 10;
    air::on_round(&r, &mut g);
    assert!(g.systems.air.fallout.is_empty());
    air::validate_state(&r, &g).unwrap();

    // An intercepted bomber spends its device but never records a detonation.
    let (r, mut g) = fixture();
    city(&mut g, 0, 0);
    let bomber = unit(&mut g, 0, "bomber", 0);
    g.units.get_mut(bomber).unwrap().hp = 1;
    unit(&mut g, 1, "mobile_sam", 4);
    air::reconcile(&r, &mut g);
    air::on_project_completed(&mut g, PlayerId(0), "manhattan_project");
    air::on_project_completed(&mut g, PlayerId(0), "build_nuclear_device");
    let mut expected = g.rng.clone();
    expected.gameplay.below(11);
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
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&PlotId(3));
    assert!(air::validate(&r, &g, PlayerId(0), &cmd).is_err());
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .insert(PlotId(3));
    act(&r, &mut g, cmd);
    assert!(!g.units.contains(edge));
    assert!(g.units.contains(out));
    assert_eq!(g.systems.air.fallout[&PlotId(5)], g.turn + 20);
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
    sim.execute(
        actor,
        Core::ChooseCivic {
            civic: "code_of_laws".into(),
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
    sim.execute(actor, Core::EndTurn).unwrap();
    assert!(sim.game.systems.air.arsenals[&actor].manhattan);
    let other = sim.game.active_player;
    sim.execute(
        other,
        Core::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.execute(
        other,
        Core::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    sim.execute(other, Core::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, actor);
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
    sim.execute(actor, Core::EndTurn).unwrap();
    assert_eq!(sim.game.systems.air.arsenals[&actor].nuclear, 1);
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources["uranium"],
        90
    );
    let json = sim.snapshot_json().unwrap();
    let loaded = Simulator::from_snapshot_json(rules, &json).unwrap();
    assert_eq!(loaded.game.systems.air.arsenals[&actor].nuclear, 1);
    assert_eq!(loaded.game.rng, sim.game.rng);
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
    assert!(game.systems.air.aircraft.is_empty());
    assert!(
        !game.units.contains(first) && !game.units.contains(second) && !game.units.contains(third)
    );
}
