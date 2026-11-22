//! Policy adjustments scoped to a role and stage of a spy operation.
use super::{Operation, Value};
use crate::{
    ids::PlayerId,
    model::Game,
    ordinary_content::{PolicyEffect, active_policy_effects},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpyOperationRecipient {
    /// The policy owner's spy making an offensive check.
    OffensiveCheck,
    /// The policy owner's city targeted by a foreign operation.
    /// Positive rank adjustments reduce the foreign spy's effective rank.
    ForeignOperationInCity,
    /// The duration of the policy owner's spy mission, including Counterspy.
    MissionDuration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpyOperationModifier {
    pub recipient: SpyOperationRecipient,
    pub operation: Operation,
}

impl SpyOperationModifier {
    pub(crate) fn is_valid(self) -> bool {
        self.amount().is_some()
    }

    fn amount(self) -> Option<i32> {
        use SpyOperationRecipient::*;
        match (self.recipient, self.operation) {
            (OffensiveCheck | ForeignOperationInCity, Operation::Add(Value::SpyRank(n)))
            | (MissionDuration, Operation::AddPercent(Value::SpyMissionDuration(n))) => Some(n),
            _ => None,
        }
    }
}

/// Resolve the policy owner's contribution after the caller establishes the operation's role.
pub(crate) fn spy_policy_adjustment(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    recipient: SpyOperationRecipient,
) -> i32 {
    use SpyOperationRecipient::*;
    active_policy_effects(rules, game, owner)
        .filter_map(|effect| match (recipient, effect) {
            (_, PolicyEffect::SpyOperationModifier(modifier))
                if modifier.recipient == recipient =>
            {
                modifier.amount()
            }
            (OffensiveCheck, PolicyEffect::SpyOffense(n))
            | (ForeignOperationInCity, PolicyEffect::SpyDefense(n))
            | (MissionDuration, PolicyEffect::SpyTimePercent(n)) => Some(*n),
            _ => None,
        })
        .sum()
}
