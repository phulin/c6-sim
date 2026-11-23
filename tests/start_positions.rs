use c6_sim::{
    Simulator,
    civilization::{CivilizationSelection, StartBias, StartBiasTier},
    ids::PlotId,
    model::{Feature, Game, PlayerKind, Terrain},
    query::{is_passable_land, is_water, tile_yields},
    rules::{ResourceClass, Ruleset},
    setup::{
        GameConfig, MapProfile, Resources, StartEra, StartPosition, new_game, new_game_with_roster,
    },
};
use std::{collections::BTreeSet, process::Command, sync::Arc};

#[path = "support/opening_name_draws.rs"]
mod opening_name_draws;
use opening_name_draws::assert_opening_gameplay_matches;

fn major_starts(game: &Game) -> Vec<PlotId> {
    game.players
        .iter()
        .filter(|(_, player)| player.kind == PlayerKind::Major)
        .map(|(_, player)| game.units.get(player.units[0]).unwrap().plot)
        .collect()
}

fn ring_quality(rules: &Ruleset, game: &Game, start: PlotId) -> (usize, usize) {
    let mut food = 0;
    let mut production = 0;
    for id in game.board.neighbors(start) {
        let plot = game.board.get(id).unwrap();
        if !is_passable_land(plot) {
            continue;
        }
        if plot.feature == Some(Feature::Floodplains) {
            assert!(game.board.has_river(id));
            assert!(!plot.hills && plot.resource.is_none());
        }
        let bonus = plot
            .resource
            .as_deref()
            .map(|key| &rules.resources[key])
            .filter(|def| def.reveal_technology.is_some())
            .map(|def| def.yields)
            .unwrap_or_default();
        let yields = tile_yields(rules, game, id);
        food += usize::from(yields.food - bonus.food >= 300);
        production += usize::from(yields.production - bonus.production >= 100);
    }
    (food, production)
}

#[test]
fn seeded_start_modes_improve_major_rings_while_preserving_placement_and_geography() {
    let rules = Arc::new(Ruleset::stock());
    for map_profile in [
        MapProfile::Continents,
        MapProfile::Pangaea,
        MapProfile::IslandPlates,
    ] {
        let mut standard_to_balanced = false;
        let mut balanced_to_legendary = false;
        for seed in [1, 9, 42] {
            let config = GameConfig {
                seed,
                map_profile,
                // Outpost placement uses the map RNG after the enriched rings
                // have affected eligible tiles and starting visibility.
                barbarians: false,
                ..GameConfig::default()
            };
            let generate = |start_position| {
                new_game(
                    &rules,
                    GameConfig {
                        start_position,
                        ..config.clone()
                    },
                )
                .unwrap()
            };
            let standard = generate(StartPosition::Standard);
            let balanced = generate(StartPosition::Balanced);
            let legendary = generate(StartPosition::Legendary);
            let starts = major_starts(&standard);
            assert_eq!(starts.len(), 4);
            assert_eq!(major_starts(&balanced), starts);
            assert_eq!(major_starts(&legendary), starts);
            let rings: BTreeSet<_> = starts
                .iter()
                .flat_map(|&p| standard.board.neighbors(p))
                .collect();
            for game in [&balanced, &legendary] {
                assert_eq!(game.board.cliff_edges, standard.board.cliff_edges);
                assert_eq!(game.board.river_edges, standard.board.river_edges);
                assert_opening_gameplay_matches(game, &standard);
                assert_eq!(game.rng.map, standard.rng.map);
                assert_eq!(game.rng.policy, standard.rng.policy);
                assert_eq!(game.systems.npc.villages, standard.systems.npc.villages);
                for (city, entry) in standard.cities.iter() {
                    assert_eq!(game.cities.get(city).unwrap().plot, entry.plot);
                }
                for (id, plot) in game.board.ids().zip(&game.board.plots) {
                    let before = standard.board.get(id).unwrap();
                    assert_eq!(plot.terrain, before.terrain);
                    if !rings.contains(&id) || !is_passable_land(before) {
                        assert_eq!(plot.hills, before.hills);
                        assert_eq!(plot.resource, before.resource);
                    }
                    if let Some(key) = plot.resource.as_deref() {
                        assert!(rules.resources[key].can_generate_on(plot));
                    }
                }
            }
            for (i, &start) in starts.iter().enumerate() {
                assert!(standard.board.has_river(start));
                for &other in &starts[..i] {
                    assert!(standard.board.distance(other, start).unwrap() >= 4);
                }
                let (sf, sp) = ring_quality(&rules, &standard, start);
                let (bf, bp) = ring_quality(&rules, &balanced, start);
                let (lf, lp) = ring_quality(&rules, &legendary, start);
                assert!(sf <= bf && bf <= lf && sp <= bp && bp <= lp);
                let productive_capacity = standard
                    .board
                    .neighbors(start)
                    .into_iter()
                    .filter(|&id| {
                        let plot = standard.board.get(id).unwrap();
                        if !is_passable_land(plot) {
                            return false;
                        }
                        let deposit = plot.resource.as_deref().map(|key| &rules.resources[key]);
                        let hidden = deposit
                            .filter(|def| def.reveal_technology.is_some())
                            .map_or(0, |def| def.yields.production);
                        let production = tile_yields(&rules, &standard, id).production - hidden;
                        if production >= 100 {
                            return true;
                        }
                        if matches!(plot.feature, Some(Feature::Floodplains | Feature::Marsh)) {
                            return false;
                        }
                        let mut hills = plot.clone();
                        hills.hills = true;
                        deposit.is_none_or(|def| def.can_generate_on(&hills))
                    })
                    .count();
                assert!(
                    bp >= 2.min(productive_capacity) && lp >= 4.min(productive_capacity),
                    "{seed}, {map_profile:?}, {start:?}"
                );
                standard_to_balanced |= (sf, sp) != (bf, bp);
                balanced_to_legendary |= (bf, bp) != (lf, lp);
            }
        }
        // Some generated rings already meet an option's improvement targets.
        assert!(
            standard_to_balanced && balanced_to_legendary,
            "{map_profile:?}"
        );
    }
}

#[test]
fn seeded_start_modes_place_outposts_on_eligible_unseen_tiles_during_activation() {
    let rules = Arc::new(Ruleset::stock());
    for map_profile in [
        MapProfile::Continents,
        MapProfile::Pangaea,
        MapProfile::IslandPlates,
    ] {
        for start_position in [
            StartPosition::Standard,
            StartPosition::Balanced,
            StartPosition::Legendary,
        ] {
            let config = GameConfig {
                map_profile,
                start_position,
                ..GameConfig::default()
            };
            let context = format!("{map_profile:?}, {start_position:?}");
            let after_barbarian_activation = || {
                let mut game = new_game(&rules, config.clone()).unwrap();
                let opening = game.turn;
                for (_, player) in game.players.iter_mut() {
                    if player.kind == PlayerKind::Major {
                        player.research.selected = Some("pottery".into());
                        player.civic_research.selected = Some("code_of_laws".into());
                    }
                }
                let mut sim = Simulator {
                    rules: rules.clone(),
                    game,
                };
                while sim.game.players.get(sim.game.active_player).unwrap().kind
                    != PlayerKind::Barbarian
                {
                    assert!(sim.game.world.camps.is_empty(), "{context}");
                    sim.execute(sim.game.active_player, c6_sim::Command::EndTurn)
                        .unwrap();
                    assert_eq!(sim.game.turn, opening, "{context}");
                }
                sim.game
            };
            let game = after_barbarian_activation();
            let replay = after_barbarian_activation();
            assert!(!game.world.camps.is_empty(), "{context}");
            assert_eq!(game.world.camps, replay.world.camps, "{context}");
            assert_eq!(game.rng.map, replay.rng.map, "{context}");
            assert_eq!(
                game.systems.npc.camp_history.len(),
                game.world.camps.len(),
                "{context}"
            );
            for (index, &plot) in game.systems.npc.camp_history.iter().enumerate() {
                let tile = game.board.get(plot).unwrap();
                assert!(
                    is_passable_land(tile) && tile.resource.is_none(),
                    "{context}"
                );
                assert!(
                    game.players.iter().all(|(_, player)| {
                        player.kind == PlayerKind::Barbarian || !player.visible.contains(&plot)
                    }),
                    "{context}"
                );
                for &other in &game.systems.npc.camp_history[..index] {
                    assert!(game.board.distance(plot, other).unwrap() > 7, "{context}");
                }
            }
        }
    }
}

#[test]
fn hidden_strategic_yields_do_not_change_generated_start_neighborhoods() {
    let rules = Ruleset::stock();
    let mut enhanced = rules.clone();
    for resource in enhanced
        .resources
        .values_mut()
        .filter(|resource| resource.class == ResourceClass::Strategic)
    {
        assert!(resource.reveal_technology.is_some());
        resource.yields.food += 1_000;
        resource.yields.production += 1_000;
    }
    for start_position in [
        StartPosition::Standard,
        StartPosition::Balanced,
        StartPosition::Legendary,
    ] {
        let config = GameConfig {
            resources: Resources::Abundant,
            start_position,
            ..Default::default()
        };
        let ordinary = new_game(&rules, config.clone()).unwrap();
        let boosted = new_game(&enhanced, config).unwrap();
        let starts = major_starts(&ordinary);
        assert!(
            starts
                .iter()
                .flat_map(|&start| ordinary.board.neighbors(start))
                .any(|plot| {
                    ordinary
                        .board
                        .get(plot)
                        .unwrap()
                        .resource
                        .as_deref()
                        .is_some_and(|key| rules.resources[key].class == ResourceClass::Strategic)
                })
        );
        assert_eq!(major_starts(&boosted), starts);
        assert_eq!(
            serde_json::to_vec(&ordinary.board).unwrap(),
            serde_json::to_vec(&boosted.board).unwrap()
        );
    }
}

#[test]
fn first_ring_deposit_tuning_respects_the_resolved_resources_setting() {
    let rules = Arc::new(Ruleset::stock());
    let mut all_snapshots = Vec::new();
    for (resources, limit) in [
        (Resources::Sparse, 1),
        (Resources::Standard, 2),
        (Resources::Abundant, 3),
    ] {
        let generate = |start_position| {
            new_game(
                &rules,
                GameConfig {
                    resources,
                    start_position,
                    ..GameConfig::default()
                },
            )
            .unwrap()
        };
        let baseline = generate(StartPosition::Standard);
        for (position, food_target, limit) in [
            (StartPosition::Balanced, 1, limit),
            (StartPosition::Legendary, 2, limit + 1),
        ] {
            let game = generate(position);
            for start in major_starts(&baseline) {
                let ring = game.board.neighbors(start);
                let occupied_before = ring
                    .iter()
                    .filter(|&&id| baseline.board.get(id).unwrap().resource.is_some())
                    .count();
                let mut occupied_after = 0;
                let mut more_food_possible = false;
                for id in ring {
                    let plot = game.board.get(id).unwrap();
                    let before = baseline.board.get(id).unwrap();
                    if before.resource.is_some() {
                        assert_eq!(plot.resource, before.resource);
                    }
                    if let Some(key) = plot.resource.as_deref() {
                        occupied_after += 1;
                        if before.resource.is_none() {
                            let def = &rules.resources[key];
                            assert_eq!(def.class, ResourceClass::Bonus);
                            assert!(def.reveal_technology.is_none());
                            assert!(def.yields.food >= 100);
                        }
                    }
                    if is_passable_land(plot)
                        && plot.resource.is_none()
                        && plot.feature != Some(Feature::Floodplains)
                    {
                        let food = tile_yields(&rules, &game, id).food;
                        more_food_possible |= food < 300
                            && rules.resources.values().any(|def| {
                                def.class == ResourceClass::Bonus
                                    && def.reveal_technology.is_none()
                                    && def.yields.food >= 300 - food
                                    && def.yields.production >= 0
                                    && def.can_generate_on(plot)
                            });
                    }
                }
                assert!(occupied_after <= limit.max(occupied_before));
                let (food, _) = ring_quality(&rules, &game, start);
                assert!(food >= food_target || occupied_after >= limit || !more_food_possible);
            }
            if position == StartPosition::Legendary {
                all_snapshots.push(
                    Simulator::new(rules.clone(), game)
                        .unwrap()
                        .snapshot_json()
                        .unwrap(),
                );
            }
        }
    }
    let random = || {
        let game = new_game(
            &rules,
            GameConfig {
                resources: Resources::Random,
                start_position: StartPosition::Legendary,
                ..GameConfig::default()
            },
        )
        .unwrap();
        Simulator::new(rules.clone(), game)
            .unwrap()
            .snapshot_json()
            .unwrap()
    };
    let snapshot = random();
    assert_eq!(snapshot, random());
    assert!(all_snapshots.contains(&snapshot));
    assert_eq!(
        Simulator::from_snapshot_json(rules, &snapshot)
            .unwrap()
            .snapshot_json()
            .unwrap(),
        snapshot
    );
}

#[test]
fn authored_coast_bias_favors_viable_shores_without_changing_generated_water() {
    let rules = Ruleset::stock();
    let mut neutral = rules.clone();
    let roster =
        [
            ("england", "victoria"),
            ("japan", "hojo_tokimune"),
            ("norway", "harald_hardrada"),
        ]
        .map(|(civilization, leader)| {
            let definition = neutral.civilizations.get_mut(civilization).unwrap();
            assert!(definition.start_biases.iter().any(|bias| {
                bias.target == StartBias::Coast && bias.tier == StartBiasTier::Three
            }));
            definition.start_biases.clear();
            CivilizationSelection {
                civilization: civilization.into(),
                leader: leader.into(),
            }
        });
    for map_profile in [
        MapProfile::Continents,
        MapProfile::IslandPlates,
        MapProfile::Terra,
    ] {
        let mut coastal_starts = [0; 2];
        for seed in [1, 9, 42] {
            let config = GameConfig {
                map_seed: Some(seed),
                major_players: 3,
                city_states: 0,
                natural_wonder_pool: Some(Vec::new()),
                map_profile,
                ..GameConfig::default()
            };
            let regular = new_game_with_roster(&neutral, config.clone(), &roster).unwrap();
            let biased = new_game_with_roster(&rules, config, &roster).unwrap();
            for (game, total) in [&regular, &biased].into_iter().zip(&mut coastal_starts) {
                let starts = major_starts(game);
                for (i, &start) in starts.iter().enumerate() {
                    assert!(is_passable_land(game.board.get(start).unwrap()));
                    assert!(game.board.has_river(start));
                    assert!(starts[..i].iter().all(|&other| {
                        game.board.distance(start, other).is_some_and(|d| d >= 4)
                    }));
                    let ring = game.board.neighbors(start);
                    assert!(
                        ring.iter()
                            .filter(|&&id| {
                                is_passable_land(game.board.get(id).unwrap())
                                    && tile_yields(&rules, game, id).food >= 200
                            })
                            .count()
                            >= 2
                    );
                    *total += usize::from(ring.iter().any(|&id| {
                        let tile = game.board.get(id).unwrap();
                        tile.terrain == Terrain::Coast && tile.feature != Some(Feature::Ice)
                    }));
                }
            }
            for (before, after) in regular.board.plots.iter().zip(&biased.board.plots) {
                if is_water(before) || is_water(after) {
                    assert_eq!(before.terrain, after.terrain);
                    assert_eq!(before.hills, after.hills);
                    assert_eq!(before.resource, after.resource);
                }
            }
            assert_opening_gameplay_matches(&regular, &biased);
            assert_eq!(regular.rng.policy, biased.rng.policy);
        }
        assert!(
            coastal_starts[1] > coastal_starts[0],
            "{map_profile:?}: {coastal_starts:?}"
        );
    }
}

#[test]
fn later_start_era_keeps_land_deployment_and_kupe_ocean_start() {
    let rules = Arc::new(Ruleset::stock());
    let roster = [("maori", "kupe"), ("phoenicia", "dido"), ("rome", "trajan")].map(
        |(civilization, leader)| CivilizationSelection {
            civilization: civilization.into(),
            leader: leader.into(),
        },
    );
    let generate = |start_position| {
        new_game_with_roster(
            &rules,
            GameConfig {
                map_profile: MapProfile::IslandPlates,
                start_era: StartEra::Information,
                start_position,
                major_players: 3,
                ..GameConfig::default()
            },
            &roster,
        )
        .unwrap()
    };
    let standard = generate(StartPosition::Standard);
    let kupe = standard.players.get(c6_sim::ids::PlayerId(0)).unwrap();
    assert!(kupe.units.iter().all(|&id| {
        let unit = standard.units.get(id).unwrap();
        unit.embarked && standard.board.get(unit.plot).unwrap().terrain == Terrain::Ocean
    }));
    for (_, player) in standard
        .players
        .iter()
        .filter(|(_, player)| player.kind == PlayerKind::Major && player.leader != "kupe")
    {
        let start = standard.units.get(player.units[0]).unwrap().plot;
        for &unit in &player.units {
            let unit = standard.units.get(unit).unwrap();
            assert!(!unit.embarked);
            assert!(is_passable_land(standard.board.get(unit.plot).unwrap()));
            let distance = standard.board.distance(start, unit.plot).unwrap();
            assert!(
                distance <= 1
                    || distance == 2
                        && standard.board.neighbors(start).into_iter().any(|id| {
                            is_passable_land(standard.board.get(id).unwrap())
                                && standard.board.distance(id, unit.plot) == Some(1)
                        })
            );
        }
    }
    let deployment = |game: &Game| {
        game.units
            .iter()
            .filter(|(_, unit)| game.players.get(unit.owner).unwrap().kind != PlayerKind::Barbarian)
            .map(|(id, unit)| (id, unit.owner, unit.plot, unit.embarked))
            .collect::<Vec<_>>()
    };
    let baseline = deployment(&standard);
    for mode in [StartPosition::Balanced, StartPosition::Legendary] {
        let game = generate(mode);
        assert_eq!(deployment(&game), baseline);
        assert_eq!(game.world.start_era, StartEra::Information);
        Simulator::new(rules.clone(), game).unwrap();
    }
}

#[test]
fn cli_and_config_select_start_position_for_new_games() {
    let serialized = serde_json::to_value(GameConfig::default()).unwrap();
    assert!(serialized.get("start_position").is_none());
    let legacy = serde_json::from_value::<GameConfig>(serialized).unwrap();
    assert_eq!(legacy.start_position, StartPosition::Standard);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_c6-sim"))
            .args(args)
            .output()
            .unwrap()
    };
    for (label, position) in [
        ("standard", StartPosition::Standard),
        ("balanced", StartPosition::Balanced),
        ("legendary", StartPosition::Legendary),
    ] {
        let config = GameConfig {
            start_position: position,
            ..legacy.clone()
        };
        let serialized = serde_json::to_value(config.clone()).unwrap();
        if position != StartPosition::Standard {
            assert_eq!(serialized["start_position"], label);
        }
        assert_eq!(
            serde_json::from_value::<GameConfig>(serialized).unwrap(),
            config
        );
        let result = run(&["--start-position", label, "--action-budget", "0", "--json"]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let invalid = run(&["--start-position", "random"]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("start position must be"));
    let load = run(&["--load", "unused.json", "--start-position", "balanced"]);
    assert!(!load.status.success());
    assert!(
        String::from_utf8_lossy(&load.stderr)
            .contains("--start-position only applies to new games")
    );
}
