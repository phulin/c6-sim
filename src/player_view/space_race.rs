use super::PlayerView;
use crate::space_race::{self, ExpeditionDestination, SpaceRacePhase};

impl PlayerView<'_> {
    /// The destination of the actor's own launched expedition.
    pub fn expedition_destination(&self) -> Option<ExpeditionDestination> {
        matches!(self.player.space_race, SpaceRacePhase::Expedition(_))
            .then(|| space_race::expedition_destination(self.game))
    }

    /// The actor's own expedition speed at the current project and Power eligibility.
    pub fn expedition_speed(&self) -> Option<u32> {
        space_race::expedition_speed(self.rules, self.game, self.actor)
    }
}
