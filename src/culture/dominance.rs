//! Current, directed cultural dominance; approximate public-reference profile.
use super::tourism::{TouristCounts, living_major, tourist_counts};
use super::*;

/// Ephemeral tourist facts for bulk consumers. Never persisted or cached in Game.
pub struct DominanceFacts {
    tourists: BTreeMap<PlayerId, TouristCounts>,
}
impl DominanceFacts {
    pub fn new(game: &Game) -> Self {
        Self {
            tourists: tourist_counts(game),
        }
    }
    pub fn dominates(&self, actor: PlayerId, target: PlayerId) -> bool {
        actor != target
            && self
                .tourists
                .get(&actor)
                .zip(self.tourists.get(&target))
                .is_some_and(|(actor, target)| actor.visiting() > target.domestic())
    }
}
/// Strict total visiting tourists > target domestic tourists, for living major rivals.
/// See docs/cultural-dominance.md for the public-source disagreement.
pub fn culturally_dominates(game: &Game, actor: PlayerId, target: PlayerId) -> bool {
    if actor == target || !living_major(game, target) {
        return false;
    }
    let visiting = visiting_tourists(game, actor);
    visiting > 0 && visiting > domestic_tourists(game, target)
}
