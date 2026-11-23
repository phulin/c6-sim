use super::PlayerView;
use crate::{
    geography::{self, ContinentId, NaturalWonder, WonderId},
    ids::{PlotId, RiverId},
};

impl PlayerView<'_> {
    /// Global River names on a charted bank, including banks currently under fog.
    pub fn known_river_names_at(&self, plot: PlotId) -> impl Iterator<Item = (RiverId, &str)> {
        self.player
            .discovered
            .contains(&plot)
            .then(|| geography::river_names::named_at(self.rules, self.game, plot))
            .into_iter()
            .flatten()
    }

    /// Continent at a plot the actor has discovered.
    pub fn known_continent_at(&self, plot: PlotId) -> Option<ContinentId> {
        if !self.player.discovered.contains(&plot) {
            return None;
        }
        geography::continent(self.game, plot)
    }

    /// Natural Wonder identity on a discovered plot after the actor learns of it.
    pub fn known_natural_wonder_at(&self, plot: PlotId) -> Option<(WonderId, NaturalWonder)> {
        if !self.player.discovered.contains(&plot) {
            return None;
        }
        let (id, kind) = geography::natural_wonder_at(self.game, plot)?;
        let knowledge = self.game.systems.geography.knowledge.get(&self.actor)?;
        knowledge.wonders.contains(&id).then_some((id, kind))
    }
}
