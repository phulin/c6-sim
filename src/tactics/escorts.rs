use super::{Command, UnitTactics, has, military};
use crate::{
    MovementPoints,
    content::STOCK_RULESET_ID,
    ids::{PlayerId, PlotId, UnitId},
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
    anchor_index: usize,
}

impl EscortGroup<'_> {
    /// Anchor-first iteration for movement compatibility checks.
    pub(crate) fn members(self) -> impl Iterator<Item = UnitId> {
        std::iter::once(self.anchor).chain(self.companions.iter().copied())
    }

    pub(crate) fn co_located(
        self,
        origin: PlotId,
        member_plot: impl Fn(UnitId) -> Option<PlotId>,
    ) -> bool {
        self.members().all(|id| member_plot(id) == Some(origin))
    }

    pub(crate) fn ordered_members(self) -> impl Iterator<Item = UnitId> {
        let (before, after) = self.companions.split_at(self.anchor_index);
        before
            .iter()
            .copied()
            .chain(std::iter::once(self.anchor))
            .chain(after.iter().copied())
    }
}

pub(super) fn anchor_first(index: &usize) -> bool {
    *index == 0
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
    let Some(UnitTactics {
        escort: Some(EscortMembership::Anchor { companions }),
        escort_anchor_index: anchor_index,
        ..
    }) = units.get(&anchor)
    else {
        return Err("missing escort anchor");
    };
    if !(1..=2).contains(&companions.len())
        || *anchor_index > companions.len()
        || id != anchor && !companions.contains(&id)
        || companions.iter().enumerate().any(|(index, &peer)| {
            peer == anchor
                || companions[..index].contains(&peer)
                || !units.get(&peer).is_some_and(|state| {
                    state.escort == Some(EscortMembership::Companion { anchor })
                        && state.escort_anchor_index == 0
                })
        })
    {
        return Err("invalid reciprocal escort roster");
    }
    Ok(Some(EscortGroup {
        anchor,
        companions,
        anchor_index: *anchor_index,
    }))
}

pub(crate) fn group(game: &Game, id: UnitId) -> Option<EscortGroup<'_>> {
    group_from(&game.systems.tactics.units, id).ok().flatten()
}

fn membership_slot(rules: &Ruleset, anchor: &Unit, companion: &Unit) -> Option<u8> {
    let m = rules.units.get_kind(&anchor.kind)?;
    let c = rules.units.get_kind(&companion.kind)?;
    if c.domain != Domain::Land
        || matches!(m.domain, Domain::Air)
        || [anchor, companion]
            .iter()
            .any(|unit| unit.kind == "spy" || crate::trade::is_trader(&unit.kind))
    {
        return None;
    }
    match c.class {
        UnitClass::Civilian | UnitClass::Support
            if military(rules, anchor)
                || (m.class != c.class
                    && matches!(m.class, UnitClass::Civilian | UnitClass::Support)) =>
        {
            Some(crate::query::stacking_layer(c.class))
        }
        _ if m.domain == Domain::Sea && military(rules, anchor) && military(rules, companion) => {
            Some(crate::query::stacking_layer(c.class))
        }
        _ => None,
    }
}

fn shares_surface(rules: &Ruleset, anchor: &Unit, embarked: bool, peer_embarked: bool) -> bool {
    match rules
        .units
        .get_kind(&anchor.kind)
        .expect("escort anchor unit definition")
        .domain
    {
        Domain::Land => embarked == peer_embarked,
        Domain::Sea => peer_embarked,
        Domain::Air => false,
    }
}

pub fn escort_compatible(rules: &Ruleset, anchor: &Unit, companion: &Unit) -> bool {
    military(rules, anchor)
        && membership_slot(rules, anchor, companion).is_some()
        && shares_surface(rules, anchor, anchor.embarked, companion.embarked)
}

fn distinct_slots(slots: impl IntoIterator<Item = Option<u8>>) -> bool {
    let mut occupied = 0u8;
    slots.into_iter().all(|slot| {
        let Some(slot) = slot else { return false };
        let bit = 1 << slot;
        let available = occupied & bit == 0;
        occupied |= bit;
        available
    })
}

pub(crate) fn compatible_members<'a>(
    rules: &Ruleset,
    anchor: &Unit,
    embarked: bool,
    companions: impl IntoIterator<Item = (&'a Unit, bool)>,
) -> bool {
    distinct_slots(companions.into_iter().map(|(peer, peer_embarked)| {
        membership_slot(rules, anchor, peer)
            .filter(|_| shares_surface(rules, anchor, embarked, peer_embarked))
    }))
}

pub(super) fn valid_members(rules: &Ruleset, game: &Game, group: EscortGroup<'_>) -> bool {
    let Some(anchor) = game.units.get(group.anchor) else {
        return false;
    };
    distinct_slots(group.companions.iter().map(|&id| {
        let member = game
            .units
            .get(id)
            .filter(|peer| peer.owner == anchor.owner)?;
        membership_slot(rules, anchor, member)
    }))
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

/// Compatibility getter for a co-located two-unit formation.
pub fn reciprocal_escort(rules: &Ruleset, game: &Game, id: UnitId) -> Option<UnitId> {
    let group = active_group(rules, game, id)?;
    (group.companions.len() == 1)
        .then(|| group.members().find(|&member| member != id))
        .flatten()
}

/// All members of the linked formation in insertion order.
pub fn escort_members(game: &Game, id: UnitId) -> Vec<UnitId> {
    group(game, id)
        .map(|group| group.ordered_members().collect())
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

pub(super) struct Link {
    anchor: UnitId,
    newcomer: UnitId,
    incumbent: UnitId,
    selected: UnitId,
    target: UnitId,
    members: Vec<UnitId>,
}

impl Link {
    pub(super) fn prepare<'a>(
        rules: &Ruleset,
        states: &BTreeMap<UnitId, UnitTactics>,
        actor_id: UnitId,
        target_id: UnitId,
        unit: impl Fn(UnitId) -> Option<&'a Unit>,
    ) -> Option<Self> {
        let (actor, target) = unit(actor_id).zip(unit(target_id))?;
        if actor_id == target_id || actor.owner != target.owner || actor.plot != target.plot {
            return None;
        }
        let actor_group = group_from(states, actor_id).ok()?;
        let target_group = group_from(states, target_id).ok()?;
        let actor_class = rules.units.get_kind(&actor.kind)?.class;
        let target_class = rules.units.get_kind(&target.kind)?.class;
        // A singleton Support or Civilian cannot receive the opposite class.
        if target_group.is_none()
            && matches!(
                (actor_class, target_class),
                (UnitClass::Support, UnitClass::Civilian)
                    | (UnitClass::Civilian, UnitClass::Support)
            )
        {
            return None;
        }
        let (group, newcomer, joining) = match (actor_group, target_group) {
            (Some(_), Some(_)) => return None,
            (Some(group), None) => (group, target_id, target),
            (None, Some(group)) => (group, actor_id, actor),
            (None, None) => {
                let anchor = if escort_compatible(rules, actor, target) {
                    actor_id
                } else if escort_compatible(rules, target, actor) {
                    target_id
                } else {
                    return None;
                };
                let newcomer = if anchor == actor_id {
                    target_id
                } else {
                    actor_id
                };
                return Some(Self {
                    anchor,
                    newcomer,
                    incumbent: anchor,
                    selected: actor_id,
                    target: target_id,
                    members: vec![actor_id, target_id],
                });
            }
        };
        if group.companions.len() != 1 {
            return None;
        }
        let mut members: Vec<_> = group.ordered_members().collect();
        let first = unit(members[0])?;
        if first.plot != joining.plot {
            return None;
        }
        let anchor_id = if military(rules, unit(group.anchor)?) {
            group.anchor
        } else {
            newcomer
        };
        let anchor = unit(anchor_id)?;
        members.push(newcomer);
        distinct_slots(
            members
                .iter()
                .copied()
                .filter(|id| *id != anchor_id)
                .map(|id| {
                    let peer = unit(id).filter(|peer| peer.owner == anchor.owner)?;
                    membership_slot(rules, anchor, peer).filter(|_| {
                        anchor.plot != peer.plot
                            || shares_surface(rules, anchor, anchor.embarked, peer.embarked)
                    })
                }),
        )
        .then_some(Self {
            anchor: anchor_id,
            newcomer,
            incumbent: group.anchor,
            selected: actor_id,
            target: target_id,
            members,
        })
    }

    pub(super) fn matches_legacy(&self, military: UnitId, civilian: UnitId) -> bool {
        self.anchor == military && self.newcomer == civilian
    }
}

pub(crate) struct Plan(Order);

enum Order {
    Link(Link),
    Unlink {
        unit: UnitId,
        clear_orders: Option<Vec<UnitId>>,
    },
}

impl Plan {
    pub(super) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        command: &Command,
    ) -> Option<Self> {
        let own = |id| {
            game.units
                .get(id)
                .filter(|unit| unit.owner == actor && unit.hp > 0)
        };
        let (unit, target, requires_anchor) = match *command {
            Command::LinkEscort { military, civilian } => (military, civilian, true),
            Command::LinkEscortFrom { unit, target } => (unit, target, false),
            Command::UnlinkEscort { unit } => {
                own(unit)?;
                return linked(game, unit).then(|| {
                    Self(Order::Unlink {
                        unit,
                        clear_orders: (rules.id != STOCK_RULESET_ID)
                            .then(|| participants(game, unit).collect()),
                    })
                });
            }
            _ => return None,
        };
        let link = Link::prepare(rules, &game.systems.tactics.units, unit, target, |id| {
            own(id).filter(|_| !crate::trade::is_active_trader(game, id))
        })?;
        (!requires_anchor || link.matches_legacy(unit, target)).then_some(Self(Order::Link(link)))
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        match self.0 {
            Order::Link(link) => link.apply(rules, game),
            Order::Unlink {
                unit,
                clear_orders: None,
            } => unlink(rules, game, unit),
            Order::Unlink {
                unit,
                clear_orders: Some(members),
            } => {
                for member in members {
                    game.units.get_mut(member).unwrap().standing_order = StandingOrder::None;
                }
                detach_unit(rules, game, unit);
            }
        }
        super::cleanup(game);
        vec!["tactical action completed".into()]
    }
}

pub(crate) fn lends_movement(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    has(game, id, "escort_mobility")
        || game
            .units
            .get(id)
            .and_then(|u| rules.units.get_kind(&u.kind))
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
    group.movement_allowance(rules, game, |member| {
        if member == id {
            own
        } else {
            individual(member)
        }
    })
}

impl EscortGroup<'_> {
    pub(crate) fn has_moved(self, rules: &Ruleset, game: &Game) -> bool {
        movement_marked(game, self.anchor)
            || self
                .members()
                .any(|id| personal_movement_spent(rules, game, id))
    }

    pub(crate) fn movement_allowance(
        self,
        rules: &Ruleset,
        game: &Game,
        individual: impl Fn(UnitId) -> MovementPoints,
    ) -> MovementPoints {
        let mut slowest = individual(self.anchor);
        let mut provider = lends_movement(rules, game, self.anchor).then_some(slowest);
        for &member in self.companions {
            let movement = individual(member);
            slowest = slowest.min(movement);
            if lends_movement(rules, game, member) {
                provider = Some(provider.map_or(movement, |current| current.max(movement)));
            }
        }
        match provider {
            Some(provider) if rules.id == STOCK_RULESET_ID => slowest.max(provider),
            Some(provider) => provider,
            None => slowest,
        }
    }
}

pub(crate) fn movement_marked(game: &Game, id: UnitId) -> bool {
    game.systems
        .tactics
        .units
        .get(&id)
        .is_some_and(|state| state.escort_has_moved)
}

pub(crate) fn moved_into_zone_of_control(game: &Game, id: UnitId) -> bool {
    let anchor = group(game, id).map_or(id, |group| group.anchor);
    game.systems
        .tactics
        .units
        .get(&anchor)
        .is_some_and(|state| state.moved_into_zone_of_control)
}

pub(crate) fn set_zone_of_control_stop(game: &mut Game, id: UnitId, stopped: bool) {
    let anchor = group(game, id).map_or(id, |group| group.anchor);
    if stopped {
        game.systems
            .tactics
            .units
            .entry(anchor)
            .or_default()
            .moved_into_zone_of_control = true;
    } else if let Some(state) = game.systems.tactics.units.get_mut(&anchor) {
        state.moved_into_zone_of_control = false;
    }
}

fn personal_movement_spent(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    game.units
        .get(id)
        .is_some_and(|unit| unit.movement < crate::readiness::individual_allowance(rules, game, id))
}

fn set_movement_mark(game: &mut Game, id: UnitId, moved: bool) {
    if moved {
        game.systems
            .tactics
            .units
            .entry(id)
            .or_default()
            .escort_has_moved = true;
    } else if let Some(state) = game.systems.tactics.units.get_mut(&id) {
        state.escort_has_moved = false;
    }
}

pub(crate) fn mark_movement(rules: &Ruleset, game: &mut Game, id: UnitId) {
    if rules.id == STOCK_RULESET_ID {
        set_movement_mark(game, group(game, id).map_or(id, |group| group.anchor), true);
    }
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

fn set_group(game: &mut Game, anchor: UnitId, members: Vec<UnitId>) {
    let anchor_index = members.iter().position(|&member| member == anchor).unwrap();
    let companions: Vec<_> = members
        .into_iter()
        .filter(|&member| member != anchor)
        .collect();
    let units = &mut game.systems.tactics.units;
    for &peer in &companions {
        let state = units.entry(peer).or_default();
        state.escort = Some(EscortMembership::Companion { anchor });
        state.escort_anchor_index = 0;
        state.escort_has_moved = false;
        state.moved_into_zone_of_control = false;
    }
    let state = units.entry(anchor).or_default();
    state.escort = Some(EscortMembership::Anchor { companions });
    state.escort_anchor_index = anchor_index;
}

impl Link {
    pub(super) fn apply(self, rules: &Ruleset, game: &mut Game) {
        let Self {
            anchor,
            newcomer,
            incumbent,
            selected,
            target,
            members,
        } = self;
        if rules.id == STOCK_RULESET_ID {
            let retained = group(game, incumbent);
            let stopped =
                moved_into_zone_of_control(game, retained.map_or(selected, |group| group.anchor));
            let moved = retained.map_or_else(
                || {
                    movement_marked(game, selected)
                        || personal_movement_spent(rules, game, selected)
                        || personal_movement_spent(rules, game, target)
                },
                |group| {
                    group.has_moved(rules, game) || personal_movement_spent(rules, game, newcomer)
                },
            );
            for member in [selected, target] {
                game.units.get_mut(member).unwrap().resume_attention();
            }
            set_group(game, anchor, members);
            set_movement_mark(game, anchor, moved);
            set_zone_of_control_stop(game, anchor, stopped);
            return;
        }
        let original = active_group(rules, game, incumbent);
        let already_linked = original.is_some();
        let original_provider = original.and_then(|group| movement_provider(rules, game, group));
        let mut previous = crate::query::escort_allowances(rules, game, incumbent);
        previous.extend(crate::query::escort_allowances(rules, game, newcomer));
        for &member in &members {
            game.units.get_mut(member).unwrap().standing_order = StandingOrder::None;
        }
        set_group(game, anchor, members);

        let provider = active_group(rules, game, anchor)
            .and_then(|group| movement_provider(rules, game, group));
        match (already_linked, provider) {
            (false, Some(_)) => lend_movement(rules, game, anchor, None),
            (_, None) => crate::query::reconcile_escort_allowances(rules, game, previous),
            (true, Some(provider)) if Some(provider) == original_provider => {
                lend_movement(rules, game, anchor, Some(newcomer));
            }
            (true, Some(_)) => crate::query::reconcile_escort_allowances(rules, game, previous),
        }
    }
}

pub(super) fn loan_after_promotion(rules: &Ruleset, game: &mut Game, id: UnitId) {
    if rules.id != STOCK_RULESET_ID && game.units.get(id).is_some_and(|u| !u.movement.is_empty()) {
        lend_movement(rules, game, id, None);
    }
}

fn clear_member(game: &mut Game, id: UnitId) {
    let state = game.systems.tactics.units.get_mut(&id).unwrap();
    state.escort = None;
    state.escort_anchor_index = 0;
    state.escort_has_moved = false;
    state.moved_into_zone_of_control = false;
}

pub(super) fn unlink(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let Some(group) = group(game, id) else { return };
    let mut anchor = group.anchor;
    let stock = rules.id == STOCK_RULESET_ID;
    let moved = stock && group.has_moved(rules, game);
    let stopped = stock && moved_into_zone_of_control(game, id);
    let remaining: Vec<_> = group
        .ordered_members()
        .filter(|&member| member != id)
        .collect();
    clear_member(game, id);
    if let [peer] = remaining.as_slice() {
        clear_member(game, *peer);
        anchor = *peer;
    } else {
        if id == anchor {
            anchor = remaining
                .iter()
                .copied()
                .find(|&peer| {
                    game.units
                        .get(peer)
                        .is_some_and(|unit| military(rules, unit))
                })
                .unwrap_or(remaining[0]);
        }
        set_group(game, anchor, remaining);
    }
    set_movement_mark(game, anchor, moved);
    set_zone_of_control_stop(game, anchor, stopped);
}

pub fn detach_unit(rules: &Ruleset, game: &mut Game, id: UnitId) {
    if !linked(game, id) {
        return;
    }
    let previous = crate::query::escort_allowances(rules, game, id);
    let members: Vec<_> = participants(game, id).collect();
    unlink(rules, game, id);
    for member in members {
        if let Some(unit) = game.units.get_mut(member)
            && unit.standing_order.automates_movement()
        {
            unit.standing_order = StandingOrder::None;
        }
    }
    crate::query::reconcile_escort_allowances(rules, game, previous);
}

pub(super) fn detach_formation_target(rules: &Ruleset, game: &mut Game, id: UnitId) {
    if linked(game, id) {
        let previous = crate::query::escort_allowances(rules, game, id);
        unlink(rules, game, id);
        crate::query::reconcile_escort_allowances(rules, game, previous);
    }
}

pub(super) fn clear_invalid(game: &mut Game) {
    // Placement can leave a formation split across plots.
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
                        .is_some_and(|unit| unit.owner == anchor.owner)
                })
            });
            (!valid).then_some(id)
        })
        .collect();
    for id in invalid {
        clear_member(game, id);
    }
}
