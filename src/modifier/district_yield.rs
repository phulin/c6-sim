use super::{Rule, Value, Values};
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
pub(crate) enum DistrictYieldRecipient {
    OperationalFamilies(&'static [&'static str]),
    /// Placed specialty districts count as soon as they are present in the city.
    UnpillagedSpecialty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictYieldChannel {
    Food,
    Production,
    Gold,
    Science,
    Culture,
    Faith,
}

impl DistrictYieldChannel {
    fn amount(self, yields: Yields) -> i32 {
        match self {
            Self::Food => yields.food,
            Self::Production => yields.production,
            Self::Gold => yields.gold,
            Self::Science => yields.science,
            Self::Culture => yields.culture,
            Self::Faith => yields.faith,
        }
    }

    fn value(self, amount: i32) -> Value {
        match self {
            Self::Food => Value::Food(amount),
            Self::Production => Value::Production(amount),
            Self::Gold => Value::Gold(amount),
            Self::Science => Value::Science(amount),
            Self::Culture => Value::Culture(amount),
            Self::Faith => Value::Faith(amount),
        }
    }
}

/// An additional yield equal to the selected live adjacency yield.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DistrictAdjacencyYieldCopy {
    pub source: DistrictYieldChannel,
    pub target: DistrictYieldChannel,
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
        source: DistrictYieldChannel,
        target: DistrictYieldChannel,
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
    source: DistrictYieldChannel::Production,
    target: DistrictYieldChannel::Production,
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
pub(crate) struct DistrictYieldModifier {
    pub recipient: DistrictYieldRecipient,
    pub operation: DistrictYieldOperation,
}

pub(crate) fn city_district_yields<'a>(
    rules: &Ruleset,
    game: &Game,
    city: &City,
    modifiers: impl Iterator<Item = &'a DistrictYieldModifier> + Clone,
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
            infrastructure::root(rules, ContentKind::District, &district.kind).ok()
        });
        let adjacency =
            LazyCell::new(|| district_adjacency(rules, game, district.plot, &district.kind));
        for modifier in modifiers.clone() {
            let eligible = match modifier.recipient {
                DistrictYieldRecipient::OperationalFamilies(families) => {
                    district_completed(district)
                        && family.is_some_and(|family| families.contains(&family))
                }
                DistrictYieldRecipient::UnpillagedSpecialty => rules
                    .districts
                    .get(&district.kind)
                    .is_some_and(|def| def.specialty),
            };
            if eligible {
                bonus.add(modifier.operation.value(|| *adjacency));
            }
        }
    }
    bonus.yields
}
