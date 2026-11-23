//! Materialized choices assembled from the scoped queries of a borrowed player view.
use super::PlayerView;
use crate::{action_space::ActionSpace, engine::Error};

mod air;
mod city_economy;
mod civilization;
mod congress;
mod culture;
mod diplomacy;
mod environment;
mod espionage;
mod religion;
mod tactics;
mod trade;

impl PlayerView<'_> {
    // Staged alongside the snapshot implementation until all families are wired.
    #[allow(dead_code)]
    pub(crate) fn direct_action_space(&self) -> Result<ActionSpace, Error> {
        let mut out = ActionSpace {
            obligations: self.obligations().to_vec(),
            ..ActionSpace::default()
        };
        if !self.is_alive() {
            return Ok(out);
        }
        environment::add(self, &mut out);
        city_economy::add(self, &mut out);
        tactics::add(self, &mut out);
        civilization::add(self, &mut out);
        congress::add(self, &mut out);
        culture::add(self, &mut out);
        air::add(self, &mut out);
        religion::add(self, &mut out);
        diplomacy::add(self, &mut out);
        espionage::add(self, &mut out);
        trade::add(self, &mut out);
        Ok(out)
    }
}
