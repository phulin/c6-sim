use super::{
    Values,
    recipient::{BuildingModifier, Modifier},
};
use crate::{
    ids::CityId,
    model::{DistrictKind, Game},
    ordinary_content::{
        ActivePolicySources, CityCondition, city_condition, city_condition_references_valid,
    },
    production::district_operational,
    query::starting_district_adjacency,
    rules::{DistrictFamily, Ruleset},
    yields::Yields,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildingYieldCondition {
    City(CityCondition),
    /// Starting adjacency in the selected yield, measured in hundredths.
    DistrictAdjacencyAtLeast(i32),
}

pub(crate) fn valid_building_yield_condition(
    rules: &Ruleset,
    district: DistrictFamily,
    condition: BuildingYieldCondition,
) -> bool {
    rules
        .districts
        .keys()
        .any(|kind| rules.district_family(kind) == district)
        && match condition {
            BuildingYieldCondition::City(condition) => {
                city_condition_references_valid(rules, &condition)
            }
            BuildingYieldCondition::DistrictAdjacencyAtLeast(minimum) => minimum > 0,
        }
}

pub(crate) fn building_yield_percents(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    district: DistrictKind,
    policies: Option<&ActivePolicySources<'_>>,
) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let family = rules.district_family(district);
    let mut total = Values::default();
    for (_, policy) in ActivePolicySources::definitions(rules, game, c.owner, policies) {
        for modifier in &policy.modifiers {
            let Modifier::Building(BuildingModifier::YieldPercent {
                district,
                condition,
                channel,
                percent,
            }) = *modifier
            else {
                continue;
            };
            if family != district {
                continue;
            }
            let applies = match condition {
                BuildingYieldCondition::City(condition) => {
                    city_condition(rules, game, city, &condition)
                }
                BuildingYieldCondition::DistrictAdjacencyAtLeast(minimum) => c
                    .districts
                    .iter()
                    .filter_map(|id| game.districts.get(*id))
                    .filter(|d| district_operational(d) && rules.district_family(d.kind) == family)
                    .any(|d| {
                        channel.amount(starting_district_adjacency(rules, game, d.plot, d.kind))
                            >= minimum
                    }),
            };
            if applies {
                total.add(channel.value(percent));
            }
        }
    }
    total.yields
}
