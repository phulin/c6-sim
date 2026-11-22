//! Directed Cultural Dominance uses the last settled comparison at equality.
use super::tourism::{TouristSettlement, eligible_rival};
use super::*;
use std::cmp::Ordering;

/// Borrowed directed dominance for bulk consumers.
pub struct DominanceFacts<'a> {
    game: &'a Game,
}

impl<'a> DominanceFacts<'a> {
    pub fn new(game: &'a Game) -> Self {
        Self { game }
    }

    pub fn dominates(&self, actor: PlayerId, rival: PlayerId) -> bool {
        culturally_dominates(self.game, actor, rival)
    }
}

pub fn culturally_dominates(game: &Game, actor: PlayerId, rival: PlayerId) -> bool {
    game.systems
        .culture
        .cultural_dominance
        .get(&actor)
        .is_some_and(|rivals| rivals.contains(&rival) && eligible_rival(game, actor, rival))
}

/// Reconcile the directed flags after all inputs to this settlement have changed.
pub fn settle_dominance(game: &mut Game) {
    let counts = TouristSettlement::new(game).counts;
    let mut previous = std::mem::take(&mut game.systems.culture.cultural_dominance);
    for (&actor, actor_counts) in &counts {
        if actor_counts.visiting == 0 && !previous.contains_key(&actor) {
            continue;
        }
        let mut rivals = previous.remove(&actor).unwrap_or_default();
        rivals.retain(|&rival| eligible_rival(game, actor, rival));
        for (&rival, other) in &counts {
            match actor_counts.visiting.cmp(&other.domestic) {
                Ordering::Greater if eligible_rival(game, actor, rival) => {
                    rivals.insert(rival);
                }
                Ordering::Less => {
                    rivals.remove(&rival);
                }
                _ => {}
            }
        }
        if !rivals.is_empty() {
            game.systems
                .culture
                .cultural_dominance
                .insert(actor, rivals);
        }
    }
}

pub(crate) fn prune_dominance(game: &mut Game) {
    if game.systems.culture.cultural_dominance.is_empty() {
        return;
    }
    let mut flags = std::mem::take(&mut game.systems.culture.cultural_dominance);
    flags.retain(|&actor, rivals| {
        rivals.retain(|&rival| eligible_rival(game, actor, rival));
        !rivals.is_empty()
    });
    game.systems.culture.cultural_dominance = flags;
}
