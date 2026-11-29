//! Approximate standard-mode Barbarian Outposts and Tribal Villages.
mod camp_placement;
mod camps;
pub(crate) mod captive_safety;
pub(crate) mod city_state_assault;
pub(crate) mod city_state_assault_activation;
pub(crate) mod city_state_assault_approach;
pub(crate) mod city_state_assault_approach_orders;
pub(crate) mod city_state_assault_attack_assignment;
pub(crate) mod city_state_assault_attack_orders;
pub(crate) mod city_state_assault_behavior;
pub(crate) mod city_state_assault_evaluation;
pub(crate) mod city_state_assault_geography;
pub(crate) mod city_state_assault_knowledge;
pub(crate) mod city_state_assault_luxury;
pub(crate) mod city_state_assault_power;
pub(crate) mod city_state_assault_recruitment;
pub(crate) mod city_state_assault_roster;
pub(crate) mod city_state_assault_strategics;
pub(crate) mod city_state_assault_team;
pub(crate) mod city_state_assault_trade;
pub(crate) mod city_state_assault_valuation;
pub(crate) mod city_state_assault_war_score;
pub(crate) mod city_state_defense;
pub(crate) mod city_state_improvements;
pub(crate) mod city_state_threat;
pub(crate) mod free_cities;
pub(crate) mod opening_combat;
mod operations;
mod rewards;
mod scout_reports;
mod scout_routes;
mod tribes;
mod view;

use crate::model::UnitKind;
use crate::{
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, PlayerKind},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(crate) use camps::{
    begin_scout_activation, clear_camp, finish_scout_activation, on_unit_enter_at, seed_villages,
};
pub use camps::{on_round, on_unit_enter, place_camp, remove_camp, seed_map};
pub use city_state_assault::CityStateAssaults;
pub use city_state_assault_knowledge::CityStateAssaultKnowledge;
pub use city_state_assault_luxury::CityStateAssaultEconomic;
pub use city_state_assault_strategics::StrategicSnapshots;
pub use city_state_assault_trade::CityStateTradeConnections;
pub use city_state_assault_war_score::CityStateAssaultWarScore;
pub use city_state_defense::CityStateDefenses;
pub use city_state_threat::CityStateThreats;
pub use opening_combat::OpeningCombatKnowledge;
pub use operations::{StockOperation, StockOperationKind, StockOperationStage, StockOperations};
pub(crate) use operations::{on_pillage, restore_raid_completion_notices};
pub(crate) use rewards::collect_claimed_village;
pub use rewards::{
    Reward, RewardCategory, collect_village, grant_reward, place_village, village_available,
};
pub(crate) use scout_reports::{
    observes_unit_sight, on_unit_combat, on_unit_sight, scout_birth_sight_pending,
};
pub(crate) use scout_routes::ScoutRoutes;
pub use tribes::{CampTribeName, CampTribeNameVariant, camp_tribe_name};
pub(crate) use view::PolicyFacts;
pub use view::UnitMission;

pub(crate) const BARBARIAN_HORSEMAN: UnitKind = UnitKind::BarbarianHorseman;
pub(crate) const BARBARIAN_HORSE_ARCHER: UnitKind = UnitKind::BarbarianHorseArcher;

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
    /// City-State Targets observations and opening CityBuild snapshots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening_combat: Option<OpeningCombatKnowledge>,
    pub units: BTreeMap<UnitId, CampUnit>,
    /// Stock units deployed by a revolt or later reinforcement attempts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub free_city_defenders: BTreeMap<UnitId, CityId>,
    /// Active stock revolt instances in revolt order.
    #[serde(default, skip_serializing_if = "free_cities::Reinforcements::is_empty")]
    pub free_city_reinforcements: free_cities::Reinforcements,
    pub villages: BTreeSet<PlotId>,
    #[serde(
        default,
        skip_serializing_if = "city_state_improvements::CityImprovements::is_empty"
    )]
    pub city_state_improvements: city_state_improvements::CityImprovements,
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
    /// Threat decisions published by the last CityBuild activation.
    #[serde(default, skip_serializing_if = "CityStateThreats::is_empty")]
    pub city_state_threats: CityStateThreats,
    #[serde(default, skip_serializing_if = "CityStateDefenses::is_empty")]
    pub city_state_defenses: CityStateDefenses,
    #[serde(default, skip_serializing_if = "CityStateAssaults::is_empty")]
    pub city_state_assaults: CityStateAssaults,
    /// Economic Gold bonus available to the next Military activation.
    #[serde(default, skip_serializing_if = "CityStateAssaultEconomic::is_empty")]
    pub city_state_assault_economic: CityStateAssaultEconomic,
    #[serde(default, skip_serializing_if = "CityStateTradeConnections::is_empty")]
    pub city_state_trade_connections: CityStateTradeConnections,
    #[serde(default, skip_serializing_if = "CityStateAssaultKnowledge::is_empty")]
    pub city_state_assault_knowledge: CityStateAssaultKnowledge,
    #[serde(default, skip_serializing_if = "StrategicSnapshots::is_empty")]
    pub city_state_assault_strategics: StrategicSnapshots,
    #[serde(default, skip_serializing_if = "CityStateAssaultWarScore::is_empty")]
    pub city_state_assault_war_score: CityStateAssaultWarScore,
}

impl State {
    fn camp_history_index(&self, plot: PlotId) -> Option<u32> {
        let index = self.camp_history.iter().rposition(|&entry| entry == plot)?;
        u32::try_from(index).ok()
    }
}

fn invalid_free_city_defenders(game: &Game) -> impl Iterator<Item = UnitId> + '_ {
    game.systems
        .npc
        .free_city_defenders
        .iter()
        .filter_map(|(&id, &home)| {
            let owner = game
                .units
                .get(id)
                .map(|unit| unit.owner)
                .or_else(|| game.units.unplaced(id).map(|unit| unit.owner));
            let valid = game.cities.get(home).is_some_and(|city| {
                owner == Some(city.owner)
                    && game
                        .players
                        .get(city.owner)
                        .is_some_and(|player| player.kind == PlayerKind::FreeCities)
            });
            (!valid).then_some(id)
        })
}

pub(crate) fn record_captive(_rules: &Ruleset, game: &mut Game, captor: UnitId, captive: UnitId) {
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
}

pub(crate) enum CampMissionValidation {
    Full,
    /// An exclusive session after its first full publication.
    Scoped,
}

pub(crate) fn unlink_camp_unit(game: &mut Game, unit: UnitId) {
    if let Some(mission) = game.systems.npc.units.remove(&unit) {
        game.bookkeeping.dirty_outposts.insert(mission.home);
    }
}

pub(crate) fn reconcile(game: &mut Game) {
    reconcile_with_mission_validation(game, CampMissionValidation::Full);
}

pub(crate) fn reconcile_with_mission_validation(
    game: &mut Game,
    validation: CampMissionValidation,
) {
    let dirty = std::mem::take(&mut game.bookkeeping.dirty_outposts);
    if matches!(validation, CampMissionValidation::Full) {
        game.systems.npc.units.retain(|id, mission| {
            game.world.camps.contains_key(&mission.home)
                && game.units.get(*id).is_some_and(|unit| {
                    game.players
                        .get(unit.owner)
                        .is_some_and(|p| p.kind == crate::model::PlayerKind::Barbarian)
                })
        });
        let invalid: Vec<_> = invalid_free_city_defenders(game).collect();
        for id in invalid {
            game.systems.npc.free_city_defenders.remove(&id);
        }
        let missions = &game.systems.npc.units;
        let mut camps = std::mem::take(&mut game.world.camps);
        let mut invalid = Vec::new();
        for (&home, camp) in &mut camps {
            if valid_camp_site(game, home) {
                reconcile_camp(camp, home, missions);
            } else {
                invalid.push(home);
            }
        }
        game.world.camps = camps;
        for home in invalid {
            remove_camp(game, home);
        }
    } else {
        // Camp placement checks the site. Founding, border growth and terrain
        // loss remove affected camps at the source. Ownership changes that
        // defer removal and changes to assigned units mark the affected camp.
        for home in dirty {
            if !game.world.camps.contains_key(&home) {
                continue;
            }
            if valid_camp_site(game, home) {
                reconcile_camp(
                    game.world.camps.get_mut(&home).unwrap(),
                    home,
                    &game.systems.npc.units,
                );
            } else {
                remove_camp(game, home);
            }
        }
    }
    let npc = &mut game.systems.npc;
    npc.scout_birth_sight
        .retain(|unit, _| npc.units.contains_key(unit));
    city_state_defense::reconcile(game);
    city_state_assault::reconcile(game);
}

fn valid_camp_site(game: &Game, home: PlotId) -> bool {
    game.board.get(home).is_some_and(|tile| {
        crate::query::is_passable_land(tile) && tile.owner.is_none() && tile.city.is_none()
    }) && crate::geography::natural_wonder_at(game, home).is_none()
}

fn reconcile_camp(camp: &mut Camp, home: PlotId, missions: &BTreeMap<UnitId, CampUnit>) {
    if let Some(state) = &mut camp.stock_reinforcements {
        state.recruited_scouts.retain(|unit| {
            missions
                .get(unit)
                .is_some_and(|mission| mission.home == home)
        });
    }
    camp.stock_operations.reconcile(home, missions);
    camp.scouting.reconcile(home, missions);
}

pub(crate) fn validate_state(game: &crate::model::Game) -> Result<(), String> {
    if invalid_free_city_defenders(game).next().is_some() {
        return Err("invalid Free City defender association".into());
    }
    if !game.systems.npc.free_city_reinforcements.valid(game) {
        return Err("invalid Free City reinforcement instance".into());
    }
    if !game.systems.npc.city_state_improvements.valid(game) {
        return Err("invalid City-State improvement plan".into());
    }
    if !city_state_defense::valid(game) {
        return Err("invalid City-State City Defense operation".into());
    }
    if !city_state_assault::valid(game) {
        return Err("invalid City-State City Assault operation".into());
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::{Command, Simulator},
        model::{Plot, Unit},
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

    #[test]
    fn first_managed_publication_repairs_stale_missions() {
        let rules = Arc::new(Ruleset::stock());
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let unit = game.players.get(actor).unwrap().units[0];
        let dead = UnitId(u32::MAX);
        game.systems.npc.units.insert(
            dead,
            CampUnit {
                home: PlotId(0),
                role: Role::Guardian,
            },
        );
        game.systems.npc.free_city_defenders.insert(dead, CityId(0));
        let mut simulation = Simulator { rules, game };
        let mut session = simulation.decision_session();

        session.execute(actor, Command::SkipUnit { unit }).unwrap();

        assert!(!session.game().systems.npc.units.contains_key(&dead));
        assert!(session.game().systems.npc.free_city_defenders.is_empty());
    }

    #[test]
    fn direct_plot_claim_removes_the_outpost_at_reconciliation() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let home = PlotId(0);
        *game.board.get_mut(home).unwrap() = Plot::default();
        game.systems.geography.wonders.clear();
        game.world.camps.clear();
        game.systems.npc = State::default();
        game.world.camps.insert(home, Camp::default());
        let owner = game.active_player;

        crate::lifecycle::set_plot_owner(&mut game, home, Some(owner));
        assert!(game.world.camps.contains_key(&home));
        let mut full = game.clone();
        reconcile(&mut full);
        reconcile_with_mission_validation(&mut game, CampMissionValidation::Scoped);

        assert!(game.world.camps.is_empty());
        assert_eq!(game.world.camps, full.world.camps);
        assert_eq!(game.systems.npc.camp_history, full.systems.npc.camp_history);
    }

    #[test]
    fn scoped_lifecycle_cleanup_matches_full_mission_reconciliation() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let major = game.active_player;
        let barbarians = barbarian(&game).unwrap();
        let home = PlotId(0);
        let removed_home = PlotId(1);
        *game.board.get_mut(home).unwrap() = Plot::default();
        *game.board.get_mut(removed_home).unwrap() = Plot::default();
        game.systems.geography.wonders.clear();
        game.world.camps.clear();
        game.systems.npc = State::default();

        let scout = || Unit {
            owner: barbarians,
            kind: UnitKind::Scout,
            plot: home,
            hp: 100,
            ..Unit::default()
        };
        let live = crate::lifecycle::insert_unit(&mut game, scout());
        let captured = crate::lifecycle::insert_unit(&mut game, scout());
        let no_home = crate::lifecycle::insert_unit(&mut game, scout());
        let dead = crate::lifecycle::insert_unit(&mut game, scout());
        let units = [live, captured, no_home, dead];
        game.world.camps.insert(
            home,
            Camp {
                stock_reinforcements: Some(OutpostReinforcements {
                    recruited_scouts: units.into(),
                    ..OutpostReinforcements::default()
                }),
                ..Camp::default()
            },
        );
        game.world.camps.insert(removed_home, Camp::default());
        for id in units {
            game.systems.npc.units.insert(
                id,
                CampUnit {
                    home: if id == no_home { removed_home } else { home },
                    role: Role::Scout { report: None },
                },
            );
            game.systems
                .npc
                .scout_birth_sight
                .insert(id, CampKind::Land);
        }

        let original_missions = game.systems.npc.units.clone();
        crate::engine::transfer_unit(&rules, &mut game, captured, major).unwrap();
        remove_camp(&mut game, removed_home);
        crate::lifecycle::remove_unit(&rules, &mut game, dead);
        let mut full = game.clone();
        // A raw fixture can still supply old missions after the underlying changes.
        full.systems.npc.units = original_missions;
        reconcile(&mut full);
        reconcile_with_mission_validation(&mut game, CampMissionValidation::Scoped);

        assert_eq!(game.systems.npc.units, full.systems.npc.units);
        assert_eq!(game.world.camps, full.world.camps);
        assert_eq!(
            game.systems.npc.scout_birth_sight,
            full.systems.npc.scout_birth_sight
        );
        assert_eq!(
            game.systems.npc.units.keys().copied().collect::<Vec<_>>(),
            [live]
        );
        assert_eq!(
            game.systems.npc.scout_birth_sight,
            [(live, CampKind::Land)].into()
        );
        let outpost = game.world.camps[&home]
            .stock_reinforcements
            .as_ref()
            .unwrap();
        assert_eq!(outpost.recruited_scouts, [live].into());
    }
}
