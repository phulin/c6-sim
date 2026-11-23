use super::PlayerView;
use crate::{
    environment::{
        self, HazardMetadata, PlayerEra, PowerBreakdown, PowerDispatch, VolcanoActivity,
    },
    ids::{CityId, PlotId},
};

impl PlayerView<'_> {
    /// Current hazard details, including unclaimed Meteor Sites, on a visible plot.
    pub fn visible_hazard_at(&self, plot: PlotId) -> Option<HazardMetadata> {
        self.is_visible(plot)
            .then(|| environment::observed_hazard(self.game, plot))
            .flatten()
    }

    /// Current volcanic activity on a visible plot.
    pub fn visible_volcano_activity_at(&self, plot: PlotId) -> Option<VolcanoActivity> {
        self.is_visible(plot)
            .then(|| environment::volcano_activity(self.game, plot))
            .flatten()
    }

    /// Current demand, supply, and powered buildings for a city owned by the active player.
    pub fn city_power_breakdown(&self, city: CityId) -> Option<PowerBreakdown> {
        self.owned_city(city)?;
        Some(environment::power_breakdown(self.rules, self.game, city))
    }

    /// The active player's last Power settlement, if available.
    pub fn last_power_dispatch(&self) -> Option<&PowerDispatch> {
        self.game
            .systems
            .environment
            .power_dispatch
            .get(&self.actor)
    }

    /// The active player's Age, Era Score thresholds, and dedication progress.
    pub fn era_progress(&self) -> Option<&PlayerEra> {
        self.game.systems.environment.eras.get(&self.actor)
    }

    /// Rounds until the announced World Era transition.
    pub fn world_era_rounds_remaining(&self) -> Option<u32> {
        environment::world_era_rounds_remaining(self.game)
    }
}
