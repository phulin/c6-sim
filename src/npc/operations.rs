use super::{
    Camp, CampPhase, Game, PlotId, RaidTarget, Role, UnitId, barbarian, camp_tribe_name,
    captive_safety, scout_reports::CityComponent,
};
use crate::{model::Unit, rules::Ruleset};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const APPROACH_RADIUS: u32 = 2;
const HARASSMENT_MOVE_RADIUS: u32 = 3;
const RALLY_RADIUS: u32 = 2;
const RETURN_RADIUS: u32 = 1;
const RETURN_CLUSTER_RADIUS: u32 = 4;
const RAID_SCORE_REQUIRED: u32 = 10;
const PILLAGE_SCORE: u32 = 5;
const HARASSMENT_LIMIT: u32 = 10;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockOperations {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<StockOperation>,
    #[serde(default)]
    pub raid_pillage_score: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) attack_targets: Vec<CityComponent>,
}

impl StockOperations {
    pub(super) fn is_empty(&self) -> bool {
        self.active.is_none() && self.attack_targets.is_empty() && self.raid_pillage_score == 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockOperation {
    pub kind: StockOperationKind,
    pub target: RaidTarget,
    pub(super) city: CityComponent,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    completion_notice_cleared: bool,
    pub stage: StockOperationStage,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub members: BTreeMap<UnitId, Role>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub new_members: Vec<UnitId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) return_pending: Vec<UnitId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StockOperationKind {
    Raid,
    CityAttack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StockOperationStage {
    Recruiting { since: u32 },
    Rallying,
    Approaching,
    Harassing { since: u32 },
    Returning,
    Attacking,
    Ended,
}

impl StockOperation {
    pub(super) fn start(
        kind: StockOperationKind,
        target: RaidTarget,
        city: CityComponent,
        turn: u32,
    ) -> Self {
        Self {
            kind,
            target,
            city,
            completion_notice_cleared: false,
            stage: StockOperationStage::Recruiting { since: turn },
            members: BTreeMap::new(),
            new_members: Vec::new(),
            return_pending: Vec::new(),
        }
    }

    pub(super) fn movement_goal(&self, home: PlotId) -> Option<(PlotId, u32)> {
        match self.stage {
            StockOperationStage::Rallying => Some((home, RALLY_RADIUS)),
            StockOperationStage::Approaching => Some((self.target.plot, APPROACH_RADIUS)),
            StockOperationStage::Returning => Some((home, RETURN_RADIUS)),
            _ => None,
        }
    }
}

pub(super) fn unit_operation(game: &Game, id: UnitId) -> Option<(PlotId, &StockOperation)> {
    let home = game.systems.npc.units.get(&id)?.home;
    let operation = game
        .world
        .camps
        .get(&home)?
        .stock_operations
        .active
        .as_ref()?;
    operation
        .members
        .contains_key(&id)
        .then_some((home, operation))
}

pub(super) fn reconcile(game: &mut Game) {
    let missions = &game.systems.npc.units;
    for (&home, camp) in &mut game.world.camps {
        if let Some(operation) = &mut camp.stock_operations.active {
            let role = Role::Raider {
                target: Some(operation.target),
            };
            operation.members.retain(|id, _| {
                missions
                    .get(id)
                    .is_some_and(|mission| mission.home == home && mission.role == role)
            });
            operation
                .new_members
                .retain(|id| operation.members.contains_key(id));
            operation
                .return_pending
                .retain(|id| operation.members.contains_key(id));
        }
    }
}

pub(super) fn refresh(camp: &mut Camp) {
    if let Some(operation) = &mut camp.stock_operations.active {
        if operation.stage == StockOperationStage::Ended {
            camp.stock_operations.active = None;
        } else {
            operation.new_members.clear();
        }
    }
}

pub(crate) fn restore_raid_completion_notices(game: &mut Game) {
    let players = &game.players;
    // Reloading resolves the original owner-local component once. A later city
    // in that slot cannot restore a notice which was cleared here.
    for operation in game
        .world
        .camps
        .values_mut()
        .filter_map(|camp| camp.stock_operations.active.as_mut())
    {
        if operation.kind == StockOperationKind::Raid
            && operation.stage != StockOperationStage::Ended
            && operation.city.has_empty_slot(players)
        {
            operation.completion_notice_cleared = true;
        }
    }
}

pub(super) fn advance(rules: &Ruleset, game: &mut Game, home: PlotId) {
    use StockOperationStage::*;
    loop {
        let Some(operation) = game.world.camps[&home].stock_operations.active.as_ref() else {
            return;
        };
        if matches!(operation.stage, Recruiting { .. } | Ended) {
            return;
        }
        let controlled = || controlled_units(game, home, operation);
        let turn = game.turn;
        let next = match operation.stage {
            Rallying if within(game, controlled(), home, RALLY_RADIUS) => Approaching,
            Approaching if game.board.get(operation.target.plot).is_none() => {
                end(game, home);
                return;
            }
            Approaching if approached(rules, game, controlled(), operation) => {
                match operation.kind {
                    StockOperationKind::Raid => Harassing { since: turn },
                    StockOperationKind::CityAttack => Attacking,
                }
            }
            Harassing { since } => {
                let elapsed = turn.saturating_sub(since);
                if game.world.camps[&home].stock_operations.raid_pillage_score
                    >= RAID_SCORE_REQUIRED
                {
                    Returning
                } else if controlled().next().is_none()
                    && operation.city.resolve(game) == Some(operation.target)
                    && knows_city_at(game, operation.target.plot)
                {
                    end(game, home);
                    return;
                } else if elapsed > HARASSMENT_LIMIT
                    && (elapsed >= super::camps::scaled_interval(game, HARASSMENT_LIMIT)
                        || !knows_city_at(game, operation.target.plot)
                            && harassment_move_complete(rules, game, operation, controlled()))
                {
                    Returning
                } else {
                    return;
                }
            }
            Returning => {
                let city = operation.city;
                let (returned, pending) = return_to_camp(rules, game, home, operation);
                if !returned {
                    game.world
                        .camps
                        .get_mut(&home)
                        .unwrap()
                        .stock_operations
                        .active
                        .as_mut()
                        .unwrap()
                        .return_pending = pending;
                    return;
                }
                if !operation.completion_notice_cleared
                    && (city.resolve(game).is_some()
                        || game.world.camps[&home]
                            .scouting
                            .can_notice_empty_city_slot(game, city))
                {
                    game.world
                        .camps
                        .get_mut(&home)
                        .unwrap()
                        .stock_operations
                        .attack_targets
                        .push(city);
                }
                end(game, home);
                return;
            }
            Attacking
                if controlled().next().is_none() || !knows_city_at(game, operation.target.plot) =>
            {
                end(game, home);
                return;
            }
            _ => return,
        };
        game.world
            .camps
            .get_mut(&home)
            .unwrap()
            .stock_operations
            .active
            .as_mut()
            .unwrap()
            .stage = next;
    }
}

fn knows_city_at(game: &Game, center: PlotId) -> bool {
    let Some(player) = barbarian(game).and_then(|id| game.players.get(id)) else {
        return false;
    };
    let Some(city) = game
        .board
        .get(center)
        .and_then(|tile| tile.city)
        .and_then(|city| game.cities.get(city))
    else {
        return false;
    };
    // Activation refreshes Barbarian Targets from the current city's districts,
    // including districts revealed on a previous turn.
    player.discovered.contains(&center)
        || player.visible.contains(&center)
        || city.districts.iter().any(|&id| {
            game.districts.get(id).is_some_and(|district| {
                player.discovered.contains(&district.plot)
                    || player.visible.contains(&district.plot)
            })
        })
}

fn controlled_units<'a>(
    game: &'a Game,
    home: PlotId,
    operation: &'a StockOperation,
) -> impl Iterator<Item = (UnitId, &'a Unit)> + 'a {
    let owner = barbarian(game);
    let role = Role::Raider {
        target: Some(operation.target),
    };
    operation.members.keys().filter_map(move |&id| {
        let mission = game.systems.npc.units.get(&id)?;
        let unit = game.units.get(id)?;
        (mission.home == home && mission.role == role && unit.hp > 0 && Some(unit.owner) == owner)
            .then_some((id, unit))
    })
}

fn within<'a>(
    game: &Game,
    mut controlled: impl Iterator<Item = (UnitId, &'a Unit)>,
    target: PlotId,
    radius: u32,
) -> bool {
    controlled.any(|(_, unit)| {
        game.board
            .distance(unit.plot, target)
            .is_some_and(|d| d <= radius)
    })
}

fn harassment_move_complete<'a>(
    rules: &Ruleset,
    game: &Game,
    operation: &StockOperation,
    controlled: impl Iterator<Item = (UnitId, &'a Unit)>,
) -> bool {
    let regular = controlled.filter(|(id, unit)| {
        !operation.new_members.contains(id)
            && rules
                .units
                .get_kind(&unit.kind)
                .is_some_and(|def| !def.can_paradrop)
    });
    within(game, regular, operation.target.plot, HARASSMENT_MOVE_RADIUS)
}

fn approached<'a>(
    rules: &Ruleset,
    game: &Game,
    controlled: impl Iterator<Item = (UnitId, &'a Unit)>,
    operation: &StockOperation,
) -> bool {
    let target = operation.target.plot;
    let mut nearest = None;
    let mut nearest_new = None;
    for (id, unit) in controlled {
        let Some(distance) = game.board.distance(unit.plot, target) else {
            continue;
        };
        if distance <= APPROACH_RADIUS {
            return true;
        }
        if rules
            .units
            .get_kind(&unit.kind)
            .is_none_or(|def| def.can_paradrop)
        {
            continue;
        }
        let group = if operation.new_members.contains(&id) {
            &mut nearest_new
        } else {
            &mut nearest
        };
        if group.is_none_or(|(old, _, _)| distance < old) {
            *group = Some((distance, id, unit));
        }
    }
    nearest.or(nearest_new).is_some_and(|(_, id, unit)| {
        captive_safety::one_turn_landings(rules, game, id, unit, &[]).any(|(plot, remaining)| {
            game.board.distance(plot, target) == Some(APPROACH_RADIUS) && !remaining.is_empty()
        })
    })
}

fn return_to_camp(
    rules: &Ruleset,
    game: &Game,
    home: PlotId,
    operation: &StockOperation,
) -> (bool, Vec<UnitId>) {
    // The operation team clears its new-member list at the next refresh.
    let mut pending_ids = operation.return_pending.clone();
    for &id in &operation.new_members {
        if !pending_ids.contains(&id) {
            pending_ids.push(id);
        }
    }
    let controlled: BTreeMap<_, _> = controlled_units(game, home, operation).collect();
    let mut pending: Vec<_> = pending_ids
        .iter()
        .filter_map(|id| {
            let plot = controlled.get(id)?.plot;
            Some((*id, plot, game.board.distance(plot, home)?))
        })
        .collect();
    let mut regular: Vec<_> = controlled
        .into_iter()
        .filter(|(id, unit)| {
            !pending_ids.contains(id)
                && !rules
                    .units
                    .get_kind(&unit.kind)
                    .is_some_and(|def| def.can_paradrop)
        })
        .map(|(_, unit)| unit.plot)
        .collect();
    let near_camp = |plot| {
        game.board
            .distance(plot, home)
            .is_some_and(|distance| distance <= RETURN_RADIUS)
    };
    if regular.is_empty() {
        // Pending order breaks equal-distance ties.
        if let Some((index, _)) = pending
            .iter()
            .enumerate()
            .min_by_key(|(_, (_, _, distance))| *distance)
        {
            regular.push(pending.remove(index).1);
        }
    } else if !regular.iter().copied().any(near_camp) {
        pending.retain(|&(_, plot, distance)| {
            if distance <= RETURN_RADIUS {
                regular.push(plot);
                false
            } else {
                true
            }
        });
    }

    let regular_arrived = regular.iter().copied().any(near_camp);
    let team_size = regular.len();
    let near = |a, b| {
        game.board
            .distance(a, b)
            .is_some_and(|distance| distance <= RETURN_CLUSTER_RADIUS)
    };
    // Explore every regular member connected to the camp by gaps of at most four.
    let mut cluster = vec![home];
    let mut next = 0;
    while next < cluster.len() {
        let from = cluster[next];
        regular.retain(|&plot| {
            if near(from, plot) {
                cluster.push(plot);
                false
            } else {
                true
            }
        });
        next += 1;
    }
    if regular_arrived && cluster.len() - 1 > team_size / 2 {
        return (true, Vec::new());
    }

    pending.retain(|&(_, plot, _)| !cluster[1..].iter().any(|&member| near(member, plot)));
    let pending_arrived = pending
        .iter()
        .any(|&(_, _, distance)| distance <= RETURN_RADIUS);
    (
        pending_arrived,
        pending.into_iter().map(|(id, _, _)| id).collect(),
    )
}

pub(super) fn end(game: &mut Game, home: PlotId) {
    let camp = game.world.camps.get_mut(&home).unwrap();
    let operation = camp.stock_operations.active.as_mut().unwrap();
    operation.stage = StockOperationStage::Ended;
    operation.new_members.clear();
    operation.return_pending.clear();
    let assigned = Role::Raider {
        target: Some(operation.target),
    };
    let reinforcements = camp.stock_reinforcements.as_mut().unwrap();
    for (id, original) in std::mem::take(&mut operation.members) {
        if let Some(mission) = game.systems.npc.units.get_mut(&id)
            && mission.home == home
            && mission.role == assigned
        {
            mission.role = original;
        }
        reinforcements.recruited_scouts.remove(&id);
    }
    reinforcements.raid_started_turn = None;
    camp.phase = CampPhase::Scouting;
}

pub(crate) fn on_pillage(rules: &Ruleset, game: &mut Game, unit: UnitId) {
    if rules.id != crate::content::STOCK_RULESET_ID
        || !game
            .units
            .get(unit)
            .is_some_and(|unit| Some(unit.owner) == barbarian(game))
    {
        return;
    }
    let Some(home) = game
        .systems
        .npc
        .units
        .get(&unit)
        .map(|mission| mission.home)
    else {
        return;
    };
    if camp_tribe_name(game, home).is_some() {
        let operations = &mut game.world.camps.get_mut(&home).unwrap().stock_operations;
        operations.raid_pillage_score = operations.raid_pillage_score.saturating_add(PILLAGE_SCORE);
    }
}

pub(super) fn valid_state(game: &Game, home: PlotId, camp: &Camp) -> bool {
    let operations = &camp.stock_operations;
    operations.is_empty()
        || camp_tribe_name(game, home).is_some()
            && operations
                .attack_targets
                .iter()
                .all(|city| city.valid(game))
            && operations.active.as_ref().is_none_or(|operation| {
                game.board.get(operation.target.plot).is_some()
                    && operation.city.valid(game)
                    && (!operation.completion_notice_cleared
                        || operation.kind == StockOperationKind::Raid)
                    && camp.stock_reinforcements.is_some()
                    && operation.members.keys().all(|unit| {
                        game.systems.npc.units.get(unit).is_some_and(|mission| {
                            mission.home == home
                                && mission.role
                                    == Role::Raider {
                                        target: Some(operation.target),
                                    }
                        })
                    })
                    && [operation.new_members.as_slice(), &operation.return_pending]
                        .into_iter()
                        .all(|members| {
                            members.iter().all(|id| operation.members.contains_key(id))
                                && members.iter().collect::<BTreeSet<_>>().len() == members.len()
                        })
                    && (operation.return_pending.is_empty()
                        || operation.stage == StockOperationStage::Returning)
                    && match operation.stage {
                        StockOperationStage::Recruiting { since } => {
                            since <= game.turn && operation.members.is_empty()
                        }
                        StockOperationStage::Ended => operation.members.is_empty(),
                        StockOperationStage::Harassing { since } => {
                            operation.kind == StockOperationKind::Raid && since <= game.turn
                        }
                        StockOperationStage::Returning => {
                            operation.kind == StockOperationKind::Raid
                        }
                        StockOperationStage::Rallying | StockOperationStage::Attacking => {
                            operation.kind == StockOperationKind::CityAttack
                        }
                        StockOperationStage::Approaching => true,
                    }
            })
}
