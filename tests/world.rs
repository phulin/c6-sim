use c6_sim::{
    content::stock_ruleset,
    ids::*,
    model::*,
    query,
    rng::RngStreams,
    setup::{GameConfig, new_game},
    visibility,
};

#[test]
fn seeded_setup_is_reproducible_and_uses_only_map_rng() {
    let rules = stock_ruleset();
    let config = GameConfig::default();
    let a = new_game(&rules, config.clone()).unwrap();
    let b = new_game(&rules, config.clone()).unwrap();
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&b).unwrap()
    );
    let streams = RngStreams::new(config.seed);
    assert_eq!(a.rng.gameplay, streams.gameplay);
    assert_eq!(a.rng.policy, streams.policy);
    assert_ne!(a.rng.map, streams.map);
    let c = new_game(&rules, GameConfig { seed: 2, ..config }).unwrap();
    assert_ne!(
        serde_json::to_string(&a.board).unwrap(),
        serde_json::to_string(&c.board).unwrap()
    );
}

#[test]
fn major_starts_are_fertile_separated_and_have_both_units() {
    let rules = stock_ruleset();
    for seed in 0..16 {
        let game = new_game(
            &rules,
            GameConfig {
                seed,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let mut starts = Vec::new();
        for (id, p) in game
            .players
            .iter()
            .filter(|(_, p)| p.kind == PlayerKind::Major)
        {
            assert!(p.alive);
            let units: Vec<_> = game.units.iter().filter(|(_, u)| u.owner == id).collect();
            assert_eq!(units.len(), 2);
            assert!(units.iter().any(|(_, u)| u.kind == "settler"));
            let starting_military = c6_sim::civilization::replacement_for(
                &rules,
                p,
                c6_sim::civilization::ContentKind::Unit,
                "warrior",
            );
            assert!(units.iter().any(|(_, u)| u.kind == starting_military));
            let start = units[0].1.plot;
            assert!(game.board.has_river(start));
            assert!(
                game.board
                    .neighbors(start)
                    .iter()
                    .all(|n| query::is_passable_land(game.board.get(*n).unwrap()))
            );
            assert!(query::tile_yields(&rules, &game, start).food >= 200);
            for previous in &starts {
                assert!(game.board.distance(start, *previous).unwrap() >= 4);
            }
            starts.push(start);
        }
        assert_eq!(starts.len(), 4);
        assert_eq!(game.cities.len(), 3);
        assert!(!game.world.camps.is_empty());
    }
}

#[test]
fn observations_preserve_last_known_information_without_hidden_truth() {
    let rules = stock_ruleset();
    let mut game = new_game(&rules, GameConfig::default()).unwrap();
    let id = PlayerId(0);
    let unit = game.players.get(id).unwrap().units[0];
    let origin = game.units.get(unit).unwrap().plot;
    let hidden = game
        .board
        .ids()
        .find(|p| !game.players.get(id).unwrap().visible.contains(p))
        .unwrap();
    assert!(
        !visibility::observe(&game, id)
            .unwrap()
            .known_tiles
            .contains_key(&hidden)
    );
    game.board.get_mut(origin).unwrap().resource = Some("uranium".into());
    visibility::refresh_visibility(&rules, &mut game);
    assert!(
        visibility::observe(&game, id).unwrap().known_tiles[&origin]
            .resource
            .is_none()
    );
    let old = game.board.get(origin).unwrap().terrain;
    for uid in game.players.get(id).unwrap().units.clone() {
        game.units.get_mut(uid).unwrap().plot = hidden;
    }
    visibility::refresh_visibility(&rules, &mut game);
    assert!(!game.players.get(id).unwrap().visible.contains(&origin));
    game.board.get_mut(origin).unwrap().terrain = Terrain::Desert;
    let rng_before = game.rng.clone();
    let observation = visibility::observe(&game, id).unwrap();
    assert_eq!(observation.known_tiles[&origin].terrain, old);
    assert!(
        observation
            .units
            .iter()
            .all(|(_, u)| u.owner == id || observation.visible.contains(&u.plot))
    );
    assert_eq!(game.rng, rng_before);
}

#[test]
fn invalid_generation_config_is_an_error() {
    let rules = stock_ruleset();
    assert!(
        new_game(
            &rules,
            GameConfig {
                width: 0,
                ..GameConfig::default()
            }
        )
        .is_err()
    );
    assert!(
        new_game(
            &rules,
            GameConfig {
                major_players: 0,
                ..GameConfig::default()
            }
        )
        .is_err()
    );
    assert!(
        new_game(
            &rules,
            GameConfig {
                width: u32::MAX,
                height: u32::MAX,
                ..GameConfig::default()
            }
        )
        .is_err()
    );
}

#[test]
fn derived_economy_obeys_catalog_and_active_modifiers() {
    let rules = stock_ruleset();
    let mut game = new_game(&rules, GameConfig::default()).unwrap();
    let (city, owner) = game
        .cities
        .iter()
        .next()
        .map(|(id, c)| (id, c.owner))
        .unwrap();
    let before = query::city_yields(&rules, &game, city);
    let housing = query::housing(&rules, &game, city);
    game.players
        .get_mut(owner)
        .unwrap()
        .policies
        .insert("urban_planning".into());
    assert_eq!(
        query::city_yields(&rules, &game, city).production,
        before.production + 100
    );
    game.players.get_mut(owner).unwrap().government = "monarchy".into();
    assert_eq!(query::housing(&rules, &game, city), housing + 2);
    let player = game.players.get(owner).unwrap();
    assert!(query::can_research(&rules, player, "pottery", false));
    assert!(!query::can_research(&rules, player, "writing", false));
    let player = game.players.get_mut(owner).unwrap();
    player.technologies.insert("pottery".into());
    assert!(query::can_research(&rules, player, "writing", false));
}

#[test]
fn theater_adjacency_counts_actual_wonder_tiles_and_respects_placement() {
    let mut rules = stock_ruleset();
    let mut game = new_game(&rules, GameConfig::default()).unwrap();
    let city = game.cities.ids().next().unwrap();
    let center = game.cities.get(city).unwrap().plot;
    let neighbors = game.board.neighbors(center);
    for n in &neighbors {
        let p = game.board.get_mut(*n).unwrap();
        p.district = None;
        p.wonder = None;
    }
    game.world.wonders.insert("pyramids".into(), city);
    assert_eq!(
        query::district_adjacency(&rules, &game, center, "theater_square"),
        c6_sim::yields::Yields::ZERO
    );
    let wonder = neighbors[0];
    game.board.get_mut(wonder).unwrap().wonder = Some("pyramids".into());
    assert_eq!(
        query::district_adjacency(&rules, &game, center, "theater_square"),
        rules.districts["theater_square"].adjacency
    );
    assert_eq!(
        query::tile_yields(&rules, &game, wonder),
        c6_sim::yields::Yields::ZERO
    );
    assert!(!query::workable_plots(&game, city).contains(&wonder));
    let def = rules.districts.get_mut("theater_square").unwrap();
    def.requirements = Default::default();
    def.population_required = 0;
    def.specialty = false;
    assert!(query::can_place_district(&rules, &game, city, wonder, "theater_square").is_err());
}

#[test]
fn expired_trade_routes_do_not_pay_income_while_trader_return_is_blocked() {
    let rules = stock_ruleset();
    let mut game = new_game(&rules, GameConfig::default()).unwrap();
    let (city, owner) = game
        .cities
        .iter()
        .next()
        .map(|(id, c)| (id, c.owner))
        .unwrap();
    let baseline = query::city_yields(&rules, &game, city);
    let yields = c6_sim::yields::Yields {
        gold: 700,
        ..c6_sim::yields::Yields::ZERO
    };
    let route = game.trade_routes.insert(TradeRoute {
        owner,
        origin: city,
        destination: city,
        remaining_turns: 0,
        yields,
    });
    assert_eq!(query::city_yields(&rules, &game, city), baseline);
    game.trade_routes.get_mut(route).unwrap().remaining_turns = 1;
    assert_eq!(query::city_yields(&rules, &game, city), baseline + yields);
}

#[test]
fn trade_capacity_applies_global_and_active_local_sources_once() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};
    let mut rules = stock_ruleset();
    let mut game = new_game(&rules, GameConfig::default()).unwrap();
    let (city, owner) = game
        .cities
        .iter()
        .next()
        .map(|(id, c)| (id, c.owner))
        .unwrap();
    assert_eq!(query::trade_capacity(&rules, &game, owner), 1);
    game.players.get_mut(owner).unwrap().government = "merchant_republic".into();
    game.players
        .get_mut(owner)
        .unwrap()
        .policies
        .insert("charismatic_leader".into());
    assert_eq!(query::trade_capacity(&rules, &game, owner), 4);
    // More cities must not multiply government or policy contributions.
    let extra = game.cities.insert(City {
        owner,
        plot: PlotId(0),
        ..City::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(extra);
    assert_eq!(query::trade_capacity(&rules, &game, owner), 4);
    let district = game.districts.insert(District {
        city,
        kind: "commercial_hub".into(),
        plot: PlotId(1),
        buildings: ["market".into()].into(),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    // The district grants capacity once; its market does not grant a second route.
    assert_eq!(query::trade_capacity(&rules, &game, owner), 5);
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(query::trade_capacity(&rules, &game, owner), 4);
    game.districts.get_mut(district).unwrap().pillaged = false;
    game.districts.get_mut(district).unwrap().buildings.clear();
    assert_eq!(query::trade_capacity(&rules, &game, owner), 5);
    rules
        .wonders
        .get_mut("pyramids")
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Player,
            condition: Condition::Always,
            effect: Effect::TradeCapacity(4),
        });
    game.world.wonders.insert("pyramids".into(), city);
    assert_eq!(query::trade_capacity(&rules, &game, owner), 9);
    game.world.wonders.clear();
    game.players.get_mut(owner).unwrap().policies.clear();
    game.players.get_mut(owner).unwrap().government = "chiefdom".into();
    assert_eq!(query::trade_capacity(&rules, &game, owner), 2);
    game.players
        .get_mut(owner)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Player,
            condition: Condition::HasTechnology("pottery".into()),
            effect: Effect::TradeCapacity(3),
        });
    assert_eq!(query::trade_capacity(&rules, &game, owner), 2);
    game.players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("pottery".into());
    assert_eq!(query::trade_capacity(&rules, &game, owner), 5);
}

#[test]
fn unit_modifiers_include_owned_wonders_and_unpillaged_buildings_once() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};
    let mut rules = stock_ruleset();
    let mut game = new_game(&rules, GameConfig::default()).unwrap();
    let (city, owner) = game
        .cities
        .iter()
        .next()
        .map(|(id, c)| (id, c.owner))
        .unwrap();
    let unit = game.players.get(owner).unwrap().units[0];
    let baseline = query::unit_stats(&rules, &game, unit).unwrap().movement;
    rules
        .wonders
        .get_mut("great_lighthouse")
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Unit,
            condition: Condition::Always,
            effect: Effect::Movement(2),
        });
    game.world.wonders.insert("great_lighthouse".into(), city);
    assert_eq!(
        query::unit_stats(&rules, &game, unit).unwrap().movement,
        baseline + 2
    );
    rules
        .buildings
        .get_mut("market")
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Unit,
            condition: Condition::Always,
            effect: Effect::Movement(1),
        });
    let district = game.districts.insert(District {
        city,
        kind: "commercial_hub".into(),
        buildings: ["market".into()].into(),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    assert_eq!(
        query::unit_stats(&rules, &game, unit).unwrap().movement,
        baseline + 3
    );
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(
        query::unit_stats(&rules, &game, unit).unwrap().movement,
        baseline + 2
    );
    game.world.wonders.clear();
    assert_eq!(
        query::unit_stats(&rules, &game, unit).unwrap().movement,
        baseline
    );
}
