//! Direct formation recruitment for the approximate simulator.
use crate::{
    ids::CityId,
    model::*,
    rules::{Domain, Ruleset, UnitClass, UnitDef},
    unit_economy::ResourcePayment,
};

pub fn orders(kind: &str) -> impl Iterator<Item = UnitOrder> + '_ {
    [
        UnitFormation::Single,
        UnitFormation::CorpsOrFleet,
        UnitFormation::ArmyOrArmada,
    ]
    .into_iter()
    .map(move |formation| UnitOrder::new(kind, formation))
}
pub fn gate(rules: &Ruleset, game: &Game, city: CityId, order: &UnitOrder) -> Result<(), String> {
    if order.formation == UnitFormation::Single {
        return Ok(());
    }
    let d = rules.units.get(&order.kind).ok_or("unknown unit")?;
    if !eligible(d) {
        return Err("unit cannot form a military formation".into());
    }
    let c = game.cities.get(city).ok_or("unknown city")?;
    let player = game.players.get(c.owner).ok_or("unknown player")?;
    if !player
        .civics
        .contains(crate::civilization::complete::formation_civic(
            rules,
            player,
            d.domain == Domain::Sea,
            order.formation.size(),
        ))
    {
        return Err("formation civic not unlocked".into());
    }
    let facility = if d.domain == Domain::Sea {
        "seaport"
    } else {
        "military_academy"
    };
    if !crate::ordinary_content::has_building(rules, game, city, facility)
        && !(d.domain == Domain::Land && land_formation_facility(rules, game, city))
    {
        return Err(format!("formation requires operating {facility}"));
    }
    Ok(())
}
pub fn eligible(d: &UnitDef) -> bool {
    d.domain != Domain::Air
        && !matches!(
            d.class,
            UnitClass::Civilian
                | UnitClass::Religious
                | UnitClass::Support
                | UnitClass::GiantDeathRobot
        )
        && d.melee > 0
}
pub fn land_formation_facility(rules: &Ruleset, game: &Game, city: CityId) -> bool {
    game.cities.get(city).is_some_and(|c| {
        c.districts
            .iter()
            .filter_map(|id| game.districts.get(*id))
            .any(|d| {
                rules
                    .districts
                    .get(&d.kind)
                    .is_some_and(|def| def.land_formation_training)
                    && crate::production::district_operational(d)
            })
    })
}
pub fn production_cost(base: i32, order: &UnitOrder) -> i32 {
    (i64::from(base) * i64::from(order.formation.production_percent()) / 100)
        .min(i64::from(i32::MAX)) as i32
}
pub fn purchase_cost(base: i32, order: &UnitOrder) -> i32 {
    base.saturating_mul(i32::from(order.formation.size()))
}

pub(crate) const MILITARY_ACADEMY_RETAINED_PERCENT: i32 = 75;

pub(crate) fn has_military_academy(rules: &Ruleset, game: &Game, city: CityId) -> bool {
    crate::ordinary_content::has_building(rules, game, city, "military_academy")
}

pub fn resource_cost(d: &UnitDef, order: &UnitOrder, retained: i32) -> Option<ResourcePayment> {
    resource_cost_at_speed(d, order, retained, 100)
}

pub fn resource_cost_at_speed(
    d: &UnitDef,
    order: &UnitOrder,
    retained: i32,
    speed_percent: u32,
) -> Option<ResourcePayment> {
    city_resource_cost_at_speed(d, order, retained, speed_percent, false)
}

pub(crate) fn city_resource_cost_at_speed(
    d: &UnitDef,
    order: &UnitOrder,
    retained: i32,
    speed_percent: u32,
    has_academy: bool,
) -> Option<ResourcePayment> {
    let mut payment = crate::unit_economy::acquisition_cost_at_speed(d, retained, speed_percent)?;
    // Stockpile acquisition follows unit count; recurring resource upkeep stays one unit.
    payment.amount = payment
        .amount
        .saturating_mul(i32::from(order.formation.size()));
    if has_academy && d.domain == Domain::Land && order.formation != UnitFormation::Single {
        payment.amount = crate::unit_economy::retained_resource_amount(
            payment.amount,
            MILITARY_ACADEMY_RETAINED_PERCENT,
        );
    }
    Some(payment)
}
pub fn grant(rules: &Ruleset, game: &mut Game, id: crate::ids::UnitId, order: &UnitOrder) {
    let formation = match order.formation {
        UnitFormation::Single => return,
        UnitFormation::CorpsOrFleet => crate::tactics::Formation::CorpsOrFleet,
        UnitFormation::ArmyOrArmada => crate::tactics::Formation::ArmyOrArmada,
    };
    crate::tactics::grant_formation(rules, game, id, formation)
        .expect("validated formation recruitment");
}

/// Reject malformed formation rewards before a snapshot can reach unit creation.
pub fn validate(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for reward in &game.systems.ordinary_content.pending_units {
        if reward.remaining == 0
            || game.players.get(reward.actor).is_none()
            || rules
                .units
                .get(&reward.order.kind)
                .is_none_or(|d| reward.order.formation != UnitFormation::Single && !eligible(d))
        {
            return Err("invalid pending unit order".into());
        }
    }
    Ok(())
}
