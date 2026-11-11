//! Current, directed cultural dominance; approximate public-reference profile.
use super::*;

/// Ephemeral tourist facts for bulk consumers. Never persisted or cached in Game.
pub struct DominanceFacts {
    tourists: BTreeMap<PlayerId, (u32, u32)>,
}
impl DominanceFacts {
    pub fn new(game: &Game) -> Self {
        Self {
            tourists: game
                .players
                .iter()
                .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
                .map(|(id, _)| {
                    (
                        id,
                        (visiting_tourists(game, id), domestic_tourists(game, id)),
                    )
                })
                .collect(),
        }
    }
    pub fn dominates(&self, actor: PlayerId, target: PlayerId) -> bool {
        actor != target
            && self
                .tourists
                .get(&actor)
                .zip(self.tourists.get(&target))
                .is_some_and(|(actor, target)| actor.0 > target.1)
    }
}
/// Strict total visiting tourists > target domestic tourists, for living major rivals.
/// See docs/cultural-dominance.md for the public-source disagreement.
pub fn culturally_dominates(game: &Game, actor: PlayerId, target: PlayerId) -> bool {
    actor != target
        && [actor, target].into_iter().all(|id| {
            game.players
                .get(id)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        })
        && visiting_tourists(game, actor) > domestic_tourists(game, target)
}
