use super::PlayerView;
use crate::{
    action_space::Family,
    espionage::{self, Choices, Command, Mission, MissionState, TravelQuote},
    ids::{CityId, UnitId},
};

impl PlayerView<'_> {
    /// Recorded status of one owned spy, including the due turn of an active mission.
    pub fn spy_status(&self, spy: UnitId) -> Option<&MissionState> {
        self.game
            .systems
            .espionage
            .owned_spy(self.actor, spy)
            .map(|agent| &agent.status)
    }

    /// The source network's expiry at one owned spy's assigned city. Zero means
    /// the spy has no recorded expiry.
    pub fn spy_sources_until(&self, spy: UnitId) -> Option<u32> {
        self.game
            .systems
            .espionage
            .owned_spy_sources_until(self.actor, spy)
    }

    /// Estimate the start-time duration for an owned spy at a Ready location.
    /// Use espionage options to determine whether a particular order is selectable.
    pub fn spy_mission_turns(&self, spy: UnitId, mission: Mission) -> Option<u32> {
        espionage::staged_mission_turns(self.rules, self.game, self.actor, spy, mission)
    }

    /// Owned spies and held prisoners in unit ID order.
    pub fn espionage_spies(&self) -> impl Iterator<Item = UnitId> + use<> {
        self.espionage_choices()
            .map(|choices| choices.ids())
            .into_iter()
            .flatten()
    }

    pub(crate) fn optional_espionage_spies(&self) -> impl Iterator<Item = UnitId> + use<> {
        self.espionage_choices()
            .map(|choices| choices.optional_ids())
            .into_iter()
            .flatten()
    }

    /// Selectable espionage families for one spy, in advertisement order.
    /// A held prisoner offers Release. An agent awaiting escape offers its known routes.
    pub fn espionage_options(&self, spy: UnitId) -> Vec<Family> {
        self.espionage_choices()
            .map_or_else(Vec::new, |choices| choices.options(spy))
    }

    /// Selectable routes for one spy with a pending escape decision.
    pub fn spy_escape_options(&self, spy: UnitId) -> Vec<Command> {
        self.espionage_choices()
            .map_or_else(Vec::new, |choices| choices.escape_options(spy))
    }

    /// Forecast one selectable relocation using the actor's disclosed facts.
    /// Foreign districts outside the actor's sight can change the committed timing.
    pub fn spy_travel_quote(&self, spy: UnitId, city: CityId) -> Option<TravelQuote> {
        self.espionage_choices()?.travel_quote(spy, city)
    }

    pub(super) fn allows_espionage(&self, command: &Command) -> bool {
        self.espionage_choices()
            .is_some_and(|choices| choices.allows(command))
    }

    fn espionage_choices(&self) -> Option<Choices<'_>> {
        self.can_offer_unit_orders()
            .then(|| Choices::new(self.rules, self.game, self.actor, self.player))
    }
}
