use super::PlayerView;
use crate::{
    ids::{CityId, PlayerId, PlotId, TradeRouteId, UnitId},
    model::Unit,
    query,
    trade::{self, Command, RouteDomain},
    visibility::unit_visible,
    yields::Yields,
};

/// The current position of a visible Trader on an active route.
#[derive(Clone, Debug)]
pub struct TradeRouteView<'g> {
    pub id: TradeRouteId,
    pub owner: PlayerId,
    pub trader: UnitId,
    pub plot: PlotId,
    pub owned: Option<OwnedTradeRouteView<'g>>,
}

/// Itinerary and income disclosed to the route's owner.
#[derive(Clone, Debug)]
pub struct OwnedTradeRouteView<'g> {
    pub origin: CityId,
    pub destination: CityId,
    pub path: &'g [PlotId],
    pub path_domains: &'g [RouteDomain],
    pub returning: bool,
    pub remaining_turns: u32,
    pub yields: Yields,
}

impl<'g> PlayerView<'g> {
    /// The active player's total Trade Route capacity.
    pub fn trade_capacity(&self) -> usize {
        query::trade_capacity(self.rules, self.game, self.actor)
    }

    /// Cities where the active player has a Trading Post, in city ID order.
    pub fn trading_posts(&self) -> impl Iterator<Item = CityId> + use<'g> {
        let actor = self.actor;
        self.game
            .systems
            .trade
            .trading_posts
            .iter()
            .filter_map(move |(&city, owners)| owners.contains(&actor).then_some(city))
    }

    /// Active routes whose Traders are visible, in route ID order.
    pub fn trade_routes(&self) -> impl Iterator<Item = TradeRouteView<'g>> + use<'g> {
        let (rules, game, actor) = (self.rules, self.game, self.actor);
        game.trade_routes.iter().filter_map(move |(id, route)| {
            let trader = game.units.get(route.trader)?;
            if !unit_visible(rules, game, actor, route.trader) {
                return None;
            }
            Some(TradeRouteView {
                id,
                owner: route.owner,
                trader: route.trader,
                plot: trader.plot,
                owned: (route.owner == actor).then(|| OwnedTradeRouteView {
                    origin: route.origin,
                    destination: route.destination,
                    path: &route.path,
                    path_domains: &route.path_domains,
                    returning: route.returning,
                    remaining_turns: trade::remaining_turns(game, route),
                    yields: trade::route_yields(rules, game, route),
                }),
            })
        })
    }

    /// Selectable trade orders for all owned Traders, in advertisement order.
    pub fn trade_orders(&self) -> Vec<Command> {
        if self.can_offer_trade_orders() {
            trade::available_orders(self.rules, self.game, self.actor, || self.trade_capacity())
        } else {
            Vec::new()
        }
    }

    /// Selectable trade orders for one owned Trader, in advertisement order.
    pub fn trade_options(&self, trader: UnitId) -> Vec<Command> {
        if self.can_offer_trade_orders() {
            trade::orders_for_trader(self.rules, self.game, self.actor, trader)
        } else {
            Vec::new()
        }
    }

    pub(super) fn allows_trade(&self, order: &Command) -> bool {
        self.can_offer_trade_orders()
            && trade::allows_order(self.rules, self.game, self.actor, order)
    }

    fn can_offer_trade_orders(&self) -> bool {
        self.is_alive() && self.can_offer_unit_orders()
    }

    pub(crate) fn may_offer_trade_options(&self, unit: &Unit) -> bool {
        trade::is_trader(&unit.kind) && !unit.movement.is_empty() && !self.player.cities.is_empty()
    }
}
