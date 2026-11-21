#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    Simulator,
    environment::*,
    geography::{ContinentId, has_freshwater, natural_wonder_at, volcano_profile},
    hex::Board,
    ids::*,
    model::*,
    query::{is_passable_land, is_water},
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, MapProfile, StartEra, new_game},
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
    for x in 0..7 {
        game.board.get_mut(PlotId(x)).unwrap().terrain = Terrain::Ocean;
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
fn mountainless_island_gains_an_inland_volcano_and_tiny_island_stays_passable() {
    let rules = Ruleset::stock();
    let islands = new_game(
        &rules,
        GameConfig {
            map_seed: Some(42),
            map_profile: MapProfile::IslandPlates,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let land = &islands.systems.geography.continents;
    let big_island = ContinentId(2);
    assert_eq!(land.values().filter(|&&c| c == big_island).count(), 60);
    let volcanoes: Vec<_> = volcano_plots(&islands)
        .into_iter()
        .filter(|id| land[id] == big_island)
        .collect();
    assert_eq!(volcanoes.len(), 1);
    let volcano = volcanoes[0];
    let plot = islands.board.get(volcano).unwrap();
    assert_eq!(plot.terrain, Terrain::Mountain);
    assert!(!plot.hills && !plot.river && plot.owner.is_none());
    let neighbors = islands.board.neighbors(volcano);
    assert_eq!(neighbors.len(), 6);
    assert!(neighbors.iter().all(|&neighbor| {
        is_passable_land(islands.board.get(neighbor).unwrap())
            && !islands.board.has_cliff(volcano, neighbor)
    }));

    let tiny_islands = new_game(
        &rules,
        GameConfig {
            map_seed: Some(42),
            map_profile: MapProfile::SplinteredFractal,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let land = &tiny_islands.systems.geography.continents;
    let single_plot_islands: Vec<_> = land
        .iter()
        .filter(|&(_, continent)| land.values().filter(|&c| c == continent).count() == 1)
        .map(|(&plot, _)| plot)
        .collect();
    assert!(!single_plot_islands.is_empty());
    for id in single_plot_islands {
        assert!(is_passable_land(tiny_islands.board.get(id).unwrap()));
        assert!(!tiny_islands.systems.environment.hazards[&id].volcano);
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
    legal_commands(&rules, &g, p);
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
    let (rules, mut g, p, c) = fixture();
    award_era_score(&mut g, p, 30, "test achievement");
    g.turn = 60;
    on_round(&rules, &mut g);
    assert_eq!(g.world.era, Era::Classical);
    assert_eq!(g.systems.environment.eras[&p].age, Age::Golden);
    assert_eq!(legal_commands(&rules, &g, p).len(), 4);
    apply(
        &rules,
        &mut g,
        p,
        Command::ChooseDedication {
            dedication: Dedication::Monumentality,
        },
    );
    assert!(legal_commands(&rules, &g, p).is_empty());
    assert_eq!(unit_movement_bonus(&g, p, "builder"), 2);
    let cost = purchase_cost(&g, p, &rules.units["builder"], false).unwrap();
    assert_eq!(cost, rules.units["builder"].gold_cost * 70 / 100);
    assert_eq!(city_yield_adjustment(&rules, &g, c).faith, 0);
}

#[test]
fn world_era_announces_a_countdown_when_half_the_majors_reach_the_next_individual_era() {
    let (rules, mut g, first, _) = fixture();
    let second = PlayerId(1);
    c6_sim::engine::grant_research(&rules, &mut g, first, "iron_working", false).unwrap();
    assert_eq!(g.players.get(first).unwrap().era, Era::Classical);

    g.turn = 40;
    on_round(&rules, &mut g);
    assert_eq!(g.world.era, Era::Ancient);

    c6_sim::engine::grant_research(&rules, &mut g, second, "political_philosophy", true).unwrap();
    assert_eq!(g.players.get(second).unwrap().era, Era::Classical);
    assert_eq!(g.world.era, Era::Ancient);
    assert_eq!(
        observation(&rules, &g, first).world_era_rounds_remaining,
        None
    );
    g.turn += 1;
    on_round(&rules, &mut g);
    assert_eq!(g.world.era, Era::Ancient);
    let before = serde_json::to_vec(&g).unwrap();
    for viewer in [first, PlayerId(2)] {
        let view = c6_sim::visibility::observe_with_rules(&rules, &g, viewer).unwrap();
        assert_eq!(
            view.domains.environment.unwrap().world_era_rounds_remaining,
            Some(10)
        );
    }
    assert_eq!(serde_json::to_vec(&g).unwrap(), before);

    g.turn = 50;
    on_round(&rules, &mut g);
    assert_eq!(g.world.era, Era::Ancient);
    assert_eq!(
        observation(&rules, &g, first).world_era_rounds_remaining,
        Some(1)
    );
    assert!(!g.systems.environment.eras[&first].pending_dedication);
    g.turn += 1;
    on_round(&rules, &mut g);
    assert_eq!(g.world.era, Era::Classical);
    assert_eq!(g.players.get(PlayerId(2)).unwrap().era, Era::Ancient);
    assert!(g.systems.environment.eras[&first].pending_dedication);
    assert_eq!(
        observation(&rules, &g, first).world_era_rounds_remaining,
        None
    );
}

#[test]
fn world_era_countdown_uses_the_living_major_roster_until_it_is_announced() {
    let (rules, mut g, first, _) = fixture();
    for (_, player) in g.players.iter_mut() {
        if player.kind == PlayerKind::CityState {
            player.era = Era::Classical;
        }
    }
    g.players.get_mut(first).unwrap().era = Era::Classical;
    let eliminated = g.players.get_mut(PlayerId(3)).unwrap();
    eliminated.alive = false;
    eliminated.era = Era::Classical;

    g.turn = 40;
    on_round(&rules, &mut g);
    assert_eq!(g.systems.environment.world_era_transition_turn, None);

    g.players.get_mut(PlayerId(2)).unwrap().alive = false;
    g.turn += 1;
    on_round(&rules, &mut g);
    assert_eq!(g.systems.environment.world_era_transition_turn, Some(51));
    g.players.get_mut(PlayerId(2)).unwrap().alive = true;
    g.turn += 1;
    on_round(&rules, &mut g);
    assert_eq!(
        observation(&rules, &g, first).world_era_rounds_remaining,
        Some(9)
    );

    g.turn = 51;
    on_round(&rules, &mut g);
    assert_eq!(g.world.era, Era::Classical);
}

#[test]
fn world_era_earliest_countdown_scales_with_game_speed_and_advances_one_era() {
    let rules = Ruleset::stock();
    for (game_speed, minimum, warning) in [
        (GameSpeed::Online, 20, 5),
        (GameSpeed::Quick, 26, 6),
        (GameSpeed::Standard, 40, 10),
        (GameSpeed::Epic, 60, 15),
        (GameSpeed::Marathon, 120, 30),
    ] {
        let mut g = new_game(
            &rules,
            GameConfig {
                game_speed,
                ..GameConfig::default()
            },
        )
        .unwrap();
        for id in [PlayerId(0), PlayerId(1)] {
            g.players.get_mut(id).unwrap().era = Era::Modern;
        }
        g.turn = minimum - warning - 1;
        on_round(&rules, &mut g);
        assert_eq!(g.systems.environment.world_era_transition_turn, None);
        g.turn += 1;
        on_round(&rules, &mut g);
        assert_eq!(
            observation(&rules, &g, PlayerId(0)).world_era_rounds_remaining,
            Some(warning)
        );
        g.turn = minimum - 1;
        on_round(&rules, &mut g);
        assert_eq!(g.world.era, Era::Ancient, "{game_speed:?}");
        g.turn += 1;
        on_round(&rules, &mut g);
        assert_eq!(g.world.era, Era::Classical, "{game_speed:?}");
        assert_eq!(g.systems.environment.world_era_started, minimum);
        g.turn += 1;
        on_round(&rules, &mut g);
        assert_eq!(g.world.era, Era::Classical, "{game_speed:?}");
        assert_eq!(g.systems.environment.world_era_transition_turn, None);
    }
}

#[test]
fn world_era_countdown_observes_the_latest_boundary_with_or_without_readiness() {
    let (rules, mut g, first, _) = fixture();
    g.turn = 49;
    let mut ready = g.clone();
    for id in [first, PlayerId(1)] {
        ready.players.get_mut(id).unwrap().era = Era::Classical;
    }
    on_round(&rules, &mut ready);
    assert_eq!(
        ready.systems.environment.world_era_transition_turn,
        Some(59)
    );

    on_round(&rules, &mut g);
    assert_eq!(g.systems.environment.world_era_transition_turn, None);
    g.turn += 1;
    on_round(&rules, &mut g);
    assert_eq!(
        observation(&rules, &g, first).world_era_rounds_remaining,
        Some(10)
    );
    for id in [first, PlayerId(1)] {
        g.players.get_mut(id).unwrap().era = Era::Classical;
    }
    g.turn += 1;
    on_round(&rules, &mut g);
    assert_eq!(g.systems.environment.world_era_transition_turn, Some(60));
    for (game, boundary) in [(&mut ready, 59), (&mut g, 60)] {
        game.turn = boundary - 1;
        on_round(&rules, game);
        assert_eq!(game.world.era, Era::Ancient);
        game.turn += 1;
        on_round(&rules, game);
        assert_eq!(game.world.era, Era::Classical);
    }
}

#[test]
fn world_era_deadline_uses_elapsed_rounds_from_a_later_start_and_stops_in_future() {
    let rules = Arc::new(Ruleset::stock());
    let g = new_game(
        &rules,
        GameConfig {
            game_speed: GameSpeed::Marathon,
            start_era: StartEra::Information,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut original = Simulator::new(Arc::clone(&rules), g).unwrap();
    let g = &mut original.game;
    let opening_turn = g.turn;
    g.turn = opening_turn + 149;
    on_round(&rules, g);
    assert_eq!(g.world.era, Era::Information);
    assert_eq!(g.systems.environment.world_era_transition_turn, None);
    g.turn += 1;
    on_round(&rules, g);
    assert_eq!(
        observation(&rules, g, PlayerId(0)).world_era_rounds_remaining,
        Some(30)
    );

    let snapshot = original.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
    for game in [&mut original.game, &mut restored.game] {
        assert_eq!(
            game.systems.environment.world_era_transition_turn,
            Some(opening_turn + 180)
        );
        game.turn = opening_turn + 179;
        on_round(&rules, game);
        assert_eq!(game.world.era, Era::Information);
        game.turn += 1;
        on_round(&rules, game);
        assert_eq!(game.world.era, Era::Future);
        assert_eq!(
            game.systems.environment.world_era_started,
            opening_turn + 180
        );
        assert_eq!(game.players.get(PlayerId(0)).unwrap().era, Era::Information);
        assert_eq!(
            observation(&rules, game, PlayerId(0)).world_era_rounds_remaining,
            None
        );
        game.turn += 180;
        on_round(&rules, game);
        assert_eq!(game.world.era, Era::Future);
        assert_eq!(
            game.systems.environment.world_era_started,
            opening_turn + 180
        );
        assert_eq!(game.systems.environment.world_era_transition_turn, None);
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
    sim.game.turn = 50;
    on_round(&rules, &mut sim.game);
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let env = &mut snapshot["game"]["systems"]["environment"];
    env.as_object_mut()
        .unwrap()
        .remove("world_era_transition_turn");
    let mut restored =
        Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot.to_string()).unwrap();
    assert_eq!(
        restored.game.systems.environment.world_era_transition_turn,
        None
    );

    let old_observation =
        serde_json::to_value(observation(&rules, &restored.game, PlayerId(0))).unwrap();
    assert!(old_observation.get("world_era_rounds_remaining").is_none());
    let old_observation: EnvironmentObservation = serde_json::from_value(old_observation).unwrap();
    assert_eq!(old_observation.world_era_rounds_remaining, None);

    restored.game.turn += 1;
    on_round(&rules, &mut restored.game);
    assert_eq!(
        restored.game.systems.environment.world_era_transition_turn,
        Some(60)
    );
    assert_eq!(
        observation(&rules, &restored.game, PlayerId(0)).world_era_rounds_remaining,
        Some(9)
    );

    for (current, era, transition) in [
        (30, "Ancient", 39),
        (30, "Ancient", 41),
        (50, "Ancient", 50),
        (52, "Ancient", 61),
        (50, "Future", 60),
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
    g.turn = 60;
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
    g.systems.congress.last_session = 1;
    g.systems.congress.last_any_session = 1;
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
        game.systems.environment.climate_phase = 5;
        let hazard = game.systems.environment.hazards.entry(plot).or_default();
        hazard.fertility.food = 300;
        hazard.fertility.production = 100;
        hazard.weather_fertility.food = 100;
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
        assert_eq!(plot_yield_adjustment(&game, plot).food, 100);
        assert_eq!(plot_yield_adjustment(&game, plot).production, 100);
        game.turn = expected_end - 1;
        assert_eq!(plot_yield_adjustment(&game, plot).food, 100);
        game.turn = expected_end;
        assert_eq!(plot_yield_adjustment(&game, plot).food, 200);
        assert_eq!(plot_yield_adjustment(&game, plot).production, 100);
    }
}

#[test]
fn seeded_maps_offer_a_checked_dam_site_in_the_starting_city() {
    use c6_sim::{engine::Command, production, query};

    let rules = Arc::new(Ruleset::stock());
    for profile in [
        MapProfile::Continents,
        MapProfile::Pangaea,
        MapProfile::IslandPlates,
        MapProfile::InlandSea,
    ] {
        for map_seed in [1, 9, 42] {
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
                .decision()
                .legal_commands
                .into_iter()
                .find(|cmd| matches!(cmd, Command::FoundCity { .. }))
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
            let site = sites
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
            if profile == MapProfile::Continents && map_seed == 1 {
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .technologies
                    .insert("pottery".into());
                resolve_disaster(&rules, &mut sim.game, DisasterKind::Flood, site, 1);
                let bath = Production::Wonder {
                    kind: "great_bath".into(),
                    plot: site,
                    layout: Default::default(),
                };
                sim.execute(
                    actor,
                    Command::SetProduction {
                        city,
                        production: bath.clone(),
                    },
                )
                .unwrap();
                assert_eq!(plot_yield_adjustment(&sim.game, site).faith, 0);
                let cost = query::production_cost_in_city(&rules, &sim.game, city, &bath).unwrap();
                production::add(&rules, &mut sim.game, city, cost).unwrap();
                assert!(c6_sim::engine::complete_city_production(
                    &rules,
                    &mut sim.game,
                    city,
                    &mut vec![],
                ));
                assert_eq!(plot_yield_adjustment(&sim.game, site).faith, 100);
                assert_eq!(river_flood_protection(&sim.game, site), (false, true));
            }
        }
    }
}
