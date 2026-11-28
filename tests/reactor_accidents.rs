use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::{ProjectKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use std::sync::Arc;

use c6_sim::{
    MovementPoints, Simulator, air,
    engine::Command,
    environment::{self, DisasterKind, Event},
    ids::*,
    model::{District, Improvement, PlayerKind, Production, Terrain, Unit},
    production, query,
    rng::Rng,
    rules::Ruleset,
    setup::{DisasterIntensity, GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};

const NUCLEAR: BuildingKind = BuildingKind::NuclearPowerPlant;
const RECOMMISSION: ProjectKind = ProjectKind::RecommissionNuclearReactor;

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
    crate::founding::found_first_city(&mut sim, actor);
    for (_, player) in sim
        .game
        .players
        .iter_mut()
        .filter(|(_, player)| player.kind == PlayerKind::Major)
    {
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.extend([
        TechnologyId::NuclearFission,
        TechnologyId::Electricity,
        TechnologyId::Steel,
    ]);
    player.resources.insert(ResourceKind::Uranium, 5);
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
    let kind = c6_sim::civilization::district_for(
        &sim.rules,
        sim.game.players.get(actor).unwrap(),
        DistrictKind::IndustrialZone,
    );
    let district = sim.game.districts.insert(District {
        kind,
        city,
        plot,
        buildings: [BuildingKind::Workshop, BuildingKind::Factory].into(),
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

fn add_unit(sim: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind,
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
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command)
    );
    sim.execute(actor, command).unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &order).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    sim.execute(actor, Command::EndTurn).unwrap();
    let next = sim.game.active_player;
    assert_ne!(actor, next);
    assert_eq!(sim.game.players.get(next).unwrap().kind, PlayerKind::Major);
    sim.execute(next, Command::EndTurn).unwrap();
    let free_cities = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.player_view().unwrap().player(), actor);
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
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    let city_state = sim.game.cities.get_mut(city).unwrap();
    city_state.population = 5;
    city_state.worked_plots.insert(improvement_plot);
    let military = add_unit(&mut sim, actor, UnitKind::Warrior, plot);
    let civilian = add_unit(&mut sim, actor, UnitKind::Builder, plot);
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
                river: None,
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
                assert!(reactor.buildings.is_pillaged(BuildingKind::Factory));
                assert_eq!(city.population, 5);
                assert!(matches!(game.units.get(military).unwrap().hp, 100 | 70));
            }
            _ => {
                assert!(reactor.pillaged && reactor.buildings.is_pillaged(BuildingKind::Factory));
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
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources[ResourceKind::Uranium],
        4
    );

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
    for _ in 0..3 {
        expected_rng.gameplay.below(100);
    }
    environment::on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.rng, expected_rng);
    assert_eq!(environment::reactor_age(&sim.game, city), Some(11));
    assert_eq!(
        sim.game.systems.environment.events.last(),
        Some(&Event::Disaster {
            turn: sim.game.turn,
            kind: DisasterKind::NuclearAccident,
            epicenter: plot,
            severity: 1,
            affected: vec![plot],
            river: None,
        }),
    );
    assert!(air::fallout_at(&sim.game, plot));
    assert!(
        sim.game
            .board
            .neighbors(plot)
            .into_iter()
            .all(|neighbor| !air::fallout_at(&sim.game, neighbor))
    );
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
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources[ResourceKind::Uranium],
        4
    );
    let worker = add_unit(&mut sim, actor, UnitKind::Builder, plot);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let order = Production::Project(RECOMMISSION);
    let command = Command::SetProduction {
        city,
        production: order.clone(),
    };
    let dirty = sim.player_view().unwrap();
    assert!(!dirty.allows(&command).unwrap());
    assert!(!dirty.action_space().unwrap().contains(&command));
    assert!(
        sim.execute(actor, command)
            .unwrap_err()
            .to_string()
            .contains("no fallout")
    );

    let clean = Command::System(SystemCommand::Air(air::Command::CleanFallout {
        unit: worker,
    }));
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&clean)
    );
    sim.execute(actor, clean).unwrap();
    assert!(!air::fallout_at(&sim.game, plot));
    let district = sim.game.districts.get_mut(reactor).unwrap();
    district
        .buildings
        .set_pillaged(BuildingKind::Workshop, true);
    funded_order(&mut sim, actor, city, order);
    let district = sim.game.districts.get(reactor).unwrap();
    assert!(district.building_operational(NUCLEAR));
    assert!(district.buildings.is_pillaged(BuildingKind::Workshop));
    assert_eq!(environment::reactor_age(&sim.game, city), Some(0));
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
    assert_eq!(
        environment::power_breakdown(&restored.rules, &restored.game, city).reactor_age,
        Some(0)
    );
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
