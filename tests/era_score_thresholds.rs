use c6_sim::research::membership::TechnologyId;
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, Simulator,
    environment::{self, Age},
    ids::PlayerId,
    model::{Era, Game, PlayerKind, Production},
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
};
use std::sync::Arc;

fn config() -> GameConfig {
    GameConfig {
        major_players: 1,
        city_states: 0,
        natural_wonder_pool: Some(Vec::new()),
        barbarians: false,
        tribal_villages: false,
        ..GameConfig::default()
    }
}

fn thresholds(game: &Game, player: PlayerId) -> (i32, i32) {
    let progress = &game.systems.environment.eras[&player];
    (progress.dark_threshold, progress.golden_threshold)
}

#[test]
fn city_count_and_exact_scores_take_effect_when_the_round_wraps() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            game_speed: GameSpeed::Online,
            major_players: 2,
            ..config()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let (first, second) = (PlayerId(0), PlayerId(1));
    sim.game.turn = 30;
    sim.game.systems.environment.world_era_transition_turn = Some(31);

    let settler = sim
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == first && unit.kind == UnitKind::Settler)
        .unwrap()
        .0;
    sim.execute(
        first,
        Command::FoundCity {
            settler,
            name: "First City".into(),
        },
    )
    .unwrap();
    let city = sim.game.players.get(first).unwrap().cities[0];
    sim.execute(
        first,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    )
    .unwrap();

    for (actor, score) in [(first, 19), (second, 7)] {
        assert_eq!(sim.game.turn, 30);
        assert_eq!(sim.game.world.era, Era::Ancient);
        let view = sim.player_view().unwrap();
        assert_eq!(view.player(), actor);
        assert_eq!(view.world_era_rounds_remaining(), Some(1));
        let current = sim.game.players.get(actor).unwrap().era_score;
        environment::award_era_score(&mut sim.game, actor, score - current, "test score");
        assert_eq!(thresholds(&sim.game, actor), (8, 19));
        sim.execute(
            actor,
            Command::ChooseResearch {
                technology: TechnologyId::Pottery,
            },
        )
        .unwrap();
        sim.execute(actor, Command::EndTurn).unwrap();
    }

    let free_cities = sim.game.active_player;
    assert_eq!(
        sim.game.players.get(free_cities).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(sim.game.turn, 30);
    assert_eq!(sim.game.world.era, Era::Ancient);
    sim.execute(free_cities, Command::EndTurn).unwrap();

    assert_eq!(sim.game.turn, 31);
    assert_eq!(sim.game.world.era, Era::Classical);
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), first);
    assert_eq!(view.world_era_rounds_remaining(), None);
    let first_era = view.era_progress().unwrap();
    assert_eq!((first_era.age, first_era.start_score), (Age::Golden, 19));
    assert_eq!(
        (first_era.dark_threshold, first_era.golden_threshold),
        (17, 28)
    );
    sim.game.active_player = second;
    let view = sim.player_view().unwrap();
    let second_era = view.era_progress().unwrap();
    assert_eq!((second_era.age, second_era.start_score), (Age::Dark, 7));
    assert_eq!(
        (second_era.dark_threshold, second_era.golden_threshold),
        (6, 17)
    );
}
