//! Disclosed route endpoints and exact owned capacity. Hidden route terrain is
//! never consulted to suppress a destination.
use super::*;
use crate::{
    civilization::{
        ContentKind,
        traits::{Trait, has},
    },
    model::{PlayerKind, Terrain},
    rules::Ruleset,
    visibility::Observation,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn add_trade(out: &mut ActionSpace, rules: &Ruleset, o: &Observation) {
    use crate::trade::Command as C;
    let Some(view) = &o.domains.trade else {
        super::observe::missing(
            out,
            ActionDomain::Trade,
            "Owned route and capacity context was not requested",
        );
        return;
    };
    let capacity = match view.capacity {
        Some(n) => Some(n),
        None => {
            super::observe::missing(
                out,
                ActionDomain::Trade,
                "Owned total trade capacity is unknown",
            );
            None
        }
    };
    let active = BTreeSet::from_iter(view.routes.iter().map(|r| r.trader));
    let own_routes = view
        .routes
        .iter()
        .filter(|r| r.owner == o.player_id)
        .collect::<Vec<_>>();
    let mut destinations = BTreeMap::new();
    for (plot, tile) in &o.known_tiles {
        if let Some(city) = tile.city {
            destinations.insert(city, (*plot, tile.owner));
        }
    }
    for (city, c) in &o.cities {
        destinations.insert(*city, (c.plot, Some(c.owner)));
    }
    let portugal = has(rules, &o.player, Trait::CasaIndia);
    let mut known = Vec::new();
    let mut conditional = Vec::new();
    for (trader, u) in &o.units {
        let Some(own) = &u.owned else {
            continue;
        };
        if own.owner != o.player_id
            || own.kind != "trader"
            || own.movement.is_empty()
            || active.contains(trader)
        {
            continue;
        }
        let Some((from, origin)) = o
            .cities
            .iter()
            .find(|(_, c)| c.owner == o.player_id && c.owned.is_some() && c.plot == own.plot)
        else {
            continue;
        };
        for (city, c) in &o.cities {
            if city != from && c.owned.is_some() && c.owner == o.player_id {
                known.push(C::ChangeOrigin {
                    trader: *trader,
                    city: *city,
                });
            }
        }
        if o.player.kind != PlayerKind::Major || capacity.is_none_or(|n| own_routes.len() >= n) {
            continue;
        }
        if portugal && coast_status(o, origin.plot) == Some(false) {
            continue;
        }
        for (destination, (plot, owner)) in &destinations {
            if destination == from
                || own_routes.iter().any(|r| {
                    r.owned
                        .as_ref()
                        .is_some_and(|r| r.origin == *from && r.destination == *destination)
                })
            {
                continue;
            }
            if owner.is_some_and(|owner| {
                owner != o.player_id
                    && o.known_players
                        .get(&owner)
                        .is_some_and(|p| p.at_war || !p.alive)
            }) {
                continue;
            }
            if let Some(owner) = owner {
                if *owner != o.player_id && !o.player.met.contains(owner) {
                    continue;
                }
                if let Some(congress) = &o.domains.congress {
                    if !crate::congress::trade_allowed_from_facts(
                        &congress.active,
                        o.turn,
                        o.player_id,
                        *owner,
                    ) {
                        continue;
                    }
                } else {
                    super::observe::missing(
                        out,
                        ActionDomain::Trade,
                        "Public trade enactments were not requested",
                    );
                }
                if portugal && *owner == o.player_id {
                    continue;
                }
            }
            if portugal && coast_status(o, *plot) == Some(false) {
                let harbor = o.domains.tactics.as_ref().is_some_and(|s| {
                    s.visible_districts.values().any(|d| {
                        d.city == *destination
                            && crate::civilization::is_kind(
                                rules,
                                ContentKind::District,
                                &d.kind,
                                "harbor",
                            )
                    })
                });
                if !harbor && o.visible.contains(plot) && o.domains.tactics.is_some() {
                    continue;
                }
            }
            conditional.push(C::Establish {
                trader: *trader,
                destination: *destination,
            });
        }
    }
    if !known.is_empty() {
        out.push(ActionFamily::Trade(known), Availability::Known, vec![]);
    }
    if !conditional.is_empty() {
        out.push(ActionFamily::Trade(conditional),Availability::Conditional{reason:"Current reachability and remembered destination control may differ from disclosed route knowledge".into()},vec![]);
    }
}
fn coast_status(o: &Observation, plot: PlotId) -> Option<bool> {
    let adjacent = neighbors(o, plot);
    if adjacent.iter().any(|p| {
        o.known_tiles
            .get(p)
            .is_some_and(|p| matches!(p.terrain, Terrain::Coast | Terrain::Ocean))
    }) {
        Some(true)
    } else if adjacent
        .iter()
        .all(|p| o.visible.contains(p) && o.known_tiles.contains_key(p))
    {
        Some(false)
    } else {
        None
    }
}
