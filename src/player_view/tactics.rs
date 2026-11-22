use super::*;
use crate::tactics::borrowed::{Orders, UnitOptions};

impl PlayerView<'_> {
    /// Selectable pillage, repair, coastal raid and trade plunder orders for one unit.
    pub fn tactical_options(&self, unit: UnitId) -> Vec<Family> {
        self.residual_tactical_options(unit).families()
    }

    pub(crate) fn residual_tactical_options(&self, unit: UnitId) -> UnitOptions {
        if self.is_alive() && self.can_offer_unit_orders() {
            self.residual_tactics().options(unit)
        } else {
            UnitOptions::default()
        }
    }

    pub(super) fn residual_tactics(&self) -> Orders<'_> {
        Orders::new(
            self.rules,
            self.game,
            self.actor,
            self.player,
            self.has_published_sightings(),
        )
    }
}
