use super::PlayerView;
use crate::{
    action_space::Family,
    ids::{CityId, ReligionId, UnitId},
    model::PlayerKind,
    religion::{Choices, Command, DecisionScope},
};

impl PlayerView<'_> {
    /// Current majority, when the city is owned or its plot is visible.
    /// A disclosed city without a majority returns `Some(None)`.
    pub fn known_city_majority(&self, city: CityId) -> Option<Option<ReligionId>> {
        let city = self.game.cities.get(city)?;
        if city.owner != self.actor && !self.is_visible(city.plot) {
            return None;
        }
        Some(crate::religion::majority(city))
    }

    /// Selectable Religion families for one owned unit in advertisement order.
    pub fn religion_unit_options(&self, unit: UnitId) -> Vec<Family> {
        self.religion_choices()
            .map_or_else(Vec::new, |choices| choices.unit_options(unit))
    }

    /// Selectable religious unit purchases for one owned city.
    pub fn religion_city_options(&self, city: CityId) -> Vec<Family> {
        self.religion_choices().map_or_else(Vec::new, |choices| {
            choices.city_options(city, &self.construction())
        })
    }

    /// Selectable Pantheons for the active player.
    pub fn pantheon_options(&self) -> Vec<Family> {
        self.religion_choices().map_or_else(Vec::new, |choices| {
            choices.pantheon_options(&self.construction())
        })
    }

    /// Founding choices for one owned Great Prophet, including the name constraint.
    pub fn religion_founding_options(&self, prophet: UnitId) -> Option<Family> {
        self.religion_choices()?.founding_options(prophet)
    }

    /// The Pantheon decision and owned cities and units that may have Religion
    /// decisions. Use [`Self::religion_scope_options`] to generate choices for
    /// one scope, which may return an empty list.
    pub fn religion_scopes(&self) -> Vec<DecisionScope> {
        self.religion_choices()
            .map_or_else(Vec::new, |choices| choices.scopes())
    }

    /// Selectable Religion choices for one scope from [`Self::religion_scopes`].
    pub fn religion_scope_options(&self, scope: DecisionScope) -> Vec<Family> {
        match scope {
            DecisionScope::Pantheon => self.pantheon_options(),
            DecisionScope::Founding(prophet) => self
                .religion_founding_options(prophet)
                .into_iter()
                .collect(),
            DecisionScope::Unit(unit) => self.religion_unit_options(unit),
            DecisionScope::City(city) => self.religion_city_options(city),
        }
    }

    pub(super) fn allows_religion(&self, command: &Command) -> bool {
        self.religion_choices()
            .is_some_and(|choices| choices.allows(command, || self.construction()))
    }

    fn religion_choices(&self) -> Option<Choices<'_>> {
        (self.is_alive() && self.kind() == PlayerKind::Major && self.can_offer_unit_orders()).then(
            || {
                Choices::new(
                    self.rules,
                    self.game,
                    self.actor,
                    self.player,
                    self.has_published_sightings(),
                )
            },
        )
    }
}
