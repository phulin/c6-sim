use super::{Operation, Value};
use crate::{
    ids::PlayerId,
    model::Game,
    ordinary_content::{PolicyEffect, active_policy_effects},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PillageRewardChannel {
    /// Infrastructure yields from Pillage and Coastal Raid.
    TilePillage,
    TradeRoutePlunder,
}

impl Operation {
    pub(crate) fn pillage_reward(self) -> Option<(PillageRewardChannel, i32)> {
        match self {
            Self::AddPercent(Value::PillageReward { channel, percent }) => Some((channel, percent)),
            _ => None,
        }
    }
}

pub(crate) fn pillage_reward_percent(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    channel: PillageRewardChannel,
) -> i128 {
    active_policy_effects(rules, game, actor)
        .filter_map(|effect| match *effect {
            PolicyEffect::PillageRewardModifier(operation) => operation
                .pillage_reward()
                .filter(|&(target, _)| target == channel)
                .map(|(_, percent)| percent),
            PolicyEffect::PillageYieldPercent {
                percent,
                trade_routes,
            } => match channel {
                PillageRewardChannel::TilePillage => Some(percent),
                PillageRewardChannel::TradeRoutePlunder => trade_routes.then_some(percent),
            },
            PolicyEffect::TradePlunderYieldPercent(percent) => {
                (channel == PillageRewardChannel::TradeRoutePlunder).then_some(percent)
            }
            _ => None,
        })
        .map(i128::from)
        .sum()
}
