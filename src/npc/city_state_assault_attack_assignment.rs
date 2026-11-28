//! Tactical Attack City assignments against one ordinary unwalled City Center.

use super::city_state_assault::{AssaultSite, AssaultTeam};
use crate::{
    ids::{PlotId, UnitId},
    rules::AttackMode,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

const MAX_ATTACK_ORIGINS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AttackCityTarget {
    pub(crate) site: AssaultSite,
    pub(crate) max_garrison_hp: u32,
    pub(crate) garrison_damage: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AttackOrigin {
    pub(crate) plot: PlotId,
    /// Stock counts an attack in the current turn as one.
    pub(crate) turns: NonZeroU32,
}

/// The forecast applies to the unit and target regardless of the attack origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AttackForecast {
    pub(crate) mode: AttackMode,
    pub(crate) garrison_damage: u32,
    pub(crate) outer_defense_damage: u32,
    pub(crate) self_damage: u32,
    pub(crate) reverse_attack_damage: u32,
}

impl AttackForecast {
    fn damage(self) -> i64 {
        i64::from(self.garrison_damage.max(self.outer_defense_damage))
    }
}

pub(crate) struct AttackUnit<'a> {
    pub(crate) id: UnitId,
    pub(crate) current_hp: u32,
    /// The caller identifies unit types for which stock skips the survival check.
    pub(crate) use_max_melee: bool,
    pub(crate) forecast: AttackForecast,
    /// Admitted cached attack origins in append order.
    pub(crate) origins: &'a [AttackOrigin],
}

impl AttackUnit<'_> {
    fn survives(&self) -> bool {
        self.use_max_melee
            || u64::from(self.forecast.self_damage) + u64::from(self.forecast.reverse_attack_damage)
                <= u64::from(self.current_hp)
    }
}

pub(crate) struct AttackTeam<'a> {
    pub(crate) slot: AssaultTeam,
    /// Unique members in team enlistment order.
    pub(crate) units: &'a [AttackUnit<'a>],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AttackAssignment {
    pub(crate) team: AssaultTeam,
    pub(crate) target: AssaultSite,
    pub(crate) unit: UnitId,
    pub(crate) origin: AttackOrigin,
    pub(crate) forecast: AttackForecast,
}

/// Solve each initialized team independently, in caller order. Assignments are
/// returned in each team's first-seen plot order. Execution has its own ordering.
pub(crate) fn assign_attacks(
    target: AttackCityTarget,
    teams: &[AttackTeam<'_>],
) -> Vec<AttackAssignment> {
    let threshold =
        i64::from(target.max_garrison_hp) * 281 / 256 - i64::from(target.garrison_damage);
    teams
        .iter()
        .flat_map(|team| assign_team(target.site, threshold, team))
        .collect()
}

fn assign_team(
    target: AssaultSite,
    threshold: i64,
    team: &AttackTeam<'_>,
) -> Vec<AttackAssignment> {
    let candidates_by_plot = candidates_by_plot(team.units);
    let mut assignments: Vec<Option<AttackAssignment>> = vec![None; candidates_by_plot.len()];
    let mut assigned_plot: Vec<Option<usize>> = vec![None; team.units.len()];
    let mut immediate_damage = 0;

    for (plot_index, candidates) in candidates_by_plot.into_iter().enumerate() {
        let mut best_increase = 0;
        let mut best = None;
        for (unit_index, origin) in candidates {
            let damage = team.units[unit_index].forecast.damage();
            let base_score = damage / i64::from(origin.turns.get());
            let increase = match assigned_plot[unit_index] {
                Some(previous) => {
                    let current = assignments[previous].unwrap();
                    // Once the threshold is met, both assigned scores get the same bonus.
                    base_score - damage / i64::from(current.origin.turns.get())
                }
                None if immediate_damage >= threshold => {
                    (100 - immediate_damage + threshold).max(0)
                }
                None => base_score,
            };
            if increase > best_increase {
                best_increase = increase;
                best = Some((unit_index, origin));
            }
        }

        let Some((unit_index, origin)) = best else {
            continue;
        };
        let unit = &team.units[unit_index];
        let damage = unit.forecast.damage();
        if let Some(previous) = assigned_plot[unit_index].replace(plot_index) {
            // A released plot's turn in the greedy pass has already ended.
            let released = assignments[previous].take().unwrap();
            if released.origin.turns.get() == 1 {
                immediate_damage -= damage;
            }
        }
        if origin.turns.get() == 1 {
            immediate_damage += damage;
        }
        assignments[plot_index] = Some(AttackAssignment {
            team: team.slot,
            target,
            unit: unit.id,
            origin,
            forecast: unit.forecast,
        });
    }

    assignments.into_iter().flatten().collect()
}

/// Each inner list uses enlistment order. The map only looks up the index of a
/// plot in the first-seen order, which survives even if its first unit fails
/// the survival check.
fn candidates_by_plot(units: &[AttackUnit<'_>]) -> Vec<Vec<(usize, AttackOrigin)>> {
    let mut plot_indices = BTreeMap::new();
    let mut candidates = Vec::<Vec<_>>::new();
    for (unit_index, unit) in units.iter().enumerate() {
        let survives = unit.survives();
        let mut seen = BTreeSet::new();
        for &origin in unit
            .origins
            .iter()
            .filter(|origin| seen.insert(origin.plot))
            .take(MAX_ATTACK_ORIGINS)
        {
            let plot_index = *plot_indices.entry(origin.plot).or_insert(candidates.len());
            if plot_index == candidates.len() {
                candidates.push(Vec::new());
            }
            if survives {
                candidates[plot_index].push((unit_index, origin));
            }
        }
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ids::CityId,
        model::{City, PlayerKind},
        rules::Ruleset,
        setup::{GameConfig, new_game},
    };

    const TARGET: AttackCityTarget = AttackCityTarget {
        site: AssaultSite {
            city: CityId(8),
            plot: PlotId(10),
        },
        max_garrison_hp: 200,
        garrison_damage: 0,
    };

    fn origin(plot: u32, turns: u32) -> AttackOrigin {
        AttackOrigin {
            plot: PlotId(plot),
            turns: NonZeroU32::new(turns).unwrap(),
        }
    }

    fn unit(id: u32, damage: u32, origins: &[AttackOrigin]) -> AttackUnit<'_> {
        AttackUnit {
            id: UnitId(id),
            current_hp: 100,
            use_max_melee: false,
            forecast: AttackForecast {
                mode: AttackMode::Melee,
                garrison_damage: damage,
                outer_defense_damage: 0,
                self_damage: 0,
                reverse_attack_damage: 0,
            },
            origins,
        }
    }

    fn assignments(
        target: AttackCityTarget,
        units: &[AttackUnit<'_>],
    ) -> Vec<(UnitId, AttackOrigin)> {
        let team = AttackTeam {
            slot: AssaultTeam::Land,
            units,
        };
        assign_attacks(target, &[team])
            .into_iter()
            .map(|assignment| (assignment.unit, assignment.origin))
            .collect()
    }

    #[test]
    fn equal_incremental_scores_keep_the_first_enlisted_unit() {
        let origins = [origin(9, 2)];
        assert_eq!(
            assignments(TARGET, &[unit(47, 41, &origins), unit(2, 40, &origins)]),
            [(UnitId(47), origins[0])],
        );
        assert_eq!(
            assignments(TARGET, &[unit(2, 40, &origins), unit(47, 41, &origins)]),
            [(UnitId(2), origins[0])],
        );
    }

    #[test]
    fn reassignment_releases_the_old_plot_without_revisiting_it() {
        let a = [origin(9, 3), origin(8, 1)];
        let b = [origin(9, 2)];
        let c = [origin(8, 1), origin(3, 1)];
        let units = [unit(7, 45, &a), unit(2, 20, &b), unit(3, 20, &c)];
        assert_eq!(assignments(TARGET, &units[..1]), [(UnitId(7), a[1])]);
        assert_eq!(assignments(TARGET, &units[..2]), [(UnitId(7), a[1])]);
        assert_eq!(
            assignments(TARGET, &units),
            [(UnitId(7), a[1]), (UnitId(3), c[1])],
        );
    }

    #[test]
    fn only_current_turn_damage_counts_toward_the_threshold() {
        // At 200 max HP the threshold is current garrison HP plus 19.
        let target = AttackCityTarget {
            garrison_damage: 180,
            ..TARGET
        };
        let a_now = [origin(9, 1)];
        let a_later = [origin(9, 2)];
        let b = [origin(4, 2)];
        let c = [origin(4, 1)];
        for (a, damage, winner) in [
            (&a_now, 38, (UnitId(3), c[0])),
            (&a_now, 39, (UnitId(2), b[0])),
            (&a_later, 39, (UnitId(3), c[0])),
        ] {
            let units = [unit(7, damage, a), unit(2, 3, &b), unit(3, 48, &c)];
            assert_eq!(assignments(target, &units), [(UnitId(7), a[0]), winner]);
        }
    }

    #[test]
    fn assigned_units_can_improve_after_the_threshold_and_update_immediate_damage() {
        let target = AttackCityTarget {
            garrison_damage: 180,
            ..TARGET
        };
        let a = [origin(9, 1)];
        let b = [origin(7, 2), origin(6, 1)];
        let c = [origin(3, 1)];
        let units = [unit(7, 129, &a), unit(2, 10, &b), unit(3, 48, &c)];
        assert_eq!(
            assignments(target, &units),
            [(UnitId(7), a[0]), (UnitId(2), b[1])],
        );
    }

    #[test]
    fn survival_counts_both_incoming_values_and_accepts_exact_equality() {
        let a = [origin(9, 1)];
        let b = [origin(7, 1)];
        let c = [origin(6, 1)];
        let mut units = [unit(7, 90, &a), unit(2, 2, &b), unit(3, 1, &c)];
        for unit in &mut units {
            unit.forecast.self_damage = 80;
            unit.forecast.reverse_attack_damage = 20;
        }
        units[0].current_hp = 99;
        units[2].current_hp = 1;
        units[2].use_max_melee = true;
        assert_eq!(
            assignments(TARGET, &units),
            [(UnitId(2), b[0]), (UnitId(3), c[0])],
        );
    }

    #[test]
    fn duplicate_origins_keep_first_labels_and_only_distinct_plots_use_the_six_slots() {
        let origins = [
            origin(3, 3),
            origin(3, 1),
            origin(4, 3),
            origin(2, 3),
            origin(6, 3),
            origin(8, 3),
            origin(7, 2),
            origin(1, 1),
        ];
        assert_eq!(
            assignments(TARGET, &[unit(7, 12, &origins[..2])]),
            [(UnitId(7), origins[0])],
        );
        assert_eq!(
            assignments(TARGET, &[unit(7, 12, &origins)]),
            [(UnitId(7), origins[6])],
        );
    }

    #[test]
    fn teams_solve_independently_in_input_order_and_keep_the_unit_forecast() {
        let origins = [origin(3, 3)];
        let mut navy = unit(7, 1, &origins);
        navy.forecast.mode = AttackMode::Ranged;
        navy.forecast.outer_defense_damage = 6;
        let navy_forecast = navy.forecast;
        let land = unit(2, 4, &origins);
        let teams = [
            AttackTeam {
                slot: AssaultTeam::Naval,
                units: &[navy],
            },
            AttackTeam {
                slot: AssaultTeam::Land,
                units: &[land],
            },
        ];
        let result = assign_attacks(TARGET, &teams);
        assert_eq!(result.len(), 2);
        assert_eq!(
            result[0],
            AttackAssignment {
                team: AssaultTeam::Naval,
                target: TARGET.site,
                unit: UnitId(7),
                origin: origins[0],
                forecast: navy_forecast,
            },
        );
        assert_eq!(result[1].team, AssaultTeam::Land);
        assert_eq!(result[1].origin, origins[0]);
    }

    #[test]
    fn planning_from_live_state_preserves_the_snapshot_and_all_rng_streams() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let (actor, player) = game
            .players
            .iter()
            .find(|(_, player)| player.kind == PlayerKind::Major)
            .unwrap();
        let id = player.units[0];
        let (enemy, _) = game
            .players
            .iter()
            .find(|(id, player)| *id != actor && player.kind == PlayerKind::Major)
            .unwrap();
        let city = game.cities.insert(City {
            owner: enemy,
            plot: TARGET.site.plot,
            hp: 190,
            ..City::default()
        });
        let before = serde_json::to_vec(&game).unwrap();
        let rng = game.rng.clone();

        let live_unit = game.units.get(id).unwrap();
        let live_city = game.cities.get(city).unwrap();
        let target = AttackCityTarget {
            site: AssaultSite {
                city,
                plot: live_city.plot,
            },
            garrison_damage: TARGET.max_garrison_hp - u32::try_from(live_city.hp).unwrap(),
            ..TARGET
        };
        let origins = [AttackOrigin {
            plot: live_unit.plot,
            turns: NonZeroU32::MIN,
        }];
        let units = [AttackUnit {
            current_hp: u32::try_from(live_unit.hp).unwrap(),
            ..unit(id.0, 30, &origins)
        }];

        assert_eq!(assignments(target, &units), [(id, origins[0])]);
        assert_eq!(assignments(target, &units), [(id, origins[0])]);
        assert_eq!(game.rng, rng);
        assert_eq!(serde_json::to_vec(&game).unwrap(), before);
    }
}
