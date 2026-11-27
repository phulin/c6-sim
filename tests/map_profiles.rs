use c6_sim::{
    civilization::{Ability, CivilizationSelection, traits::Trait},
    engine::{Command as GameCommand, Error, Simulator},
    environment::{DisasterIntensity, VolcanoActivity, init_game, volcano_activity},
    geography::{natural_wonder_at, volcano_profile},
    hex::{Board, HexGeometry},
    ids::{PlayerId, PlotId},
    model::{
        Feature, Game, MapSize, OriginalVegetation, PlayerKind, Plot, Terrain, Unit, VegetationKind,
    },
    query::{can_enter, is_passable_land, is_water, movement_capabilities, tile_yields},
    rng::Rng,
    rules::{ResourceClass, Ruleset},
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
use opening_name_draws::assert_opening_gameplay_matches;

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
        .find(|unit| unit.kind == "settler")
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
            civilization: "america".into(),
            leader: "teddy_roosevelt".into(),
        },
        CivilizationSelection {
            civilization: "japan".into(),
            leader: "hojo_tokimune".into(),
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
            .find(|(_, unit)| unit.owner == actor && unit.kind == "warrior")
            .unwrap();
        assert_eq!(unit.plot, warrior);
    }
    for (plot, resource) in [
        (456, Some("horses")),
        (459, Some("copper")),
        (500, Some("iron")),
        (502, None),
        (545, None),
        (641, Some("horses")),
        (646, Some("iron")),
        (732, None),
    ] {
        assert_eq!(
            game.board.get(PlotId(plot)).unwrap().resource.as_deref(),
            resource
        );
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
                player.civilization.as_str(),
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
        ("america", "teddy_roosevelt"),
        ("japan", "hojo_tokimune"),
        ("arabia", "saladin"),
        ("brazil", "pedro_ii"),
        ("canada", "wilfrid_laurier"),
        ("england", "victoria"),
        ("france", "catherine_de_medici"),
        ("germany", "frederick_barbarossa"),
    ]
    .map(|(civilization, leader)| CivilizationSelection {
        civilization: civilization.into(),
        leader: leader.into(),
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
fn fractal_profiles_vary_landmass_sizes_and_splintered_has_more_shoreline() {
    let rules = Ruleset::stock();
    let seeds = [0, 1, 2, 5, 9, 13, 21, 34, 42, 91];
    let mut fractal_largest_shares = Vec::new();
    let mut coastal_shares = [0; 2];
    let mut maps_crossing_seam = [0; 2];
    for seed in seeds {
        for (i, map_profile) in [MapProfile::Fractal, MapProfile::SplinteredFractal]
            .into_iter()
            .enumerate()
        {
            let game = new_game(
                &rules,
                GameConfig {
                    seed,
                    map_profile,
                    ..GameConfig::default()
                },
            )
            .unwrap_or_else(|error| panic!("{map_profile:?}, seed {seed}: {error}"));
            assert_balanced_starts(&rules, &game, 7);
            let board = &game.board;
            assert!(board.wrap_x);
            assert!(board.plots.iter().any(|p| p.terrain == Terrain::Ocean));
            let landmasses = land_components(board);
            let total_land: usize = landmasses.iter().sum();
            if map_profile == MapProfile::Fractal {
                fractal_largest_shares.push(landmasses[0] * 100 / total_land);
            }
            let coastal_land = board
                .ids()
                .filter(|&p| {
                    !is_water(board.get(p).unwrap())
                        && board
                            .neighbors(p)
                            .iter()
                            .any(|&n| is_water(board.get(n).unwrap()))
                })
                .count();
            coastal_shares[i] += coastal_land * 100 / total_land;
            maps_crossing_seam[i] += usize::from((0..board.height).any(|row| {
                let west = PlotId(row * board.width);
                let east = PlotId(west.0 + board.width - 1);
                board.neighbors(west).contains(&east)
                    && !is_water(board.get(west).unwrap())
                    && !is_water(board.get(east).unwrap())
            }));
        }
    }
    let variation =
        fractal_largest_shares.iter().max().unwrap() - fractal_largest_shares.iter().min().unwrap();
    assert!(variation >= 20, "{fractal_largest_shares:?}");
    assert!(
        coastal_shares[1] > coastal_shares[0] + 8 * seeds.len(),
        "{coastal_shares:?}"
    );
    assert!(maps_crossing_seam.iter().all(|&count| count >= 2));
}

#[test]
fn primordial_varies_mainland_sizes_and_offshore_islands() {
    let rules = Ruleset::stock();
    let seeds = [0, 1, 2, 5, 9, 13, 21, 34, 42, 91];
    let mut mainland_shares = Vec::new();
    let mut islands_per_map = Vec::new();
    for seed in seeds {
        let generate = |map_profile| {
            new_game(
                &rules,
                GameConfig {
                    map_seed: Some(seed),
                    map_profile,
                    natural_wonder_pool: Some(Vec::new()),
                    ..GameConfig::default()
                },
            )
            .unwrap_or_else(|error| panic!("{map_profile:?}, seed {seed}: {error}"))
        };
        let game = generate(MapProfile::Primordial);
        let fractal = generate(MapProfile::Fractal);
        assert_balanced_starts(&rules, &game, 7);
        let board = &game.board;
        assert!(board.wrap_x);
        assert!(board.plots.iter().any(|p| p.terrain == Terrain::Ocean));
        assert!(
            board
                .plots
                .iter()
                .zip(&fractal.board.plots)
                .any(|(a, b)| is_water(a) != is_water(b)),
            "seed {seed}"
        );
        let components = land_components(board);
        let land: usize = components.iter().sum();
        mainland_shares.push(components[0] * 100 / land);
        islands_per_map.push(
            components
                .iter()
                .skip(1)
                .filter(|&&size| size >= 2 && size * 10 < land)
                .count(),
        );
    }
    let min = mainland_shares.iter().min().unwrap();
    let max = mainland_shares.iter().max().unwrap();
    assert!(max - min >= 15, "{mainland_shares:?}");
    assert!(
        islands_per_map.iter().filter(|&&count| count > 0).count() > seeds.len() / 2,
        "{islands_per_map:?}"
    );
    islands_per_map.sort_unstable();
    islands_per_map.dedup();
    assert!(islands_per_map.len() > 1);
}

#[test]
fn fractal_and_primordial_sea_level_moves_the_waterline_and_keeps_balanced_starts() {
    let rules = Ruleset::stock();
    for map_profile in [
        MapProfile::Fractal,
        MapProfile::SplinteredFractal,
        MapProfile::Primordial,
    ] {
        for seed in [0, 1, 9, 42] {
            let [low, standard, high] =
                [SeaLevel::Low, SeaLevel::Standard, SeaLevel::High].map(|sea_level| {
                    let game = new_game(
                        &rules,
                        GameConfig {
                            seed,
                            map_profile,
                            sea_level,
                            natural_wonder_pool: Some(Vec::new()),
                            ..GameConfig::default()
                        },
                    )
                    .unwrap_or_else(|error| {
                        panic!("{map_profile:?}, {sea_level:?}, seed {seed}: {error}")
                    });
                    assert_balanced_starts(&rules, &game, 7);
                    game.board.plots.iter().map(is_water).collect::<Vec<_>>()
                });
            for (lower, higher) in [(&low, &standard), (&standard, &high)] {
                assert!(lower.iter().zip(higher).all(|(a, b)| !a || *b));
                let flooded = lower
                    .iter()
                    .zip(higher)
                    .filter(|(a, b)| !**a && **b)
                    .count();
                assert!((lower.len() * 9..=lower.len() * 11).contains(&(flooded * 100)));
            }
        }
    }
}

#[test]
fn seeded_profiles_have_distinct_topology_and_preserve_balanced_starts() {
    let rules = Ruleset::stock();
    for seed in [1, 9, 42] {
        let pangaea = new_game(
            &rules,
            GameConfig {
                seed,
                map_profile: MapProfile::Pangaea,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let island_plates = new_game(
            &rules,
            GameConfig {
                seed,
                map_profile: MapProfile::IslandPlates,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let pangaea_sizes = land_components(&pangaea.board);
        let island_sizes = land_components(&island_plates.board);
        assert!(
            pangaea_sizes[0] * 100 >= pangaea_sizes.iter().sum::<usize>() * 95,
            "seed {seed}: {pangaea_sizes:?}"
        );
        assert!(
            island_sizes.len() >= 4 && island_sizes[0] * 4 <= island_sizes.iter().sum::<usize>(),
            "seed {seed}: {island_sizes:?}"
        );
        for game in [&pangaea, &island_plates] {
            assert!(game.board.plots.iter().any(|p| p.terrain == Terrain::Coast));
            assert!(game.board.plots.iter().any(|p| p.terrain == Terrain::Ocean));
            assert_balanced_starts(&rules, game, 7);
        }
    }
}

#[test]
fn profiles_use_only_the_map_stream_and_generated_games_round_trip() {
    let rules = Arc::new(Ruleset::stock());
    let base_config = GameConfig {
        city_states: 0,
        ..GameConfig::default()
    };
    let base = new_game(&rules, base_config.clone()).unwrap();
    for map_profile in [
        MapProfile::ContinentsAndIslands,
        MapProfile::Pangaea,
        MapProfile::IslandPlates,
        MapProfile::Terra,
        MapProfile::InlandSea,
        MapProfile::Lakes,
        MapProfile::SevenSeas,
        MapProfile::SmallContinents,
    ] {
        let config = GameConfig {
            map_profile,
            ..base_config.clone()
        };
        let first = new_game(&rules, config.clone()).unwrap();
        let again = new_game(&rules, config.clone()).unwrap();
        let shared_map = new_game(
            &rules,
            GameConfig {
                seed: 7,
                map_seed: Some(config.seed),
                ..config.clone()
            },
        )
        .unwrap();
        let different_seed = new_game(&rules, GameConfig { seed: 7, ..config }).unwrap();
        assert_opening_gameplay_matches(&first, &base);
        assert_eq!(first.rng.policy, base.rng.policy);
        assert_ne!(first.rng.map, base.rng.map);
        assert_eq!(first.research_layout, base.research_layout);
        assert_eq!(first.rng.map, shared_map.rng.map);
        assert_eq!(
            serde_json::to_vec(&first.board).unwrap(),
            serde_json::to_vec(&shared_map.board).unwrap()
        );
        assert!(
            first
                .board
                .plots
                .iter()
                .zip(&different_seed.board.plots)
                .any(|(a, b)| is_water(a) != is_water(b))
        );
        let initial = Simulator::new(rules.clone(), first)
            .unwrap()
            .snapshot_json()
            .unwrap();
        let repeat = Simulator::new(rules.clone(), again)
            .unwrap()
            .snapshot_json()
            .unwrap();
        assert_eq!(initial, repeat);
        let restored = Simulator::from_snapshot_json(rules.clone(), &initial).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), initial);
    }
}

#[test]
fn seven_seas_has_several_navigable_saltwater_basins_with_a_connected_mainland() {
    let rules = Ruleset::stock();
    for (width, height, major_players, city_states) in
        [(8, 8, 1, 0), (17, 8, 2, 0), (36, 24, 4, 3), (74, 46, 6, 9)]
    {
        for seed in [1, 9, 42] {
            let game = new_game(
                &rules,
                GameConfig {
                    map_profile: MapProfile::SevenSeas,
                    width,
                    height,
                    major_players,
                    city_states,
                    seed,
                    ..GameConfig::default()
                },
            )
            .unwrap_or_else(|err| panic!("{width}x{height}, seed {seed}: {err}"));
            let board = &game.board;
            assert!(board.wrap_x);
            let basins = connected_components(board, is_water);
            assert!(basins.iter().flatten().all(|p| {
                let row = p.0 / width;
                row > 0 && row + 1 < height
            }));
            let seas: Vec<_> = basins.iter().filter(|basin| basin.len() > 9).collect();
            assert!(seas.len() >= if width >= 36 { 4 } else { 2 });
            for sea in &seas {
                assert!(sea.iter().any(|&p| {
                    board.get(p).unwrap().terrain == Terrain::Coast
                        && !c6_sim::geography::has_freshwater(&game, p)
                }));
            }
            if width >= 36 {
                assert!(
                    seas.iter()
                        .filter(|sea| sea
                            .iter()
                            .any(|&p| { board.get(p).unwrap().terrain == Terrain::Ocean }))
                        .count()
                        >= 2
                );
            }
            let land = land_components(board);
            assert!(land[0] * 2 > board.plots.len());
            assert!(land[0] * 100 >= land.iter().sum::<usize>() * 95);
            assert_balanced_starts(&rules, &game, (major_players + city_states) as usize);
        }
    }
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
fn lakes_encloses_dispersed_basins_inside_a_playable_wrapping_landmass() {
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
                    map_profile: MapProfile::Lakes,
                    width,
                    height,
                    major_players,
                    city_states,
                    seed,
                    ..GameConfig::default()
                },
            )
            .unwrap_or_else(|error| panic!("{width}x{height}, seed {seed}: {error}"));
            let board = &game.board;
            assert!(board.wrap_x);
            let shore = |id| board.get(id).unwrap().terrain == Terrain::Coast;
            let basins = connected_components(board, is_water);
            assert!(basins.len() >= 2);
            assert!(basins.iter().flatten().all(|&p| {
                let row = p.0 / width;
                row > 0 && row + 1 < height && shore(p)
            }));
            assert!(basins.iter().any(|basin| basin.len() <= 9));
            if width >= 36 {
                assert!(basins.iter().filter(|basin| basin.len() > 9).count() >= 2);
                assert!(basins.iter().filter(|basin| basin.len() <= 9).count() >= 2);
            }
            let land = land_components(board);
            assert!(land[0] * 3 > board.plots.len() * 2);
            assert!(land[0] * 100 >= land.iter().sum::<usize>() * 95);
            assert_balanced_starts(&rules, &game, (major_players + city_states) as usize);
        }
    }
}

#[test]
fn lakes_sea_level_expands_the_same_basins_and_keeps_balanced_starts() {
    let rules = Ruleset::stock();
    for seed in [1, 9, 42] {
        let boards = [SeaLevel::Low, SeaLevel::Standard, SeaLevel::High].map(|sea_level| {
            let game = new_game(
                &rules,
                GameConfig {
                    map_profile: MapProfile::Lakes,
                    sea_level,
                    seed,
                    natural_wonder_pool: Some(Vec::new()),
                    ..GameConfig::default()
                },
            )
            .unwrap_or_else(|error| panic!("{sea_level:?}, seed {seed}: {error}"));
            assert_balanced_starts(&rules, &game, 7);
            assert!(land_components(&game.board)[0] > game.board.plots.len() / 2);
            let basins = connected_components(&game.board, is_water);
            assert!(basins.iter().any(|basin| basin.len() > 9));
            assert!(basins.iter().any(|basin| basin.len() <= 9));
            game.board
        });
        for pair in boards.windows(2) {
            let [lower, higher] = pair else {
                unreachable!()
            };
            assert_eq!(
                connected_components(lower, is_water).len(),
                connected_components(higher, is_water).len(),
            );
            assert!(
                lower
                    .plots
                    .iter()
                    .zip(&higher.plots)
                    .all(|(a, b)| !is_water(a) || is_water(b))
            );
            assert!(
                lower
                    .plots
                    .iter()
                    .zip(&higher.plots)
                    .any(|(a, b)| !is_water(a) && is_water(b))
            );
        }
    }
}

#[test]
fn generated_coastal_lowlands_fill_a_map_wide_quota() {
    let rules = Ruleset::stock();
    let mut elevations = BTreeSet::new();
    for map_profile in [
        MapProfile::Continents,
        MapProfile::InlandSea,
        MapProfile::Lakes,
        MapProfile::SevenSeas,
        MapProfile::SmallContinents,
    ] {
        let game = new_game(
            &rules,
            GameConfig {
                map_seed: Some(42),
                map_profile,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let coast = eligible_coastal_land(&game);
        let mut lowland_count = 0;
        for (&id, hazard) in &game.systems.environment.hazards {
            if let Some(elevation) = hazard.lowland {
                assert!(coast.contains(&id), "{map_profile:?}/{id:?}");
                elevations.insert(elevation);
                lowland_count += 1;
            }
        }
        assert_eq!(
            lowland_count,
            (coast.len() as f64 * 0.45).round() as usize,
            "{map_profile:?}"
        );
    }
    assert_eq!(elevations, [1, 2, 3].into());
}

fn eligible_coastal_land(game: &Game) -> BTreeSet<PlotId> {
    let board = &game.board;
    let seas: BTreeSet<_> = connected_components(board, is_water)
        .into_iter()
        .filter(|basin| basin.len() > 9)
        .flatten()
        .collect();
    board
        .ids()
        .filter(|&id| {
            let tile = board.get(id).unwrap();
            is_passable_land(tile)
                && !tile.hills
                && natural_wonder_at(game, id).is_none()
                && board.neighbors(id).iter().any(|n| seas.contains(n))
        })
        .collect()
}

#[test]
fn primordial_has_more_eligible_hazards_at_any_disaster_intensity() {
    let rules = Ruleset::stock();
    let mut ordinary_volcano_counts = [0; 2];
    for seed in [1, 9, 42, 91] {
        let generate = |disaster_intensity| {
            new_game(
                &rules,
                GameConfig {
                    map_seed: Some(seed),
                    map_profile: MapProfile::Primordial,
                    disaster_intensity,
                    ..GameConfig::default()
                },
            )
            .unwrap()
        };
        let game = generate(DisasterIntensity::Minimal);
        let hyperreal = generate(DisasterIntensity::Hyperreal);
        let environment = &game.systems.environment;
        assert_eq!(environment.disaster_intensity, DisasterIntensity::Minimal);
        assert_eq!(
            hyperreal.systems.environment.disaster_intensity,
            DisasterIntensity::Hyperreal
        );
        assert_eq!(
            serde_json::to_value(&game.board).unwrap(),
            serde_json::to_value(&hyperreal.board).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&environment.hazards).unwrap(),
            serde_json::to_value(&hyperreal.systems.environment.hazards).unwrap()
        );

        // Reapply default hazard generation on the same terrain to isolate the
        // density effect from differences in coastline and mountain counts.
        let mut ordinary = game.clone();
        init_game(&mut ordinary);
        let coast = eligible_coastal_land(&game);
        let mut lowlands = [0; 2];
        for (&id, hazard) in &environment.hazards {
            let default_hazard = &ordinary.systems.environment.hazards[&id];
            if let Some(level) = hazard.lowland {
                assert!(coast.contains(&id), "seed {seed}, lowland {id:?}");
                assert!((1..=3).contains(&level));
                lowlands[1] += 1;
            }
            if default_hazard.lowland.is_some() {
                assert_eq!(hazard.lowland, default_hazard.lowland);
                lowlands[0] += 1;
            }
            if hazard.volcano && volcano_profile(&game, id).is_none() {
                let p = game.board.get(id).unwrap();
                assert_eq!(p.terrain, Terrain::Mountain);
                assert!(p.feature.is_none() && p.resource.is_none());
                assert!(natural_wonder_at(&game, id).is_none());
                assert!(!game.world.camps.contains_key(&id));
                assert!(!game.systems.npc.villages.contains(&id));
                assert_eq!(volcano_activity(&game, id), Some(VolcanoActivity::Dormant));
                ordinary_volcano_counts[1] += 1;
            }
            if default_hazard.volcano && volcano_profile(&game, id).is_none() {
                ordinary_volcano_counts[0] += 1;
            }
        }
        assert!(lowlands[1] > lowlands[0], "seed {seed}, {lowlands:?}");
    }
    assert!(
        ordinary_volcano_counts[1] > ordinary_volcano_counts[0],
        "{ordinary_volcano_counts:?}"
    );
}

#[test]
fn lakes_use_existing_freshwater_and_shallow_water_navigation() {
    use c6_sim::geography::has_freshwater;
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            map_profile: MapProfile::Lakes,
            natural_wonder_pool: Some(Vec::new()),
            ..GameConfig::default()
        },
    )
    .unwrap();
    let board = &game.board;
    let basins = connected_components(board, is_water);
    let sea = &basins[0];
    let lake = basins.iter().find(|basin| basin.len() <= 9).unwrap();
    assert!(sea.len() > 9);
    let dry_shore = |basin: &[PlotId]| {
        board
            .ids()
            .find(|&p| {
                let plot = board.get(p).unwrap();
                let neighbors = board.neighbors(p);
                is_passable_land(plot)
                    && !plot.river
                    && std::iter::once(p)
                        .chain(neighbors.iter().copied())
                        .all(|id| board.get(id).unwrap().feature != Some(Feature::Oasis))
                    && neighbors.iter().any(|n| basin.contains(n))
                    && neighbors
                        .iter()
                        .all(|&n| !is_water(board.get(n).unwrap()) || basin.contains(&n))
            })
            .unwrap()
    };
    assert!(has_freshwater(&game, dry_shore(lake)));
    assert!(!has_freshwater(&game, dry_shore(sea)));

    let interior = sea
        .iter()
        .copied()
        .find(|&p| board.neighbors(p).iter().all(|n| sea.contains(n)))
        .unwrap();
    let origin = board.neighbors(interior)[0];
    let galley = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: "galley".into(),
        plot: origin,
        ..Unit::default()
    });
    assert!(
        !movement_capabilities(&rules, &game, galley)
            .unwrap()
            .can_enter_ocean
    );
    assert!(can_enter(&rules, &game, galley, interior));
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
fn inland_sea_rejects_alternate_sea_levels() {
    let rules = Ruleset::stock();
    let config = GameConfig {
        map_profile: MapProfile::InlandSea,
        ..GameConfig::default()
    };
    let encoded = serde_json::to_value(&config).unwrap();
    assert_eq!(encoded["map_profile"], "inland-sea");
    assert_eq!(
        serde_json::from_value::<GameConfig>(encoded).unwrap(),
        config
    );
    for sea_level in [SeaLevel::Low, SeaLevel::High, SeaLevel::Random] {
        let error = new_game(
            &rules,
            GameConfig {
                sea_level,
                ..config.clone()
            },
        )
        .unwrap_err();
        assert_eq!(error, "Inland Sea requires Standard Sea Level");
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
        .find(|(_, u)| u.owner == actor && u.kind == "warrior")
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
            technology: "pottery".into(),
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
fn terra_preserves_kupes_ocean_start_with_a_reachable_mainland() {
    let rules = Ruleset::stock();
    let roster = [("maori", "kupe"), ("rome", "trajan")].map(|(civilization, leader)| {
        CivilizationSelection {
            civilization: civilization.into(),
            leader: leader.into(),
        }
    });
    let mut land_rules = rules.clone();
    land_rules
        .leaders
        .get_mut("kupe")
        .unwrap()
        .abilities
        .retain(|a| !matches!(a, Ability::Rule(Trait::Kupe)));
    let config = GameConfig {
        map_profile: MapProfile::Terra,
        major_players: 2,
        ..GameConfig::default()
    };
    let game = new_game_with_roster(&rules, config.clone(), &roster).unwrap();
    let land_game = new_game_with_roster(&land_rules, config, &roster).unwrap();
    assert_opening_gameplay_matches(&game, &land_game);
    assert_eq!(game.rng.map, land_game.rng.map);
    assert_eq!(game.rng.policy, land_game.rng.policy);
    let components = connected_landmasses(&game.board);
    let mainland = &components[0];
    let mut kupe_settler = None;
    for (id, unit) in game.units.iter() {
        let player = game.players.get(unit.owner).unwrap();
        if player.leader == "kupe" {
            assert!(unit.embarked);
            assert_eq!(game.board.get(unit.plot).unwrap().terrain, Terrain::Ocean);
            assert!(mainland.contains(&land_game.units.get(id).unwrap().plot));
            if unit.kind == "settler" {
                kupe_settler = Some((id, unit.plot));
            }
        } else if player.kind == PlayerKind::Major {
            assert!(mainland.contains(&unit.plot));
        }
    }
    let (settler, ocean) = kupe_settler.unwrap();
    let mut frontier = VecDeque::from([ocean]);
    let mut visited = vec![false; game.board.plots.len()];
    visited[ocean.0 as usize] = true;
    let mut reachable = false;
    while let Some(p) = frontier.pop_front() {
        for n in game.board.neighbors(p) {
            if game.board.has_cliff(p, n) || !can_enter(&rules, &game, settler, n) {
                continue;
            }
            let plot = game.board.get(n).unwrap();
            if mainland.contains(&n)
                && is_passable_land(plot)
                && game
                    .cities
                    .iter()
                    .all(|(_, c)| game.board.distance(c.plot, n).unwrap() >= 4)
            {
                reachable = true;
            }
            if is_water(plot) && !std::mem::replace(&mut visited[n.0 as usize], true) {
                frontier.push_back(n);
            }
        }
    }
    assert!(
        reachable,
        "Kupe can sail to an eligible mainland landing plot"
    );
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
fn ordinary_polar_ice_preserves_waterways_and_starting_areas() {
    let rules = Ruleset::stock();
    let mut iced_coast = 0;
    let mut iced_ocean = 0;
    let mut iced_hemispheres = BTreeSet::new();
    for map_profile in [
        MapProfile::Continents,
        MapProfile::ContinentsAndIslands,
        MapProfile::Pangaea,
        MapProfile::IslandPlates,
        MapProfile::Fractal,
        MapProfile::SplinteredFractal,
        MapProfile::Terra,
        MapProfile::SmallContinents,
        MapProfile::Primordial,
    ] {
        let game = new_game(
            &rules,
            GameConfig {
                map_profile,
                map_seed: Some(42),
                width: 48,
                height: 32,
                major_players: 2,
                city_states: 2,
                ..GameConfig::default()
            },
        )
        .unwrap_or_else(|error| panic!("{map_profile:?}: {error}"));
        assert_balanced_starts(&rules, &game, 4);
        let board = &game.board;
        assert!(board.wrap_x);
        let ice: BTreeSet<_> = board
            .ids()
            .filter(|&id| board.get(id).unwrap().feature == Some(Feature::Ice))
            .collect();
        assert!(!ice.is_empty(), "{map_profile:?}");
        for &id in &ice {
            let row = i64::from(id.0 / board.width);
            let latitude = (2 * row - i64::from(board.height - 1)).unsigned_abs() * 100
                / u64::from(board.height - 1);
            assert!(latitude > 88, "{map_profile:?} {id:?}");
            iced_hemispheres.insert(row < i64::from(board.height / 2));
            let plot = board.get(id).unwrap();
            assert!(plot.resource.is_none() && natural_wonder_at(&game, id).is_none());
            match plot.terrain {
                Terrain::Coast => iced_coast += 1,
                Terrain::Ocean => iced_ocean += 1,
                other => panic!("{map_profile:?} ice on {other:?}"),
            }
        }
        for basin in connected_components(board, is_water) {
            if basin.len() <= 9
                && basin
                    .iter()
                    .all(|&id| board.get(id).unwrap().terrain == Terrain::Coast)
            {
                assert!(basin.iter().all(|id| !ice.contains(id)), "{map_profile:?}");
            }
        }

        // Compare open-water components before and after ice, excluding
        // impassable wonder tiles in both. Compare actual memberships so
        // losing a basin and splitting another cannot cancel out.
        let mut water_board = board.clone();
        for wonder in game.systems.geography.wonders.values() {
            if !c6_sim::geography::definition(wonder.kind).passable {
                for &id in &wonder.tiles {
                    water_board.get_mut(id).unwrap().terrain = Terrain::Mountain;
                }
            }
        }
        for coast_only in [false, true] {
            let eligible =
                |tile: &Plot| is_water(tile) && (!coast_only || tile.terrain == Terrain::Coast);
            let before: BTreeSet<_> = connected_components(&water_board, eligible)
                .into_iter()
                .map(|component| {
                    component
                        .into_iter()
                        .filter(|id| !ice.contains(id))
                        .collect::<BTreeSet<_>>()
                })
                .collect();
            let after: BTreeSet<_> = connected_components(&water_board, |tile| {
                eligible(tile) && tile.feature != Some(Feature::Ice)
            })
            .into_iter()
            .map(|component| component.into_iter().collect::<BTreeSet<_>>())
            .collect();
            assert_eq!(before, after, "{map_profile:?} coast_only={coast_only}");
            for land in board
                .ids()
                .filter(|&id| is_passable_land(board.get(id).unwrap()))
            {
                let mut approaches = board
                    .neighbors(land)
                    .into_iter()
                    .filter(|&water| {
                        eligible(water_board.get(water).unwrap()) && !board.has_cliff(land, water)
                    })
                    .peekable();
                if approaches.peek().is_some() {
                    assert!(
                        approaches.any(|water| !ice.contains(&water)),
                        "{map_profile:?} coast_only={coast_only} land={land:?}"
                    );
                }
            }
        }
    }
    assert!(iced_coast > 0 && iced_ocean > 0);
    assert_eq!(iced_hemispheres, BTreeSet::from([false, true]));
}

#[test]
fn ordinary_polar_ice_uses_temperature_and_skips_enclosed_sea_profiles() {
    let rules = Ruleset::stock();
    let generate = |map_profile, temperature| {
        new_game(
            &rules,
            GameConfig {
                map_profile,
                temperature,
                map_seed: Some(42),
                width: 48,
                height: 32,
                major_players: 2,
                city_states: 0,
                ..GameConfig::default()
            },
        )
        .unwrap_or_else(|error| panic!("{map_profile:?} {temperature:?}: {error}"))
    };
    let ice = |game: &Game| {
        game.board
            .ids()
            .filter(|&id| game.board.get(id).unwrap().feature == Some(Feature::Ice))
            .collect::<BTreeSet<_>>()
    };
    let cold = ice(&generate(MapProfile::Pangaea, Temperature::Cold));
    let standard = ice(&generate(MapProfile::Pangaea, Temperature::Standard));
    let hot = ice(&generate(MapProfile::Pangaea, Temperature::Hot));
    assert!(!hot.is_empty() && hot.len() < standard.len() && standard.len() < cold.len());
    let random = ice(&generate(MapProfile::Pangaea, Temperature::Random));
    assert!([cold, standard, hot].contains(&random));

    for profile in [
        MapProfile::InlandSea,
        MapProfile::Lakes,
        MapProfile::SevenSeas,
    ] {
        assert!(
            ice(&generate(profile, Temperature::Cold)).is_empty(),
            "{profile:?}"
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
fn resource_density_scales_all_three_classes_across_map_profiles() {
    let mut rules = Ruleset::stock();
    // Compare deposition on the same starting sites. Resource start biases can
    // otherwise change which plots the setup process balances.
    for civilization in rules.civilizations.values_mut() {
        civilization.start_biases.clear();
    }
    for map_profile in [
        MapProfile::Continents,
        MapProfile::ContinentsAndIslands,
        MapProfile::Pangaea,
        MapProfile::IslandPlates,
        MapProfile::Terra,
        MapProfile::SevenSeas,
        MapProfile::SmallContinents,
        MapProfile::TiltedAxis,
    ] {
        let mut counts = [[0; 3]; 3];
        for seed in [1, 42] {
            let generate = |resources| {
                new_game(
                    &rules,
                    GameConfig {
                        seed,
                        map_profile,
                        resources,
                        sea_level: SeaLevel::Low,
                        world_age: WorldAge::New,
                        temperature: Temperature::Hot,
                        rainfall: Rainfall::Wet,
                        ..GameConfig::default()
                    },
                )
                .unwrap()
            };
            let sparse = generate(Resources::Sparse);
            let standard = generate(Resources::Standard);
            let abundant = generate(Resources::Abundant);
            for (game, class_counts) in [&sparse, &standard, &abundant].into_iter().zip(&mut counts)
            {
                assert_balanced_starts(&rules, game, 7);
                assert_eq!(game.board.river_edges, standard.board.river_edges);
                assert_opening_gameplay_matches(game, &standard);
                assert_eq!(game.rng.policy, standard.rng.policy);
                for (id, plot) in game.board.ids().zip(&game.board.plots) {
                    if plot.feature == Some(Feature::Floodplains) {
                        assert!(game.board.has_river(id));
                        assert!(!plot.hills && plot.resource.is_none() && plot.city.is_none());
                        assert!(!game.systems.npc.villages.contains(&id));
                        assert!(c6_sim::geography::natural_wonder_at(game, id).is_none());
                    }
                    if let Some(key) = plot.resource.as_deref() {
                        let resource = &rules.resources[key];
                        assert!(resource.can_generate_on(plot));
                        let class = match resource.class {
                            ResourceClass::Bonus => 0,
                            ResourceClass::Luxury => 1,
                            ResourceClass::Strategic => 2,
                        };
                        class_counts[class] += 1;
                    }
                }
            }
            for id in standard.board.ids() {
                let baseline = &standard.board.get(id).unwrap().resource;
                let sparse_deposit = &sparse.board.get(id).unwrap().resource;
                if sparse_deposit.is_some() {
                    assert_eq!(sparse_deposit, baseline);
                }
                if baseline.is_some() {
                    assert_eq!(&abundant.board.get(id).unwrap().resource, baseline);
                }
            }
        }
        for class in 0..3 {
            assert!(
                counts[0][class] < counts[1][class] && counts[1][class] < counts[2][class],
                "{map_profile:?}, class {class}: {counts:?}"
            );
        }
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
fn map_options_deserialize_defaults_and_reject_invalid_values() {
    let defaults = GameConfig::default();
    let serialized = serde_json::to_value(&defaults).unwrap();
    let legacy = serde_json::from_value::<GameConfig>(serialized.clone()).unwrap();
    assert_eq!(legacy, defaults);
    let config = GameConfig {
        world_age: WorldAge::New,
        temperature: Temperature::Random,
        rainfall: Rainfall::Wet,
        sea_level: SeaLevel::High,
        resources: Resources::Sparse,
        ..defaults
    };
    let selected = serde_json::to_value(&config).unwrap();
    for (key, expected) in [
        ("world_age", "new"),
        ("temperature", "random"),
        ("rainfall", "wet"),
        ("sea_level", "high"),
        ("resources", "sparse"),
    ] {
        assert!(serialized.get(key).is_none());
        assert_eq!(selected[key], expected);
        let mut invalid = selected.clone();
        invalid[key] = "unavailable".into();
        assert!(serde_json::from_value::<GameConfig>(invalid).is_err());
    }
    assert_eq!(
        serde_json::from_value::<GameConfig>(selected).unwrap(),
        config
    );
}

#[test]
fn cli_map_options_apply_only_to_new_games() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_c6-sim"))
            .args(args)
            .output()
            .unwrap()
    };
    let result = run(&[
        "--map-profile",
        "pangaea",
        "--world-age",
        "new",
        "--temperature",
        "hot",
        "--rainfall",
        "wet",
        "--sea-level",
        "low",
        "--resources",
        "abundant",
        "--turns",
        "1",
        "--json",
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(serde_json::from_slice::<serde_json::Value>(&result.stdout).is_ok());

    for (flag, name) in [
        ("--world-age", "world age"),
        ("--temperature", "temperature"),
        ("--rainfall", "rainfall"),
        ("--sea-level", "sea level"),
        ("--resources", "resources"),
    ] {
        let unknown = run(&[flag, "unavailable"]);
        assert!(!unknown.status.success());
        assert!(String::from_utf8_lossy(&unknown.stderr).contains(&format!("{name} must be")));
        let load = run(&["--load", "unused.json", flag, "standard"]);
        assert!(!load.status.success());
        assert!(
            String::from_utf8_lossy(&load.stderr)
                .contains(&format!("{flag} only applies to new games"))
        );
    }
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
