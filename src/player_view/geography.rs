use super::PlayerView;
use crate::{
    geography::{self, ContinentId, NaturalWonder, WonderId},
    ids::PlotId,
};

impl PlayerView<'_> {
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
