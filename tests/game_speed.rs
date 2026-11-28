use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use std::sync::Arc;

use c6_sim::{
    Command, Simulator,
    ids::{CityId, PlotId, UnitId},
    model::Era,
    query,
    research::{self, ResearchKind},
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    trade::{self, TradeRoute},
};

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
    let base = reloaded.rules.technologies[&ResearchKey::Technology(TechnologyId::Pottery)].cost;
    assert_eq!(
        research::full_cost(
            &reloaded.rules,
            &reloaded.game,
            ResearchKind::Technology,
            &ResearchKey::Technology(TechnologyId::Pottery)
        ),
        Some(base * 125 / 10_000 * 100),
    );
}

#[test]
fn technology_and_civic_queries_boosts_and_completion_share_the_scaled_price() {
    let mut rules = Ruleset::stock();
    rules
        .technologies
        .get_mut(&ResearchKey::Technology(TechnologyId::Pottery))
        .unwrap()
        .cost = 2502;
    rules
        .civics
        .get_mut(&ResearchKey::Civic(CivicId::CodeOfLaws))
        .unwrap()
        .cost = 2002;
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
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    for (kind, key, price) in [
        (
            ResearchKind::Technology,
            &ResearchKey::Technology(TechnologyId::Pottery),
            1300,
        ),
        (
            ResearchKind::Civic,
            &ResearchKey::Civic(CivicId::CodeOfLaws),
            1000,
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
