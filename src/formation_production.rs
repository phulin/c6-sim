//! Direct formation recruitment for the approximate simulator.
use crate::{
    ids::CityId,
    model::*,
    rules::{Domain, Ruleset, UnitClass, UnitDef},
    unit_economy::ResourcePayment,
};

pub fn orders(kind: impl Into<UnitKind> + Clone) -> impl Iterator<Item = UnitOrder> {
    [
        UnitFormation::Single,
        UnitFormation::CorpsOrFleet,
        UnitFormation::ArmyOrArmada,
    ]
    .into_iter()
    .map(move |formation| UnitOrder::new(kind.clone(), formation))
}
pub fn gate(rules: &Ruleset, game: &Game, city: CityId, order: &UnitOrder) -> Result<(), String> {
    gate_with_city(rules, order, |domain| {
        city_gate(rules, game, city, domain, order.formation)
    })
    .map_err(str::to_owned)
}

pub(crate) fn gate_with_city(
    rules: &Ruleset,
    order: &UnitOrder,
    check_city: impl FnOnce(Domain) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    if order.formation == UnitFormation::Single {
        return Ok(());
    }
    let d = rules.units.get(order.as_str()).ok_or("unknown unit")?;
    if !eligible(d) {
        return Err("unit cannot form a military formation");
    }
    check_city(d.domain)
}

pub(crate) fn city_gate(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    domain: Domain,
    formation: UnitFormation,
) -> Result<(), &'static str> {
    let c = game.cities.get(city).ok_or("unknown city")?;
    let player = game.players.get(c.owner).ok_or("unknown player")?;
    let naval = domain == Domain::Sea;
    if !player
        .civics
        .contains(crate::civilization::complete::formation_civic(
            rules,
            player,
            naval,
            formation.size(),
        ))
    {
        return Err("formation civic not unlocked");
    }
    let facility = if naval { "seaport" } else { "military_academy" };
    if !crate::ordinary_content::has_building(rules, game, city, facility)
        && !(domain == Domain::Land && land_formation_facility(rules, game, city))
    {
        return Err(if naval {
            "formation requires operating seaport"
        } else {
            "formation requires operating military_academy"
        });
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
                    .get(d.kind.as_str())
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
                .get(reward.order.as_str())
                .is_none_or(|d| reward.order.formation != UnitFormation::Single && !eligible(d))
        {
            return Err("invalid pending unit order".into());
        }
    }
    Ok(())
}
