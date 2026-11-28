//! Stock City-State City Assault capture value during war.

const Q8_SCALE: i64 = 256;

pub(crate) struct KnownCaptureCity {
    /// The whole base city value recorded from the attacker's knowledge.
    pub(crate) neutral_city_value: i32,
    pub(crate) projected_loyalty_q8: i32,
    /// Great Works, resources and other strategic contributions.
    pub(crate) additional_value_q8: i32,
    pub(crate) defense_with_strike: u32,
}

pub(crate) struct NearbyCityDefense {
    pub(crate) defense_without_strike: u32,
    pub(crate) raw_cube_distance: u32,
}

pub(crate) struct CaptureContext<'a> {
    pub(crate) own_strongest_melee: u32,
    pub(crate) enemy_strongest_melee: u32,
    pub(crate) own_land_army_strength: u32,
    pub(crate) enemy_land_army_strength: u32,
    /// Remembered enemy army strength within radius three, including district strikes.
    pub(crate) enemy_local_army_strength: i64,
    /// Wrapped distance. A City Assault requires an own city as its origin.
    pub(crate) nearest_own_city_distance: u32,
    /// Positive game-speed-scaled distance of 25 plots.
    pub(crate) distance_scale: u32,
    /// Other known enemy cities that pass the wrapped radius and raw dot product tests.
    pub(crate) nearby_enemy_cities: &'a [NearbyCityDefense],
    /// Stored war score in the attacker's direction.
    pub(crate) war_score_q8: i32,
}

pub(crate) fn capture_value_q8(city: Option<KnownCaptureCity>, context: CaptureContext<'_>) -> i32 {
    let Some(city) = city else {
        return 0;
    };

    let loyalty = i64::from(city.projected_loyalty_q8) >> 8;
    let mut city_value = 0;
    if loyalty > -20 {
        city_value = i64::from(city.neutral_city_value) + 10 * loyalty.min(5);
        let mut multiplier = loyalty;
        while multiplier < -5 {
            city_value += 10 * multiplier;
            multiplier += 5;
        }
    }
    let mut value_q8 = city_value * Q8_SCALE + i64::from(city.additional_value_q8);

    let own_melee = i64::from(context.own_strongest_melee);
    let enemy_melee = i64::from(context.enemy_strongest_melee);
    let enemy_army = i64::from(context.enemy_land_army_strength);
    let local_force = enemy_melee + context.enemy_local_army_strength;
    let mut local_force_q8 = local_force * Q8_SCALE;
    if enemy_army > 2 * (local_force_q8 >> 8) {
        let twice_distance = 2 * i64::from(context.nearest_own_city_distance);
        let distance_factor_q8 =
            (twice_distance * Q8_SCALE / i64::from(context.distance_scale)).min(Q8_SCALE);
        local_force_q8 += enemy_army * distance_factor_q8;
    }

    if own_melee > 0 {
        let target_defense = i64::from(city.defense_with_strike);
        if target_defense >= own_melee {
            value_q8 -= normalized_defense_q8(target_defense, own_melee);
        }
        for supporting_city in context.nearby_enemy_cities {
            let weight = if supporting_city.raw_cube_distance <= 5 {
                4
            } else {
                2
            };
            value_q8 -= weight
                * normalized_defense_q8(
                    i64::from(supporting_city.defense_without_strike),
                    own_melee,
                );
        }

        if own_melee < enemy_melee + 30 {
            let own_army = i64::from(context.own_land_army_strength);
            if enemy_army > 3 * own_army || own_melee < enemy_melee - 15 {
                value_q8 >>= 2;
            }
            value_q8 -= 80 * (local_force_q8 / own_melee);
        }
    }

    value_q8 += i64::from(context.war_score_q8);
    value_q8.clamp(0, i64::from(i32::MAX)) as i32
}

fn normalized_defense_q8(defense: i64, own_melee: i64) -> i64 {
    200 * (defense * Q8_SCALE / own_melee)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known_city() -> KnownCaptureCity {
        KnownCaptureCity {
            neutral_city_value: 450,
            projected_loyalty_q8: 0,
            additional_value_q8: 0,
            defense_with_strike: 0,
        }
    }

    fn context() -> CaptureContext<'static> {
        CaptureContext {
            own_strongest_melee: 60,
            enemy_strongest_melee: 10,
            own_land_army_strength: 10,
            enemy_land_army_strength: 0,
            enemy_local_army_strength: 0,
            nearest_own_city_distance: 2,
            distance_scale: 25,
            nearby_enemy_cities: &[],
            war_score_q8: 0,
        }
    }

    #[test]
    fn missing_city_returns_zero_even_with_favorable_war_score() {
        assert_eq!(
            capture_value_q8(
                None,
                CaptureContext {
                    war_score_q8: 400,
                    ..context()
                },
            ),
            0
        );
    }

    #[test]
    fn negative_war_score_preserves_fraction_until_zero_floor() {
        let base_q8 = 450 * 256;
        for (war_score_q8, expected) in [(-1, base_q8 - 1), (-base_q8 - 1, 0)] {
            assert_eq!(
                capture_value_q8(
                    Some(known_city()),
                    CaptureContext {
                        war_score_q8,
                        ..context()
                    },
                ),
                expected
            );
        }
    }

    #[test]
    fn enemy_force_adjustment_requires_strict_superiority_and_uses_q8_distance() {
        for (enemy_land_army_strength, nearest_own_city_distance, distance_scale, bonus_q8) in [
            (40, 2, 25, 0),
            (41, 2, 25, 41 * 40),
            (41, 2, 50, 41 * 20),
            (41, 13, 25, 41 * 256),
        ] {
            assert_eq!(
                capture_value_q8(
                    Some(known_city()),
                    CaptureContext {
                        own_strongest_melee: 20,
                        own_land_army_strength: 50,
                        enemy_local_army_strength: 10,
                        enemy_land_army_strength,
                        nearest_own_city_distance,
                        distance_scale,
                        ..context()
                    },
                ),
                450 * 256 - 80 * ((20 * 256 + bonus_q8) / 20)
            );
        }
    }

    #[test]
    fn negative_local_power_reduces_the_capture_penalty() {
        let capture = |enemy_local_army_strength| {
            capture_value_q8(
                Some(known_city()),
                CaptureContext {
                    own_strongest_melee: 20,
                    enemy_local_army_strength,
                    ..context()
                },
            )
        };
        assert_eq!(capture(-5) - capture(0), 80 * 64);
    }

    #[test]
    fn defense_normalizes_before_weighting_and_uses_distinct_thresholds() {
        let nearby_enemy_cities = [
            NearbyCityDefense {
                defense_without_strike: 17,
                raw_cube_distance: 5,
            },
            NearbyCityDefense {
                defense_without_strike: 17,
                raw_cube_distance: 6,
            },
        ];
        for (own_strongest_melee, defense_with_strike, penalty_q8) in [
            (60, 59, 6 * 200 * 72),
            (60, 60, 200 * 256 + 6 * 200 * 72),
            (60, 61, 200 * 260 + 6 * 200 * 72),
            (0, 61, 0),
        ] {
            assert_eq!(
                capture_value_q8(
                    Some(KnownCaptureCity {
                        neutral_city_value: 1000,
                        defense_with_strike,
                        ..known_city()
                    }),
                    CaptureContext {
                        own_strongest_melee,
                        nearby_enemy_cities: &nearby_enemy_cities,
                        ..context()
                    },
                ),
                1000 * 256 - penalty_q8
            );
        }
    }

    #[test]
    fn melee_and_army_thresholds_gate_quarter_and_force_deduction() {
        let base_q8 = 450 * 256;
        for (own_strongest_melee, enemy_strongest_melee, enemy_land_army_strength, expected) in [
            (40, 10, 31, base_q8),
            (39, 10, 30, base_q8 - 80 * 196),
            (39, 10, 31, base_q8 / 4 - 80 * 196),
            (39, 10, 60, base_q8 / 4 - 80 * 196),
            (39, 10, 61, base_q8 / 4 - 80 * 259),
            (40, 10, 61, base_q8),
            (25, 40, 30, base_q8 - 80 * 614),
            (24, 40, 30, 0),
        ] {
            assert_eq!(
                capture_value_q8(
                    Some(known_city()),
                    CaptureContext {
                        own_strongest_melee,
                        enemy_strongest_melee,
                        enemy_land_army_strength,
                        enemy_local_army_strength: 20,
                        ..context()
                    },
                ),
                expected
            );
        }
    }

    #[test]
    fn quarter_floors_negative_subtotal_before_local_force_and_war_score() {
        assert_eq!(
            capture_value_q8(
                Some(KnownCaptureCity {
                    neutral_city_value: 201,
                    additional_value_q8: -257,
                    defense_with_strike: 10,
                    ..known_city()
                }),
                CaptureContext {
                    own_strongest_melee: 10,
                    enemy_strongest_melee: 26,
                    war_score_q8: 54_000,
                    ..context()
                },
            ),
            799
        );
    }

    #[test]
    fn loyalty_floors_before_the_cutoff_and_keeps_additional_contributions() {
        for (projected_loyalty_q8, expected_whole) in [
            (6 * 256, 1050),
            (-5 * 256, 950),
            (-5 * 256 - 1, 880),
            (-19 * 256, 390),
            (-19 * 256 - 1, 0),
        ] {
            assert_eq!(
                capture_value_q8(
                    Some(KnownCaptureCity {
                        neutral_city_value: 1000,
                        projected_loyalty_q8,
                        additional_value_q8: 7,
                        ..known_city()
                    }),
                    context(),
                ),
                expected_whole * 256 + 7
            );
        }
    }
}
