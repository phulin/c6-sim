use super::{ActionSpace, PlayerView};
use crate::{
    action_space::{ActionFamily, Availability},
    query, trade,
};

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    if !view.can_offer_unit_orders() {
        return;
    }
    let orders = trade::available_orders(view.rules, view.game, view.actor, || {
        query::trade_capacity(view.rules, view.game, view.actor)
    });
    if !orders.is_empty() {
        out.push(ActionFamily::Trade(orders), Availability::Known, vec![]);
    }
}
