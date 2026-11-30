use c6_sim::model::ImprovementKind;
use c6_sim::model::UnitKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use c6_sim::{
    Command, MovementPoints as Mp, RouteTier, Simulator,
    content::stock_ruleset,
    engine::MovementResult,
    ids::{PlayerId, PlotId, UnitId},
    model::{City, District, Improvement, Production, Terrain, Unit, WonderLayout},
    query,
    setup::{GameConfig, new_game},
    tactics, visibility,
};
const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
fn fixture() -> (Simulator, UnitId, PlotId, PlotId, Vec<PlotId>) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for plot in &mut game.board.plots {
        *plot = Default::default();
    }
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    game.players.get_mut(ACTOR).unwrap().met.insert(RIVAL);
    game.players.get_mut(RIVAL).unwrap().met.insert(ACTOR);
    let width = game.board.width;
    let from = PlotId(width * 2 + 2);
    let to = PlotId(width * 2 + 7);
    let mountains = (3..7)
        .map(|col| PlotId(width * 2 + col))
        .collect::<Vec<_>>();
    for &id in &mountains {
        game.board.get_mut(id).unwrap().terrain = Terrain::Mountain;
    }
    for (id, kind) in [
        (mountains[0], ImprovementKind::MountainTunnel),
        (mountains[3], ImprovementKind::QhapaqNan),
    ] {
        let plot = game.board.get_mut(id).unwrap();
        plot.owner = Some(RIVAL);
        plot.improvement = Some(Improvement {
            kind,
            pillaged: false,
        });
    }
    let id = game.units.insert(Unit {
        owner: ACTOR,
        kind: UnitKind::Warrior,
        plot: from,
        hp: 100,
        movement: Mp::from_whole(4),
        movement_start: Some(Mp::from_whole(4)),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(ACTOR).unwrap().units.push(id);
    let mut sim = Simulator::new(rules.into(), game).unwrap();
    know(&mut sim);
    (sim, id, from, to, mountains)
}
fn know(sim: &mut Simulator) {
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let plots: Vec<_> = sim
        .game
        .board
        .ids()
        .map(|id| (id, sim.game.board.get(id).unwrap().clone()))
        .collect();
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.visible.extend(plots.iter().map(|(id, _)| *id));
    player.discovered.extend(plots.iter().map(|(id, _)| *id));
    player.known_plots.extend(plots);
}
fn command(unit: UnitId, to: PlotId) -> Command {
    Command::MoveUnit { unit, to }
}
fn offered(sim: &Simulator, unit: UnitId, to: PlotId) -> bool {
    sim.player_view()
        .unwrap()
        .allows(&command(unit, to))
        .unwrap()
}

fn build_stock_tunnels(sim: &mut Simulator, from: PlotId, to: PlotId, mountains: &[PlotId]) {
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert(TechnologyId::Chemistry);
    for source in [mountains[3], mountains[0]] {
        let plot = sim.game.board.get_mut(source).unwrap();
        plot.improvement = None;
        plot.owner = Some(ACTOR);
    }
    for (source, position) in [(mountains[3], to), (mountains[0], from)] {
        let engineer = sim.game.units.insert(Unit {
            owner: ACTOR,
            kind: UnitKind::MilitaryEngineer,
            plot: position,
            hp: 100,
            charges: 2,
            movement: Mp::from_whole(2),
            ..Default::default()
        });
        sim.game
            .players
            .get_mut(ACTOR)
            .unwrap()
            .units
            .push(engineer);
        know(sim);
        sim.execute(
            ACTOR,
            Command::System(c6_sim::systems::SystemCommand::Tactics(
                tactics::Command::Engineer {
                    unit: engineer,
                    work: tactics::EngineerWork::MountainTunnel { plot: source },
                },
            )),
        )
        .unwrap();
    }
}

#[test]
fn engineer_built_tunnels_connect_player_view_checked_steps_and_move_to() {
    let (mut sim, unit, from, to, mountains) = fixture();
    build_stock_tunnels(&mut sim, from, to, &mountains);
    assert!(offered(&sim, unit, to));
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(unit, to),
        Some(vec![to])
    );
    assert_eq!(
        query::movement_cost(&sim.rules, &sim.game, unit, to).unwrap(),
        Mp::from_whole(2)
    );
    assert_eq!(
        sim.execute(ACTOR, command(unit, to))
            .unwrap()
            .movement
            .unwrap()
            .result,
        MovementResult::Moved { to }
    );
}

#[test]
fn machu_picchu_replaces_a_tunnel_source() {
    let (mut sim, unit, from, to, mountains) = fixture();
    build_stock_tunnels(&mut sim, from, to, &mountains);
    let source = mountains[0];
    let city = sim.game.cities.insert(City {
        owner: ACTOR,
        founder: ACTOR,
        plot: from,
        population: 1,
        hp: 200,
        territory: [from, source].into(),
        ..Default::default()
    });
    let center = sim.game.districts.insert(District {
        city,
        plot: from,
        kind: DistrictKind::CityCenter,
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(center);
    let tile = sim.game.board.get_mut(from).unwrap();
    tile.city = Some(city);
    tile.district = Some(center);
    tile.owner = Some(ACTOR);
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.cities.push(city);
    player.capital = Some(city);
    player.technologies.insert(TechnologyId::Engineering);
    assert!(offered(&sim, unit, to));

    sim.execute(
        ACTOR,
        Command::SetProduction {
            city,
            production: Production::Wonder {
                kind: WonderKind::MachuPicchu,
                plot: source,
                layout: WonderLayout::SinglePlot,
            },
        },
    )
    .unwrap();
    assert!(sim.game.board.get(source).unwrap().improvement.is_none());
    assert!(!offered(&sim, unit, to));
    assert!(query::movement_cost(&sim.rules, &sim.game, unit, to).is_err());
}
fn reject_unchanged(sim: &mut Simulator, id: UnitId, to: PlotId) {
    let before = sim.snapshot_json().unwrap();
    assert!(sim.validate(ACTOR, &command(id, to)).is_err());
    assert!(sim.execute(ACTOR, command(id, to)).is_err());
    assert_eq!(before, sim.snapshot_json().unwrap());
}
#[test]
fn shared_mixed_portals_cross_bare_mountain_chain_for_flat_two_points() {
    let (mut sim, id, from, to, mountains) = fixture();
    // A legacy road-damage mark on a roadless portal leaves the tunnel intact.
    sim.game.board.get_mut(mountains[0]).unwrap().route_pillaged = true;
    let exit = sim.game.board.get_mut(to).unwrap();
    exit.hills = true;
    exit.feature = Some(c6_sim::model::Feature::Woods);
    exit.road = RouteTier::Railroad;
    sim.game.board.get_mut(from).unwrap().road = RouteTier::Railroad;
    know(&mut sim);
    assert!(offered(&sim, id, to));
    let view = sim.player_view().unwrap();
    let destinations = view.move_unit_destinations(id);
    let exit = destinations.iter().position(|&plot| plot == to).unwrap();
    assert!(
        destinations[..exit]
            .iter()
            .any(|&plot| sim.game.board.distance(from, plot) == Some(1))
    );
    assert!(
        destinations[exit..]
            .iter()
            .all(|&plot| sim.game.board.distance(from, plot) != Some(1))
    );
    assert_eq!(view.move_unit_remaining(id, to), Some(Mp::from_whole(2)));
    assert_eq!(
        query::movement_cost(&sim.rules, &sim.game, id, to).unwrap(),
        Mp::from_whole(2)
    );
    let rng = sim.game.rng.clone();
    let outcome = sim
        .execute(ACTOR, command(id, to))
        .unwrap()
        .movement
        .unwrap();
    assert_eq!(outcome.result, MovementResult::Moved { to });
    assert_eq!(outcome.remaining, Some(Mp::from_whole(2)));
    assert_eq!(sim.game.rng, rng);
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(offered(&restored, id, from));
    restored.execute(ACTOR, command(id, from)).unwrap();
    assert_eq!(restored.game.units.get(id).unwrap().movement, Mp::ZERO);
}
#[test]
fn no_mountain_stops_water_exits_disconnected_or_pillaged_portals() {
    for variant in 0..5 {
        let (mut sim, id, _, to, mountains) = fixture();
        let target = match variant {
            0 => mountains[3],
            1 => {
                sim.game.board.get_mut(to).unwrap().terrain = Terrain::Coast;
                to
            }
            2 => {
                sim.game.board.get_mut(mountains[1]).unwrap().terrain = Terrain::Grassland;
                to
            }
            3 => {
                sim.game
                    .board
                    .get_mut(mountains[3])
                    .unwrap()
                    .improvement
                    .as_mut()
                    .unwrap()
                    .pillaged = true;
                to
            }
            _ => {
                sim.game.board.get_mut(mountains[3]).unwrap().improvement = None;
                to
            }
        };
        know(&mut sim);
        assert!(!offered(&sim, id, target));
        reject_unchanged(&mut sim, id, target);
    }
}
#[test]
fn exit_borders_and_occupancy_apply_but_portal_ownership_does_not() {
    let (mut sim, id, _, to, _) = fixture();
    sim.game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .civics
        .insert(CivicId::EarlyEmpire);
    sim.game.board.get_mut(to).unwrap().owner = Some(RIVAL);
    know(&mut sim);
    assert!(!offered(&sim, id, to));
    reject_unchanged(&mut sim, id, to);
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    know(&mut sim);
    assert!(offered(&sim, id, to));
    let blocker = sim.game.units.insert(Unit {
        owner: ACTOR,
        kind: UnitKind::Warrior,
        plot: to,
        hp: 100,
        ..Default::default()
    });
    sim.game.players.get_mut(ACTOR).unwrap().units.push(blocker);
    know(&mut sim);
    assert!(!offered(&sim, id, to));
    reject_unchanged(&mut sim, id, to);
}
#[test]
fn two_points_are_required_even_at_full_allowance_and_for_every_escort() {
    let (mut sim, soldier, from, to, _) = fixture();
    let civilian = sim.game.units.insert(Unit {
        owner: ACTOR,
        kind: UnitKind::Builder,
        plot: from,
        hp: 100,
        movement: Mp::from_whole(4),
        movement_start: Some(Mp::from_whole(4)),
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .units
        .push(civilian);
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        tactics::Command::LinkEscort {
            military: soldier,
            civilian,
        },
    );
    sim.game.units.get_mut(civilian).unwrap().movement = Mp::ONE;
    sim.game.units.get_mut(civilian).unwrap().movement_start = Some(Mp::ONE);
    know(&mut sim);
    assert!(!offered(&sim, soldier, to));
    reject_unchanged(&mut sim, soldier, to);
    sim.game.units.get_mut(civilian).unwrap().movement = Mp::from_whole(2);
    know(&mut sim);
    assert!(offered(&sim, civilian, to));
    sim.execute(ACTOR, command(civilian, to)).unwrap();
    assert_eq!(sim.game.units.get(soldier).unwrap().plot, to);
    assert_eq!(
        sim.game.units.get(soldier).unwrap().movement,
        Mp::from_whole(2)
    );
    assert_eq!(sim.game.units.get(civilian).unwrap().movement, Mp::ZERO);
}
#[test]
fn stale_hidden_portal_does_not_change_observed_choices_or_validation() {
    let (mut clear, id, from, to, mountains) = fixture();
    for plot in mountains.iter().copied().chain([to]) {
        clear
            .game
            .players
            .get_mut(ACTOR)
            .unwrap()
            .visible
            .remove(&plot);
    }
    let mut broken = Simulator::new(clear.rules.clone(), clear.game.clone()).unwrap();
    broken.game.board.get_mut(mountains[3]).unwrap().improvement = None;
    let clear_view = clear.player_view().unwrap();
    let broken_view = broken.player_view().unwrap();
    assert!(!broken_view.is_visible(mountains[3]));
    assert_eq!(
        clear_view.known_plot(mountains[3]),
        broken_view.known_plot(mountains[3])
    );
    assert_eq!(
        clear_view.move_unit_destinations(id),
        broken_view.move_unit_destinations(id)
    );
    assert_eq!(clear_view.plan_move_to(id, to), Some(vec![to]));
    assert_eq!(broken_view.plan_move_to(id, to), Some(vec![to]));
    for sim in [&mut clear, &mut broken] {
        assert!(offered(sim, id, to));
        let before = sim.snapshot_json().unwrap();
        sim.validate(ACTOR, &command(id, to)).unwrap();
        assert_eq!(before, sim.snapshot_json().unwrap());
    }
    let rng = clear.game.rng.clone();
    assert_eq!(
        clear
            .execute(ACTOR, command(id, to))
            .unwrap()
            .movement
            .unwrap()
            .result,
        MovementResult::Moved { to }
    );
    assert_eq!(
        broken
            .execute(ACTOR, command(id, to))
            .unwrap()
            .movement
            .unwrap()
            .result,
        MovementResult::Stopped
    );
    assert_eq!(broken.game.units.get(id).unwrap().plot, from);
    assert_eq!(
        broken.game.units.get(id).unwrap().movement,
        Mp::from_whole(4)
    );
    assert_eq!(clear.game.rng, rng);
    assert_eq!(broken.game.rng, rng);
}
#[test]
fn unknown_portals_are_not_exposed_and_sea_units_cannot_jump() {
    let (mut sim, id, _, to, mountains) = fixture();
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .remove(&mountains[3]);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .known_plots
        .remove(&mountains[3]);
    assert!(!offered(&sim, id, to));
    reject_unchanged(&mut sim, id, to);
    sim.game.units.get_mut(id).unwrap().kind = UnitKind::Galley;
    know(&mut sim);
    assert!(!offered(&sim, id, to));
    reject_unchanged(&mut sim, id, to);
}

#[test]
fn either_portal_type_crosses_a_single_mountain_and_preserves_cheap_roads() {
    for kind in [ImprovementKind::MountainTunnel, ImprovementKind::QhapaqNan] {
        let (mut sim, id, from, _, mountains) = fixture();
        for &mountain in &mountains[1..] {
            *sim.game.board.get_mut(mountain).unwrap() = Default::default();
        }
        sim.game
            .board
            .get_mut(mountains[0])
            .unwrap()
            .improvement
            .as_mut()
            .unwrap()
            .kind = kind;
        let to = mountains[1];
        know(&mut sim);
        assert!(offered(&sim, id, to));
        sim.execute(ACTOR, command(id, to)).unwrap();
        assert_eq!(sim.game.units.get(id).unwrap().movement, Mp::from_whole(2));
        // An ordinary adjacent edge remains a railroad edge, not a two-point jump.
        let adjacent = sim
            .game
            .board
            .neighbors(to)
            .into_iter()
            .find(|&p| p != mountains[0] && p != from)
            .unwrap();
        sim.game.board.get_mut(to).unwrap().road = RouteTier::Railroad;
        sim.game.board.get_mut(adjacent).unwrap().road = RouteTier::Railroad;
        know(&mut sim);
        sim.execute(ACTOR, command(id, adjacent)).unwrap();
        assert_eq!(
            sim.game.units.get(id).unwrap().movement,
            Mp::from_quarters(7)
        );
    }
}

#[test]
fn hidden_exit_occupants_stop_both_escort_members_without_rng() {
    let (mut clear, soldier, from, to, _) = fixture();
    let civilian = clear.game.units.insert(Unit {
        owner: ACTOR,
        kind: UnitKind::Builder,
        plot: from,
        hp: 100,
        movement: Mp::from_whole(4),
        movement_start: Some(Mp::from_whole(4)),
        ..Default::default()
    });
    clear
        .game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .units
        .push(civilian);
    tactics::apply(
        &clear.rules,
        &mut clear.game,
        ACTOR,
        tactics::Command::LinkEscort {
            military: soldier,
            civilian,
        },
    );
    clear.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    know(&mut clear);
    clear
        .game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .remove(&to);
    let mut blocked = Simulator::new(clear.rules.clone(), clear.game.clone()).unwrap();
    let enemy = blocked.game.units.insert(Unit {
        owner: RIVAL,
        kind: UnitKind::Warrior,
        plot: to,
        hp: 100,
        ..Default::default()
    });
    blocked
        .game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .units
        .push(enemy);
    let clear_view = clear.player_view().unwrap();
    let blocked_view = blocked.player_view().unwrap();
    assert!(!blocked_view.is_visible(to));
    assert_eq!(clear_view.known_plot(to), blocked_view.known_plot(to));
    assert_eq!(
        clear_view.move_unit_destinations(soldier),
        blocked_view.move_unit_destinations(soldier)
    );
    assert!(offered(&clear, soldier, to));
    assert!(offered(&blocked, soldier, to));
    let rng = blocked.game.rng.clone();
    let result = blocked
        .execute(ACTOR, command(soldier, to))
        .unwrap()
        .movement
        .unwrap();
    assert_eq!(result.result, MovementResult::Stopped);
    for id in [soldier, civilian] {
        assert_eq!(blocked.game.units.get(id).unwrap().plot, from);
        assert_eq!(
            blocked.game.units.get(id).unwrap().movement,
            clear.game.units.get(id).unwrap().movement
        );
    }
    assert_eq!(blocked.game.rng, rng);
}

#[test]
fn exit_zone_of_control_preserves_unit_class_exemptions() {
    for (kind, can_continue) in [(UnitKind::Warrior, false), (UnitKind::Horseman, true)] {
        let (mut sim, id, from, to, mountains) = fixture();
        sim.game.units.get_mut(id).unwrap().kind = kind.into();
        sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
        let enemy_plot = sim
            .game
            .board
            .neighbors(to)
            .into_iter()
            .find(|p| !mountains.contains(p))
            .unwrap();
        let enemy = sim.game.units.insert(Unit {
            owner: RIVAL,
            kind: UnitKind::Warrior,
            plot: enemy_plot,
            hp: 100,
            ..Default::default()
        });
        sim.game.players.get_mut(RIVAL).unwrap().units.push(enemy);
        know(&mut sim);
        assert!(offered(&sim, id, to));
        sim.execute(ACTOR, command(id, to)).unwrap();
        assert_eq!(sim.game.units.get(id).unwrap().movement, Mp::from_whole(2));
        assert_eq!(offered(&sim, id, from), can_continue);
    }
}

#[test]
fn undiscovered_portals_do_not_discount_an_ordinary_adjacent_step() {
    let (mut clear, id, from, _, mountains) = fixture();
    // Both origin and destination neighbor the entry mountain, but the actor
    // has never learned that mountain's improvement identity.
    let to = clear
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|&plot| {
            clear.game.board.distance(plot, mountains[0]) == Some(1)
                && clear.game.board.get(plot).unwrap().terrain != Terrain::Mountain
        })
        .unwrap();
    clear.game.board.get_mut(to).unwrap().hills = true;
    clear.game.board.get_mut(to).unwrap().feature = Some(c6_sim::model::Feature::Woods);
    clear.game.board.get_mut(mountains[0]).unwrap().improvement = None;
    know(&mut clear);
    clear
        .game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .remove(&mountains[0]);
    let mut hidden = Simulator::new(clear.rules.clone(), clear.game.clone()).unwrap();
    hidden.game.board.get_mut(mountains[0]).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::MountainTunnel,
        pillaged: false,
    });
    let clear_view = clear.player_view().unwrap();
    let hidden_view = hidden.player_view().unwrap();
    assert!(!hidden_view.is_visible(mountains[0]));
    assert_eq!(
        clear_view.known_plot(mountains[0]),
        hidden_view.known_plot(mountains[0])
    );
    assert_eq!(
        clear_view.move_unit_destinations(id),
        hidden_view.move_unit_destinations(id)
    );
    for sim in [&mut clear, &mut hidden] {
        assert!(offered(sim, id, to));
        assert_eq!(
            sim.player_view().unwrap().move_unit_remaining(id, to),
            Some(Mp::ONE)
        );
        assert_eq!(
            query::movement_cost(&sim.rules, &sim.game, id, to).unwrap(),
            Mp::from_whole(3)
        );
        sim.execute(ACTOR, command(id, to)).unwrap();
        assert_eq!(sim.game.units.get(id).unwrap().movement, Mp::ONE);
    }
    assert_eq!(clear.game.rng, hidden.game.rng);
}

#[test]
fn ordinary_neighbor_order_is_unchanged_and_tunnel_exits_append_in_order() {
    let (mut sim, id, from, to, mountains) = fixture();
    let neighbors: Vec<_> = sim
        .game
        .board
        .neighbors(from)
        .into_iter()
        .filter(|plot| !mountains.contains(plot))
        .collect();
    let destinations = sim.player_view().unwrap().move_unit_destinations(id);
    assert!(destinations[neighbors.len()..].contains(&to));
    assert_eq!(&destinations[..neighbors.len()], neighbors.as_slice());
    assert!(
        destinations[neighbors.len()..]
            .windows(2)
            .all(|pair| pair[0] < pair[1])
    );
    for mountain in mountains {
        sim.game.board.get_mut(mountain).unwrap().improvement = None;
    }
    know(&mut sim);
    assert_eq!(
        sim.player_view().unwrap().move_unit_destinations(id),
        neighbors
    );
}

#[test]
fn neither_portal_can_be_pillaged_by_a_normal_coastal_raid() {
    for kind in [ImprovementKind::MountainTunnel, ImprovementKind::QhapaqNan] {
        let (mut sim, id, from, _, mountains) = fixture();
        sim.game.units.get_mut(id).unwrap().kind = UnitKind::Privateer;
        sim.game.board.get_mut(from).unwrap().terrain = Terrain::Coast;
        sim.game
            .board
            .get_mut(mountains[0])
            .unwrap()
            .improvement
            .as_mut()
            .unwrap()
            .kind = kind;
        sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
        know(&mut sim);
        let command = Command::System(c6_sim::systems::SystemCommand::Tactics(
            tactics::Command::CoastalRaid {
                unit: id,
                plot: mountains[0],
                target: tactics::PillageTarget::Improvement,
            },
        ));
        assert!(!sim.player_view().unwrap().allows(&command).unwrap());
        let before = sim.snapshot_json().unwrap();
        assert!(sim.validate(ACTOR, &command).is_err());
        assert!(sim.execute(ACTOR, command).is_err());
        assert_eq!(before, sim.snapshot_json().unwrap());
    }
}
