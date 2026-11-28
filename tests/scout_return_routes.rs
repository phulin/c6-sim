use c6_sim::model::ImprovementKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::model::UnitKind;
use c6_sim::{
    MovementPoints,
    engine::{Command, Simulator},
    hex::Hex,
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Improvement, Player, PlayerKind, Plot, Terrain, Unit},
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

fn unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(3),
        attacks_remaining: 1,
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
    game.board.clear_rivers();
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
    let settler = unit(&mut game, major, UnitKind::Settler, city_plot);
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
    let scout = unit(&mut sim.game, barbarian, UnitKind::Scout, origin);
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
        let view = sim.player_view().unwrap();
        if index == 0 {
            assert!(
                view.allows(&Command::MoveUnit {
                    unit: scout,
                    to: dead_end,
                })
                .unwrap()
            );
        }
        let command = Command::MoveUnit { unit: scout, to };
        assert!(view.allows(&command).unwrap());
        assert_eq!(policy.choose_view(&view).unwrap(), Some(command.clone()));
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
            let view = world.player_view().unwrap();
            let chosen = NpcPolicy::new(19).choose_view(&view).unwrap();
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
    player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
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
fn a_charted_map_retains_return_routes_and_ties_exploration_moves() {
    let RouteFixture {
        mut sim,
        barbarian,
        scout,
        dead_end,
        path,
        target,
        ..
    } = exploration();
    let player = sim.game.players.get_mut(barbarian).unwrap();
    let last_unknown = path[4];
    player.known_plots.insert(
        last_unknown,
        sim.game.board.get(last_unknown).unwrap().clone(),
    );
    player.discovered.insert(last_unknown);

    let view = sim.player_view().unwrap();
    let choices: BTreeSet<_> = (0..32)
        .map(|seed| {
            let selected = NpcPolicy::new(seed).choose_view(&view).unwrap();
            let Some(Command::MoveUnit { unit, to }) = selected else {
                panic!("expected a Scout move");
            };
            assert_eq!(unit, scout);
            to
        })
        .collect();
    assert_eq!(choices, BTreeSet::from([dead_end, path[0]]));

    sim.game.systems.npc.units.get_mut(&scout).unwrap().role = Role::Scout {
        report: Some(target),
    };
    let view = sim.player_view().unwrap();
    assert_eq!(
        NpcPolicy::new(19).choose_view(&view).unwrap(),
        Some(Command::MoveUnit {
            unit: scout,
            to: path[0],
        })
    );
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
    let view = sim.player_view().unwrap();
    assert!(
        view.allows(&Command::MoveUnit {
            unit: scout,
            to: dead_end,
        })
        .unwrap()
    );
    for seed in 0..8 {
        assert_eq!(
            NpcPolicy::new(seed).choose_view(&view).unwrap(),
            Some(Command::MoveUnit {
                unit: scout,
                to: path[0]
            })
        );
    }

    let frontier = path[4];
    let mut policy = NpcPolicy::new(4);
    for to in path.into_iter().take(3) {
        let view = sim.player_view().unwrap();
        assert!(view.known_plot(frontier).is_none());
        let step = Command::MoveUnit { unit: scout, to };
        assert_eq!(policy.choose_view(&view).unwrap(), Some(step.clone()));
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
        let view = world.player_view().unwrap();
        assert!(!view.is_visible(path[2]));
        assert_eq!(
            view.known_plot(path[2]).unwrap().terrain,
            Terrain::Grassland
        );
        assert!(view.known_plot(path[4]).is_none());
        assert_eq!(
            NpcPolicy::new(19).choose_view(&view).unwrap(),
            Some(Command::MoveUnit {
                unit: scout,
                to: path[0],
            })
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
        NpcPolicy::new(19)
            .choose_view(&sim.player_view().unwrap())
            .unwrap(),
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
    unit.kind = UnitKind::Galley;
    let origin = unit.plot;
    game.world.camps.get_mut(&home).unwrap().kind = CampKind::Naval;
    let player = game.players.get_mut(barbarian).unwrap();
    for plot in [origin, dead_end].into_iter().chain(path) {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        if let Some(tile) = player.known_plots.get_mut(&plot) {
            tile.terrain = Terrain::Coast;
        }
    }
    let view = sim.player_view().unwrap();
    assert!(
        view.allows(&Command::MoveUnit {
            unit: scout,
            to: dead_end
        })
        .unwrap()
    );
    for seed in 0..8 {
        assert_eq!(
            NpcPolicy::new(seed).choose_view(&view).unwrap(),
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
        mut sim,
        barbarian,
        scout,
        ..
    } = exploration();
    let board = &mut sim.game.board;
    let geometry = board.geometry();
    assert!(board.wrap_x);
    let origin = PlotId(7 * board.width - 1);
    let start = geometry.hex(origin).unwrap();
    let at = |dq, dr| {
        geometry
            .id_at(Hex {
                q: start.q + dq,
                r: start.r + dr,
            })
            .unwrap()
    };
    let starts = [at(1, 0), at(0, 1)];
    let merge = at(1, 1);
    let frontier = at(2, 1);
    let unknown = at(3, 1);
    assert_eq!(starts[0].0 % board.width, 0);
    let land = BTreeSet::from([origin, merge, frontier, starts[0], starts[1]]);
    for (index, tile) in board.plots.iter_mut().enumerate() {
        *tile = Plot {
            terrain: if land.contains(&PlotId(index as u32)) {
                Terrain::Grassland
            } else {
                Terrain::Mountain
            },
            ..Plot::default()
        };
    }
    sim.game.units.get_mut(scout).unwrap().plot = origin;
    let player = sim.game.players.get_mut(barbarian).unwrap();
    player.visible = geometry
        .neighbors(origin)
        .into_iter()
        .chain([origin])
        .collect();
    player.known_plots = board
        .plots
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, tile)| (PlotId(index as u32), tile))
        .filter(|(plot, _)| *plot != unknown)
        .collect();
    player.discovered = player.known_plots.keys().copied().collect();
    let view = sim.player_view().unwrap();
    let move_to = |to| Command::MoveUnit { unit: scout, to };
    assert!(
        starts
            .into_iter()
            .all(|to| view.allows(&move_to(to)).unwrap())
    );
    let selected: Vec<_> = (0..32)
        .map(|seed| {
            let command = NpcPolicy::new(seed).choose_view(&view).unwrap();
            let Some(Command::MoveUnit { to, .. }) = command else {
                panic!("expected a Scout move");
            };
            to
        })
        .collect();
    assert_eq!(
        selected.iter().copied().collect::<BTreeSet<_>>(),
        BTreeSet::from(starts)
    );

    // Connect the origin to distant tunnel exits that offer no approach to
    // the frontier. Adding their legal moves must preserve the seeded ties.
    let board = &mut sim.game.board;
    let player = sim.game.players.get_mut(barbarian).unwrap();
    for (index, tile) in board.plots.iter_mut().enumerate() {
        let plot = PlotId(index as u32);
        if tile.terrain != Terrain::Mountain || geometry.distance(plot, frontier).unwrap() <= 3 {
            continue;
        }
        let row = plot.0 / board.width;
        let column = plot.0 % board.width;
        if row.is_multiple_of(2)
            && column.is_multiple_of(2)
            && geometry.distance(plot, frontier).unwrap() > 6
        {
            tile.terrain = Terrain::Grassland;
        } else {
            tile.improvement = Some(Improvement {
                kind: ImprovementKind::MountainTunnel,
                pillaged: false,
            });
        }
        if let Some(known) = player.known_plots.get_mut(&plot) {
            *known = tile.clone();
        }
    }
    let view = sim.player_view().unwrap();
    assert!(view.move_unit_destinations(scout).len() > 64);
    for (seed, &to) in selected.iter().enumerate() {
        assert_eq!(
            NpcPolicy::new(seed as u64).choose_view(&view).unwrap(),
            Some(move_to(to))
        );
    }

    // A remembered cliff can outlive either of its original shoreline tiles.
    let edge = c6_sim::cliffs::edge(starts[0], merge);
    sim.game
        .players
        .get_mut(barbarian)
        .unwrap()
        .known_cliff_edges
        .insert(edge, true);
    let view = sim.player_view().unwrap();
    for (seed, to) in selected.into_iter().enumerate() {
        assert_eq!(
            NpcPolicy::new(seed as u64).choose_view(&view).unwrap(),
            Some(move_to(to))
        );
    }

    // The first offer's Cliff blocks its edge. The later offer can still reach the same merge.
    assert!(starts[0] < starts[1]);
    let player = sim.game.players.get_mut(barbarian).unwrap();
    player.technologies.insert(TechnologyId::Shipbuilding);
    sim.game.board.get_mut(starts[0]).unwrap().terrain = Terrain::Coast;
    player.known_plots.get_mut(&starts[0]).unwrap().terrain = Terrain::Coast;
    let view = sim.player_view().unwrap();
    assert!(
        starts
            .into_iter()
            .all(|to| view.allows(&move_to(to)).unwrap())
    );
    for seed in 0..32 {
        assert_eq!(
            NpcPolicy::new(seed).choose_view(&view).unwrap(),
            Some(move_to(starts[1]))
        );
    }
}
#[test]
fn searching_scout_preserves_distinct_tied_frontiers_in_the_first_layer() {
    let RouteFixture {
        mut sim,
        barbarian,
        scout,
        ..
    } = exploration();
    let origin = sim.game.units.get(scout).unwrap().plot;
    let board = &mut sim.game.board;
    let geometry = board.geometry();
    let start = geometry.hex(origin).unwrap();
    let along = |direction: usize, distance| {
        let offset = Hex::DIRECTIONS[direction];
        geometry
            .id_at(Hex {
                q: start.q + distance * offset.q,
                r: start.r + distance * offset.r,
            })
            .unwrap()
    };

    // The earlier offer leads to a farther frontier along a disjoint ray.
    let longer = along(1, 1);
    let ties = [along(3, 1), along(5, 1)];
    assert!(ties.iter().all(|&plot| longer < plot));
    let unknown = [along(1, 5), along(3, 3), along(5, 3)];
    let land: BTreeSet<_> = [1, 3, 5]
        .into_iter()
        .flat_map(|direction| (1..=5).map(move |distance| along(direction, distance)))
        .chain([origin])
        .collect();
    let player = sim.game.players.get_mut(barbarian).unwrap();
    player.known_plots.clear();
    for (index, tile) in board.plots.iter_mut().enumerate() {
        let plot = PlotId(index as u32);
        *tile = Plot {
            terrain: if land.contains(&plot) {
                Terrain::Grassland
            } else {
                Terrain::Mountain
            },
            ..Plot::default()
        };
        if !unknown.contains(&plot) {
            player.known_plots.insert(plot, tile.clone());
        }
    }
    player.discovered = player.known_plots.keys().copied().collect();
    player.visible = geometry
        .neighbors(origin)
        .into_iter()
        .chain([origin])
        .collect();

    let view = sim.player_view().unwrap();
    let move_to = |to| Command::MoveUnit { unit: scout, to };
    assert!(
        [longer, ties[0], ties[1]]
            .into_iter()
            .all(|plot| view.allows(&move_to(plot)).unwrap())
    );
    let chosen: BTreeSet<_> = (0..32)
        .map(|seed| {
            let Some(Command::MoveUnit { to, .. }) =
                NpcPolicy::new(seed).choose_view(&view).unwrap()
            else {
                panic!("expected a Scout move");
            };
            to
        })
        .collect();
    assert_eq!(chosen, BTreeSet::from(ties));
}

#[test]
fn searching_scout_considers_a_frontier_up_to_twelve_continuation_steps() {
    let RouteFixture {
        mut sim,
        barbarian,
        scout,
        ..
    } = exploration();
    let board = &mut sim.game.board;
    let geometry = board.geometry();
    let origin = sim.game.units.get(scout).unwrap().plot;
    let start = geometry.hex(origin).unwrap();
    let at = |dq| {
        geometry
            .id_at(Hex {
                q: start.q + dq,
                ..start
            })
            .unwrap()
    };
    let corridor: BTreeSet<_> = (-1..=14).map(at).collect();
    let player = sim.game.players.get_mut(barbarian).unwrap();
    for (index, tile) in board.plots.iter_mut().enumerate() {
        let id = PlotId(index as u32);
        *tile = Plot {
            terrain: if corridor.contains(&id) {
                Terrain::Grassland
            } else {
                Terrain::Mountain
            },
            ..Plot::default()
        };
        player.known_plots.insert(id, tile.clone());
    }
    player.discovered = player.known_plots.keys().copied().collect();
    player.known_plots.remove(&at(14));
    player.discovered.remove(&at(14));

    let view = sim.player_view().unwrap();
    let towards_frontier = Command::MoveUnit {
        unit: scout,
        to: at(1),
    };
    let away_from_frontier = Command::MoveUnit {
        unit: scout,
        to: at(-1),
    };
    assert!(view.allows(&towards_frontier).unwrap());
    assert!(view.allows(&away_from_frontier).unwrap());
    for seed in 0..32 {
        assert_eq!(
            NpcPolicy::new(seed).choose_view(&view).unwrap(),
            Some(towards_frontier.clone())
        );
    }

    let player = sim.game.players.get_mut(barbarian).unwrap();
    player
        .known_plots
        .insert(at(14), sim.game.board.get(at(14)).unwrap().clone());
    player.discovered.insert(at(14));
    player.known_plots.remove(&at(15));
    player.discovered.remove(&at(15));

    let view = sim.player_view().unwrap();
    let selected: BTreeSet<_> = (0..32)
        .map(|seed| {
            let Some(Command::MoveUnit { to, .. }) =
                NpcPolicy::new(seed).choose_view(&view).unwrap()
            else {
                panic!("expected a Scout move");
            };
            to
        })
        .collect();
    assert_eq!(selected, BTreeSet::from([at(-1), at(1)]));
}
