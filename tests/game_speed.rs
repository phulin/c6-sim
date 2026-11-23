use std::sync::Arc;

use c6_sim::{
    Command, Simulator, environment,
    ids::{CityId, PlotId, UnitId},
    model::Era,
    query,
    research::{self, ResearchKind},
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, TurnLimitMode, new_game},
    trade::{self, TradeRoute},
};

#[test]
fn presets_set_the_saved_scale_and_resolve_the_turn_limit() {
    let rules = Arc::new(Ruleset::stock());
    let config = GameConfig {
        turn_limit: 57,
        ..GameConfig::default()
    };
    let original = new_game(&rules, config.clone()).unwrap();
    let legacy_config = serde_json::to_string(&config).unwrap();
    assert!(!legacy_config.contains("game_speed"));
    assert_eq!(
        serde_json::from_str::<GameConfig>(&legacy_config).unwrap(),
        config
    );
    assert_eq!(original.systems.environment.speed_percent, 0);

    for (name, speed, percent, limit) in [
        ("online", GameSpeed::Online, 50, 250),
        ("quick", GameSpeed::Quick, 67, 330),
        ("standard", GameSpeed::Standard, 100, 500),
        ("epic", GameSpeed::Epic, 150, 750),
        ("marathon", GameSpeed::Marathon, 300, 1500),
    ] {
        assert_eq!(name.parse(), Ok(speed));
        let by_speed = GameConfig {
            game_speed: speed,
            ..GameConfig::default()
        };
        assert_eq!(by_speed.turn_limit_mode(), Ok(TurnLimitMode::ByGameSpeed));
        let by_speed = new_game(&rules, by_speed).unwrap();
        assert_eq!(by_speed.world.turn_limit, limit + 1);
        let chosen = GameConfig {
            game_speed: speed,
            ..config.clone()
        };
        let serialized = serde_json::to_string(&chosen).unwrap();
        let chosen = serde_json::from_str::<GameConfig>(&serialized).unwrap();
        assert_eq!(chosen.game_speed, speed);

        let game = new_game(&rules, chosen).unwrap();
        assert_eq!(game.world.turn_limit, 58);
        assert_eq!(environment::speed_percent(&game), percent);
        assert_eq!(
            game.systems.environment.speed_percent,
            if speed == GameSpeed::Standard {
                0
            } else {
                percent
            },
        );
        assert_eq!(game.rng, original.rng);
        for (class, standard) in &original.systems.culture.people_effects.races {
            let race = &game.systems.culture.people_effects.races[class];
            assert_eq!(race.definition, standard.definition);
            let scaled = i64::from(standard.cost) * i64::from(percent) / 100;
            assert_eq!(i64::from(race.cost), scaled / 500 * 500);
        }
        if speed == GameSpeed::Standard {
            assert!(
                serde_json::to_string(&game).unwrap() == serde_json::to_string(&original).unwrap(),
                "explicit Standard and the default must produce identical saved game state",
            );
        }
        let sim = Simulator::new(rules.clone(), game).unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        let reloaded = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
        assert_eq!(environment::speed_percent(&reloaded.game), percent);
        assert!(
            reloaded.snapshot_json().unwrap() == snapshot,
            "{name} snapshot changed after loading",
        );
    }
    assert!("turbo".parse::<GameSpeed>().is_err());
    assert!(serde_json::from_str::<GameSpeed>(r#""turbo""#).is_err());
}

#[test]
fn an_existing_speed_aware_clock_uses_the_scale_once() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            game_speed: GameSpeed::Marathon,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let route = TradeRoute {
        owner: game.active_player,
        origin: CityId(0),
        destination: CityId(1),
        trader: UnitId(0),
        path: vec![PlotId(0), PlotId(1)],
        path_domains: Vec::new(),
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    };
    // Two turns per journey. The Ancient minimum at 300% is 61 turns.
    assert_eq!(trade::remaining_turns(&game, &route), 62);

    // Supported hand-authored scales survive a snapshot and drive both systems.
    game.systems.environment.speed_percent = 125;
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let reloaded = Simulator::from_snapshot_json(rules, &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(trade::remaining_turns(&reloaded.game, &route), 26);
    let base = reloaded.rules.technologies["pottery"].cost;
    assert_eq!(
        research::full_cost(
            &reloaded.rules,
            &reloaded.game,
            ResearchKind::Technology,
            "pottery"
        ),
        Some(base * 125 / 10_000 * 100),
    );
}

#[test]
fn technology_and_civic_queries_boosts_and_completion_share_the_scaled_price() {
    let mut rules = Ruleset::stock();
    rules.technologies.get_mut("pottery").unwrap().cost = 2502;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 2002;
    let rules = Arc::new(rules);
    let game = new_game(
        &rules,
        GameConfig {
            game_speed: GameSpeed::Quick,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    sim.game.world.era = Era::Classical;
    let actor = sim.game.active_player;
    for (kind, key, price, command) in [
        (
            ResearchKind::Technology,
            "pottery",
            1300,
            Command::ChooseResearch {
                technology: "pottery".into(),
            },
        ),
        (
            ResearchKind::Civic,
            "code_of_laws",
            1000,
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
            },
        ),
    ] {
        assert_eq!(
            query::research_cost(&sim.rules, &sim.game, actor, key, kind.is_civic()),
            Some(price),
        );
        assert!(research::grant_boost(&sim.rules, &mut sim.game, actor, key, kind).unwrap());
        let credit = price * 40 / 100;
        let remaining = price - credit;
        assert_eq!(
            query::research_cost(&sim.rules, &sim.game, actor, key, kind.is_civic()),
            Some(remaining),
        );
        sim.execute(actor, command).unwrap();
        research::credit_income(&sim.rules, &mut sim.game, actor, kind, remaining - 1).unwrap();
        assert!(!kind.completed(sim.game.players.get(actor).unwrap(), key));
        research::credit_income(&sim.rules, &mut sim.game, actor, kind, 4).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert!(kind.completed(player, key));
        assert_eq!(kind.track(player).overflow, 3);
    }
}

#[test]
fn resolved_future_nodes_keep_base_prices_in_the_research_view() {
    let rules = Arc::new(Ruleset::stock());
    let kind = ResearchKind::Technology;
    for (speed, price, remaining) in [
        (GameSpeed::Quick, 154_100, 92_800),
        (GameSpeed::Epic, 345_000, 207_600),
    ] {
        let mut game = new_game(
            &rules,
            GameConfig {
                game_speed: speed,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.world.era = Era::Future;
        let actor = game.active_player;
        let key = game
            .research_layout
            .technologies
            .iter()
            .find(|(key, node)| node.cost > rules.technologies[*key].cost)
            .map(|(key, _)| key.clone())
            .expect("the default seed moves a technology into the 2,300 Science cost group");
        assert_eq!(rules.technologies[&key].cost, 220_000);
        assert!(research::grant_boost(&rules, &mut game, actor, &key, kind).unwrap());
        let sim = Simulator {
            rules: rules.clone(),
            game,
        };
        let observed = sim
            .player_view()
            .unwrap()
            .future_research_node(kind, &key)
            .unwrap();
        assert_eq!(observed.base_cost, 230_000, "{speed:?}");
        assert_eq!(observed.cost, price, "{speed:?}");
        // The stock 40% Eureka truncates its fraction to 102/256 and grants
        // whole Science: 613 on Quick and 1,374 on Epic.
        assert_eq!(observed.remaining_cost, remaining, "{speed:?}");
    }
}
