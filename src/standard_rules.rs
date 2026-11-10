//! Editable ordinary-content supplement using public Gathering Storm references.
//!
//! Costs are in hundredths. This catalog improves factual coverage in an
//! approximate simulator; it is not an official rules database or parity claim.
mod buildings;
mod districts;
mod research;
mod units;

use crate::rules::Ruleset;

/// Install after the compact baseline and before civilization/domain supplements.
/// Research tables replace the baseline; ordinary content is updated by stable ID.
pub fn install(rules: &mut Ruleset) {
    research::install(rules);
    units::install(rules);
    buildings::install(rules);
    districts::install(rules);
}
