//! Documented combat contexts, separate from the simulator's approximate damage formula.
use crate::{
    ids::*,
    model::*,
    query::unit_base_melee_defense,
    rules::{Domain, FormationClass, Ruleset, UnitClass, UnitDef},
    tactics::{AttackMethod, CombatContext, plot_defense, stock_raw_combat_strengths},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TerrainDefense {
    UnitAttack,
    FortifiedSite,
}

pub(crate) fn terrain_and_fortification_defense(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    source: TerrainDefense,
) -> i32 {
    let Some(unit) = game.units.get(id) else {
        return 0;
    };
    let Some(definition) = rules.units.get_kind(&unit.kind) else {
        return 0;
    };
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let applies = match source {
        TerrainDefense::FortifiedSite if stock => {
            !unit.embarked || definition.can_fight_while_embarked
        }
        _ => definition.domain != Domain::Air,
    };
    if !applies {
        return 0;
    }
    let improvement = if stock || source == TerrainDefense::UnitAttack {
        crate::tactics::fort_defense_bonus(game, unit.plot)
            + crate::diplomacy::special_improvement_defense(game, unit.plot)
    } else {
        0
    };
    plot_defense(game, unit.plot)
        + crate::tactics::fortification_bonus(rules, game, id)
        + improvement
}

pub fn class_modifier(rules: &Ruleset, game: &Game, unit: UnitId, enemy: UnitId) -> i32 {
    let Some(a) = game
        .units
        .get(unit)
        .and_then(|u| rules.units.get_kind(&u.kind))
    else {
        return 0;
    };
    let Some(b) = game
        .units
        .get(enemy)
        .and_then(|u| rules.units.get_kind(&u.kind))
    else {
        return 0;
    };
    match (a.class, b.class) {
        (UnitClass::AntiCavalry, UnitClass::LightCavalry | UnitClass::HeavyCavalry)
            if game.units.get(enemy).is_none_or(|u| u.kind != "war_cart") =>
        {
            10
        }
        (UnitClass::Melee, UnitClass::AntiCavalry) => 5,
        _ => 0,
    }
}

pub(super) fn has_physical_combat_strength(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: &UnitDef,
) -> bool {
    if rules.id == crate::content::STOCK_RULESET_ID {
        return stock_raw_combat_strengths(rules, game, id, unit, definition).is_combat();
    }
    unit_base_melee_defense(game, unit, definition) > 0
        || definition.ranged > 0
        || definition.bombard > 0
}

fn contributes_to_adjacency(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    flanking: bool,
) -> bool {
    let Some(definition) = rules.units.get_kind(&unit.kind) else {
        return false;
    };
    if flanking && (unit.embarked || definition.domain == Domain::Air) {
        return false;
    }
    has_physical_combat_strength(rules, game, id, unit, definition)
}

/// Military Tradition unlocks +2 per eligible neighboring unit in ordinary melee.
pub(super) fn adjacency_modifier(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    ctx: &CombatContext,
) -> i32 {
    if ctx.method != AttackMethod::Melee {
        return 0;
    }
    let Some(unit) = game.units.get(id) else {
        return 0;
    };
    let Some(enemy) = ctx.unit().and_then(|id| game.units.get(id)) else {
        return 0;
    };
    let (Some(own_definition), Some(enemy_definition)) = (
        rules.units.get_kind(&unit.kind),
        rules.units.get_kind(&enemy.kind),
    ) else {
        return 0;
    };
    let flanking = ctx.attacking;
    let defender = if flanking {
        enemy_definition
    } else {
        own_definition
    };
    let defender_formation = defender.formation_class();
    if defender_formation == FormationClass::Civilian
        || own_definition.domain == Domain::Air
        || enemy_definition.domain == Domain::Air
        || (!flanking
            && defender_formation == FormationClass::Support
            && unit_base_melee_defense(game, unit, defender) == 0
            && crate::air::aa_strength(rules, unit) == 0)
        || game
            .players
            .get(unit.owner)
            .is_none_or(|player| !player.civics.contains("military_tradition"))
    {
        return 0;
    }

    let mut neighbor_buffer = [PlotId(0); 6];
    let neighbors = game
        .board
        .geometry()
        .neighbors_into(ctx.to, &mut neighbor_buffer);
    let base = 2 * game
        .units
        .iter()
        .filter(|(other_id, other)| {
            *other_id != id
                && other.owner == unit.owner
                && neighbors.contains(&other.plot)
                && contributes_to_adjacency(rules, game, *other_id, other, flanking)
        })
        .count() as i32;
    if flanking {
        let key = if own_definition.domain == Domain::Sea {
            crate::culture::EmpireBonusKind::NavalFlanking
        } else {
            crate::culture::EmpireBonusKind::LandFlanking
        };
        base * crate::tactics::flanking_multiplier(game, id)
            * crate::civilization::complete::flanking_multiplier(rules, game, id)
            * (100 + crate::culture::empire_bonus(game, unit.owner, key))
            / 100
    } else {
        base * crate::tactics::support_multiplier(game, id)
            * crate::civilization::complete::support_percent(rules, game, id)
            / 100
    }
}
