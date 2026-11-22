//! Documented combat contexts, separate from the simulator's approximate damage formula.
use crate::{
    ids::*,
    model::*,
    query::{OccupancyLayer, is_water},
    rules::{Domain, Ruleset, UnitClass},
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

fn adjacency_unlocked(game: &Game, owner: PlayerId) -> bool {
    let Some(player) = game.players.get(owner) else {
        return false;
    };
    let researched = |p: &Player| p.civics.contains("military_tradition");
    if player.kind != PlayerKind::Barbarian {
        return researched(player);
    }
    let mut majors = 0usize;
    let mut unlocked = 0;
    for (_, player) in game.players.iter() {
        if player.alive && player.kind == PlayerKind::Major {
            majors += 1;
            unlocked += usize::from(researched(player));
        }
    }
    majors != 0 && unlocked >= majors.div_ceil(2)
}

fn defensible_site(rules: &Ruleset, game: &Game, plot: PlotId) -> bool {
    game.board.get(plot).is_some_and(|tile| {
        tile.city.is_some()
            || tile
                .district
                .and_then(|id| game.districts.get(id))
                .is_some_and(|district| {
                    crate::production::district_operational(district)
                        && rules
                            .districts
                            .get(district.kind.as_str())
                            .is_some_and(|d| d.defensible)
                })
    })
}

fn combat_layer(rules: &Ruleset, unit: &Unit) -> Option<OccupancyLayer> {
    OccupancyLayer::for_unit(rules, &unit.kind, unit.embarked)
        .filter(|layer| layer.is_surface_combat())
}

fn contributor_layer(rules: &Ruleset, game: &Game, unit: &Unit) -> Option<OccupancyLayer> {
    let layer = combat_layer(rules, unit)?;
    let tile = game.board.get(unit.plot)?;
    let water = is_water(tile);
    let valid = match layer {
        OccupancyLayer::LandCombat => {
            !water
                || rules.units[unit.kind.as_str()].class == UnitClass::GiantDeathRobot
                || crate::bridges::deck(rules, game, unit.plot)
        }
        OccupancyLayer::NavalCombat => {
            water || tile.city.is_some() || crate::canals::naval_passage(rules, game, unit.plot)
        }
        OccupancyLayer::EmbarkedCombat => water,
        _ => false,
    };
    valid.then_some(layer)
}

fn adjacency_edge(
    rules: &Ruleset,
    game: &Game,
    from: PlotId,
    source: OccupancyLayer,
    to: PlotId,
    target: OccupancyLayer,
) -> bool {
    use OccupancyLayer::LandCombat;
    match (source, target) {
        (LandCombat, LandCombat) => {
            !(crate::bridges::deck(rules, game, from) || crate::bridges::deck(rules, game, to))
                || crate::bridges::land_edge(rules, game, from, to)
        }
        // An ordinary shoreline connects the two surfaces for combat bonuses.
        (LandCombat, _) | (_, LandCombat) => true,
        _ => crate::canals::naval_edge(rules, game, from, to),
    }
}

/// Military Tradition unlocks +2 per eligible neighbor during surface melee.
pub(super) fn adjacency_modifier(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    ctx: &CombatContext,
) -> i32 {
    use OccupancyLayer::{EmbarkedCombat, NavalCombat};
    if ctx.method != AttackMethod::Melee {
        return 0;
    }
    let Some(enemy) = ctx.unit().and_then(|id| game.units.get(id)) else {
        return 0;
    };
    if defensible_site(rules, game, ctx.to) {
        return 0;
    }
    let Some(unit) = game.units.get(id) else {
        return 0;
    };
    let (Some(layer), Some(enemy_layer)) = (combat_layer(rules, unit), combat_layer(rules, enemy))
    else {
        return 0;
    };
    let flanking = ctx.attacking;
    if (!flanking && layer == EmbarkedCombat && enemy_layer == NavalCombat)
        || !adjacency_unlocked(game, unit.owner)
    {
        return 0;
    }

    let target_layer = if flanking { enemy_layer } else { layer };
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
                && other.hp > 0
                && neighbors.contains(&other.plot)
                && !(flanking
                    && (other.embarked || game.board.is_river_crossing(other.plot, ctx.to)))
                && contributor_layer(rules, game, other).is_some_and(|contributor| {
                    adjacency_edge(rules, game, other.plot, contributor, ctx.to, target_layer)
                })
        })
        .count() as i32;
    if flanking {
        let key = if layer == NavalCombat {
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
