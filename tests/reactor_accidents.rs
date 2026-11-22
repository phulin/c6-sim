use std::sync::Arc;

use c6_sim::{
    MovementPoints, Simulator, air,
    engine::Command,
    environment::{self, DisasterKind, Event},
    ids::*,
    model::{District, Improvement, Production, Terrain, Unit},
    production, query,
    rng::Rng,
    rules::Ruleset,
    setup::{DisasterIntensity, GameConfig, new_game},
    systems::SystemCommand,
    tactics::RepairTarget,
    visibility,
};

const NUCLEAR: &str = "nuclear_power_plant";
const RECOMMISSION: &str = "recommission_nuclear_reactor";

fn fixture() -> (Simulator, PlayerId, CityId, DistrictId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            disaster_intensity: DisasterIntensity::Minimal,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let founding = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|command| matches!(command, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, founding).unwrap();
    for (_, player) in sim.game.players.iter_mut() {
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.extend([
        "nuclear_fission".into(),
        "electricity".into(),
        "steel".into(),
    ]);
    player.resources.insert("uranium".into(), 5);
    let city = player.cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .board
        .neighbors(center)
        .into_iter()
        .find(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.owner == Some(actor) && !query::is_water(tile) && tile.terrain != Terrain::Mountain
        })
        .unwrap();
    let kind = c6_sim::civilization::replacement_for(
        &sim.rules,
        sim.game.players.get(actor).unwrap(),
        c6_sim::civilization::ContentKind::District,
        "industrial_zone",
    );
    let district = sim.game.districts.insert(District {
        kind: kind.into(),
        city,
        plot,
        buildings: ["workshop".into(), "factory".into()].into(),
        ..Default::default()
    });
    sim.game.board.get_mut(plot).unwrap().district = Some(district);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    (sim, actor, city, district, plot)
}

fn add_unit(sim: &mut Simulator, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: sim.rules.units[kind].charges,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn funded_order(sim: &mut Simulator, actor: PlayerId, city: CityId, order: Production) {
    let command = Command::SetProduction {
        city,
        production: order.clone(),
    };
    assert!(sim.decision().action_space.contains(&command));
    sim.execute(actor, command).unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &order).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    sim.execute(actor, Command::EndTurn).unwrap();
    let next = sim.game.active_player;
    assert_ne!(actor, next);
    sim.execute(next, Command::EndTurn).unwrap();
    assert_eq!(sim.decision().player, actor);
    assert_eq!(sim.game.cities.get(city).unwrap().production, None);
}

#[test]
fn reactor_accident_severities_apply_distinct_damage_and_fallout_without_rng() {
    let (mut sim, actor, city, reactor, plot) = fixture();
    sim.game
        .districts
        .get_mut(reactor)
        .unwrap()
        .buildings
        .install(NUCLEAR.into());
    sim.game.systems.environment.reactor_age.insert(reactor, 11);
    let center = sim.game.cities.get(city).unwrap().plot;
    let improvement_plot = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&plot| plot != center)
        .unwrap();
    sim.game
        .board
        .get_mut(improvement_plot)
        .unwrap()
        .improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    let city_state = sim.game.cities.get_mut(city).unwrap();
    city_state.population = 5;
    city_state.worked_plots.insert(improvement_plot);
    let military = add_unit(&mut sim, actor, "warrior", plot);
    let civilian = add_unit(&mut sim, actor, "builder", plot);
    let affected = environment::disaster_footprint(&sim.game, DisasterKind::NuclearAccident, plot);

    for (severity, duration) in [(1, 2), (2, 10), (3, 20)] {
        let mut game = sim.game.clone();
        let before = game.rng.clone();
        let longer_fallout = game.turn + 25;
        game.systems
            .environment
            .hazards
            .entry(center)
            .or_default()
            .fallout_until = longer_fallout;
        assert!(environment::disaster_eligible(
            &game,
            DisasterKind::NuclearAccident,
            plot
        ));
        environment::resolve_disaster(
            &sim.rules,
            &mut game,
            DisasterKind::NuclearAccident,
            plot,
            severity,
        );
        assert_eq!(game.rng, before);
        assert_eq!(
            game.systems.environment.events.last(),
            Some(&Event::Disaster {
                turn: game.turn,
                kind: DisasterKind::NuclearAccident,
                epicenter: plot,
                severity,
                affected: affected.clone(),
            }),
        );
        for &tile in &affected {
            let expected = if tile == center {
                longer_fallout
            } else {
                game.turn + duration
            };
            assert_eq!(
                game.systems.environment.hazards[&tile].fallout_until,
                expected
            );
            assert!(air::fallout_at(&game, tile));
        }
        assert!(!environment::disaster_eligible(
            &game,
            DisasterKind::NuclearAccident,
            plot
        ));
        let reactor = game.districts.get(reactor).unwrap();
        assert!(reactor.buildings.is_pillaged(NUCLEAR));
        let city = game.cities.get(city).unwrap();
        match severity {
            1 => {
                assert!(!reactor.pillaged);
                assert_eq!(city.population, 5);
                assert_eq!(city.outer_defense.damage, 0);
                assert_eq!(game.units.get(military).unwrap().hp, 100);
                assert!(game.units.contains(civilian));
            }
            2 => {
                assert!(reactor.buildings.is_pillaged("factory"));
                assert_eq!(city.population, 5);
                assert!(matches!(game.units.get(military).unwrap().hp, 100 | 70));
            }
            _ => {
                assert!(reactor.pillaged && reactor.buildings.is_pillaged("factory"));
                assert!(
                    game.board
                        .get(improvement_plot)
                        .unwrap()
                        .improvement
                        .as_ref()
                        .unwrap()
                        .pillaged
                );
                assert_eq!(city.population, 3);
                assert_eq!(city.outer_defense.damage, 60);
                assert_eq!(game.units.get(military).unwrap().hp, 35);
                assert!(!game.units.contains(civilian));
            }
        }
        let before_repeat = serde_json::to_value(&game).unwrap();
        environment::resolve_disaster(
            &sim.rules,
            &mut game,
            DisasterKind::NuclearAccident,
            plot,
            3,
        );
        assert_eq!(serde_json::to_value(&game).unwrap(), before_repeat);
    }
}

#[test]
fn age_trigger_and_recommission_follow_normal_cleanup_and_production_admission() {
    let (mut sim, actor, city, reactor, plot) = fixture();
    sim.game
        .districts
        .get_mut(reactor)
        .unwrap()
        .buildings
        .install(NUCLEAR.into());
    sim.game.systems.environment.reactor_age.insert(reactor, 9);
    sim.game.world.turn_limit = 21;
    let opening_rng = sim.game.rng.clone();
    environment::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert_eq!(sim.game.rng, opening_rng);
    assert_eq!(environment::reactor_age(&sim.game, city), Some(9));
    let credited = environment::effective_power(&sim.rules, &sim.game, city).supplied;
    assert!(credited > 0);
    assert_eq!(sim.game.players.get(actor).unwrap().resources["uranium"], 4);

    sim.game.turn += 1;
    environment::on_round(&sim.rules, &mut sim.game);
    assert_eq!(environment::reactor_age(&sim.game, city), Some(10));
    assert!(!air::fallout_at(&sim.game, plot));
    sim.game.turn += 1;
    let trigger_seed = (0..1_000)
        .find(|&seed| {
            let mut game = sim.game.clone();
            game.rng.gameplay = Rng::new(seed);
            environment::on_round(&sim.rules, &mut game);
            game.systems.environment.events.iter().any(|event| matches!(event,
            Event::Disaster { kind: DisasterKind::NuclearAccident, epicenter, severity: 1, .. }
                if *epicenter == plot
        ))
        })
        .unwrap();
    sim.game.rng.gameplay = Rng::new(trigger_seed);
    let mut expected_rng = sim.game.rng.clone();
    expected_rng.gameplay.below(200);
    environment::on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.rng, expected_rng);
    assert_eq!(environment::reactor_age(&sim.game, city), Some(11));
    assert_eq!(
        environment::effective_power(&sim.rules, &sim.game, city).supplied,
        credited
    );
    assert!(
        sim.game
            .districts
            .get(reactor)
            .unwrap()
            .buildings
            .is_pillaged(NUCLEAR)
    );
    environment::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert_eq!(
        environment::effective_power(&sim.rules, &sim.game, city).supplied,
        0
    );
    assert_eq!(sim.game.rng, expected_rng);
    assert_eq!(environment::reactor_age(&sim.game, city), Some(11));
    assert_eq!(sim.game.players.get(actor).unwrap().resources["uranium"], 4);
    let worker = add_unit(&mut sim, actor, "builder", plot);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let order = Production::Project(RECOMMISSION.into());
    let command = Command::SetProduction {
        city,
        production: order.clone(),
    };
    let dirty = sim.decision_frame().unwrap();
    assert_eq!(
        dirty
            .observation()
            .domains
            .environment
            .as_ref()
            .unwrap()
            .power[&city]
            .reactor_age,
        Some(11)
    );
    assert!(!dirty.action_space().contains(&command));
    assert!(
        sim.execute(actor, command)
            .unwrap_err()
            .to_string()
            .contains("no fallout")
    );

    let clean = Command::System(SystemCommand::Air(air::Command::CleanFallout {
        unit: worker,
    }));
    assert!(sim.decision().action_space.contains(&clean));
    sim.execute(actor, clean).unwrap();
    assert!(!air::fallout_at(&sim.game, plot));
    let district = sim.game.districts.get_mut(reactor).unwrap();
    district.buildings.set_pillaged("workshop", true);
    funded_order(&mut sim, actor, city, order);
    let district = sim.game.districts.get(reactor).unwrap();
    assert!(district.building_operational(NUCLEAR));
    assert!(district.buildings.is_pillaged("workshop"));
    assert_eq!(environment::reactor_age(&sim.game, city), Some(0));
    let restored_view = sim.decision_frame().unwrap();
    assert_eq!(
        restored_view
            .observation()
            .domains
            .environment
            .as_ref()
            .unwrap()
            .power[&city]
            .reactor_age,
        Some(0)
    );
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
    let rng = sim.game.rng.clone();
    environment::on_player_turn(&sim.rules, &mut sim.game, actor);
    environment::on_player_turn(&restored.rules, &mut restored.game, actor);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(environment::reactor_age(&sim.game, city), Some(0));
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn direct_construction_and_conversion_start_at_zero_and_ordinary_repairs_keep_age() {
    let (mut sim, actor, city, reactor, _) = fixture();
    assert_eq!(environment::reactor_age(&sim.game, city), None);
    funded_order(&mut sim, actor, city, Production::Building(NUCLEAR.into()));
    assert_eq!(environment::reactor_age(&sim.game, city), Some(0));

    sim.game.systems.environment.reactor_age.insert(reactor, 7);
    let district = sim.game.districts.get_mut(reactor).unwrap();
    district.pillaged = true;
    district.buildings.set_pillaged(NUCLEAR, true);
    assert!(!environment::project_allowed(&sim.game, city, RECOMMISSION));
    funded_order(
        &mut sim,
        actor,
        city,
        Production::Repair(RepairTarget::District(reactor)),
    );
    assert_eq!(environment::reactor_age(&sim.game, city), Some(8));
    assert!(
        sim.game
            .districts
            .get(reactor)
            .unwrap()
            .buildings
            .is_pillaged(NUCLEAR)
    );
    funded_order(
        &mut sim,
        actor,
        city,
        Production::Repair(RepairTarget::Building {
            district: reactor,
            building: NUCLEAR.into(),
        }),
    );
    assert_eq!(environment::reactor_age(&sim.game, city), Some(9));
    assert!(
        sim.game
            .districts
            .get(reactor)
            .unwrap()
            .building_operational(NUCLEAR)
    );

    funded_order(
        &mut sim,
        actor,
        city,
        Production::Project("convert_to_oil_power".into()),
    );
    assert_eq!(environment::reactor_age(&sim.game, city), None);
    assert!(
        !sim.game
            .systems
            .environment
            .reactor_age
            .contains_key(&reactor)
    );
    funded_order(
        &mut sim,
        actor,
        city,
        Production::Project("convert_to_nuclear_power".into()),
    );
    assert_eq!(environment::reactor_age(&sim.game, city), Some(0));
    let district = sim.game.districts.get(reactor).unwrap();
    assert!(district.building_operational(NUCLEAR));
    assert!(!district.buildings.is_installed("oil_power_plant"));
}
