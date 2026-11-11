//! Pure abilities of the current installed government, without identity fallbacks.
use crate::{
    ids::{CityId, PlayerId},
    model::Game,
    rules::{GovernmentAbilities, Ruleset},
};

pub(crate) fn abilities<'a>(
    rules: &'a Ruleset,
    game: &Game,
    actor: PlayerId,
) -> Option<&'a GovernmentAbilities> {
    rules
        .governments
        .get(&game.players.get(actor)?.government)
        .map(|g| &g.abilities)
}
pub(crate) fn city_culture(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(a) = abilities(rules, game, c.owner) else {
        return 0;
    };
    if a.culture_per_specialty_district == 0 {
        return 0;
    }
    a.culture_per_specialty_district
        .saturating_mul(crate::ordinary_content::specialty_district_count(rules, game, city) as i32)
}
pub(crate) fn city_production_percent(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(a) = abilities(rules, game, c.owner) else {
        return 0;
    };
    if a.production_percent_per_district == 0 {
        return 0;
    }
    let count = c
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| {
            crate::production::district_operational(d)
                && a.production_districts.iter().any(|kind| {
                    crate::civilization::is_kind(
                        rules,
                        crate::civilization::ContentKind::District,
                        &d.kind,
                        kind,
                    )
                })
        })
        .count() as i32;
    a.production_percent_per_district.saturating_mul(count)
}
pub(crate) fn tourism_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    abilities(rules, game, actor).map_or(0, |a| a.tourism_percent)
}

pub(crate) fn unit_combat_strength(rules: &Ruleset, game: &Game, unit: crate::ids::UnitId) -> i32 {
    let Some(u) = game.units.get(unit) else {
        return 0;
    };
    let Some(def) = rules.units.get(&u.kind) else {
        return 0;
    };
    abilities(rules, game, u.owner)
        .and_then(|a| a.unit_combat.as_ref())
        .filter(|effect| {
            effect.classes.contains(&def.class) && !effect.excluded_units.contains(&u.kind)
        })
        .map_or(0, |effect| effect.strength)
}
