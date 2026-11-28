//! Contextual civilization people rules.
use super::*;
use crate::model::DistrictKind;

/// Percentage of the normal gold patronage price. Faith patronage is unaffected.
pub fn gp_patronage_percent(g: &Game, actor: PlayerId, _class: Class) -> i32 {
    if identity(g, actor).is_some_and(|(_, l)| l == "sundiata_keita") {
        80
    } else {
        100
    }
}

pub(crate) fn stock_gp_recruitment_refund_q8(g: &Game, actor: PlayerId, cost: i32) -> i64 {
    if identity(g, actor).is_some_and(|(_, leader)| leader == "pedro_ii") {
        let refund = (i64::from(cost) * 20) as f32 / 100.0;
        (refund * 256.0).floor() as i64
    } else {
        0
    }
}

pub fn gp_extra_charges(_g: &Game, _actor: PlayerId, _class: Class) -> u32 {
    0
}

pub fn gp_points_percent(g: &Game, actor: PlayerId, class: Class) -> i32 {
    let Some((c, _)) = identity(g, actor) else {
        return 100;
    };
    100 + if c == "kongo" && matches!(class, Class::Artist | Class::Musician | Class::Merchant) {
        50
    } else {
        0
    }
}

pub fn gp_recruit(r: &Ruleset, g: &mut Game, actor: PlayerId, class: Class, cost: i32) {
    let Some((c, l)) = identity(g, actor).map(|(c, l)| (c.to_owned(), l.to_owned())) else {
        return;
    };
    if l == "pedro_ii" && !g.systems.culture.people_effects.stock_timeline_initialized {
        crate::culture::refund_person_points(r, g, actor, class, cost / 5);
    }
    if c == "sweden" {
        crate::congress::add_favor(g, actor, 50);
    }
    if l == "elizabeth_i"
        && class == Class::Admiral
        && !g
            .systems
            .civilization
            .players
            .entry(actor)
            .or_default()
            .admiral_rewarded
    {
        g.systems
            .civilization
            .players
            .entry(actor)
            .or_default()
            .admiral_rewarded = true;
        *g.systems.culture.trade_capacity.entry(actor).or_default() += 2;
    }
}

pub fn gp_city_points(r: &Ruleset, g: &Game, id: CityId, class: Class) -> i32 {
    let Some(c) = g.cities.get(id) else { return 0 };
    let Some(p) = g.players.get(c.owner) else {
        return 0;
    };
    let mut n = 0;
    if has(r, p, Trait::Taxis)
        && class == Class::Prophet
        && c.districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .any(|d| {
                crate::production::district_operational(d)
                    && DistrictKind::from_key(family(r, d.kind.as_str()))
                        == Some(DistrictKind::HolySite)
            })
    {
        n += 100;
    }
    if has(r, p, Trait::NobelPrize) {
        if class == Class::Scientist && city_building(g, c, "university") {
            n += 100;
        }
        if class == Class::Engineer && city_building(g, c, "factory") {
            n += 100;
        }
    }
    if has(r, p, Trait::ScottishEnlightenment) {
        use crate::city_economy::HappinessLevel;
        let happy = match crate::query::happiness(r, g, id) {
            HappinessLevel::Ecstatic => 2,
            HappinessLevel::Happy => 1,
            _ => 0,
        };
        if (class == Class::Scientist
            && c.districts
                .iter()
                .filter_map(|id| g.districts.get(*id))
                .any(|d| {
                    crate::production::district_operational(d)
                        && DistrictKind::from_key(family(r, d.kind.as_str()))
                            == Some(DistrictKind::Campus)
                }))
            || (class == Class::Engineer
                && c.districts
                    .iter()
                    .filter_map(|id| g.districts.get(*id))
                    .any(|d| {
                        crate::production::district_operational(d)
                            && DistrictKind::from_key(family(r, d.kind.as_str()))
                                == Some(DistrictKind::IndustrialZone)
                    }))
        {
            n += happy * 100;
        }
    }
    if c.districts
        .iter()
        .filter_map(|id| g.districts.get(*id))
        .any(|d| crate::production::district_operational(d) && d.kind == DistrictKind::Lavra)
    {
        if class == Class::Writer && city_building(g, c, "shrine") {
            n += 100;
        }
        if class == Class::Artist && city_building(g, c, "temple") {
            n += 100;
        }
        if class == Class::Musician
            && c.districts
                .iter()
                .filter_map(|id| g.districts.get(*id))
                .any(|d| d.operating_buildings().any(|k| is_worship(k)))
        {
            n += 100;
        }
    }
    n
}

pub fn can_earn_person(r: &Ruleset, p: &Player, class: Class) -> bool {
    !(class == Class::Writer && has(r, p, Trait::Mana)
        || class == Class::Prophet && has(r, p, Trait::ReligiousConvert))
}

pub fn can_found_religion(r: &Ruleset, g: &Game, actor: PlayerId) -> bool {
    !owns(r, g, actor, Trait::ReligiousConvert)
}

pub fn can_harvest_resource(r: &Ruleset, p: &Player) -> bool {
    !has(r, p, Trait::Mana)
}
