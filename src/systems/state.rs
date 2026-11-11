use crate::ids::{CityId, PlayerId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SystemsState {
    #[serde(default)]
    pub npc: crate::npc::State,
    #[serde(default)]
    pub unit_economy: crate::unit_economy::State,
    #[serde(default)]
    pub ordinary_content: crate::ordinary_content::State,
    #[serde(default)]
    pub trade: crate::trade::State,
    #[serde(default)]
    pub geography: crate::geography::State,
    #[serde(default)]
    pub civilization: crate::civilization::traits::State,
    #[serde(default)]
    pub pending_captures: BTreeMap<CityId, PendingCapture>,
    pub research_boosts: crate::research_boosts::State,
    pub espionage: crate::espionage::State,
    pub congress: crate::congress::State,
    pub air: crate::air::State,
    pub city_economy: crate::city_economy::State,
    pub tactics: crate::tactics::TacticsState,
    pub religion: crate::religion::State,
    pub culture: crate::culture::State,
    pub diplomacy: crate::diplomacy::State,
    pub environment: crate::environment::State,
    pub science: BTreeMap<PlayerId, ScienceProgress>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScienceProgress {
    pub expedition_distance: u32,
    pub expedition_speed: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingCapture {
    pub captor: PlayerId,
    pub previous_owner: PlayerId,
}
