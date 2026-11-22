use super::{Operation, Value, Values};
use crate::{
    civilization::{ContentKind, infrastructure::same_family, is_kind},
    ids::CityId,
    model::{Game, Key},
    ordinary_content::{
        CityCondition, PolicyEffect, active_policy_effects, city_condition,
        city_condition_references_valid,
    },
    production::district_operational,
    query::{district_adjacency, starting_district_adjacency},
    rules::Ruleset,
    yields::Yields,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildingYieldCondition {
    City(CityCondition),
    /// Current placement adjacency in the operation's yield, measured in hundredths.
    DistrictAdjacencyAtLeast(i32),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingYieldModifier {
    /// District family of the affected buildings.
    pub district: Key,
    pub condition: BuildingYieldCondition,
    pub operation: Operation,
}

const POPULATION: CityCondition = CityCondition::PopulationAtLeast(15);
const ADJACENCY: i32 = 400;

impl BuildingYieldModifier {
    pub(crate) fn stock(district: &str, yield_percent: Value) -> [Self; 2] {
        [
            BuildingYieldCondition::City(POPULATION),
            BuildingYieldCondition::DistrictAdjacencyAtLeast(ADJACENCY),
        ]
        .map(|condition| Self {
            district: district.into(),
            condition,
            operation: Operation::AddPercent(yield_percent),
        })
    }

    pub(crate) fn is_valid(&self, rules: &Ruleset) -> bool {
        self.percent().is_some()
            && rules.districts.contains_key(&self.district)
            && match &self.condition {
                BuildingYieldCondition::City(condition) => {
                    city_condition_references_valid(rules, condition)
                }
                BuildingYieldCondition::DistrictAdjacencyAtLeast(minimum) => *minimum > 0,
            }
    }

    fn percent(&self) -> Option<Value> {
        match self.operation {
            Operation::AddPercent(value) if value.is_yield() => Some(value),
            _ => None,
        }
    }
}

pub(crate) fn building_yield_percents(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    district: &str,
) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let adjacency_matches = |value: Value, minimum, legacy| {
        c.districts
            .iter()
            .filter_map(|id| game.districts.get(*id))
            .filter(|d| {
                district_operational(d)
                    && if legacy {
                        is_kind(rules, ContentKind::District, &d.kind, district)
                    } else {
                        same_family(rules, ContentKind::District, &d.kind, district)
                    }
            })
            .any(|d| {
                let yields = if legacy {
                    district_adjacency(rules, game, d.plot, district)
                } else {
                    starting_district_adjacency(rules, game, d.plot, &d.kind)
                };
                let amount = match value {
                    Value::Food(_) => yields.food,
                    Value::Production(_) => yields.production,
                    Value::Gold(_) => yields.gold,
                    Value::Science(_) => yields.science,
                    Value::Culture(_) => yields.culture,
                    Value::Faith(_) => yields.faith,
                    _ => return false,
                };
                amount >= minimum
            })
    };

    let mut total = Values::default();
    for effect in active_policy_effects(rules, game, c.owner) {
        match effect {
            PolicyEffect::BuildingYieldModifier(modifier)
                if modifier.district == district
                    || same_family(rules, ContentKind::District, district, &modifier.district) =>
            {
                let Some(value) = modifier.percent() else {
                    continue;
                };
                let matches = match &modifier.condition {
                    BuildingYieldCondition::City(condition) => {
                        city_condition(rules, game, city, condition)
                    }
                    BuildingYieldCondition::DistrictAdjacencyAtLeast(minimum) => {
                        adjacency_matches(value, *minimum, false)
                    }
                };
                if matches {
                    total.add(value);
                }
            }
            PolicyEffect::BuildingYieldPercent(key, yields) if key == district => {
                let legacy_yield = match district {
                    "commercial_hub" => Some(Value::Gold(0)),
                    "theater_square" => Some(Value::Culture(0)),
                    "campus" => Some(Value::Science(0)),
                    "holy_site" => Some(Value::Faith(0)),
                    _ => None,
                };
                let population = city_condition(rules, game, city, &POPULATION);
                let adjacency =
                    legacy_yield.is_some_and(|value| adjacency_matches(value, ADJACENCY, true));
                // Scale the authored amount once to preserve rounding when both gates pass.
                let percent = 50 * (i32::from(population) + i32::from(adjacency));
                total.yields += yields.scale_percent(percent);
            }
            _ => {}
        }
    }
    total.yields
}
