use super::{Game, Improvement, ImprovementKind};
use crate::{
    civilization,
    ids::{PlayerId, PlotId},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

/// Ownership and construction provenance of the installed improvement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImprovementOwnership {
    pub kind: ImprovementKind,
    pub owner: Option<PlayerId>,
    pub original_builder: Option<PlayerId>,
}

impl Game {
    /// Current improvement owner. Legacy saves may only record the landowner
    /// or the separate Airstrip owner.
    pub fn improvement_owner(&self, plot: PlotId) -> Option<PlayerId> {
        self.improvement_owner_at(plot, self.board.get(plot)?)
    }

    pub(crate) fn improvement_owner_at(
        &self,
        plot: PlotId,
        tile: &super::Plot,
    ) -> Option<PlayerId> {
        let kind = tile.improvement.as_ref()?.kind;
        if kind == ImprovementKind::Airstrip
            && let Some(&owner) = self.systems.air.airstrip_owners.get(&plot)
        {
            return Some(owner);
        }
        self.systems
            .improvement_ownership
            .get(&plot)
            .filter(|state| state.kind == kind)
            .map_or(tile.owner, |state| state.owner)
    }

    pub(crate) fn install_improvement(
        &mut self,
        plot: PlotId,
        kind: ImprovementKind,
        builder: PlayerId,
    ) {
        self.remove_improvement(plot);
        self.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind,
            pillaged: false,
        });
        {
            if kind == ImprovementKind::Airstrip {
                self.systems.air.airstrip_owners.insert(plot, builder);
            }
            self.systems.improvement_ownership.insert(
                plot,
                ImprovementOwnership {
                    kind,
                    owner: Some(builder),
                    original_builder: Some(builder),
                },
            );
        }
    }

    /// Record legacy ownership before the independently owned land changes hands.
    pub(crate) fn preserve_improvement_owner(&mut self, plot: PlotId) {
        let Some(kind) = self
            .board
            .get(plot)
            .and_then(|tile| tile.improvement.as_ref())
            .map(|improvement| improvement.kind)
        else {
            return;
        };
        let owner = self.improvement_owner(plot);
        self.systems
            .improvement_ownership
            .entry(plot)
            .or_insert(ImprovementOwnership {
                kind,
                owner,
                original_builder: None,
            });
    }

    pub(crate) fn remove_improvement(&mut self, plot: PlotId) -> Option<Improvement> {
        self.systems.improvement_ownership.remove(&plot);
        self.systems.air.airstrip_owners.remove(&plot);
        self.board.get_mut(plot).unwrap().improvement.take()
    }
}

pub(crate) fn validate(game: &Game) -> Result<(), String> {
    for (&plot, state) in &game.systems.improvement_ownership {
        if !game
            .board
            .get(plot)
            .and_then(|tile| tile.improvement.as_ref())
            .is_some_and(|improvement| improvement.kind == state.kind)
            || state
                .original_builder
                .is_some_and(|builder| !game.players.contains(builder))
            || state
                .owner
                .is_some_and(|owner| !game.players.contains(owner))
        {
            return Err("improvement provenance references a missing improvement or player".into());
        }
    }
    Ok(())
}

pub(crate) fn allowed_after_transfer(
    rules: &Ruleset,
    game: &Game,
    recipient: PlayerId,
    kind: ImprovementKind,
) -> bool {
    let player = game.players.get(recipient).unwrap();
    match kind {
        ImprovementKind::Fishery | ImprovementKind::CityPark => player
            .cities
            .iter()
            .any(|&city| crate::diplomacy::allows_improvement(game, city, kind)),
        ImprovementKind::Monastery
        | ImprovementKind::Batey
        | ImprovementKind::CahokiaMounds
        | ImprovementKind::Alcazar
        | ImprovementKind::ColossalHead
        | ImprovementKind::Mahavihara
        | ImprovementKind::NazcaLine
        | ImprovementKind::Moai
        | ImprovementKind::TradingDome => {
            crate::diplomacy::citystate_improvement_unlocked(game, recipient, kind)
        }
        _ => {
            rules.improvements.contains_key(kind)
                && rules
                    .unique_content
                    .improvements
                    .get(kind)
                    .is_none_or(|unique| civilization::owns_improvement(player, unique))
        }
    }
}

pub(crate) fn remove_with_callbacks(
    rules: &Ruleset,
    game: &mut Game,
    plot: PlotId,
) -> Option<Improvement> {
    crate::movement::portals::detach(rules, game, plot);
    let improvement = game.remove_improvement(plot)?;
    crate::resources::note_luxury_plot_change(game, plot);
    crate::research_boosts::plot_changed(game, plot);
    Some(improvement)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recreation {
    Annex,
    CultureBomb,
    CityTransfer,
}

/// Dispatch the creation callback before restoring physically applicable damage.
pub(crate) fn recreate_transferred(
    rules: &Ruleset,
    game: &mut Game,
    plot: PlotId,
    recipient: PlayerId,
    improvement: Improvement,
    cause: Recreation,
) {
    game.install_improvement(plot, improvement.kind, recipient);
    crate::research_boosts::plot_changed(game, plot);
    crate::research_boosts::improvement_created(rules, game, plot);
    if cause != Recreation::CityTransfer {
        crate::environment::improvement_created_moments(
            rules,
            game,
            recipient,
            plot,
            improvement.kind,
        );
    }
    if cause != Recreation::Annex && improvement.pillaged {
        let tile = game.board.get(plot).unwrap();
        if (crate::query::is_passable_land(tile) || crate::query::is_navigable_water(tile))
            && crate::geography::passable(game, plot)
        {
            game.board
                .get_mut(plot)
                .unwrap()
                .improvement
                .as_mut()
                .unwrap()
                .pillaged = true;
        }
    }
    crate::movement::portals::attach(rules, game, plot);
    crate::resources::note_luxury_plot_change(game, plot);
}
