use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::membership::TechnologyId;
use c6_sim::model::UnitKind;
use c6_sim::{
    civilization::CivilizationSelection,
    engine::{Command as GameCommand, Error, Simulator},
    geography::natural_wonder_at,
    hex::{Board, HexGeometry},
    ids::{PlayerId, PlotId},
    model::{
        Feature, Game, MapSize, OriginalVegetation, PlayerKind, Plot, Terrain, VegetationKind,
    },
    query::{is_passable_land, is_water, tile_yields},
    rng::Rng,
    rules::Ruleset,
    setup::{
        GameConfig, GameDifficulty, MapProfile, Rainfall, Resources, SeaLevel, StartPosition,
        Temperature, WorldAge, new_game, new_game_with_roster,
    },
};
use std::{
    collections::{BTreeSet, VecDeque},
    process::Command,
    sync::Arc,
};

#[path = "support/opening_name_draws.rs"]
mod opening_name_draws;
use opening_name_draws::name_draw_count;

fn assert_opening_gameplay_matches(a: &Game, b: &Game) {
    // Initial unit sight can consume gameplay draws for generated features.
    let a_names = name_draw_count(a);
    let b_names = name_draw_count(b);
    let (earlier, later) = if a_names <= b_names { (a, b) } else { (b, a) };
    let mut advanced = earlier.rng.gameplay.clone();
    for _ in 0..a_names.abs_diff(b_names) {
        advanced.next_u64();
    }
    assert_eq!(
        advanced, later.rng.gameplay,
        "opening name draws {a_names} and {b_names}"
    );
}

fn connected_components(board: &Board, eligible: impl Fn(&Plot) -> bool) -> Vec<Vec<PlotId>> {
    let mut unvisited: Vec<_> = board.plots.iter().map(eligible).collect();
    let mut components = Vec::new();
    for id in board.ids() {
        if !std::mem::take(&mut unvisited[id.0 as usize]) {
            continue;
        }
        let mut frontier = VecDeque::from([id]);
        let mut component = Vec::new();
        while let Some(plot) = frontier.pop_front() {
            component.push(plot);
            for next in board.neighbors(plot) {
                if std::mem::take(&mut unvisited[next.0 as usize]) {
                    frontier.push_back(next);
                }
            }
        }
        components.push(component);
    }
    components.sort_by_key(|c| std::cmp::Reverse(c.len()));
    components
}

fn connected_landmasses(board: &Board) -> Vec<Vec<PlotId>> {
    connected_components(board, |plot| !is_water(plot))
}

fn land_components(board: &Board) -> Vec<usize> {
    connected_landmasses(board).iter().map(Vec::len).collect()
}

fn starting_settler_plot(game: &Game, actor: PlayerId) -> PlotId {
    let player = game.players.get(actor).unwrap();
    assert_eq!(player.capital, None);
    let start = player
        .units
        .iter()
        .map(|&id| game.units.get(id).unwrap())
        .find(|unit| unit.kind == UnitKind::Settler)
        .unwrap()
        .plot;
    assert_eq!(
        game.systems.culture.people_effects.starting_plots[&actor],
        start
    );
    start
}

fn assert_balanced_starts(rules: &Ruleset, game: &Game, count: usize) {
    let mut starts = Vec::new();
    for (actor, _) in game
        .players
        .iter()
        .filter(|(_, p)| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
    {
        let start = starting_settler_plot(game, actor);
        assert!(game.board.has_river(start));
        assert!(is_passable_land(game.board.get(start).unwrap()));
        let ring = game.board.neighbors(start);
        assert!(
            ring.iter()
                .filter(|&&p| {
                    is_passable_land(game.board.get(p).unwrap())
                        && tile_yields(rules, game, p).food >= 200
                })
                .count()
                >= 2,
            "start {start:?} needs two workable food tiles"
        );
        assert!(
            std::iter::once(start)
                .chain(ring)
                .all(|p| c6_sim::geography::natural_wonder_at(game, p).is_none())
        );
        assert!(
            starts
                .iter()
                .all(|&p| game.board.distance(start, p).unwrap() >= 4)
        );
        starts.push(start);
    }
    assert_eq!(starts.len(), count);
}

#[test]
fn balanced_duel_pangaea_places_the_stock_ancient_opening() {
    let rules = Ruleset::stock();
    let roster = [
        CivilizationSelection {
            civilization: CivilizationKind::America,
            leader: LeaderKind::TeddyRoosevelt,
        },
        CivilizationSelection {
            civilization: CivilizationKind::Japan,
            leader: LeaderKind::HojoTokimune,
        },
    ];
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 44,
            height: 26,
            map_profile: MapProfile::Pangaea,
            map_size: MapSize::Duel,
            major_players: 2,
            city_states: 0,
            seed: 591_941,
            map_seed: Some(917_431),
            start_position: StartPosition::Balanced,
            difficulty: Some(GameDifficulty::Prince),
            tribal_villages: false,
            ..GameConfig::default()
        },
        &roster,
    )
    .unwrap();
    for (actor, settler, warrior) in [
        (PlayerId(0), PlotId(502), PlotId(501)),
        (PlayerId(1), PlotId(732), PlotId(731)),
    ] {
        assert_eq!(starting_settler_plot(&game, actor), settler);
        let (_, unit) = game
            .units
            .iter()
            .find(|(_, unit)| unit.owner == actor && unit.kind == UnitKind::Warrior)
            .unwrap();
        assert_eq!(unit.plot, warrior);
    }
    for (plot, resource) in [
        (456, Some(ResourceKind::Horses)),
        (459, Some(ResourceKind::Copper)),
        (500, Some(ResourceKind::Iron)),
        (502, None),
        (545, None),
        (641, Some(ResourceKind::Horses)),
        (646, Some(ResourceKind::Iron)),
        (732, None),
    ] {
        assert_eq!(game.board.get(PlotId(plot)).unwrap().resource, resource);
    }
    let deposits: Vec<_> = game
        .board
        .ids()
        .filter_map(|plot| Some((plot, game.board.get(plot)?.resource.as_ref()?)))
        .collect();
    assert_eq!(deposits.len(), 159);
    let hash = deposits
        .into_iter()
        .flat_map(|(plot, kind)| {
            plot.0
                .to_le_bytes()
                .into_iter()
                .chain(b"RESOURCE_".iter().copied())
                .chain(kind.as_str().bytes().map(|byte| byte.to_ascii_uppercase()))
                .chain([0])
        })
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
    assert_eq!(hash, 0x6731ef2e1138e523);
    assert_eq!(game.rng.map, Rng::stock_gameplay(0xdc257481));
}

fn standard_continents_config() -> GameConfig {
    GameConfig {
        map_size: MapSize::Standard,
        map_profile: MapProfile::Continents,
        width: 84,
        height: 54,
        seed: 591_941,
        map_seed: Some(917_431),
        major_players: 8,
        city_states: 12,
        tribal_villages: false,
        ..GameConfig::default()
    }
}

fn standard_continents_starting_settlers(game: &Game) -> impl Iterator<Item = (&str, u32)> {
    game.players
        .iter()
        .filter(|(_, player)| matches!(player.kind, PlayerKind::Major | PlayerKind::CityState))
        .map(move |(actor, player)| {
            (
                player.civilization.as_ref().unwrap().key(),
                starting_settler_plot(game, actor).0,
            )
        })
}

#[test]
fn standard_continents_places_assigned_starts_and_tribal_villages() {
    let rules = Ruleset::stock();
    let config = GameConfig {
        barbarians: false,
        ..standard_continents_config()
    };
    let without_villages = new_game(&rules, config.clone()).unwrap();
    let game = new_game(
        &rules,
        GameConfig {
            tribal_villages: true,
            ..config
        },
    )
    .unwrap();
    let seated_starts: Vec<_> = standard_continents_starting_settlers(&game).collect();
    // The simulator's ordinary roster on the verified resource handoff board.
    assert_eq!(
        seated_starts,
        [
            ("america", 1741),
            ("arabia", 1228),
            ("australia", 1709),
            ("aztec", 3553),
            ("babylon", 3004),
            ("brazil", 2633),
            ("byzantium", 1865),
            ("canada", 3656),
            ("preslav", 1664),
            ("geneva", 1817),
            ("brussels", 3760),
            ("rapa_nui", 2415),
            ("buenos_aires", 2792),
            ("nazca", 1280),
            ("vilnius", 2870),
            ("zanzibar", 2039),
            ("nan_madol", 1799),
            ("kumasi", 2795),
            ("la_venta", 3223),
            ("mohenjo_daro", 952),
        ]
    );
    assert_eq!(
        game.systems.npc.villages,
        BTreeSet::from(
            [
                444, 775, 856, 876, 897, 1041, 1190, 1289, 1305, 1329, 1403, 1444, 1492, 1860,
                1898, 1958, 2047, 2201, 2250, 2280, 2394, 2423, 2457, 2535, 3162, 3207, 3337, 3483,
                3576, 3664, 3906,
            ]
            .map(PlotId)
        )
    );
    assert_eq!(game.rng.map, Rng::stock_gameplay(0x86c19f1f));
    assert_eq!(without_villages.rng.map, Rng::stock_gameplay(0x1c9929ac));
    assert!(without_villages.systems.npc.villages.is_empty());
    assert_eq!(
        game.systems.culture.people_effects.starting_plots,
        without_villages
            .systems
            .culture
            .people_effects
            .starting_plots
    );
    assert_eq!(game.rng.gameplay, without_villages.rng.gameplay);
    assert_eq!(game.rng.policy, without_villages.rng.policy);
}

#[test]
fn standard_continents_matches_native_start_and_village_handoff() {
    let rules = Ruleset::stock();
    let roster = [
        (CivilizationKind::America, LeaderKind::TeddyRoosevelt),
        (CivilizationKind::Japan, LeaderKind::HojoTokimune),
        (CivilizationKind::Arabia, LeaderKind::Saladin),
        (CivilizationKind::Brazil, LeaderKind::PedroIi),
        (CivilizationKind::Canada, LeaderKind::WilfridLaurier),
        (CivilizationKind::England, LeaderKind::Victoria),
        (CivilizationKind::France, LeaderKind::CatherineDeMedici),
        (CivilizationKind::Germany, LeaderKind::FrederickBarbarossa),
    ]
    .map(|(civilization, leader)| CivilizationSelection {
        civilization: civilization,
        leader: leader,
    });
    let config = standard_continents_config();
    let without_villages = new_game_with_roster(&rules, config.clone(), &roster).unwrap();
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            tribal_villages: true,
            ..config
        },
        &roster,
    )
    .unwrap();

    let starts: Vec<_> = standard_continents_starting_settlers(&game).collect();
    assert_eq!(
        starts,
        [
            ("america", 1741),
            ("japan", 1228),
            ("arabia", 1865),
            ("brazil", 2633),
            ("canada", 3656),
            ("england", 1709),
            ("france", 3004),
            ("germany", 3553),
            ("preslav", 1664),
            ("geneva", 1817),
            ("brussels", 3760),
            ("rapa_nui", 2415),
            ("buenos_aires", 2792),
            ("nazca", 1280),
            ("vilnius", 2870),
            ("zanzibar", 2039),
            ("nan_madol", 1799),
            ("kumasi", 2795),
            ("la_venta", 3223),
            ("mohenjo_daro", 952),
        ]
    );
    assert_eq!(
        game.systems.npc.villages,
        BTreeSet::from(
            [
                444, 451, 813, 855, 909, 960, 988, 1041, 1191, 1442, 1473, 1617, 2028, 2212, 2283,
                2287, 2364, 2411, 2507, 2670, 3162, 3218, 3291, 3315, 3576, 3580, 3652, 3713, 3830,
                3925, 4074,
            ]
            .map(PlotId)
        )
    );
    assert_eq!(without_villages.rng.map, Rng::stock_gameplay(0xbef15675));
    assert_eq!(game.rng.map, Rng::stock_gameplay(0xc29d0035));
}

#[test]
fn small_continents_has_playable_land_regions_and_smaller_offshore_islands() {
    let rules = Ruleset::stock();
    for (width, height, major_players, city_states) in
        [(8, 8, 1, 0), (9, 17, 1, 1), (36, 24, 4, 3), (84, 54, 8, 12)]
    {
        for seed in [1, 9, 42] {
            let create = |map_profile| {
                new_game(
                    &rules,
                    GameConfig {
                        map_profile,
                        width,
                        height,
                        major_players,
                        city_states,
                        seed,
                        ..GameConfig::default()
                    },
                )
                .unwrap_or_else(|err| {
                    panic!("{map_profile:?}, {width}x{height}, seed {seed}: {err}")
                })
            };
            let game = create(MapProfile::SmallContinents);
            let board = &game.board;
            assert!(board.wrap_x);
            let land = connected_landmasses(board);
            assert!(land.len() >= 2);
            let water = connected_components(board, is_water);
            assert!(water[0].len() * 100 >= water.iter().map(Vec::len).sum::<usize>() * 95);
            if width >= 36 {
                let area = board.plots.len();
                let (continents, islands): (Vec<_>, Vec<_>) =
                    land.iter().partition(|mass| mass.len() * 18 >= area);
                assert!(continents.len() >= 4 && islands.len() >= 3);
                assert!(continents.iter().all(|mass| {
                    mass.iter()
                        .any(|&p| board.neighbors(p).iter().all(|n| mass.contains(n)))
                }));
                let starts: BTreeSet<_> = game
                    .players
                    .iter()
                    .filter(|(_, p)| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
                    .map(|(actor, _)| starting_settler_plot(&game, actor))
                    .collect();
                assert!(
                    continents
                        .iter()
                        .filter(|mass| { mass.iter().any(|p| starts.contains(p)) })
                        .count()
                        >= 3
                );
                let total: usize = land.iter().map(Vec::len).sum();
                assert!(land[0].len() * 3 <= total);
                assert!(
                    water[0]
                        .iter()
                        .any(|&p| board.get(p).unwrap().terrain == Terrain::Ocean)
                );
                if width == 36 {
                    let continents_and_islands = create(MapProfile::ContinentsAndIslands);
                    let island_plates = create(MapProfile::IslandPlates);
                    assert!(land_components(&continents_and_islands.board)[0] > land[0].len());
                    assert!(land_components(&island_plates.board)[0] < land[0].len());
                }
            }
            assert_balanced_starts(&rules, &game, (major_players + city_states) as usize);
        }
    }
}

#[test]
fn seven_seas_and_small_continents_adjust_the_same_shores_for_sea_level() {
    let rules = Ruleset::stock();
    for map_profile in [MapProfile::SevenSeas, MapProfile::SmallContinents] {
        for seed in [1, 9, 42] {
            let [low, standard, high] =
                [SeaLevel::Low, SeaLevel::Standard, SeaLevel::High].map(|sea_level| {
                    let game = new_game(
                        &rules,
                        GameConfig {
                            map_profile,
                            sea_level,
                            seed,
                            natural_wonder_pool: Some(Vec::new()),
                            ..GameConfig::default()
                        },
                    )
                    .unwrap_or_else(|err| {
                        panic!("{map_profile:?}, {sea_level:?}, seed {seed}: {err}")
                    });
                    assert_balanced_starts(&rules, &game, 7);
                    game.board.plots.iter().map(is_water).collect::<Vec<_>>()
                });
            for (less_water, more_water) in [(&low, &standard), (&standard, &high)] {
                assert!(less_water.iter().zip(more_water).all(|(a, b)| !a || *b));
                assert_ne!(less_water, more_water);
            }
        }
    }
}

#[test]
fn seven_seas_and_small_continents_fit_minimum_boards_at_every_sea_level() {
    let rules = Ruleset::stock();
    for map_profile in [MapProfile::SevenSeas, MapProfile::SmallContinents] {
        for sea_level in [SeaLevel::Low, SeaLevel::Standard, SeaLevel::High] {
            for seed in [1, 9, 42] {
                let game = new_game(
                    &rules,
                    GameConfig {
                        map_profile,
                        sea_level,
                        seed,
                        width: 8,
                        height: 8,
                        major_players: 1,
                        city_states: 0,
                        ..GameConfig::default()
                    },
                )
                .unwrap_or_else(|err| panic!("{map_profile:?}, {sea_level:?}, seed {seed}: {err}"));
                assert_balanced_starts(&rules, &game, 1);
                if map_profile == MapProfile::SevenSeas {
                    let water = connected_components(&game.board, is_water);
                    assert!(water.iter().filter(|basin| basin.len() > 9).count() >= 2);
                }
            }
        }
    }
}

#[test]
fn inland_sea_forms_a_closed_basin_with_playable_surrounding_land() {
    let rules = Ruleset::stock();
    for (width, height, major_players, city_states) in [
        (8, 8, 1, 0),
        (9, 17, 1, 1),
        (17, 8, 2, 0),
        (36, 24, 4, 3),
        (56, 34, 10, 8),
    ] {
        for seed in [1, 9, 42] {
            let game = new_game(
                &rules,
                GameConfig {
                    map_profile: MapProfile::InlandSea,
                    width,
                    height,
                    major_players,
                    city_states,
                    seed,
                    ..GameConfig::default()
                },
            )
            .unwrap_or_else(|e| panic!("{width}x{height}, seed {seed}: {e}"));
            let board = &game.board;
            assert!(!board.wrap_x);
            assert_eq!((board.width, board.height), (width, height));
            assert!(board.ids().all(|p| {
                let (col, row) = (p.0 % width, p.0 / width);
                (col > 0 && col + 1 < width && row > 0 && row + 1 < height)
                    || !is_water(board.get(p).unwrap())
            }));
            let components = connected_components(board, is_water);
            let basin = &components[0];
            let center = PlotId((height / 2) * width + width / 2);
            assert!(basin.contains(&center));
            assert!(basin.len() * 8 >= board.plots.len());
            assert!(basin.len() * 2 < board.plots.len());
            assert!(
                basin
                    .iter()
                    .any(|&p| board.get(p).unwrap().terrain == Terrain::Ocean)
            );
            assert!(
                basin
                    .iter()
                    .any(|&p| board.get(p).unwrap().terrain == Terrain::Coast)
            );
            for &p in basin {
                let on_shore = board
                    .neighbors(p)
                    .iter()
                    .any(|&n| !is_water(board.get(n).unwrap()));
                assert_eq!(board.get(p).unwrap().terrain == Terrain::Coast, on_shore);
            }
            assert!(
                components
                    .iter()
                    .skip(1)
                    .flatten()
                    .all(|&p| { c6_sim::geography::natural_wonder_at(&game, p).is_some() })
            );
            assert_eq!(connected_landmasses(board).len(), 1);
            assert!(connected_components(board, is_passable_land)[0].len() * 3 > board.plots.len());
            assert_balanced_starts(&rules, &game, (major_players + city_states) as usize);
        }
    }
}

#[test]
fn inland_sea_keeps_normal_sight_and_navigation_at_hard_edges_after_loading() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            map_profile: MapProfile::InlandSea,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let actor = PlayerId(1);
    let (unit, warrior) = game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == UnitKind::Warrior)
        .unwrap();
    let (width, height) = (game.board.width, game.board.height);
    let start = warrior.plot;
    let (across, inland) = if start.0 % width == 0 {
        (PlotId(start.0 + width - 1), PlotId(start.0 + 1))
    } else {
        assert_eq!(start.0 % width, width - 1, "expected an edge start");
        (PlotId(start.0 - width + 1), PlotId(start.0 - 1))
    };
    let wrapped = HexGeometry::new(width, height, true).unwrap();
    assert_eq!(wrapped.distance(start, across), Some(1));
    assert_eq!(game.board.distance(start, across), Some(width - 1));
    assert_eq!(game.board.distance(start, inland), Some(1));

    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    for cmd in [
        GameCommand::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
        GameCommand::EndTurn,
    ] {
        sim.execute(PlayerId(0), cmd).unwrap();
    }
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
    let across_step = GameCommand::MoveUnit { unit, to: across };
    let mut arrived = Vec::new();
    for mut game in [sim, restored] {
        let view = game.player_view().unwrap();
        assert_eq!(view.player(), actor);
        assert!(!game.game.board.wrap_x);
        assert!(view.known_plot(across).is_none());
        assert!(view.is_visible(inland));
        let destinations = view.move_unit_destinations(unit);
        assert!(!destinations.contains(&across));
        assert!(destinations.contains(&inland));
        assert_eq!(view.plan_move_to(unit, inland), Some(vec![inland]));
        let error = game.execute(actor, across_step.clone()).unwrap_err();
        assert!(matches!(error, Error::Invalid(reason) if reason.contains("neither adjacent")));
        assert_eq!(game.snapshot_json().unwrap(), snapshot);
        game.execute(
            actor,
            GameCommand::MoveTo {
                unit,
                destination: inland,
            },
        )
        .unwrap();
        assert_eq!(game.game.units.get(unit).unwrap().plot, inland);
        arrived.push(game.snapshot_json().unwrap());
    }
    assert_eq!(arrived[0], arrived[1]);
}

#[test]
fn terra_places_major_land_starts_on_the_largest_landmass() {
    let rules = Ruleset::stock();
    for (width, height, major_players, city_states) in [(36, 24, 8, 3), (56, 34, 12, 8)] {
        for seed in [1, 9, 42] {
            let game = new_game(
                &rules,
                GameConfig {
                    map_profile: MapProfile::Terra,
                    seed,
                    width,
                    height,
                    major_players,
                    city_states,
                    ..GameConfig::default()
                },
            )
            .unwrap();
            let components = connected_landmasses(&game.board);
            assert!(game.board.wrap_x);
            assert_eq!(components.len(), 2);
            let (mainland, overseas) = (&components[0], &components[1]);
            assert!(mainland.len() > overseas.len() && overseas.len() * 3 >= mainland.len());
            for (_, unit) in game.units.iter() {
                if game.players.get(unit.owner).unwrap().kind == PlayerKind::Major {
                    assert!(mainland.contains(&unit.plot), "seed {seed}, {unit:?}");
                }
            }
            assert!(game.players.iter().any(|(actor, player)| {
                player.kind == PlayerKind::CityState
                    && overseas.contains(&starting_settler_plot(&game, actor))
            }));
            assert_balanced_starts(&rules, &game, (major_players + city_states) as usize);
        }
    }
}

#[test]
fn terra_returns_an_error_when_major_starts_do_not_fit_the_mainland() {
    let rules = Ruleset::stock();
    let config = GameConfig {
        map_profile: MapProfile::Terra,
        width: 8,
        height: 10,
        major_players: 3,
        city_states: 0,
        seed: 1,
        ..GameConfig::default()
    };
    let error = new_game(&rules, config.clone()).unwrap_err();
    assert!(error.contains("unable to place separated Terra major starts on the largest landmass"));
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            ..config
        },
    )
    .unwrap();
    let overseas = &connected_landmasses(&game.board)[1];
    assert!(game.players.iter().any(|(actor, player)| {
        player.kind == PlayerKind::CityState
            && overseas.contains(&starting_settler_plot(&game, actor))
    }));
}

#[test]
fn profiles_validate_dimensions_and_fit_tiny_and_rectangular_custom_maps() {
    let rules = Ruleset::stock();
    for map_profile in [MapProfile::Pangaea, MapProfile::IslandPlates] {
        let too_small = new_game(
            &rules,
            GameConfig {
                map_profile,
                width: 7,
                height: 8,
                major_players: 1,
                city_states: 0,
                ..GameConfig::default()
            },
        );
        assert!(too_small.unwrap_err().contains("dimensions >=8"));
        let crowded = new_game(
            &rules,
            GameConfig {
                map_profile,
                seed: 0,
                width: 8,
                height: 8,
                major_players: 2,
                city_states: 0,
                ..GameConfig::default()
            },
        )
        .unwrap();
        assert_balanced_starts(&rules, &crowded, 2);
        for (width, height, major_players, city_states) in
            [(8, 8, 1, 0), (9, 17, 1, 1), (17, 8, 2, 0)]
        {
            let game = new_game(
                &rules,
                GameConfig {
                    map_profile,
                    width,
                    height,
                    major_players,
                    city_states,
                    ..GameConfig::default()
                },
            )
            .unwrap_or_else(|error| panic!("{map_profile:?} {width}x{height}: {error}"));
            assert_eq!((game.board.width, game.board.height), (width, height));
            assert_balanced_starts(&rules, &game, (major_players + city_states) as usize);
            if map_profile == MapProfile::IslandPlates {
                assert!(land_components(&game.board).len() >= 2);
            }
        }
    }
}

#[test]
fn continents_and_islands_supports_small_and_wide_boards() {
    let rules = Ruleset::stock();
    for (width, height, major_players, city_states, mainland_count) in [
        (8, 8, 1, 0, 2),
        (9, 17, 1, 1, 2),
        (17, 8, 2, 0, 2),
        (80, 32, 8, 6, 4),
    ] {
        let game = new_game(
            &rules,
            GameConfig {
                map_profile: MapProfile::ContinentsAndIslands,
                width,
                height,
                major_players,
                city_states,
                ..GameConfig::default()
            },
        )
        .unwrap_or_else(|error| panic!("{width}x{height}: {error}"));
        assert_eq!((game.board.width, game.board.height), (width, height));
        assert_balanced_starts(&rules, &game, (major_players + city_states) as usize);
        let components = land_components(&game.board);
        assert!(
            components.len() >= mainland_count + 2
                && components[mainland_count] * 2 < components[mainland_count - 1],
            "{width}x{height}: {components:?}"
        );
    }
}

#[test]
fn tilted_axis_has_a_frozen_water_pole_and_nonwrapping_continents() {
    let rules = Ruleset::stock();
    let mut maps_with_multiple_large_continents = 0;
    let mut maps_with_islands = 0;
    let mut maps_with_corner_ice = 0;
    for seed in [1, 5, 9, 13, 21, 34, 42, 91] {
        let game = new_game(
            &rules,
            GameConfig {
                map_profile: MapProfile::TiltedAxis,
                map_seed: Some(seed),
                ..GameConfig::default()
            },
        )
        .unwrap();
        let board = &game.board;
        let (width, height) = (board.width, board.height);
        let center = PlotId(width * (height / 2) + width / 2);
        let west = PlotId(width * (height / 2));
        let east = PlotId(west.0 + width - 1);
        assert!(!board.wrap_x);
        assert_eq!(board.distance(west, east), Some(width - 1));
        assert!(!board.neighbors(west).contains(&east));
        assert!(
            std::iter::once(center)
                .chain(board.neighbors(center))
                .all(|p| {
                    let tile = board.get(p).unwrap();
                    is_water(tile)
                        && tile.feature == Some(Feature::Ice)
                        && tile.resource.is_none()
                        && natural_wonder_at(&game, p).is_none()
                })
        );
        let land = land_components(board);
        if land
            .get(1)
            .is_some_and(|&size| size >= board.plots.len() / 24)
        {
            maps_with_multiple_large_continents += 1;
        }
        if land
            .iter()
            .skip(2)
            .any(|&size| size >= 2 && size * 10 < land[0])
        {
            maps_with_islands += 1;
        }
        if [
            PlotId(0),
            PlotId(width - 1),
            PlotId(width * (height - 1)),
            PlotId(width * height - 1),
        ]
        .into_iter()
        .any(|p| board.get(p).unwrap().feature == Some(Feature::Ice))
        {
            maps_with_corner_ice += 1;
        }
        assert_balanced_starts(&rules, &game, 7);
    }
    assert!(
        maps_with_multiple_large_continents >= 4,
        "{maps_with_multiple_large_continents}"
    );
    assert!(maps_with_islands >= 4, "{maps_with_islands}");
    assert!(maps_with_corner_ice >= 4, "{maps_with_corner_ice}");
}

#[test]
fn tilted_axis_temperature_and_sea_level_preserve_the_polar_sea_and_playable_starts() {
    let rules = Ruleset::stock();
    for (width, height, major_players, city_states) in
        [(36, 24, 4, 3), (24, 18, 3, 2), (48, 32, 6, 4)]
    {
        for seed in [1, 17, 42] {
            let generate = |temperature, sea_level| {
                new_game(
                    &rules,
                    GameConfig {
                        map_profile: MapProfile::TiltedAxis,
                        map_seed: Some(seed),
                        width,
                        height,
                        major_players,
                        city_states,
                        temperature,
                        sea_level,
                        world_age: WorldAge::New,
                        rainfall: Rainfall::Wet,
                        resources: Resources::Abundant,
                        natural_wonder_pool: Some(vec![]),
                        ..GameConfig::default()
                    },
                )
                .unwrap_or_else(|error| {
                    panic!("{width}x{height} seed {seed}, {temperature:?}/{sea_level:?}: {error}")
                })
            };

            let cold = generate(Temperature::Cold, SeaLevel::High);
            let standard = generate(Temperature::Standard, SeaLevel::Standard);
            let hot = generate(Temperature::Hot, SeaLevel::Low);
            for game in [&cold, &standard, &hot] {
                assert_balanced_starts(&rules, game, (major_players + city_states) as usize);
                let center = PlotId(width * (height / 2) + width / 2);
                assert_eq!(game.board.get(center).unwrap().feature, Some(Feature::Ice));
                assert!(
                    game.board
                        .plots
                        .iter()
                        .any(|p| p.feature == Some(Feature::Reef))
                );
            }
            let count_ice = |game: &Game| {
                game.board
                    .plots
                    .iter()
                    .filter(|p| p.feature == Some(Feature::Ice))
                    .count()
            };
            assert!(count_ice(&cold) > count_ice(&hot));
            let count_land = |game: &Game| game.board.plots.iter().filter(|p| !is_water(p)).count();
            assert!(count_land(&cold) < count_land(&standard));
            assert!(count_land(&standard) < count_land(&hot));
            for ((high, standard), low) in cold
                .board
                .plots
                .iter()
                .zip(&standard.board.plots)
                .zip(&hot.board.plots)
            {
                if !is_water(high) {
                    assert!(!is_water(standard));
                }
                if !is_water(standard) {
                    assert!(!is_water(low));
                }
            }
        }
    }
}

#[test]
fn older_config_uses_continents_and_unknown_profiles_are_rejected() {
    let rules = Ruleset::stock();
    let config = GameConfig::default();
    let mut serialized = serde_json::to_value(&config).unwrap();
    assert_eq!(serialized["map_profile"], "continents");
    serialized.as_object_mut().unwrap().remove("map_profile");
    let legacy: GameConfig = serde_json::from_value(serialized.clone()).unwrap();
    assert_eq!(legacy, config);
    assert_eq!(
        serde_json::to_vec(&new_game(&rules, legacy).unwrap()).unwrap(),
        serde_json::to_vec(&new_game(&rules, config).unwrap()).unwrap(),
    );
    serialized["map_profile"] = "unavailable".into();
    assert!(serde_json::from_value::<GameConfig>(serialized).is_err());

    for (map_profile, name) in [
        (MapProfile::ContinentsAndIslands, "continents-and-islands"),
        (MapProfile::Fractal, "fractal"),
        (MapProfile::SplinteredFractal, "splintered-fractal"),
        (MapProfile::Lakes, "lakes"),
        (MapProfile::SevenSeas, "seven-seas"),
        (MapProfile::SmallContinents, "small-continents"),
        (MapProfile::Primordial, "primordial"),
        (MapProfile::TiltedAxis, "tilted-axis"),
    ] {
        let config = GameConfig {
            map_profile,
            ..GameConfig::default()
        };
        let serialized = serde_json::to_value(&config).unwrap();
        assert_eq!(serialized["map_profile"], name);
        assert_eq!(
            serde_json::from_value::<GameConfig>(serialized).unwrap(),
            config
        );
    }
}

#[test]
fn map_random_seed_reproduces_geography_independently_of_game_random_seed() {
    let rules = Ruleset::stock();
    for map_profile in [
        MapProfile::ContinentsAndIslands,
        MapProfile::Fractal,
        MapProfile::SplinteredFractal,
        MapProfile::Lakes,
        MapProfile::SevenSeas,
        MapProfile::SmallContinents,
        MapProfile::Primordial,
        MapProfile::TiltedAxis,
    ] {
        assert_map_random_seed_reproduces_geography(&rules, map_profile);
    }
}

fn assert_map_random_seed_reproduces_geography(rules: &Ruleset, map_profile: MapProfile) {
    let options = GameConfig {
        seed: 0,
        map_seed: Some(0),
        map_profile,
        city_states: 0,
        world_age: WorldAge::Random,
        temperature: Temperature::Random,
        rainfall: Rainfall::Random,
        sea_level: SeaLevel::Random,
        resources: Resources::Random,
        ..GameConfig::default()
    };
    let baseline = new_game(rules, options.clone()).unwrap();
    let shared_map = new_game(
        rules,
        GameConfig {
            seed: 7,
            ..options.clone()
        },
    )
    .unwrap();
    let different_map = new_game(
        rules,
        GameConfig {
            seed: shared_map.seed,
            map_seed: Some(42),
            ..options.clone()
        },
    )
    .unwrap();

    let baseline_state = serde_json::to_value(&baseline).unwrap();
    let shared_map_state = serde_json::to_value(&shared_map).unwrap();
    let different_map_state = serde_json::to_value(&different_map).unwrap();
    for field in ["board", "cities", "units"] {
        assert!(
            baseline_state[field] == shared_map_state[field],
            "the Game Random Seed changed {field}"
        );
    }
    let mut baseline_geography = baseline_state["systems"]["geography"].clone();
    baseline_geography
        .as_object_mut()
        .unwrap()
        .remove("river_names");
    let mut shared_geography = shared_map_state["systems"]["geography"].clone();
    shared_geography
        .as_object_mut()
        .unwrap()
        .remove("river_names");
    assert_eq!(baseline_geography, shared_geography);
    for (plot, hazard) in &baseline.systems.environment.hazards {
        let matched = &shared_map.systems.environment.hazards[plot];
        assert_eq!(hazard.lowland, matched.lowland, "lowland {plot:?}");
        assert_eq!(hazard.volcano, matched.volcano, "volcano {plot:?}");
    }
    assert_eq!(
        baseline_state["world"]["camps"],
        shared_map_state["world"]["camps"]
    );
    assert_eq!(
        baseline.systems.npc.villages,
        shared_map.systems.npc.villages
    );
    assert_eq!(baseline.rng.map, shared_map.rng.map);
    assert_ne!(baseline.rng.gameplay, shared_map.rng.gameplay);
    assert_ne!(baseline.rng.policy, shared_map.rng.policy);

    assert!(
        shared_map_state["board"] != different_map_state["board"],
        "the Map Random Seed did not change the board"
    );
    assert_opening_gameplay_matches(&shared_map, &different_map);
    assert_eq!(shared_map.rng.policy, different_map.rng.policy);
    assert_eq!(
        shared_map_state["research_layout"],
        different_map_state["research_layout"]
    );

    let legacy = new_game(
        rules,
        GameConfig {
            map_seed: None,
            ..options
        },
    )
    .unwrap();
    let mut legacy_state = serde_json::to_value(&legacy).unwrap();
    assert!(
        legacy_state
            .as_object_mut()
            .unwrap()
            .insert("map_seed".into(), 0.into())
            .is_none()
    );
    assert!(
        legacy_state == baseline_state,
        "equal seeds should produce equal initial game state"
    );
}

#[test]
fn map_seed_provenance_round_trips_with_saved_rng_states() {
    let rules = Arc::new(Ruleset::stock());
    let config = GameConfig {
        map_seed: Some(0),
        ..GameConfig::default()
    };
    let config_json = serde_json::to_value(&config).unwrap();
    assert_eq!(config_json["map_seed"], 0);
    assert_eq!(
        serde_json::from_value::<GameConfig>(config_json).unwrap(),
        config
    );
    let mut game = new_game(&rules, config).unwrap();
    game.rng.map.next_u64();
    game.rng.gameplay.next_u64();
    game.rng.policy.next_u64();
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let resumed = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
    assert_eq!(resumed.game.map_seed, Some(0));
    assert_eq!(resumed.game.rng, sim.game.rng);
    assert_eq!(resumed.snapshot_json().unwrap(), snapshot);

    let snapshot_without_override = Simulator::new(
        rules.clone(),
        new_game(&rules, GameConfig::default()).unwrap(),
    )
    .unwrap()
    .snapshot_json()
    .unwrap();
    let legacy: serde_json::Value = serde_json::from_str(&snapshot_without_override).unwrap();
    assert!(legacy["game"].get("map_seed").is_none());
    assert_eq!(
        Simulator::from_snapshot_json(rules, &snapshot_without_override)
            .unwrap()
            .snapshot_json()
            .unwrap(),
        snapshot_without_override
    );
}

#[test]
fn terrain_options_compose_across_profiles_and_round_trip() {
    let rules = Arc::new(Ruleset::stock());
    for map_profile in [
        MapProfile::Continents,
        MapProfile::ContinentsAndIslands,
        MapProfile::Pangaea,
        MapProfile::IslandPlates,
        MapProfile::Fractal,
        MapProfile::SplinteredFractal,
        MapProfile::Terra,
        MapProfile::InlandSea,
        MapProfile::Lakes,
        MapProfile::SevenSeas,
        MapProfile::SmallContinents,
        MapProfile::Primordial,
        MapProfile::TiltedAxis,
    ] {
        let defaults = GameConfig {
            map_profile,
            ..GameConfig::default()
        };
        let baseline = new_game(&rules, defaults.clone()).unwrap();
        let config = GameConfig {
            world_age: WorldAge::New,
            temperature: Temperature::Hot,
            rainfall: Rainfall::Wet,
            ..defaults.clone()
        };
        let game = new_game(&rules, config).unwrap();
        assert_balanced_starts(&rules, &game, 7);
        assert_opening_gameplay_matches(&game, &baseline);
        assert_eq!(game.rng.policy, baseline.rng.policy);
        assert!(
            game.board
                .plots
                .iter()
                .any(|p| p.feature == Some(Feature::Marsh)
                    && p.original_vegetation == OriginalVegetation::Intact(VegetationKind::Marsh))
        );
        let snapshot = Simulator::new(rules.clone(), game)
            .unwrap()
            .snapshot_json()
            .unwrap();
        assert_eq!(
            Simulator::from_snapshot_json(rules.clone(), &snapshot)
                .unwrap()
                .snapshot_json()
                .unwrap(),
            snapshot
        );

        let random_options = GameConfig {
            world_age: WorldAge::Random,
            temperature: Temperature::Random,
            rainfall: Rainfall::Random,
            ..defaults
        };
        let first = new_game(&rules, random_options.clone()).unwrap();
        let second = new_game(&rules, random_options).unwrap();
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&second).unwrap()
        );
        assert_opening_gameplay_matches(&first, &baseline);
        assert_eq!(first.rng.policy, baseline.rng.policy);
    }
}

#[test]
fn sea_level_changes_land_area_and_preserves_profile_topology_and_starts() {
    let rules = Ruleset::stock();
    for map_profile in [
        MapProfile::Continents,
        MapProfile::ContinentsAndIslands,
        MapProfile::Pangaea,
        MapProfile::IslandPlates,
        MapProfile::Terra,
    ] {
        for seed in [1, 9, 42] {
            let mut land_counts = Vec::new();
            let mut stable_water_columns = vec![true; GameConfig::default().width as usize];
            for sea_level in [SeaLevel::Low, SeaLevel::Standard, SeaLevel::High] {
                let game = new_game(
                    &rules,
                    GameConfig {
                        map_profile,
                        sea_level,
                        seed,
                        world_age: WorldAge::New,
                        temperature: Temperature::Hot,
                        rainfall: Rainfall::Wet,
                        ..GameConfig::default()
                    },
                )
                .unwrap_or_else(|e| panic!("{map_profile:?}, {sea_level:?}, seed {seed}: {e}"));
                let components = land_components(&game.board);
                let land: usize = components.iter().sum();
                match map_profile {
                    MapProfile::Continents => {}
                    MapProfile::ContinentsAndIslands => {
                        assert!(game.board.wrap_x);
                        assert!(
                            components.len() >= 6
                                && components[1] * 4 >= land
                                && components[2] * 4 <= components[1],
                            "{sea_level:?}, seed {seed}: {components:?}"
                        );
                        for (x, water) in stable_water_columns.iter_mut().enumerate() {
                            *water &= game.board.plots[x..]
                                .iter()
                                .step_by(game.board.width as usize)
                                .all(is_water);
                        }
                    }
                    MapProfile::Pangaea => {
                        assert!(components[0] * 100 >= land * 95);
                        let width = game.board.width as usize;
                        assert!(game.board.plots[..width].iter().all(is_water));
                        assert!(
                            game.board.plots[game.board.plots.len() - width..]
                                .iter()
                                .all(is_water)
                        );
                    }
                    MapProfile::IslandPlates => {
                        assert!(components.len() >= 8 && components[0] * 4 <= land);
                    }
                    MapProfile::Terra => {
                        assert!(components.len() == 2 && components[0] > components[1]);
                    }
                    _ => unreachable!("this profile is covered by a separate Sea Level test"),
                }
                land_counts.push(land);
                assert_balanced_starts(&rules, &game, 7);
                assert_eq!(game.systems.environment.climate_phase, 0);
                assert!(game.systems.environment.emissions.is_empty());
            }
            if map_profile == MapProfile::ContinentsAndIslands {
                assert!(
                    stable_water_columns
                        .into_iter()
                        .filter(|water| *water)
                        .count()
                        >= 6
                );
            }
            assert!(
                land_counts[0] > land_counts[1] && land_counts[1] > land_counts[2],
                "{map_profile:?}, seed {seed}: {land_counts:?}"
            );
        }
    }
}

#[test]
fn random_sea_level_reproduces_one_of_the_explicit_profiles() {
    let rules = Arc::new(Ruleset::stock());
    for map_profile in [
        MapProfile::Continents,
        MapProfile::ContinentsAndIslands,
        MapProfile::Pangaea,
        MapProfile::IslandPlates,
        MapProfile::Fractal,
        MapProfile::SplinteredFractal,
        MapProfile::Terra,
        MapProfile::Lakes,
        MapProfile::SevenSeas,
        MapProfile::SmallContinents,
        MapProfile::Primordial,
        MapProfile::TiltedAxis,
    ] {
        let defaults = GameConfig {
            map_profile,
            temperature: Temperature::Random,
            rainfall: Rainfall::Random,
            ..GameConfig::default()
        };
        let snapshot = |sea_level| {
            let game = new_game(
                &rules,
                GameConfig {
                    sea_level,
                    ..defaults.clone()
                },
            )
            .unwrap();
            Simulator::new(rules.clone(), game)
                .unwrap()
                .snapshot_json()
                .unwrap()
        };
        let random = snapshot(SeaLevel::Random);
        assert_eq!(random, snapshot(SeaLevel::Random));
        assert!(
            [SeaLevel::Low, SeaLevel::Standard, SeaLevel::High]
                .into_iter()
                .any(|sea_level| snapshot(sea_level) == random)
        );
        assert_eq!(
            Simulator::from_snapshot_json(rules.clone(), &random)
                .unwrap()
                .snapshot_json()
                .unwrap(),
            random
        );
    }
}

#[test]
fn random_resources_reproduce_an_explicit_density() {
    let rules = Arc::new(Ruleset::stock());
    let defaults = GameConfig {
        map_profile: MapProfile::Pangaea,
        sea_level: SeaLevel::Random,
        temperature: Temperature::Random,
        rainfall: Rainfall::Random,
        ..GameConfig::default()
    };
    let snapshot = |resources| {
        let game = new_game(
            &rules,
            GameConfig {
                resources,
                ..defaults.clone()
            },
        )
        .unwrap();
        Simulator::new(rules.clone(), game)
            .unwrap()
            .snapshot_json()
            .unwrap()
    };
    let random = snapshot(Resources::Random);
    assert_eq!(random, snapshot(Resources::Random));
    assert!(
        [Resources::Sparse, Resources::Standard, Resources::Abundant]
            .into_iter()
            .any(|resources| snapshot(resources) == random)
    );
    assert_eq!(
        Simulator::from_snapshot_json(rules, &random)
            .unwrap()
            .snapshot_json()
            .unwrap(),
        random
    );
}

#[test]
fn cli_map_seed_accepts_u64_and_applies_only_to_new_games() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_c6-sim"))
            .args(args)
            .output()
            .unwrap()
    };
    let result = run(&[
        "--seed",
        "7",
        "--map-seed",
        "18446744073709551615",
        "--games",
        "2",
        "--action-budget",
        "0",
        "--json",
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let summary: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(summary["games"][0]["seed"], 7);
    assert_eq!(summary["games"][1]["seed"], 8);

    let invalid = run(&["--map-seed", "18446744073709551616"]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("invalid integer for --map-seed"));

    let load = run(&["--load", "unused.json", "--map-seed", "0"]);
    assert!(!load.status.success());
    assert!(String::from_utf8_lossy(&load.stderr).contains("--map-seed only applies to new games"));
}

#[test]
fn cli_selects_profiles_for_new_games() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_c6-sim"))
            .args(args)
            .output()
            .unwrap()
    };
    for profile in [
        "continents",
        "continents-and-islands",
        "pangaea",
        "island-plates",
        "fractal",
        "splintered-fractal",
        "terra",
        "inland-sea",
        "lakes",
        "seven-seas",
        "small-continents",
        "primordial",
        "tilted-axis",
    ] {
        let result = run(&["--map-profile", profile, "--turns", "1", "--json"]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(serde_json::from_slice::<serde_json::Value>(&result.stdout).is_ok());
    }
    let unknown = run(&["--map-profile", "unavailable"]);
    assert!(!unknown.status.success());
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("map profile must be"));
    let help = run(&["--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("continents-and-islands"));
    assert!(String::from_utf8_lossy(&help.stdout).contains("|fractal|splintered-fractal|"));
    assert!(String::from_utf8_lossy(&help.stdout).contains("|terra"));
    assert!(String::from_utf8_lossy(&help.stdout).contains("|inland-sea|lakes"));
    assert!(
        String::from_utf8_lossy(&help.stdout)
            .contains("|seven-seas|small-continents|primordial|tilted-axis")
    );
    let incompatible = run(&["--map-profile", "inland-sea", "--sea-level", "high"]);
    assert!(!incompatible.status.success());
    assert!(
        String::from_utf8_lossy(&incompatible.stderr)
            .contains("Inland Sea requires Standard Sea Level")
    );
    let load = run(&[
        "--load",
        "unused.json",
        "--map-profile",
        "continents-and-islands",
    ]);
    assert!(!load.status.success());
    assert!(
        String::from_utf8_lossy(&load.stderr).contains("--map-profile only applies to new games")
    );
}
