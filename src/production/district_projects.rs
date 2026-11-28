//! Economy of ordinary repeatable district projects.
use super::{ProductionBank, ProductionWork, mul_q8, percent_q8};
use crate::{
    civilization::{self, ContentKind},
    ids::{CityId, PlayerId},
    model::{Game, Player, Production},
    rules::{DistrictProjectEconomy, DistrictProjectYield, ProjectDef, Ruleset},
    yields::Yields,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ConversionBank {
    gold_q8: i64,
    science_q8: i64,
    culture_q8: i64,
    faith_q8: i64,
}

impl ConversionBank {
    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub(super) fn valid(&self) -> bool {
        [
            self.gold_q8,
            self.science_q8,
            self.culture_q8,
            self.faith_q8,
        ]
        .into_iter()
        .all(|amount| amount >= 0)
    }

    fn yields(self) -> Yields {
        let display = |raw| ProductionWork::from_raw_q8(raw).hundredths();
        Yields {
            gold: display(self.gold_q8),
            science: display(self.science_q8),
            culture: display(self.culture_q8),
            faith: display(self.faith_q8),
            ..Yields::ZERO
        }
    }
}

pub(crate) fn stored_yields(bank: &ProductionBank) -> Yields {
    bank.project_conversion.yields()
}

pub(crate) fn stored_conversion_q8(bank: &ProductionBank, yield_kind: DistrictProjectYield) -> i64 {
    let stored = bank.project_conversion;
    match yield_kind {
        DistrictProjectYield::Gold => stored.gold_q8,
        DistrictProjectYield::Science => stored.science_q8,
        DistrictProjectYield::Culture => stored.culture_q8,
        DistrictProjectYield::Faith => stored.faith_q8,
    }
}

pub(crate) fn reset_conversion(game: &mut Game, city: CityId) {
    game.cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .project_conversion = ConversionBank::default();
}

pub(super) fn accrue(
    bank: &mut ProductionBank,
    project: &ProjectDef,
    raw: ProductionWork,
    cost: ProductionWork,
) {
    let Some(conversion) = project.district_economy.as_ref().and_then(|e| e.conversion) else {
        return;
    };
    let amount = mul_q8(
        raw.min(cost).raw_q8(),
        percent_q8(i64::from(conversion.percent)),
    )
    .max(0);
    let stored = match conversion.yield_kind {
        DistrictProjectYield::Gold => &mut bank.project_conversion.gold_q8,
        DistrictProjectYield::Science => &mut bank.project_conversion.science_q8,
        DistrictProjectYield::Culture => &mut bank.project_conversion.culture_q8,
        DistrictProjectYield::Faith => &mut bank.project_conversion.faith_q8,
    };
    *stored = stored.saturating_add(amount);
}

/// Evaluate a committed project against current research and completed infrastructure.
pub(super) fn can_continue(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    project: &ProjectDef,
) -> bool {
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
                        && super::district_completed(d)
                        && civilization::is_kind(
                            rules,
                            ContentKind::District,
                            d.kind.as_str(),
                            family.as_str(),
                        )
                })
            })
        })
}

pub(crate) fn loyalty_pressure_units(rules: &Ruleset, game: &Game, city: CityId) -> i64 {
    selected(game, city)
        .and_then(|key| rules.projects.get(key))
        .and_then(|project| project.loyalty)
        .map_or(0, |loyalty| {
            i64::from(loyalty.half_pressure_per_citizen) * 128
        })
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
    if !can_continue(rules, game, city, project) {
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

pub(crate) fn cost_basis(rules: &Ruleset, player: &Player, base: i32) -> i32 {
    let progress = i64::from(crate::city_economy::research_progress_percent(
        rules, player,
    ));
    let whole_production = i64::from(base) * (100 + 14 * progress) / 10_000;
    (whole_production.min(i64::from(i32::MAX / 100)) * 100) as i32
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
        crate::culture::award_named_project_person_points(
            rules,
            game,
            actor,
            class,
            project.great_person_points,
        );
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
    let progress = i64::from(crate::city_economy::research_progress_percent(
        rules, player,
    ));
    for (&class, &base) in &economy.base_points {
        let base_award = i64::from(base) * (100 + 7 * progress) / 100;
        let percent = (100 + crate::congress::great_person_percent(game, class.key())).max(0);
        // A whole point becomes 100 fixed-point units. The percentage denominator cancels.
        let points = base_award
            .saturating_mul(i64::from(percent))
            .min(i64::from(i32::MAX)) as i32;
        crate::culture::award_project_person_points(rules, game, actor, class, points);
    }
}
