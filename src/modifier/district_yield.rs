use super::{Value, Values};
use crate::{
    civilization::{ContentKind, infrastructure},
    model::{City, Game},
    production::district_completed,
    query::district_adjacency,
    rules::Ruleset,
    yields::Yields,
};
use std::cell::LazyCell;

#[derive(Clone, Copy)]
pub(crate) enum DistrictYieldRecipient {
    OperationalFamilies(&'static [&'static str]),
    /// Placed specialty districts count as soon as they are present in the city.
    UnpillagedSpecialty,
}

#[derive(Clone, Copy)]
pub(crate) enum DistrictYieldChannel {
    Gold,
    Science,
    Production,
}

impl DistrictYieldChannel {
    fn amount(self, yields: Yields) -> i32 {
        match self {
            Self::Gold => yields.gold,
            Self::Science => yields.science,
            Self::Production => yields.production,
        }
    }

    fn value(self, amount: i32) -> Value {
        match self {
            Self::Gold => Value::Gold(amount),
            Self::Science => Value::Science(amount),
            Self::Production => Value::Production(amount),
        }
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
                bonus.add(match modifier.operation {
                    DistrictYieldOperation::Add(value) => value,
                    DistrictYieldOperation::CopyAdjacency { source, target } => {
                        target.value(source.amount(*adjacency))
                    }
                });
            }
        }
    }
    bonus.yields
}
