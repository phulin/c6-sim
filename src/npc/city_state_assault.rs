//! Saved City-State City Assault operations and their live assignments.

use super::city_state_assault_evaluation::{AssaultCandidate, AssaultDefinition};
use crate::{
    content::STOCK_RULESET_ID,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, PlayerKind},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct CityStateAssaults(BTreeMap<PlayerId, CityAssault>);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct CityAssault {
    pub(crate) definition: AssaultDefinition,
    pub(crate) enemy: PlayerId,
    pub(crate) target: AssaultSite,
    pub(crate) rally: AssaultSite,
    pub(crate) stage: AssaultStage,
    /// Whole capture value recorded when Military starts the operation.
    #[serde(default)]
    pub(crate) trigger_value: i32,
    /// Stock uses the absolute turn and treats zero as uninitialized.
    #[serde(default)]
    approach_started_turn: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rally_hold: Option<ApproachHold>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) approach_holds: BTreeMap<AssaultTeam, ApproachHold>,
    pub(crate) land_members: Vec<UnitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) naval_members: Option<Vec<UnitId>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub(crate) enum AssaultTeam {
    Land,
    Naval,
}

/// Held members retained by a Move control node for one target.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct ApproachHold {
    pub(crate) target: PlotId,
    pub(crate) units: Vec<UnitId>,
}

impl CityAssault {
    pub(crate) fn members(&self, team: AssaultTeam) -> Option<&[UnitId]> {
        match team {
            AssaultTeam::Land => Some(&self.land_members),
            AssaultTeam::Naval => self.naval_members.as_deref(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct AssaultSite {
    pub(crate) city: CityId,
    pub(crate) plot: PlotId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) enum AssaultStage {
    /// Initial recruitment and rallying.
    Preparing,
    Approach,
    Assault,
}

impl CityStateAssaults {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn active(&self, owner: PlayerId) -> Option<&CityAssault> {
        self.0.get(&owner)
    }

    pub(crate) fn contains_member(&self, unit: UnitId) -> bool {
        self.0.values().any(|assault| {
            assault.land_members.contains(&unit)
                || assault
                    .naval_members
                    .as_ref()
                    .is_some_and(|members| members.contains(&unit))
        })
    }
}

fn valid_opponents(game: &Game, owner: PlayerId, enemy: PlayerId) -> bool {
    game.ruleset_id == STOCK_RULESET_ID
        && game
            .players
            .get(owner)
            .is_some_and(|player| player.alive && player.kind == PlayerKind::CityState)
        && game.players.get(enemy).is_some_and(|player| player.alive)
        && crate::systems::is_at_war(game, owner, enemy)
}

impl AssaultSite {
    pub(crate) fn is_owned_city(self, game: &Game, owner: PlayerId) -> bool {
        game.cities
            .get(self.city)
            .is_some_and(|city| city.owner == owner && city.plot == self.plot)
            && game
                .board
                .get(self.plot)
                .is_some_and(|tile| tile.city == Some(self.city))
    }

    fn is_saved_site(self, game: &Game) -> bool {
        game.board.get(self.plot).is_some()
            && (game.cities.is_tombstone(self.city)
                || game
                    .cities
                    .get(self.city)
                    .is_some_and(|city| city.plot == self.plot))
    }
}

pub(crate) fn register(game: &mut Game, owner: PlayerId, candidate: AssaultCandidate) -> bool {
    let registry = &game.systems.npc.city_state_assaults;
    if registry.active(owner).is_some() || !valid_opponents(game, owner, candidate.enemy) {
        return false;
    }
    let target = AssaultSite {
        city: candidate.target_city,
        plot: candidate.target_plot,
    };
    let rally = AssaultSite {
        city: candidate.rally_city,
        plot: candidate.rally_plot,
    };
    if !target.is_owned_city(game, candidate.enemy) || !rally.is_owned_city(game, owner) {
        return false;
    }
    let naval_members = crate::geography::stock_coastal_land(game, target.plot).then(Vec::new);
    game.systems.npc.city_state_assaults.0.insert(
        owner,
        CityAssault {
            definition: candidate.definition,
            enemy: candidate.enemy,
            target,
            rally,
            stage: AssaultStage::Preparing,
            trigger_value: candidate.capture_value_q8 >> 8,
            approach_started_turn: 0,
            rally_hold: None,
            approach_holds: BTreeMap::new(),
            land_members: Vec::new(),
            naval_members,
        },
    );
    true
}

pub(crate) fn set_stage(game: &mut Game, owner: PlayerId, stage: AssaultStage) -> bool {
    let Some(assault) = game.systems.npc.city_state_assaults.0.get_mut(&owner) else {
        return false;
    };
    assault.stage = stage;
    if stage != AssaultStage::Preparing {
        assault.rally_hold = None;
    }
    true
}

pub(crate) fn store_rally_hold(game: &mut Game, owner: PlayerId, hold: Option<ApproachHold>) {
    let assault = game
        .systems
        .npc
        .city_state_assaults
        .0
        .get_mut(&owner)
        .unwrap();
    debug_assert_eq!(assault.stage, AssaultStage::Preparing);
    assault.rally_hold = hold;
}

pub(crate) fn begin_approach_evaluation(game: &mut Game, owner: PlayerId) -> Option<u32> {
    let assault = game.systems.npc.city_state_assaults.0.get_mut(&owner)?;
    if assault.stage != AssaultStage::Approach {
        return None;
    }
    if assault.approach_started_turn == 0 {
        assault.approach_started_turn = game.turn;
    }
    Some(assault.approach_started_turn)
}

pub(crate) fn finish_approach_evaluation(
    game: &mut Game,
    owner: PlayerId,
    holds: BTreeMap<AssaultTeam, ApproachHold>,
    arrived: bool,
) {
    let assault = game
        .systems
        .npc
        .city_state_assaults
        .0
        .get_mut(&owner)
        .unwrap();
    debug_assert_eq!(assault.stage, AssaultStage::Approach);
    assault.approach_holds = holds;
    if arrived {
        assault.stage = AssaultStage::Assault;
    }
}

/// Accept the controller's backup target, or retire when the backup is missing or invalid.
pub(crate) fn retarget_or_retire(
    game: &mut Game,
    owner: PlayerId,
    backup: Option<AssaultSite>,
) -> bool {
    let registry = &mut game.systems.npc.city_state_assaults.0;
    let Some(mut assault) = registry.remove(&owner) else {
        return false;
    };
    let Some(target) = backup.filter(|target| target.is_owned_city(game, assault.enemy)) else {
        return false;
    };
    assault.target = target;
    game.systems
        .npc
        .city_state_assaults
        .0
        .insert(owner, assault);
    true
}

pub(crate) fn retire(game: &mut Game, owner: PlayerId) -> bool {
    game.systems
        .npc
        .city_state_assaults
        .0
        .remove(&owner)
        .is_some()
}

pub(crate) fn cancel_at_peace(game: &mut Game, first: PlayerId, second: PlayerId) {
    let registry = &mut game.systems.npc.city_state_assaults.0;
    for (owner, enemy) in [(first, second), (second, first)] {
        if registry
            .get(&owner)
            .is_some_and(|assault| assault.enemy == enemy)
        {
            registry.remove(&owner);
        }
    }
}

fn live_member(game: &Game, owner: PlayerId, id: UnitId) -> bool {
    game.units
        .get(id)
        .is_some_and(|unit| unit.owner == owner && unit.hp > 0)
}

fn valid_members(game: &Game, owner: PlayerId, mut members: impl Iterator<Item = UnitId>) -> bool {
    let mut assigned = BTreeSet::new();
    members.all(|id| {
        assigned.insert(id)
            && live_member(game, owner, id)
            && !game.systems.npc.city_state_defenses.contains_member(id)
    })
}

pub(crate) fn replace_members(
    game: &mut Game,
    owner: PlayerId,
    land: Vec<UnitId>,
    naval: Option<Vec<UnitId>>,
) -> bool {
    let registry = &game.systems.npc.city_state_assaults;
    if registry
        .active(owner)
        .is_none_or(|assault| assault.naval_members.is_some() != naval.is_some())
        || !valid_members(
            game,
            owner,
            land.iter().chain(naval.iter().flatten()).copied(),
        )
    {
        return false;
    }
    let assault = game
        .systems
        .npc
        .city_state_assaults
        .0
        .get_mut(&owner)
        .unwrap();
    assault.land_members = land;
    assault.naval_members = naval;
    true
}

pub(super) fn reconcile(game: &mut Game) {
    let registry = std::mem::take(&mut game.systems.npc.city_state_assaults.0);
    for (owner, mut assault) in registry {
        if !valid_opponents(game, owner, assault.enemy) {
            continue;
        }
        assault
            .land_members
            .retain(|&id| live_member(game, owner, id));
        if let Some(members) = &mut assault.naval_members {
            members.retain(|&id| live_member(game, owner, id));
        }
        // Target and rally ownership may change before the next controller update.
        game.systems
            .npc
            .city_state_assaults
            .0
            .insert(owner, assault);
    }
}

pub(super) fn valid(game: &Game) -> bool {
    game.systems
        .npc
        .city_state_assaults
        .0
        .iter()
        .all(|(&owner, assault)| {
            valid_opponents(game, owner, assault.enemy)
                && assault.approach_started_turn <= game.turn
                && assault.rally_hold.as_ref().is_none_or(|hold| {
                    assault.stage == AssaultStage::Preparing && hold.target == assault.rally.plot
                })
                && assault.approach_holds.iter().all(|(&team, hold)| {
                    assault.members(team).is_some() && game.board.get(hold.target).is_some()
                })
                && assault.target.is_saved_site(game)
                && assault.rally.is_saved_site(game)
                && valid_members(
                    game,
                    owner,
                    assault
                        .land_members
                        .iter()
                        .chain(assault.naval_members.iter().flatten())
                        .copied(),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        diplomacy::{CityStatePeacePlan, peace_after_liberation},
        engine::Simulator,
        hex::Board,
        model::{City, Plot, Terrain},
        rules::Ruleset,
        setup::{GameConfig, StartEra, new_game},
    };
    use std::sync::Arc;

    fn fixture() -> (Arc<Ruleset>, Game, [PlayerId; 3]) {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 3,
                start_era: StartEra::Classical,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let states = game
            .players
            .iter()
            .filter_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        (rules, game, states)
    }

    fn start_war(game: &mut Game, first: PlayerId, second: PlayerId) {
        game.diplomacy.relation_mut(first, second).at_war = true;
    }

    fn city_site(game: &Game, owner: PlayerId) -> AssaultSite {
        let city = game.players.get(owner).unwrap().cities[0];
        AssaultSite {
            city,
            plot: game.cities.get(city).unwrap().plot,
        }
    }

    fn candidate(game: &Game, owner: PlayerId, enemy: PlayerId) -> AssaultCandidate {
        let target = city_site(game, enemy);
        let rally = city_site(game, owner);
        AssaultCandidate {
            definition: AssaultDefinition::WartimeAttackEnemyCity,
            enemy,
            target_city: target.city,
            target_plot: target.plot,
            rally_city: rally.city,
            rally_plot: rally.plot,
            odds: 0.5,
            score_q8: 256,
            capture_value_q8: 320,
        }
    }

    #[test]
    fn saved_assault_preserves_members_and_stage_and_legacy_game_defaults_empty() {
        let (rules, mut game, [owner, enemy, other]) = fixture();
        start_war(&mut game, owner, enemy);
        start_war(&mut game, owner, other);
        let first = candidate(&game, owner, enemy);
        let competing = candidate(&game, owner, other);
        assert!(register(&mut game, owner, first));
        assert!(!register(&mut game, owner, competing));
        let active = game.systems.npc.city_state_assaults.active(owner).unwrap();
        assert_eq!(active.stage, AssaultStage::Preparing);
        assert!(active.land_members.is_empty());
        assert_eq!(active.definition, first.definition);
        let naval = active.naval_members.clone();
        let ordered: Vec<_> = game
            .players
            .get(owner)
            .unwrap()
            .units
            .iter()
            .rev()
            .take(2)
            .copied()
            .collect();
        assert_eq!(ordered.len(), 2);
        assert!(replace_members(
            &mut game,
            owner,
            ordered.clone(),
            naval.clone()
        ));
        assert!(!replace_members(
            &mut game,
            owner,
            vec![ordered[0], ordered[0]],
            naval
        ));
        assert!(set_stage(&mut game, owner, AssaultStage::Approach));
        let started = game.turn;
        assert_eq!(begin_approach_evaluation(&mut game, owner), Some(started));
        finish_approach_evaluation(
            &mut game,
            owner,
            [(
                AssaultTeam::Land,
                ApproachHold {
                    target: first.target_plot,
                    units: vec![ordered[0]],
                },
            )]
            .into(),
            false,
        );
        game.turn += 1;

        let simulation = Simulator::new(rules.clone(), game).unwrap();
        let saved = simulation.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(rules.clone(), &saved).unwrap();
        let registry = &restored.game.systems.npc.city_state_assaults;
        assert_eq!(registry, &simulation.game.systems.npc.city_state_assaults);
        assert_eq!(registry.active(owner).unwrap().land_members, ordered);
        assert_eq!(
            registry.active(owner).unwrap().approach_started_turn,
            started
        );
        assert_eq!(
            registry.active(owner).unwrap().stage,
            AssaultStage::Approach
        );

        let mut legacy: serde_json::Value = serde_json::from_str(&saved).unwrap();
        let mut legacy_operation = legacy.clone();
        let fields = legacy_operation["game"]["systems"]["npc"]["city_state_assaults"]
            [owner.0.to_string()]
        .as_object_mut()
        .unwrap();
        fields.remove("approach_started_turn");
        fields.remove("trigger_value");
        let mut restored =
            Simulator::from_snapshot_json(rules.clone(), &legacy_operation.to_string()).unwrap();
        assert_eq!(
            restored
                .game
                .systems
                .npc
                .city_state_assaults
                .active(owner)
                .unwrap()
                .trigger_value,
            0
        );
        let restored_turn = restored.game.turn;
        assert_eq!(
            begin_approach_evaluation(&mut restored.game, owner),
            Some(restored_turn)
        );
        let mut invalid = legacy.clone();
        invalid["game"]["systems"]["npc"]["city_state_assaults"][owner.0.to_string()]["target"]["city"] =
            serde_json::json!(u32::MAX);
        assert!(matches!(
            Simulator::from_snapshot_json(rules.clone(), &invalid.to_string()),
            Err(crate::engine::Error::Snapshot(reason)) if reason == "invalid City-State City Assault operation"
        ));
        legacy["game"]["systems"]["npc"]
            .as_object_mut()
            .unwrap()
            .remove("city_state_assaults");
        let restored = Simulator::from_snapshot_json(rules, &legacy.to_string()).unwrap();
        assert!(restored.game.systems.npc.city_state_assaults.is_empty());
    }

    #[test]
    fn retarget_keeps_naval_roster_presence_and_reconciliation_preserves_a_lost_target() {
        let (rules, mut game, [owner, enemy, third]) = fixture();
        game.board = Board::new(24, 1, false, Plot::default());
        game.systems.geography.wonders.clear();
        for index in 3..13 {
            game.board.get_mut(PlotId(index)).unwrap().terrain = Terrain::Coast;
        }
        for (player, plot) in [(owner, PlotId(0)), (enemy, PlotId(2)), (third, PlotId(16))] {
            let city = city_site(&game, player).city;
            game.cities.get_mut(city).unwrap().plot = plot;
            game.board.get_mut(plot).unwrap().city = Some(city);
        }
        start_war(&mut game, owner, enemy);
        let candidate = candidate(&game, owner, enemy);
        let old_target = city_site(&game, enemy);
        let backup = city_site(&game, third);
        assert!(register(&mut game, owner, candidate));
        assert_eq!(
            game.systems
                .npc
                .city_state_assaults
                .active(owner)
                .unwrap()
                .naval_members,
            Some(Vec::new())
        );
        game.turn = 0;
        assert!(set_stage(&mut game, owner, AssaultStage::Approach));
        assert_eq!(begin_approach_evaluation(&mut game, owner), Some(0));
        game.turn = 20;
        assert_eq!(begin_approach_evaluation(&mut game, owner), Some(20));
        finish_approach_evaluation(
            &mut game,
            owner,
            [(
                AssaultTeam::Land,
                ApproachHold {
                    target: old_target.plot,
                    units: Vec::new(),
                },
            )]
            .into(),
            false,
        );
        let members = game.players.get(owner).unwrap().units[..2].to_vec();
        assert!(replace_members(
            &mut game,
            owner,
            members.clone(),
            Some(Vec::new())
        ));
        crate::lifecycle::remove_unit(&rules, &mut game, members[0]);
        game.board.get_mut(old_target.plot).unwrap().city = None;
        game.cities.remove(old_target.city).unwrap();

        super::reconcile(&mut game);
        let active = game.systems.npc.city_state_assaults.active(owner).unwrap();
        assert_eq!(active.target, old_target);
        assert_eq!(active.land_members, [members[1]]);
        assert!(valid(&game));

        game.cities.get_mut(backup.city).unwrap().owner = enemy;
        assert!(retarget_or_retire(&mut game, owner, Some(backup)));
        game.turn = 29;
        assert_eq!(begin_approach_evaluation(&mut game, owner), Some(20));
        let active = game.systems.npc.city_state_assaults.active(owner).unwrap();
        assert_eq!(active.stage, AssaultStage::Approach);
        assert_eq!(active.target, backup);
        assert_eq!(active.trigger_value, candidate.capture_value_q8 >> 8);
        assert_eq!(
            active.approach_holds[&AssaultTeam::Land].target,
            old_target.plot
        );
        assert_eq!(active.rally.plot, PlotId(0));
        assert_eq!(active.naval_members, Some(Vec::new()));
        assert!(!retarget_or_retire(&mut game, owner, Some(old_target)));
        assert!(game.systems.npc.city_state_assaults.active(owner).is_none());

        game.board.get_mut(old_target.plot).unwrap().city = Some(backup.city);
        game.cities.get_mut(backup.city).unwrap().plot = old_target.plot;
        game.board.get_mut(PlotId(12)).unwrap().terrain = Terrain::Grassland;
        let lake_target = AssaultCandidate {
            target_city: backup.city,
            ..candidate
        };
        assert!(register(&mut game, owner, lake_target));
        assert_eq!(
            game.systems
                .npc
                .city_state_assaults
                .active(owner)
                .unwrap()
                .naval_members,
            None
        );
        assert!(retire(&mut game, owner));
    }

    #[test]
    fn peace_immediately_cancels_both_directions_and_leaves_other_wars_alone() {
        let (rules, mut game, [first, second, third]) = fixture();
        let major = game.active_player;
        for (owner, enemy) in [(first, second), (second, first), (third, first)] {
            start_war(&mut game, owner, enemy);
            let attack = candidate(&game, owner, enemy);
            assert!(register(&mut game, owner, attack));
        }
        peace_after_liberation(&mut game, first, second);
        let registry = &game.systems.npc.city_state_assaults;
        assert!(registry.active(first).is_none());
        assert!(registry.active(second).is_none());
        assert_eq!(registry.active(third).unwrap().enemy, first);
        assert!(crate::systems::is_at_war(&game, third, first));

        let plot = game
            .units
            .get(game.players.get(major).unwrap().units[0])
            .unwrap()
            .plot;
        let city = game.cities.insert(City {
            owner: major,
            plot,
            ..City::default()
        });
        game.players.get_mut(major).unwrap().cities.push(city);
        game.board.get_mut(plot).unwrap().city = Some(city);
        start_war(&mut game, first, major);
        game.players.get_mut(major).unwrap().met.insert(first);
        let attack = candidate(&game, first, major);
        assert!(register(&mut game, first, attack));

        start_war(&mut game, second, major);
        let former_suzerain = game
            .players
            .iter()
            .find_map(|(id, player)| {
                (id != major && player.kind == PlayerKind::Major).then_some(id)
            })
            .unwrap();
        game.systems
            .diplomacy
            .aligned_wars
            .insert(crate::model::Diplomacy::key(second, major), former_suzerain);
        let aligned_attack = candidate(&game, second, major);
        assert!(register(&mut game, second, aligned_attack));

        CityStatePeacePlan::prepare(&game, major, first)
            .unwrap()
            .apply(&rules, &mut game);
        assert!(game.systems.npc.city_state_assaults.active(first).is_none());
        assert!(
            game.systems
                .npc
                .city_state_assaults
                .active(second)
                .is_none()
        );
        assert!(!crate::systems::is_at_war(&game, second, major));
        assert_eq!(
            game.systems
                .npc
                .city_state_assaults
                .active(third)
                .unwrap()
                .enemy,
            first
        );
        assert!(crate::systems::is_at_war(&game, third, first));
    }
}
