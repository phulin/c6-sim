//! Direct formation recruitment for the approximate simulator.
use crate::{
    ids::CityId,
    model::*,
    rules::{Domain, Ruleset, UnitClass, UnitDef},
    unit_economy::ResourcePayment,
};

pub(crate) mod pricing;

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
    gate_with_city(
        order.formation,
        || rules.units.get_kind(&order.kind),
        |domain| city_gate(rules, game, city, domain, order.formation),
    )
    .map_err(str::to_owned)
}

pub(crate) fn gate_with_city<'a>(
    formation: UnitFormation,
    unit: impl FnOnce() -> Option<&'a UnitDef>,
    check_city: impl FnOnce(Domain) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    if formation == UnitFormation::Single {
        return Ok(());
    }
    let d = unit().ok_or("unknown unit")?;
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
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let available = if stock {
        city_formation_discount_percent(rules, game, city, domain) > 0
    } else {
        crate::ordinary_content::has_building(rules, game, city, facility)
            || domain == Domain::Land && land_formation_facility(rules, game, city)
    };
    if !available {
        return Err(match (stock, naval) {
            (true, true) => "formation requires an intact Seaport",
            (true, false) => "formation requires an intact Military Academy or an operating Ikanda",
            (false, true) => "formation requires operating seaport",
            (false, false) => "formation requires operating military_academy",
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

pub(crate) fn has_formation_discount_building(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    domain: Domain,
) -> bool {
    let facility = match domain {
        Domain::Land => "military_academy",
        Domain::Sea => "seaport",
        Domain::Air => return false,
    };
    if rules.id != crate::content::STOCK_RULESET_ID {
        return crate::ordinary_content::has_building(rules, game, city, facility);
    }
    // This modifier follows the building's own status after its district is completed.
    game.cities
        .get(city)
        .into_iter()
        .flat_map(|city| &city.districts)
        .filter_map(|&district| game.districts.get(district))
        .flat_map(District::intact_buildings)
        .any(|key| {
            crate::civilization::is_kind(
                rules,
                crate::civilization::ContentKind::Building,
                key,
                facility,
            )
        })
}

pub(crate) fn has_ikanda_formation_discount(rules: &Ruleset, game: &Game, city: CityId) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID && land_formation_facility(rules, game, city)
}

pub(crate) fn facility_discount_percent(has_building: bool, has_ikanda: bool) -> i32 {
    (i32::from(has_building) + i32::from(has_ikanda)) * (100 - MILITARY_ACADEMY_RETAINED_PERCENT)
}

pub(crate) fn city_formation_discount_percent(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    domain: Domain,
) -> i32 {
    facility_discount_percent(
        has_formation_discount_building(rules, game, city, domain),
        domain == Domain::Land && has_ikanda_formation_discount(rules, game, city),
    )
}

pub(crate) fn needs_seaport_resource_fact(rules: &Ruleset, order: &UnitOrder) -> bool {
    needs_seaport_resource_fact_with_unit(rules, order.formation, || {
        rules.units.get_kind(&order.kind)
    })
}

pub(crate) fn needs_seaport_resource_fact_with_unit<'a>(
    rules: &Ruleset,
    formation: UnitFormation,
    unit: impl FnOnce() -> Option<&'a UnitDef>,
) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
        && formation != UnitFormation::Single
        && unit().is_some_and(|def| def.domain == Domain::Sea)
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
    authored_resource_cost(d, order, retained, speed_percent, false)
}

fn authored_resource_cost(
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

#[derive(Clone, Copy)]
pub(crate) struct CityResourceTerms {
    pub retained_percent: i32,
    pub has_military_academy: bool,
    pub has_seaport: bool,
    pub has_ikanda: bool,
}

impl CityResourceTerms {
    pub(crate) fn cost(
        self,
        rules: &Ruleset,
        def: &UnitDef,
        order: &UnitOrder,
        speed_percent: u32,
    ) -> Option<ResourcePayment> {
        if rules.id != crate::content::STOCK_RULESET_ID {
            return authored_resource_cost(
                def,
                order,
                self.retained_percent,
                speed_percent,
                self.has_military_academy,
            );
        }

        let mut payment = crate::unit_economy::acquisition_cost_at_speed(def, 100, speed_percent)?;
        let size = i64::from(order.formation.size());
        let mut amount = i64::from(payment.amount) * size;
        if size > 1 {
            let discount = match def.domain {
                Domain::Land => {
                    facility_discount_percent(self.has_military_academy, self.has_ikanda)
                }
                Domain::Sea => facility_discount_percent(self.has_seaport, false),
                Domain::Air => 0,
            };
            amount -= amount * i64::from(discount) / 100;
        }
        // The city fact is 20% only when Magnus has established Black Marketeer.
        if self.retained_percent == 20 {
            amount -= (amount * 204 + 128) / 256;
        }
        payment.amount = amount.clamp(1, i64::from(i32::MAX)) as i32;
        Some(payment)
    }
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

/// Stock city factories restore the ordered rank between registration and training.
pub(crate) fn restore_trained_rank(
    rules: &Ruleset,
    game: &mut Game,
    id: crate::ids::UnitId,
    rank: UnitFormation,
) {
    if rank != UnitFormation::Single {
        crate::tactics::set_formation(rules, game, id, rank.size());
    }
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
