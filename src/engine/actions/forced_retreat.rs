use super::super::defeat::Killer;
use super::{
    armed_advance,
    combat_placement::{self, Placement},
};
use crate::{
    ids::UnitId, model::Game, query::movement::observed::Facts, rules::Ruleset, tactics,
    unit_orders,
};

/// An obstructed retreat requires another damage roll.
pub(super) struct Blocked;

pub(super) fn try_relocate(
    rules: &Ruleset,
    game: &mut Game,
    killer: &Killer,
    defender: UnitId,
    events: &mut Vec<String>,
) -> Result<(), Blocked> {
    let Some((attacker, original)) = &killer.unit else {
        return Ok(());
    };
    let attacker = *attacker;
    let Some(defending) = game.units.get(defender) else {
        return Ok(());
    };
    let attacking = game.units.get(attacker);
    let from = defending.plot;
    let Some(candidates) =
        tactics::stock_retreat_candidates(game, attacking.map(|unit| unit.plot), from)
    else {
        return Ok(());
    };
    let defender_owner = defending.owner;
    let formation = |game: &Game, unit| {
        let mut members = tactics::escort_members(game, unit);
        if members.is_empty() {
            members.push(unit);
        }
        members.into_iter().map(|id| (id, Placement::Ordinary))
    };
    let defenders = formation(game, defender);
    let facts = Facts {
        game,
        actor: defender_owner,
        player: game.players.get(defender_owner).unwrap(),
    };
    let Some(to) = candidates.into_iter().flatten().find(|&to| {
        defenders
            .clone()
            .all(|(member, request)| combat_placement::may_place(rules, game, member, to, request))
            && unit_orders::plan_move_to_route(rules, facts, false, defender, to, false).is_some()
    }) else {
        return Err(Blocked);
    };
    let attackers = formation(game, attacker);
    let moved_defenders = combat_placement::place(rules, game, to, defenders, None);
    combat_placement::finish(rules, game, defender_owner, to, moved_defenders, events);
    if game.units.get(defender).is_some_and(|unit| unit.plot == to) {
        events.push(format!("Unit {} retreated to {}", defender.0, to.0));
    }
    let moved_attackers = combat_placement::place(rules, game, from, attackers, Some(attacker));
    let can_sweep = if game.units.contains(attacker) {
        tactics::movement_participants(game, attacker).any(|member| {
            game.units.get(member).is_some_and(|unit| {
                unit.hp > 0 && rules.stock_unit_can_capture(&unit.kind) == Some(true)
            })
        })
    } else {
        // Retaliation detaches the attacker before the retreat. Its placement
        // fails, but it still sweeps the original defender plot as a singleton.
        rules.stock_unit_can_capture(&original.kind) == Some(true)
    };
    if can_sweep {
        tactics::resolve_stock_forced_retreat_entry(
            rules,
            game,
            (killer.actor, attacker),
            from,
            |rules, game, id, unit| !armed_advance::armed(rules, game, id, unit),
            events,
        );
    }
    combat_placement::finish(rules, game, killer.actor, from, moved_attackers, events);
    Ok(())
}
