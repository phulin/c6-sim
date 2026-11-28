use super::{Operation, Value};
use crate::model::ResourceKind;
use crate::{
    ids::PlayerId,
    model::Game,
    ordinary_content::{PolicyEffect, active_policy_effects},
    rules::{ResourceClass, Ruleset},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrategicResourceSource {
    /// Includes revealed deposits covered by a City Center, district, or wonder.
    ConnectedDeposit,
    /// Requires a working improvement that extracts the resource on the tile.
    ExtractingImprovement,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrategicResourceIncomeModifier {
    pub resources: Vec<ResourceKind>,
    pub source: StrategicResourceSource,
    pub operation: Operation,
}

impl StrategicResourceIncomeModifier {
    fn amount(&self) -> Option<i32> {
        match self.operation {
            Operation::Add(Value::StrategicResourceIncome(amount)) => Some(amount),
            _ => None,
        }
    }

    pub(crate) fn is_valid(&self, rules: &Ruleset) -> bool {
        self.amount().is_some()
            && !self.resources.is_empty()
            && self.resources.iter().all(|key| {
                rules
                    .resources
                    .get(*key)
                    .is_some_and(|resource| resource.class == ResourceClass::Strategic)
            })
    }
}

#[derive(Default)]
pub(crate) struct StrategicResourceIncomeRates {
    connected: i64,
    extracting: i64,
}

impl StrategicResourceIncomeRates {
    pub(crate) fn bonus(&self, extracting_improvement: bool) -> i64 {
        self.connected
            + if extracting_improvement {
                self.extracting
            } else {
                0
            }
    }
}

pub(crate) fn strategic_resource_policy_income(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<ResourceKind, StrategicResourceIncomeRates> {
    use StrategicResourceSource::{ConnectedDeposit, ExtractingImprovement};

    let mut rates = BTreeMap::<_, StrategicResourceIncomeRates>::new();
    for effect in active_policy_effects(rules, game, actor) {
        let (resources, source, amount) = match effect {
            PolicyEffect::StrategicResourceIncomeModifier(modifier) => {
                let Some(amount) = modifier.amount() else {
                    continue;
                };
                (&modifier.resources, modifier.source, amount)
            }
            PolicyEffect::ResourceAccumulation(resources, amount) => {
                (resources, ConnectedDeposit, *amount)
            }
            _ => continue,
        };
        for (index, key) in resources.iter().enumerate() {
            if resources[..index].contains(key) {
                continue;
            }
            let rate = rates.entry(*key).or_default();
            match source {
                ConnectedDeposit => rate.connected += i64::from(amount),
                ExtractingImprovement => rate.extracting += i64::from(amount),
            }
        }
    }
    rates
}
