use super::{Condition, Evaluation, Metric, PlotSources, catalog, evaluate, grant_callback};
use crate::{content::STOCK_RULESET_ID, ids::PlotId, model::Game, rules::Ruleset};

pub(crate) fn improvement_created(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    check_improvement_boosts(rules, game, plot, true);
}

/// Repairs and Gold purchases recheck the named improvement counts.
pub(crate) fn improvement_repaired_or_purchased(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    check_improvement_boosts(rules, game, plot, false);
}

fn check_improvement_boosts(rules: &Ruleset, game: &mut Game, plot: PlotId, created: bool) {
    if rules.id != STOCK_RULESET_ID {
        return;
    }
    let Some(tile) = game.board.get(plot) else {
        return;
    };
    let (Some(owner), Some(improvement)) = (tile.owner, &tile.improvement) else {
        return;
    };
    let Some(player) = super::stock_boost_player(game, owner) else {
        return;
    };
    let evaluation = Evaluation::new(rules, game, owner, player, PlotSources::Board, None);
    let grants: Vec<_> = catalog::IMPROVEMENT_CREATION
        .iter()
        .filter_map(|&(kind, key)| catalog::automatic_entry(rules, kind, key))
        .filter(|entry| match entry.condition {
            Condition::AtLeast(Metric::UnpillagedImprovements(Some(kind)), _) => {
                improvement.kind == *kind
                    && (entry.key != "celestial_navigation"
                        || player
                            .known_plots
                            .get(&plot)
                            .and_then(|known| known.resource.as_deref())
                            .is_some_and(|resource| {
                                crate::resources::resource_revealed(rules, game, owner, resource)
                            }))
            }
            _ => created,
        })
        .filter(|entry| {
            entry.kind.can_receive_boost(player, entry.key)
                && evaluate::matches(&evaluation, entry.condition)
        })
        .collect();
    for entry in grants {
        grant_callback(rules, game, owner, entry);
    }
}
