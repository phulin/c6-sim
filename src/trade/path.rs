use super::*;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
fn water(game: &Game, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .is_some_and(|p| matches!(p.terrain, Terrain::Coast | Terrain::Ocean))
}
fn port_city(rules: &Ruleset, game: &Game, plot: PlotId) -> Option<CityId> {
    let tile = game.board.get(plot)?;
    tile.city
        .or_else(|| {
            tile.district
                .and_then(|id| game.districts.get(id))
                .filter(|d| {
                    crate::production::district_operational(d)
                        && (crate::canals::is_canal(rules, &d.kind)
                            || ["harbor"].iter().any(|key| {
                                crate::civilization::is_kind(
                                    rules,
                                    crate::civilization::ContentKind::District,
                                    &d.kind,
                                    key,
                                )
                            }))
                })
                .map(|d| d.city)
        })
        .or_else(|| {
            crate::canals::naval_passage(rules, game, plot)
                .then(|| game.world.wonder_sites.get(&plot).map(|site| site.city))
                .flatten()
        })
}
fn modes(rules: &Ruleset, game: &Game, plot: PlotId) -> Vec<bool> {
    if crate::bridges::deck(rules, game, plot) {
        vec![false, true]
    } else if water(game, plot) {
        vec![true]
    } else if crate::canals::naval_passage(rules, game, plot) {
        vec![false, true]
    } else {
        vec![false]
    }
}
pub(super) fn step_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    to: CityId,
    (current, current_sea): (PlotId, bool),
    (next, sea): (PlotId, bool),
) -> bool {
    if !modes(rules, game, current).contains(&current_sea)
        || !modes(rules, game, next).contains(&sea)
    {
        return false;
    }
    if !current_sea
        && !sea
        && (water(game, current) || water(game, next))
        && !crate::bridges::land_edge(rules, game, current, next)
    {
        return false;
    }
    // The deck is not an embarkation port for a route.
    if current_sea != sea
        && (crate::bridges::deck(rules, game, current) || crate::bridges::deck(rules, game, next))
        && game.board.get(current).is_none_or(|p| p.city.is_none())
        && game.board.get(next).is_none_or(|p| p.city.is_none())
    {
        return false;
    }
    let Some(tile) = game.board.get(next) else {
        return false;
    };
    let Some(player) = game.players.get(actor) else {
        return false;
    };
    if tile.terrain == Terrain::Mountain && !crate::movement::tunnel_portal(tile) {
        return false;
    }
    if sea
        && player.civilization != "portugal"
        && !player.technologies.contains("celestial_navigation")
        && !player.technologies.contains("shipbuilding")
    {
        return false;
    }
    if tile.terrain == Terrain::Ocean && !player.technologies.contains("cartography") {
        return false;
    }
    if current_sea && sea && !crate::canals::naval_edge(rules, game, current, next) {
        return false;
    }
    if current_sea != sea {
        if (crate::canals::naval_passage(rules, game, current)
            || crate::canals::naval_passage(rules, game, next))
            && game.board.get(current).is_none_or(|p| p.city.is_none())
            && tile.city.is_none()
        {
            return false;
        }
        // Crossing an interior Canal/Panama tile is not a new embarkation port
        // or a fresh range leg. Land traders may still cross its surface.
        let current_tile = game.board.get(current).unwrap();
        if !water(game, current)
            && !water(game, next)
            && current_tile.city.is_none()
            && tile.city.is_none()
        {
            return false;
        }
        if (current_sea && crate::canals::naval_passage(rules, game, current)
            || sea && crate::canals::naval_passage(rules, game, next))
            && !crate::canals::naval_edge(rules, game, current, next)
        {
            return false;
        }

        let port = port_city(rules, game, current).or_else(|| port_city(rules, game, next));
        if !port.is_some_and(|city| city == from || city == to || has_post(game, city, actor)) {
            return false;
        }
    }
    true
}
/// Shortest deterministic path, with domain-specific range reset at owned trading posts.
/// Range state is part of pathfinding; reaching a tile by a shorter exhausted leg
/// cannot incorrectly suppress a later route through a useful trading post.
pub fn find_itinerary(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    to: CityId,
) -> Option<Itinerary> {
    let player = game.players.get(actor)?;
    let start = game.cities.get(from)?.plot;
    let goal = game.cities.get(to)?.plot;
    let portuguese = player.civilization == "portugal";
    type Node = (PlotId, bool, u8);
    let extra: u8 = crate::ordinary_content::wonder_effects(rules, game, actor)
        .filter_map(|(_, _, e)| {
            if let crate::ordinary_content::WonderEffect::TradeRange(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .sum::<i32>()
        .clamp(0, 100) as u8;
    let first = (start, false, 15 + extra);
    let mut queue = BinaryHeap::from([Reverse((0_u32, first))]);
    let mut costs = BTreeMap::from([(first, 0_u32)]);
    let mut previous: BTreeMap<Node, Option<Node>> = BTreeMap::from([(first, None)]);
    while let Some(Reverse((cost, node))) = queue.pop() {
        if costs.get(&node) != Some(&cost) {
            continue;
        }
        let (plot, sea, remaining) = node;
        if plot == goal {
            let mut path = vec![plot];
            let mut domains = vec![RouteDomain::from_sea(sea)];
            let mut cursor = node;
            while let Some(Some(prior)) = previous.get(&cursor) {
                path.push(prior.0);
                domains.push(RouteDomain::from_sea(prior.1));
                cursor = *prior;
            }
            path.reverse();
            domains.reverse();
            return Some(Itinerary { path, domains });
        }
        let mut neighbors = game.board.neighbors(plot);
        neighbors.sort();
        for next in neighbors {
            let tile = game.board.get(next)?;
            if !player.discovered.contains(&next) && next != goal {
                continue;
            }
            let tunnel = crate::movement::tunnel_portal(tile);
            for next_sea in modes(rules, game, next) {
                if sea != next_sea
                    && player
                        .known_cliff_edges
                        .get(&crate::cliffs::edge(plot, next))
                        == Some(&true)
                    && !crate::cliffs::harbor(game, actor, plot)
                    && !crate::cliffs::harbor(game, actor, next)
                {
                    continue;
                }
                if !step_allowed(rules, game, actor, from, to, (plot, sea), (next, next_sea)) {
                    continue;
                }
                let switch = sea != next_sea;
                let post = tile.city.is_some_and(|city| {
                    game.systems
                        .trade
                        .trading_posts
                        .get(&city)
                        .is_some_and(|owners| owners.contains(&actor))
                });
                let capacity = if next_sea {
                    if portuguese { 45 + extra } else { 30 + extra }
                } else {
                    15 + extra
                };
                let available = if switch { capacity } else { remaining };
                if available == 0 {
                    continue;
                }
                let budget = if post { capacity } else { available - 1 };
                let state = (next, next_sea, budget);
                let foreign = game.cities.get(to).is_some_and(|c| c.owner != actor);
                let step = if tile.road.exists()
                    || !next_sea && crate::bridges::land_edge(rules, game, plot, next)
                    || foreign && (next_sea || tunnel)
                {
                    50
                } else {
                    100 + if tile.hills { 100 } else { 0 }
                        + if matches!(
                            tile.feature,
                            Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
                        ) {
                            100
                        } else {
                            0
                        }
                };
                let next_cost = cost + step;
                if costs.get(&state).is_some_and(|prior| *prior <= next_cost) {
                    continue;
                }
                costs.insert(state, next_cost);
                previous.insert(state, Some(node));
                queue.push(Reverse((next_cost, state)));
            }
        }
    }
    None
}

/// Compatibility projection of the same domain-aware itinerary search.
pub fn find_path(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    to: CityId,
) -> Option<Vec<PlotId>> {
    find_itinerary(rules, game, actor, from, to).map(|i| i.path)
}
