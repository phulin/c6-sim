//! Directed Cultural Dominance uses the last settled comparison at equality.
use super::tourism::{
    eligible_rival, living_major, stock_domestic_tourists, stock_visiting_tourists,
};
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
        .is_some_and(|rivals| rivals.contains(&rival))
}

/// Explicitly settle every player's flags for standalone scenarios.
pub fn settle_dominance(game: &mut Game) {
    {
        let actors: Vec<_> = game.players.ids().collect();
        for actor in actors {
            settle_stock_dominance(game, actor);
        }
    }
}

pub(super) fn settle_stock_dominance(game: &mut Game, actor: PlayerId) {
    if !living_major(game, actor) {
        return;
    }
    let visiting = stock_visiting_tourists(game, actor);
    let mut flags = game
        .systems
        .culture
        .cultural_dominance
        .remove(&actor)
        .unwrap_or_default();
    for (rival, p) in game.players.iter() {
        if !p.alive || p.kind != PlayerKind::Major || rival == actor {
            continue;
        }
        if !eligible_rival(game, actor, rival) {
            flags.remove(&rival);
            continue;
        }
        match visiting.cmp(&stock_domestic_tourists(game, rival)) {
            Ordering::Greater => {
                flags.insert(rival);
            }
            Ordering::Less => {
                flags.remove(&rival);
            }
            Ordering::Equal => {}
        }
    }
    if !flags.is_empty() {
        game.systems.culture.cultural_dominance.insert(actor, flags);
    }
}
