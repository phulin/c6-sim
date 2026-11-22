use super::*;
use crate::{ids::Id, rules::Ruleset, tactics, visibility::Observation};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptiveEscort {
    pub captor: UnitId,
    pub target: EscortTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EscortTarget {
    CaptureSite(PlotId),
    Outpost { camp: PlotId, destination: PlotId },
}

impl EscortTarget {
    fn plot(self) -> PlotId {
        match self {
            Self::CaptureSite(plot) | Self::Outpost { camp: plot, .. } => plot,
        }
    }
}

pub(super) fn register(game: &mut Game, captor: UnitId, captive: UnitId) {
    let Some(unit) = game.units.get(captive) else {
        return;
    };
    if game
        .systems
        .npc
        .captive_escorts
        .values()
        .any(|escort| escort.captor == captor)
    {
        return;
    }
    game.systems.npc.captive_escorts.insert(
        captive,
        CaptiveEscort {
            captor,
            target: EscortTarget::CaptureSite(unit.plot),
        },
    );
}

fn valid_pair(game: &Game, owner: PlayerId, captor: UnitId, captive: UnitId) -> bool {
    let owned = |id| {
        game.units
            .get(id)
            .filter(|unit| unit.owner == owner && unit.hp > 0)
    };
    !game.systems.npc.captives.contains_key(&captor)
        && game.systems.npc.captives.contains_key(&captive)
        && owned(captor)
            .zip(owned(captive))
            .is_some_and(|(anchor, civilian)| anchor.plot == civilian.plot)
}

fn finish(rules: &Ruleset, game: &mut Game, captive: UnitId, operation: CaptiveEscort) {
    game.systems.npc.captive_escorts.remove(&captive);
    if tactics::reciprocal_escort(rules, game, captive) == Some(operation.captor) {
        tactics::detach_unit(rules, game, captive);
    }
}

pub(super) fn validate(game: &Game) -> Result<(), String> {
    let mut anchors = BTreeSet::new();
    if game
        .systems
        .npc
        .captive_escorts
        .iter()
        .any(|(&captive, operation)| {
            barbarian(game).is_none_or(|owner| !valid_pair(game, owner, operation.captor, captive))
                || !anchors.insert(operation.captor)
                || game.board.get(operation.target.plot()).is_none()
                || match operation.target {
                    EscortTarget::CaptureSite(_) => false,
                    EscortTarget::Outpost { camp, destination } => {
                        game.board.distance(camp, destination).is_none_or(|d| d > 1)
                            || tactics::escort(game, captive) != Some(operation.captor)
                    }
                }
        })
    {
        return Err("invalid Barbarian captive escort".into());
    }
    Ok(())
}

pub(crate) fn reconcile_captive_escorts(rules: &Ruleset, game: &mut Game) {
    let owner = barbarian(game);
    let finished: Vec<_> = game
        .systems
        .npc
        .captive_escorts
        .iter()
        .filter_map(|(&captive, &operation)| {
            if owner.is_none_or(|owner| !valid_pair(game, owner, operation.captor, captive)) {
                return Some((captive, operation));
            }
            if let EscortTarget::Outpost { camp, destination } = operation.target {
                if tactics::reciprocal_escort(rules, game, captive) != Some(operation.captor)
                    || game
                        .units
                        .get(captive)
                        .is_some_and(|unit| unit.plot == destination)
                {
                    return Some((captive, operation));
                }
                if !game.world.camps.contains_key(&camp) {
                    return Some((captive, operation));
                }
            }
            None
        })
        .collect();
    for (captive, operation) in finished {
        finish(rules, game, captive, operation);
        if let EscortTarget::Outpost { camp, .. } = operation.target
            && !game.world.camps.contains_key(&camp)
            && owner.is_some_and(|owner| valid_pair(game, owner, operation.captor, captive))
        {
            game.systems.npc.captive_escorts.insert(
                captive,
                CaptiveEscort {
                    target: EscortTarget::CaptureSite(camp),
                    ..operation
                },
            );
        }
    }
}

fn find_destination(
    rules: &Ruleset,
    game: &Game,
    observation: &Observation,
    areas: &[Option<PlotId>],
    operation: CaptiveEscort,
) -> Option<EscortTarget> {
    let origin = operation.target.plot();
    let area = areas.get(origin.index()).copied().flatten()?;
    let current = game.units.get(operation.captor)?.plot;
    let mut camps: Vec<_> = game
        .world
        .camps
        .keys()
        .copied()
        .filter(|camp| {
            areas[camp.index()] == Some(area) && observation.known_tiles.contains_key(camp)
        })
        .collect();
    camps.sort_unstable_by_key(|&camp| {
        let previous = matches!(operation.target, EscortTarget::Outpost { camp: target, .. } if target == camp);
        (!previous, game.board.distance(origin, camp).unwrap(), camp)
    });
    for camp in camps {
        let path_length = |destination| {
            if current == destination {
                Some(0)
            } else {
                crate::unit_orders::plan_move_to(rules, observation, operation.captor, destination)
                    .map(|route| route.len())
            }
        };
        if let EscortTarget::Outpost {
            camp: previous,
            destination,
        } = operation.target
            && previous == camp
            && path_length(destination).is_some()
        {
            return Some(operation.target);
        }
        // The garrison may occupy the military slot on the Outpost itself.
        // An adjacent delivery tile lets the existing formation stack normally.
        let neighbors = game.board.neighbors(camp);
        let best = std::iter::once(camp)
            .chain(neighbors)
            .filter(|&plot| observation.known_tiles.contains_key(&plot))
            .filter_map(|destination| {
                let steps = path_length(destination)?;
                Some((destination != camp, steps, destination))
            })
            .min();
        if let Some((_, _, destination)) = best {
            return Some(EscortTarget::Outpost { camp, destination });
        }
    }
    None
}

pub(crate) fn advance_captive_escorts(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    if game.systems.npc.captive_escorts.is_empty() || barbarian(game) != Some(actor) {
        return;
    }
    let (areas, _) = camp_placement::landmasses(&game.board);
    let operations = game.systems.npc.captive_escorts.clone();
    for (captive, operation) in operations {
        let formed = valid_pair(game, actor, operation.captor, captive)
            && (tactics::reciprocal_escort(rules, game, captive) == Some(operation.captor)
                || tactics::form_captive_escort(rules, game, operation.captor, captive));
        let target = formed
            .then(|| crate::visibility::observe_movement(rules, game, actor).ok())
            .flatten()
            .and_then(|observation| find_destination(rules, game, &observation, &areas, operation));
        if let Some(target) = target {
            if target != operation.target
                && let Some(captor) = game.units.get_mut(operation.captor)
            {
                captor.resume_attention();
            }
            game.systems
                .npc
                .captive_escorts
                .get_mut(&captive)
                .unwrap()
                .target = target;
        } else {
            finish(rules, game, captive, operation);
        }
    }
    reconcile_captive_escorts(rules, game);
}
