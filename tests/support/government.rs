use c6_sim::{Command, Simulator, ids::PlayerId, model::Game, rules::Ruleset};
/// Enter the return interval using actual validated government actions.
pub fn enter(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let previous_actor = game.active_player;
    let mut s = Simulator {
        rules: std::sync::Arc::new(rules.clone()),
        game: game.clone(),
    };
    s.game.active_player = actor;
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("political_philosophy".into());
    for key in ["autocracy", "chiefdom"] {
        // Independent fixture opportunities preserve the zero-Gold anarchy scenario.
        s.game.players.get_mut(actor).unwrap().free_configuration = true;
        s.execute(
            actor,
            Command::SetGovernment {
                government: key.into(),
            },
        )
        .unwrap();
    }
    s.game.active_player = previous_actor;
    *game = s.game;
}
