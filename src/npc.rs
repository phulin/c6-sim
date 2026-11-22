//! Approximate standard-mode outposts, tribal villages and Amenity rebels.
mod camp_placement;
mod camps;
mod captive_escorts;
mod partisans;
mod rewards;
mod scout_routes;
mod view;

use crate::{
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, PlayerKind},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) use camps::{clear_camp, on_unit_enter_at, seed_outposts, seed_villages};
pub use camps::{on_round, on_unit_enter, place_camp, remove_camp, seed_map};
pub use captive_escorts::{CaptiveEscort, EscortTarget};
pub(crate) use captive_escorts::{advance_captive_escorts, reconcile_captive_escorts};
pub(crate) use partisans::partisan_kind;
pub(crate) use rewards::collect_claimed_village;
pub use rewards::{
    Reward, RewardCategory, collect_village, grant_reward, place_village, village_available,
};
pub(crate) use scout_routes::ScoutRoutes;
pub(crate) use view::policy_score_with_routes;
pub use view::{Observation, UnitMission, observe, policy_score};
pub(crate) use view::{observe_movement, observe_with_threats};

pub(crate) const BARBARIAN_HORSEMAN: &str = "barbarian_horseman";
pub(crate) const BARBARIAN_HORSE_ARCHER: &str = "barbarian_horse_archer";

pub(crate) fn barbarian(game: &Game) -> Option<PlayerId> {
    game.players
        .iter()
        .find(|(_, p)| p.alive && p.kind == PlayerKind::Barbarian)
        .map(|(id, _)| id)
}

/// One canonical outpost record. Plot improvements are independent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Camp {
    pub kind: CampKind,
    pub phase: CampPhase,
    pub next_spawn_turn: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raid_roster: Option<RaidRosterState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaidRosterState {
    pub secondary_remaining: u8,
    pub spawn_interval: u32,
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
        target: RaidTarget,
        remaining: u8,
    },
    Recovering {
        until: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaidTarget {
    pub city: CityId,
    pub plot: PlotId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampUnit {
    pub home: PlotId,
    pub role: Role,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Guardian,
    Scout { report: Option<RaidTarget> },
    Raider { target: Option<RaidTarget> },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub units: BTreeMap<UnitId, CampUnit>,
    pub villages: BTreeSet<PlotId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub village_reward_receipts: BTreeMap<PlayerId, BTreeMap<RewardCategory, u32>>,
    /// Standard setup enables unseen outpost placement at later round boundaries.
    pub spawn_new_camps: bool,
    /// All successful placements, including repeat visits to one plot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub camp_history: Vec<PlotId>,
    /// Captured civilians and the captor's tribe index in camp_history, if assigned.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub captives: BTreeMap<UnitId, Option<u32>>,
    /// Escort operations started by Barbarian civilian captures.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub captive_escorts: BTreeMap<UnitId, CaptiveEscort>,
}

impl State {
    pub(crate) fn remove_escort_participant(&mut self, unit: UnitId) {
        self.captive_escorts
            .retain(|&captive, escort| unit != captive && unit != escort.captor);
    }
}

pub(crate) fn record_captive(game: &mut Game, captor: UnitId, captive: UnitId) {
    let Some(unit) = game.units.get(captor) else {
        return;
    };
    if barbarian(game) != Some(unit.owner) {
        return;
    }
    let outpost = game
        .systems
        .npc
        .units
        .get(&captor)
        .map(|mission| mission.home);
    let tribe = outpost.and_then(|outpost| {
        camps::remember_existing_camps(game);
        let index = game
            .systems
            .npc
            .camp_history
            .iter()
            .rposition(|&plot| plot == outpost)?;
        u32::try_from(index).ok()
    });
    game.systems.npc.captives.insert(captive, tribe);
    game.units.get_mut(captor).unwrap().movement = crate::MovementPoints::ZERO;
    captive_escorts::register(game, captor, captive);
}

pub(crate) fn reconcile(game: &mut crate::model::Game) {
    let invalid: Vec<_> = game
        .world
        .camps
        .keys()
        .copied()
        .filter(|plot| {
            game.board.get(*plot).is_none_or(|tile| {
                !crate::query::is_passable_land(tile) || tile.owner.is_some() || tile.city.is_some()
            }) || crate::geography::natural_wonder_at(game, *plot).is_some()
        })
        .collect();
    for plot in invalid {
        remove_camp(game, plot);
    }
    game.systems.npc.units.retain(|id, mission| {
        game.world.camps.contains_key(&mission.home)
            && game.units.get(*id).is_some_and(|unit| {
                game.players
                    .get(unit.owner)
                    .is_some_and(|p| p.kind == crate::model::PlayerKind::Barbarian)
            })
    });
}

pub(crate) fn validate_state(game: &crate::model::Game) -> Result<(), String> {
    let land = |plot| {
        game.board
            .get(plot)
            .is_some_and(crate::query::is_passable_land)
    };
    let valid_target = |target: RaidTarget| {
        game.board.get(target.plot).is_some()
            && game
                .cities
                .get(target.city)
                .is_none_or(|city| city.plot == target.plot)
    };
    if game.world.camps.iter().any(|(&plot, camp)| {
        !land(plot)
            || crate::geography::natural_wonder_at(game, plot).is_some()
            || game.board.get(plot).unwrap().owner.is_some()
            || match camp.phase {
                CampPhase::Raiding { target, remaining } => {
                    !(1..=6).contains(&remaining)
                        || !valid_target(target)
                        || camp.raid_roster.is_some_and(|roster| {
                            roster.spawn_interval == 0 || roster.secondary_remaining > remaining
                        })
                }
                _ => camp.raid_roster.is_some(),
            }
    }) {
        return Err("invalid barbarian outpost".into());
    }
    if game.systems.npc.captives.iter().any(|(&unit, &tribe)| {
        tribe.is_some_and(|index| game.systems.npc.camp_history.get(index as usize).is_none())
            || !game.systems.tactics.civilian_origins.contains_key(&unit)
            || game
                .units
                .get(unit)
                .and_then(|unit| game.players.get(unit.owner))
                .is_none_or(|owner| owner.kind != PlayerKind::Barbarian)
    }) {
        return Err("invalid barbarian captive".into());
    }
    captive_escorts::validate(game)?;
    if game.systems.npc.villages.iter().any(|plot| {
        !land(*plot)
            || game.world.camps.contains_key(plot)
            || crate::geography::natural_wonder_at(game, *plot).is_some()
    }) {
        return Err("invalid tribal village".into());
    }
    if game
        .systems
        .npc
        .village_reward_receipts
        .iter()
        .any(|(actor, receipts)| {
            game.players
                .get(*actor)
                .is_none_or(|player| player.kind != PlayerKind::Major)
                || receipts.values().any(|&count| count == 0)
        })
    {
        return Err("invalid Tribal Village reward receipts".into());
    }
    if game.systems.npc.units.iter().any(|(id, mission)| {
        !game.world.camps.contains_key(&mission.home)
            || game
                .units
                .get(*id)
                .and_then(|unit| game.players.get(unit.owner))
                .is_none_or(|p| p.kind != crate::model::PlayerKind::Barbarian)
            || match mission.role {
                Role::Scout { report } => report.is_some_and(|target| !valid_target(target)),
                Role::Raider { target } => target.is_some_and(|target| !valid_target(target)),
                Role::Guardian => false,
            }
    }) {
        return Err("invalid barbarian unit assignment".into());
    }
    Ok(())
}
