//! Deterministic ordinary trade routes. The unit store owns every Trader's position.
mod path;
mod yields;
use crate::{
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass},
};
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
}
impl TradeRoute {
    /// Eligibility for a live route or an idle Trader's preview.
    /// Passage along its next leg is checked when the Trader advances.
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
            if !known_destination_ids(player).contains(&destination) {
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
            let u = game.units.get_mut(trader).unwrap();
            u.mark_activity();
            u.plot = plot;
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
            });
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
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let mut out = Vec::new();
    for (trader, _) in game
        .units
        .iter()
        .filter(|(id, u)| idle_owned_trader(game, actor, *id, u))
    {
        for (destination, c) in game.cities.iter() {
            out.push(Command::Establish {
                trader,
                destination,
            });
            if c.owner == actor {
                out.push(Command::ChangeOrigin {
                    trader,
                    city: destination,
                });
            }
        }
    }
    out.retain(|c| validate(rules, game, actor, c).is_ok());
    out
}
/// Cancelled routes return the original unit to a surviving owned city; no new unit is minted.
pub fn cancel(game: &mut Game, id: TradeRouteId) {
    cancel_except(game, id, None);
}
fn remove_route(game: &mut Game, id: TradeRouteId) -> Option<TradeRoute> {
    game.systems.trade.launched_this_activation.remove(&id);
    game.trade_routes.remove(id)
}
fn cancel_except(game: &mut Game, id: TradeRouteId, excluded: Option<CityId>) {
    let Some(r) = remove_route(game, id) else {
        return;
    };
    let Some(u) = game
        .units
        .get_mut(r.trader)
        .filter(|u| u.owner == r.owner && is_trader(&u.kind) && u.hp > 0)
    else {
        return;
    };
    let home = game
        .cities
        .get(r.origin)
        .filter(|c| c.owner == r.owner && excluded != Some(r.origin))
        .map(|c| c.plot)
        .or_else(|| {
            game.cities
                .iter()
                .find_map(|(id, c)| (c.owner == r.owner && excluded != Some(id)).then_some(c.plot))
        });
    if let Some(plot) = home {
        u.plot = plot;
        u.embarked = false;
    }
    u.mark_activity();
    u.movement = crate::MovementPoints::ZERO;
}
pub fn city_owner_changed(game: &mut Game, city: CityId) {
    cancel_city_routes(game, city);
}
fn cancel_city_routes(game: &mut Game, city: CityId) {
    let ids: Vec<_> = game
        .trade_routes
        .iter()
        .filter_map(|(id, r)| (r.origin == city || r.destination == city).then_some(id))
        .collect();
    for id in ids {
        cancel_except(game, id, Some(city));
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
        if !(launched && skip_launch) {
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
    if crate::cliffs::surface_blocked(
        game,
        actor,
        r.path[r.path_index],
        r.path[next_index],
        r.domain_at(game, r.path_index) == RouteDomain::Sea,
        r.domain_at(game, next_index) == RouteDomain::Sea,
    ) || !path::step_allowed(
        rules,
        game,
        actor,
        r.origin,
        r.destination,
        (
            r.path[r.path_index],
            r.domain_at(game, r.path_index) == RouteDomain::Sea,
        ),
        (
            r.path[next_index],
            r.domain_at(game, next_index) == RouteDomain::Sea,
        ),
    ) {
        cancel(game, id);
        return Some("Trade route interrupted by an impassable route segment".into());
    }
    r.elapsed_turns += 1;
    r.path_index = next_index;
    let previous = game.units.get(r.trader).unwrap().plot;
    let plot = r.path[r.path_index];
    let water = r.domain_at(game, r.path_index) == RouteDomain::Sea;
    let u = game.units.get_mut(r.trader).unwrap();
    u.mark_activity();
    u.plot = plot;
    u.embarked = water;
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
    for tile in [previous, plot] {
        if let Some(tile) = game
            .board
            .get_mut(tile)
            .filter(|t| !crate::query::is_water(t))
        {
            tile.upgrade_route(road);
        }
    }
    if r.path_index == r.path.len() - 1 {
        r.returning = true;
    }
    if r.path_index == 0 {
        r.returning = false;
        if r.elapsed_turns >= minimum_duration(game)
            && game
                .cities
                .get(r.origin)
                .is_some_and(|city| city.plot == plot)
        {
            for city in [r.origin, r.destination] {
                establish_post(rules, game, city, actor);
            }
            crate::environment::historic_moment(
                game,
                actor,
                crate::environment::HistoricMoment::TradeCompleted {
                    route: u64::from(id.0),
                },
            );
            remove_route(game, id);
            return Some("Trade route completed; Trader awaits a destination".into());
        }
    }
    *game.trade_routes.get_mut(id).unwrap() = r;
    None
}
pub fn remaining_turns(game: &Game, route: &TradeRoute) -> u32 {
    let length = route.path.len().saturating_sub(1) as u32;
    if length == 0 {
        return 0;
    }
    let trip = 2 * length;
    let minimum = minimum_duration(game);
    let target = minimum.div_ceil(trip) * trip;
    target.saturating_sub(route.elapsed_turns)
}
fn minimum_duration(game: &Game) -> u32 {
    let era_delta = match game.world.era {
        Era::Ancient | Era::Classical => 0,
        Era::Medieval | Era::Renaissance => 10,
        Era::Industrial | Era::Modern | Era::Atomic => 20,
        Era::Information | Era::Future => 30,
    };
    let speed = u64::from(crate::environment::speed_percent(game));
    let turn_delta = (20 * speed / 100 + era_delta * speed / 100).max(1);
    // Count the command turn's move in addition to the elapsed-turn threshold.
    1 + u32::try_from(turn_delta).expect("trade duration fits in u32")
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
    let mut traders = BTreeSet::new();
    let mut pairs = BTreeSet::new();
    for (_, r) in game.trade_routes.iter() {
        let u = game.units.get(r.trader).ok_or("route Trader missing")?;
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
            || r.path
                .windows(2)
                .any(|w| !game.board.neighbors(w[0]).contains(&w[1]))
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
        && !unit.embarked
        && rules.units.get(unit.kind.as_str()).is_some_and(|d| {
            d.domain != Domain::Air
                && d.melee > 0
                && !matches!(
                    d.class,
                    UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                )
        })
}

pub(crate) fn plunder_reaches(
    rules: &Ruleset,
    unit: &Unit,
    trader_plot: PlotId,
    leg: RouteDomain,
    bridge_deck: bool,
    adjacent_coastal_raider: bool,
) -> bool {
    let same_surface = !bridge_deck
        || crate::bridges::deck_unit(rules, &unit.kind, unit.embarked)
            == (leg == RouteDomain::Land);
    unit.plot == trader_plot && same_surface || adjacent_coastal_raider && leg == RouteDomain::Land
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

struct PlunderTarget {
    route: TradeRouteId,
    trader: UnitId,
    leg: RouteDomain,
}

impl PlunderTarget {
    fn current(game: &Game, route: TradeRouteId, active: &TradeRoute) -> Self {
        Self {
            route,
            trader: active.trader,
            leg: active.domain_at(game, active.path_index),
        }
    }
}

fn assess_plunder(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    route: TradeRouteId,
) -> Result<PlunderTarget, String> {
    let r = game.trade_routes.get(route).ok_or("unknown route")?;
    let trader = game.units.get(r.trader).ok_or("missing Trader")?;
    let u = game.units.get(unit).ok_or("unknown plundering unit")?;
    if !can_plunder_with(rules, actor, u)
        || !crate::systems::is_at_war(game, actor, r.owner)
        || !crate::visibility::unit_visible(rules, game, actor, r.trader)
    {
        return Err("cannot plunder this route".into());
    }
    let target = PlunderTarget::current(game, route, r);
    let coastal = game.board.distance(u.plot, trader.plot) == Some(1)
        && crate::civilization::complete::can_coastal_raid(rules, game, unit);
    if !plunder_reaches(
        rules,
        u,
        trader.plot,
        target.leg,
        u.plot == trader.plot && crate::bridges::deck(rules, game, trader.plot),
        coastal,
    ) {
        return Err("plundering unit must reach the Trader".into());
    }
    let sea = target.leg == RouteDomain::Sea;
    if crate::ordinary_content::active_policy_effects(rules, game, r.owner)
        .any(|e| e == &crate::ordinary_content::PolicyEffect::TraderImmune)
        || crate::environment::trader_plunder_immune(game, r.owner)
        || (sea && crate::diplomacy::citystate_trade_pillage_immune(game, r.owner))
        || crate::civilization::complete::trader_protected_on_leg(game, trader, sea)
    {
        return Err("cannot plunder this route".into());
    }
    Ok(target)
}

pub(crate) struct PlunderPlan {
    actor: PlayerId,
    unit: UnitId,
    target: PlunderTarget,
    gold: i32,
}

pub(crate) fn prepare_plunder(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    route: TradeRouteId,
) -> Result<PlunderPlan, String> {
    let target = assess_plunder(rules, game, actor, unit, route)?;
    Ok(PlunderPlan::resolve(rules, game, actor, unit, target))
}

/// Apply route plunder after the caller has checked its prerequisites.
pub fn plunder(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    unit: UnitId,
    route: TradeRouteId,
) -> Vec<String> {
    let active = game.trade_routes.get(route).unwrap();
    let target = PlunderTarget::current(game, route, active);
    PlunderPlan::resolve(rules, game, actor, unit, target).apply(rules, game)
}

impl PlunderPlan {
    fn resolve(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        unit: UnitId,
        target: PlunderTarget,
    ) -> Self {
        let mut percent = if target.leg == RouteDomain::Sea {
            i128::from(crate::culture::empire_bonus(
                game,
                actor,
                crate::culture::EmpireBonusKind::SeaPlunder,
            ))
        } else {
            0
        };
        percent += crate::modifier::pillage_reward_percent(
            rules,
            game,
            actor,
            crate::modifier::PillageRewardChannel::TradeRoutePlunder,
        );
        if game
            .units
            .get(unit)
            .and_then(|u| rules.units.get(u.kind.as_str()))
            .is_some_and(|d| d.domain == Domain::Sea)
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
        let gold = (100 * (100 + percent).max(0)).min(i128::from(i32::MAX)) as i32;
        Self {
            actor,
            unit,
            target,
            gold,
        }
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        remove_route(game, self.target.route).unwrap();
        game.players
            .get_mut(self.actor)
            .unwrap()
            .add_generated_gold_saturating(self.gold);
        let unit = game.units.get_mut(self.unit).unwrap();
        unit.mark_activity();
        unit.movement = crate::MovementPoints::ZERO;
        crate::lifecycle::remove_unit(rules, game, self.target.trader);
        vec![format!(
            "Trade route plundered for {} Gold",
            self.gold / 100
        )]
    }
}
/// Foreign observations reveal a currently visible traveller, never its hidden itinerary.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RouteView {
    pub id: TradeRouteId,
    pub owner: PlayerId,
    pub trader: UnitId,
    pub plot: PlotId,
    pub owned: Option<OwnedRouteView>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OwnedRouteView {
    pub origin: CityId,
    pub destination: CityId,
    pub path: Vec<PlotId>,
    #[serde(default)]
    pub path_domains: Vec<RouteDomain>,
    pub returning: bool,
    pub remaining_turns: u32,
    pub yields: crate::yields::Yields,
}
pub fn visible_routes(rules: &Ruleset, game: &Game, viewer: PlayerId) -> Vec<RouteView> {
    if !game.players.contains(viewer) {
        return Vec::new();
    }
    game.trade_routes
        .iter()
        .filter_map(|(id, r)| {
            let unit = game.units.get(r.trader)?;
            if !crate::visibility::unit_visible(rules, game, viewer, r.trader) {
                return None;
            }
            Some(RouteView {
                id,
                owner: r.owner,
                trader: r.trader,
                plot: unit.plot,
                owned: (r.owner == viewer).then(|| OwnedRouteView {
                    origin: r.origin,
                    destination: r.destination,
                    path: r.path.clone(),
                    path_domains: r.path_domains.clone(),
                    returning: r.returning,
                    remaining_turns: remaining_turns(game, r),
                    yields: route_yields(rules, game, r),
                }),
            })
        })
        .collect()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Observation {
    /// Own currently usable route capacity; None means this view was imported without the fact.
    #[serde(default)]
    pub capacity: Option<usize>,
    /// Current route-selection permissions for owned, idle Traders. No hidden
    /// destination records, itinerary, yields or denial reasons are disclosed.
    /// Missing imported permission context is distinct from an empty menu.
    #[serde(default)]
    pub available_orders: Option<Vec<Command>>,
    pub routes: Vec<RouteView>,
    pub trading_posts: Vec<CityId>,
}
pub fn observe(rules: &Ruleset, game: &Game, viewer: PlayerId) -> Observation {
    let capacity = crate::query::trade_capacity(rules, game, viewer);
    Observation {
        capacity: Some(capacity),
        available_orders: Some(available_orders(rules, game, viewer, capacity)),
        routes: visible_routes(rules, game, viewer),
        trading_posts: game
            .systems
            .trade
            .trading_posts
            .iter()
            .filter_map(|(city, owners)| owners.contains(&viewer).then_some(*city))
            .collect(),
    }
}

pub(crate) fn observe_routes(rules: &Ruleset, game: &Game, viewer: PlayerId) -> Observation {
    Observation {
        capacity: None,
        available_orders: None,
        routes: visible_routes(rules, game, viewer),
        trading_posts: Vec::new(),
    }
}
/// Actor-bounded endpoint identity, checked before consulting a live city record.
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
            let (Some(from), Some(to)) = (from, game.cities.get(destination)) else {
                return false;
            };
            // The city lookup gives the exact chart key. A guessed ID never
            // reaches admission or route search without this identity proof.
            (is_charted_destination(player, destination, to.plot)
                || to.owner == actor && player.cities.contains(&destination))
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

/// The public trade-selection menu is a bounded permission query, not a
/// remote-city query. Only remembered endpoints and owned cities are candidates;
/// admission's domain rules supply current permission without rewriting memory.
fn available_orders(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    capacity: usize,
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
    let capacity_available = player.kind == PlayerKind::Major
        && capacity > 0
        && active_route_count(game, actor) < capacity;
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
