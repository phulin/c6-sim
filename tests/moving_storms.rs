use c6_sim::{
    environment::{self, ActiveWeather, CitizenName, DisasterKind, Event, StormEndpoint},
    hex::Board,
    ids::PlotId,
    model::{Game, Improvement, Plot, Terrain, Unit},
    rng::Rng,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    yields::Yields,
};

const WIDTH: u32 = 16;
const HEIGHT: u32 = 16;

fn plot(x: u32, y: u32) -> PlotId {
    PlotId(y * WIDTH + x)
}

fn fixture(rules: &Ruleset, terrain: Terrain, wrap: bool) -> Game {
    let mut game = new_game(
        rules,
        GameConfig {
            width: WIDTH,
            height: HEIGHT,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.board = Board::new(
        WIDTH,
        HEIGHT,
        wrap,
        Plot {
            terrain,
            ..Plot::default()
        },
    );
    game.units = Default::default();
    game.systems.environment.hazards.clear();
    game
}

fn last_disaster(game: &Game) -> (DisasterKind, PlotId, u32, &[PlotId]) {
    let Event::Disaster {
        kind,
        epicenter,
        severity,
        affected,
        ..
    } = game.systems.environment.events.last().unwrap()
    else {
        panic!("expected a disaster event");
    };
    (*kind, *epicenter, *severity, affected)
}

fn no_new_storm(game: &mut Game) {
    game.world.turn_limit = 100_001;
    game.rng.gameplay = Rng::new(0);
}

fn scheduled_storm_fixture(rules: &Ruleset, terrain: Terrain) -> Game {
    let mut game = fixture(rules, terrain, false);
    game.systems.geography.wonders.clear();
    game.systems.environment.events.clear();
    game.systems.environment.volcano_sites = Some(Vec::new());
    game.turn += 1;
    game.world.turn_limit = 21;
    game
}

#[test]
fn a_world_ticket_without_a_storm_origin_records_history_without_a_location_draw() {
    let rules = Ruleset::stock();
    for (seed, ticket, kind) in [
        (0, 0, DisasterKind::Blizzard),
        (8, 11, DisasterKind::Tornado),
    ] {
        let mut game = scheduled_storm_fixture(&rules, Terrain::Grassland);
        let plot = plot(7, 7);
        game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: "farm".into(),
            pillaged: false,
        });
        game.rng.gameplay = Rng::stock_gameplay(seed);
        let mut expected = game.rng.clone();
        assert_eq!(expected.gameplay.below(200), Some(ticket));

        environment::on_round(&rules, &mut game);

        let history = [Event::StormWithoutOrigin {
            turn: game.turn,
            end_turn: game.turn + 3,
            kind,
            severity: 1,
        }];
        assert_eq!(game.systems.environment.events, history);
        assert!(game.systems.environment.weather.is_empty());
        assert!(game.systems.environment.storm_tracks.is_empty());
        assert!(game.systems.environment.hazards.is_empty());
        assert!(
            !game
                .board
                .get(plot)
                .unwrap()
                .improvement
                .as_ref()
                .unwrap()
                .pillaged
        );
        assert_eq!(game.rng, expected);

        let mut restored: Game =
            serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        assert_eq!(restored.systems.environment.events, history);
        assert!(environment::validate_state(&rules, &restored).is_ok());
        restored.systems.environment.events[0] = Event::StormWithoutOrigin {
            turn: game.turn,
            end_turn: game.turn + 2,
            kind,
            severity: 1,
        };
        assert_eq!(
            environment::validate_state(&rules, &restored),
            Err("invalid storm history without origin".into())
        );
    }
}

#[test]
fn a_hurricane_uses_one_location_draw_in_plot_order_including_ice() {
    let rules = Ruleset::stock();
    // The world tickets all select Category 4 Hurricane at this board size.
    for (seed, ticket, index, locations) in [
        (16, 22, 0, vec![plot(6, 4)]),
        (16, 22, 2, vec![plot(11, 1), plot(1, 3), plot(6, 4)]),
        (51, 20, 1, vec![plot(11, 1), plot(1, 3), plot(6, 4)]),
        (86, 19, 0, vec![plot(11, 1), plot(1, 3), plot(6, 4)]),
    ] {
        let mut game = scheduled_storm_fixture(&rules, Terrain::Coast);
        game.players
            .get_mut(game.active_player)
            .unwrap()
            .civilization = "unlisted".into();
        for &id in locations.iter().rev() {
            let tile = game.board.get_mut(id).unwrap();
            tile.terrain = Terrain::Ocean;
            tile.feature = Some(c6_sim::model::Feature::Ice);
        }
        game.rng.gameplay = Rng::stock_gameplay(seed);
        let mut expected = game.rng.clone();
        assert_eq!(expected.gameplay.below(200), Some(ticket));
        assert_eq!(expected.gameplay.below(locations.len() as u32), Some(index));
        expected.gameplay.below(5);
        for _ in 0..35 {
            expected.gameplay.below(100);
        }

        environment::on_round(&rules, &mut game);

        let (kind, center, severity, _) = last_disaster(&game);
        assert_eq!(
            (kind, center, severity),
            (DisasterKind::Hurricane, locations[index as usize], 1)
        );
        let track = &game.systems.environment.storm_tracks[0];
        assert_eq!(
            track.endpoints,
            [StormEndpoint {
                turn: game.turn,
                plot: center
            }]
        );
        assert_eq!(track.name, None);
        assert_eq!(game.rng, expected);
    }
}

#[test]
fn storm_genesis_follows_terrain_even_when_the_tile_has_hills() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, Terrain::Mountain, false);
    let terrain_and_storm = [
        (Terrain::Grassland, Some(DisasterKind::Tornado)),
        (Terrain::Plains, Some(DisasterKind::Tornado)),
        (Terrain::Desert, Some(DisasterKind::Sandstorm)),
        (Terrain::Tundra, Some(DisasterKind::Blizzard)),
        (Terrain::Snow, Some(DisasterKind::Blizzard)),
        (Terrain::Coast, None),
        (Terrain::Ocean, Some(DisasterKind::Hurricane)),
        (Terrain::Mountain, None),
    ];
    let mut expected = Vec::new();
    for (x, (terrain, storm)) in terrain_and_storm.into_iter().enumerate() {
        let id = plot(x as u32, 4);
        let tile = game.board.get_mut(id).unwrap();
        tile.terrain = terrain;
        tile.hills = matches!(terrain, Terrain::Plains | Terrain::Tundra);
        if let Some(storm) = storm {
            expected.push((storm, id));
        }
    }
    let storms: Vec<_> = environment::disaster_candidates(&game)
        .into_iter()
        .filter(|(kind, _)| {
            matches!(
                kind,
                DisasterKind::Tornado
                    | DisasterKind::Sandstorm
                    | DisasterKind::Blizzard
                    | DisasterKind::Hurricane
            )
        })
        .collect();
    assert_eq!(storms, expected);
}

#[test]
fn all_eight_storm_footprints_use_the_documented_sizes() {
    let rules = Ruleset::stock();
    let origin = plot(7, 7);
    let varieties = [
        (
            DisasterKind::Tornado,
            Terrain::Grassland,
            ("Tornado Family", 1),
            ("Tornado Outbreak", 3),
        ),
        (
            DisasterKind::Blizzard,
            Terrain::Snow,
            ("Significant Blizzard", 7),
            ("Crippling Blizzard", 19),
        ),
        (
            DisasterKind::Sandstorm,
            Terrain::Desert,
            ("Gradient Dust Storm", 3),
            ("Haboob Dust Storm", 7),
        ),
        (
            DisasterKind::Hurricane,
            Terrain::Ocean,
            ("Category 4 Hurricane", 7),
            ("Category 5 Hurricane", 19),
        ),
    ];
    for (kind, terrain, small, large) in varieties {
        let game = fixture(&rules, terrain, false);
        for (severity, (name, size)) in [(1, small), (2, small), (3, large)] {
            let mut resolved = game.clone();
            assert_eq!(kind.storm_name(severity), Some(name));
            environment::resolve_disaster(&rules, &mut resolved, kind, origin, severity);
            let (reported, center, level, affected) = last_disaster(&resolved);
            assert_eq!((reported, center, level), (kind, origin, severity));
            assert_eq!(affected.len(), size);
            assert!(affected.contains(&origin));
            assert!(affected.windows(2).all(|plots| plots[0] < plots[1]));
            assert_eq!(resolved.rng, game.rng);
            if severity == 2 {
                assert_eq!(
                    affected,
                    environment::disaster_footprint(&game, kind, origin)
                );
            }
        }
    }
}

#[test]
fn a_scheduled_storm_records_endpoints_and_spends_the_draw_that_rejects_a_step() {
    let rules = Ruleset::stock();
    let mut game = scheduled_storm_fixture(&rules, Terrain::Mountain);
    game.board.wrap_x = true;
    let actor = game.active_player;
    game.players.get_mut(actor).unwrap().civilization = "america".into();
    let origin = plot(7, 7);
    game.board.get_mut(origin).unwrap().owner = Some(actor);
    game.board.get_mut(origin).unwrap().terrain = Terrain::Ocean;
    game.rng.gameplay = Rng::stock_gameplay(16);
    let start_turn = game.turn;
    environment::on_round(&rules, &mut game);
    let (kind, center, level, _) = last_disaster(&game);
    assert_eq!((kind, center, level), (DisasterKind::Hurricane, origin, 1));
    assert_eq!(game.rng.gameplay.state, 3_144_913_707);
    let started = &game.systems.environment.storm_tracks[0];
    assert!(started.is_active());
    assert_eq!(started.preview_direction, 2);
    assert_eq!(started.end_turn, start_turn + 3);
    assert_eq!(
        started.endpoints,
        [StormEndpoint {
            turn: start_turn,
            plot: origin
        }]
    );
    assert_eq!(
        started.name,
        Some(CitizenName {
            player: actor,
            ordinal: 28
        })
    );
    assert_eq!(game.systems.environment.citizen_name_usage[&actor][28], 1);
    assert!(started.affected.is_empty());

    // The first continuation pays 1, 2, 2 and 2 points, then rejects (3, 7).
    // The ship lies in two of the accepted footprints and takes damage once.
    for id in [plot(7, 6), plot(7, 5)] {
        game.board.get_mut(id).unwrap().terrain = Terrain::Ocean;
    }
    let later_ship_plot = plot(4, 7);
    game.board.get_mut(later_ship_plot).unwrap().terrain = Terrain::Coast;
    let first_ship = game.units.insert(Unit {
        owner: actor,
        kind: "galley".into(),
        plot: plot(7, 5),
        hp: 100,
        ..Unit::default()
    });
    game.world.turn_limit = 100_001;
    game.turn += 1;
    environment::on_round(&rules, &mut game);
    // The world draw still consumes a no-event ticket after the preview.
    assert_eq!(game.rng.gameplay.state, 361_008_211);
    assert_eq!(game.units.get(first_ship).unwrap().hp, 60);
    let first = &game.systems.environment.storm_tracks[0];
    assert_eq!(
        first.endpoints[1],
        StormEndpoint {
            turn: start_turn + 1,
            plot: plot(4, 7)
        }
    );
    assert_eq!(first.preview_direction, 2);
    assert_eq!(first.affected[0], plot(7, 6));
    assert!(first.affected.contains(&origin));

    let later_ship = game.units.insert(Unit {
        owner: actor,
        kind: "galley".into(),
        plot: later_ship_plot,
        hp: 100,
        ..Unit::default()
    });
    let mut restored: Game = serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
    for copy in [&mut game, &mut restored] {
        copy.turn += 1;
        environment::on_round(&rules, copy);
        assert!(environment::validate_state(&rules, copy).is_ok());
    }
    assert_eq!(
        serde_json::to_vec(&game).unwrap(),
        serde_json::to_vec(&restored).unwrap()
    );
    assert_eq!(game.rng.gameplay.state, 1_652_125_769);
    assert_eq!(game.units.get(later_ship).unwrap().hp, 100);
    let finished = &game.systems.environment.storm_tracks[0];
    assert!(!finished.is_active());
    assert_eq!(
        finished.endpoints[2],
        StormEndpoint {
            turn: start_turn + 2,
            plot: plot(1, 7)
        }
    );
    assert_eq!(finished.preview_direction, 3);
    assert_eq!(finished.end_turn, start_turn + 3);
    assert_eq!(game.systems.environment.events.len(), 3);
}

#[test]
fn hurricane_sweeps_intermediate_water_and_land_once_across_wrap() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, Terrain::Grassland, true);
    let origin = plot(WIDTH - 2, 4);
    let coast = plot(WIDTH - 1, 4);
    let swept_land = plot(WIDTH - 3, 4);
    let between = plot(0, 4);
    let destination = plot(1, 4);
    let outside = plot(8, 4);
    game.board.get_mut(origin).unwrap().terrain = Terrain::Ocean;
    game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    game.seed = 3;
    game.turn = 1;
    game.systems.environment.climate_phase = 7;
    let bonus = Yields {
        food: 100,
        ..Yields::ZERO
    };
    for id in [coast, swept_land, outside] {
        let hazard = game.systems.environment.hazards.entry(id).or_default();
        hazard.fertility = bonus;
        hazard.desertifiable_fertility = bonus;
    }
    game.systems.environment.weather.push(ActiveWeather {
        kind: DisasterKind::Hurricane,
        plot: origin,
        severity: 3,
        remaining: 2,
        direction: 0,
    });
    let mut add_unit = |kind: &str, plot| {
        game.units.insert(Unit {
            owner: game.active_player,
            kind: kind.into(),
            plot,
            hp: 100,
            ..Unit::default()
        })
    };
    assert_eq!(game.board.distance(origin, destination), Some(3));
    let ship = add_unit("galley", origin);
    let land = add_unit("warrior", between);
    no_new_storm(&mut game);
    let expected_rng = game.rng.clone();
    environment::on_round(&rules, &mut game);
    let (kind, center, level, affected) = last_disaster(&game);
    assert_eq!(
        (kind, center, level),
        (DisasterKind::Hurricane, destination, 3)
    );
    assert!(affected.contains(&origin));
    assert!(affected.contains(&coast));
    assert!(affected.contains(&between));
    assert!(game.board.distance(swept_land, destination).unwrap() > 2);
    assert!(affected.contains(&swept_land));
    assert!(!affected.contains(&outside));
    assert_eq!(
        game.systems.environment.hazards[&swept_land].fertility,
        Yields::ZERO
    );
    for id in [coast, outside] {
        assert_eq!(game.systems.environment.hazards[&id].fertility, bonus);
    }
    assert_eq!(game.rng, expected_rng);
    assert!(affected.windows(2).all(|plots| plots[0] < plots[1]));
    assert_eq!(game.systems.environment.events.len(), 1);
    assert_eq!(game.units.get(ship).unwrap().hp, 30);
    assert_eq!(game.units.get(land).unwrap().hp, 50);
}

#[test]
fn a_diagonal_tornado_hits_the_partial_path_before_leaving_the_board() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, Terrain::Grassland, false);
    let start = plot(4, 2);
    let entering = plot(4, 1);
    let edge = plot(5, 0);
    game.board.get_mut(entering).unwrap().terrain = Terrain::Coast;
    for id in [entering, edge] {
        game.board.get_mut(id).unwrap().improvement = Some(Improvement {
            kind: "farm".into(),
            pillaged: false,
        });
    }
    game.systems.environment.weather.push(ActiveWeather {
        kind: DisasterKind::Tornado,
        plot: start,
        severity: 3,
        remaining: 2,
        direction: 1,
    });
    no_new_storm(&mut game);
    environment::on_round(&rules, &mut game);
    let (kind, center, _, affected) = last_disaster(&game);
    assert_eq!((kind, center), (DisasterKind::Tornado, edge));
    assert!(affected.contains(&entering));
    assert!(game.systems.environment.weather.is_empty());
    for id in [entering, edge] {
        assert!(
            game.board
                .get(id)
                .unwrap()
                .improvement
                .as_ref()
                .is_none_or(|i| i.pillaged)
        );
        assert_eq!(
            game.systems.environment.hazards[&id].fertility,
            Yields::ZERO
        );
    }
}

#[test]
fn a_severe_tornado_can_destroy_a_farm_but_only_pillage_protected_improvements() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, Terrain::Grassland, false);
    let center = plot(7, 7);
    let improvable_plot = game.board.get_mut(center).unwrap();
    improvable_plot.improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    let seed = (0..64)
        .find(|&seed| {
            let mut game = game.clone();
            game.seed = seed;
            environment::resolve_disaster(&rules, &mut game, DisasterKind::Tornado, center, 3);
            game.board.get(center).unwrap().improvement.is_none()
        })
        .expect("some tornado outbreaks must destroy the ordinary improvement");
    game.seed = seed;
    for durable in ["rock_hewn_church", "great_wall"] {
        let mut game = game.clone();
        game.board.get_mut(center).unwrap().improvement = Some(Improvement {
            kind: durable.into(),
            pillaged: false,
        });
        environment::resolve_disaster(&rules, &mut game, DisasterKind::Tornado, center, 3);
        let improvement = game
            .board
            .get(center)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap();
        assert_eq!(improvement.kind, durable);
        assert!(improvement.pillaged);
    }
}

#[test]
fn dust_storm_fertility_tracks_capped_credits_separately_from_ordinary_yields() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, Terrain::Desert, false);
    let center = plot(6, 4);
    let before = Yields {
        food: 475,
        production: 490,
        ..Yields::ZERO
    };
    game.systems
        .environment
        .hazards
        .entry(center)
        .or_default()
        .fertility = before;
    let fertilized = (0..64).find_map(|seed| {
        let mut game = game.clone();
        game.seed = seed;
        environment::resolve_disaster(&rules, &mut game, DisasterKind::Sandstorm, center, 3);
        let hazard = &game.systems.environment.hazards[&center];
        (hazard.fertility.food == 500 && hazard.fertility.production == 500).then_some(game)
    });
    let fertilized = fertilized.expect("some haboobs must add both yields");
    assert_eq!(
        fertilized.systems.environment.hazards[&center].desertifiable_fertility,
        Yields {
            food: 25,
            production: 10,
            ..Yields::ZERO
        }
    );
    game.seed = fertilized.seed;
    game.systems.environment.climate_phase = 4;
    environment::resolve_disaster(&rules, &mut game, DisasterKind::Sandstorm, center, 3);
    assert_eq!(game.systems.environment.hazards[&center].fertility, before);
}

#[test]
fn droughts_and_tornadoes_use_phase_thresholds_at_both_severities() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, Terrain::Grassland, false);
    game.turn = 30;
    let center = plot(6, 4);
    let bonus = Yields {
        food: 100,
        production: 100,
        ..Yields::ZERO
    };
    let hazard = game.systems.environment.hazards.entry(center).or_default();
    hazard.fertility = bonus;
    hazard.desertifiable_fertility = bonus;
    for (phase, chance) in [(4, 0), (5, 15), (6, 30), (7, 45)] {
        // These seeds land immediately below or at each threshold for this tile and round.
        for (seed, roll) in [(89, 14), (95, 15), (62, 29), (39, 30), (38, 44), (49, 45)] {
            for kind in [DisasterKind::Drought, DisasterKind::Tornado] {
                for severity in [1, 3] {
                    let mut resolved = game.clone();
                    resolved.seed = seed;
                    resolved.systems.environment.climate_phase = phase;
                    environment::resolve_disaster(&rules, &mut resolved, kind, center, severity);
                    let expected = if roll < chance { Yields::ZERO } else { bonus };
                    let after = &resolved.systems.environment.hazards[&center];
                    assert_eq!(
                        after.fertility, expected,
                        "{kind:?} phase {phase} rolled {roll}"
                    );
                    assert_eq!(after.desertifiable_fertility, expected);
                    assert_eq!(resolved.rng, game.rng);
                }
            }
        }
    }
}

#[test]
fn volcanic_destruction_preserves_mountain_improvements_and_only_pillages_the_great_wall() {
    let rules = Ruleset::stock();
    let center = plot(7, 7);
    for kind in [
        "mountain_tunnel",
        "qhapaq_nan",
        "ski_resort",
        "great_wall",
        "farm",
    ] {
        let mut game = fixture(&rules, Terrain::Grassland, false);
        let tile = game.board.get_mut(center).unwrap();
        if matches!(kind, "mountain_tunnel" | "qhapaq_nan" | "ski_resort") {
            tile.terrain = Terrain::Mountain;
        }
        tile.improvement = Some(Improvement {
            kind: kind.into(),
            pillaged: false,
        });
        environment::resolve_disaster(&rules, &mut game, DisasterKind::Volcano, center, 3);
        let improvement = game.board.get(center).unwrap().improvement.as_ref();
        if kind == "farm" {
            assert!(improvement.is_none());
        } else {
            let improvement = improvement.unwrap();
            assert_eq!(improvement.kind, kind);
            assert_eq!(improvement.pillaged, kind == "great_wall");
        }
    }
}
