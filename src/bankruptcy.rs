//! Budget shortfalls and unit disbanding. See `docs/city-economy.md#amenities-and-bankruptcy`.
use crate::{ids::PlayerId, model::Game, rules::Ruleset};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Economic history: the last unfunded budget.
/// Unit losses change the roster, so this consequence cannot be reconstructed from
/// the surviving army. It persists until the owner's next budget settlement.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub last_shortfall: BTreeMap<PlayerId, u32>,
}

/// The last treasury settlement applies the same penalty in every owned city.
pub fn amenity_penalty(game: &Game, actor: PlayerId) -> i32 {
    if game
        .players
        .get(actor)
        .is_none_or(|player| !player.kind.uses_gold_budget())
    {
        return 0;
    }
    let shortfall = game
        .systems
        .bankruptcy
        .last_shortfall
        .get(&actor)
        .copied()
        .unwrap_or(0);
    if shortfall == 0 {
        return 0;
    }
    1 + (shortfall.div_ceil(100) / 10) as i32
}

/// Check the result of the owner's recurring treasury settlement.
pub(crate) fn settle(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let Some(player) = game.players.get_mut(actor) else {
        return Vec::new();
    };
    if !player.kind.uses_gold_budget() {
        return Vec::new();
    }
    let shortfall = player.gold.min(0).unsigned_abs();
    player.gold = player.gold.max(0);
    game.systems
        .bankruptcy
        .last_shortfall
        .insert(actor, shortfall);
    // Floor a negative balance to whole Gold before applying the threshold.
    let losses = (shortfall.div_ceil(100) / 10) as usize;
    if losses == 0 {
        return Vec::new();
    }
    let mut events = Vec::new();
    for _ in 0..losses {
        let mut children_by_carrier = BTreeMap::<_, usize>::new();
        for aircraft in game.systems.air.aircraft.values() {
            if let crate::air::Base::Carrier(carrier) = aircraft.base {
                *children_by_carrier.entry(carrier).or_default() += 1;
            }
        }
        let mut chosen = None;
        let mut fewest_children = usize::MAX;
        let mut fewest_promotions = u32::MAX;
        for id in crate::unit_economy::bankruptcy_candidates(rules, game, actor) {
            let children = children_by_carrier.get(&id).copied().unwrap_or(0);
            let promotions = crate::tactics::promotion_level(game, id);
            if children < fewest_children {
                chosen = Some(id);
                fewest_children = children;
            }
            if promotions < fewest_promotions {
                chosen = Some(id);
                fewest_promotions = promotions;
            }
        }
        let Some(id) = chosen else {
            break;
        };
        crate::lifecycle::remove_unit_with_cargo(rules, game, id);
        events.push(format!(
            "Bankruptcy disbanded unit {} for player {}",
            id.0, actor.0
        ));
    }
    let player = game.players.get_mut(actor).unwrap();
    if !events.is_empty()
        && player.kind == crate::model::PlayerKind::Major
        && player.cities.is_empty()
        && player.units.is_empty()
    {
        crate::lifecycle::eliminate_player(rules, game, actor);
        events.push(format!("Player {} eliminated after bankruptcy", actor.0));
    }
    events
}

pub(crate) fn validate_state(game: &Game) -> Result<(), String> {
    if game
        .systems
        .bankruptcy
        .last_shortfall
        .iter()
        .any(|(id, shortfall)| {
            game.players
                .get(*id)
                .is_none_or(|player| !player.kind.uses_gold_budget())
                || *shortfall > 2_147_483_648
        })
    {
        return Err("invalid bankruptcy settlement history".into());
    }
    Ok(())
}
