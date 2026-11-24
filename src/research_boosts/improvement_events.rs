use super::{
    Evaluation, PlotSources,
    catalog::{self, ImprovementSource, ResourceRequirement},
    evaluate, grant_callback,
};
use crate::{
    content::STOCK_RULESET_ID,
    ids::{PlayerId, PlotId},
    model::Game,
    rules::Ruleset,
};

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
    let revealed_resource = || {
        tile.resource.as_deref().filter(|&resource| {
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
        .filter(|trigger| match &trigger.source {
            ImprovementSource::Creation => created,
            ImprovementSource::Counted { kind, resource } => {
                improvement.kind == *kind
                    && (matches!(resource, ResourceRequirement::Unrestricted)
                        || revealed_resource().is_some())
            }
            ImprovementSource::ExactResource {
                improvement: kind,
                resource,
            } => created && improvement.kind == *kind && revealed_resource() == Some(*resource),
        })
        .filter_map(|trigger| {
            let (kind, key) = trigger.research;
            let entry = catalog::automatic_entry(rules, kind, key)?;
            (kind.can_receive_boost(player, key)
                && (matches!(trigger.source, ImprovementSource::ExactResource { .. })
                    || evaluate::matches(&evaluation, entry.condition)))
            .then_some(entry)
        })
        .collect();
    for entry in grants {
        grant_callback(rules, game, owner, entry);
    }
}

pub(crate) fn resource_revealed_under_improvement(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plot: PlotId,
    resource: &str,
) {
    let Some(tile) = game
        .board
        .get(plot)
        .filter(|tile| tile.owner == Some(actor))
    else {
        return;
    };
    let Some(improvement) = tile.improvement.as_ref().filter(|work| !work.pillaged) else {
        return;
    };
    if super::stock_boost_player(game, actor).is_none()
        || !rules
            .improvements
            .get(improvement.kind.as_str())
            .is_some_and(|definition| definition.valid_resources.iter().any(|key| key == resource))
    {
        return;
    }
    for trigger in catalog::IMPROVEMENT_TRIGGERS {
        if matches!(
            &trigger.source,
            ImprovementSource::ExactResource {
                resource: required,
                ..
            } if *required == resource
        ) {
            let (kind, key) = trigger.research;
            if let Some(entry) = catalog::automatic_entry(rules, kind, key) {
                grant_callback(rules, game, actor, entry);
            }
        }
    }
}
