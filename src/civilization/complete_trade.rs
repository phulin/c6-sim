//! Contextual civilization trade rules.
use super::*;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;

pub fn trade_capacity_bonus(r: &Ruleset, g: &Game, actor: PlayerId) -> usize {
    let Some(p) = g.players.get(actor) else {
        return 0;
    };
    let history = g.systems.civilization.players.get(&actor);
    let mut n = history.map_or(0, |h| {
        usize::from(h.retired_generals.contains(&Comandante::AntonioNarino))
    });
    if has(r, p, Trait::SahelMerchants) {
        n += history.map_or(0, |h| h.golden_eras.len());
    }
    if has(r, p, Trait::PaxBritannica) {
        n += history.map_or(0, |h| h.settled_continents.len());
    }
    if has(r, p, Trait::Nihithaw)
        && p.technologies
            .contains(&crate::research::membership::TechnologyId::Pottery)
    {
        n += 1;
    }
    if has(r, p, Trait::Satrapies)
        && p.civics
            .contains(&crate::research::membership::CivicId::PoliticalPhilosophy)
    {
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
                crate::production::district_completed(d)
                    && crate::ordinary_content::government_plaza_district(r, d.kind)
                    && g.cities.get(d.city).is_some_and(|c| c.owner == actor)
            })
            .map(|(_, d)| {
                // Completion capacity persists while installed, including pillage.
                1 + d
                    .buildings
                    .installed()
                    .filter(|key| {
                        r.buildings.get(*key).is_some_and(|b| {
                            crate::ordinary_content::government_plaza_district(r, b.district)
                        })
                    })
                    .count()
            })
            .sum::<usize>();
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
                    .any(|d| family(r, d.kind) == DistrictKind::Harbor))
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
    if has(r, p, Trait::TreasureFleet)
        && crate::geography::continent(g, a.plot)
            .zip(crate::geography::continent(g, b.plot))
            .is_some_and(|(a, b)| a != b)
    {
        out += y(0, 2, 6, 0, 0, 4);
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
            .filter(|d| r.districts.get(d.kind).is_some_and(|d| d.specialty))
            .count() as i32;
        out += y(0, 0, 3 * n, 0, 0, 0);
    }
    if has(r, p, Trait::Bakuhan) {
        let districts = b
            .districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .filter(|d| r.districts.get(d.kind).is_some_and(|d| d.specialty))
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

/// Additive leader contributions, before the origin's route multipliers.
/// Flat outgoing catalog abilities remain in the ordinary trade hook.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RouteTraitYields {
    pub origin: Yields,
    pub destination: Yields,
    /// False only when an origin estimate omitted potentially relevant facts.
    pub origin_complete: bool,
}

/// Assess both endpoints together. A viewer uses currently visible improvements
/// only; hidden destination infrastructure must not become a preview oracle.
pub fn bilateral_trade_yields(
    r: &Ruleset,
    g: &Game,
    origin: CityId,
    destination: CityId,
    viewer: Option<PlayerId>,
) -> RouteTraitYields {
    let mut out = RouteTraitYields {
        origin_complete: true,
        ..RouteTraitYields::default()
    };
    let (Some(a), Some(b)) = (g.cities.get(origin), g.cities.get(destination)) else {
        return out;
    };
    let (Some(sender), Some(recipient)) = (g.players.get(a.owner), g.players.get(b.owner)) else {
        return out;
    };
    let foreign = a.owner != b.owner;
    if has(r, sender, Trait::FavorableTerms) || has(r, recipient, Trait::FavorableTerms) {
        if has(r, sender, Trait::FavorableTerms) {
            out.origin_complete = viewer.is_none_or(|observer| {
                observer == b.owner
                    || g.players
                        .get(observer)
                        .is_some_and(|p| b.territory.iter().all(|id| p.visible.contains(id)))
            });
        }
        let count = b
            .territory
            .iter()
            .filter(|id| {
                // Owned cities are authoritative. Remote hidden infrastructure is
                // omitted, even when its last-seen tile remains in memory.
                let visible = viewer.is_none_or(|observer| {
                    observer == b.owner
                        || g.players
                            .get(observer)
                            .is_some_and(|p| p.visible.contains(*id))
                });
                visible
                    && g.board.get(**id).is_some_and(|t| {
                        t.owner == Some(b.owner)
                            && t.improvement.as_ref().is_some_and(|i| {
                                !i.pillaged
                                    && matches!(
                                        i.kind,
                                        ImprovementKind::Camp | ImprovementKind::Pasture
                                    )
                            })
                    })
            })
            .count() as i32;
        if has(r, sender, Trait::FavorableTerms) {
            out.origin.food += 100 * count;
        }
        if has(r, recipient, Trait::FavorableTerms) {
            out.destination.gold += 100 * count;
        }
    }
    let grants = |definition: &crate::rules::ImprovementDef| {
        definition
            .destination_route_yields
            .as_ref()
            .filter(|grant| {
                (!grant.foreign_only || foreign)
                    && grant
                        .origin_trait
                        .is_none_or(|ability| has(r, sender, ability))
            })
            .map(|grant| grant.yields)
    };
    if r.improvements
        .values()
        .any(|definition| grants(definition).is_some())
    {
        out.origin_complete &= viewer.is_none_or(|observer| {
            observer == b.owner
                || g.players
                    .get(observer)
                    .is_some_and(|p| b.territory.iter().all(|id| p.visible.contains(id)))
        });
        for id in &b.territory {
            let visible = viewer.is_none_or(|observer| {
                observer == b.owner
                    || g.players
                        .get(observer)
                        .is_some_and(|p| p.visible.contains(id))
            });
            if visible
                && let Some(tile) = g.board.get(*id)
                && tile.owner == Some(b.owner)
                && let Some(improvement) = tile.improvement.as_ref().filter(|i| !i.pillaged)
                && let Some(definition) = r.improvements.get(improvement.kind)
            {
                out.origin += grants(definition).unwrap_or(Yields::ZERO);
            }
        }
    }
    if foreign && has(r, recipient, Trait::MediterraneanBride) {
        out.origin.food += 200;
        out.destination.gold += 200;
    }
    if foreign && has(r, recipient, Trait::RadioOranje) {
        out.destination.culture += 200;
    }
    out
}
