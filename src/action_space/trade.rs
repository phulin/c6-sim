//! Current actor-owned trade selection permissions, without foreign city records.
use super::*;
use crate::{rules::Ruleset, visibility::Observation};

pub(super) fn add_trade(out: &mut ActionSpace, _rules: &Ruleset, o: &Observation) {
    let Some(orders) = o
        .domains
        .trade
        .as_ref()
        .and_then(|view| view.available_orders.as_ref())
    else {
        super::observe::missing(
            out,
            ActionDomain::Trade,
            "Current owned Trader selection permissions were not requested",
        );
        return;
    };
    if !orders.is_empty() {
        out.push(
            ActionFamily::Trade(orders.clone()),
            Availability::Known,
            vec![],
        );
    }
}
