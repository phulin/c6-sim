//! Deterministic ordinary trade routes. The unit store owns every Trader's position.
mod path;
mod yields;
use crate::{
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass},
};
pub(crate) use path::city_state_has_path;
pub use path::{find_itinerary, find_path};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub(crate) use yields::CityTradeRouteIndex;
pub use yields::{incoming_yields, route_yields};
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub trading_posts: BTreeMap<CityId, BTreeSet<PlayerId>>,
    // The establishment command already spent this activation's movement.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    launched_this_activation: BTreeSet<TradeRouteId>,
    /// Nonadjacent leg indexes admitted at launch.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    portal_legs: BTreeMap<TradeRouteId, BTreeSet<usize>>,
}
pub fn has_post(game: &Game, city: CityId, actor: PlayerId) -> bool {
    game.systems
        .trade
        .trading_posts
        .get(&city)
        .is_some_and(|owners| owners.contains(&actor))
}
pub fn establish_post(rules: &Ruleset, game: &mut Game, city: CityId, actor: PlayerId) -> bool {
    if !game.cities.contains(city) || !game.players.contains(actor) {
        return false;
    }
    let first = game
        .systems
        .trade
        .trading_posts
        .entry(city)
        .or_default()
        .insert(actor);
    if first {
        crate::civilization::complete::trading_post_established(rules, game, actor, city);
        if let Some(target) = game
            .cities
            .get(city)
            .map(|c| c.owner)
            .filter(|owner| *owner != actor)
        {
            crate::environment::historic_moment(
                game,
                actor,
                crate::environment::HistoricMoment::TradingPost { player: target },
            );
        }
    }
    first
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RouteDomain {
    Land,
    Sea,
}
impl RouteDomain {
    pub fn from_sea(sea: bool) -> Self {
        if sea { Self::Sea } else { Self::Land }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Itinerary {
    pub path: Vec<PlotId>,
    pub domains: Vec<RouteDomain>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TradeRoute {
    pub owner: PlayerId,
    pub origin: CityId,
    pub destination: CityId,
    pub trader: UnitId,
    pub path: Vec<PlotId>,
    #[serde(default)]
    pub path_domains: Vec<RouteDomain>,
    pub path_index: usize,
    pub returning: bool,
    pub elapsed_turns: u32,
    /// The stock route's launch turn. Older saves count movement steps instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_turn: Option<u32>,
}
impl TradeRoute {
    /// Eligibility for a live route or an idle Trader's preview.
    /// Authored routes check passage along the next leg when the Trader advances.
    pub(crate) fn is_operating(&self, game: &Game) -> bool {
        let (Some(origin), Some(destination), Some(owner), Some(trader)) = (
            game.cities.get(self.origin),
            game.cities.get(self.destination),
            game.players.get(self.owner),
            game.units.get(self.trader),
        ) else {
            return false;
        };
        origin.owner == self.owner
            && owner.alive
            && trader.owner == self.owner
            && is_trader(&trader.kind)
            && trader.hp > 0
            && game.players.get(destination.owner).is_some_and(|p| p.alive)
            && !crate::systems::is_at_war(game, self.owner, destination.owner)
            && crate::congress::trade_allowed(game, self.owner, destination.owner)
    }

    pub fn domain_at(&self, game: &Game, index: usize) -> RouteDomain {
        self.path_domains.get(index).copied().unwrap_or_else(|| {
            RouteDomain::from_sea(
                game.board
                    .get(self.path[index])
                    .is_some_and(crate::query::is_water),
            )
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Establish { trader: UnitId, destination: CityId },
    ChangeOrigin { trader: UnitId, city: CityId },
}
pub fn unit_route(game: &Game, unit: UnitId) -> Option<TradeRouteId> {
    game.trade_routes
        .iter()
        .find_map(|(id, r)| (r.trader == unit).then_some(id))
}
pub fn is_active_trader(game: &Game, unit: UnitId) -> bool {
    unit_route(game, unit).is_some()
}
pub(crate) fn is_trader(kind: &str) -> bool {
    kind == "trader"
}
fn origin(game: &Game, actor: PlayerId, trader: UnitId) -> Result<CityId, String> {
    let unit = ready_trader(game, actor, trader)?;
    owned_origin(game, actor, unit.plot).ok_or_else(|| "Trader must be in an owned city".into())
}
fn ready_trader(game: &Game, actor: PlayerId, trader: UnitId) -> Result<&Unit, String> {
    let u = game.units.get(trader).ok_or("unknown Trader")?;
    if !idle_owned_trader(game, actor, trader, u) {
        return Err("Trader must be owned, idle and have movement".into());
    }
    Ok(u)
}
fn idle_owned_trader(game: &Game, actor: PlayerId, trader: UnitId, unit: &Unit) -> bool {
    unit.owner == actor
        && is_trader(&unit.kind)
        && !unit.movement.is_empty()
        && !is_active_trader(game, trader)
}
fn owned_origin(game: &Game, actor: PlayerId, plot: PlotId) -> Option<CityId> {
    let is_owned_origin = |id| {
        game.cities
            .get(id)
            .is_some_and(|city| city.owner == actor && city.plot == plot)
    };
    game.board
        .get(plot)
        .and_then(|tile| tile.city)
        .filter(|&id| is_owned_origin(id))
        .or_else(|| {
            game.players
                .get(actor)?
                .cities
                .iter()
                .copied()
                .find(|&id| is_owned_origin(id))
        })
}
/// A single-use trade transition resolved from the current game.
pub(crate) enum Plan {
    Establish {
        trader: UnitId,
        origin: CityId,
        destination: CityId,
        itinerary: Itinerary,
    },
    ChangeOrigin {
        trader: UnitId,
        plot: PlotId,
    },
}
pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    prepare(rules, game, actor, cmd).map(|_| ())
}
pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<Plan, String> {
    let trader = match *cmd {
        Command::Establish { trader, .. } | Command::ChangeOrigin { trader, .. } => trader,
    };
    let unit = ready_trader(game, actor, trader)?;
    let from = owned_origin(game, actor, unit.plot);
    let player = game.players.get(actor).ok_or("unknown owner")?;
    match *cmd {
        Command::Establish { destination, .. } => {
            let from = from.ok_or("Trader must be in an owned city")?;
            if !is_known_destination(game, actor, player, destination) {
                return Err("trade destination unavailable".into());
            }
            let capacity_available =
                active_route_count(game, actor) < crate::query::trade_capacity(rules, game, actor);
            assess_destination(rules, game, actor, from, destination, capacity_available)?;
            let itinerary = find_itinerary(rules, game, actor, from, destination)
                .ok_or("no trade path within refuelling range")?;
            Ok(Plan::Establish {
                trader,
                origin: from,
                destination,
                itinerary,
            })
        }
        Command::ChangeOrigin { city, .. } => Ok(Plan::ChangeOrigin {
            trader,
            plot: assess_origin_change(game, actor, from, city)?,
        }),
    }
}
fn active_route_count(game: &Game, actor: PlayerId) -> usize {
    game.trade_routes
        .iter()
        .filter(|(_, route)| route.owner == actor)
        .count()
}
/// Shared admission before resolving a route from the known origin.
fn assess_destination(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    destination: CityId,
    capacity_available: bool,
) -> Result<(), String> {
    let player = game.players.get(actor).ok_or("unknown owner")?;
    let to = game
        .cities
        .get(destination)
        .ok_or("trade destination unavailable")?;
    if player.kind != PlayerKind::Major
        || from == destination
        || crate::systems::is_at_war(game, actor, to.owner)
        || !crate::congress::trade_allowed(game, actor, to.owner)
    {
        return Err("invalid trade destination".into());
    }
    if to.owner != actor
        && (!player.met.contains(&to.owner)
            || !is_charted_destination(player, destination, to.plot))
    {
        return Err("destination city must be discovered".into());
    }
    if game
        .trade_routes
        .iter()
        .any(|(_, r)| r.owner == actor && r.origin == from && r.destination == destination)
    {
        return Err("this origin already trades with destination".into());
    }
    if !capacity_available {
        return Err("trade capacity reached".into());
    }
    crate::civilization::complete::trade_allowed(rules, game, from, destination)
}
fn is_charted_destination(player: &Player, city: CityId, plot: PlotId) -> bool {
    player
        .known_plots
        .get(&plot)
        .is_some_and(|tile| tile.city == Some(city))
}

fn is_known_destination(game: &Game, actor: PlayerId, player: &Player, city: CityId) -> bool {
    // Use the live city only to locate its chart entry or verify owned membership.
    game.cities.get(city).is_some_and(|destination| {
        is_charted_destination(player, city, destination.plot)
            || destination.owner == actor && player.cities.contains(&city)
    })
}

fn assess_origin_change(
    game: &Game,
    actor: PlayerId,
    from: Option<CityId>,
    city: CityId,
) -> Result<PlotId, &'static str> {
    game.cities
        .get(city)
        .filter(|c| Some(city) != from && c.owner == actor)
        .map(|city| city.plot)
        .ok_or("choose another owned city")
}
pub fn legacy_command(
    game: &Game,
    actor: PlayerId,
    from: CityId,
    to: CityId,
) -> Result<Command, String> {
    let plot = game
        .cities
        .get(from)
        .filter(|c| c.owner == actor)
        .ok_or("unknown owned origin")?
        .plot;
    let trader = game
        .units
        .iter()
        .find_map(|(id, u)| (u.plot == plot && idle_owned_trader(game, actor, id, u)).then_some(id))
        .ok_or("no idle Trader at origin")?;
    Ok(Command::Establish {
        trader,
        destination: to,
    })
}
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    // Low-level callers may intentionally bypass admission. Retain that contract
    // while sharing mutation with checked commands that already carry a plan.
    let plan = match cmd {
        Command::ChangeOrigin { trader, city } => Plan::ChangeOrigin {
            trader,
            plot: game.cities.get(city).unwrap().plot,
        },
        Command::Establish {
            trader,
            destination,
        } => {
            let origin = origin(game, actor, trader).unwrap();
            let itinerary = find_itinerary(rules, game, actor, origin, destination).unwrap();
            Plan::Establish {
                trader,
                origin,
                destination,
                itinerary,
            }
        }
    };
    apply_plan(rules, game, actor, plan)
}
pub(crate) fn apply_plan(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plan: Plan,
) -> Vec<String> {
    let mut events = vec!["Trade order completed".into()];
    match plan {
        Plan::ChangeOrigin { trader, plot } => {
            crate::tactics::detach_unit(rules, game, trader);
            let u = game.units.relocate(trader, plot).unwrap();
            u.mark_activity();
            u.embarked = false;
            u.movement = crate::MovementPoints::ZERO;
        }
        Plan::Establish {
            trader,
            origin: from,
            destination,
            itinerary,
        } => {
            crate::tactics::detach_unit(rules, game, trader);
            let portal_legs: BTreeSet<_> = itinerary
                .path
                .windows(2)
                .enumerate()
                .filter_map(|(index, edge)| {
                    (game.board.distance(edge[0], edge[1]) != Some(1)).then_some(index)
                })
                .collect();
            let id = game.trade_routes.insert(TradeRoute {
                owner: actor,
                origin: from,
                destination,
                trader,
                path: itinerary.path,
                path_domains: itinerary.domains,
                path_index: 0,
                returning: false,
                elapsed_turns: 0,
                started_turn: (rules.id == crate::content::STOCK_RULESET_ID).then_some(game.turn),
            });
            if !portal_legs.is_empty() {
                game.systems.trade.portal_legs.insert(id, portal_legs);
            }
            crate::engine::emit_game_event(
                game,
                crate::engine::GameEvent::TradeEstablished {
                    actor,
                    origin: from,
                    destination,
                },
            );
            game.systems.trade.launched_this_activation.insert(id);
            events.extend(advance_route(rules, game, id));
        }
    }
    events
}
/// Cancel a route and recall its Trader to an owned city when one is available.
pub fn cancel(game: &mut Game, id: TradeRouteId) {
    cancel_except(game, id, None);
}
fn remove_route(game: &mut Game, id: TradeRouteId) -> Option<TradeRoute> {
    game.systems.trade.launched_this_activation.remove(&id);
    game.systems.trade.portal_legs.remove(&id);
    game.trade_routes.remove(id)
}
fn cancel_except(game: &mut Game, id: TradeRouteId, excluded: Option<CityId>) {
    let Some(r) = remove_route(game, id) else {
        return;
    };
    let Some(unit) = game
        .units
        .get(r.trader)
        .filter(|u| u.owner == r.owner && is_trader(&u.kind) && u.hp > 0)
    else {
        return;
    };
    let origin = game
        .cities
        .get(r.origin)
        .filter(|c| c.owner == r.owner && excluded != Some(r.origin))
        .map(|c| c.plot);
    if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        recall_stock_trader(game, r.trader, origin, excluded);
        return;
    }
    let home = origin.or_else(|| {
        game.cities
            .iter()
            .find_map(|(id, c)| (c.owner == r.owner && excluded != Some(id)).then_some(c.plot))
    });
    let from = unit.plot;
    finish_recall(game, r.trader, home, from);
}

pub(crate) fn recall_stock_trader(
    game: &mut Game,
    trader: UnitId,
    preferred: Option<PlotId>,
    excluded: Option<CityId>,
) {
    let Some(unit) = game
        .units
        .get(trader)
        .filter(|u| is_trader(&u.kind) && u.hp > 0)
    else {
        return;
    };
    let Some(owner) = game.players.get(unit.owner).filter(|player| player.alive) else {
        return;
    };
    let from = unit.plot;
    let home = preferred.or_else(|| {
        owner
            .cities
            .iter()
            .filter(|&&id| excluded != Some(id))
            .filter_map(|&id| game.cities.get(id))
            .filter(|city| city.owner == unit.owner)
            .filter_map(|city| Some((game.board.distance(from, city.plot)?, city.plot)))
            .min_by_key(|&(distance, _)| distance)
            .map(|(_, plot)| plot)
    });
    if home.is_some_and(|plot| plot != from) {
        finish_recall(game, trader, home, from);
    }
}

fn finish_recall(game: &mut Game, trader: UnitId, home: Option<PlotId>, from: PlotId) {
    let u = game.units.relocate(trader, home.unwrap_or(from)).unwrap();
    if home.is_some() {
        u.embarked = false;
    }
    u.mark_activity();
    u.movement = crate::MovementPoints::ZERO;
}
pub fn city_owner_changed(game: &mut Game, city: CityId) {
    cancel_city_routes(game, city);
}
fn cancel_city_routes(game: &mut Game, city: CityId) {
    let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    if stock {
        // Capture replaces the stock city registration even when the simulator keeps its CityId.
        game.systems
            .npc
            .city_state_trade_connections
            .forget_city(city);
    }
    let ids: Vec<_> = game
        .trade_routes
        .iter()
        .filter_map(|(id, r)| (r.origin == city || r.destination == city).then_some(id))
        .collect();
    for id in ids {
        cancel_except(game, id, Some(city));
    }
    if stock && let Some(state) = game.cities.get(city) {
        let owner = state.owner;
        for trader in game.units.ids_at_plot_in_entry_order(state.plot) {
            let unit = game.units.get(trader).unwrap();
            if unit.owner == owner && is_trader(&unit.kind) && !is_active_trader(game, trader) {
                recall_stock_trader(game, trader, None, Some(city));
            }
        }
    }
}
pub fn city_removed(game: &mut Game, city: CityId) {
    cancel_city_routes(game, city);
    game.systems.trade.trading_posts.remove(&city);
}
/// Advance the owner's ongoing routes by a turn for standalone callers.
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    advance_owner_routes(rules, game, actor, false)
}

pub(crate) fn settle_end_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    advance_owner_routes(rules, game, actor, true)
}

fn advance_owner_routes(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    skip_launch: bool,
) -> Vec<String> {
    let ids: Vec<_> = game
        .trade_routes
        .iter()
        .filter_map(|(id, r)| (r.owner == actor).then_some(id))
        .collect();
    let mut events = Vec::new();
    for id in ids {
        let launched = game.systems.trade.launched_this_activation.remove(&id);
        if launched && skip_launch {
            let route = game.trade_routes.get(id).unwrap();
            if route.started_turn.is_some() && route.is_operating(game) {
                events.extend(complete_route_if_ready(rules, game, id));
            }
        } else {
            events.extend(advance_route(rules, game, id));
        }
    }
    events
}

fn advance_route(rules: &Ruleset, game: &mut Game, id: TradeRouteId) -> Option<String> {
    let mut r = game.trade_routes.get(id).unwrap().clone();
    let actor = r.owner;
    if !r.is_operating(game) {
        cancel(game, id);
        return None;
    }
    let next_index = if r.returning {
        r.path_index - 1
    } else {
        r.path_index + 1
    };
    // Stock Traders follow their established itinerary even when a segment changes.
    if rules.id != crate::content::STOCK_RULESET_ID {
        let current = (
            r.path[r.path_index],
            r.domain_at(game, r.path_index) == RouteDomain::Sea,
        );
        let next = (
            r.path[next_index],
            r.domain_at(game, next_index) == RouteDomain::Sea,
        );
        if path::cliff_blocked(rules, game, actor, current, next, false)
            || !path::step_allowed(rules, game, actor, r.origin, r.destination, current, next)
        {
            cancel(game, id);
            return Some("Trade route interrupted by an impassable route segment".into());
        }
    }
    r.elapsed_turns += 1;
    r.path_index = next_index;
    let previous = game.units.get(r.trader).unwrap().plot;
    let plot = r.path[r.path_index];
    let water = r.domain_at(game, r.path_index) == RouteDomain::Sea;
    let embarked = water && !crate::bridges::stock_deck(rules, game, plot);
    let u = game.units.relocate(r.trader, plot).unwrap();
    u.mark_activity();
    u.embarked = embarked;
    u.movement = crate::MovementPoints::ZERO;
    if crate::civilization::traits::has(
        rules,
        game.players.get(actor).unwrap(),
        crate::civilization::traits::Trait::Nihithaw,
    ) && game.board.get(plot).is_some_and(|p| p.owner.is_none())
    {
        let city = game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == actor)
            .filter_map(|(id, c)| {
                game.board
                    .distance(c.plot, plot)
                    .filter(|d| *d <= 3)
                    .map(|distance| (distance, id))
            })
            .min()
            .map(|(_, id)| id);
        if let Some(city) = city {
            crate::lifecycle::set_plot_owner(game, plot, Some(actor));
            game.cities.get_mut(city).unwrap().territory.insert(plot);
        }
    }
    crate::engine::emit_game_event(
        game,
        crate::engine::GameEvent::UnitMoved {
            actor,
            unit: r.trader,
            from: previous,
            to: plot,
        },
    );
    let road = crate::RouteTier::for_era(game.players.get(actor).unwrap().era);
    if let Some(tile) = game
        .board
        .get_mut(plot)
        .filter(|tile| road > tile.road && !crate::query::is_water(tile))
    {
        tile.road = road;
        tile.route_pillaged = false;
    }
    if r.path_index == r.path.len() - 1 {
        r.returning = true;
    }
    let returned = r.path_index == 0;
    if returned {
        r.returning = false;
    }
    *game.trade_routes.get_mut(id).unwrap() = r;
    if returned {
        complete_route_if_ready(rules, game, id)
    } else {
        None
    }
}

fn complete_route_if_ready(rules: &Ruleset, game: &mut Game, id: TradeRouteId) -> Option<String> {
    let route = game.trade_routes.get(id)?;
    if route_age(game, route) < minimum_age(game)
        || game.cities.get(route.origin)?.plot != game.units.get(route.trader)?.plot
    {
        return None;
    }
    let route = remove_route(game, id).expect("the completed Trade Route exists");
    for city in [route.origin, route.destination] {
        establish_post(rules, game, city, route.owner);
    }
    crate::environment::historic_moment(
        game,
        route.owner,
        crate::environment::HistoricMoment::TradeCompleted {
            route: u64::from(id.0),
        },
    );
    Some("Trade route completed; Trader awaits a destination".into())
}

pub fn remaining_turns(game: &Game, route: &TradeRoute) -> u32 {
    let length = route.path.len().saturating_sub(1) as u32;
    if length == 0 {
        return 0;
    }
    let trip = 2 * length;
    let minimum = minimum_age(game);
    if let Some(started_turn) = route.started_turn {
        // The launch move already happened. The next movement is next turn
        // on launch, and on the current turn at a later owner closing.
        let age = game.turn.saturating_sub(started_turn);
        let first_eligible_step = minimum.saturating_sub(age) + u32::from(age != 0);
        let progress = route.elapsed_turns % trip;
        let next_return = (progress + first_eligible_step).div_ceil(trip) * trip;
        next_return - progress
    } else {
        let target = (minimum + 1).div_ceil(trip) * trip;
        target.saturating_sub(route.elapsed_turns)
    }
}

fn route_age(game: &Game, route: &TradeRoute) -> u32 {
    route.started_turn.map_or_else(
        || route.elapsed_turns.saturating_sub(1),
        |started_turn| game.turn.saturating_sub(started_turn),
    )
}

fn minimum_age(game: &Game) -> u32 {
    let era_delta = match game.world.era {
        Era::Ancient | Era::Classical => 0,
        Era::Medieval | Era::Renaissance => 10,
        Era::Industrial | Era::Modern | Era::Atomic => 20,
        Era::Information | Era::Future => 30,
    };
    let speed = u64::from(crate::environment::speed_percent(game));
    let turn_delta = (20 * speed / 100 + era_delta * speed / 100).max(1);
    u32::try_from(turn_delta).expect("trade duration fits in u32")
}
pub fn validate_state(game: &Game) -> Result<(), String> {
    for id in &game.systems.trade.launched_this_activation {
        if !game
            .trade_routes
            .get(*id)
            .is_some_and(|r| r.elapsed_turns == 1)
        {
            return Err("invalid launched trade route reference".into());
        }
    }
    for (city, owners) in &game.systems.trade.trading_posts {
        if !game.cities.contains(*city) || owners.iter().any(|p| !game.players.contains(*p)) {
            return Err("invalid trading post references".into());
        }
    }
    for (id, legs) in &game.systems.trade.portal_legs {
        if game.ruleset_id != crate::content::STOCK_RULESET_ID
            || legs.is_empty()
            || !game.trade_routes.contains(*id)
        {
            return Err("invalid trade portal leg reference".into());
        }
    }
    let mut traders = BTreeSet::new();
    let mut pairs = BTreeSet::new();
    for (id, r) in game.trade_routes.iter() {
        let u = game.units.get(r.trader).ok_or("route Trader missing")?;
        if r.started_turn.is_some_and(|turn| turn > game.turn) {
            return Err("trade route starts after the current turn".into());
        }
        if r.path.len() < 2 || r.path_index >= r.path.len() {
            return Err("invalid trade route path/progress".into());
        }
        if !r.path_domains.is_empty() && r.path_domains.len() != r.path.len() {
            return Err("trade itinerary domain length mismatch".into());
        }
        if r.path_domains.is_empty()
            && r.path.iter().any(|plot| {
                game.board
                    .get(*plot)
                    .and_then(|p| p.district)
                    .and_then(|id| game.districts.get(id))
                    .is_some_and(|d| matches!(d.layout, DistrictLayout::NavalPassage { .. }))
                    || matches!(
                        crate::production::wonder_layout(game, *plot),
                        Some(WonderLayout::Canal(_) | WonderLayout::Bridge { .. })
                    )
            })
        {
            return Err("transport route lacks its chosen leg domains".into());
        }
        let length = r.path.len() - 1;
        let portal_legs = game.systems.trade.portal_legs.get(&id);
        if portal_legs
            .and_then(|legs| legs.last())
            .is_some_and(|&leg| leg >= length)
        {
            return Err("trade portal leg outside route path".into());
        }
        let progress = if r.returning {
            2 * length - r.path_index.min(2 * length)
        } else {
            r.path_index
        };
        if length > 0 && r.elapsed_turns as usize % (2 * length) != progress
            || !pairs.insert((r.origin, r.destination))
            || r.returning && r.path_index == 0
            || !r.returning && r.path_index + 1 == r.path.len()
            || u.owner != r.owner
            || !is_trader(&u.kind)
            || !traders.insert(r.trader)
            || r.path.len() < 2
            || r.path_index >= r.path.len()
            || r.path[r.path_index] != u.plot
            || r.path.first().copied() != game.cities.get(r.origin).map(|c| c.plot)
            || r.path.last().copied() != game.cities.get(r.destination).map(|c| c.plot)
            || r.path.windows(2).enumerate().any(|(index, edge)| {
                let portal = portal_legs.is_some_and(|legs| legs.contains(&index));
                game.board.get(edge[0]).is_none()
                    || game.board.get(edge[1]).is_none()
                    || if portal {
                        game.board
                            .distance(edge[0], edge[1])
                            .is_none_or(|distance| distance < 2)
                            || r.path_domains.get(index..index + 2) != Some(&[RouteDomain::Land; 2])
                    } else {
                        game.board.distance(edge[0], edge[1]) != Some(1)
                    }
            })
        {
            return Err("invalid trade route unit/path references".into());
        }
    }
    Ok(())
}
pub(crate) fn can_plunder_with(rules: &Ruleset, actor: PlayerId, unit: &Unit) -> bool {
    unit.owner == actor
        && unit.hp > 0
        && !unit.movement.is_empty()
        && rules.units.get(unit.kind.as_str()).is_some_and(|d| {
            d.domain != Domain::Air
                && (!unit.embarked || d.can_fight_while_embarked)
                && (d.melee > 0 || d.ranged > 0 || d.bombard > 0)
        })
}

/// A same-plot Trader is a plunder contact if its owner is at war with the attacker.
pub(crate) fn plunder_contact(game: &Game, actor: PlayerId, owner: PlayerId, kind: &str) -> bool {
    is_trader(kind) && game.players.contains(owner) && crate::systems::is_at_war(game, actor, owner)
}

pub fn validate_plunder(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    route: TradeRouteId,
) -> Result<(), String> {
    assess_plunder(rules, game, actor, unit, route).map(|_| ())
}

fn assess_plunder(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    route: TradeRouteId,
) -> Result<Vec<TradeRouteId>, String> {
    let attacker = game.units.get(unit).ok_or("unknown plundering unit")?;
    if !can_plunder_with(rules, actor, attacker) {
        return Err("unit cannot plunder trade routes".into());
    }
    let witness = game.trade_routes.get(route).ok_or("unknown route")?;
    if !game.units.get(witness.trader).is_some_and(|trader| {
        trader.plot == attacker.plot
            && trader.owner == witness.owner
            && trader.hp > 0
            && plunder_contact(game, actor, trader.owner, &trader.kind)
    }) {
        return Err("plundering unit must share a plot with an enemy Trader".into());
    }

    let sea = game
        .board
        .get(attacker.plot)
        .is_some_and(crate::query::is_water);
    let targets: Vec<_> = game
        .units
        .ids_at_plot_in_entry_order(attacker.plot)
        .into_iter()
        .filter_map(|id| {
            let trader = game.units.get(id)?;
            if trader.hp <= 0 || !plunder_contact(game, actor, trader.owner, &trader.kind) {
                return None;
            }
            let route = unit_route(game, id)?;
            let active = game.trade_routes.get(route)?;
            (trader.owner == active.owner && !plunder_immune(rules, game, trader, sea))
                .then_some(route)
        })
        .collect();
    if targets.is_empty() {
        return Err("no eligible trade routes on the plot".into());
    }
    Ok(targets)
}

fn plunder_immune(rules: &Ruleset, game: &Game, trader: &Unit, sea: bool) -> bool {
    crate::ordinary_content::active_policy_effects(rules, game, trader.owner)
        .any(|e| e == &crate::ordinary_content::PolicyEffect::TraderImmune)
        || crate::environment::trader_plunder_immune(game, trader.owner)
        || (sea && crate::diplomacy::citystate_trade_pillage_immune(game, trader.owner))
        || crate::civilization::complete::trader_guarded(game, trader, sea)
}

pub(crate) struct PlunderPlan {
    actor: PlayerId,
    unit: UnitId,
    routes: Vec<TradeRouteId>,
}

pub(crate) fn prepare_plunder(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    route: TradeRouteId,
) -> Result<PlunderPlan, String> {
    let routes = assess_plunder(rules, game, actor, unit, route)?;
    Ok(PlunderPlan {
        actor,
        unit,
        routes,
    })
}

/// Apply a single route's plunder effects after the caller checks its prerequisites.
pub fn plunder(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    unit: UnitId,
    route: TradeRouteId,
) -> Vec<String> {
    PlunderPlan {
        actor,
        unit,
        routes: vec![route],
    }
    .apply(rules, game)
}

fn plunder_reward_percent(rules: &Ruleset, game: &Game, actor: PlayerId, unit: UnitId) -> i128 {
    let mut percent = crate::modifier::pillage_reward_percent(
        rules,
        game,
        actor,
        crate::modifier::PillageRewardChannel::TradeRoutePlunder,
    );
    if let Some(definition) = game
        .units
        .get(unit)
        .and_then(|u| rules.units.get(u.kind.as_str()))
    {
        if definition.domain == Domain::Sea
            && game.players.get(actor).is_some_and(|p| {
                crate::civilization::traits::has(
                    rules,
                    p,
                    crate::civilization::traits::Trait::DrakeLegacy,
                )
            })
        {
            percent += 100;
        }
        if matches!(
            definition.class,
            UnitClass::NavalMelee
                | UnitClass::NavalRanged
                | UnitClass::NavalRaider
                | UnitClass::NavalCarrier
        ) {
            percent += i128::from(crate::culture::empire_bonus(
                game,
                actor,
                crate::culture::EmpireBonusKind::SeaPlunder,
            ));
        }
    }
    percent.max(0)
}

fn plunder_gold(rules: &Ruleset, game: &Game, route: &TradeRoute, percent: i128) -> i32 {
    let (origin, destination) = yields::plunder_yields(rules, game, route);
    let weighted_yields = |yields: crate::yields::Yields| {
        i128::from(yields.gold)
            + 2 * [
                yields.food,
                yields.production,
                yields.science,
                yields.culture,
                yields.faith,
            ]
            .into_iter()
            .map(i128::from)
            .sum::<i128>()
    };
    let speed = i128::from(crate::environment::speed_percent(game));
    let half_duration = (20 * speed / 100) / 2;
    let base =
        ((weighted_yields(origin) + weighted_yields(destination)) * half_duration / 100).max(50);
    let gold = base + base * percent / 100;
    (gold * 100).min(i128::from(i32::MAX)) as i32
}

impl PlunderPlan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let percent = plunder_reward_percent(rules, game, self.actor, self.unit);
        let mut events = Vec::with_capacity(self.routes.len());
        for id in self.routes {
            let route = remove_route(game, id).unwrap();
            let gold = plunder_gold(rules, game, &route, percent);
            let player = game.players.get_mut(self.actor).unwrap();
            player.gold.add_yield_cents(i64::from(gold));
            crate::lifecycle::remove_unit(rules, game, route.trader);
            events.push(format!("Trade route plundered for {} Gold", gold / 100));
        }
        let unit = game.units.get_mut(self.unit).unwrap();
        unit.mark_activity();
        unit.movement = crate::MovementPoints::ZERO;
        events
    }
}
/// Remembered and owned endpoint candidates for the trade menu.
fn known_destination_ids(player: &Player) -> BTreeSet<CityId> {
    player
        .known_plots
        .values()
        .filter_map(|tile| tile.city)
        .chain(player.cities.iter().copied())
        .collect()
}

/// One selection from the same bounded permissions as the exported trade menu.
pub(crate) fn allows_order(rules: &Ruleset, game: &Game, actor: PlayerId, order: &Command) -> bool {
    let trader = match *order {
        Command::Establish { trader, .. } | Command::ChangeOrigin { trader, .. } => trader,
    };
    let Some(player) = game.players.get(actor) else {
        return false;
    };
    let Ok(unit) = ready_trader(game, actor, trader) else {
        return false;
    };
    if !player.units.contains(&trader) {
        return false;
    }
    let from = owned_origin(game, actor, unit.plot);
    match *order {
        Command::Establish { destination, .. } => {
            let Some(from) = from else {
                return false;
            };
            is_known_destination(game, actor, player, destination)
                && capacity_available(rules, game, actor, player)
                && assess_destination(rules, game, actor, from, destination, true).is_ok()
                && find_itinerary(rules, game, actor, from, destination).is_some()
        }
        Command::ChangeOrigin { city, .. } => {
            player.cities.contains(&city) && assess_origin_change(game, actor, from, city).is_ok()
        }
    }
}

/// Selectable orders for a single Trader, using one shared reachability search.
pub(crate) fn orders_for_trader(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    trader: UnitId,
) -> Vec<Command> {
    let Some(player) = game.players.get(actor) else {
        return Vec::new();
    };
    let Ok(unit) = ready_trader(game, actor, trader) else {
        return Vec::new();
    };
    if !player.units.contains(&trader) {
        return Vec::new();
    }
    let from = owned_origin(game, actor, unit.plot);
    let destinations = from
        .filter(|_| capacity_available(rules, game, actor, player))
        .map_or_else(BTreeSet::new, |from| {
            reachable_orders(rules, game, actor, from, &known_destination_ids(player))
        });
    let transfers = origin_changes(game, actor, player, from);
    let mut orders = Vec::new();
    extend_orders(&mut orders, trader, &destinations, &transfers);
    orders
}

fn capacity_available(rules: &Ruleset, game: &Game, actor: PlayerId, player: &Player) -> bool {
    player.kind == PlayerKind::Major
        && active_route_count(game, actor) < crate::query::trade_capacity(rules, game, actor)
}

fn reachable_orders(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    destinations: &BTreeSet<CityId>,
) -> BTreeSet<CityId> {
    let candidates: Vec<_> = destinations
        .iter()
        .copied()
        .filter(|&destination| {
            assess_destination(rules, game, actor, from, destination, true).is_ok()
        })
        .collect();
    path::reachable_destinations(rules, game, actor, from, &candidates)
}

fn origin_changes(
    game: &Game,
    actor: PlayerId,
    player: &Player,
    from: Option<CityId>,
) -> Vec<CityId> {
    player
        .cities
        .iter()
        .copied()
        .filter(|&city| assess_origin_change(game, actor, from, city).is_ok())
        .collect()
}

fn extend_orders(
    orders: &mut Vec<Command>,
    trader: UnitId,
    destinations: &BTreeSet<CityId>,
    transfers: &[CityId],
) {
    orders.extend(destinations.iter().map(|&destination| Command::Establish {
        trader,
        destination,
    }));
    orders.extend(
        transfers
            .iter()
            .map(|&city| Command::ChangeOrigin { trader, city }),
    );
}

/// The trade menu considers remembered endpoints and owned cities.
/// Admission uses current permissions and leaves the actor's map memory intact.
pub(crate) fn available_orders(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    capacity: impl FnOnce() -> usize,
) -> Vec<Command> {
    let Some(player) = game.players.get(actor) else {
        return Vec::new();
    };
    let mut traders = player
        .units
        .iter()
        .copied()
        .filter_map(|trader| {
            let unit = game.units.get(trader)?;
            if !idle_owned_trader(game, actor, trader, unit) {
                return None;
            }
            Some((trader, owned_origin(game, actor, unit.plot)))
        })
        .peekable();
    if traders.peek().is_none() {
        return Vec::new();
    }
    let capacity_available =
        player.kind == PlayerKind::Major && active_route_count(game, actor) < capacity();
    let destinations = if capacity_available {
        known_destination_ids(player)
    } else {
        BTreeSet::new()
    };
    let mut orders = Vec::new();
    let mut by_origin = BTreeMap::new();
    for (trader, from) in traders {
        let (establish, transfers) = by_origin.entry(from).or_insert_with(|| {
            let establish = from.map_or_else(BTreeSet::new, |from| {
                reachable_orders(rules, game, actor, from, &destinations)
            });
            let transfers = origin_changes(game, actor, player, from);
            (establish, transfers)
        });
        extend_orders(&mut orders, trader, establish, transfers);
    }
    orders
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preview {
    pub origin: CityId,
    pub destination: CityId,
    pub path: Vec<PlotId>,
    #[serde(default)]
    pub path_domains: Vec<RouteDomain>,
    pub duration: u32,
    pub yields: crate::yields::Yields,
    /// Whether the new infrastructure trait estimate omitted no hidden facts.
    /// This does not certify completeness of all pre-existing preview mechanics.
    #[serde(default)]
    pub yields_complete: bool,
}
/// Read-only legal destination preview. Infrastructure trait estimates include
/// only currently visible remote improvements; settled income uses live facts.
pub fn preview(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    trader: UnitId,
    destination: CityId,
) -> Result<Preview, String> {
    validate(
        rules,
        game,
        actor,
        &Command::Establish {
            trader,
            destination,
        },
    )?;
    let origin = origin(game, actor, trader)?;
    let itinerary = find_itinerary(rules, game, actor, origin, destination).unwrap();
    let route = TradeRoute {
        owner: actor,
        origin,
        destination,
        trader,
        path: itinerary.path,
        path_domains: itinerary.domains,
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    };
    let (route_yields, yields_complete) =
        yields::route_yields_for_viewer(rules, game, &route, Some(actor));
    Ok(Preview {
        origin,
        destination,
        path: route.path.clone(),
        path_domains: route.path_domains.clone(),
        duration: remaining_turns(game, &route),
        yields: route_yields,
        yields_complete,
    })
}
/// Called before destroying a unit through combat or another shared unit-removal path.
/// Destruction ends its contract; it does not recall or recreate the Trader.
pub fn unit_removed(game: &mut Game, unit: UnitId) {
    let ids: Vec<_> = game
        .trade_routes
        .iter()
        .filter_map(|(id, r)| (r.trader == unit).then_some(id))
        .collect();
    for id in ids {
        remove_route(game, id);
    }
}
/// Defensive cleanup for removed units, separate from command legality.
pub fn reconcile(game: &mut Game) {
    let missing: Vec<_> = game
        .trade_routes
        .iter()
        .filter_map(|(id, r)| (!game.units.contains(r.trader)).then_some(id))
        .collect();
    for id in missing {
        remove_route(game, id);
    }
    game.systems.trade.trading_posts.retain(|city, owners| {
        owners.retain(|owner| game.players.contains(*owner));
        game.cities.contains(*city) && !owners.is_empty()
    });
}
