//! Target evaluation for stock City-State City Assault operations during war.

use crate::ids::{CityId, PlayerId, PlotId};
use serde::{Deserialize, Serialize};

const Q8_SCALE: i64 = 256;
pub(crate) const MINIMUM_ASSAULT_ROSTER: usize = 3;

pub(crate) struct AssaultEvaluation<'a> {
    /// The owner's entire unit roster.
    pub(crate) roster_size: usize,
    pub(crate) active_city_assaults: usize,
    pub(crate) started_this_update: bool,
    pub(crate) own_strongest_melee: u32,
    /// Opponents in the caller's canonical evaluation order.
    pub(crate) enemies: &'a [AssaultEnemy<'a>],
}

pub(crate) struct AssaultEnemy<'a> {
    pub(crate) player: PlayerId,
    pub(crate) at_war: bool,
    pub(crate) strongest_melee: u32,
    /// Targets in the caller's canonical knowledge order.
    pub(crate) targets: &'a [AssaultTarget<'a>],
}

pub(crate) struct AssaultTarget<'a> {
    pub(crate) city: CityId,
    pub(crate) plot: PlotId,
    pub(crate) known_live_city_center: bool,
    /// At least one own city has a successful cached Trade connection here.
    pub(crate) has_cached_trade_connection: bool,
    pub(crate) active_operation_target: bool,
    pub(crate) remembered_defenses: usize,
    pub(crate) defensive_districts: usize,
    pub(crate) capture_value_q8: i32,
    /// Own City Center rallies, in city registry order.
    pub(crate) rallies: &'a [AssaultRally],
}

impl AssaultTarget<'_> {
    fn is_eligible(&self) -> bool {
        self.known_live_city_center
            && self.has_cached_trade_connection
            && !self.active_operation_target
            && self.remembered_defenses <= self.defensive_districts
            && self.capture_value_q8 > 0
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct AssaultRally {
    pub(crate) city: CityId,
    pub(crate) plot: PlotId,
    pub(crate) distance: u32,
    pub(crate) geography: AssaultGeography,
    pub(crate) friendly_power: i64,
    pub(crate) enemy_power: i64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum AssaultGeography {
    SameRegion,
    SameArea,
    DifferentAreas,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) enum AssaultDefinition {
    AttackEnemyCity,
    WartimeAttackEnemyCity,
}

impl AssaultDefinition {
    // Both stock definitions have the same priority.
    const ORDER: [Self; 2] = [Self::AttackEnemyCity, Self::WartimeAttackEnemyCity];

    fn minimum_roster(self) -> usize {
        match self {
            Self::AttackEnemyCity => 5,
            Self::WartimeAttackEnemyCity => MINIMUM_ASSAULT_ROSTER,
        }
    }

    fn odds_threshold(self) -> f32 {
        match self {
            Self::AttackEnemyCity => 0.50,
            Self::WartimeAttackEnemyCity => 0.25,
        }
    }

    fn permits_rally(self, rally: AssaultRally) -> bool {
        match (self, rally.geography) {
            (_, AssaultGeography::SameRegion) => true,
            (Self::AttackEnemyCity, AssaultGeography::SameArea) => rally.distance <= 30,
            (Self::WartimeAttackEnemyCity, AssaultGeography::SameArea) => rally.distance <= 45,
            (Self::AttackEnemyCity, AssaultGeography::DifferentAreas) => false,
            (Self::WartimeAttackEnemyCity, AssaultGeography::DifferentAreas) => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AssaultCandidate {
    pub(crate) definition: AssaultDefinition,
    pub(crate) enemy: PlayerId,
    pub(crate) target_city: CityId,
    pub(crate) target_plot: PlotId,
    pub(crate) rally_city: CityId,
    pub(crate) rally_plot: PlotId,
    pub(crate) odds: f32,
    pub(crate) score_q8: i32,
    pub(crate) capture_value_q8: i32,
}

pub(crate) fn select_city_assault(evaluation: &AssaultEvaluation<'_>) -> Option<AssaultCandidate> {
    if evaluation.active_city_assaults > 0 || evaluation.started_this_update {
        return None;
    }

    let mut best: Option<AssaultCandidate> = None;
    for definition in AssaultDefinition::ORDER {
        if evaluation.roster_size < definition.minimum_roster() {
            continue;
        }
        for enemy in evaluation.enemies.iter().filter(|enemy| enemy.at_war) {
            if let Some(candidate) =
                select_against(definition, evaluation.own_strongest_melee, enemy)
                && best.is_none_or(|current| candidate.odds > current.odds)
            {
                best = Some(candidate);
            }
        }
    }
    best
}

fn select_against(
    definition: AssaultDefinition,
    own_strongest_melee: u32,
    enemy: &AssaultEnemy<'_>,
) -> Option<AssaultCandidate> {
    let mut best: Option<AssaultCandidate> = None;
    for target in enemy.targets.iter().filter(|target| target.is_eligible()) {
        for &rally in target.rallies {
            if !definition.permits_rally(rally) {
                continue;
            }
            let odds = assault_odds(own_strongest_melee, enemy.strongest_melee, rally);
            if odds <= definition.odds_threshold() {
                continue;
            }
            let score_q8 = weighted_capture_value(target.capture_value_q8, odds);
            if best.is_none_or(|current| score_q8 >= current.score_q8) {
                best = Some(AssaultCandidate {
                    definition,
                    enemy: enemy.player,
                    target_city: target.city,
                    target_plot: target.plot,
                    rally_city: rally.city,
                    rally_plot: rally.plot,
                    odds,
                    score_q8,
                    capture_value_q8: target.capture_value_q8,
                });
            }
        }
    }
    best
}

fn weighted_capture_value(capture_value_q8: i32, odds: f32) -> i32 {
    // Truncate the positive odds to Q8 before multiplying. Eligible odds are
    // at most one, so the rescaled product fits in the capture value's range.
    let odds_q8 = (odds * Q8_SCALE as f32) as i64;
    (i64::from(capture_value_q8) * odds_q8 / Q8_SCALE) as i32
}

pub(super) fn includes_enemy_odds_power(own_melee: u32, enemy_melee: u32) -> bool {
    own_melee.max(1).saturating_sub(enemy_melee.max(1)) > 30
}

fn assault_odds(own_melee: u32, enemy_melee: u32, rally: AssaultRally) -> f32 {
    let enemy_power = if includes_enemy_odds_power(own_melee, enemy_melee) {
        rally.enemy_power
    } else {
        0
    };
    let own_melee = i64::from(own_melee.max(1));
    let enemy_melee = i64::from(enemy_melee.max(1));
    let melee_advantage = own_melee - enemy_melee;
    let power_advantage = rally.friendly_power - enemy_power;
    let initial_odds =
        (0.5 * (1.0 + power_advantage as f32 / own_melee.min(enemy_melee) as f32)).min(0.9);
    let distance_penalty = i64::from(rally.distance) * 3 / 4;
    let exponent = distance_penalty + (-power_advantage).max(0);
    let odds = initial_odds * 0.97_f32.powf(exponent as f32);
    let melee_adjustment = (0.75 * melee_advantage as f32) / 25.0;
    if melee_advantage < 0 {
        odds.min(1.0 + melee_adjustment)
    } else {
        odds.max(melee_adjustment.min(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rally(id: u32, friendly_power: i64) -> AssaultRally {
        AssaultRally {
            city: CityId(id),
            plot: PlotId(10 + id),
            distance: 1,
            geography: AssaultGeography::SameRegion,
            friendly_power,
            enemy_power: 0,
        }
    }

    fn target(id: u32, rallies: &[AssaultRally]) -> AssaultTarget<'_> {
        AssaultTarget {
            city: CityId(id),
            plot: PlotId(20 + id),
            known_live_city_center: true,
            has_cached_trade_connection: true,
            active_operation_target: false,
            remembered_defenses: 1,
            defensive_districts: 1,
            capture_value_q8: 256,
            rallies,
        }
    }

    fn enemy<'a>(id: u32, targets: &'a [AssaultTarget<'a>]) -> AssaultEnemy<'a> {
        AssaultEnemy {
            player: PlayerId(id),
            at_war: true,
            strongest_melee: 20,
            targets,
        }
    }

    fn evaluation<'a>(
        roster_size: usize,
        enemies: &'a [AssaultEnemy<'a>],
    ) -> AssaultEvaluation<'a> {
        AssaultEvaluation {
            roster_size,
            active_city_assaults: 0,
            started_this_update: false,
            own_strongest_melee: 20,
            enemies,
        }
    }

    #[test]
    fn roster_and_odds_thresholds_gate_each_definition() {
        use AssaultDefinition::{AttackEnemyCity, WartimeAttackEnemyCity};

        let choose = |roster, friendly_power, enemy_melee| {
            select_city_assault(&evaluation(
                roster,
                &[AssaultEnemy {
                    strongest_melee: enemy_melee,
                    ..enemy(1, &[target(2, &[rally(1, friendly_power)])])
                }],
            ))
            .map(|candidate| (candidate.definition, candidate.odds))
        };

        assert_eq!(choose(2, 20, 20), None);
        assert_eq!(choose(3, 20, 20), Some((WartimeAttackEnemyCity, 0.9)));
        assert_eq!(choose(4, 20, 20), Some((WartimeAttackEnemyCity, 0.9)));
        assert_eq!(choose(5, 20, 20), Some((AttackEnemyCity, 0.9)));
        assert_eq!(choose(5, 0, 20), Some((WartimeAttackEnemyCity, 0.5)));
        assert_eq!(choose(5, 20, 45), None);
        assert_eq!(choose(5, 20, 44).unwrap().0, WartimeAttackEnemyCity);
    }

    #[test]
    fn target_requires_war_and_an_available_assault_slot() {
        let rallies = [rally(1, 20)];
        let targets = [target(2, &rallies)];
        let enemies = [enemy(1, &targets)];
        let ready = evaluation(5, &enemies);

        assert!(select_city_assault(&ready).is_some());
        assert!(
            select_city_assault(&AssaultEvaluation {
                active_city_assaults: 1,
                ..ready
            })
            .is_none()
        );
        assert!(
            select_city_assault(&AssaultEvaluation {
                started_this_update: true,
                ..ready
            })
            .is_none()
        );
        assert!(
            select_city_assault(&evaluation(
                5,
                &[AssaultEnemy {
                    at_war: false,
                    ..enemy(1, &targets)
                }],
            ))
            .is_none()
        );
    }

    #[test]
    fn ineligible_targets_and_targets_without_rallies_are_skipped() {
        let rallies = [rally(1, 20)];
        let eligible = target(2, &rallies);
        let invalid = [
            AssaultTarget {
                known_live_city_center: false,
                ..eligible
            },
            AssaultTarget {
                has_cached_trade_connection: false,
                ..eligible
            },
            AssaultTarget {
                active_operation_target: true,
                ..eligible
            },
            AssaultTarget {
                remembered_defenses: 2,
                ..eligible
            },
            AssaultTarget {
                capture_value_q8: 0,
                ..eligible
            },
            AssaultTarget {
                capture_value_q8: -256,
                ..eligible
            },
            AssaultTarget {
                rallies: &[],
                ..eligible
            },
        ];

        assert!(select_city_assault(&evaluation(5, &[enemy(1, &[eligible])])).is_some());
        for blocked in invalid {
            assert!(select_city_assault(&evaluation(5, &[enemy(1, &[blocked])])).is_none());
        }
    }

    #[test]
    fn regional_distance_limits_include_the_cutoff() {
        use AssaultDefinition::{AttackEnemyCity, WartimeAttackEnemyCity};
        use AssaultGeography::{DifferentAreas, SameArea, SameRegion};

        let choose = |geography, distance| {
            let rally = AssaultRally {
                geography,
                distance,
                ..rally(1, 20)
            };
            select_city_assault(&AssaultEvaluation {
                own_strongest_melee: 40,
                ..evaluation(5, &[enemy(1, &[target(2, &[rally])])])
            })
            .map(|candidate| candidate.definition)
        };

        assert_eq!(choose(SameRegion, 100), Some(AttackEnemyCity));
        assert_eq!(choose(SameArea, 30), Some(AttackEnemyCity));
        assert_eq!(choose(SameArea, 31), Some(WartimeAttackEnemyCity));
        assert_eq!(choose(SameArea, 45), Some(WartimeAttackEnemyCity));
        assert_eq!(choose(SameArea, 46), None);
        assert_eq!(choose(DifferentAreas, 1), Some(WartimeAttackEnemyCity));
        assert_eq!(choose(DifferentAreas, 100), Some(WartimeAttackEnemyCity));
    }

    #[test]
    fn local_power_and_truncated_distance_determine_odds_before_melee_bounds() {
        let nearby = AssaultRally {
            enemy_power: 200,
            ..rally(1, 10)
        };
        let distance_two = AssaultRally {
            distance: 2,
            ..nearby
        };
        let distant = AssaultRally {
            distance: 100,
            ..nearby
        };

        assert_eq!(assault_odds(20, 20, nearby), 0.75);
        assert_eq!(assault_odds(20, 20, distance_two), 0.75 * 0.97);
        assert_eq!(assault_odds(20, 45, nearby), 0.25);
        assert_eq!(assault_odds(40, 20, distant), 0.6);
        assert_eq!(assault_odds(50, 20, distance_two), 0.9);
        assert_eq!(assault_odds(51, 20, distance_two), 0.93);
        assert_eq!(assault_odds(u32::MAX, 0, distance_two), 1.0);
        assert_eq!(assault_odds(0, 0, nearby), 0.9);
    }

    #[test]
    fn weighted_capture_value_wins_within_one_definition_and_enemy() {
        let stronger_rally = [rally(1, 20)];
        let weaker_rally = [rally(2, 10)];
        let targets = [
            target(3, &stronger_rally),
            AssaultTarget {
                capture_value_q8: 512,
                ..target(4, &weaker_rally)
            },
        ];
        let enemies = [enemy(1, &targets)];

        let candidate = select_city_assault(&evaluation(5, &enemies)).unwrap();

        assert_eq!(candidate.target_city, CityId(4));
        assert_eq!(candidate.target_plot, PlotId(24));
        assert_eq!(candidate.rally_city, CityId(2));
        assert_eq!(candidate.rally_plot, PlotId(12));
        assert_eq!(candidate.odds, 0.75);
        assert_eq!(candidate.score_q8, 384);
        assert_eq!(weighted_capture_value(i32::MAX, 1.0), i32::MAX);
        assert_eq!(weighted_capture_value(257, 0.9), 230);
    }

    #[test]
    fn equal_q8_scores_take_later_target_and_rally_even_at_lower_raw_odds() {
        let stronger_rally = [rally(1, 12)];
        let weaker_rallies = [rally(8, 8), rally(2, 4)];
        let targets = [target(9, &stronger_rally), target(3, &weaker_rallies)];
        let enemies = [AssaultEnemy {
            strongest_melee: 2000,
            ..enemy(1, &targets)
        }];

        let candidate = select_city_assault(&AssaultEvaluation {
            own_strongest_melee: 2000,
            ..evaluation(5, &enemies)
        })
        .unwrap();

        assert_eq!(candidate.definition, AssaultDefinition::AttackEnemyCity);
        assert_eq!(candidate.target_city, CityId(3));
        assert_eq!(candidate.rally_city, CityId(2));
        assert_eq!(candidate.odds, 0.501);
        assert_eq!(candidate.score_q8, 128);
    }

    #[test]
    fn candidates_use_raw_odds_then_prepared_definition_and_enemy_order() {
        let low_power = [rally(1, 4)];
        let high_power = [rally(1, 8)];
        let low = [AssaultTarget {
            capture_value_q8: 1024,
            ..target(2, &low_power)
        }];
        let high = [target(3, &high_power)];
        let opponent = |id, targets| AssaultEnemy {
            strongest_melee: 2000,
            ..enemy(id, targets)
        };
        let unequal_odds = [opponent(1, &low), opponent(2, &high)];
        let equal_odds = [opponent(8, &high), opponent(2, &high)];
        let choose = |enemies| {
            select_city_assault(&AssaultEvaluation {
                own_strongest_melee: 2000,
                ..evaluation(5, enemies)
            })
            .map(|candidate| (candidate.definition, candidate.enemy))
        };

        assert_eq!(
            choose(&unequal_odds),
            Some((AssaultDefinition::AttackEnemyCity, PlayerId(2)))
        );
        assert_eq!(
            choose(&equal_odds),
            Some((AssaultDefinition::AttackEnemyCity, PlayerId(8)))
        );
    }

    #[test]
    fn higher_wartime_odds_can_win_over_the_first_definition() {
        let local = [rally(1, 10)];
        let overseas = [AssaultRally {
            geography: AssaultGeography::DifferentAreas,
            ..rally(1, 20)
        }];
        let targets = [target(2, &local), target(3, &overseas)];

        let candidate = select_city_assault(&evaluation(5, &[enemy(1, &targets)])).unwrap();

        assert_eq!(
            candidate.definition,
            AssaultDefinition::WartimeAttackEnemyCity
        );
        assert_eq!(candidate.target_city, CityId(3));
    }
}
