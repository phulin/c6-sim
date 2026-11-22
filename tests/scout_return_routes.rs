use c6_sim::{
    MovementPoints,
    action_space::ActionSpace,
    engine::{Command, Decision, Simulator},
    hex::Hex,
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Player, PlayerKind, Plot, Terrain, Unit},
    npc::{self, CampKind, CampPhase, CampUnit, RaidTarget, Role},
    policy::{NpcPolicy, Policy},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility::refresh_visibility,
};
use std::{collections::BTreeSet, sync::Arc};

struct RouteFixture {
    sim: Simulator,
    barbarian: PlayerId,
    scout: UnitId,
    home: PlotId,
    dead_end: PlotId,
    path: [PlotId; 6],
    target: RaidTarget,
}

fn unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(3),
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn detour() -> RouteFixture {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment.hazards.clear();
    game.board.cliff_edges.clear();
    game.board.river_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
    }
    let geometry = game.board.geometry();
    let at = |dq, dr| {
        geometry
            .id_at(Hex {
                q: 5 + dq,
                r: 6 + dr,
            })
            .unwrap()
    };
    let origin = at(0, 0);
    let home = at(4, 0);
    let dead_end = at(1, 0);
    let path = [(0, -1), (1, -2), (2, -2), (3, -2), (4, -2), (4, -1)].map(|(dq, dr)| at(dq, dr));
    let city_plot = at(-3, 5);
    for tile in &mut game.board.plots {
        *tile = Plot {
            terrain: Terrain::Mountain,
            ..Plot::default()
        };
    }
    for plot in [origin, home, dead_end, city_plot].into_iter().chain(path) {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    }
    let major = PlayerId(0);
    game.active_player = major;
    let settler = unit(&mut game, major, "settler", city_plot);
    let mut sim = Simulator { rules, game };
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        major,
        Command::FoundCity {
            settler,
            name: "Reported City".into(),
        },
    )
    .unwrap();
    let target = RaidTarget {
        city: sim.game.board.get(city_plot).unwrap().city.unwrap(),
        plot: city_plot,
    };
    let barbarian = sim.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        ..Player::default()
    });
    npc::place_camp(&mut sim.game, home).unwrap();
    let scout = unit(&mut sim.game, barbarian, "scout", origin);
    sim.game.systems.npc.units.insert(
        scout,
        CampUnit {
            home,
            role: Role::Scout {
                report: Some(target),
            },
        },
    );
    sim.game.active_player = barbarian;
    // The Scout previously surveyed this route. Only its current neighborhood
    // is visible now, so later segments must come from remembered terrain.
    let player = sim.game.players.get_mut(barbarian).unwrap();
    player.visible = geometry
        .neighbors(origin)
        .into_iter()
        .chain([origin])
        .collect();
    player.discovered = player
        .visible
        .iter()
        .copied()
        .chain(path)
        .chain([home])
        .collect();
    player.known_plots = player
        .discovered
        .iter()
        .map(|&plot| (plot, sim.game.board.get(plot).unwrap().clone()))
        .collect();
    RouteFixture {
        sim,
        barbarian,
        scout,
        home,
        dead_end,
        path,
        target,
    }
}

#[test]
fn returning_scout_takes_the_detour_and_reports_from_the_ring() {
    let RouteFixture {
        mut sim,
        barbarian,
        scout,
        home,
        dead_end,
        path,
        target,
    } = detour();
    let origin = sim.game.units.get(scout).unwrap().plot;
    let separation = |plot| sim.game.board.distance(plot, home).unwrap();
    assert!(separation(dead_end) < separation(origin));
    assert!(separation(path[0]) > separation(origin));
    assert_eq!(separation(path[5]), 1);
    let mut policy = NpcPolicy::new(4);
    for (index, to) in path.into_iter().enumerate() {
        sim.game.units.get_mut(scout).unwrap().movement = MovementPoints::from_whole(3);
        assert_eq!(sim.game.world.camps[&home].phase, CampPhase::Scouting);
        let frame = sim.decision_frame().unwrap();
        if index == 0 {
            assert!(frame.action_space().contains(&Command::MoveUnit {
                unit: scout,
                to: dead_end,
            }));
        }
        let command = Command::MoveUnit { unit: scout, to };
        assert!(frame.action_space().contains(&command));
        assert_eq!(policy.choose_frame(&frame), Some(command.clone()));
        sim.execute(barbarian, command).unwrap();
    }
    assert!(matches!(
        sim.game.world.camps[&home].phase,
        CampPhase::Raiding { target: reported, .. } if reported == target
    ));
}

#[test]
fn returning_scout_uses_the_same_observed_route_or_fallback_across_hidden_changes() {
    let RouteFixture {
        mut sim,
        barbarian,
        scout,
        dead_end,
        path,
        ..
    } = detour();
    let hidden = path[2];
    let mut blocked = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    assert!(
        !sim.game
            .players
            .get(barbarian)
            .unwrap()
            .visible
            .contains(&hidden)
    );
    blocked.game.board.get_mut(hidden).unwrap().terrain = Terrain::Mountain;
    for (forget, to) in [(false, path[0]), (true, dead_end)] {
        let expected = Some(Command::MoveUnit { unit: scout, to });
        let mut choices = Vec::new();
        for world in [&mut sim, &mut blocked] {
            let player = world.game.players.get_mut(barbarian).unwrap();
            if forget {
                player.discovered.remove(&hidden);
                player.known_plots.remove(&hidden);
            }
            let frame = world.decision_frame().unwrap();
            let decision = world.decision();
            let mut policy = NpcPolicy::new(19);
            let chosen = policy.choose_frame(&frame);
            assert_eq!(
                NpcPolicy::new(19).choose(frame.observation(), &decision),
                chosen
            );
            choices.push(chosen);
        }
        assert_eq!(choices, [expected.clone(), expected]);
    }
}

fn exploration() -> RouteFixture {
    let mut fixture = detour();
    let game = &mut fixture.sim.game;
    game.systems.npc.units.get_mut(&fixture.scout).unwrap().role = Role::Scout { report: None };
    let player = game.players.get_mut(fixture.barbarian).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    // The Scout has remembered terrain around both offered moves. The only
    // frontier lies beyond several steps of the passable detour.
    player.known_plots = game
        .board
        .plots
        .iter()
        .enumerate()
        .map(|(index, tile)| (PlotId(index as u32), tile.clone()))
        .filter(|(plot, _)| *plot != fixture.path[4])
        .collect();
    player.discovered = player.known_plots.keys().copied().collect();
    fixture
}

#[test]
fn searching_scout_crosses_explored_terrain_to_reach_the_frontier() {
    let RouteFixture {
        mut sim,
        barbarian,
        scout,
        dead_end,
        path,
        ..
    } = exploration();
    let frame = sim.decision_frame().unwrap();
    assert!(frame.action_space().contains(&Command::MoveUnit {
        unit: scout,
        to: dead_end,
    }));
    for seed in 0..8 {
        assert_eq!(
            NpcPolicy::new(seed).choose_frame(&frame),
            Some(Command::MoveUnit {
                unit: scout,
                to: path[0]
            })
        );
    }

    let frontier = path[4];
    let mut policy = NpcPolicy::new(4);
    for to in path.into_iter().take(3) {
        let frame = sim.decision_frame().unwrap();
        assert!(!frame.observation().known_tiles.contains_key(&frontier));
        let step = Command::MoveUnit { unit: scout, to };
        assert_eq!(policy.choose_frame(&frame), Some(step.clone()));
        sim.execute(barbarian, step).unwrap();
    }
    assert!(
        sim.game
            .players
            .get(barbarian)
            .unwrap()
            .discovered
            .contains(&frontier)
    );
}

#[test]
fn searching_scout_routes_using_remembered_terrain_and_ignores_hidden_changes() {
    let RouteFixture {
        sim, scout, path, ..
    } = exploration();
    let mut changed = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    changed.game.board.get_mut(path[2]).unwrap().terrain = Terrain::Mountain;
    changed.game.board.get_mut(path[4]).unwrap().terrain = Terrain::Ocean;
    for world in [&sim, &changed] {
        let frame = world.decision_frame().unwrap();
        let observation = frame.observation();
        assert!(!observation.visible.contains(&path[2]));
        assert_eq!(
            observation.known_tiles[&path[2]].terrain,
            Terrain::Grassland
        );
        assert!(!observation.known_tiles.contains_key(&path[4]));
        let expected = Some(Command::MoveUnit {
            unit: scout,
            to: path[0],
        });
        assert_eq!(NpcPolicy::new(19).choose_frame(&frame), expected);
        assert_eq!(
            NpcPolicy::new(19).choose(observation, &world.decision()),
            expected
        );
    }
}

#[test]
fn searching_scout_prefers_an_immediate_frontier() {
    let RouteFixture {
        mut sim,
        barbarian,
        scout,
        dead_end,
        ..
    } = exploration();
    let geometry = sim.game.board.geometry();
    let adjacent = geometry
        .id_at(geometry.hex(dead_end).unwrap().neighbor(0))
        .unwrap();
    let player = sim.game.players.get_mut(barbarian).unwrap();
    assert!(!player.visible.contains(&adjacent));
    player.known_plots.remove(&adjacent);
    player.discovered.remove(&adjacent);
    assert_eq!(
        NpcPolicy::new(19).choose_frame(&sim.decision_frame().unwrap()),
        Some(Command::MoveUnit {
            unit: scout,
            to: dead_end
        })
    );
}

#[test]
fn searching_naval_scout_routes_through_known_coast() {
    let RouteFixture {
        mut sim,
        barbarian,
        scout,
        home,
        dead_end,
        path,
        ..
    } = exploration();
    let game = &mut sim.game;
    let unit = game.units.get_mut(scout).unwrap();
    unit.kind = "galley".into();
    let origin = unit.plot;
    game.world.camps.get_mut(&home).unwrap().kind = CampKind::Naval;
    let player = game.players.get_mut(barbarian).unwrap();
    for plot in [origin, dead_end].into_iter().chain(path) {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        if let Some(tile) = player.known_plots.get_mut(&plot) {
            tile.terrain = Terrain::Coast;
        }
    }
    let frame = sim.decision_frame().unwrap();
    assert!(frame.action_space().contains(&Command::MoveUnit {
        unit: scout,
        to: dead_end
    }));
    for seed in 0..8 {
        assert_eq!(
            NpcPolicy::new(seed).choose_frame(&frame),
            Some(Command::MoveUnit {
                unit: scout,
                to: path[0]
            })
        );
    }
}

#[test]
fn searching_scout_preserves_tied_first_steps_across_the_wrap_with_many_offers() {
    let RouteFixture {
        sim,
        barbarian,
        scout,
        ..
    } = exploration();
    let geometry = sim.game.board.geometry();
    let frame = sim.decision_frame().unwrap();
    let mut observation = frame.observation().clone();
    assert!(observation.wrap_x);
    let origin = PlotId(7 * observation.width - 1);
    let start = geometry.hex(origin).unwrap();
    let at = |dq, dr| {
        geometry
            .id_at(Hex {
                q: start.q + dq,
                r: start.r + dr,
            })
            .unwrap()
    };
    let (_, unit) = observation
        .units
        .iter_mut()
        .find(|(id, _)| *id == scout)
        .unwrap();
    unit.plot = origin;
    unit.owned.as_mut().unwrap().plot = origin;
    let starts = [at(1, 0), at(0, 1)];
    let merge = at(1, 1);
    let frontier = at(2, 1);
    let unknown = at(3, 1);
    assert_eq!(starts[0].0 % observation.width, 0);
    let other_offers: Vec<_> = (0..observation.width * observation.height)
        .map(PlotId)
        .filter(|&plot| geometry.distance(plot, frontier).unwrap() > 6)
        .take(65)
        .collect();
    assert_eq!(other_offers.len(), 65);
    let land: BTreeSet<_> = [origin, merge, frontier]
        .into_iter()
        .chain(starts)
        .chain(other_offers.iter().copied())
        .collect();
    observation.known_tiles = (0..observation.width * observation.height)
        .map(PlotId)
        .filter(|&plot| plot != unknown)
        .map(|plot| {
            let terrain = if land.contains(&plot) {
                Terrain::Grassland
            } else {
                Terrain::Mountain
            };
            (
                plot,
                Plot {
                    terrain,
                    ..Plot::default()
                },
            )
        })
        .collect();
    // Public policy callers can supply extra offers, including remembered
    // tunnel exits and plot IDs with no geometry in a partial observation.
    let out_of_range = PlotId(u32::MAX);
    observation
        .known_tiles
        .insert(out_of_range, Plot::default());
    let move_to = |to| Command::MoveUnit { unit: scout, to };
    let decision_for = |legal_commands: Vec<_>| {
        let mut action_space = ActionSpace::default();
        action_space.extend_finite(legal_commands.iter().cloned(), &[]);
        Decision {
            player: barbarian,
            turn: frame.turn(),
            mandatory: vec![],
            action_space,
            legal_commands,
        }
    };
    let tied = decision_for(starts.into_iter().map(move_to).collect());
    let all = decision_for(
        starts
            .into_iter()
            .chain(other_offers)
            .chain([out_of_range])
            .map(move_to)
            .collect(),
    );
    let mut chosen = BTreeSet::new();
    for seed in 0..32 {
        let command = NpcPolicy::new(seed).choose(&observation, &all);
        assert_eq!(command, NpcPolicy::new(seed).choose(&observation, &tied));
        let Some(Command::MoveUnit { to, .. }) = command else {
            panic!("expected a Scout move");
        };
        chosen.insert(to);
    }
    assert_eq!(chosen, BTreeSet::from(starts));

    // The same frontier is still reachable through the second offer. Tracing
    // backward must exclude the first offer when its edge crosses a cliff.
    observation
        .unit_movement
        .get_mut(&scout)
        .unwrap()
        .can_embark = true;
    observation.known_tiles.get_mut(&starts[0]).unwrap().terrain = Terrain::Coast;
    let edge = c6_sim::cliffs::edge(starts[0], merge);
    observation.known_cliff_edges.insert(edge, true);
    for seed in 0..32 {
        assert_eq!(
            NpcPolicy::new(seed).choose(&observation, &all),
            Some(move_to(starts[1]))
        );
    }
}
