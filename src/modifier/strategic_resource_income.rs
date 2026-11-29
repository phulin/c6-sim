use super::recipient::PlayerModifier;
use crate::model::ResourceKind;
use crate::{
    ids::PlayerId,
    model::Game,
    ordinary_content::active_player_policy_modifiers,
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

pub(crate) fn valid_strategic_resources(rules: &Ruleset, resources: &[ResourceKind]) -> bool {
    !resources.is_empty()
        && resources.iter().all(|key| {
            rules
                .resources
                .get(*key)
                .is_some_and(|resource| resource.class == ResourceClass::Strategic)
        })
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
    for modifier in active_player_policy_modifiers(rules, game, actor) {
        let PlayerModifier::StrategicResourceIncome {
            resources,
            source,
            per_deposit,
        } = modifier
        else {
            continue;
        };
        for (index, key) in resources.iter().enumerate() {
            if resources[..index].contains(key) {
                continue;
            }
            let rate = rates.entry(*key).or_default();
            match source {
                ConnectedDeposit => rate.connected += i64::from(*per_deposit),
                ExtractingImprovement => rate.extracting += i64::from(*per_deposit),
            }
        }
    }
    rates
}
