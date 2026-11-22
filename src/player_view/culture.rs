use super::PlayerView;
use crate::{
    action_space::{Availability, Family},
    culture::{Command, DecisionChoice, DecisionScope, Decisions},
    ids::{CityId, UnitId},
    rock_bands,
};

impl PlayerView<'_> {
    /// Culture decisions for one recruitment class or owned entity.
    pub fn culture_options(&self, scope: DecisionScope) -> Vec<DecisionChoice> {
        self.culture_decisions()
            .map_or_else(Vec::new, |decisions| decisions.options(scope))
    }

    /// Whether the actor can attempt this Culture command using their disclosures.
    pub fn culture_availability(&self, command: &Command) -> Option<Availability> {
        self.culture_decisions()?.availability(command)
    }

    /// Great People belonging to the actor, in person ID order.
    pub fn culture_person_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.culture_decisions()
            .into_iter()
            .flat_map(|decisions| decisions.person_ids())
    }

    /// Active Great Works belonging to the actor, in work ID order.
    pub fn culture_work_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.culture_decisions()
            .into_iter()
            .flat_map(|decisions| decisions.work_ids())
    }

    /// Rock Bands known to belong to the actor, in unit ID order.
    pub fn rock_band_ids(&self) -> impl Iterator<Item = UnitId> + '_ {
        self.rock_band_decisions()
            .into_iter()
            .flat_map(|decisions| decisions.ids())
    }

    /// Naming, promotions and concert options for one owned Rock Band.
    pub fn rock_band_options(&self, band: UnitId) -> Vec<Family> {
        self.rock_band_decisions()
            .map_or_else(Vec::new, |decisions| decisions.options(band))
    }

    /// The naming constraint for a selectable Rock Band purchase in one owned city.
    pub fn rock_band_purchase_options(&self, city: CityId) -> Option<Family> {
        self.rock_band_decisions()?.purchase_options(city)
    }

    /// Whether the actor can attempt this Rock Band command using their disclosures.
    pub fn rock_band_availability(&self, command: &rock_bands::Command) -> Option<Availability> {
        self.rock_band_decisions()?.availability(command)
    }

    fn rock_band_decisions(&self) -> Option<rock_bands::Decisions<'_>> {
        if !self.can_offer_unit_orders() {
            return None;
        }
        rock_bands::Decisions::new(
            self.rules,
            self.game,
            self.actor,
            self.has_published_sightings(),
        )
    }

    fn culture_decisions(&self) -> Option<Decisions<'_>> {
        if !self.can_offer_unit_orders() {
            return None;
        }
        Decisions::new(
            self.rules,
            self.game,
            self.actor,
            self.has_published_sightings(),
        )
    }
}
