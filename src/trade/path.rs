use super::*;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};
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
fn stock_trade_embark_city(game: &Game, plot: PlotId, observer: Option<&Player>) -> Option<CityId> {
    let district_id = game.board.get(plot)?.district?;
    let district = game.districts.get(district_id)?;
    if !matches!(
        district.kind.as_str(),
        "city_center" | "harbor" | "royal_navy_dockyard" | "cothon"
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

// A coastal City Center and a naval passage can carry both domains for
// range even when the itinerary stores only one traversal mode there.
fn stock_range_domain(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    (plot, sea): (PlotId, bool),
) -> Option<bool> {
    let known_center = game
        .board
        .get(plot)
        .and_then(|tile| tile.city)
        .is_some_and(|city| {
            player.visible.contains(&plot)
                || player.cities.contains(&city)
                || is_charted_destination(player, city, plot)
        });
    let coastal_center = known_center
        && game
            .board
            .neighbors_into(plot, &mut [PlotId(0); 6])
            .iter()
            .any(|&neighbor| {
                if player.visible.contains(&neighbor) {
                    water(game, neighbor)
                } else {
                    player
                        .known_plots
                        .get(&neighbor)
                        .is_some_and(crate::query::is_water)
                }
            });
    if coastal_center
        || crate::bridges::stock_deck(rules, game, plot)
        || crate::canals::naval_passage(rules, game, plot)
    {
        None
    } else {
        Some(sea)
    }
}
enum StepAccess {
    Open,
    Destination(CityId),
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
    step_access(rules, game, actor, from, current, next, false)
        .is_some_and(|access| access.allows(to))
}
fn step_access(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    (current, current_sea): (PlotId, bool),
    (next, sea): (PlotId, bool),
    disclosed: bool,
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
    if tile.terrain == Terrain::Mountain && !crate::movement::tunnel_portal(tile) {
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
    if tile.terrain == Terrain::Ocean && !player.technologies.contains("cartography") {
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
            let observer = disclosed.then_some(player);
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
struct TradeRange<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    origin: CityId,
    player: &'a Player,
    capacities: [u8; 2],
    stock: bool,
}

#[derive(Clone, Copy)]
enum StockDeparture {
    Ordinary,
    Refuel,
    Terminal(CityId),
}

impl TradeRange<'_> {
    fn stock_departure(&self, plot: PlotId) -> StockDeparture {
        if !self.stock {
            return StockDeparture::Ordinary;
        }
        let Some(city) = stock_trade_embark_city(self.game, plot, Some(self.player)) else {
            return StockDeparture::Ordinary;
        };
        if city == self.origin
            || has_post(self.game, city, self.actor)
                && self.game.cities.get(city).is_some_and(|host| {
                    !crate::systems::is_at_war(self.game, self.actor, host.owner)
                })
        {
            StockDeparture::Refuel
        } else {
            StockDeparture::Terminal(city)
        }
    }

    fn remaining(
        &self,
        (current, current_sea): (PlotId, bool),
        (next, sea): (PlotId, bool),
        remaining: u8,
        departure: StockDeparture,
        destination: Option<CityId>,
    ) -> Option<u8> {
        if self.stock {
            let domain = |state| stock_range_domain(self.rules, self.game, self.player, state);
            // A refill or terminal allowance replaces the budget before paying for the edge.
            let available = match departure {
                StockDeparture::Refuel => domain((next, sea))
                    .map_or(self.capacities[0].max(self.capacities[1]), |sea| {
                        self.capacities[usize::from(sea)]
                    }),
                StockDeparture::Terminal(city) if destination == Some(city) => 3,
                _ if current_sea != sea
                    && domain((current, current_sea)).is_some()
                    && domain((next, sea)).is_some() =>
                {
                    remaining.min(1)
                }
                _ => remaining,
            };
            return available.checked_sub(1);
        }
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
    let player = game.players.get(actor)?;
    let start = game.cities.get(from)?.plot;
    let destination = game.cities.get(to)?;
    let goal = destination.plot;
    let foreign = destination.owner != actor;
    let capacities = range_capacity(rules, game, actor, player);
    let range = TradeRange {
        rules,
        game,
        actor,
        origin: from,
        player,
        capacities,
        stock: rules.id == crate::content::STOCK_RULESET_ID,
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
        let departure = range.stock_departure(plot);
        let count = game.board.neighbors_into(plot, &mut neighbors).len();
        let adjacent = &mut neighbors[..count];
        adjacent.sort_unstable();
        for &next in adjacent.iter() {
            let tile = game.board.get(next)?;
            if !player.discovered.contains(&next) && next != goal {
                continue;
            }
            let tunnel = crate::movement::tunnel_portal(tile);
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
                    true,
                )
                .is_some_and(|access| access.allows(to))
                {
                    continue;
                }
                let Some(budget) = range.remaining(
                    (plot, sea),
                    (next, next_sea),
                    remaining,
                    departure,
                    Some(to),
                ) else {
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
    let range = TradeRange {
        rules,
        game,
        actor,
        origin: from,
        player,
        capacities,
        stock: rules.id == crate::content::STOCK_RULESET_ID,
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
        let departure = range.stock_departure(plot);
        if let StockDeparture::Terminal(city) = departure
            && game.cities.get(city).is_some_and(|city| city.plot != plot)
        {
            ports.insert(city);
        }
        for &next in game.board.neighbors_into(plot, &mut neighbors) {
            let discovered = player.discovered.contains(&next);
            let next_goals = goals.get(&next);
            if !discovered && next_goals.is_none() {
                continue;
            }
            for &next_sea in modes(rules, game, next) {
                let domain = usize::from(next_sea);
                let Some(budget) =
                    range.remaining((plot, sea), (next, next_sea), remaining, departure, None)
                else {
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
                    true,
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
        if ports.contains(&to) && (range.stock || !reached.contains(&to)) {
            if find_itinerary(rules, game, actor, from, to).is_some() {
                reached.insert(to);
            } else {
                reached.remove(&to);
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
