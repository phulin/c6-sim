//! Documented combat contexts, separate from the simulator's approximate damage formula.
use crate::{
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass},
};

pub fn terrain_defense(game: &Game, plot: PlotId) -> i32 {
    game.board.get(plot).map_or(0, |p| {
        3 * i32::from(p.hills)
            + match p.feature {
                Some(Feature::Woods | Feature::Rainforest) => 3,
                Some(Feature::Marsh | Feature::Floodplains) => -2,
                _ => 0,
            }
    })
}

pub fn class_modifier(rules: &Ruleset, game: &Game, unit: UnitId, enemy: UnitId) -> i32 {
    let Some(a) = game.units.get(unit).and_then(|u| rules.units.get(&u.kind)) else {
        return 0;
    };
    let Some(b) = game.units.get(enemy).and_then(|u| rules.units.get(&u.kind)) else {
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
fn contributor(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    owner: PlayerId,
    target: PlotId,
    naval: bool,
) -> bool {
    let Some(u) = game.units.get(id) else {
        return false;
    };
    u.owner == owner
        && u.hp > 0
        && !u.embarked
        && game.board.neighbors(target).contains(&u.plot)
        && (naval || !game.board.is_river_crossing(u.plot, target))
        && (!naval || crate::canals::naval_edge(rules, game, u.plot, target))
        && (naval
            || !(crate::bridges::deck(rules, game, u.plot)
                || crate::bridges::deck(rules, game, target))
            || crate::bridges::land_edge(rules, game, u.plot, target))
        && rules.units.get(&u.kind).is_some_and(|d| {
            d.melee > 0
                && d.ranged == 0
                && d.bombard == 0
                && (d.domain == Domain::Sea) == naval
                && d.domain != Domain::Air
        })
}
/// Military Tradition unlocks +2 per other adjacent eligible friendly unit.
pub fn flanking(rules: &Ruleset, game: &Game, id: UnitId, target: PlotId) -> i32 {
    let Some(u) = game.units.get(id) else {
        return 0;
    };
    if !game
        .players
        .get(u.owner)
        .is_some_and(|p| p.civics.contains("military_tradition"))
    {
        return 0;
    }
    let sea = rules
        .units
        .get(&u.kind)
        .is_some_and(|d| d.domain == Domain::Sea);
    let base = 2
        * game
            .units
            .ids()
            .filter(|other| *other != id && contributor(rules, game, *other, u.owner, target, sea))
            .count() as i32
        * crate::tactics::flanking_multiplier(game, id)
        * crate::civilization::complete::flanking_multiplier(rules, game, id);
    let key = if sea {
        crate::culture::EmpireBonusKind::NavalFlanking
    } else {
        crate::culture::EmpireBonusKind::LandFlanking
    };
    base * (100 + crate::culture::empire_bonus(game, u.owner, key)) / 100
}
pub fn support(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let Some(u) = game.units.get(id) else {
        return 0;
    };
    if !game
        .players
        .get(u.owner)
        .is_some_and(|p| p.civics.contains("military_tradition"))
    {
        return 0;
    }
    let sea = rules
        .units
        .get(&u.kind)
        .is_some_and(|d| d.domain == Domain::Sea);
    let base = 2
        * game
            .units
            .ids()
            .filter(|other| *other != id && contributor(rules, game, *other, u.owner, u.plot, sea))
            .count() as i32
        * crate::tactics::support_multiplier(game, id);
    base * crate::civilization::complete::support_percent(rules, game, id) / 100
}
