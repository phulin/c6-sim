use super::PlayerView;
use crate::{
    action_space::Family,
    espionage::{Choices, Command, TravelQuote},
    ids::{CityId, UnitId},
};

impl PlayerView<'_> {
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

    /// Estimate one selectable relocation using the actor's transport knowledge.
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
