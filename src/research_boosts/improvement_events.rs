use super::{
    Evaluation, PlotSources,
    catalog::{self, ResourceRequirement},
    evaluate, grant_callback,
};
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
    let has_revealed_resource = || {
        tile.resource.as_deref().is_some_and(|resource| {
            player.discovered.contains(&plot)
                && player
                    .known_plots
                    .get(&plot)
                    .is_some_and(|known| known.resource.as_deref() == Some(resource))
                && crate::resources::resource_revealed(rules, game, owner, resource)
        })
    };
    let evaluation = Evaluation::new(rules, game, owner, player, PlotSources::Board, None);
    let grants: Vec<_> = catalog::IMPROVEMENT_TRIGGERS
        .iter()
        .filter(|trigger| match &trigger.counted {
            Some(counted) => {
                improvement.kind == counted.kind
                    && (matches!(counted.resource, ResourceRequirement::Unrestricted)
                        || has_revealed_resource())
            }
            None => created,
        })
        .filter_map(|trigger| {
            let (kind, key) = trigger.research;
            catalog::automatic_entry(rules, kind, key)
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
