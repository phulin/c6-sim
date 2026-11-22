use super::*;
use crate::{engine::Command, ids::PlayerId, model::Game};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Observation {
    pub visible_villages: BTreeSet<PlotId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub visible_outposts: BTreeSet<PlotId>,
    /// Only this observer's own camp assignments.
    pub missions: BTreeMap<UnitId, UnitMission>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum UnitMission {
    Guard,
    Scout { return_to: Option<PlotId> },
    Raid { destination: Option<PlotId> },
    Captive { outpost: Option<PlotId> },
}

pub fn observe(game: &Game, actor: PlayerId) -> Observation {
    let mut view = observe_movement(game, actor);
    view.missions = game
        .systems
        .npc
        .units
        .iter()
        .filter(|(id, _)| game.units.get(**id).is_some_and(|u| u.owner == actor))
        .map(|(id, m)| {
            let mission = match m.role {
                Role::Guardian => UnitMission::Guard,
                Role::Scout { report } => UnitMission::Scout {
                    return_to: report.map(|_| m.home),
                },
                Role::Raider { target } => UnitMission::Raid {
                    destination: target.map(|target| target.plot),
                },
            };
            (*id, mission)
        })
        .collect();
    for (&id, &tribe) in &game.systems.npc.captives {
        if game.units.get(id).is_some_and(|unit| unit.owner == actor) {
            let outpost =
                tribe.and_then(|index| game.systems.npc.camp_history.get(index as usize).copied());
            view.missions.insert(id, UnitMission::Captive { outpost });
        }
    }
    // Captures in older saves have an origin but no saved outpost association.
    if barbarian(game) == Some(actor) {
        for &id in game.systems.tactics.civilian_origins.keys() {
            if game.units.get(id).is_some_and(|unit| unit.owner == actor) {
                view.missions
                    .entry(id)
                    .or_insert(UnitMission::Captive { outpost: None });
            }
        }
    }
    view
}

pub(crate) fn observe_movement(game: &Game, actor: PlayerId) -> Observation {
    let Some(player) = game.players.get(actor) else {
        return Observation::default();
    };
    Observation {
        visible_villages: game
            .systems
            .npc
            .villages
            .intersection(&player.visible)
            .copied()
            .collect(),
        visible_outposts: game
            .world
            .camps
            .keys()
            .copied()
            .filter(|plot| player.visible.contains(plot))
            .collect(),
        ..Default::default()
    }
}

/// Camp policy priorities for callers scoring a single observed command.
pub fn policy_score(
    o: &crate::visibility::Observation,
    npc: &Observation,
    command: &Command,
) -> Option<i64> {
    policy_score_with_routes(o, npc, command, &ScoutRoutes::default())
}

pub(crate) fn policy_score_with_routes(
    o: &crate::visibility::Observation,
    npc: &Observation,
    command: &Command,
    routes: &ScoutRoutes,
) -> Option<i64> {
    let (unit, to) = match command {
        Command::MoveUnit { unit, to } => (unit, to),
        Command::Attack { attacker, .. } => {
            return matches!(npc.missions.get(attacker), Some(UnitMission::Scout { .. }))
                .then_some(0);
        }
        _ => return None,
    };
    let mission = npc.missions.get(unit)?;
    let (target, priority) = match mission {
        UnitMission::Guard | UnitMission::Captive { .. } => return Some(-9000),
        UnitMission::Scout {
            return_to: Some(home),
        } => {
            const RETURN_PRIORITY: i64 = 7500;
            if let Some(preferred) = routes.preferred(*unit, *to) {
                return Some(if preferred {
                    RETURN_PRIORITY + 100
                } else {
                    900
                });
            }
            (*home, RETURN_PRIORITY)
        }
        UnitMission::Scout { return_to: None } => {
            let frontier = crate::action_space::neighbors(o, *to)
                .into_iter()
                .filter(|plot| !o.known_tiles.contains_key(plot))
                .count();
            let route_bonus = if routes.preferred(*unit, *to) == Some(true) {
                50
            } else {
                0
            };
            return Some(1500 + frontier as i64 * 100 + route_bonus);
        }
        UnitMission::Raid {
            destination: Some(plot),
        } => (*plot, 4500),
        _ => return None,
    };
    let (_, own) = o.units.iter().find(|(id, _)| id == unit)?;
    let before = crate::action_space::distance(o, own.plot, target)?;
    let after = crate::action_space::distance(o, *to, target)?;
    Some(if after < before {
        priority + 100 * i64::from(before - after)
    } else if after == before {
        900
    } else {
        200
    })
}
