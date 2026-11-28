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
    resource: &str,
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
    use crate::model::DistrictKind;
    use crate::{
        congress::{Enactment, Resolution, Side, Target as CongressTarget},
        diplomacy::{CityState, CityStateCategory, CityStateIdentity},
        hex::Board,
        ids::PlotId,
        model::{City, District, PlayerKind, Plot, Production},
        modifier::{Condition, Effect, Modifier, Target},
        setup::{GameConfig, new_game},
        yields::Yields,
    };

    fn fixture() -> (Ruleset, Game, PlayerId) {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 1,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let owner = game
            .players
            .iter()
            .find(|(_, player)| player.kind == PlayerKind::CityState)
            .unwrap()
            .0;
        game.board = Board::new(16, 8, false, Plot::default());
        game.systems.luxury_amenities = None;
        (rules, game, owner)
    }

    fn add_city(game: &mut Game, owner: PlayerId, plot: PlotId, balance: i32) -> CityId {
        let id = game.cities.insert(City {
            owner,
            founder: owner,
            population: 2,
            plot,
            territory: [plot].into(),
            amenities_bonus: balance + 1,
            loyalty: 100,
            ..City::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(id);
        let tile = game.board.get_mut(plot).unwrap();
        tile.city = Some(id);
        tile.owner = Some(owner);
        id
    }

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

    #[test]
    fn normalize_each_yield_then_apply_the_prior_gold_bonus() {
        let prior = PriorEconomicGoldBonus::from_last_income_q8(-128);
        assert_eq!(prior.0, 26);
        assert_eq!(PriorEconomicGoldBonus::from_last_income_q8(600).0, 0);
        assert_eq!(
            PriorEconomicGoldBonus::from_last_income_q8(i32::MIN).gold_multiplier_q8(),
            10 * ONE
        );
        let yields = CityBuildBaseYields {
            production_q8: 1001,
            gold_q8: 343,
            science_q8: 257,
            culture_q8: 199,
            faith_q8: 777,
        };
        assert_eq!(
            amenity_stream_q8(-1, yields, prior.gold_multiplier_q8()),
            517
        );
        assert_eq!(amenity_stream_q8(-1, yields, ONE), 516);
        assert_eq!(
            amenity_stream_q8(
                -1,
                CityBuildBaseYields {
                    gold_q8: -100_000,
                    ..yields
                },
                prior.gold_multiplier_q8(),
            ),
            ONE
        );
    }

    #[test]
    fn selects_lowest_live_balances_with_owner_city_order_breaking_ties() {
        let (mut rules, mut game, owner) = fixture();
        rules.resources.get_mut("diamonds").unwrap().amenity_cities = 2;
        let largest = add_city(&mut game, owner, PlotId(0), -1);
        let smallest = add_city(&mut game, owner, PlotId(1), -3);
        let first_tied = add_city(&mut game, owner, PlotId(2), -1);
        let player = game.players.get_mut(owner).unwrap();
        player.cities = vec![first_tied, largest, smallest];
        let snapshot = CityBuildLuxuryYields(
            [(largest, 190), (smallest, 7), (first_tied, 4)]
                .into_iter()
                .map(|(id, production)| {
                    (
                        id,
                        CityBuildBaseYields {
                            production_q8: production * ONE,
                            ..Default::default()
                        },
                    )
                })
                .collect(),
        );
        assert_eq!(
            query::ordered_luxury_cities(&game, owner)
                .map(|(id, _)| query::amenities(&rules, &game, id))
                .collect::<Vec<_>>(),
            [-1, -1, -3]
        );
        let value = |game: &Game| {
            luxury_capture_value_q8(
                &rules,
                game,
                owner,
                "diamonds",
                || &snapshot,
                Default::default(),
            )
        };
        assert_eq!(i64::from(value(&game)), discount_q8(480) + discount_q8(368));
        game.cities.get_mut(largest).unwrap().amenities_bonus -= 2;
        assert_eq!(i64::from(value(&game)), LUXURY_VALUE_LIMIT);
    }

    #[test]
    fn values_luxury_types_regardless_of_existing_copy_and_applies_bans_and_caps() {
        let (rules, mut game, owner) = fixture();
        let snapshot = CityBuildLuxuryYields::default();
        let value = |game: &Game, resource| {
            luxury_capture_value_q8(
                &rules,
                game,
                owner,
                resource,
                || &snapshot,
                Default::default(),
            )
        };
        assert_eq!(value(&game, "diamonds"), 15_867);
        game.players
            .get_mut(owner)
            .unwrap()
            .resources
            .insert("diamonds".into(), 1);
        assert_eq!(value(&game, "diamonds"), 15_867);
        assert_eq!(value(&game, "iron"), 0);
        assert_eq!(value(&game, "missing"), 0);
        for i in 0..6 {
            add_city(&mut game, owner, PlotId(i), 0);
        }
        let six_city_luxury = rules
            .resources
            .iter()
            .find(|(_, def)| def.class == ResourceClass::Luxury && def.amenity_cities == 6)
            .unwrap()
            .0;
        assert_eq!(value(&game, "diamonds"), 4 * 10_578);
        assert_eq!(i64::from(value(&game, six_city_luxury)), LUXURY_VALUE_LIMIT);
        game.systems.congress.active.push(Enactment {
            resolution: Resolution::LuxuryPolicy,
            side: Side::B,
            target: CongressTarget::Resource("diamonds".into()),
            expires: game.turn + 1,
        });
        assert_eq!(value(&game, "diamonds"), 0);
        game.turn += 1;
        assert_eq!(value(&game, "diamonds"), 4 * 10_578);
    }

    #[test]
    fn city_build_snapshot_keeps_flats_before_city_level_percentages() {
        let (rules, mut game, owner) = fixture();
        let id = add_city(&mut game, owner, PlotId(0), 0);
        let before = CityBuildLuxuryYields::capture(&rules, &game, owner);
        let city = game.cities.get_mut(id).unwrap();
        city.modifiers.push(Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::FlatYields(Yields {
                gold: 150,
                faith: 75,
                ..Yields::ZERO
            }),
        });
        let with_flats = CityBuildLuxuryYields::capture(&rules, &game, owner);
        assert_eq!(with_flats.0[&id].gold_q8 - before.0[&id].gold_q8, 384);
        assert_eq!(with_flats.0[&id].faith_q8 - before.0[&id].faith_q8, 192);
        assert_eq!(with_flats.0[&id].culture_q8, 153);
        let final_yields = query::city_yields(&rules, &game, id);
        let city = game.cities.get_mut(id).unwrap();
        city.modifiers.push(Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::YieldPercent(Yields {
                production: 100,
                gold: 100,
                science: 100,
                culture: 100,
                faith: 100,
                ..Yields::ZERO
            }),
        });
        assert_ne!(query::city_yields(&rules, &game, id), final_yields);
        assert_eq!(
            CityBuildLuxuryYields::capture(&rules, &game, owner),
            with_flats
        );
        let city = game.cities.get_mut(id).unwrap();
        city.set_loyalty(30);
        city.amenities_bonus += 5;
        assert_eq!(
            CityBuildLuxuryYields::capture(&rules, &game, owner),
            with_flats
        );
    }

    #[test]
    fn city_build_snapshot_keeps_powered_and_queue_category_flats() {
        let (rules, mut game, city_state) = fixture();
        let owner = game.active_player;
        let id = add_city(&mut game, owner, PlotId(0), 0);
        let player = game.players.get_mut(owner).unwrap();
        player.capital = Some(id);
        player.envoys.insert(city_state, 1);
        game.systems.diplomacy.city_states.insert(
            city_state,
            CityState {
                identity: CityStateIdentity::Kabul,
                category: CityStateCategory::Militaristic,
                quests: Default::default(),
            },
        );
        let campus = game.districts.insert(District {
            city: id,
            plot: PlotId(1),
            kind: DistrictKind::Campus,
            buildings: ["research_lab".into()].into(),
            ..District::default()
        });
        let city = game.cities.get_mut(id).unwrap();
        city.districts.push(campus);
        city.power.required = 3;
        city.production = Some(Production::Building("monument".into()));
        let initial = query::city_build_base_yields(&rules, &game, id).unwrap();
        let city = game.cities.get_mut(id).unwrap();
        city.power.free = 3;
        city.production = Some(Production::Unit("warrior".into()));
        let changed = query::city_build_base_yields(&rules, &game, id).unwrap();
        assert_eq!(changed.science_q8 - initial.science_q8, 5 * 256);
        assert_eq!(changed.production_q8 - initial.production_q8, ONE);
    }
}
