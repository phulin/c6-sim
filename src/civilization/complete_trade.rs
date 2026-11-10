//! Contextual civilization trade rules.
use super::*;

pub fn trade_capacity_bonus(r: &Ruleset, g: &Game, actor: PlayerId) -> usize {
    let Some(p) = g.players.get(actor) else {
        return 0;
    };
    let mut n = 0;
    if has(r, p, Trait::Nihithaw) && p.technologies.contains("pottery") {
        n += 1;
    }
    if has(r, p, Trait::Satrapies) && p.civics.contains("political_philosophy") {
        n += 1;
    }
    if has(r, p, Trait::SahelMerchants) && golden(g, actor) {
        n += 1;
    }
    if has(r, p, Trait::PortaCerco) {
        n += p
            .met
            .iter()
            .filter(|id| {
                g.players
                    .get(**id)
                    .is_some_and(|p| p.kind == PlayerKind::Major)
            })
            .count();
    }
    if has(r, p, Trait::FounderCarthage) {
        n += g
            .districts
            .iter()
            .filter(|(_, d)| {
                family(r, &d.kind) == "government_plaza"
                    && g.cities.get(d.city).is_some_and(|c| c.owner == actor)
            })
            .count();
    }
    n
}

pub fn trade_allowed(
    r: &Ruleset,
    g: &Game,
    origin: CityId,
    destination: CityId,
) -> Result<(), String> {
    let a = g.cities.get(origin).ok_or("unknown origin")?;
    let b = g.cities.get(destination).ok_or("unknown destination")?;
    if owns(r, g, a.owner, Trait::CasaIndia)
        && (a.owner == b.owner
            || !coastal(g, a.plot)
            || !coastal(g, b.plot)
                && !b
                    .districts
                    .iter()
                    .filter_map(|id| g.districts.get(*id))
                    .any(|d| family(r, &d.kind) == "harbor"))
    {
        return Err("Portuguese routes require an international coastal city or Harbor".into());
    }
    Ok(())
}

pub fn trade_yields(r: &Ruleset, g: &Game, origin: CityId, destination: CityId) -> Yields {
    let Some(a) = g.cities.get(origin) else {
        return Yields::ZERO;
    };
    let Some(b) = g.cities.get(destination) else {
        return Yields::ZERO;
    };
    let Some(p) = g.players.get(a.owner) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    let foreign = a.owner != b.owner;
    let resource_count = a
        .territory
        .iter()
        .filter(|id| g.board.get(**id).is_some_and(|t| t.resource.is_some()))
        .count() as i32;
    if foreign && has(r, p, Trait::AksumiteLegacy) {
        out.faith += 50 * resource_count;
    }
    if has(r, p, Trait::FavorableTerms) {
        let pastures = b
            .territory
            .iter()
            .filter(|id| {
                g.board.get(**id).is_some_and(|t| {
                    t.improvement.as_ref().is_some_and(|i| {
                        !i.pillaged && matches!(i.kind.as_str(), "camp" | "pasture")
                    })
                })
            })
            .count() as i32;
        out += y(pastures, 0, 0, 0, 0, 0);
    }
    if has(r, p, Trait::TreasureFleet)
        && crate::geography::continent(g, a.plot) != crate::geography::continent(g, b.plot)
    {
        out += y(0, 2, 6, 0, 0, 4);
    }
    if has(r, p, Trait::RoadsRome) {
        out.gold += 100
            * i32::from(
                g.systems
                    .civilization
                    .trading_posts
                    .get(&destination)
                    .is_some_and(|ps| ps.contains(&a.owner)),
            );
    }
    if !foreign && has(r, p, Trait::SwordPersia) && a.founder != a.owner {
        out += y(0, 0, 3, 0, 0, 2);
    }
    if has(r, p, Trait::DrakeLegacy)
        && g.players
            .get(b.owner)
            .is_some_and(|p| p.kind == PlayerKind::CityState)
    {
        let n = a
            .districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .filter(|d| r.districts.get(&d.kind).is_some_and(|d| d.specialty))
            .count() as i32;
        out += y(0, 0, 3 * n, 0, 0, 0);
    }
    if has(r, p, Trait::Bakuhan) {
        let districts = b
            .districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .filter(|d| r.districts.get(&d.kind).is_some_and(|d| d.specialty))
            .count() as i32;
        if !foreign {
            out += y(0, 0, 2 * districts, districts, districts, 0);
        }
    }
    out
}

pub fn trade_percent(r: &Ruleset, g: &Game, origin: CityId, destination: CityId) -> i32 {
    let Some(a) = g.cities.get(origin) else {
        return 100;
    };
    let Some(b) = g.cities.get(destination) else {
        return 100;
    };
    let Some(p) = g.players.get(a.owner) else {
        return 100;
    };
    if has(r, p, Trait::CasaIndia) {
        150
    } else if has(r, p, Trait::Bakuhan) && a.owner != b.owner {
        75
    } else {
        100
    }
}
