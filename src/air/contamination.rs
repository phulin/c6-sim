use super::{decision::Facts, *};
use crate::{MovementPoints, content::STOCK_RULESET_ID, engine::workers};

pub(crate) struct Plan {
    unit: UnitId,
    plot: PlotId,
    charge_use: ChargeUse,
}

enum ChargeUse {
    Authored,
    SpendMovement,
    KeepMovement,
    Retire,
}

pub(super) fn allows(rules: &Ruleset, facts: Facts<'_>, id: UnitId) -> bool {
    if rules.id == STOCK_RULESET_ID {
        return facts
            .owned_unit(id)
            .is_some_and(|unit| facts.visible_plots().contains(&unit.plot))
            && stock_unit(rules, facts, id).is_ok();
    }
    facts.owned_unit(id).is_some_and(|unit| {
        unit.hp > 0
            && authored_ready(rules, facts.game, id, unit)
            && facts
                .visible_tile(unit.plot)
                .is_some_and(|tile| tile.owner == Some(facts.actor))
    })
}

fn stock_unit<'a>(rules: &Ruleset, facts: Facts<'a>, id: UnitId) -> Result<&'a Unit, &'static str> {
    let unit = facts
        .owned_unit(id)
        .filter(|unit| unit.hp > 0)
        .ok_or("Clear Contamination requires a living, available unit you own")?;
    if !workers::has_build_charge(rules, unit)
        || facts
            .game
            .systems
            .culture
            .people
            .iter()
            .any(|person| person.location == crate::culture::PersonLocation::Unit(id))
    {
        return Err("Clear Contamination requires a unit with a Build Charge");
    }
    if rules.units.get_kind(&unit.kind).is_none() {
        return Err("Clear Contamination requires a known unit type");
    }
    if unit.movement.is_empty() {
        return Err("Clear Contamination requires remaining Movement");
    }
    if facts.game.board.get(unit.plot).is_none() || !fallout_at(facts.game, unit.plot) {
        return Err("Clear Contamination requires active fallout on the unit's plot");
    }
    if crate::trade::is_active_trader(facts.game, id) {
        return Err("Clear Contamination is unavailable to a unit on an active Trade Route");
    }
    Ok(unit)
}

fn authored_ready(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
    !unit.movement.is_empty()
        && unit.charges > 0
        && !crate::trade::is_active_trader(game, id)
        && workers::capabilities(rules, unit).clean_fallout
        && (game.systems.air.fallout.contains_key(&unit.plot)
            || crate::environment::has_fallout(game, unit.plot))
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
) -> Result<Plan, String> {
    let facts = Facts::borrowed(game, actor, false)
        .filter(|facts| facts.alive())
        .ok_or("unknown or eliminated player")?;
    let (unit, charge_use) = if rules.id == STOCK_RULESET_ID {
        let unit = stock_unit(rules, facts, id)?;
        let charge_use = if unit.charges > 1 {
            ChargeUse::SpendMovement
        } else {
            let stats = crate::query::unescorted_unit_stats(rules, game, id)
                .expect("prepared cleanup unit with a known definition and owner");
            if stats.melee > 0 || stats.ranged > 0 || stats.bombard > 0 {
                ChargeUse::KeepMovement
            } else {
                ChargeUse::Retire
            }
        };
        (unit, charge_use)
    } else {
        let unit = game.units.get(id).ok_or("missing cleanup unit")?;
        if unit.owner != actor
            || !authored_ready(rules, game, id, unit)
            || !game
                .board
                .get(unit.plot)
                .is_some_and(|tile| tile.owner == Some(actor))
        {
            return Err("cleanup requires charged capable worker on owned fallout".into());
        }
        (unit, ChargeUse::Authored)
    };
    Ok(Plan {
        unit: id,
        plot: unit.plot,
        charge_use,
    })
}

pub(crate) fn apply(rules: &Ruleset, game: &mut Game, plan: Plan) -> Vec<String> {
    clear_fallout(game, plan.plot);
    crate::resources::reconcile_luxury_amenities(rules, game);
    if matches!(plan.charge_use, ChargeUse::Authored) {
        workers::consume_charge(rules, game, plan.unit);
        return complete_operation(rules, game, Vec::new());
    }

    let unit = game.units.get_mut(plan.unit).unwrap();
    unit.charges -= 1;
    unit.resume_attention();
    match plan.charge_use {
        ChargeUse::SpendMovement => unit.movement = MovementPoints::ZERO,
        ChargeUse::KeepMovement => {}
        ChargeUse::Retire => {
            crate::lifecycle::remove_unit_with_delayed_owner_slot(rules, game, plan.unit);
        }
        ChargeUse::Authored => unreachable!("authored charge use settled separately"),
    }
    let mut events = vec!["Cleared contamination".into()];
    events.extend(reconcile(rules, game));
    events
}
