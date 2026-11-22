use super::*;
use crate::tactics::borrowed::{Orders, UnitOptions};

impl PlayerView<'_> {
    /// Owned units which can have a tactical order, in unit ID order.
    pub fn tactical_scopes(&self) -> Vec<UnitId> {
        self.tactical_orders()
            .map_or_else(Vec::new, |orders| orders.scopes())
    }

    /// Selectable engineering, infrastructure, escort, formation and special movement orders for one owned unit.
    pub fn tactical_options(&self, unit: UnitId) -> Vec<Family> {
        self.residual_tactical_options(unit).families()
    }

    pub(crate) fn residual_tactical_options(&self, unit: UnitId) -> UnitOptions {
        self.tactical_orders()
            .map_or_else(UnitOptions::default, |orders| orders.options(unit))
    }

    pub(crate) fn tactical_orders(&self) -> Option<Orders<'_>> {
        (self.is_alive() && self.can_offer_unit_orders()).then(|| {
            Orders::new(
                self.rules,
                self.game,
                self.actor,
                self.player,
                self.has_published_sightings(),
            )
        })
    }
}
