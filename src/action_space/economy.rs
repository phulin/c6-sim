//! City choices use exact owned city/district state and disclosed plot facts.
use super::*;
use crate::{rules::Ruleset, visibility::Observation};
use std::collections::BTreeSet;

pub(super) fn within(o: &Observation, center: PlotId, radius: u32) -> BTreeSet<PlotId> {
    let mut all = BTreeSet::from([center]);
    let mut frontier = all.clone();
    for _ in 0..radius {
        let next = frontier
            .into_iter()
            .flat_map(|p| neighbors(o, p))
            .filter(|p| !all.contains(p))
            .collect::<BTreeSet<_>>();
        all.extend(&next);
        frontier = next;
    }
    all
}
pub(super) fn add_city_economy(out: &mut ActionSpace, rules: &Ruleset, o: &Observation) {
    use crate::city_economy::Command as C;
    let mountains = crate::civilization::traits::can_work_mountains(rules, &o.player);
    let mut known = Vec::new();
    if o.domains.tile_purchases.is_none() {
        super::observe::missing(
            out,
            ActionDomain::CityEconomy,
            "Current tile purchase permissions are missing",
        );
    }
    if o.domains.tile_swaps.is_none() {
        super::observe::missing(
            out,
            ActionDomain::CityEconomy,
            "Current tile swap permissions are missing",
        );
    }
    for (city, view) in &o.cities {
        let Some(c) = &view.owned else {
            continue;
        };
        if c.owner != o.player_id {
            continue;
        }
        if let Some(lots) = o.domains.tile_purchases.as_ref().and_then(|p| p.get(city)) {
            for (plot, assessment) in lots {
                if assessment.cost.is_some_and(|cost| cost <= o.player.gold) {
                    known.push(C::BuyTile {
                        city: *city,
                        plot: *plot,
                    });
                }
            }
        }
        if let Some(plots) = o.domains.tile_swaps.as_ref().and_then(|p| p.get(city)) {
            known.extend(plots.iter().map(|(&plot, &from_city)| C::SwapTile {
                from_city,
                city: *city,
                plot,
            }));
        }
        let state = o.city_economy.cities.get(city);
        let locked = state.map_or(0, |s| s.locked_tiles.len());
        let specialists = state.map_or(0, |s| {
            s.specialists.values().map(|n| u64::from(*n)).sum::<u64>()
        });
        for plot in within(o, c.plot, 3) {
            if plot == c.plot {
                continue;
            }
            if c.territory.contains(&plot)
                && !o
                    .construction
                    .as_ref()
                    .is_some_and(|facts| facts.wonder_sites.contains_key(&plot))
                && o.known_tiles.get(&plot).is_some_and(|t| {
                    crate::query::workable_plot_from_facts_with_rules(
                        rules,
                        o.player_id,
                        t,
                        mountains,
                    )
                })
            {
                let was_locked = state.is_some_and(|s| s.locked_tiles.contains(&plot));
                if was_locked
                    || (locked as u64).saturating_add(specialists) < u64::from(c.population)
                {
                    known.push(C::LockTile {
                        city: *city,
                        plot,
                        locked: !was_locked,
                    });
                }
            }
        }
        for district in &c.districts {
            let Some((_, d)) = o.owned_districts.iter().find(|(id, _)| id == district) else {
                super::observe::missing(
                    out,
                    ActionDomain::CityEconomy,
                    "An owned district snapshot is missing",
                );
                continue;
            };
            let old = state.and_then(|s| s.specialists.get(district)).copied();
            if old.is_some() {
                known.push(C::ClearSpecialistAssignment {
                    city: *city,
                    district: *district,
                });
            }
            let slots = crate::city_economy::specialist_slots_for_district(rules, d);
            if slots == 0 {
                continue;
            }
            let others = state.map_or(0, |s| {
                s.locked_tiles.len() as u64
                    + s.specialists
                        .iter()
                        .filter(|(id, _)| *id != district)
                        .map(|(_, n)| u64::from(*n))
                        .sum::<u64>()
            });
            for count in 0..=slots.min(c.population) {
                if Some(count) != old
                    && others.saturating_add(u64::from(count)) <= u64::from(c.population)
                {
                    known.push(C::AssignSpecialists {
                        city: *city,
                        district: *district,
                        count,
                    });
                }
            }
        }
    }
    if !known.is_empty() {
        out.push(
            ActionFamily::CityEconomy(known),
            Availability::Known,
            vec![],
        );
    }
}
