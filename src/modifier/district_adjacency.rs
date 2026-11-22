use super::{Operation, Value};
use crate::{
    ids::PlayerId,
    model::{Game, Key},
    ordinary_content::{PolicyEffect, active_policy_effects},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictAdjacencyRecipient {
    /// Applies to the policy owner's districts with this effective family key.
    OwnedDistrictFamily(Key),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DistrictAdjacencyModifier {
    pub recipient: DistrictAdjacencyRecipient,
    pub operation: Operation,
}

impl DistrictAdjacencyModifier {
    pub(crate) fn is_valid(&self, rules: &Ruleset) -> bool {
        self.term()
            .is_some_and(|(family, _)| rules.districts.contains_key(family))
    }

    fn term(&self) -> Option<(&str, i32)> {
        let DistrictAdjacencyRecipient::OwnedDistrictFamily(family) = &self.recipient;
        match self.operation {
            Operation::AddPercent(Value::DistrictAdjacency(percent)) => Some((family, percent)),
            _ => None,
        }
    }
}

pub(crate) fn policy_district_adjacency_percent(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    family: &str,
) -> i32 {
    active_policy_effects(rules, game, owner)
        .filter_map(|effect| match effect {
            PolicyEffect::DistrictAdjacencyModifier(modifier) => modifier.term(),
            PolicyEffect::Adjacency(family, percent) => Some((family, *percent)),
            _ => None,
        })
        .filter_map(|(target, percent)| (target == family).then_some(percent))
        .sum()
}
