use c6_sim::{
    Command, Simulator, action_space,
    model::Terrain,
    religion::{self, Command::SelectPantheon},
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
    visibility::{self, Observation},
};
use std::sync::Arc;

fn simulator(game_speed: GameSpeed) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            game_speed,
            ..Default::default()
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn select_pantheon(belief: &str) -> Command {
    Command::System(SystemCommand::Religion(SelectPantheon {
        belief: belief.into(),
    }))
}

#[test]
fn pantheon_threshold_and_debit_use_saved_speed() {
    for (speed, custom_percent, whole_faith) in [
        (GameSpeed::Online, None, 12),
        (GameSpeed::Quick, None, 16),
        (GameSpeed::Standard, None, 25),
        (GameSpeed::Epic, None, 37),
        (GameSpeed::Marathon, None, 75),
        (GameSpeed::Standard, Some(1), 1),
    ] {
        let mut sim = simulator(speed);
        let actor = sim.game.active_player;
        if let Some(percent) = custom_percent {
            sim.game.systems.environment.speed_percent = percent;
        }
        let percent = custom_percent.unwrap_or_else(|| speed.percent());
        let cost = whole_faith * 100;
        assert_eq!(religion::pantheon_faith_cost(percent), cost);

        let command = select_pantheon("god_of_the_sea");
        sim.game.players.get_mut(actor).unwrap().faith = cost - 1;
        let before = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &before).unwrap();
        assert!(
            !sim.decision_frame()
                .unwrap()
                .action_space()
                .contains(&command)
        );
        let rejection = sim.execute(actor, command.clone()).unwrap_err();
        assert!(
            rejection
                .to_string()
                .contains(&format!("{whole_faith} Faith"))
        );
        assert_eq!(sim.snapshot_json().unwrap(), before);

        sim.game.players.get_mut(actor).unwrap().faith = cost;
        let decision = sim.decision_frame().unwrap();
        assert!(decision.action_space().contains(&command));
        let observation = serde_json::to_value(decision.observation()).unwrap();
        assert_eq!(
            observation.get("game_speed_percent"),
            (percent != 100)
                .then(|| serde_json::json!(percent))
                .as_ref()
        );
        let observation: Observation = serde_json::from_value(observation).unwrap();
        assert!(action_space::from_observation(&sim.rules, &observation).contains(&command));
        assert_eq!(sim.game.players.get(actor).unwrap().pantheon, None);
        assert!(sim.validate(actor, &command).is_ok());
        sim.execute(actor, command).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(player.faith, 0);
        assert_eq!(player.pantheon.as_deref(), Some("god_of_the_sea"));

        sim.game.players.get_mut(actor).unwrap().faith = cost;
        let before = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &before).unwrap();
        let second_choice = select_pantheon("divine_spark");
        assert!(
            !sim.decision_frame()
                .unwrap()
                .action_space()
                .contains(&second_choice)
        );
        assert!(sim.execute(actor, second_choice).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }
}

#[test]
fn pantheon_deployment_is_checked_before_the_scaled_debit() {
    let mut sim = simulator(GameSpeed::Epic);
    let actor = sim.game.active_player;
    let found = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|command| matches!(command, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, found).unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.faith = 3_701;
    let city = player.capital.unwrap();
    let center = sim.game.cities.get(city).unwrap().plot;
    let neighbors = sim.game.board.neighbors(center);
    let deployment = neighbors
        .iter()
        .copied()
        .find(|&plot| !sim.game.units.iter().any(|(_, unit)| unit.plot == plot))
        .unwrap();
    for plot in std::iter::once(center).chain(neighbors) {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let command = select_pantheon("religious_settlements");
    assert!(
        !sim.decision_frame()
            .unwrap()
            .action_space()
            .contains(&command)
    );
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(actor, command.clone())
            .unwrap_err()
            .to_string()
            .contains("no legal capital deployment")
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);

    sim.game.board.get_mut(deployment).unwrap().terrain = Terrain::Grassland;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(
        sim.decision_frame()
            .unwrap()
            .action_space()
            .contains(&command)
    );
    let units_before = sim.game.units.len();
    sim.execute(actor, command).unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().faith, 1);
    assert_eq!(sim.game.units.len(), units_before + 1);
    assert!(sim.game.units.iter().any(|(_, unit)| {
        unit.owner == actor && unit.kind == "settler" && unit.plot == deployment
    }));
    assert_eq!(religion::border_growth_percent(&sim.game, actor), 15);
}
