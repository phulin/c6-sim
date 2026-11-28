use c6_sim::model::CivilizationKind;
use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::membership::TechnologyId;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

use std::{collections::BTreeSet, sync::Arc};

use c6_sim::{
    Command, MovementPoints, RouteTier, Simulator,
    action_space::ActionFamily,
    engine,
    environment::{Event, HistoricMoment},
    hex::{Board, Hex},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, District, Game, Plot, Terrain, Unit, VictoryConditions, VictoryKind},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{self, EngineerWork},
    visibility::refresh_visibility,
};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);

fn fixture(wrap_x: bool) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 18,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = Board::new(
        18,
        12,
        wrap_x,
        Plot {
            terrain: Terrain::Grassland,
            ..Plot::default()
        },
    );
    game.systems.geography = Default::default();
    game.units = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.known_cliff_edges.clear();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        player.leader = Some(LeaderKind::Trajan);
        player
            .technologies
            .extend([TechnologyId::SteamPower, TechnologyId::Chemistry]);
        player.resources.insert(ResourceKind::Iron, 10);
        player.resources.insert(ResourceKind::Coal, 10);
    }
    let mut sim = Simulator { rules, game };
    for actor in [B, A] {
        sim.game.active_player = actor;
        configuration_fixture::repair(&mut sim, actor);
    }
    sim
}

fn plot(game: &Game, q: i32, r: i32) -> PlotId {
    game.board.id_at(Hex { q, r }).unwrap()
}

fn city(game: &mut Game, owner: PlayerId, q: i32, r: i32) -> CityId {
    let plot = plot(game, q, r);
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 1,
        hp: 200,
        loyalty: 100,
        territory: BTreeSet::from([plot]),
        ..Default::default()
    });
    let district = game.districts.insert(District {
        kind: DistrictKind::CityCenter,
        city,
        plot,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(city);
    player.capital.get_or_insert(city);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.city = Some(city);
    tile.district = Some(district);
    city
}

fn unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        charges: 1,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn tactics_command(command: tactics::Command) -> Command {
    Command::System(SystemCommand::Tactics(command))
}

fn work(unit: UnitId, work: EngineerWork) -> Command {
    tactics_command(tactics::Command::Engineer { unit, work })
}

fn build_rail(sim: &mut Simulator, actor: PlayerId, q: i32, r: i32) -> UnitId {
    let plot = plot(&sim.game, q, r);
    let engineer = unit(&mut sim.game, actor, UnitKind::MilitaryEngineer, plot);
    sim.game.active_player = actor;
    sim.execute(actor, work(engineer, EngineerWork::Railroad))
        .unwrap();
    engineer
}

fn place_track(game: &mut Game, q: i32, r: i32) -> &mut Plot {
    let plot = plot(game, q, r);
    let tile = game.board.get_mut(plot).unwrap();
    tile.road = RouteTier::Railroad;
    tile
}

fn moments(game: &Game, actor: PlayerId) -> Vec<(HistoricMoment, i32)> {
    game.systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            Event::HistoricMoment {
                player,
                moment,
                points,
            } if *player == actor
                && matches!(
                    moment,
                    HistoricMoment::RailroadConnected { .. }
                        | HistoricMoment::MountainTunnel { .. }
                ) =>
            {
                Some((moment.clone(), *points))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_city_center_is_a_station_but_requires_track_to_bridge_two_lines() {
    let mut sim = fixture(false);
    sim.game.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Domination),
    );
    let west = city(&mut sim.game, A, 1, 4);
    city(&mut sim.game, B, 12, 8);
    let center = city(&mut sim.game, B, 5, 4);
    city(&mut sim.game, A, 9, 4);
    for q in [2, 3, 4, 6, 8] {
        place_track(&mut sim.game, q, 4);
    }
    build_rail(&mut sim, A, 7, 4);
    assert!(moments(&sim.game, A).is_empty());

    engine::transfer_city(&sim.rules, &mut sim.game, center, A).unwrap();
    assert!(moments(&sim.game, A).is_empty());
    build_rail(&mut sim, A, 3, 3);
    assert!(moments(&sim.game, A).is_empty());
    build_rail(&mut sim, A, 5, 4);
    assert_eq!(
        moments(&sim.game, A),
        [(HistoricMoment::RailroadConnected { city: west }, 3)]
    );
}

#[test]
fn a_parallel_line_does_not_recreate_a_pair_that_was_already_connected() {
    let mut sim = fixture(false);
    city(&mut sim.game, A, 1, 4);
    city(&mut sim.game, A, 6, 4);
    for q in 2..=6 {
        place_track(&mut sim.game, q, 3);
    }
    for q in [1, 2, 4, 5] {
        place_track(&mut sim.game, q, 5);
    }
    let q = 3;
    let r = 5;
    let tile = plot(&sim.game, q, r);
    let engineer = build_rail(&mut sim, A, q, r);
    assert!(moments(&sim.game, A).is_empty());

    sim.game.units.get_mut(engineer).unwrap().movement = MovementPoints::from_whole(2);
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(A, work(engineer, EngineerWork::Railroad))
            .is_err()
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert_eq!(sim.game.board.get(tile).unwrap().road, RouteTier::Railroad);
}

fn route_orders(sim: &Simulator, engineer: UnitId) -> Vec<EngineerWork> {
    sim.player_view()
        .unwrap()
        .tactical_options(engineer)
        .into_iter()
        .filter_map(|family| match family.choices {
            ActionFamily::Tactics(orders) => Some(orders),
            _ => None,
        })
        .flatten()
        .filter_map(|order| match order {
            tactics::Command::Engineer {
                work: work @ (EngineerWork::Road | EngineerWork::Railroad),
                ..
            } => Some(work),
            _ => None,
        })
        .collect()
}

#[test]
fn steam_power_replaces_the_military_engineers_road_order() {
    let mut sim = fixture(false);
    let tile = plot(&sim.game, 5, 4);
    let engineer = unit(&mut sim.game, A, UnitKind::MilitaryEngineer, tile);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(route_orders(&sim, engineer), [EngineerWork::Railroad]);
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(A, work(engineer, EngineerWork::Road)).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.execute(A, work(engineer, EngineerWork::Railroad))
        .unwrap();
    assert_eq!(
        sim.game.board.get(tile).unwrap().operational_route(),
        RouteTier::Railroad
    );
    assert_eq!(
        sim.game
            .players
            .get(A)
            .unwrap()
            .available_resource(ResourceKind::Iron),
        9
    );
}
