use super::combat_placement::{self, Placement};
use crate::{
    MovementPoints,
    ids::{PlotId, UnitId},
    model::{Game, Unit},
    query,
    rules::Ruleset,
    tactics, visibility,
};

pub(super) fn armed(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
    rules.units.get_kind(&unit.kind).is_some_and(|definition| {
        super::super::combat_context::has_physical_combat_strength(
            rules, game, id, unit, definition,
        )
    })
}

/// Sample the plot before lethal damage removes the selected defender.
pub(super) fn has_room_before_damage(rules: &Ruleset, game: &Game, to: PlotId) -> bool {
    game.units
        .iter()
        .filter(|(id, unit)| unit.plot == to && unit.hp > 0 && armed(rules, game, *id, unit))
        .nth(1)
        .is_none()
}

fn may_advance(rules: &Ruleset, game: &Game, attacker: &Unit, to: PlotId) -> bool {
    let actor = attacker.owner;
    let layer = rules.stock_unit_location_layer(&attacker.kind);
    // Ordinary physical attack formations use the main layer. The native
    // theological rivalry fallback has no eligible pairing in this layer.
    !query::movement::enemy_defensible_district(rules, game, actor, to)
        && !game.units.iter().any(|(id, unit)| {
            unit.plot == to
                && unit.hp > 0
                && rules.stock_unit_location_layer(&unit.kind) == layer
                && query::at_war(game, actor, unit.owner)
                && armed(rules, game, id, unit)
                && visibility::unit_visible(rules, game, actor, id)
        })
}

pub(super) fn apply(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    to: PlotId,
    cost: MovementPoints,
    initial_budgets: &[(UnitId, MovementPoints)],
    events: &mut Vec<String>,
) {
    let attacker = game.units.get(id).unwrap();
    if !may_advance(rules, game, attacker, to) {
        return;
    }
    let actor = attacker.owner;
    let mut formation = tactics::escort_members(game, id);
    if formation.is_empty() {
        formation.push(id);
    }

    // Charge the formation and resolve hostile residents while every member
    // remains at its origin. A later placement failure retains these effects.
    for &(peer, original_budget) in initial_budgets {
        if formation.contains(&peer)
            && let Some(unit) = game.units.get_mut(peer)
        {
            unit.movement = unit.movement.min(original_budget).spend(cost);
        }
    }
    tactics::resolve_stock_hostile_entry(
        rules,
        game,
        id,
        to,
        None,
        |rules, game, id, unit| !armed(rules, game, id, unit),
        events,
    );

    let members = formation.into_iter().map(|member| {
        let placement = if member == id {
            Placement::Attacker
        } else {
            Placement::Escort
        };
        (member, placement)
    });
    let placed = combat_placement::place(rules, game, to, members, Some(id));
    combat_placement::finish(rules, game, actor, to, placed, events);
}
