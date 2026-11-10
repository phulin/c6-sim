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
            assert!(units.iter().any(|(_, u)| u.kind == "warrior"));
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
