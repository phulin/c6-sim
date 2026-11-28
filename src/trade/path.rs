use super::*;
use crate::model::DistrictKind;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

#[path = "stock_path.rs"]
mod stock_path;
pub(crate) use stock_path::city_state_has_path;

fn water(game: &Game, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .is_some_and(|p| matches!(p.terrain, Terrain::Coast | Terrain::Ocean))
}

pub(super) fn stock_dual_surface(rules: &Ruleset, game: &Game, plot: PlotId) -> bool {
    crate::bridges::stock_deck(rules, game, plot) || crate::canals::naval_passage(rules, game, plot)
}
fn port_city(rules: &Ruleset, game: &Game, plot: PlotId) -> Option<CityId> {
    let tile = game.board.get(plot)?;
    tile.city
        .or_else(|| {
            tile.district
                .and_then(|id| game.districts.get(id))
                .filter(|d| {
                    crate::production::district_operational(d)
                        && (crate::canals::is_canal(rules, d.kind)
                            || [DistrictKind::Harbor].iter().any(|key| {
                                crate::civilization::is_kind(
                                    rules,
                                    crate::civilization::ContentKind::District,
                                    d.kind.as_str(),
                                    key.as_str(),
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
fn stock_trade_embark_city(game: &Game, plot: PlotId, observer: Option<&Player>) -> Option<CityId> {
    let district_id = game.board.get(plot)?.district?;
    let district = game.districts.get(district_id)?;
    if !matches!(
        district.kind,
        DistrictKind::CityCenter
            | DistrictKind::Harbor
            | DistrictKind::RoyalNavyDockyard
            | DistrictKind::Cothon
    ) {
        return None;
    }
    game.cities.get(district.city)?;
    if observer.is_some_and(|player| {
        !player.cities.contains(&district.city)
            && !player.visible.contains(&plot)
            && player.known_plots.get(&plot).and_then(|p| p.district) != Some(district_id)
    }) {
        return None;
    }
    Some(district.city)
}

fn modes(rules: &Ruleset, game: &Game, plot: PlotId) -> &'static [bool] {
    if game
        .board
        .get(plot)
        .is_some_and(|p| p.feature == Some(Feature::Ice))
    {
        &[]
    } else if crate::bridges::deck(rules, game, plot) {
        &[false, true]
    } else if water(game, plot) {
        &[true]
    } else if crate::canals::naval_passage(rules, game, plot) {
        &[false, true]
    } else {
        &[false]
    }
}

enum StepAccess {
    Open,
    Destination(CityId),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathUse {
    ActiveRoute,
    TraderSearch,
    CityStateSearch,
}
impl StepAccess {
    fn allows(&self, to: CityId) -> bool {
        match *self {
            Self::Open => true,
            Self::Destination(city) => city == to,
        }
    }
}
pub(super) fn step_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    to: CityId,
    current: (PlotId, bool),
    next: (PlotId, bool),
) -> bool {
    if game.board.distance(current.0, next.0) != Some(1)
        && (rules.id != crate::content::STOCK_RULESET_ID
            || current.1
            || next.1
            || !crate::geography::passable(game, current.0)
            || !crate::geography::passable(game, next.0)
            || !crate::movement::portals::truth_exits(rules, game, current.0).contains(&next.0))
    {
        return false;
    }
    step_access(
        rules,
        game,
        actor,
        from,
        current,
        next,
        PathUse::ActiveRoute,
    )
    .is_some_and(|access| access.allows(to))
}
fn step_access(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    (current, current_sea): (PlotId, bool),
    (next, sea): (PlotId, bool),
    path_use: PathUse,
) -> Option<StepAccess> {
    if !modes(rules, game, current).contains(&current_sea)
        || !modes(rules, game, next).contains(&sea)
    {
        return None;
    }
    let current_stock = crate::bridges::stock_deck(rules, game, current);
    let next_stock = crate::bridges::stock_deck(rules, game, next);
    let switching = current_sea != sea;
    let hard_switch = switching && !(current_stock || next_stock);
    if !current_sea
        && !sea
        && (water(game, current) || water(game, next))
        && !crate::bridges::land_edge(rules, game, current, next)
    {
        return None;
    }
    // Custom bridge decks keep their existing directional connections and port requirements.
    if hard_switch
        && (crate::bridges::deck(rules, game, current) || crate::bridges::deck(rules, game, next))
        && game.board.get(current).is_none_or(|p| p.city.is_none())
        && game.board.get(next).is_none_or(|p| p.city.is_none())
    {
        return None;
    }
    let tile = game.board.get(next)?;
    let player = game.players.get(actor)?;
    if tile.terrain == Terrain::Mountain
        && (!crate::movement::portals::legacy_tunnel_plot(tile)
            || path_use != PathUse::ActiveRoute
                && rules.id == crate::content::STOCK_RULESET_ID
                && !crate::movement::portals::is_qhapaq_nan(tile))
    {
        return None;
    }
    if sea
        && !next_stock
        && player.civilization != "portugal"
        && !player.technologies.contains("celestial_navigation")
        && !player.technologies.contains("shipbuilding")
    {
        return None;
    }
    if rules.id != crate::content::STOCK_RULESET_ID
        && tile.terrain == Terrain::Ocean
        && !player.technologies.contains("cartography")
    {
        return None;
    }
    if (current_sea || current_stock)
        && (sea || next_stock)
        && !crate::canals::naval_edge(rules, game, current, next)
    {
        return None;
    }
    if hard_switch {
        if (crate::canals::naval_passage(rules, game, current)
            || crate::canals::naval_passage(rules, game, next))
            && game.board.get(current).is_none_or(|p| p.city.is_none())
            && tile.city.is_none()
        {
            return None;
        }
        // Crossing an interior Canal/Panama tile is not a new embarkation port
        // or a fresh range leg. Land traders may still cross its surface.
        let current_tile = game.board.get(current).unwrap();
        if !water(game, current)
            && !water(game, next)
            && current_tile.city.is_none()
            && tile.city.is_none()
        {
            return None;
        }
        if (current_sea && crate::canals::naval_passage(rules, game, current)
            || sea && crate::canals::naval_passage(rules, game, next))
            && !crate::canals::naval_edge(rules, game, current, next)
        {
            return None;
        }

        if rules.id == crate::content::STOCK_RULESET_ID {
            let observer = (path_use == PathUse::TraderSearch).then_some(player);
            stock_trade_embark_city(game, current, observer)
                .or_else(|| stock_trade_embark_city(game, next, observer))?;
        } else {
            let port = port_city(rules, game, current).or_else(|| port_city(rules, game, next))?;
            if port != from && !has_post(game, port, actor) {
                return Some(StepAccess::Destination(port));
            }
        }
    }
    Some(StepAccess::Open)
}
fn range_capacity(rules: &Ruleset, game: &Game, actor: PlayerId, player: &Player) -> [u8; 2] {
    let portuguese = player.civilization == "portugal";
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
    [15 + extra, if portuguese { 45 + extra } else { 30 + extra }]
}
struct AuthoredRange<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    origin: CityId,
    capacities: [u8; 2],
}

impl AuthoredRange<'_> {
    fn remaining(
        &self,
        (current, current_sea): (PlotId, bool),
        (next, sea): (PlotId, bool),
        remaining: u8,
    ) -> Option<u8> {
        let capacity = self.capacities[usize::from(sea)];
        let bridge = crate::bridges::step(self.rules, self.game, current, next);
        let available = if bridge.stock_destination()
            && port_city(self.rules, self.game, current)
                .is_some_and(|port| port == self.origin || has_post(self.game, port, self.actor))
        {
            self.capacities[0].max(self.capacities[1])
        } else if !bridge.stock() && current_sea != sea {
            capacity
        } else {
            remaining
        };
        let spent = available.checked_sub(1)?;
        let post = self
            .game
            .board
            .get(next)?
            .city
            .is_some_and(|city| has_post(self.game, city, self.actor));
        Some(if post { capacity } else { spent })
    }
}

pub(super) fn cliff_blocked(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    (current, current_sea): (PlotId, bool),
    (next, sea): (PlotId, bool),
    known: bool,
) -> bool {
    if crate::bridges::stock_deck(rules, game, current)
        || crate::bridges::stock_deck(rules, game, next)
    {
        return false;
    }
    let check = if known {
        crate::cliffs::known_surface_blocked
    } else {
        crate::cliffs::surface_blocked
    };
    check(game, actor, current, next, current_sea, sea)
}
/// Find the lowest-cost itinerary while tracking remaining range at each plot.
/// A longer leg can reach the same plot with more range after a Trading Post.
pub fn find_itinerary(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    to: CityId,
) -> Option<Itinerary> {
    if rules.id == crate::content::STOCK_RULESET_ID {
        return stock_path::find_itinerary(rules, game, actor, from, to);
    }
    let player = game.players.get(actor)?;
    let start = game.cities.get(from)?.plot;
    let destination = game.cities.get(to)?;
    let goal = destination.plot;
    let foreign = destination.owner != actor;
    let capacities = range_capacity(rules, game, actor, player);
    let range = AuthoredRange {
        rules,
        game,
        actor,
        origin: from,
        capacities,
    };
    type Node = (PlotId, bool, u8);
    let first = (start, false, capacities[0]);
    let mut queue = BinaryHeap::from([Reverse((0_u32, first))]);
    let mut costs = BTreeMap::from([(first, 0_u32)]);
    let mut previous: BTreeMap<Node, Option<Node>> = BTreeMap::from([(first, None)]);
    let mut neighbors = [PlotId(0); 6];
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
        let count = game.board.neighbors_into(plot, &mut neighbors).len();
        let adjacent = &mut neighbors[..count];
        adjacent.sort_unstable();
        for &next in adjacent.iter() {
            let tile = game.board.get(next)?;
            if !player.discovered.contains(&next) && next != goal {
                continue;
            }
            let tunnel = crate::movement::portals::legacy_tunnel_plot(tile);
            for &next_sea in modes(rules, game, next) {
                if cliff_blocked(rules, game, actor, (plot, sea), (next, next_sea), true) {
                    continue;
                }
                if !step_access(
                    rules,
                    game,
                    actor,
                    from,
                    (plot, sea),
                    (next, next_sea),
                    PathUse::TraderSearch,
                )
                .is_some_and(|access| access.allows(to))
                {
                    continue;
                }
                let Some(budget) = range.remaining((plot, sea), (next, next_sea), remaining) else {
                    continue;
                };
                let state = (next, next_sea, budget);
                let step = if tile.operational_route().exists()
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

/// Route menus only need existence. Explore common edges from the origin
/// once, retaining the largest remaining range per plot and domain. Every
/// legal continuation from a smaller range is also legal from a larger one.
pub(super) fn reachable_destinations(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    destinations: &[CityId],
) -> BTreeSet<CityId> {
    if destinations.is_empty() {
        return BTreeSet::new();
    }
    if rules.id == crate::content::STOCK_RULESET_ID {
        return stock_path::reachable_destinations(rules, game, actor, from, destinations);
    }
    let (Some(player), Some(origin)) = (game.players.get(actor), game.cities.get(from)) else {
        return BTreeSet::new();
    };
    let start = origin.plot;
    if game.board.get(start).is_none()
        || u64::from(game.board.width) * u64::from(game.board.height)
            != game.board.plots.len() as u64
    {
        return destinations
            .iter()
            .copied()
            .filter(|&to| find_itinerary(rules, game, actor, from, to).is_some())
            .collect();
    }
    let capacities = range_capacity(rules, game, actor, player);
    let range = AuthoredRange {
        rules,
        game,
        actor,
        origin: from,
        capacities,
    };
    let mut goals: BTreeMap<PlotId, Vec<CityId>> = BTreeMap::new();
    for &to in destinations {
        if let Some(city) = game.cities.get(to) {
            goals.entry(city.plot).or_default().push(to);
        }
    }
    let mut reached = BTreeSet::new();
    let mut ports = BTreeSet::new();
    let mut best = vec![[None; 2]; game.board.plots.len()];
    best[start.0 as usize][0] = Some(capacities[0]);
    let mut queue = VecDeque::from([(start, false, capacities[0])]);
    let mut neighbors = [PlotId(0); 6];
    while let Some((plot, sea, remaining)) = queue.pop_front() {
        if best[plot.0 as usize][usize::from(sea)] != Some(remaining) {
            continue;
        }
        if let Some(cities) = goals.get(&plot) {
            reached.extend(cities);
        }
        if reached.len() == destinations.len() {
            break;
        }
        for &next in game.board.neighbors_into(plot, &mut neighbors) {
            let discovered = player.discovered.contains(&next);
            let next_goals = goals.get(&next);
            if !discovered && next_goals.is_none() {
                continue;
            }
            for &next_sea in modes(rules, game, next) {
                let domain = usize::from(next_sea);
                let Some(budget) = range.remaining((plot, sea), (next, next_sea), remaining) else {
                    continue;
                };
                let prior = &mut best[next.0 as usize][domain];
                if *prior >= Some(budget)
                    || cliff_blocked(rules, game, actor, (plot, sea), (next, next_sea), true)
                {
                    continue;
                }
                let Some(access) = step_access(
                    rules,
                    game,
                    actor,
                    from,
                    (plot, sea),
                    (next, next_sea),
                    PathUse::TraderSearch,
                ) else {
                    continue;
                };
                if discovered && matches!(access, StepAccess::Open) {
                    *prior = Some(budget);
                    queue.push_back((next, next_sea, budget));
                    continue;
                }
                // An undiscovered goal can only be entered for its own route.
                if let Some(cities) = next_goals {
                    reached.extend(cities.iter().copied().filter(|&to| access.allows(to)));
                }
                if discovered && let StepAccess::Destination(port) = access {
                    ports.insert(port);
                }
            }
        }
    }
    // A destination's remote port can change its range along an otherwise
    // common path. Recheck that destination using its own port rules.
    for &to in destinations {
        if ports.contains(&to) && !reached.contains(&to) {
            if find_itinerary(rules, game, actor, from, to).is_some() {
                reached.insert(to);
            }
        }
    }
    reached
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
