//! Documented combat contexts, separate from the simulator's approximate damage formula.
use crate::{
    ids::*,
    model::*,
    rules::{Domain, FormationClass, Ruleset, UnitClass, UnitDef},
    tactics::{AttackMethod, CombatContext},
};

fn terrain_defense(game: &Game, plot: PlotId) -> i32 {
    game.board.get(plot).map_or(0, |p| {
        3 * i32::from(p.hills)
            + match p.feature {
                Some(Feature::Woods | Feature::Rainforest) => 3,
                Some(feature) if feature.is_fire_affected() => 3,
                Some(Feature::Marsh | Feature::Floodplains) => -2,
                _ => 0,
            }
    })
}

pub(crate) fn terrain_and_fortification_defense(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    game.units
        .get(id)
        .filter(|unit| {
            rules
                .units
                .get(unit.kind.as_str())
                .is_some_and(|definition| definition.domain != Domain::Air)
        })
        .map_or(0, |unit| {
            terrain_defense(game, unit.plot) + crate::tactics::fortification_bonus(rules, game, id)
        })
}

pub fn class_modifier(rules: &Ruleset, game: &Game, unit: UnitId, enemy: UnitId) -> i32 {
    let Some(a) = game
        .units
        .get(unit)
        .and_then(|u| rules.units.get(u.kind.as_str()))
    else {
        return 0;
    };
    let Some(b) = game
        .units
        .get(enemy)
        .and_then(|u| rules.units.get(u.kind.as_str()))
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

fn base_melee(game: &Game, unit: &Unit, definition: &UnitDef) -> i32 {
    // Religious definitions store theological strength in the melee field.
    if definition.class == UnitClass::Religious {
        return 0;
    }
    crate::diplomacy::unit_melee_override(game, &unit.kind, unit.owner).unwrap_or(definition.melee)
}

pub(super) fn has_physical_combat_strength(game: &Game, unit: &Unit, definition: &UnitDef) -> bool {
    // Every owner era gives embarked military formations positive melee strength.
    let embarked_melee = unit.embarked
        && !matches!(
            definition.formation_class(),
            FormationClass::Civilian | FormationClass::Support
        );
    embarked_melee
        || base_melee(game, unit, definition) > 0
        || definition.ranged > 0
        || definition.bombard > 0
}

fn contributes_to_adjacency(rules: &Ruleset, game: &Game, unit: &Unit, flanking: bool) -> bool {
    let Some(definition) = rules.units.get(unit.kind.as_str()) else {
        return false;
    };
    if flanking && (unit.embarked || definition.domain == Domain::Air) {
        return false;
    }
    has_physical_combat_strength(game, unit, definition)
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
        rules.units.get(unit.kind.as_str()),
        rules.units.get(enemy.kind.as_str()),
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
            && base_melee(game, unit, defender) == 0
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
                && contributes_to_adjacency(rules, game, other, flanking)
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
