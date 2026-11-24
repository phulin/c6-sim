use super::emit_combat_entry;
use crate::{
    bridges, canals, geography,
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, MainPlotOccupant},
    query,
    rules::{Domain, Ruleset, StockUnitLocationLayer},
    tactics,
};

#[derive(Clone, Copy)]
pub(super) enum Placement {
    Attacker,
    Escort,
    Ordinary,
}

pub(super) fn may_place(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    placement: Placement,
) -> bool {
    let Some(unit) = game.units.get(id).filter(|unit| unit.hp > 0) else {
        return false;
    };
    let Some(tile) = game.board.get(to) else {
        return false;
    };
    let Some(capabilities) = query::movement_capabilities(rules, game, id) else {
        return false;
    };
    let passage = canals::naval_passage(rules, game, to);
    let terrain_allowed = if matches!(placement, Placement::Ordinary) {
        capabilities.domain == Domain::Land && bridges::stock_deck(rules, game, to)
            || query::terrain_entry_allowed_with_passage(&capabilities, tile, passage)
    } else {
        query::step_terrain_entry_allowed(
            &capabilities,
            tile,
            passage,
            bridges::step(rules, game, unit.plot, to),
            unit.embarked,
        )
    };
    if !geography::passable(game, to)
        || !terrain_allowed
        || !query::movement::territorial_entry_allowed(rules, game, id, tile.owner)
        || matches!(placement, Placement::Ordinary)
            && query::movement::enemy_defensible_district(rules, game, unit.owner, to)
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
        Placement::Attacker | Placement::Ordinary => false,
        Placement::Escort => !other_embarked || !unit.embarked,
    })
}

pub(super) fn place(
    rules: &Ruleset,
    game: &mut Game,
    to: PlotId,
    formation: impl IntoIterator<Item = (UnitId, Placement)>,
    already_acted: Option<UnitId>,
) -> Vec<(UnitId, PlotId)> {
    // Each member attempts placement independently with its own validation flags.
    let fortification = tactics::stock_entry_fortification_turns(rules, game, to);
    let mut placed = Vec::new();
    for (member, placement) in formation {
        if !may_place(rules, game, member, to, placement) {
            if matches!(placement, Placement::Ordinary) {
                break;
            }
            continue;
        }
        let unit = game.units.get(member).unwrap();
        let (from, remaining) = (unit.plot, unit.movement);
        if from == to {
            continue;
        }
        if matches!(placement, Placement::Ordinary) {
            // Forced placement retains activity and orders. The new surface
            // can cap the remaining movement if embarkation changes.
            let embarked = bridges::embarked_after(rules, game, unit, to);
            let cap =
                query::movement::truth_transition_cap(rules, game, member, unit, to, embarked);
            let unit = game.units.relocate(member, to).unwrap();
            unit.embarked = embarked;
            unit.movement = cap.map_or(remaining, |cap| remaining.min(cap));
            unit.fortified = false;
        } else {
            if already_acted != Some(member) {
                tactics::update_recovery_after_action(game, member);
            }
            tactics::move_escort(rules, game, member, to, remaining);
        }
        game.units.get_mut(member).unwrap().fortified_turns = fortification;
        placed.push((member, from));
    }
    placed
}

pub(super) fn finish(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    to: PlotId,
    placed: Vec<(UnitId, PlotId)>,
    events: &mut Vec<String>,
) {
    if placed.is_empty() {
        return;
    }
    for (member, from) in placed {
        emit_combat_entry(rules, game, actor, member, from, to, false, events);
    }
    crate::religion::on_unit_moved(rules, game);
}
