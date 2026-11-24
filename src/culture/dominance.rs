//! Directed Cultural Dominance uses the last settled comparison at equality.
use super::tourism::{
    TouristSettlement, eligible_rival, living_major, stock_domestic_tourists,
    stock_visiting_tourists,
};
use super::*;
use crate::content::STOCK_RULESET_ID;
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
        .is_some_and(|rivals| {
            rivals.contains(&rival)
                && (game.ruleset_id == STOCK_RULESET_ID || eligible_rival(game, actor, rival))
        })
}

/// Explicitly settle every player's flags for standalone scenarios.
pub fn settle_dominance(game: &mut Game) {
    if game.ruleset_id == STOCK_RULESET_ID {
        let actors: Vec<_> = game.players.ids().collect();
        for actor in actors {
            settle_stock_dominance(game, actor);
        }
    } else {
        settle_authored_dominance(game);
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

pub(crate) fn settle_authored_dominance(game: &mut Game) {
    if game.ruleset_id == STOCK_RULESET_ID {
        return;
    }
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

pub(crate) fn prune_authored_dominance(game: &mut Game) {
    if game.ruleset_id == STOCK_RULESET_ID || game.systems.culture.cultural_dominance.is_empty() {
        return;
    }
    let mut flags = std::mem::take(&mut game.systems.culture.cultural_dominance);
    flags.retain(|&actor, rivals| {
        rivals.retain(|&rival| eligible_rival(game, actor, rival));
        !rivals.is_empty()
    });
    game.systems.culture.cultural_dominance = flags;
}
