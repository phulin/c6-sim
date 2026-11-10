use super::*;
use crate::{engine::Command, model::Game};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Observation {
    pub camps: BTreeMap<PlotId, Camp>,
    pub villages: BTreeSet<PlotId>,
    /// Only this observer's unit missions; foreign home associations are hidden.
    pub missions: BTreeMap<UnitId, UnitMission>,
    pub collections: Vec<Collection>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnitMission {
    pub role: Role,
    pub home: PlotId,
    pub destination: Option<PlotId>,
    pub orphaned: bool,
}
pub fn observe(game: &Game, actor: PlayerId) -> Observation {
    let Some(player) = game.players.get(actor) else {
        return Observation::default();
    };
    let barbarian = player.kind == crate::model::PlayerKind::Barbarian;
    let camps = game
        .world
        .camps
        .iter()
        .filter(|(plot, _)| barbarian || player.visible.contains(plot))
        .map(|(plot, camp)| (*plot, camp.clone()))
        .collect();
    let villages = game
        .systems
        .npc
        .villages
        .iter()
        .filter(|plot| player.discovered.contains(plot))
        .copied()
        .collect();
    let missions = game
        .systems
        .npc
        .units
        .iter()
        .filter(|(id, _)| game.units.get(**id).is_some_and(|u| u.owner == actor))
        .map(|(id, m)| {
            let target = game
                .world
                .camps
                .get(&m.home)
                .and_then(|camp| match camp.phase {
                    CampPhase::Raiding { target, .. } => Some(target),
                    _ => None,
                });
            (
                *id,
                UnitMission {
                    role: m.role,
                    home: m.home,
                    destination: if m.role == Role::Scout && m.report.is_some() {
                        Some(m.home)
                    } else {
                        target
                    },
                    orphaned: m.orphaned,
                },
            )
        })
        .collect();
    Observation {
        camps,
        villages,
        missions,
        collections: game
            .systems
            .npc
            .collections
            .iter()
            .filter(|c| c.actor == actor)
            .cloned()
            .collect(),
    }
}
/// Optional score override; all inputs are already-redacted observation facts.
/// The caller retains action-budget, legality and policy tie-breaking control.
pub fn policy_score(
    o: &crate::visibility::Observation,
    npc: &Observation,
    command: &Command,
) -> Option<i64> {
    let Command::MoveUnit { unit, to } = command else {
        return None;
    };
    let mission = npc.missions.get(unit)?;
    if mission.orphaned {
        return None;
    }
    let own = o.units.iter().find(|(id, _)| id == unit)?.1.clone();
    let geometry = crate::hex::HexGeometry::new(o.width, o.height, o.wrap_x)?;
    if mission.role == Role::Guardian {
        return Some(-9000);
    }
    let target = mission.destination?;
    let before = geometry.distance(own.plot, target)?;
    let after = geometry.distance(*to, target)?;
    Some(
        if mission.role == Role::Scout {
            7000
        } else {
            4000
        } + 100 * (i64::from(before) - i64::from(after)),
    )
}
