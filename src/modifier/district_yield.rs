use super::{Operation, RecipientCondition, RecipientKind, Rule, Value, Values, YieldChannel};
use crate::{
    civilization::{ContentKind, infrastructure},
    model::{City, Game},
    production::district_completed,
    query::district_adjacency,
    rules::Ruleset,
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::cell::LazyCell;

#[derive(Clone, Copy)]
pub(crate) enum DistrictYieldRecipient<'a> {
    OperationalFamilies(&'static [&'static str]),
    OperationalFamily(&'a str),
    /// Placed specialty districts count as soon as they are present in the city.
    UnpillagedSpecialty,
}

/// An additional yield equal to the selected live adjacency yield.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DistrictAdjacencyYieldCopy {
    pub source: YieldChannel,
    pub target: YieldChannel,
}

impl DistrictAdjacencyYieldCopy {
    pub(crate) fn value(self, adjacency: Yields) -> Value {
        self.target.value(self.source.amount(adjacency))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum DistrictYieldOperation {
    Add(Value),
    /// Adds a copy of the current adjacency without changing the source yield.
    CopyAdjacency {
        source: YieldChannel,
        target: YieldChannel,
    },
}

impl DistrictYieldOperation {
    fn value(self, adjacency: impl FnOnce() -> Yields) -> Value {
        match self {
            Self::Add(value) => value,
            Self::CopyAdjacency { source, target } => {
                DistrictAdjacencyYieldCopy { source, target }.value(adjacency())
            }
        }
    }
}

pub(crate) const COAL_PLANT_ADJACENCY: DistrictAdjacencyYieldCopy = DistrictAdjacencyYieldCopy {
    source: YieldChannel::Production,
    target: YieldChannel::Production,
};

/// The caller supplies an operating building and its host's current adjacency.
pub(crate) fn operating_building_adjacency_yields(
    building: &str,
    rules: &[Rule],
    adjacency: impl Fn() -> Yields,
) -> Yields {
    let mut operations = rules.iter().filter_map(Rule::host_district_adjacency);
    let first = operations.next().or_else(|| {
        // Older definitions omit this rule. Preserve their Coal Power Plant's stock effect.
        (building == "coal_power_plant").then_some(COAL_PLANT_ADJACENCY)
    });
    let mut bonus = Values::default();
    for operation in first.into_iter().chain(operations) {
        bonus.add(operation.value(adjacency()));
    }
    bonus.yields
}

#[derive(Clone, Copy)]
pub(crate) struct DistrictYieldModifier<'a> {
    pub recipient: DistrictYieldRecipient<'a>,
    pub operation: DistrictYieldOperation,
}

impl Rule {
    pub(crate) fn follower_district_adjacency_copy(
        &self,
    ) -> Option<(&str, DistrictAdjacencyYieldCopy)> {
        match (
            self.recipient,
            self.conditions.as_slice(),
            self.operations.as_slice(),
        ) {
            (
                RecipientKind::District,
                [RecipientCondition::DistrictFamily(family)],
                [Operation::Add(Value::DistrictAdjacencyYieldCopy(copy))],
            ) => Some((family.as_str(), *copy)),
            _ => None,
        }
    }
}

pub(crate) fn city_district_yields<'a>(
    rules: &Ruleset,
    game: &Game,
    city: &City,
    modifiers: impl Iterator<Item = DistrictYieldModifier<'a>> + Clone,
) -> Yields {
    if modifiers.clone().next().is_none() {
        return Yields::ZERO;
    }
    let mut bonus = Values::default();
    for district in city
        .districts
        .iter()
        .filter_map(|&id| game.districts.get(id))
        .filter(|district| !district.pillaged)
    {
        let family = LazyCell::new(|| {
            infrastructure::root(rules, ContentKind::District, district.kind.as_str()).ok()
        });
        let adjacency =
            LazyCell::new(|| district_adjacency(rules, game, district.plot, district.kind));
        for modifier in modifiers.clone() {
            let eligible = match modifier.recipient {
                DistrictYieldRecipient::OperationalFamilies(families) => {
                    district_completed(district)
                        && family.is_some_and(|family| families.contains(&family))
                }
                DistrictYieldRecipient::OperationalFamily(required) => {
                    district_completed(district) && *family == Some(required)
                }
                DistrictYieldRecipient::UnpillagedSpecialty => rules
                    .districts
                    .get(district.kind)
                    .is_some_and(|def| def.specialty),
            };
            if eligible {
                bonus.add(modifier.operation.value(|| *adjacency));
            }
        }
    }
    bonus.yields
}
