use crate::model::ResourceKind;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    city_economy::HappinessLevel,
    ids::{CityId, PlayerId},
    model::Game,
    query::{self, CityBuildBaseYields},
    rules::{ResourceClass, Ruleset},
};

const ONE: i64 = 256;
const LUXURY_VALUE_LIMIT: i64 = 200 * ONE;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CityBuildLuxuryYields(BTreeMap<CityId, CityBuildBaseYields>);

impl CityBuildLuxuryYields {
    pub(crate) fn capture(rules: &Ruleset, game: &Game, owner: PlayerId) -> Self {
        Self(
            query::ordered_luxury_cities(game, owner)
                .filter_map(|(id, _)| {
                    query::city_build_base_yields(rules, game, id).map(|yields| (id, yields))
                })
                .collect(),
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct PriorEconomicGoldBonus(i32);

impl PriorEconomicGoldBonus {
    pub(crate) fn from_last_income_q8(last_income_q8: i32) -> Self {
        let loss_q8 = i64::from(last_income_q8.min(0));
        Self(multiply_q8(loss_q8, -52) as i32)
    }

    fn gold_multiplier_q8(self) -> i64 {
        ONE + i64::from(self.0).clamp(0, 9 * ONE)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CityStateAssaultEconomic(BTreeMap<PlayerId, PriorEconomicGoldBonus>);

impl CityStateAssaultEconomic {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn gold_bonus(&self, owner: PlayerId) -> PriorEconomicGoldBonus {
        self.0.get(&owner).copied().unwrap_or_default()
    }

    pub(crate) fn publish_gold_income_q8(&mut self, owner: PlayerId, income_q8: i32) {
        let bonus = PriorEconomicGoldBonus::from_last_income_q8(income_q8);
        if bonus == PriorEconomicGoldBonus::default() {
            self.0.remove(&owner);
        } else {
            self.0.insert(owner, bonus);
        }
    }
}

pub(crate) fn luxury_capture_value_q8<'a>(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    resource: ResourceKind,
    snapshot: impl FnOnce() -> &'a CityBuildLuxuryYields,
    prior_gold_bonus: PriorEconomicGoldBonus,
) -> i32 {
    let Some(definition) = rules.resources.get(resource) else {
        return 0;
    };
    if definition.class != ResourceClass::Luxury
        || crate::congress::luxury_amenity_delta(game, resource, 1) < 0
    {
        return 0;
    }

    let snapshot = snapshot();
    let mut cities: Vec<_> = query::ordered_luxury_cities(game, owner)
        .map(|(id, _)| (id, query::amenities(rules, game, id)))
        .collect();
    cities.sort_by_key(|&(_, balance)| balance);
    let gold_multiplier_q8 = prior_gold_bonus.gold_multiplier_q8();
    let amenity_value_q8: i64 = cities
        .into_iter()
        .take(definition.amenity_cities as usize)
        .map(|(id, balance)| {
            let yields = snapshot.0.get(&id).copied().unwrap_or_default();
            discount_q8(amenity_stream_q8(balance, yields, gold_multiplier_q8))
        })
        .sum();
    amenity_value_q8
        .max(discount_q8(3 * ONE / 2))
        .min(LUXURY_VALUE_LIMIT) as i32
}

fn amenity_stream_q8(balance: i32, yields: CityBuildBaseYields, gold_multiplier_q8: i64) -> i64 {
    let old = HappinessLevel::from_amenities(balance);
    let new = HappinessLevel::from_amenities(balance.saturating_add(1));
    if old == new {
        return ONE;
    }

    let rate_q8 = divide_q8(
        i64::from(100 + new.non_food_yield_percent()),
        i64::from(100 + old.non_food_yield_percent()),
    ) - ONE;
    let change = |amount| multiply_q8(amount, rate_q8);
    let normalized_gold = multiply_q8(change(i64::from(yields.gold_q8)), ONE / 2);
    (ONE + change(yields.production_q8)
        + multiply_q8(normalized_gold, gold_multiplier_q8)
        + change(i64::from(yields.science_q8))
        + change(i64::from(yields.culture_q8))
        + change(i64::from(yields.faith_q8)))
    .max(ONE)
}

fn multiply_q8(left: i64, right: i64) -> i64 {
    (left * right) >> 8
}

fn divide_q8(dividend: i64, divisor: i64) -> i64 {
    dividend * ONE / divisor
}

fn discount_q8(stream_q8: i64) -> i64 {
    // Stock value for a recurring stream using rate 2 and a 100-turn horizon.
    divide_q8(multiply_q8(stream_q8, 1312), 31) - stream_q8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_luxury_discount_and_each_happiness_boundary_are_exact() {
        assert_eq!(discount_q8(3 * ONE / 2), 15_867);
        assert_eq!(discount_q8(ONE), 10_578);
        let yields = CityBuildBaseYields {
            production_q8: ONE,
            ..Default::default()
        };
        for (balance, extra_q8) in [
            (-8, 0),
            (-7, 42),
            (-6, 0),
            (-5, 36),
            (-4, 0),
            (-3, 32),
            (-2, 0),
            (-1, 28),
            (0, 0),
            (1, 0),
            (2, 25),
            (3, 0),
            (4, 23),
            (5, 0),
        ] {
            assert_eq!(amenity_stream_q8(balance, yields, ONE), ONE + extra_q8);
        }
    }
}
