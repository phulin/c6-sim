use c6_sim::{
    Command, Simulator,
    environment::{self, Age},
    ids::PlayerId,
    model::{Era, Game, PlayerKind, Production},
    rules::Ruleset,
    setup::{GameConfig, GameDifficulty, GameSpeed, StartEra, new_game},
};
use std::sync::Arc;

fn config() -> GameConfig {
    GameConfig {
        major_players: 1,
        city_states: 0,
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
fn opening_thresholds_apply_game_speed_and_start_era() {
    let rules = Ruleset::stock();
    for (game_speed, ancient, classical) in [
        (GameSpeed::Online, (8, 19), (11, 22)),
        (GameSpeed::Quick, (9, 22), (12, 25)),
        (GameSpeed::Standard, (11, 25), (14, 28)),
        (GameSpeed::Epic, (12, 27), (15, 30)),
        (GameSpeed::Marathon, (13, 30), (16, 33)),
    ] {
        for (start_era, expected) in [
            (StartEra::Ancient, ancient),
            (StartEra::Classical, classical),
        ] {
            let game = new_game(
                &rules,
                GameConfig {
                    game_speed,
                    start_era,
                    difficulty: Some(GameDifficulty::Deity),
                    ..config()
                },
            )
            .unwrap();
            assert_eq!(
                thresholds(&game, game.active_player),
                expected,
                "{game_speed:?}, {start_era:?}"
            );
        }
    }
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
        .find(|(_, unit)| unit.owner == first && unit.kind == "settler")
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
            production: Production::Unit("warrior".into()),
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
                technology: "pottery".into(),
            },
        )
        .unwrap();
        sim.execute(
            actor,
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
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

#[test]
fn new_thresholds_count_cumulative_ages_and_rebase_earned_score() {
    let rules = Ruleset::stock();
    let mut game = new_game(&rules, config()).unwrap();
    let player = game.active_player;
    let opening_turn = game.turn;
    for (elapsed_rounds, points, age, total, golden_ages, dark_ages, normal, golden) in [
        (60, 32, Age::Golden, 32, 1, 0, 19, 33),
        (120, 33, Age::Golden, 65, 2, 0, 24, 38),
        (180, 23, Age::Dark, 88, 2, 1, 19, 33),
        (240, 33, Age::Heroic, 121, 3, 1, 24, 38),
        (300, 24, Age::Normal, 145, 3, 1, 24, 38),
    ] {
        environment::award_era_score(&mut game, player, points, "test score");
        game.turn = opening_turn + elapsed_rounds;
        environment::on_round(&rules, &mut game);
        let progress = &game.systems.environment.eras[&player];
        assert_eq!((progress.age, progress.start_score), (age, total));
        assert_eq!(
            (progress.golden_ages, progress.dark_ages),
            (golden_ages, dark_ages)
        );
        assert_eq!(thresholds(&game, player), (normal, golden));
    }
}

#[test]
fn loaded_thresholds_apply_through_the_end_of_the_saved_era() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            game_speed: GameSpeed::Online,
            ..config()
        },
    )
    .unwrap();
    let player = game.active_player;
    let progress = game.systems.environment.eras.get_mut(&player).unwrap();
    (progress.dark_threshold, progress.golden_threshold) = (12, 24);
    environment::award_era_score(&mut game, player, 23, "test score");
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let mut restored = Simulator::from_snapshot_json(rules, &sim.snapshot_json().unwrap()).unwrap();

    assert_eq!(thresholds(&restored.game, player), (12, 24));
    restored.game.turn = 31;
    environment::on_round(&restored.rules, &mut restored.game);
    let progress = &restored.game.systems.environment.eras[&player];
    assert_eq!((progress.age, progress.start_score), (Age::Normal, 23));
    assert_eq!(thresholds(&restored.game, player), (11, 22));
}

#[test]
fn thresholds_include_ancient_cities_and_allow_zero_for_both_boundaries() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            game_speed: GameSpeed::Online,
            ..config()
        },
    )
    .unwrap();
    let actor = game.active_player;
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let settler = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&id| sim.game.units.get(id).unwrap().kind == "settler")
        .unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Capital".into(),
        },
    )
    .unwrap();
    environment::init_game(&mut sim.game);
    assert_eq!(thresholds(&sim.game, actor), (9, 20));

    let era = sim.game.systems.environment.eras.get_mut(&actor).unwrap();
    era.age = Age::Dark;
    era.dark_ages = 6;
    sim.game.turn = 31;
    environment::on_round(&rules, &mut sim.game);
    assert_eq!(sim.game.systems.environment.eras[&actor].age, Age::Dark);
    assert_eq!(thresholds(&sim.game, actor), (0, 0));
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(rules, &snapshot).unwrap();

    restored.game.turn = 61;
    environment::on_round(&restored.rules, &mut restored.game);
    assert_eq!(
        restored.game.systems.environment.eras[&actor].age,
        Age::Heroic
    );
}
