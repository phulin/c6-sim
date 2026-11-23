#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    Command as EngineCommand, Simulator,
    action_space::ActionFamily,
    environment::*,
    geography::{has_freshwater, natural_wonder_at, volcano_profile},
    hex::Board,
    ids::*,
    model::*,
    query::{is_passable_land, is_water},
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, MapProfile, StartEra, new_game},
    systems::SystemCommand,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

fn coastal_lowlands(game: &Game) -> BTreeMap<PlotId, u8> {
    game.systems
        .environment
        .hazards
        .iter()
        .filter_map(|(&plot, hazard)| hazard.lowland.map(|level| (plot, level)))
        .collect()
}

#[test]
fn lake_only_shores_are_excluded_but_dual_shores_qualify() {
    let rules = Ruleset::stock();
    let mut game = new_game(&rules, GameConfig::default()).unwrap();
    game.systems.geography = Default::default();
    game.board = Board::new(
        7,
        3,
        false,
        Plot {
            terrain: Terrain::Mountain,
            ..Plot::default()
        },
    );
    for id in (0..7).chain([7, 11, 14]) {
        game.board.get_mut(PlotId(id)).unwrap().terrain = Terrain::Ocean;
    }
    let lake = PlotId(17);
    game.board.get_mut(lake).unwrap().terrain = Terrain::Coast;
    let dual_shores = [PlotId(9), PlotId(10)];
    let lake_shore = PlotId(16);
    let inland = PlotId(20);
    let coastal_hill = PlotId(12);
    for id in [
        dual_shores[0],
        dual_shores[1],
        lake_shore,
        inland,
        coastal_hill,
    ] {
        game.board.get_mut(id).unwrap().terrain = Terrain::Grassland;
    }
    game.board.get_mut(coastal_hill).unwrap().hills = true;
    assert!(has_freshwater(&game, lake));
    for id in dual_shores {
        let neighbors = game.board.neighbors(id);
        assert!(neighbors.contains(&lake));
        assert!(
            neighbors
                .iter()
                .any(|&n| game.board.get(n).unwrap().terrain == Terrain::Ocean)
        );
    }
    let original_rng = game.rng.clone();
    let mut selected = BTreeSet::new();
    for seed in 0..8 {
        game.map_seed = Some(seed);
        init_game(&mut game);
        let lowlands = coastal_lowlands(&game);
        assert_eq!(lowlands.len(), 1);
        let id = *lowlands.first_key_value().unwrap().0;
        assert!(dual_shores.contains(&id));
        selected.insert(id);
    }
    assert_eq!(selected, dual_shores.into());
    assert_eq!(game.rng.gameplay, original_rng.gameplay);
    assert_eq!(game.rng.map, original_rng.map);
    assert_eq!(game.rng.policy, original_rng.policy);

    game.board.get_mut(dual_shores[0]).unwrap().hills = true;
    init_game(&mut game);
    assert!(coastal_lowlands(&game).is_empty());
}

#[test]
fn snapshot_load_keeps_authored_coastal_lowland_metadata() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(&rules, GameConfig::default()).unwrap();
    let lowlands = coastal_lowlands(&game);
    let removed = *lowlands.first_key_value().unwrap().0;
    let added = game
        .board
        .ids()
        .find(|id| !lowlands.contains_key(id) && is_passable_land(game.board.get(*id).unwrap()))
        .unwrap();
    game.systems
        .environment
        .hazards
        .get_mut(&removed)
        .unwrap()
        .lowland = None;
    let hazard = game.systems.environment.hazards.get_mut(&added).unwrap();
    hazard.lowland = Some(2);
    hazard.flooded = true;
    let saved = Simulator::new(Arc::clone(&rules), game)
        .unwrap()
        .snapshot_json()
        .unwrap();
    let restored = Simulator::from_snapshot_json(rules, &saved).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), saved);
    let hazards = &restored.game.systems.environment.hazards;
    assert_eq!(hazards[&removed].lowland, None);
    assert_eq!(hazards[&added].lowland, Some(2));
    assert!(hazards[&added].flooded);
}

fn volcano_plots(game: &Game) -> BTreeSet<PlotId> {
    game.systems
        .environment
        .hazards
        .iter()
        .filter_map(|(&id, hazard)| hazard.volcano.then_some(id))
        .collect()
}

#[test]
fn generated_volcano_coverage_uses_only_the_map_seed() {
    let rules = Ruleset::stock();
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
    ] {
        for seed in [1u64, 9, 42] {
            let config = GameConfig {
                map_seed: Some(seed),
                map_profile,
                city_states: 0,
                ..GameConfig::default()
            };
            let original = new_game(&rules, config.clone()).unwrap();
            let same_map = new_game(&rules, GameConfig { seed: 7, ..config }).unwrap();
            let volcanoes = volcano_plots(&original);
            assert_eq!(
                volcanoes,
                volcano_plots(&same_map),
                "{map_profile:?}/{seed}"
            );
            assert_eq!(original.rng.map, same_map.rng.map);
            assert_ne!(original.rng.gameplay, same_map.rng.gameplay);
            assert_ne!(original.rng.policy, same_map.rng.policy);

            let mut continents = BTreeMap::<_, Vec<_>>::new();
            for (&plot, &continent) in &original.systems.geography.continents {
                continents.entry(continent).or_default().push(plot);
            }
            assert!(volcanoes.iter().all(|id| {
                original.systems.geography.continents.contains_key(id)
                    && !is_water(original.board.get(*id).unwrap())
            }));
            for (continent, plots) in continents {
                let mut seeded = 0;
                let mut bare_mountains = 0;
                let mut volcanic = 0;
                for id in plots {
                    let tile = original.board.get(id).unwrap();
                    let wonder = natural_wonder_at(&original, id).is_some();
                    let volcanic_wonder = volcano_profile(&original, id).is_some_and(|v| v.active);
                    let mountain = tile.terrain == Terrain::Mountain
                        && !wonder
                        && tile.resource.is_none()
                        && tile.feature.is_none();
                    let hash = seed.wrapping_add(u64::from(id.0).wrapping_mul(0x9e3779b97f4a7c15));
                    if volcanic_wonder || mountain && hash.is_multiple_of(11) {
                        seeded += 1;
                        assert!(volcanoes.contains(&id), "{map_profile:?}/{seed}/{id:?}");
                    }
                    if mountain {
                        bare_mountains += 1;
                    }
                    if volcanoes.contains(&id) {
                        volcanic += 1;
                        assert!(volcanic_wonder || mountain);
                        assert!(tile.city.is_none() && tile.district.is_none());
                        assert!(!original.world.camps.contains_key(&id));
                        assert!(!original.systems.npc.villages.contains(&id));
                        assert!(original.units.iter().all(|(_, unit)| unit.plot != id));
                    }
                }
                assert_eq!(
                    volcanic,
                    seeded.max(usize::from(bare_mountains > 0)),
                    "{map_profile:?}/{seed}/{continent:?}"
                );
            }
        }
    }
}

#[test]
fn snapshot_load_keeps_authored_volcano_metadata() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(&rules, GameConfig::default()).unwrap();
    let volcano = volcano_plots(&game).first().copied().unwrap();
    game.systems
        .environment
        .hazards
        .get_mut(&volcano)
        .unwrap()
        .volcano = false;
    let saved = Simulator::new(Arc::clone(&rules), game)
        .unwrap()
        .snapshot_json()
        .unwrap();
    let restored = Simulator::from_snapshot_json(rules, &saved).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), saved);
    assert!(!restored.game.systems.environment.hazards[&volcano].volcano);
}

fn fixture() -> (Ruleset, Game, PlayerId, CityId) {
    let rules = Ruleset::stock();
    let mut game = new_game(&rules, GameConfig::default()).unwrap();
    let actor = game.active_player;
    let plot = game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .find_map(|id| game.units.get(*id).map(|u| u.plot))
        .unwrap();
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        population: 4,
        hp: 200,
        territory: [plot].into(),
        ..Default::default()
    });
    game.board.get_mut(plot).unwrap().city = Some(city);
    game.players.get_mut(actor).unwrap().cities.push(city);
    let d = game.districts.insert(District {
        city,
        kind: "industrial_zone".into(),
        plot,
        buildings: [
            "factory".into(),
            "coal_power_plant".into(),
            "research_lab".into(),
        ]
        .into(),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(d);
    (rules, game, actor, city)
}
#[test]
fn dispatch_consumes_fuel_only_for_demand_and_queries_are_pure() {
    let (rules, mut g, p, c) = fixture();
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert("coal".into(), 2);
    let before = serde_json::to_string(&g).unwrap();
    let (preview, fuel) = preview_power(&rules, &g, p);
    assert_eq!(
        preview[&c],
        Power {
            demand: 5,
            supplied: 5
        }
    );
    assert_eq!(fuel["coal"], 2);
    city_yield_adjustment(&rules, &g, c);
    assert_eq!(before, serde_json::to_string(&g).unwrap());
    on_player_turn(&rules, &mut g, p);
    assert_eq!(g.players.get(p).unwrap().resources["coal"], 0);
    // Two coal generate eight Power at 820 raw carbon per Power.
    assert_eq!(g.world.co2, 6560);
    assert_eq!(city_yield_adjustment(&rules, &g, c).production, 300);
    g.turn += 1;
    on_player_turn(&rules, &mut g, p);
    assert_eq!(effective_power(&rules, &g, c).supplied, 0);
    let y = city_yield_adjustment(&rules, &g, c);
    assert_eq!(y.production, 0);
    assert_eq!(y.science, 0);
    // With no demand, no fuel burns.
    for (_, d) in g.districts.iter_mut() {
        d.buildings = d
            .buildings
            .installed()
            .filter(|k| *k == "coal_power_plant")
            .cloned()
            .collect();
    }
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert("coal".into(), 10);
    assert!(preview_power(&rules, &g, p).1.is_empty());
}
#[test]
fn disasters_damage_and_fertilize_and_rng_roundtrips() {
    let (rules, mut g, p, c) = fixture();
    g.board.clear_rivers();
    g.systems.geography.river_names.clear();
    let plot = g.cities.get(c).unwrap().plot;
    let tile = g.board.get_mut(plot).unwrap();
    tile.river = true;
    tile.feature = Some(Feature::Floodplains);
    tile.road = c6_sim::RouteTier::Ancient;
    g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    resolve_disaster(&rules, &mut g, DisasterKind::Flood, plot, 2);
    assert!(g.board.get(plot).unwrap().route_is_pillaged());
    assert!(
        g.board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(g.cities.get(c).unwrap().population, 3);
    assert_eq!(g.systems.environment.hazards[&plot].fertility.food, 100);
    g.turn += 1;
    let mut copy: Game = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
    let rng = g.rng.clone();
    on_round(&rules, &mut g);
    on_round(&rules, &mut copy);
    assert_eq!(
        serde_json::to_string(&g).unwrap(),
        serde_json::to_string(&copy).unwrap()
    );
    assert_eq!(rng.map, g.rng.map);
    assert_eq!(rng.policy, g.rng.policy);
    assert_ne!(rng.gameplay, g.rng.gameplay);
    assert!(validate_state(&rules, &g).is_ok());
    assert!(g.players.get(p).unwrap().alive);
}
#[test]
fn era_transitions_require_external_dedication_and_awards_once() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let p = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap();
    sim.execute(
        p,
        EngineCommand::FoundCity {
            settler: found.settler,
            name: found.suggested_name,
        },
    )
    .unwrap();
    let c = sim.game.players.get(p).unwrap().cities[0];
    award_era_score(&mut sim.game, p, 30, "test achievement");
    sim.game.turn = 61;
    on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.world.era, Era::Classical);
    assert_eq!(sim.game.systems.environment.eras[&p].age, Age::Golden);
    let view = sim.player_view().unwrap();
    let family = view.dedication_options().unwrap();
    let ActionFamily::Environment(choices) = &family.choices else {
        panic!("expected dedication choices");
    };
    assert_eq!(choices.len(), 4);
    let choose = EngineCommand::System(SystemCommand::Environment(Command::ChooseDedication {
        dedication: Dedication::Monumentality,
    }));
    assert!(family.choices.contains(&choose));
    sim.execute(p, choose).unwrap();
    assert!(sim.player_view().unwrap().dedication_options().is_none());
    assert_eq!(unit_movement_bonus(&sim.game, p, "builder"), 2);
    let builder = &sim.rules.units["builder"];
    let cost = purchase_cost(&sim.game, p, builder, false).unwrap();
    assert_eq!(cost, builder.gold_cost * 70 / 100);
    assert_eq!(city_yield_adjustment(&sim.rules, &sim.game, c).faith, 0);
}

#[test]
fn world_era_announces_a_countdown_when_half_the_majors_reach_the_next_individual_era() {
    #[path = "support/owner_activation.rs"]
    mod owner_activation;

    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let first = sim.game.active_player;
    let second = PlayerId(1);
    sim.game.turn = 40;
    c6_sim::engine::grant_research(&sim.rules, &mut sim.game, first, "iron_working", false)
        .unwrap();
    c6_sim::engine::grant_research(
        &sim.rules,
        &mut sim.game,
        second,
        "political_philosophy",
        true,
    )
    .unwrap();
    for actor in [first, second] {
        assert_eq!(sim.game.players.get(actor).unwrap().era, Era::Ancient);
    }
    on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.player_view().unwrap().world_era_rounds_remaining(),
        None
    );

    owner_activation::next_activation(&mut sim, first);
    for actor in [first, second] {
        assert_eq!(sim.game.players.get(actor).unwrap().era, Era::Classical);
    }
    assert_eq!(
        sim.player_view().unwrap().world_era_rounds_remaining(),
        None
    );

    owner_activation::next_activation(&mut sim, first);
    assert_eq!(sim.game.world.era, Era::Ancient);
    for viewer in [first, PlayerId(2)] {
        sim.game.active_player = viewer;
        let before = serde_json::to_vec(&sim.game).unwrap();
        let view = sim.player_view().unwrap();
        assert_eq!(view.player(), viewer);
        assert_eq!(view.world_era_rounds_remaining(), Some(10));
        assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
    }
    sim.game.active_player = first;

    sim.game.turn += 9;
    on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.world.era, Era::Ancient);
    assert_eq!(
        sim.player_view().unwrap().world_era_rounds_remaining(),
        Some(1)
    );
    assert!(!sim.game.systems.environment.eras[&first].pending_dedication);
    sim.game.turn += 1;
    on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.world.era, Era::Classical);
    assert_eq!(sim.game.players.get(PlayerId(2)).unwrap().era, Era::Ancient);
    assert!(sim.game.systems.environment.eras[&first].pending_dedication);
    assert_eq!(
        sim.player_view().unwrap().world_era_rounds_remaining(),
        None
    );
}

#[test]
fn world_era_countdown_uses_the_living_major_roster_until_it_is_announced() {
    let (rules, game, first, _) = fixture();
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    for (_, player) in sim.game.players.iter_mut() {
        if player.kind == PlayerKind::CityState {
            player.era = Era::Classical;
        }
    }
    sim.game.players.get_mut(first).unwrap().era = Era::Classical;
    let eliminated = sim.game.players.get_mut(PlayerId(3)).unwrap();
    eliminated.alive = false;
    eliminated.era = Era::Classical;

    sim.game.turn = 40;
    on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.environment.world_era_transition_turn, None);

    sim.game.players.get_mut(PlayerId(2)).unwrap().alive = false;
    sim.game.turn += 1;
    on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.game.systems.environment.world_era_transition_turn,
        Some(51)
    );
    sim.game.players.get_mut(PlayerId(2)).unwrap().alive = true;
    sim.game.turn += 1;
    on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.player_view().unwrap().world_era_rounds_remaining(),
        Some(9)
    );

    sim.game.turn = 51;
    on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.world.era, Era::Classical);
}

#[test]
fn world_era_earliest_transition_scales_and_countdown_is_ten_rounds() {
    let rules = Arc::new(Ruleset::stock());
    let warning = 10;
    for (game_speed, minimum) in [
        (GameSpeed::Online, 20),
        (GameSpeed::Quick, 26),
        (GameSpeed::Standard, 40),
        (GameSpeed::Epic, 60),
        (GameSpeed::Marathon, 120),
    ] {
        let game = new_game(
            &rules,
            GameConfig {
                game_speed,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game,
        };
        assert_eq!(sim.game.turn, 1);
        assert_eq!(
            sim.game.systems.environment.world_era_started,
            sim.game.turn
        );
        let earliest_transition = 1 + minimum;
        for id in [PlayerId(0), PlayerId(1)] {
            sim.game.players.get_mut(id).unwrap().era = Era::Modern;
        }
        sim.game.turn = earliest_transition - warning - 1;
        on_round(&sim.rules, &mut sim.game);
        assert_eq!(sim.game.systems.environment.world_era_transition_turn, None);
        sim.game.turn += 1;
        on_round(&sim.rules, &mut sim.game);
        assert_eq!(
            sim.player_view().unwrap().world_era_rounds_remaining(),
            Some(warning)
        );
        sim.game.turn = earliest_transition - 1;
        on_round(&sim.rules, &mut sim.game);
        assert_eq!(sim.game.world.era, Era::Ancient, "{game_speed:?}");
        sim.game.turn += 1;
        on_round(&sim.rules, &mut sim.game);
        assert_eq!(sim.game.world.era, Era::Classical, "{game_speed:?}");
        assert_eq!(
            sim.game.systems.environment.world_era_started,
            earliest_transition
        );
        sim.game.turn += 1;
        on_round(&sim.rules, &mut sim.game);
        assert_eq!(sim.game.world.era, Era::Classical, "{game_speed:?}");
        assert_eq!(sim.game.systems.environment.world_era_transition_turn, None);
    }
}

#[test]
fn world_era_countdown_observes_the_latest_boundary_with_or_without_readiness() {
    let (rules, game, first, _) = fixture();
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.game.turn = 50;
    let mut ready = sim.game.clone();
    for id in [first, PlayerId(1)] {
        ready.players.get_mut(id).unwrap().era = Era::Classical;
    }
    on_round(&sim.rules, &mut ready);
    assert_eq!(
        ready.systems.environment.world_era_transition_turn,
        Some(60)
    );

    on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.environment.world_era_transition_turn, None);
    sim.game.turn += 1;
    on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.player_view().unwrap().world_era_rounds_remaining(),
        Some(10)
    );
    for id in [first, PlayerId(1)] {
        sim.game.players.get_mut(id).unwrap().era = Era::Classical;
    }
    sim.game.turn += 1;
    on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.game.systems.environment.world_era_transition_turn,
        Some(61)
    );
    for (game, boundary) in [(&mut ready, 60), (&mut sim.game, 61)] {
        game.turn = boundary - 1;
        on_round(&sim.rules, game);
        assert_eq!(game.world.era, Era::Ancient);
        game.turn += 1;
        on_round(&sim.rules, game);
        assert_eq!(game.world.era, Era::Classical);
    }
}

#[test]
fn world_era_deadline_uses_elapsed_rounds_from_a_later_start_and_stops_in_future() {
    let rules = Arc::new(Ruleset::stock());
    let mut g = new_game(
        &rules,
        GameConfig {
            game_speed: GameSpeed::Marathon,
            start_era: StartEra::Information,
            ..GameConfig::default()
        },
    )
    .unwrap();
    // The compatibility check rewinds the snapshot turn, so exclude Forest Fires
    // whose active tile deadlines depend on the turn of ignition.
    for tile in &mut g.board.plots {
        if matches!(tile.feature, Some(Feature::Woods | Feature::Rainforest)) {
            vegetation_fixture::clear_feature(tile);
        }
    }
    let mut original = Simulator::new(Arc::clone(&rules), g).unwrap();
    let g = &mut original.game;
    let opening_turn = g.turn;
    g.turn = opening_turn + 169;
    on_round(&rules, g);
    assert_eq!(g.world.era, Era::Information);
    assert_eq!(g.systems.environment.world_era_transition_turn, None);
    g.turn += 1;
    on_round(&rules, g);
    assert_eq!(
        original.player_view().unwrap().world_era_rounds_remaining(),
        Some(10)
    );

    let snapshot = original.snapshot_json().unwrap();
    let mut legacy: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    legacy["game"]["turn"] = (opening_turn + 150).into();
    let env = legacy["game"]["systems"]["environment"]
        .as_object_mut()
        .unwrap();
    env.remove("carbon");
    env.remove("last_climate_update");
    let mut legacy =
        Simulator::from_snapshot_json(Arc::clone(&rules), &legacy.to_string()).unwrap();
    assert_eq!(
        legacy.player_view().unwrap().world_era_rounds_remaining(),
        None
    );
    legacy.game.turn = opening_turn + 170;
    assert_eq!(
        legacy.player_view().unwrap().world_era_rounds_remaining(),
        Some(10)
    );

    let mut restored = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
    for sim in [&mut original, &mut restored] {
        assert_eq!(
            sim.game.systems.environment.world_era_transition_turn,
            Some(opening_turn + 180)
        );
        sim.game.turn = opening_turn + 179;
        on_round(&sim.rules, &mut sim.game);
        assert_eq!(sim.game.world.era, Era::Information);
        sim.game.turn += 1;
        on_round(&sim.rules, &mut sim.game);
        assert_eq!(sim.game.world.era, Era::Future);
        assert_eq!(
            sim.game.systems.environment.world_era_started,
            opening_turn + 180
        );
        assert_eq!(
            sim.game.players.get(PlayerId(0)).unwrap().era,
            Era::Information
        );
        assert_eq!(
            sim.player_view().unwrap().world_era_rounds_remaining(),
            None
        );
        sim.game.turn += 180;
        on_round(&sim.rules, &mut sim.game);
        assert_eq!(sim.game.world.era, Era::Future);
        assert_eq!(
            sim.game.systems.environment.world_era_started,
            opening_turn + 180
        );
        assert_eq!(sim.game.systems.environment.world_era_transition_turn, None);
    }
    assert_eq!(
        original.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}

#[test]
fn world_era_countdown_snapshot_accepts_omissions_and_rejects_invalid_schedules() {
    let rules = Arc::new(Ruleset::stock());
    let g = new_game(&rules, GameConfig::default()).unwrap();
    let mut sim = Simulator::new(Arc::clone(&rules), g).unwrap();
    sim.game.turn = 51;
    on_round(&rules, &mut sim.game);
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let env = snapshot["game"]["systems"]["environment"]
        .as_object_mut()
        .unwrap();
    for field in ["world_era_transition_turn", "carbon", "last_climate_update"] {
        env.remove(field);
    }
    let mut restored =
        Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot.to_string()).unwrap();
    assert_eq!(
        restored.game.systems.environment.world_era_transition_turn,
        None
    );

    assert_eq!(
        restored.player_view().unwrap().world_era_rounds_remaining(),
        None
    );

    restored.game.turn += 1;
    on_round(&rules, &mut restored.game);
    assert_eq!(
        restored.game.systems.environment.world_era_transition_turn,
        Some(61)
    );
    assert_eq!(
        restored.player_view().unwrap().world_era_rounds_remaining(),
        Some(9)
    );

    for (current, era, transition) in [
        (31, "Ancient", 40),
        (31, "Ancient", 42),
        (51, "Ancient", 51),
        (53, "Ancient", 62),
        (51, "Future", 61),
    ] {
        snapshot["game"]["turn"] = current.into();
        snapshot["game"]["world"]["era"] = era.into();
        snapshot["game"]["systems"]["environment"]["world_era_transition_turn"] = transition.into();
        let error = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot.to_string())
            .err()
            .unwrap();
        assert!(error.to_string().contains("invalid World Era countdown"));
    }
}

#[test]
fn world_era_countdown_keeps_the_deadline_in_a_legacy_ancient_snapshot() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let sim = Simulator::new(Arc::clone(&rules), game).unwrap();
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    snapshot["game"]["turn"] = 39.into();
    let env = &mut snapshot["game"]["systems"]["environment"];
    env["world_era_started"] = 0.into();
    env["world_era_transition_turn"] = 40.into();

    let mut restored =
        Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot.to_string()).unwrap();
    on_round(&rules, &mut restored.game);
    assert_eq!(restored.game.world.era, Era::Ancient);
    restored.game.turn += 1;
    on_round(&rules, &mut restored.game);
    assert_eq!(restored.game.world.era, Era::Classical);
    assert_eq!(restored.game.systems.environment.world_era_started, 40);
}

#[test]
fn climate_barriers_protect_and_submergence_destroys_infrastructure() {
    let (rules, mut g, _, c) = fixture();
    // Pin Duel climate scaling and the neutral deforestation band.
    g.systems.environment.co2_per_point = 250_000;
    vegetation_fixture::neutral_climate(&mut g);
    let center = g.cities.get(c).unwrap().plot;
    let plot = g.board.neighbors(center)[0];
    g.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .lowland = Some(1);
    let tile = g.board.get_mut(plot).unwrap();
    tile.city = None;
    tile.terrain = Terrain::Grassland;
    tile.road = c6_sim::RouteTier::Ancient;
    tile.improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    g.world.co2 = 750_000;
    on_round(&rules, &mut g);
    assert!(flood_at(&g, plot));
    let tile = g.board.get(plot).unwrap();
    assert!(tile.route_is_pillaged());
    assert!(tile.improvement.as_ref().unwrap().pillaged);
    assert_eq!(
        c6_sim::query::tile_yields(&rules, &g, plot),
        c6_sim::yields::Yields::ZERO
    );

    // Five climate points reach Phase IV: one-meter lowlands submerge.
    g.world.co2 = 1_250_000;
    on_round(&rules, &mut g);
    assert_eq!(g.systems.environment.climate_phase, 4);
    assert!(g.systems.environment.hazards[&plot].submerged);
    assert_eq!(g.board.get(plot).unwrap().terrain, Terrain::Coast);
    let submerged = g.board.get(plot).unwrap();
    assert!(submerged.improvement.is_none());
    assert_eq!(submerged.road, c6_sim::RouteTier::None);
    assert!(!submerged.route_pillaged);
    g.systems
        .environment
        .hazards
        .entry(center)
        .or_default()
        .lowland = Some(2);
    let district = g.cities.get(c).unwrap().districts[0];
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("flood_barrier".into());
    // Seven points reach Phase VI, when unprotected two-meter tiles submerge.
    g.world.co2 = 1_750_000;
    on_round(&rules, &mut g);
    assert_eq!(g.systems.environment.climate_phase, 6);
    assert!(!g.systems.environment.hazards[&center].flooded);
}

#[test]
fn heroic_age_requires_three_distinct_external_choices() {
    let (rules, mut g, p, _) = fixture();
    g.systems.environment.eras.get_mut(&p).unwrap().age = Age::Dark;
    award_era_score(&mut g, p, 30, "heroic test");
    g.turn = 61;
    on_round(&rules, &mut g);
    assert_eq!(g.systems.environment.eras[&p].age, Age::Heroic);
    for dedication in [
        Dedication::FreeInquiry,
        Dedication::Monumentality,
        Dedication::Exodus,
    ] {
        let cmd = Command::ChooseDedication { dedication };
        validate(&rules, &g, p, &cmd).unwrap();
        apply(&rules, &mut g, p, cmd.clone());
        assert!(validate(&rules, &g, p, &cmd).is_err());
    }
    assert!(!g.systems.environment.eras[&p].pending_dedication);
    assert_eq!(unit_movement_bonus(&g, p, "builder"), 2);
    assert_eq!(unit_movement_bonus(&g, p, "missionary"), 2);
}

#[test]
fn renewable_dispatch_precedes_clean_fuels_and_respects_pillage() {
    let (rules, mut g, p, c) = fixture();
    let district = g.cities.get(c).unwrap().districts[0];
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("nuclear_power_plant".into());
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert("uranium".into(), 1);
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert("coal".into(), 10);
    let (power, fuel) = preview_power(&rules, &g, p);
    assert_eq!(power[&c].supplied, 5);
    assert_eq!(fuel["uranium"], 1);
    assert!(!fuel.contains_key("coal"));
    let center = g.cities.get(c).unwrap().plot;
    let mut tiles = g.board.neighbors(center);
    tiles.push(center);
    for plot in tiles.iter().take(3) {
        g.cities.get_mut(c).unwrap().territory.insert(*plot);
        g.board.get_mut(*plot).unwrap().owner = Some(p);
        g.board.get_mut(*plot).unwrap().improvement = Some(Improvement {
            kind: "solar_farm".into(),
            pillaged: false,
        });
    }
    let (power, fuel) = preview_power(&rules, &g, p);
    assert_eq!(power[&c].supplied, 5);
    assert!(fuel.is_empty());
    g.board
        .get_mut(tiles[0])
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(preview_power(&rules, &g, p).1["uranium"], 1);
    let before = g.rng.clone();
    on_player_turn(&rules, &mut g, p);
    assert_eq!(before, g.rng);
}

#[test]
fn damaging_disasters_offer_aid_once_per_major_and_empty_events_do_not() {
    use c6_sim::congress::{EmergencyCommand, EmergencyKind};
    let (rules, mut g, p, c) = fixture();
    g.board.clear_rivers();
    g.systems.geography.river_names.clear();
    g.turn = 15;
    let center = g.cities.get(c).unwrap().plot;
    g.board.get_mut(center).unwrap().river = true;
    g.board.get_mut(center).unwrap().feature = Some(Feature::Floodplains);
    g.board.get_mut(center).unwrap().owner = Some(p);
    g.board.get_mut(center).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    let count = g.systems.congress.opportunities.len();
    let before = g.rng.clone();
    resolve_disaster(&rules, &mut g, DisasterKind::Flood, center, 2);
    assert_eq!(before, g.rng);
    let opportunities = &g.systems.congress.opportunities[count..];
    assert_eq!(
        opportunities
            .iter()
            .filter(|o| o.kind == EmergencyKind::Aid { victim: p })
            .count(),
        1
    );
    g.players.get_mut(p).unwrap().diplomatic_favor = 30;
    let opportunity = g
        .systems
        .congress
        .opportunities
        .iter()
        .position(|o| o.kind == EmergencyKind::Aid { victim: p })
        .unwrap();
    let proposal = c6_sim::congress::Command::Emergency(EmergencyCommand::Propose { opportunity });
    assert!(c6_sim::congress::validate(&rules, &g, p, &proposal).is_err());
    g.world.era = Era::Medieval;
    assert!(c6_sim::congress::validate(&rules, &g, p, &proposal).is_ok());

    let (_, mut empty, _, _) = fixture();
    empty.units = Default::default();
    empty.cities = Default::default();
    empty.districts = Default::default();
    empty.board.cliff_edges.clear();
    for (_, player) in empty.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for plot in &mut empty.board.plots {
        *plot = Plot {
            owner: Some(p),
            ..Plot::default()
        };
    }
    empty.systems.congress.opportunities.clear();
    let before = empty.rng.clone();
    // Storm with no infrastructure, units or cities changes no victim gameplay assets.
    resolve_disaster(&rules, &mut empty, DisasterKind::Storm, PlotId(0), 3);
    assert!(empty.systems.congress.opportunities.is_empty());
    assert_eq!(before, empty.rng);
    empty.board.get_mut(PlotId(0)).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: true,
    });
    resolve_disaster(&rules, &mut empty, DisasterKind::Drought, PlotId(0), 1);
    assert!(empty.systems.congress.opportunities.is_empty());
}

#[test]
fn drought_deadlines_follow_severity_and_game_speed_without_consuming_rng() {
    for (speed, severity, turns) in [
        (GameSpeed::Standard, 1, 5),
        (GameSpeed::Standard, 2, 5),
        (GameSpeed::Standard, 3, 10),
        (GameSpeed::Online, 1, 2),
        (GameSpeed::Marathon, 3, 30),
    ] {
        let (rules, mut game, _, _) = fixture();
        let plot = PlotId(game.board.width + 3);
        *game.board.get_mut(plot).unwrap() = Plot::default();
        game.turn = 30;
        game.systems.environment.speed_percent = speed.percent();
        let hazard = game.systems.environment.hazards.entry(plot).or_default();
        hazard.fertility.food = 300;
        hazard.fertility.production = 100;
        let rng = game.rng.clone();

        resolve_disaster(&rules, &mut game, DisasterKind::Drought, plot, severity);
        let expected_end = 30 + turns;
        assert_eq!(game.rng, rng);
        assert_eq!(
            game.systems.environment.hazards[&plot].drought_until,
            expected_end
        );
        resolve_disaster(&rules, &mut game, DisasterKind::Drought, plot, 1);
        assert_eq!(
            game.systems.environment.hazards[&plot].drought_until,
            expected_end
        );
        assert_eq!(plot_yield_adjustment(&game, plot).food, 200);
        assert_eq!(plot_yield_adjustment(&game, plot).production, 100);
        game.turn = expected_end - 1;
        assert_eq!(plot_yield_adjustment(&game, plot).food, 200);
        game.turn = expected_end;
        assert_eq!(plot_yield_adjustment(&game, plot).food, 300);
        assert_eq!(plot_yield_adjustment(&game, plot).production, 100);
    }
}

#[test]
fn seeded_maps_offer_a_checked_dam_site_in_the_starting_city() {
    use c6_sim::{engine::Command, query};

    let rules = Arc::new(Ruleset::stock());
    for (profile, seeds) in [
        (MapProfile::Continents, [2, 9, 41]),
        (MapProfile::Pangaea, [3, 9, 41]),
        (MapProfile::IslandPlates, [6, 9, 14]),
        (MapProfile::InlandSea, [1, 9, 15]),
    ] {
        for map_seed in seeds {
            let mut sim = Simulator::new(
                rules.clone(),
                new_game(
                    &rules,
                    GameConfig {
                        map_profile: profile,
                        map_seed: Some(map_seed),
                        ..Default::default()
                    },
                )
                .unwrap(),
            )
            .unwrap();
            let actor = sim.game.active_player;
            let found = sim
                .player_view()
                .unwrap()
                .founding_options()
                .next()
                .map(|option| Command::FoundCity {
                    settler: option.settler,
                    name: option.suggested_name,
                })
                .unwrap();
            sim.execute(actor, found).unwrap();
            let player = sim.game.players.get_mut(actor).unwrap();
            player.technologies.insert("buttress".into());
            let city = player.cities[0];
            let sites: Vec<_> = sim
                .game
                .cities
                .get(city)
                .unwrap()
                .territory
                .iter()
                .copied()
                .filter(|&plot| {
                    query::can_place_district(&rules, &sim.game, city, plot, "dam").is_ok()
                })
                .collect();
            sites
                .into_iter()
                .find(|&plot| {
                    let production = Production::District {
                        kind: "dam".into(),
                        plot,
                        layout: Default::default(),
                    };
                    sim.validate(actor, &Command::SetProduction { city, production })
                        .is_ok()
                })
                .unwrap_or_else(|| panic!("no Dam site on {profile:?} map seed {map_seed}"));
        }
    }
}

#[test]
fn great_bath_rebuilds_missing_river_history_and_replays_future_floods() {
    use c6_sim::{engine::Command, production, query};

    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            map_seed: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::clone(&rules), game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, found).unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("pottery".into());
    let city = player.cities[0];
    let host = sim.game.cities.get(city).unwrap();
    let center = host.plot;
    let site = host
        .territory
        .iter()
        .copied()
        .filter(|&plot| plot != center)
        .find(|&plot| {
            let p = sim.game.board.get(plot).unwrap();
            matches!(
                p.terrain,
                Terrain::Grassland | Terrain::Plains | Terrain::Desert
            ) && !p.hills
                && matches!(p.feature, None | Some(Feature::Floodplains))
                && p.resource.is_none()
                && sim.game.board.distance(center, plot) == Some(1)
        })
        .expect("flat land next to the city");
    sim.game.board.clear_rivers();
    sim.game.systems.geography.river_names.clear();
    assert!(sim.game.board.set_river(center, site, true));
    sim.game.board.get_mut(site).unwrap().feature = Some(Feature::Floodplains);
    c6_sim::visibility::refresh_visibility(&rules, &mut sim.game);
    resolve_disaster(&rules, &mut sim.game, DisasterKind::Flood, site, 1);
    assert_eq!(plot_yield_adjustment(&sim.game, site).faith, 0);

    let saved = sim.snapshot_json().unwrap();
    let mut without_index: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert!(
        without_index["game"]["systems"]["environment"]
            .as_object_mut()
            .unwrap()
            .remove("river_flood_history")
            .is_some()
    );
    let mut resumed = Simulator::from_snapshot_json(
        Arc::clone(&rules),
        &serde_json::to_string(&without_index).unwrap(),
    )
    .unwrap();
    assert_eq!(resumed.snapshot_json().unwrap(), saved);
    for state in [&mut sim, &mut resumed] {
        let bath = Production::Wonder {
            kind: "great_bath".into(),
            plot: site,
            layout: Default::default(),
        };
        state
            .execute(
                actor,
                Command::SetProduction {
                    city,
                    production: bath.clone(),
                },
            )
            .unwrap();
        let cost = query::production_cost_in_city(&rules, &state.game, city, &bath).unwrap();
        production::add(&rules, &mut state.game, city, cost).unwrap();
        assert!(c6_sim::engine::complete_city_production(
            &rules,
            &mut state.game,
            city,
            &mut vec![],
        ));
        assert_eq!(plot_yield_adjustment(&state.game, site).faith, 100);
        resolve_disaster(&rules, &mut state.game, DisasterKind::Flood, site, 1);
        assert_eq!(plot_yield_adjustment(&state.game, site).faith, 200);
    }
    assert_eq!(
        resumed.snapshot_json().unwrap(),
        sim.snapshot_json().unwrap()
    );
}
