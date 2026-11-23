//! Editable ordinary-content supplement using public Gathering Storm references.
//!
//! Costs are in hundredths. This catalog improves factual coverage in an
//! approximate simulator; it is not an official rules database or parity claim.
mod buildings;
pub(crate) mod definition_order;
mod districts;
mod improvements;
mod research;
mod units;

use crate::rules::Ruleset;

pub(crate) use districts::adjacency_rules as district_adjacency_rules;
pub(crate) use districts::trade_route_yields as district_trade_route_yields;
pub use improvements::yield_bonus as improvement_yield_bonus;
pub(crate) use research::stock_tree_rows;

/// Install after the compact baseline and before civilization/domain supplements.
/// Research tables replace the baseline. This module constructs ordinary units;
/// religious and other domain units are constructed by their later supplements.
///
/// # Panics
/// Panics if an ordinary unit ID is already defined. Install once before editing
/// custom definitions; this is a stock assembly operation, not normalization.
pub fn install(rules: &mut Ruleset) {
    research::install(rules);
    units::install(rules);
    buildings::install(rules);
    districts::install(rules);
    improvements::install(rules);
}
