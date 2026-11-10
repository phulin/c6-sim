//! Standard hostile outposts and one-shot tribal rewards in the public-spec simulator.
//! Scheduling and probabilities are explicit approximations; NPC choices live in policies.
mod camps;
mod rewards;
mod view;

use crate::ids::{PlayerId, PlotId, UnitId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub use camps::{on_round, on_unit_moved, outpost_cleared, place_camp};
pub use rewards::{
    Reward, RewardCategory, collect_village, eligible_rewards, grant_reward, place_village,
    village_available,
};
pub use view::{Observation, UnitMission, observe, policy_score};

/// One canonical camp record; `World::camps` owns existence and scheduling.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Camp {
    pub kind: CampKind,
    pub phase: CampPhase,
    pub next_spawn_turn: u32,
    pub initialized: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CampKind {
    #[default]
    Land,
    Horse,
    Naval,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CampPhase {
    #[default]
    Scouting,
    Raiding {
        target: PlotId,
        remaining: u8,
    },
    Recovering {
        until: u32,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampUnit {
    pub home: PlotId,
    pub role: Role,
    /// A report becomes intelligence only when this scout reaches its home.
    pub report: Option<PlotId>,
    /// Surviving units become aggressive after their home is dispersed.
    pub orphaned: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Guardian,
    Scout,
    Raider,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub actor: PlayerId,
    pub plot: PlotId,
    pub turn: u32,
    pub reward: Reward,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub units: BTreeMap<UnitId, CampUnit>,
    pub villages: BTreeSet<PlotId>,
    pub collections: Vec<Collection>,
    /// Enables creation of further unseen outposts. Existing camps always run.
    pub spawn_new_camps: bool,
}
