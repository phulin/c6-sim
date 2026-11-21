//! Economy of ordinary repeatable district projects.
use crate::{
    civilization::{self, ContentKind},
    ids::{CityId, PlayerId},
    model::{Game, Player, Production},
    research::ResearchKind,
    rules::{DistrictProjectEconomy, DistrictProjectYield, ProjectDef, Ruleset},
    yields::Yields,
};

/// A project's district must still be usable while it is being produced.
pub(super) fn available(rules: &Ruleset, game: &Game, city: CityId, project: &ProjectDef) -> bool {
    let Some(c) = game.cities.get(city) else {
        return false;
    };
    game.players
        .get(c.owner)
        .is_some_and(|p| crate::query::requirements_met(p, &project.requirements))
        && project.district.as_ref().is_none_or(|family| {
            c.districts.iter().any(|id| {
                game.districts.get(*id).is_some_and(|d| {
                    d.city == city
                        && super::district_operational(d)
                        && civilization::is_kind(rules, ContentKind::District, &d.kind, family)
                })
            })
        })
}

pub(crate) fn active(rules: &Ruleset, game: &Game, city: CityId, key: &str) -> bool {
    selected(game, city) == Some(key)
        && rules
            .projects
            .get(key)
            .is_some_and(|project| available(rules, game, city, project))
}

pub(crate) fn loyalty_pressure(rules: &Ruleset, game: &Game, city: CityId) -> i64 {
    selected(game, city)
        .and_then(|key| rules.projects.get(key))
        .and_then(|project| {
            project
                .loyalty
                .filter(|_| available(rules, game, city, project))
        })
        .map_or(0, |loyalty| i64::from(loyalty.half_pressure_per_citizen))
}

fn selected(game: &Game, city: CityId) -> Option<&str> {
    match game.cities.get(city)?.production.as_ref()? {
        Production::Project(key) => Some(key),
        _ => None,
    }
}

pub(crate) fn recurring_yield(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    project: &ProjectDef,
    base_production: i32,
) -> Yields {
    let Some(conversion) = project
        .district_economy
        .as_ref()
        .and_then(|economy| economy.conversion)
    else {
        return Yields::ZERO;
    };
    if !available(rules, game, city, project) {
        return Yields::ZERO;
    }
    let production = crate::query::production_yield(rules, game, city, base_production).max(0);
    let amount = (i64::from(production) * i64::from(conversion.percent) / 100)
        .min(i64::from(i32::MAX)) as i32;
    let mut yields = Yields::ZERO;
    match conversion.yield_kind {
        DistrictProjectYield::Gold => yields.gold = amount,
        DistrictProjectYield::Science => yields.science = amount,
        DistrictProjectYield::Culture => yields.culture = amount,
        DistrictProjectYield::Faith => yields.faith = amount,
    }
    yields
}

/// Count each known research node once, including repeatable nodes.
fn development(rules: &Ruleset, player: &Player) -> (i64, i64) {
    fn fraction(rules: &Ruleset, player: &Player, kind: ResearchKind) -> (i64, i64) {
        let defs = kind.definitions(rules);
        let completed = defs
            .keys()
            .filter(|key| kind.completed(player, key))
            .count();
        (completed as i64, defs.len().max(1) as i64)
    }
    let tech = fraction(rules, player, ResearchKind::Technology);
    let civic = fraction(rules, player, ResearchKind::Civic);
    if tech.0 * civic.1 >= civic.0 * tech.1 {
        tech
    } else {
        civic
    }
}

pub(crate) fn cost_basis(rules: &Ruleset, player: &Player, base: i32) -> i32 {
    let (completed, total) = development(rules, player);
    // Approximate the reported 25 to 375 Production range with linear progression.
    (i64::from(base) * (total + 14 * completed) / total)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

pub(crate) fn award_points(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    project: &ProjectDef,
) {
    if let Some(economy) = &project.district_economy {
        award_district_points(rules, game, actor, economy);
    } else if let Some(class) = &project.great_person_class {
        crate::culture::earn_person_points(rules, game, actor, class, project.great_person_points);
    }
}

fn award_district_points(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    economy: &DistrictProjectEconomy,
) {
    let Some(player) = game.players.get(actor) else {
        return;
    };
    let (completed, total) = development(rules, player);
    for (&class, &base) in &economy.base_points {
        let base_award = i64::from(base) * (total + 7 * completed) / total;
        let percent = (100 + crate::congress::great_person_percent(game, class.key())).max(0);
        // A whole point becomes 100 fixed-point units. The percentage denominator cancels.
        let points = base_award
            .saturating_mul(i64::from(percent))
            .min(i64::from(i32::MAX)) as i32;
        crate::culture::earn_person_points(rules, game, actor, class.key(), points);
    }
}
