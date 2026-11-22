//! Budget shortfalls and unit disbanding. See `docs/city-economy.md#amenities-and-bankruptcy`.
use crate::{
    ids::PlayerId,
    model::Game,
    rules::{Ruleset, UnitClass},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Economic history: the last unfunded budget and actual intervening installments.
/// Unit losses change the roster, so this consequence cannot be reconstructed from
/// the surviving army. It persists until the owner's next budget settlement.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub last_shortfall: BTreeMap<PlayerId, u32>,
    pub pending_installments: BTreeMap<PlayerId, i64>,
}

/// One amenity per complete ten Gold, identically in every owned city.
/// Gold uses hundredths. Reads per-player settlement history without scanning units or cities.
pub fn amenity_penalty(game: &Game, actor: PlayerId) -> i32 {
    if game
        .players
        .get(actor)
        .is_none_or(|player| !player.kind.uses_gold_budget() || player.gold > 0)
    {
        return 0;
    }
    (game
        .systems
        .bankruptcy
        .last_shortfall
        .get(&actor)
        .copied()
        .unwrap_or(0)
        / 1_000) as i32
}

/// Record a transfer already applied to treasury, not another charge or credit.
pub(crate) fn record_installment(game: &mut Game, actor: PlayerId, amount: i64) {
    if game
        .players
        .get(actor)
        .is_none_or(|player| !player.kind.uses_gold_budget())
    {
        return;
    }
    let net = game
        .systems
        .bankruptcy
        .pending_installments
        .entry(actor)
        .or_default();
    *net = net.saturating_add(amount);
}

/// Run once after the incoming economy and its semantic effects settle.
pub(crate) fn settle(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    opening_gold: i32,
) -> Vec<String> {
    let Some(player) = game.players.get(actor) else {
        return Vec::new();
    };
    if !player.kind.uses_gold_budget() {
        return Vec::new();
    }
    let closing = i64::from(player.gold);
    let installments = game
        .systems
        .bankruptcy
        .pending_installments
        .remove(&actor)
        .unwrap_or(0);
    let net = (closing - i64::from(opening_gold)).saturating_add(installments);
    // Old debt is retained but never increases today's shortfall. Savings absorb
    // expenses before consequences; positive cashflow clears the old consequence.
    let shortfall = closing
        .saturating_neg()
        .max(0)
        .min(net.saturating_neg().max(0)) as u32;
    game.systems
        .bankruptcy
        .last_shortfall
        .insert(actor, shortfall);
    let losses = (shortfall / 1_000) as usize;
    if losses == 0 {
        return Vec::new();
    }
    let mut units = game.players.get(actor).unwrap().units.clone();
    units.sort_unstable();
    let mut events = Vec::new();
    let mut disbanded = 0;
    for id in units {
        if disbanded == losses {
            break;
        }
        let eligible = game
            .units
            .get(id)
            .filter(|unit| unit.owner == actor)
            .and_then(|unit| rules.units.get(&unit.kind))
            .is_some_and(|def| {
                !matches!(
                    def.class,
                    UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                )
            });
        if !eligible {
            continue;
        }
        crate::lifecycle::remove_unit_with_cargo(rules, game, id);
        disbanded += 1;
        events.push(format!(
            "Bankruptcy disbanded unit {} for player {}",
            id.0, actor.0
        ));
    }
    let player = game.players.get_mut(actor).unwrap();
    if player.kind == crate::model::PlayerKind::Major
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
        || game
            .systems
            .bankruptcy
            .pending_installments
            .keys()
            .any(|id| {
                game.players
                    .get(*id)
                    .is_none_or(|player| !player.kind.uses_gold_budget())
            })
    {
        return Err("invalid bankruptcy settlement history".into());
    }
    Ok(())
}
