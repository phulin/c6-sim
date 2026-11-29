//! Contextual civilization people rules.
use super::*;
use crate::culture::GreatPersonPointRates;
use crate::model::BuildingKind;
use crate::model::DistrictKind;

/// Percentage of the normal gold patronage price. Faith patronage is unaffected.
pub fn gp_patronage_percent(g: &Game, actor: PlayerId, _class: Class) -> i32 {
    if identity(g, actor).is_some_and(|(_, l)| l == Some(LeaderKind::SundiataKeita)) {
        80
    } else {
        100
    }
}

pub(crate) fn stock_gp_recruitment_refund_q8(g: &Game, actor: PlayerId, cost: i32) -> i64 {
    if identity(g, actor).is_some_and(|(_, leader)| leader == Some(LeaderKind::PedroIi)) {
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
    100 + if c == Some(CivilizationKind::Kongo)
        && matches!(class, Class::Artist | Class::Musician | Class::Merchant)
    {
        50
    } else {
        0
    }
}

pub fn gp_recruit(g: &mut Game, actor: PlayerId, class: Class) {
    let Some((c, l)) = identity(g, actor) else {
        return;
    };
    if c == Some(CivilizationKind::Sweden) {
        crate::congress::add_favor(g, actor, 50);
    }
    if l == Some(LeaderKind::ElizabethI)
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
    g.cities.get(id).map_or(0, |city| {
        city_great_person_bonuses(r, g, id, city).amount(class)
    })
}

pub(crate) fn city_great_person_bonuses(
    rules: &Ruleset,
    game: &Game,
    id: CityId,
    city: &City,
) -> GreatPersonPointRates {
    let mut points = GreatPersonPointRates::default();
    let Some(owner) = game.players.get(city.owner) else {
        return points;
    };

    let mut taxis = false;
    let mut nobel_prize = false;
    let mut scottish_enlightenment = false;
    for ability in crate::civilization::abilities(rules, owner) {
        match ability {
            Ability::Rule(Trait::Taxis) => taxis = true,
            Ability::Rule(Trait::NobelPrize) => nobel_prize = true,
            Ability::Rule(Trait::ScottishEnlightenment) => scottish_enlightenment = true,
            _ => {}
        }
    }
    let mut holy_site = false;
    let mut campus = false;
    let mut industrial_zone = false;
    let mut lavra = false;
    let districts = || {
        city.districts
            .iter()
            .filter_map(|id| game.districts.get(*id))
            .filter(|d| crate::production::district_operational(d))
    };
    for district in districts() {
        lavra |= district.kind == DistrictKind::Lavra;
        if taxis || scottish_enlightenment {
            match family(rules, district.kind) {
                DistrictKind::HolySite => holy_site = true,
                DistrictKind::Campus => campus = true,
                DistrictKind::IndustrialZone => industrial_zone = true,
                _ => {}
            }
        }
    }

    if taxis && holy_site {
        points.add(Class::Prophet, 100);
    }
    if nobel_prize {
        if city_building(game, city, BuildingKind::University) {
            points.add(Class::Scientist, 100);
        }
        if city_building(game, city, BuildingKind::Factory) {
            points.add(Class::Engineer, 100);
        }
    }
    if scottish_enlightenment && (campus || industrial_zone) {
        use crate::city_economy::HappinessLevel;
        let happy = match crate::query::happiness(rules, game, id) {
            HappinessLevel::Ecstatic => 200,
            HappinessLevel::Happy => 100,
            _ => 0,
        };
        if campus {
            points.add(Class::Scientist, happy);
        }
        if industrial_zone {
            points.add(Class::Engineer, happy);
        }
    }
    if lavra {
        if city_building(game, city, BuildingKind::Shrine) {
            points.add(Class::Writer, 100);
        }
        if city_building(game, city, BuildingKind::Temple) {
            points.add(Class::Artist, 100);
        }
        if districts().any(|d| d.operating_buildings().any(is_worship)) {
            points.add(Class::Musician, 100);
        }
    }
    points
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
