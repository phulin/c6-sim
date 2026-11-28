use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

use std::{collections::BTreeSet, sync::Arc};

use c6_sim::{
    Command, MovementPoints, RouteTier, Simulator,
    action_space::ActionFamily,
    civilization::actions,
    engine,
    environment::{Event, HistoricMoment},
    hex::{Board, Hex},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{
        City, District, Era, Game, Improvement, Plot, StandingOrder, Terrain, Unit,
        VictoryConditions, VictoryKind,
    },
    rules::Ruleset,
    setup::{GameConfig, StartEra, new_game},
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
        player.civilization = "rome".into();
        player.leader = "trajan".into();
        player
            .technologies
            .extend(["steam_power".into(), "chemistry".into()]);
        player.resources.insert("iron".into(), 10);
        player.resources.insert("coal".into(), 10);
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

fn unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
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
    let engineer = unit(&mut sim.game, actor, "military_engineer", plot);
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
fn first_mountain_tunnel_awards_world_and_personal_points_after_a_late_start() {
    let mut sim = fixture(false);
    sim.game.world.start_era = StartEra::Information;
    sim.game.world.era = Era::Information;
    let a = sim.game.players.get_mut(A).unwrap();
    a.civilization = "inca".into();
    a.leader = "pachacuti".into();
    a.civics.insert("foreign_trade".into());
    configuration_fixture::repair(&mut sim, A);
    let first_portal = plot(&sim.game, 3, 3);
    sim.game.board.get_mut(first_portal).unwrap().terrain = Terrain::Mountain;
    let builder_site = plot(&sim.game, 2, 3);
    let builder = unit(&mut sim.game, A, "builder", builder_site);
    sim.execute(
        A,
        Command::System(SystemCommand::Civilization(
            actions::Command::CreateInfrastructure {
                unit: builder,
                kind: "qhapaq_nan".into(),
                plot: first_portal,
            },
        )),
    )
    .unwrap();
    assert!(moments(&sim.game, A).is_empty());
    assert!(
        sim.game
            .systems
            .environment
            .events
            .iter()
            .any(|event| matches!(
                event,
                Event::HistoricMoment {
                    player: A,
                    moment: HistoricMoment::UniqueInfrastructure { key },
                    ..
                } if key == "qhapaq_nan"
            ))
    );

    for (actor, row) in [(A, 4), (A, 6), (B, 8)] {
        let site = plot(&sim.game, 2, row);
        let target = plot(&sim.game, 3, row);
        sim.game.board.get_mut(target).unwrap().terrain = Terrain::Mountain;
        let engineer = unit(&mut sim.game, actor, "military_engineer", site);
        let order = work(engineer, EngineerWork::MountainTunnel { plot: target });
        sim.game.active_player = actor;
        configuration_fixture::repair(&mut sim, actor);
        let before = sim.snapshot_json().unwrap();
        assert!(sim.execute(actor, order.clone()).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);

        sim.game.board.get_mut(target).unwrap().owner = Some(actor);
        let rng = sim.game.rng.clone();
        sim.execute(actor, order).unwrap();
        assert!(!sim.game.units.contains(engineer));
        assert_eq!(sim.game.rng, rng);
    }
    assert_eq!(
        moments(&sim.game, A),
        [(
            HistoricMoment::MountainTunnel {
                plot: plot(&sim.game, 3, 4)
            },
            3
        )]
    );
    assert_eq!(
        moments(&sim.game, B),
        [(
            HistoricMoment::MountainTunnel {
                plot: plot(&sim.game, 3, 8)
            },
            2
        )]
    );
}

#[test]
fn railroad_wrap_uses_contiguous_operational_track_and_preserves_construction_cost() {
    let mut sim = fixture(true);
    let first = city(&mut sim.game, A, 1, 4);
    city(&mut sim.game, A, -4, 4);
    place_track(&mut sim.game, 0, 4);
    let near_seam = place_track(&mut sim.game, -2, 4);
    near_seam.road = RouteTier::Modern;
    near_seam.route_pillaged = true;
    let rng = sim.game.rng.clone();
    let carbon = sim.game.world.co2;
    let new_route = plot(&sim.game, -1, 4);
    let roadless = sim.game.board.get_mut(new_route).unwrap();
    assert_eq!(roadless.road, RouteTier::None);
    roadless.route_pillaged = true; // Legacy saves could mark roadless plots.
    build_rail(&mut sim, A, -1, 4);
    assert_eq!(
        sim.game.board.get(new_route).unwrap().operational_route(),
        RouteTier::Railroad
    );
    assert!(moments(&sim.game, A).is_empty());
    let wrapped_track = build_rail(&mut sim, A, -2, 4);
    assert!(moments(&sim.game, A).is_empty());

    let tile = plot(&sim.game, -2, 4);
    assert_eq!(
        sim.game.board.get(tile).unwrap().operational_route(),
        RouteTier::Railroad
    );
    build_rail(&mut sim, A, -1, 5);
    assert!(moments(&sim.game, A).is_empty());

    // The only new pair on this construction reaches across the seam.
    sim.game.board.get_mut(tile).unwrap().route_pillaged = true;
    place_track(&mut sim.game, -3, 4);
    place_track(&mut sim.game, -2, 3);
    let score = sim.game.players.get(A).unwrap().era_score;
    let engineer = build_rail(&mut sim, A, -1, 3);
    assert_eq!(
        moments(&sim.game, A),
        [(HistoricMoment::RailroadConnected { city: first }, 3)]
    );
    let player = sim.game.players.get(A).unwrap();
    assert_eq!(player.era_score, score + 3);
    assert_eq!(player.resources["iron"], 6);
    assert_eq!(player.resources["coal"], 6);
    assert_eq!(sim.game.world.co2, carbon + 4 * 3_280);
    assert_eq!(sim.game.rng, rng);
    let unit = sim.game.units.get(engineer).unwrap();
    assert_eq!(unit.charges, 1);
    assert_eq!(unit.movement, MovementPoints::ZERO);
    assert_eq!(sim.game.units.get(wrapped_track).unwrap().charges, 1);

    let b = city(&mut sim.game, B, 1, 8);
    city(&mut sim.game, B, 5, 8);
    place_track(&mut sim.game, 2, 8);
    place_track(&mut sim.game, 4, 8);
    build_rail(&mut sim, B, 3, 8);
    assert_eq!(
        moments(&sim.game, B),
        [(HistoricMoment::RailroadConnected { city: b }, 2)]
    );

    sim.game = serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap();
    city(&mut sim.game, A, 5, 4);
    place_track(&mut sim.game, 2, 4);
    place_track(&mut sim.game, 4, 4);
    build_rail(&mut sim, A, 3, 4);
    assert_eq!(
        moments(&sim.game, A),
        [(HistoricMoment::RailroadConnected { city: first }, 3)]
    );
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
fn stock_build_route_selects_railroad_before_testing_affordability() {
    let mut sim = fixture(false);
    let tile = plot(&sim.game, 5, 4);
    let engineer = unit(&mut sim.game, A, "military_engineer", tile);
    sim.game.board.get_mut(tile).unwrap().owner = Some(B);
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .reserved_resources
        .insert("iron".into(), 10);
    let road = work(engineer, EngineerWork::Road);
    let railroad = work(engineer, EngineerWork::Railroad);
    let before = sim.snapshot_json().unwrap();
    assert!(route_orders(&sim, engineer).is_empty());
    for command in [&road, &railroad] {
        assert!(!sim.player_view().unwrap().allows(command).unwrap());
        assert!(sim.execute(A, command.clone()).is_err());
    }
    assert_eq!(sim.snapshot_json().unwrap(), before);

    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .reserved_resources
        .insert("iron".into(), 9);
    assert_eq!(route_orders(&sim, engineer), [EngineerWork::Railroad]);
    assert!(!sim.player_view().unwrap().allows(&road).unwrap());
    assert!(sim.player_view().unwrap().allows(&railroad).unwrap());
    assert!(sim.validate(A, &road).is_err());
    sim.game.units.get_mut(engineer).unwrap().movement = MovementPoints::ZERO;
    assert!(route_orders(&sim, engineer).is_empty());
    sim.execute(A, railroad.clone()).unwrap();
    let player = sim.game.players.get(A).unwrap();
    assert_eq!(player.available_resource("iron"), 0);
    assert_eq!(player.available_resource("coal"), 9);
    assert_eq!(sim.game.world.co2, 3280);
    let unit = sim.game.units.get_mut(engineer).unwrap();
    assert_eq!(unit.charges, 1);
    assert_eq!(unit.movement, MovementPoints::ZERO);
    assert_eq!(unit.standing_order, StandingOrder::Hold);

    unit.movement = MovementPoints::ONE;
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .reserved_resources
        .remove("iron");
    sim.game.board.get_mut(tile).unwrap().route_pillaged = true;
    refresh_visibility(&sim.rules, &mut sim.game);
    assert!(route_orders(&sim, engineer).is_empty());
    assert!(sim.execute(A, railroad).is_err());
    assert!(sim.game.board.get(tile).unwrap().route_pillaged);
}

#[test]
fn stock_road_uses_the_engineers_era_and_the_visible_tile_owners_satrapies() {
    let mut sim = fixture(false);
    let tile = plot(&sim.game, 5, 4);
    let engineer = unit(&mut sim.game, A, "military_engineer", tile);
    let escort = unit(&mut sim.game, A, "warrior", tile);
    sim.execute(
        A,
        tactics_command(tactics::Command::LinkEscort {
            military: escort,
            civilian: engineer,
        }),
    )
    .unwrap();
    sim.game.board.get_mut(tile).unwrap().owner = Some(B);
    let player = sim.game.players.get_mut(A).unwrap();
    player.era = Era::Renaissance;
    player.technologies.remove("steam_power");
    let player = sim.game.players.get_mut(B).unwrap();
    player.era = Era::Modern;
    player.civilization = "persia".into();
    player.leader = "cyrus".into();
    let site = sim.game.board.get_mut(tile).unwrap();
    site.road = RouteTier::Classical;
    site.route_pillaged = true;
    refresh_visibility(&sim.rules, &mut sim.game);
    let player = sim.game.players.get_mut(A).unwrap();
    player.met.remove(&B);
    player.visible.remove(&tile);
    let road = work(engineer, EngineerWork::Road);
    assert!(route_orders(&sim, engineer).is_empty());
    assert!(sim.validate(A, &road).is_ok());

    sim.game.players.get_mut(A).unwrap().visible.insert(tile);
    assert_eq!(route_orders(&sim, engineer), [EngineerWork::Road]);
    let view = sim.player_view().unwrap();
    assert!(view.known_player(B).is_none());
    assert!(view.allows(&road).unwrap());
    let state = sim.game.units.get_mut(engineer).unwrap();
    state.movement = MovementPoints::ZERO;
    let queued_move = StandingOrder::MoveTo {
        destination: plot(&sim.game, 6, 4),
        allow_attack: false,
    };
    let escort_state = sim.game.units.get_mut(escort).unwrap();
    escort_state.standing_order = queued_move;
    let escort_movement = escort_state.movement;
    assert!(route_orders(&sim, engineer).is_empty());
    assert!(!sim.player_view().unwrap().allows(&road).unwrap());
    sim.execute(A, road).unwrap();
    assert_eq!(
        sim.game.board.get(tile).unwrap().operational_route(),
        RouteTier::Industrial
    );
    assert!(!sim.game.units.contains(engineer));
    assert!(!sim.game.players.get(A).unwrap().units.contains(&engineer));
    let escort_state = sim.game.units.get(escort).unwrap();
    assert_eq!(escort_state.movement, escort_movement);
    assert_eq!(escort_state.standing_order, queued_move);
    assert!(tactics::escort(&sim.game, escort).is_none());
    let units = serde_json::to_value(&sim.game.units).unwrap();
    let held = &units["owner_rosters"]["0"]["slots"][0];
    assert_eq!(held["id"], serde_json::json!(engineer));
    assert_eq!(held["unit"]["kind"], "military_engineer");
    assert_eq!(held["unit"]["charges"], 0);
}

#[test]
fn stock_railroad_on_a_mountain_tunnel_preserves_its_escorts_raw_movement() {
    let mut sim = fixture(false);
    let tile = plot(&sim.game, 5, 4);
    let engineer = unit(&mut sim.game, A, "military_engineer", tile);
    let escort = unit(&mut sim.game, A, "warrior", tile);
    let site = sim.game.board.get_mut(tile).unwrap();
    site.terrain = Terrain::Mountain;
    site.improvement = Some(Improvement {
        kind: "mountain_tunnel".into(),
        pillaged: false,
    });
    sim.execute(
        A,
        tactics_command(tactics::Command::LinkEscort {
            military: escort,
            civilian: engineer,
        }),
    )
    .unwrap();
    sim.game.units.get_mut(engineer).unwrap().fortified_turns = 1;
    let escort_movement = sim.game.units.get(escort).unwrap().movement;
    assert!(!escort_movement.is_empty());
    refresh_visibility(&sim.rules, &mut sim.game);

    let railroad = work(engineer, EngineerWork::Railroad);
    assert_eq!(route_orders(&sim, engineer), [EngineerWork::Railroad]);
    sim.execute(A, railroad).unwrap();
    assert_eq!(
        sim.game.board.get(tile).unwrap().operational_route(),
        RouteTier::Railroad
    );
    assert_eq!(
        sim.game.units.get(escort).unwrap().movement,
        escort_movement
    );
    assert_eq!(
        tactics::reciprocal_escort(&sim.rules, &sim.game, engineer),
        Some(escort)
    );
    let engineer = sim.game.units.get(engineer).unwrap();
    assert_eq!(engineer.movement, MovementPoints::ZERO);
    assert_eq!(engineer.standing_order, StandingOrder::None);
    assert_eq!(engineer.fortified_turns, 1);
}

#[test]
fn authored_engineers_can_choose_road_or_railroad_after_steam_power() {
    let mut sim = fixture(false);
    Arc::make_mut(&mut sim.rules).id = "authored-engineer-routes".into();
    let tile = plot(&sim.game, 5, 4);
    let engineer = unit(&mut sim.game, A, "military_engineer", tile);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        route_orders(&sim, engineer),
        [EngineerWork::Road, EngineerWork::Railroad]
    );
    let era = sim.game.players.get(A).unwrap().era;
    sim.execute(A, work(engineer, EngineerWork::Road)).unwrap();
    assert_eq!(
        sim.game.board.get(tile).unwrap().road,
        RouteTier::for_era(era)
    );
    assert_eq!(
        sim.game.players.get(A).unwrap().available_resource("iron"),
        10
    );
    assert!(!sim.game.units.contains(engineer));
    let units = serde_json::to_value(&sim.game.units).unwrap();
    assert!(units["owner_rosters"]["0"]["slots"][0].is_null());
}
