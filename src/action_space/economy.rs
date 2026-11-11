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
    let discount = crate::ordinary_content::plot_purchase_discount_for_player(rules, &o.player);
    let progress = crate::city_economy::research_progress_percent(rules, &o.player);
    let mountains = crate::civilization::traits::can_work_mountains(rules, &o.player);
    let mut known = Vec::new();
    let mut conditional = Vec::new();
    for (city, view) in &o.cities {
        let Some(c) = &view.owned else {
            continue;
        };
        if c.owner != o.player_id {
            continue;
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
            let connected = neighbors(o, plot).iter().any(|p| {
                c.territory.contains(p)
                    && o.known_tiles
                        .get(p)
                        .is_some_and(|t| t.owner == Some(o.player_id))
            });
            let eligible = o.known_tiles.get(&plot).is_none_or(|t| {
                t.owner.is_none() && t.city.is_none() && t.district.is_none() && t.wonder.is_none()
            });
            if connected
                && eligible
                && let Some(distance) = distance(o, c.plot, plot)
            {
                let cost = crate::city_economy::tile_cost_for_facts(
                    progress,
                    distance,
                    state.map_or(0, |s| s.purchased_tiles),
                    discount,
                );
                if o.player.gold >= cost {
                    let command = C::BuyTile { city: *city, plot };
                    if o.visible.contains(&plot) && o.known_tiles.contains_key(&plot) {
                        known.push(command);
                    } else {
                        conditional.push(command);
                    }
                }
            }
            if c.territory.contains(&plot)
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
            let slots =
                crate::city_economy::specialist_slots_for_district(rules, d).min(c.population);
            let old = state
                .and_then(|s| s.specialists.get(district))
                .copied()
                .unwrap_or(0);
            let others = state.map_or(0, |s| {
                s.locked_tiles.len() as u64
                    + s.specialists
                        .iter()
                        .filter(|(id, _)| *id != district)
                        .map(|(_, n)| u64::from(*n))
                        .sum::<u64>()
            });
            for count in 0..=slots {
                if count != old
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
    if !conditional.is_empty() {
        out.push(
            ActionFamily::CityEconomy(conditional),
            Availability::Conditional {
                reason: "Tile ownership or development may have changed outside current sight"
                    .into(),
            },
            vec![],
        );
    }
}
