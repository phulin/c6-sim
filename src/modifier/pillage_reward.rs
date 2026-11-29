use super::recipient::{TradeRouteModifier, UnitModifier};
use crate::{
    ids::PlayerId,
    model::Game,
    ordinary_content::{active_trade_route_policy_modifiers, active_unit_policy_modifiers},
    rules::Ruleset,
};

pub(crate) fn tile_pillage_reward_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i128 {
    active_unit_policy_modifiers(rules, game, actor)
        .filter_map(|modifier| match *modifier {
            UnitModifier::TilePillageYieldPercent(percent) => Some(i128::from(percent)),
            _ => None,
        })
        .sum()
}

pub(crate) fn trade_route_plunder_reward_percent(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> i128 {
    active_trade_route_policy_modifiers(rules, game, actor)
        .filter_map(|modifier| match *modifier {
            TradeRouteModifier::PlunderYieldPercent(percent) => Some(i128::from(percent)),
            _ => None,
        })
        .sum()
}
