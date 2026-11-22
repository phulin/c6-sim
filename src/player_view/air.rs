use super::*;

impl PlayerView<'_> {
    /// Owned units and missile silos that can have Air orders at this decision.
    pub fn air_scopes(&self) -> Vec<crate::air::DecisionScope> {
        self.air_orders()
            .map_or_else(Vec::new, |orders| orders.scopes())
    }

    /// Selectable Air orders for one owned unit, including its nuclear delivery orders.
    pub fn air_options(&self, unit: UnitId) -> Vec<Family> {
        self.air_orders()
            .map_or_else(Vec::new, |orders| orders.unit_options(unit))
    }

    /// Selectable nuclear delivery orders for one launcher.
    pub fn air_launch_options(&self, launcher: crate::air::Launcher) -> Vec<Family> {
        self.air_orders()
            .map_or_else(Vec::new, |orders| orders.launch_options(launcher))
    }

    /// Selectable Air orders for one owned unit or missile silo.
    pub fn air_scope_options(&self, scope: crate::air::DecisionScope) -> Vec<Family> {
        match scope {
            crate::air::DecisionScope::Unit(unit) => self.air_options(unit),
            crate::air::DecisionScope::MissileSilo(plot) => {
                self.air_launch_options(crate::air::Launcher::MissileSilo(plot))
            }
        }
    }

    pub(super) fn air_orders(&self) -> Option<crate::air::Orders<'_>> {
        if !self.can_offer_unit_orders() {
            return None;
        }
        crate::air::Orders::new(
            self.rules,
            self.game,
            self.actor,
            self.has_published_sightings(),
        )
    }
}
