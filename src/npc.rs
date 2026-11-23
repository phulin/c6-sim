//! Approximate standard-mode Barbarian Outposts and Tribal Villages.
mod camp_placement;
mod camps;
pub(crate) mod captive_safety;
mod operations;
mod rewards;
mod scout_reports;
mod scout_routes;
mod tribes;
mod view;

use crate::{
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, PlayerKind},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(crate) use camps::{
    begin_scout_activation, clear_camp, on_unit_enter_at, seed_outposts, seed_villages,
};
pub use camps::{on_round, on_unit_enter, place_camp, remove_camp, seed_map};
pub(crate) use operations::on_pillage;
pub use operations::{StockOperation, StockOperationKind, StockOperationStage, StockOperations};
pub(crate) use rewards::collect_claimed_village;
pub use rewards::{
    Reward, RewardCategory, collect_village, grant_reward, place_village, village_available,
};
pub(crate) use scout_reports::{
    finish_scout_activation, observes_unit_sight, on_unit_combat, on_unit_sight,
    scout_birth_sight_pending,
};
pub(crate) use scout_routes::ScoutRoutes;
pub use tribes::{CampTribeName, CampTribeNameVariant, camp_tribe_name};
pub(crate) use view::PolicyFacts;
pub use view::UnitMission;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock_reinforcements: Option<OutpostReinforcements>,
    #[serde(default, skip_serializing_if = "StockOperations::is_empty")]
    pub stock_operations: StockOperations,
    #[serde(default, skip_serializing_if = "scout_reports::Scouting::is_empty")]
    pub scouting: scout_reports::Scouting,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutpostReinforcements {
    pub turns_since_attempt: u32,
    /// Peaceful military births and qualifying combat losses, including negative totals.
    pub military_count: i32,
    /// Requests remain queued after recruitment ends.
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    pub requested_recruits: VecDeque<OutpostRecruit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raid_started_turn: Option<u32>,
    /// Explicit Scout AI retained when the unit is assigned to a raid.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub recruited_scouts: BTreeSet<UnitId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutpostRecruit {
    Melee,
    Ranged,
    Siege,
    Support,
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
    /// Enables automatic outpost placement during Barbarian activations.
    pub spawn_new_camps: bool,
    /// All successful placements, including repeat visits to one plot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub camp_history: Vec<PlotId>,
    /// Stock tribe names by placement index in camp_history, including cleared outposts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub camp_tribe_names: BTreeMap<u32, CampTribeName>,
    /// Captured civilians and the captor's tribe index in camp_history, if assigned.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub captives: BTreeMap<UnitId, Option<u32>>,
    /// Barbarian influence at the start of the current activation.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub captive_influence: BTreeMap<PlotId, i16>,
    /// Next turn on which the Barbarian manager accepts another sighting of a seat.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scout_sighting_turns: BTreeMap<PlayerId, u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scout_activation_pending: Option<PlayerId>,
    /// Scout units whose first placement sight is waiting to be published.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scout_birth_sight: BTreeMap<UnitId, CampKind>,
}

impl State {
    fn camp_history_index(&self, plot: PlotId) -> Option<u32> {
        let index = self.camp_history.iter().rposition(|&entry| entry == plot)?;
        u32::try_from(index).ok()
    }
}

pub(crate) fn record_captive(rules: &Ruleset, game: &mut Game, captor: UnitId, captive: UnitId) {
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
        game.systems.npc.camp_history_index(outpost)
    });
    game.systems.npc.captives.insert(captive, tribe);
    if rules.id != crate::content::STOCK_RULESET_ID {
        game.units.get_mut(captor).unwrap().movement = crate::MovementPoints::ZERO;
    }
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
    let missions = &game.systems.npc.units;
    for (&home, camp) in &mut game.world.camps {
        if let Some(state) = &mut camp.stock_reinforcements {
            state.recruited_scouts.retain(|unit| {
                missions
                    .get(unit)
                    .is_some_and(|mission| mission.home == home)
            });
        }
    }
    operations::reconcile(game);
    scout_reports::reconcile(game);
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
            || camp.stock_reinforcements.as_ref().is_some_and(|state| {
                tribes::camp_tribe_name(game, plot).is_none()
                    || camp.raid_roster.is_some()
                    || matches!(camp.phase, CampPhase::Recovering { .. })
                    || state.raid_started_turn.is_some_and(|turn| {
                        turn > game.turn || !matches!(camp.phase, CampPhase::Raiding { .. })
                    })
                    || state.recruited_scouts.iter().any(|unit| {
                        game.systems
                            .npc
                            .units
                            .get(unit)
                            .is_none_or(|mission| mission.home != plot)
                    })
            })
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
    if !tribes::valid_history(game) {
        return Err("invalid Barbarian tribe name history".into());
    }
    if game
        .world
        .camps
        .iter()
        .any(|(&home, camp)| !operations::valid_state(game, home, camp))
    {
        return Err("invalid Barbarian outpost operation".into());
    }
    if !scout_reports::valid_state(game) {
        return Err("invalid Barbarian scout report state".into());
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
    if game
        .systems
        .npc
        .captive_influence
        .keys()
        .any(|&plot| game.board.get(plot).is_none())
    {
        return Err("invalid Barbarian captive influence plot".into());
    }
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
