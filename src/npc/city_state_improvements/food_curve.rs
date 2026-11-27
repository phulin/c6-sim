//! Food lost to Housing limits, projected at each change in the growth multiplier.

use super::Q8;
use crate::{
    city_economy::{self, FoodBalance},
    ids::CityId,
    model::{City, Game},
    policy::npc::production::discount_income_stream,
    query,
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

const PROJECTION_TURNS: i64 = 100;

pub(super) struct FoodGrowth {
    population: u32,
    housing: i32,
    surplus_q8: i64,
    stored_q8: i64,
    growth_multiplier_q8: i64,
    speed_percent: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct FoodCurve(Vec<FoodLoss>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FoodLoss {
    turn: i64,
    population: u32,
    loss_q8: i64,
}

impl FoodGrowth {
    pub(super) fn read(rules: &Ruleset, game: &Game, city: CityId, state: &City) -> Self {
        let food = query::city_yields(rules, game, city).food;
        Self {
            population: state.population,
            housing: query::housing(rules, game, city),
            surplus_q8: i64::from(FoodBalance::new(state.population, food).raw_q8()),
            stored_q8: i64::from(state.food.raw_q8()),
            growth_multiplier_q8: i64::from(city_economy::growth_multiplier_q8(
                rules, game, city, state,
            )),
            speed_percent: crate::environment::speed_percent(game),
        }
    }

    pub(super) fn project(&self) -> FoodCurve {
        let mut boundaries = Vec::new();
        let mut population = self.population;
        let mut surplus = self.surplus_q8;
        let mut multiplier = housing_multiplier(self.housing, population);
        if multiplier != Q8 {
            boundaries.push(FoodLoss {
                turn: 0,
                population,
                loss_q8: food_loss(surplus, multiplier),
            });
        }
        let net_growth = fixed_multiply(surplus, self.growth_multiplier_q8);
        let mut turn = if surplus <= 0 || net_growth <= 0 {
            -1
        } else {
            let needed = self.growth_threshold(population) - self.stored_q8;
            let turns_q8 = needed * Q8 / net_growth;
            (turns_q8 + Q8 - 1) >> 8
        };
        while turn < PROJECTION_TURNS {
            let Some(next_population) = population.checked_add(1) else {
                break;
            };
            population = next_population;
            let next_multiplier = housing_multiplier(self.housing, population);
            if multiplier != next_multiplier {
                multiplier = next_multiplier;
                boundaries.push(FoodLoss {
                    turn,
                    population,
                    loss_q8: food_loss(surplus, multiplier),
                });
            }
            let projected_growth = fixed_multiply(surplus, multiplier);
            if projected_growth <= 0 {
                break;
            }
            turn += (self.growth_threshold(population) * Q8 / projected_growth) >> 8;
            surplus = (surplus - 2 * Q8).max(0);
        }
        FoodCurve(boundaries)
    }

    fn growth_threshold(&self, population: u32) -> i64 {
        i64::from(city_economy::growth_threshold_q8(
            population,
            self.speed_percent,
        ))
    }
}

impl FoodCurve {
    pub(super) fn valid(&self) -> bool {
        self.0.len() <= 4
            && self.0.iter().all(|point| {
                point.turn < PROJECTION_TURNS
                    && point.population > 0
                    && i32::try_from(point.loss_q8).is_ok()
            })
            && self
                .0
                .windows(2)
                .all(|pair| pair[0].population < pair[1].population)
    }

    pub(super) fn farm_housing_value(&self, food: &FoodGrowth) -> i64 {
        let horizon = i64::from(food.speed_percent);
        let mut start = -1;
        let mut population = food.population;
        let mut loss = food_loss(
            food.surplus_q8,
            housing_multiplier(food.housing, population),
        );
        let mut value = 0;
        let interval_value = |start: i64, end, population, loss| {
            let with_farm = fixed_multiply(
                food.surplus_q8,
                housing_multiplier(food.housing.saturating_add(1), population) - Q8,
            );
            let rate = (loss + with_farm) * 2;
            discount_income_stream(end, rate, food.speed_percent)
                - discount_income_stream(start.max(0), rate, food.speed_percent)
        };
        for point in &self.0 {
            if start >= horizon {
                break;
            }
            if point.turn <= start {
                continue;
            }
            value += interval_value(start, point.turn.min(horizon), population, loss);
            start = point.turn;
            population = point.population;
            loss = point.loss_q8;
        }
        if start < horizon && loss > 0 {
            value += interval_value(start, horizon, population, loss);
        }
        // The Farm's entire Housing point is granted by a pair of improvements.
        value / 2
    }
}

fn housing_multiplier(housing: i32, population: u32) -> i64 {
    match i64::from(housing) - i64::from(population) {
        ..=-5 => 0,
        -4..=0 => Q8 / 4,
        1 => Q8 / 2,
        _ => Q8,
    }
}

fn food_loss(surplus_q8: i64, housing_multiplier_q8: i64) -> i64 {
    fixed_multiply(-surplus_q8, housing_multiplier_q8 - Q8)
}

fn fixed_multiply(left: i64, right: i64) -> i64 {
    (left * right) >> 8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standard_growth(surplus_q8: i64) -> FoodGrowth {
        FoodGrowth {
            population: 3,
            housing: 4,
            surplus_q8,
            stored_q8: 0,
            growth_multiplier_q8: Q8 / 2,
            speed_percent: 100,
        }
    }

    #[test]
    fn projects_housing_loss_at_the_first_growth_then_reuses_the_saved_curve() {
        let growth = standard_growth(3 * Q8);
        let curve = growth.project();
        assert_eq!(
            curve.0,
            [
                FoodLoss {
                    turn: 0,
                    population: 3,
                    loss_q8: 384,
                },
                FoodLoss {
                    turn: 22,
                    population: 4,
                    loss_q8: 576,
                },
            ]
        );
        let saved = serde_json::to_string(&curve).unwrap();
        let loaded: FoodCurve = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded, curve);
        assert!(loaded.valid());
        assert_eq!(loaded.farm_housing_value(&growth), 11_399);
    }

    #[test]
    fn projects_the_negative_growth_sentinel_without_displacing_turn_zero() {
        let growth = standard_growth(0);
        let curve = growth.project();
        assert_eq!(curve.0[0].turn, 0);
        assert_eq!(curve.0[1].turn, -1);
        assert!(curve.valid());
        assert_eq!(curve.farm_housing_value(&growth), 0);
    }

    #[test]
    fn signed_discount_floors_the_initial_fixed_point_product() {
        assert_eq!(discount_income_stream(-1, -101, 100), 0);
        assert_eq!(discount_income_stream(0, -101, 100), -101);
        assert_eq!(discount_income_stream(7, 101, 100), 665);
        assert_eq!(discount_income_stream(7, -101, 100), -716);
    }
}
