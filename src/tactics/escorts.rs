use super::{UnitTactics, has, military};
use crate::{
    MovementPoints,
    ids::UnitId,
    model::{Game, StandingOrder, Unit},
    rules::{Domain, Ruleset, UnitClass},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EscortMembership {
    Anchor { companions: Vec<UnitId> },
    Companion { anchor: UnitId },
}

#[derive(Clone, Copy)]
pub(crate) struct EscortGroup<'a> {
    pub anchor: UnitId,
    pub companions: &'a [UnitId],
}

impl EscortGroup<'_> {
    pub(crate) fn members(self) -> impl Iterator<Item = UnitId> {
        std::iter::once(self.anchor).chain(self.companions.iter().copied())
    }
}

pub(crate) fn group_from(
    units: &BTreeMap<UnitId, UnitTactics>,
    id: UnitId,
) -> Result<Option<EscortGroup<'_>>, &'static str> {
    let membership = |id| units.get(&id).and_then(|state| state.escort.as_ref());
    let anchor = match membership(id) {
        Some(EscortMembership::Anchor { .. }) => id,
        Some(EscortMembership::Companion { anchor }) => *anchor,
        None => return Ok(None),
    };
    let Some(EscortMembership::Anchor { companions }) = membership(anchor) else {
        return Err("missing escort anchor");
    };
    if !(1..=2).contains(&companions.len())
        || companions.windows(2).any(|pair| pair[0] >= pair[1])
        || id != anchor && !companions.contains(&id)
        || companions.iter().any(|&peer| {
            peer == anchor || membership(peer) != Some(&EscortMembership::Companion { anchor })
        })
    {
        return Err("invalid reciprocal escort roster");
    }
    Ok(Some(EscortGroup { anchor, companions }))
}

pub(crate) fn group(game: &Game, id: UnitId) -> Option<EscortGroup<'_>> {
    group_from(&game.systems.tactics.units, id).ok().flatten()
}

pub(crate) fn link_slot(
    rules: &Ruleset,
    anchor: &Unit,
    anchor_embarked: bool,
    companion: &Unit,
    companion_embarked: bool,
) -> Option<u8> {
    let m = rules.units.get(&anchor.kind)?;
    let c = rules.units.get(&companion.kind)?;
    if !military(rules, anchor)
        || c.domain != Domain::Land
        || crate::trade::is_trader(&companion.kind)
    {
        return None;
    }
    let slot = match c.class {
        UnitClass::Civilian | UnitClass::Support => crate::query::stacking_layer(c.class),
        _ if m.domain == Domain::Sea && military(rules, companion) => {
            crate::query::stacking_layer(c.class)
        }
        _ => return None,
    };
    match m.domain {
        Domain::Land if anchor_embarked == companion_embarked => Some(slot),
        Domain::Sea if companion_embarked => Some(slot),
        _ => None,
    }
}

pub fn escort_compatible(rules: &Ruleset, anchor: &Unit, companion: &Unit) -> bool {
    link_slot(
        rules,
        anchor,
        anchor.embarked,
        companion,
        companion.embarked,
    )
    .is_some()
}

pub(crate) fn compatible_members<'a>(
    rules: &Ruleset,
    anchor: &Unit,
    embarked: bool,
    companions: impl IntoIterator<Item = (&'a Unit, bool)>,
) -> bool {
    let mut occupied = 0u8;
    companions.into_iter().all(|(peer, peer_embarked)| {
        let Some(slot) = link_slot(rules, anchor, embarked, peer, peer_embarked) else {
            return false;
        };
        let bit = 1 << slot;
        let available = occupied & bit == 0;
        occupied |= bit;
        available
    })
}

pub(crate) fn active_group<'a>(
    rules: &Ruleset,
    game: &'a Game,
    id: UnitId,
) -> Option<EscortGroup<'a>> {
    let group = group(game, id)?;
    let anchor = game.units.get(group.anchor)?;
    (group.companions.iter().all(|&peer| {
        game.units
            .get(peer)
            .is_some_and(|peer| peer.owner == anchor.owner && peer.plot == anchor.plot)
    }) && compatible_members(
        rules,
        anchor,
        anchor.embarked,
        group.companions.iter().map(|&peer| {
            let unit = game.units.get(peer).unwrap();
            (unit, unit.embarked)
        }),
    ))
    .then_some(group)
}

pub(crate) fn linked(game: &Game, id: UnitId) -> bool {
    game.systems
        .tactics
        .units
        .get(&id)
        .is_some_and(|state| state.escort.is_some())
}

/// Compatibility getter for a two-unit formation. Use the full roster for movement.
pub fn escort(game: &Game, id: UnitId) -> Option<UnitId> {
    let group = group(game, id)?;
    (group.companions.len() == 1)
        .then(|| group.members().find(|&member| member != id))
        .flatten()
}

/// Compatibility getter for a valid two-unit formation.
pub fn reciprocal_escort(rules: &Ruleset, game: &Game, id: UnitId) -> Option<UnitId> {
    let group = active_group(rules, game, id)?;
    (group.companions.len() == 1)
        .then(|| group.members().find(|&member| member != id))
        .flatten()
}

/// All members of the linked formation, with its anchor first.
pub fn escort_members(game: &Game, id: UnitId) -> Vec<UnitId> {
    group(game, id)
        .map(|group| group.members().collect())
        .unwrap_or_default()
}

pub(crate) fn participants(game: &Game, id: UnitId) -> impl Iterator<Item = UnitId> {
    let group = group(game, id);
    std::iter::once(id).chain(
        group
            .into_iter()
            .flat_map(EscortGroup::members)
            .filter(move |&peer| peer != id),
    )
}

pub(super) fn can_link<'a>(
    rules: &Ruleset,
    states: &'a BTreeMap<UnitId, UnitTactics>,
    anchor_id: UnitId,
    anchor: &'a Unit,
    companion_id: UnitId,
    companion: &'a Unit,
    unit: impl Fn(UnitId) -> Option<&'a Unit>,
) -> bool {
    if anchor_id == companion_id
        || anchor.owner != companion.owner
        || anchor.plot != companion.plot
        || states
            .get(&companion_id)
            .is_some_and(|state| state.escort.is_some())
    {
        return false;
    }
    let Ok(group) = group_from(states, anchor_id) else {
        return false;
    };
    match group {
        None => escort_compatible(rules, anchor, companion),
        Some(group) if group.anchor == anchor_id && group.companions.len() == 1 => {
            unit(group.companions[0]).is_some_and(|peer| {
                compatible_members(
                    rules,
                    anchor,
                    anchor.embarked,
                    [(peer, peer.embarked), (companion, companion.embarked)],
                )
            })
        }
        _ => false,
    }
}

fn lends_movement(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    has(game, id, "escort_mobility")
        || game
            .units
            .get(id)
            .and_then(|u| rules.units.get(&u.kind))
            .is_some_and(|d| d.escort_mobility)
}

pub(crate) fn shared_movement(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    own: MovementPoints,
    individual: impl Fn(UnitId) -> MovementPoints,
) -> MovementPoints {
    let Some(group) = active_group(rules, game, id) else {
        return own;
    };
    let mut slowest = own;
    let mut provider: Option<MovementPoints> = None;
    for member in group.members() {
        let movement = if member == id {
            own
        } else {
            individual(member)
        };
        slowest = slowest.min(movement);
        if lends_movement(rules, game, member) {
            provider = Some(provider.map_or(movement, |current| current.max(movement)));
        }
    }
    provider.unwrap_or(slowest)
}

fn movement_provider(rules: &Ruleset, game: &Game, group: EscortGroup<'_>) -> Option<UnitId> {
    group
        .members()
        .filter(|&id| lends_movement(rules, game, id))
        .max_by_key(|&id| {
            (
                crate::query::unescorted_unit_stats(rules, game, id)
                    .unwrap()
                    .movement,
                id,
            )
        })
}

/// Lend the provider's remaining allowance. An existing formation spends its
/// previous member budgets even when a new companion joins.
fn lend_movement(rules: &Ruleset, game: &mut Game, id: UnitId, only: Option<UnitId>) {
    let Some(group) = active_group(rules, game, id) else {
        return;
    };
    let Some(provider) = movement_provider(rules, game, group) else {
        return;
    };
    let targets: Vec<_> = group
        .members()
        .filter(|&member| member != provider && only.is_none_or(|target| target == member))
        .collect();
    let source = game.units.get(provider).unwrap();
    let remaining = source.movement;
    let allowance = source.movement_start.unwrap_or_else(|| {
        crate::query::unit_stats(rules, game, provider)
            .unwrap()
            .movement
    });
    for target in targets {
        let unit = game.units.get_mut(target).unwrap();
        unit.movement = remaining;
        unit.movement_start = Some(allowance);
    }
}

pub(super) fn link(rules: &Ruleset, game: &mut Game, anchor: UnitId, companion: UnitId) {
    let original = group(game, anchor);
    let already_linked = original.is_some();
    let original_provider = original.and_then(|group| movement_provider(rules, game, group));
    let mut companions = original
        .map(|group| group.companions.to_vec())
        .unwrap_or_default();
    let mut previous = crate::query::escort_allowances(rules, game, anchor);
    previous.extend(crate::query::escort_allowances(rules, game, companion));
    companions.push(companion);
    companions.sort_unstable();
    for member in std::iter::once(anchor).chain(companions.iter().copied()) {
        game.units.get_mut(member).unwrap().standing_order = StandingOrder::None;
    }
    let units = &mut game.systems.tactics.units;
    units.entry(anchor).or_default().escort = Some(EscortMembership::Anchor { companions });
    units.entry(companion).or_default().escort = Some(EscortMembership::Companion { anchor });

    let updated = group(game, anchor).expect("created escort");
    let provider = movement_provider(rules, game, updated);
    match (already_linked, provider) {
        (false, Some(_)) => lend_movement(rules, game, anchor, None),
        (_, None) => crate::query::reconcile_escort_allowances(rules, game, previous),
        (true, Some(provider)) if Some(provider) == original_provider => {
            lend_movement(rules, game, anchor, Some(companion));
        }
        (true, Some(_)) => crate::query::reconcile_escort_allowances(rules, game, previous),
    }
}

pub(super) fn loan_after_promotion(rules: &Ruleset, game: &mut Game, id: UnitId) {
    if game.units.get(id).is_some_and(|u| !u.movement.is_empty()) {
        lend_movement(rules, game, id, None);
    }
}

pub(super) fn unlink(game: &mut Game, id: UnitId) {
    let Some(group) = group(game, id) else { return };
    let anchor = group.anchor;
    let mut affected = group.members().collect::<Vec<_>>();
    let remaining = group
        .companions
        .iter()
        .copied()
        .find(|&member| member != id);
    if id != anchor && group.companions.len() > 1 {
        game.systems.tactics.units.get_mut(&anchor).unwrap().escort =
            Some(EscortMembership::Anchor {
                companions: vec![remaining.unwrap()],
            });
        affected.retain(|&member| member == id);
    }
    for member in affected {
        game.systems.tactics.units.get_mut(&member).unwrap().escort = None;
    }
}

pub fn detach_unit(rules: &Ruleset, game: &mut Game, id: UnitId) {
    if !linked(game, id) {
        return;
    }
    let previous = crate::query::escort_allowances(rules, game, id);
    let members: Vec<_> = participants(game, id).collect();
    unlink(game, id);
    for member in members {
        if let Some(unit) = game.units.get_mut(member)
            && unit.standing_order.automates_movement()
        {
            unit.standing_order = StandingOrder::None;
        }
    }
    crate::query::reconcile_escort_allowances(rules, game, previous);
}

pub(super) fn clear_invalid(game: &mut Game) {
    // All normal relocations detach before they mutate position. The cleanup
    // also handles externally edited, stale or removed units.
    let units = &game.systems.tactics.units;
    let invalid: Vec<_> = units
        .iter()
        .filter_map(|(&id, state)| {
            state.escort.as_ref()?;
            let valid = group(game, id).is_some_and(|group| {
                let Some(anchor) = game.units.get(group.anchor) else {
                    return false;
                };
                group.members().all(|member| {
                    game.units
                        .get(member)
                        .is_some_and(|unit| unit.plot == anchor.plot && unit.owner == anchor.owner)
                })
            });
            (!valid).then_some(id)
        })
        .collect();
    for id in invalid {
        game.systems.tactics.units.get_mut(&id).unwrap().escort = None;
    }
}
