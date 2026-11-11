//! Home collections for ordinary GS-style museums; exceptional loss is simulator policy.
use super::*;

/// Stock Gathering Storm museums have three slots while operational.
fn museum_capacity(game: &Game, city: CityId) -> Option<u32> {
    building(game, city, "archaeological_museum").then_some(3)
}

/// Shared occupancy semantics for bulk reconciliation and city-local admission.
/// A destroyed work does not occupy a slot; duplicate locations count once.
fn occupied_museum_slots(game: &Game) -> impl Iterator<Item = &Slot> {
    game.systems
        .culture
        .works
        .iter()
        .enumerate()
        .filter_map(|(id, work)| {
            (!game.systems.culture.destroyed_works.contains(&(id as u32))
                && work.location.building == "archaeological_museum"
                && work.location.index < 3)
                .then_some(&work.location)
        })
}

/// Operational museum vacancies, computed without a slot/work cross product.
pub fn museum_vacancies(game: &Game) -> BTreeMap<CityId, u32> {
    let mut result: BTreeMap<_, _> = game
        .cities
        .iter()
        .filter_map(|(id, _)| museum_capacity(game, id).map(|capacity| (id, capacity)))
        .collect();
    let occupied: BTreeSet<_> = occupied_museum_slots(game).collect();
    for location in occupied {
        if let Some(count) = result.get_mut(&location.city) {
            *count = count.saturating_sub(1);
        }
    }
    result
}

/// One-city acquisition preflight. Ordinary cities and already reserved museums
/// return before scanning works; callers may carry the capacity into insertion.
pub(crate) fn archaeologist_recruitment_capacity(game: &Game, city: CityId) -> Option<u32> {
    let capacity = museum_capacity(game, city)?;
    if game
        .systems
        .culture
        .archaeologist_museum
        .iter()
        .any(|(id, home)| {
            *home == city
                && game
                    .units
                    .get(*id)
                    .is_some_and(|u| u.kind == "archaeologist")
        })
    {
        return None;
    }
    let occupied: BTreeSet<_> = occupied_museum_slots(game)
        .filter(|location| location.city == city)
        .collect();
    let vacancies = capacity.saturating_sub(occupied.len() as u32);
    (vacancies > 0).then_some(vacancies)
}

pub fn archaeologist_available(game: &Game, city: CityId) -> bool {
    archaeologist_recruitment_capacity(game, city).is_some()
}

pub fn archaeologist_destination(game: &Game, unit: UnitId, to: &Slot) -> bool {
    game.systems.culture.archaeologist_museum.get(&unit) == Some(&to.city)
        && to.building == "archaeological_museum"
        && to.index < 3
}

/// Called after authoritative mutations and before publishing a decision.
/// Full, lost, pillaged, missing or cross-owner homes retire their deployment.
pub fn reconcile_archaeologists(rules: &Ruleset, game: &mut Game) {
    if game.systems.culture.archaeologist_museum.is_empty() {
        return;
    }
    let vacancies = museum_vacancies(game);
    let bindings = game.systems.culture.archaeologist_museum.clone();
    let mut used = BTreeSet::new();
    for (id, city) in bindings {
        let capacity = vacancies.get(&city).copied().unwrap_or(0);
        let valid = game
            .units
            .get(id)
            .is_some_and(|u| u.kind == "archaeologist" && owned(game, u.owner, city))
            && capacity > 0
            && used.insert(city);
        if valid {
            game.units.get_mut(id).unwrap().charges = capacity;
        } else if game
            .units
            .get(id)
            .is_some_and(|u| u.kind == "archaeologist")
        {
            crate::lifecycle::remove_unit(rules, game, id);
        } else {
            game.systems.culture.archaeologist_museum.remove(&id);
        }
    }
}

/// A city's bindings must survive until retirement, including before city removal
/// clears the culture metadata.
pub(crate) fn retire_city_archaeologists(rules: &Ruleset, game: &mut Game, city: CityId) {
    let ids: Vec<_> = game
        .systems
        .culture
        .archaeologist_museum
        .iter()
        .filter_map(|(id, home)| (*home == city).then_some(*id))
        .collect();
    for id in ids {
        crate::lifecycle::remove_unit(rules, game, id);
    }
}

pub(super) fn validate_archaeologists(game: &Game) -> Vec<String> {
    let vacancies = museum_vacancies(game);
    let mut errors = Vec::new();
    let mut used = BTreeSet::new();
    for (id, unit) in game.units.iter().filter(|(_, u)| u.kind == "archaeologist") {
        let valid = game
            .systems
            .culture
            .archaeologist_museum
            .get(&id)
            .is_some_and(|city| {
                owned(game, unit.owner, *city)
                    && used.insert(*city)
                    && vacancies
                        .get(city)
                        .is_some_and(|n| *n > 0 && *n == unit.charges)
            });
        if !valid {
            errors.push(
                "archaeologist requires a unique operational owned home museum and vacancy charges"
                    .into(),
            );
        }
    }
    for id in game.systems.culture.archaeologist_museum.keys() {
        if !game
            .units
            .get(*id)
            .is_some_and(|u| u.kind == "archaeologist")
        {
            errors.push("stale archaeologist home binding".into());
        }
    }
    errors
}

/// Civic revelation is actor-local; physical visibility remains a separate query gate.
pub fn site_kind_revealed(player: &Player, kind: SiteKind) -> bool {
    player.civics.contains(match kind {
        SiteKind::Antiquity => "natural_history",
        SiteKind::Shipwreck => "cultural_heritage",
    })
}

pub fn site_revealed(game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    game.players
        .get(actor)
        .zip(game.systems.culture.sites.get(&plot))
        .is_some_and(|(player, site)| site_kind_revealed(player, site.kind))
}

pub(super) fn site_kind_for_plot(plot: &Plot) -> Option<SiteKind> {
    if crate::query::is_water(plot) {
        Some(SiteKind::Shipwreck)
    } else if plot.terrain != Terrain::Mountain {
        Some(SiteKind::Antiquity)
    } else {
        None
    }
}

/// Remove a canonical site and prevent its regeneration. Only an occupied site
/// creates a depletion record; callers own extraction rewards or neutral loss.
pub(crate) fn exhaust_site(game: &mut Game, plot: PlotId) -> Option<Site> {
    let site = game.systems.culture.sites.remove(&plot)?;
    game.systems.culture.exhausted_sites.insert(plot);
    Some(site)
}
