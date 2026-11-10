use crate::ids::{CityId, PlayerId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SystemsState {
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
    pub proposals: Vec<Proposal>,
    pub border_expiry: BTreeMap<u64, u32>,
    pub players: BTreeMap<PlayerId, PlayerSystems>,
    pub congress_votes: BTreeMap<PlayerId, (PlayerId, u32)>,
    pub governor_established: BTreeMap<CityId, u32>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlayerSystems {
    pub lifetime_culture: i64,
    pub tourism_by_target: BTreeMap<PlayerId, i64>,
    pub great_people: u32,
    pub expedition_distance: u32,
    pub expedition_speed: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Proposal {
    pub proposer: PlayerId,
    pub target: PlayerId,
    pub gold: i32,
    pub open_borders: bool,
    pub peace: bool,
    pub expires: u32,
    pub resolved: bool,
}
