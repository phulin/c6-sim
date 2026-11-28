//! Arrival and deadline for the City-State City Assault Approach phase.

use super::city_state_assault::{
    ApproachHold, AssaultStage, AssaultTeam, CityAssault, begin_approach_evaluation,
    finish_approach_evaluation, store_rally_hold,
};
use crate::{
    content::STOCK_RULESET_ID,
    ids::{PlayerId, PlotId, UnitId},
    model::Game,
    query::movement::observed::Facts,
    rules::Ruleset,
    unit_orders::{hold_placement::shares_formation_type, stock_operation_reachable_arrivals},
};

use std::collections::BTreeMap;

const APPROACH_RADIUS: u32 = 2;
const APPROACH_COOLDOWN: u64 = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ApproachReason {
    Actual,
    Predicted { plot: PlotId },
    StillApproaching,
    Deadline,
    InvalidTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ApproachDecision {
    pub(crate) unit: Option<UnitId>,
    pub(crate) reason: ApproachReason,
}

/// Inputs are in initialized team order. Eligible units keep their team order
/// for ties. New recruits enter the control node's held list.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ApproachTeam<'a> {
    pub(crate) slot: AssaultTeam,
    pub(crate) ready: bool,
    pub(crate) eligible: &'a [UnitId],
    pub(crate) new_units: &'a [UnitId],
}

pub(super) fn evaluate_rally(
    game: &mut Game,
    owner: PlayerId,
    new_units: &[UnitId],
) -> Option<bool> {
    let assault = game.systems.npc.city_state_assaults.active(owner)?;
    if assault.stage != AssaultStage::Preparing || !assault.rally.is_owned_city(game, owner) {
        return None;
    }
    let target = assault.rally.plot;
    let roster = &assault.land_members;
    let locate = |id| locate_member(game, owner, roster, id, target);
    let mut held = assault
        .rally_hold
        .as_ref()
        .filter(|hold| hold.target == target)
        .map_or_else(Vec::new, |hold| hold.units.clone());
    held.extend(new_units.iter().copied().filter(|id| roster.contains(id)));
    let mut active = roster
        .iter()
        .copied()
        .filter(|id| !held.contains(id))
        .filter_map(locate)
        .collect::<Vec<_>>();
    active.sort_by_key(|unit| unit.distance);
    if active.first().is_none_or(|unit| !unit.in_range())
        && let Some((entry, promoted)) = held
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(entry, id)| Some((entry, locate(id)?)))
            .filter(|(_, unit)| active.is_empty() || unit.in_range())
            .min_by_key(|(_, unit)| unit.distance)
    {
        held.remove(entry);
        active.insert(0, promoted);
    }

    let cluster = approach_cluster(game, &active, true);
    let mut arrived = !cluster.is_empty() && active.len() - cluster.len() < cluster.len();
    held.retain(|&id| {
        let Some(unit) = locate(id) else {
            return false;
        };
        if cluster
            .iter()
            .any(|member| nearby(game, member.plot, unit.plot))
        {
            return false;
        }
        arrived |= unit.in_range();
        true
    });
    store_rally_hold(
        game,
        owner,
        (!held.is_empty()).then_some(ApproachHold {
            target,
            units: held,
        }),
    );
    Some(arrived)
}

/// Evaluate once per controller pass, before executing any orders for that pass.
/// Arrival advances the saved phase so the controller can proceed to Assault
/// immediately. Deadline leaves the operation available for already selected
/// orders and the controller's subsequent retirement.
pub(crate) fn evaluate(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    teams: &[ApproachTeam<'_>],
) -> Option<ApproachDecision> {
    if rules.id != STOCK_RULESET_ID || game.ruleset_id != STOCK_RULESET_ID {
        return None;
    }
    let started = begin_approach_evaluation(game, owner)?;
    let assault = game.systems.npc.city_state_assaults.active(owner)?;
    let mut holds = assault.approach_holds.clone();
    let mut decision = evaluate_teams(rules, game, owner, assault, teams, &mut holds);
    let arrived = matches!(
        decision.reason,
        ApproachReason::Actual | ApproachReason::Predicted { .. }
    );
    if decision.reason == ApproachReason::StillApproaching
        && game.turn.saturating_sub(started) >= cooldown(game)
    {
        decision.reason = ApproachReason::Deadline;
    }
    finish_approach_evaluation(game, owner, holds, arrived);
    Some(decision)
}

fn evaluate_teams(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    assault: &CityAssault,
    teams: &[ApproachTeam<'_>],
    holds: &mut BTreeMap<AssaultTeam, ApproachHold>,
) -> ApproachDecision {
    let target = assault.target.plot;
    let mut first = true;
    let mut witness = None;
    let mut reached = None;
    for team in teams {
        let Some(roster) = assault.members(team.slot) else {
            continue;
        };
        if team.ready && roster.is_empty() {
            continue;
        }
        if !assault.target.is_owned_city(game, assault.enemy) {
            return ApproachDecision {
                unit: None,
                reason: ApproachReason::InvalidTarget,
            };
        }
        let locate = |id| locate_member(game, owner, roster, id, target);
        let mut held = holds
            .get(&team.slot)
            .filter(|hold| hold.target == target)
            .map_or_else(Vec::new, |hold| hold.units.clone());
        held.extend(
            team.new_units
                .iter()
                .copied()
                .filter(|id| roster.contains(id)),
        );
        let mut active: Vec<_> = team
            .eligible
            .iter()
            .copied()
            .filter(|id| !held.contains(id))
            .filter_map(locate)
            .collect();
        active.sort_by_key(|unit| unit.distance);

        if first && !active.is_empty() {
            let lead = active[0];
            let arrival = if lead.in_range() {
                Some(ApproachReason::Actual)
            } else {
                predicted_arrival(rules, game, owner, lead.id, target)
                    .map(|plot| ApproachReason::Predicted { plot })
            };
            if let Some(reason) = arrival {
                return ApproachDecision {
                    unit: Some(lead.id),
                    reason,
                };
            }
        } else if let Some((entry, promoted)) = held
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(entry, id)| Some((entry, locate(id)?)))
            .min_by_key(|(_, unit)| unit.distance)
        {
            // The promoted unit joins after the sorted active list.
            held.remove(entry);
            active.push(promoted);
            let lead = active[0];
            reached = lead.in_range().then_some(lead.id);
        }

        if !held.is_empty() {
            let cluster = approach_cluster(game, &active, first);
            held.retain(|&id| {
                let Some(unit) = locate(id) else {
                    return false;
                };
                if cluster
                    .iter()
                    .any(|member| nearby(game, member.plot, unit.plot))
                {
                    return false;
                }
                if unit.in_range() {
                    reached = Some(unit.id);
                }
                true
            });
            holds.insert(
                team.slot,
                ApproachHold {
                    target,
                    units: held,
                },
            );
        }
        first = false;
        witness = witness.or_else(|| active.first().map(|unit| unit.id));
    }
    if let Some(id) = reached {
        ApproachDecision {
            unit: Some(id),
            reason: ApproachReason::Actual,
        }
    } else {
        ApproachDecision {
            unit: witness,
            reason: ApproachReason::StillApproaching,
        }
    }
}

#[derive(Clone, Copy)]
struct LocatedMember {
    id: UnitId,
    plot: PlotId,
    distance: u32,
}

impl LocatedMember {
    fn in_range(self) -> bool {
        self.distance <= APPROACH_RADIUS
    }
}

fn locate_member(
    game: &Game,
    owner: PlayerId,
    roster: &[UnitId],
    id: UnitId,
    target: PlotId,
) -> Option<LocatedMember> {
    let unit = game.units.get(id)?;
    if unit.owner != owner || unit.hp <= 0 || !roster.contains(&id) {
        return None;
    }
    Some(LocatedMember {
        id,
        plot: unit.plot,
        distance: game.board.distance(unit.plot, target)?,
    })
}

fn nearby(game: &Game, a: PlotId, b: PlotId) -> bool {
    game.board
        .distance(a, b)
        .is_some_and(|distance| distance <= APPROACH_RADIUS)
}

fn approach_cluster(game: &Game, active: &[LocatedMember], extend: bool) -> Vec<LocatedMember> {
    let prefix = active.iter().take_while(|unit| unit.in_range()).count();
    let (prefix, rest) = active.split_at(prefix);
    let mut cluster = prefix.to_vec();
    if extend {
        let mut rest = rest.to_vec();
        let mut index = 0;
        while let Some(anchor) = cluster.get(index).copied() {
            rest.retain(|&unit| {
                if nearby(game, anchor.plot, unit.plot) {
                    cluster.push(unit);
                    false
                } else {
                    true
                }
            });
            index += 1;
        }
    }
    cluster
}

fn cooldown(game: &Game) -> u32 {
    (APPROACH_COOLDOWN * u64::from(crate::environment::speed_percent(game)) / 100) as u32
}

fn predicted_arrival(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    id: UnitId,
    target: PlotId,
) -> Option<PlotId> {
    let facts = Facts {
        game,
        actor: owner,
        player: game.players.get(owner)?,
    };
    let mover = facts.owned_unit(id)?;
    stock_operation_reachable_arrivals(rules, facts, id)
        .find(|arrival| {
            arrival.turn <= 1
                && !arrival.remaining.is_empty()
                && game.board.distance(arrival.plot, target) == Some(APPROACH_RADIUS)
                && (arrival.plot == mover.plot
                    || !friendly_occupant(rules, facts, id, arrival.plot))
        })
        .map(|arrival| arrival.plot)
}

pub(super) fn friendly_occupant(
    rules: &Ruleset,
    facts: Facts<'_>,
    mover: UnitId,
    plot: PlotId,
) -> bool {
    let game = facts.game;
    let Some(layer) = facts
        .owned_unit(mover)
        .and_then(|unit| rules.stock_unit_location_layer(&unit.kind))
    else {
        return false;
    };
    game.units.iter().any(|(id, other)| {
        other.plot == plot
            && other.hp > 0
            && rules.stock_unit_location_layer(&other.kind) == Some(layer)
            && other.kind != "spy"
            && !crate::trade::is_trader(&other.kind)
            && !game
                .systems
                .air
                .aircraft
                .get(&id)
                .is_some_and(|aircraft| matches!(aircraft.base, crate::air::Base::Carrier(_)))
            && if other.owner == facts.actor() {
                rules.units.get_kind(&other.kind).is_some_and(|other| {
                    crate::tactics::movement_participants(game, mover)
                        .filter_map(|member| facts.owned_unit(member))
                        .filter(|unit| unit.hp > 0)
                        .filter_map(|unit| rules.units.get_kind(&unit.kind))
                        .any(|definition| {
                            shares_formation_type(definition, other.domain, other.formation_class())
                        })
                })
            } else {
                !facts.at_war(other.owner)
            }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MovementPoints,
        hex::Board,
        model::{City, PlayerKind, Plot, Terrain, Unit},
        npc::{
            city_state_assault::{AssaultStage, register, replace_members, retire, set_stage},
            city_state_assault_evaluation::{AssaultCandidate, AssaultDefinition},
        },
        setup::{GameConfig, GameSpeed, new_game},
    };

    const RALLY: PlotId = PlotId(0);
    const TARGET: PlotId = PlotId(10);
    const APPROACH_PLOT: PlotId = PlotId(8);

    fn fixture() -> (Ruleset, Game, PlayerId) {
        fixture_with_coast(false)
    }

    fn fixture_with_coast(coastal: bool) -> (Ruleset, Game, PlayerId) {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 1,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        let owner = game
            .players
            .iter()
            .find_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
            .unwrap();
        let enemy = game.active_player;
        game.board = Board::new(17, if coastal { 2 } else { 1 }, false, Plot::default());
        for tile in game.board.plots.iter_mut().skip(17) {
            tile.terrain = Terrain::Coast;
        }
        game.units = Default::default();
        game.cities = Default::default();
        game.systems.geography = Default::default();
        game.systems.tactics = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.cities.clear();
            player.known_plots.clear();
            player.discovered.clear();
            player.visible.clear();
        }
        let rally_city = add_city(&mut game, owner, RALLY);
        let target_city = add_city(&mut game, enemy, TARGET);
        let player = game.players.get_mut(owner).unwrap();
        for (index, tile) in game.board.plots.iter().enumerate() {
            let plot = PlotId(index as u32);
            player.known_plots.insert(plot, tile.clone());
            player.discovered.insert(plot);
            player.visible.insert(plot);
        }
        game.diplomacy.relation_mut(owner, enemy).at_war = true;
        let candidate = AssaultCandidate {
            definition: AssaultDefinition::WartimeAttackEnemyCity,
            enemy,
            target_city,
            target_plot: TARGET,
            rally_city,
            rally_plot: RALLY,
            odds: 0.5,
            score_q8: 256,
            capture_value_q8: 256,
        };
        assert!(register(&mut game, owner, candidate));
        assert!(set_stage(&mut game, owner, AssaultStage::Approach));
        game.turn = 20;
        (rules, game, owner)
    }

    fn add_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> crate::ids::CityId {
        let city = game.cities.insert(City {
            owner,
            plot,
            ..Default::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(city);
        let tile = game.board.get_mut(plot).unwrap();
        tile.city = Some(city);
        tile.owner = Some(owner);
        city
    }

    fn add_unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: &str) -> UnitId {
        crate::lifecycle::insert_unit(
            game,
            Unit {
                owner,
                kind: kind.into(),
                plot,
                hp: 100,
                movement: MovementPoints::ZERO,
                ..Default::default()
            },
        )
    }

    fn active_team(eligible: &[UnitId]) -> ApproachTeam<'_> {
        ApproachTeam {
            slot: AssaultTeam::Land,
            ready: false,
            eligible,
            new_units: &[],
        }
    }

    fn stage(game: &Game, owner: PlayerId) -> AssaultStage {
        game.systems
            .npc
            .city_state_assaults
            .active(owner)
            .unwrap()
            .stage
    }

    fn check(
        rules: &Ruleset,
        game: &mut Game,
        owner: PlayerId,
        eligible: &[UnitId],
        unit: Option<UnitId>,
        reason: ApproachReason,
    ) {
        assert_eq!(
            evaluate(rules, game, owner, &[active_team(eligible)]),
            Some(ApproachDecision { unit, reason })
        );
    }

    #[test]
    fn actual_and_predicted_arrival_succeed_at_the_deadline_with_no_live_movement() {
        let (rules, mut game, owner) = fixture();
        let unit = add_unit(&mut game, owner, RALLY, "warrior");
        assert!(replace_members(&mut game, owner, vec![unit], None));
        check(
            &rules,
            &mut game,
            owner,
            &[unit],
            Some(unit),
            ApproachReason::StillApproaching,
        );

        for (origin, reason) in [
            (APPROACH_PLOT, ApproachReason::Actual),
            (
                PlotId(7),
                ApproachReason::Predicted {
                    plot: APPROACH_PLOT,
                },
            ),
        ] {
            let mut game = game.clone();
            game.turn += 15;
            game.units.get_mut(unit).unwrap().plot = origin;
            check(&rules, &mut game, owner, &[unit], Some(unit), reason);
            assert_eq!(stage(&game, owner), AssaultStage::Assault);
            let live = game.units.get(unit).unwrap();
            assert_eq!(live.plot, origin);
            assert_eq!(live.movement, MovementPoints::ZERO);
            assert_eq!(
                evaluate(&rules, &mut game, owner, &[active_team(&[unit])]),
                None
            );
        }
    }

    #[test]
    fn prediction_requires_a_first_turn_label_with_movement_left_and_a_free_formation_slot() {
        let (rules, mut game, owner) = fixture();
        let unit = add_unit(&mut game, owner, PlotId(5), "warrior");
        assert!(replace_members(&mut game, owner, vec![unit], None));

        for origin in [PlotId(5), PlotId(6)] {
            game.units.get_mut(unit).unwrap().plot = origin;
            check(
                &rules,
                &mut game,
                owner,
                &[unit],
                Some(unit),
                ApproachReason::StillApproaching,
            );
        }

        game.units.get_mut(unit).unwrap().plot = PlotId(7);
        let blocker = add_unit(&mut game, owner, APPROACH_PLOT, "archer");
        check(
            &rules,
            &mut game,
            owner,
            &[unit],
            Some(unit),
            ApproachReason::StillApproaching,
        );
        game.units.get_mut(blocker).unwrap().kind = "builder".into();
        check(
            &rules,
            &mut game,
            owner,
            &[unit],
            Some(unit),
            ApproachReason::Predicted {
                plot: APPROACH_PLOT,
            },
        );
    }

    #[test]
    fn gate_checks_only_the_nearest_eligible_member_and_keeps_supplied_ties() {
        let (rules, mut game, owner) = fixture();
        let nearest = add_unit(&mut game, owner, PlotId(7), "warrior");
        let tied = add_unit(&mut game, owner, PlotId(13), "warrior");
        let farther = add_unit(&mut game, owner, PlotId(14), "horseman");
        let unassigned = add_unit(&mut game, owner, TARGET, "warrior");
        let enemy = game.active_player;
        let foreign = add_unit(&mut game, enemy, TARGET, "warrior");
        assert!(replace_members(
            &mut game,
            owner,
            vec![nearest, tied, farther],
            None
        ));

        let blocker = add_unit(&mut game, owner, APPROACH_PLOT, "archer");
        check(
            &rules,
            &mut game,
            owner,
            &[unassigned, foreign, farther, nearest, tied],
            Some(nearest),
            ApproachReason::StillApproaching,
        );
        game.units.get_mut(blocker).unwrap().hp = 0;
        check(
            &rules,
            &mut game,
            owner,
            &[farther, tied, nearest],
            Some(tied),
            ApproachReason::Predicted { plot: PlotId(12) },
        );
    }

    #[test]
    fn deadline_leaves_selected_orders_and_retirement_to_the_controller() {
        let (rules, mut game, owner) = fixture();
        let unit = add_unit(&mut game, owner, RALLY, "warrior");
        assert!(replace_members(&mut game, owner, vec![unit], None));
        check(
            &rules,
            &mut game,
            owner,
            &[unit],
            Some(unit),
            ApproachReason::StillApproaching,
        );
        game.turn += 15;

        let decision = evaluate(&rules, &mut game, owner, &[active_team(&[unit])]).unwrap();
        assert_eq!(decision.reason, ApproachReason::Deadline);
        assert_eq!(decision.unit, Some(unit));
        assert_eq!(stage(&game, owner), AssaultStage::Approach);
        game.units.get_mut(unit).unwrap().plot = APPROACH_PLOT;
        assert_eq!(stage(&game, owner), AssaultStage::Approach);
        assert!(retire(&mut game, owner));
    }

    #[test]
    fn later_team_requires_a_held_unit_but_uses_the_active_head_for_actual_range() {
        let (rules, mut game, owner) = fixture_with_coast(true);
        let distant = add_unit(&mut game, owner, RALLY, "warrior");
        let actual = add_unit(&mut game, owner, PlotId(28), "galley");
        let projected = add_unit(&mut game, owner, PlotId(29), "galley");
        assert!(replace_members(
            &mut game,
            owner,
            vec![distant],
            Some(vec![actual, projected])
        ));
        let first = ApproachTeam {
            slot: AssaultTeam::Land,
            ready: false,
            eligible: &[distant],
            new_units: &[],
        };
        for (eligible, new_units) in [(&[actual][..], &[][..]), (&[projected][..], &[actual][..])] {
            let later = ApproachTeam {
                slot: AssaultTeam::Naval,
                ready: false,
                eligible,
                new_units,
            };
            assert_eq!(
                evaluate(&rules, &mut game, owner, &[first, later]),
                Some(ApproachDecision {
                    unit: Some(distant),
                    reason: ApproachReason::StillApproaching
                })
            );
        }
        let later = ApproachTeam {
            slot: AssaultTeam::Naval,
            ready: false,
            eligible: &[actual],
            new_units: &[projected],
        };
        assert_eq!(
            evaluate(&rules, &mut game, owner, &[first, later]),
            Some(ApproachDecision {
                unit: Some(actual),
                reason: ApproachReason::Actual
            })
        );
    }

    #[test]
    fn first_team_without_an_active_member_checks_held_units_for_actual_arrival() {
        let (rules, mut game, owner) = fixture();
        let held = add_unit(&mut game, owner, PlotId(7), "warrior");
        assert!(replace_members(&mut game, owner, vec![held], None));
        let first = ApproachTeam {
            slot: AssaultTeam::Land,
            ready: false,
            eligible: &[],
            new_units: &[held],
        };
        assert_eq!(
            evaluate(&rules, &mut game, owner, &[first]),
            Some(ApproachDecision {
                unit: Some(held),
                reason: ApproachReason::StillApproaching
            })
        );
        game.units.get_mut(held).unwrap().plot = APPROACH_PLOT;
        assert_eq!(
            evaluate(&rules, &mut game, owner, &[first]),
            Some(ApproachDecision {
                unit: Some(held),
                reason: ApproachReason::Actual
            })
        );
    }

    #[test]
    fn cleanup_persists_held_units_by_team_and_later_fallback_can_clear_actual_reached() {
        let (rules, mut game, owner) = fixture_with_coast(true);
        let distant = add_unit(&mut game, owner, RALLY, "warrior");
        let held = add_unit(&mut game, owner, APPROACH_PLOT, "warrior");
        let ship = add_unit(&mut game, owner, PlotId(29), "galley");
        let held_ship = add_unit(&mut game, owner, PlotId(28), "galley");
        assert!(replace_members(
            &mut game,
            owner,
            vec![distant, held],
            Some(vec![ship, held_ship])
        ));
        let first = ApproachTeam {
            slot: AssaultTeam::Land,
            ready: false,
            eligible: &[distant],
            new_units: &[held],
        };
        let later = ApproachTeam {
            slot: AssaultTeam::Naval,
            ready: false,
            eligible: &[ship],
            new_units: &[held_ship],
        };
        assert_eq!(
            evaluate(&rules, &mut game, owner, &[first, later]),
            Some(ApproachDecision {
                unit: Some(distant),
                reason: ApproachReason::StillApproaching
            })
        );
        let assault = game.systems.npc.city_state_assaults.active(owner).unwrap();
        assert_eq!(assault.approach_holds[&AssaultTeam::Land].units, [held]);
        assert!(assault.approach_holds.get(&AssaultTeam::Naval).is_none());

        let first = ApproachTeam {
            new_units: &[],
            ..first
        };
        assert_eq!(
            evaluate(&rules, &mut game, owner, &[first]),
            Some(ApproachDecision {
                unit: Some(held),
                reason: ApproachReason::Actual
            })
        );
    }

    #[test]
    fn approach_cluster_extends_only_when_requested() {
        let (_, game, _) = fixture();
        let active = [PlotId(8), PlotId(6), PlotId(4)].map(|plot| LocatedMember {
            id: UnitId(plot.0),
            plot,
            distance: game.board.distance(plot, TARGET).unwrap(),
        });
        assert_eq!(approach_cluster(&game, &active, false).len(), 1);
        assert_eq!(approach_cluster(&game, &active, true).len(), 3);
    }

    #[test]
    fn invalid_target_fails_a_non_skipped_team_even_at_its_deadline() {
        let (rules, mut game, owner) = fixture();
        assert_eq!(begin_approach_evaluation(&mut game, owner), Some(20));
        game.turn += 15;
        game.board.get_mut(TARGET).unwrap().city = None;
        let skipped = ApproachTeam {
            slot: AssaultTeam::Land,
            ready: true,
            eligible: &[],
            new_units: &[],
        };
        assert_eq!(
            evaluate(&rules, &mut game, owner, &[skipped]),
            Some(ApproachDecision {
                unit: None,
                reason: ApproachReason::Deadline
            })
        );
        check(
            &rules,
            &mut game,
            owner,
            &[],
            None,
            ApproachReason::InvalidTarget,
        );
    }

    #[test]
    fn prediction_checks_live_nonwar_occupants_in_the_stock_location_layer() {
        let (rules, mut game, owner) = fixture();
        let unit = add_unit(&mut game, owner, PlotId(7), "warrior");
        assert!(replace_members(&mut game, owner, vec![unit], None));
        let third = game
            .players
            .ids()
            .find(|&id| id != owner && id != game.active_player)
            .unwrap();
        let blocker = add_unit(&mut game, third, APPROACH_PLOT, "builder");
        game.players
            .get_mut(owner)
            .unwrap()
            .visible
            .remove(&APPROACH_PLOT);
        check(
            &rules,
            &mut game,
            owner,
            &[unit],
            Some(unit),
            ApproachReason::StillApproaching,
        );

        game.units.get_mut(blocker).unwrap().kind = "missionary".into();
        check(
            &rules,
            &mut game,
            owner,
            &[unit],
            Some(unit),
            ApproachReason::Predicted {
                plot: APPROACH_PLOT,
            },
        );
    }

    #[test]
    fn all_stock_speeds_floor_the_deadline_and_empty_eligibility_still_starts_it() {
        let (rules, game, owner) = fixture();
        for (speed, duration) in [
            (GameSpeed::Online, 7),
            (GameSpeed::Quick, 10),
            (GameSpeed::Standard, 15),
            (GameSpeed::Epic, 22),
            (GameSpeed::Marathon, 45),
        ] {
            let mut game = game.clone();
            game.systems.environment.speed_percent = speed.percent();
            check(
                &rules,
                &mut game,
                owner,
                &[],
                None,
                ApproachReason::StillApproaching,
            );
            game.turn += duration - 1;
            check(
                &rules,
                &mut game,
                owner,
                &[],
                None,
                ApproachReason::StillApproaching,
            );
            game.turn += 1;
            check(
                &rules,
                &mut game,
                owner,
                &[],
                None,
                ApproachReason::Deadline,
            );
        }
    }
}
