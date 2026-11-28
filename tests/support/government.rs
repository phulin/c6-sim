use c6_sim::model::GovernmentKind;
use c6_sim::research::membership::CivicId;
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
        .insert(CivicId::PoliticalPhilosophy);
    for key in [GovernmentKind::Autocracy, GovernmentKind::Chiefdom] {
        // Independent fixture opportunities preserve the zero-Gold anarchy scenario.
        let player = s.game.players.get_mut(actor).unwrap();
        player.free_configuration = true;
        player.last_government_adoption_turn = None;
        s.execute(actor, Command::SetGovernment { government: key })
            .unwrap();
    }
    s.game.active_player = previous_actor;
    *game = s.game;
}
