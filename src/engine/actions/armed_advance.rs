use super::emit_combat_entry;
use crate::{
    MovementPoints, bridges, canals, geography,
    ids::{PlotId, UnitId},
    model::{Game, MainPlotOccupant, Unit},
    query,
    rules::{Ruleset, StockUnitLocationLayer},
    tactics, visibility,
};

pub(super) fn armed(rules: &Ruleset, game: &Game, unit: &Unit) -> bool {
    rules.units.get_kind(&unit.kind).is_some_and(|definition| {
        super::super::combat_context::has_physical_combat_strength(game, unit, definition)
    })
}

/// Sample the plot before lethal damage removes the selected defender.
pub(super) fn has_room_before_damage(rules: &Ruleset, game: &Game, to: PlotId) -> bool {
    game.units
        .iter()
        .filter(|(_, unit)| unit.plot == to && unit.hp > 0 && armed(rules, game, unit))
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
                && armed(rules, game, unit)
                && visibility::unit_visible(rules, game, actor, id)
        })
}

#[derive(Clone, Copy)]
enum Placement {
    Attacker,
    Escort,
}

fn may_place(rules: &Ruleset, game: &Game, id: UnitId, to: PlotId, placement: Placement) -> bool {
    let Some(unit) = game.units.get(id).filter(|unit| unit.hp > 0) else {
        return false;
    };
    let Some(tile) = game.board.get(to) else {
        return false;
    };
    let Some(capabilities) = query::movement_capabilities(rules, game, id) else {
        return false;
    };
    if !geography::passable(game, to)
        || !query::step_terrain_entry_allowed(
            &capabilities,
            tile,
            canals::naval_passage(rules, game, to),
            bridges::step(rules, game, unit.plot, to),
            unit.embarked,
        )
        || !query::movement::territorial_entry_allowed(rules, game, id, tile.owner)
    {
        return false;
    }

    // Ordinary attack formations and standalone Great People use the main
    // layer. Team-only stock units such as Spies reside on separate layers.
    debug_assert_eq!(
        rules.stock_unit_location_layer(&unit.kind),
        Some(StockUnitLocationLayer::Main)
    );
    let foreign = game
        .main_plot_occupants_in_entry_order(rules, to)
        .into_iter()
        .find_map(|resident| match resident {
            MainPlotOccupant::Unit(id) => game.units.get(id).and_then(|resident| {
                (resident.hp > 0 && resident.owner != unit.owner).then_some(resident.embarked)
            }),
            MainPlotOccupant::GreatPerson(index) => {
                let person = &game.systems.culture.people[index as usize];
                (person.charges > 0 && person.owner != unit.owner).then(|| person.embarked(game))
            }
        });
    foreign.is_none_or(|other_embarked| match placement {
        Placement::Attacker => false,
        Placement::Escort => !other_embarked || !unit.embarked,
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
        |rules, game, unit| !armed(rules, game, unit),
        events,
    );

    // Checked attacks take place in the active player's sight. Each member
    // attempts placement independently with the flags for its combat role.
    let fortification = tactics::stock_entry_fortification_turns(rules, game, to);
    let mut placed = Vec::new();
    for member in formation {
        let placement = if member == id {
            Placement::Attacker
        } else {
            Placement::Escort
        };
        if !may_place(rules, game, member, to, placement) {
            continue;
        }
        let unit = game.units.get(member).unwrap();
        let (from, remaining) = (unit.plot, unit.movement);
        if from == to {
            continue;
        }
        if member != id {
            tactics::update_recovery_after_action(game, member);
        }
        tactics::move_escort(rules, game, member, to, remaining);
        game.units.get_mut(member).unwrap().fortified_turns = fortification;
        placed.push((member, from));
    }
    if placed.is_empty() {
        return;
    }
    for (member, from) in placed {
        emit_combat_entry(rules, game, actor, member, from, to, false, events);
    }
    crate::religion::on_unit_moved(rules, game);
}
