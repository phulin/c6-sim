use super::{Operation, Value, Values};
use crate::model::DistrictKind;
use crate::{
    ids::PlayerId,
    model::{Feature, Game, Plot, Terrain},
    ordinary_content::{PolicyEffect, active_policy_effects},
    rules::Ruleset,
    yields::Yields,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictAdjacencyRecipient {
    /// Applies to the policy owner's districts with this effective family key.
    OwnedDistrictFamily(DistrictKind),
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

    fn term(&self) -> Option<(DistrictKind, i32)> {
        let DistrictAdjacencyRecipient::OwnedDistrictFamily(family) = &self.recipient;
        match self.operation {
            Operation::AddPercent(Value::DistrictAdjacency(percent)) => Some((*family, percent)),
            _ => None,
        }
    }
}

/// The terrain or feature recorded on one adjacent plot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdjacentPlotCondition {
    Terrain(Terrain),
    Feature(Feature),
}

impl AdjacentPlotCondition {
    fn matches(self, plot: &Plot) -> bool {
        match self {
            Self::Terrain(terrain) => plot.terrain == terrain,
            Self::Feature(feature) => plot.feature == Some(feature),
        }
    }
}

/// Adds a yield for each adjacent plot that meets the condition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DistrictAdjacencyYieldModifier {
    pub recipient: DistrictAdjacencyRecipient,
    pub adjacent: AdjacentPlotCondition,
    pub operation: Operation,
}

impl DistrictAdjacencyYieldModifier {
    pub(crate) fn is_valid(&self, rules: &Ruleset) -> bool {
        let DistrictAdjacencyRecipient::OwnedDistrictFamily(family) = &self.recipient;
        self.yield_value().is_some()
            && rules.districts.contains_key(*family)
            && rules
                .unique_content
                .get(family.as_str())
                .is_none_or(|unique| unique.replaces.is_none())
    }

    pub(crate) fn applies_to(&self, family: &str) -> bool {
        let DistrictAdjacencyRecipient::OwnedDistrictFamily(target) = &self.recipient;
        target.as_str() == family
    }

    fn yield_value(&self) -> Option<Value> {
        match self.operation {
            Operation::Add(value) if value.is_yield() => Some(value),
            _ => None,
        }
    }

    pub(crate) fn contribution<'a>(&self, plots: impl Iterator<Item = &'a Plot>) -> Yields {
        let Some(value) = self.yield_value() else {
            return Yields::ZERO;
        };
        let count = plots.filter(|plot| self.adjacent.matches(plot)).count() as i32;
        let mut amount = Values::default();
        amount.add(value);
        amount.yields.scale_percent(count * 100)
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
            PolicyEffect::DistrictAdjacencyModifier(modifier) => modifier
                .term()
                .map(|(kind, percent)| (kind.as_str(), percent)),
            PolicyEffect::Adjacency(family, percent) => Some((family.as_str(), *percent)),
            _ => None,
        })
        .filter_map(|(target, percent)| (target == family).then_some(percent))
        .sum()
}
