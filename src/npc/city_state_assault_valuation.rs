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
