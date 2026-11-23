use c6_sim::action_space::resolves;
use c6_sim::{Command, Simulator, ids::PlayerId, model::Phase};

pub fn next_activation(sim: &mut Simulator, owner: PlayerId) {
    assert_eq!(sim.game.active_player, owner);
    let round = sim.game.turn;
    for _ in 0..40 {
        let actor = sim.game.active_player;
        let command = if sim.validate(actor, &Command::EndTurn).is_ok() {
            Command::EndTurn
        } else {
            let view = sim.player_view().unwrap();
            view.action_space()
                .unwrap()
                .representative_commands()
                .into_iter()
                .find(|command| {
                    view.obligations()
                        .iter()
                        .any(|need| resolves(need, command))
                })
                .expect("fixture must resolve a required choice before ending the turn")
        };
        sim.execute(actor, command).unwrap();
        assert_ne!(sim.game.phase, Phase::Finished);
        if sim.game.active_player == owner && sim.game.turn > round {
            assert_eq!(sim.game.turn, round + 1);
            return;
        }
    }
    panic!("did not reach the owner's next activation");
}
