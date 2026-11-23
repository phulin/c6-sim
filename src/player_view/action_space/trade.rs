use super::{ActionSpace, PlayerView};
use crate::action_space::{ActionFamily, Availability};

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    let orders = view.trade_orders();
    if !orders.is_empty() {
        out.push(ActionFamily::Trade(orders), Availability::Known, vec![]);
    }
}
