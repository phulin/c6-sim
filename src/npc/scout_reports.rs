use super::{
    CampKind, CampPhase, CampTribeNameVariant, CampUnit, RaidTarget, Role, StockOperationKind,
    barbarian, camp_tribe_name, camps, captive_safety, operations,
};
use crate::{
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, Player, PlayerKind, Unit},
    query::movement::observed::Facts,
    rules::{Domain, FormationClass, Ruleset},
    setup::GameDifficulty,
    store::Store,
};
use serde::{Deserialize, Serialize};

const BOLDNESS_PER_ACTIVATION: i32 = 2;
const ORDINARY_RAID_BOLDNESS: i32 = 10;
const CITY_ATTACK_BOLDNESS: i32 = 25;
const NAVAL_TRIBE_THREE_RAID_BOLDNESS: i32 = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scouting {
    boldness: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    returning: Option<ReturningScout>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    return_tree_ended: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reported_cities: Vec<CityComponent>,
}

impl Scouting {
    pub(super) fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub(super) fn has_selected_returning_scout(&self, unit: UnitId) -> bool {
        self.returning
            .is_some_and(|returning| returning.unit == unit && returning.selected)
    }

    pub(super) fn can_notice_empty_city_slot(&self, game: &Game, city: CityComponent) -> bool {
        self.boldness < CITY_ATTACK_BOLDNESS
            && city.living_owner(game).is_some()
            && city.has_empty_slot(&game.players)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ReturningScout {
    unit: UnitId,
    city: CityComponent,
    selected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CityComponent {
    owner: PlayerId,
    slot: u32,
}

impl CityComponent {
    pub(super) fn resolve(self, game: &Game) -> Option<RaidTarget> {
        let player = self.living_owner(game)?;
        // City transfer releases the old owner's slot. A later city may reuse it.
        let (_, city) = occupied_slots(player).find(|&(slot, _)| slot == self.slot)?;
        let state = game.cities.get(city)?;
        (state.owner == self.owner).then_some(RaidTarget {
            city,
            plot: state.plot,
        })
    }

    fn living_owner(self, game: &Game) -> Option<&Player> {
        game.players
            .get(self.owner)
            .filter(|player| player.alive && player.kind == PlayerKind::Major)
    }

    pub(super) fn has_empty_slot(self, players: &Store<PlayerId, Player>) -> bool {
        players
            .get(self.owner)
            .is_some_and(|player| player.free_city_slots.contains(&self.slot))
    }

    pub(super) fn for_target(game: &Game, target: RaidTarget) -> Option<Self> {
        let owner = game.cities.get(target.city)?.owner;
        let player = game.players.get(owner)?;
        let (slot, _) = occupied_slots(player).find(|&(_, id)| id == target.city)?;
        Some(Self { owner, slot })
    }

    pub(super) fn valid(self, game: &Game) -> bool {
        game.players.get(self.owner).is_some_and(|player| {
            (self.slot as usize) < player.cities.len() + player.free_city_slots.len()
        })
    }
}

fn occupied_slots(player: &Player) -> impl Iterator<Item = (u32, CityId)> {
    (0..)
        .filter(|slot| !player.free_city_slots.contains(slot))
        .zip(player.cities.iter().copied())
}

pub(crate) fn observes_unit_sight(game: &Game, unit: UnitId) -> bool {
    let npc = &game.systems.npc;
    npc.scout_birth_sight.get(&unit) != Some(&CampKind::Naval)
        && npc.units.get(&unit).is_some_and(|mission| {
            matches!(mission.role, Role::Scout { .. })
                && camp_tribe_name(game, mission.home).is_some()
        })
}

pub(crate) fn scout_birth_sight_pending(game: &Game) -> bool {
    !game.systems.npc.scout_birth_sight.is_empty()
}

/// Consume a seat's fresh sighting from the ordered unit visibility producer.
pub(crate) fn on_unit_sight(game: &mut Game, unit: UnitId, owner: PlayerId, plot: PlotId) {
    if !observes_unit_sight(game, unit)
        || barbarian(game) != Some(owner)
        || game.units.get(unit).is_none_or(|unit| unit.owner != owner)
    {
        return;
    }
    let Some(tile) = game.board.get(plot) else {
        return;
    };
    let Some(victim) = tile.owner.filter(|&victim| {
        victim != owner && (tile.improvement.is_some() || tile.district.is_some())
    }) else {
        return;
    };
    let npc = &game.systems.npc;
    if npc.scout_sighting_turns.get(&victim).copied().unwrap_or(0) > game.turn {
        return;
    }
    let Some(player) = game.players.get(victim) else {
        return;
    };
    let Some((slot, target)) = occupied_slots(player).find_map(|(slot, city)| {
        let state = game.cities.get(city)?;
        (state.owner == victim && state.territory.contains(&plot)).then_some((
            slot,
            RaidTarget {
                city,
                plot: state.plot,
            },
        ))
    }) else {
        return;
    };
    let major = player.kind == PlayerKind::Major;
    let home = npc.units[&unit].home;
    // Scenario configuration currently exposes a single handicap for the map.
    let handicap = game
        .world
        .difficulty
        .map_or(GameDifficulty::Prince, |settings| settings.level)
        .diplomacy_index();
    let cooldown = u32::try_from((18 - 3 * handicap).max(0)).unwrap();
    game.systems
        .npc
        .scout_sighting_turns
        .insert(victim, game.turn.saturating_add(cooldown));

    let scouting = &mut game.world.camps.get_mut(&home).unwrap().scouting;
    if major && scouting.returning.is_none() && !scouting.return_tree_ended {
        scouting.returning = Some(ReturningScout {
            unit,
            city: CityComponent {
                owner: victim,
                slot,
            },
            selected: false,
        });
        game.systems.npc.units.get_mut(&unit).unwrap().role = Role::Scout {
            report: Some(target),
        };
    }
}

fn report_for(game: &Game, home: PlotId, unit: UnitId) -> Option<RaidTarget> {
    match game.systems.npc.units.get(&unit)? {
        CampUnit {
            home: assigned,
            role: Role::Scout { report },
        } if *assigned == home => *report,
        _ => None,
    }
}

pub(super) fn reconcile(game: &mut Game) {
    let npc = &mut game.systems.npc;
    npc.scout_birth_sight
        .retain(|unit, _| npc.units.contains_key(unit));
    for (&home, camp) in &mut game.world.camps {
        if let Some(returning) = camp.scouting.returning
            && !matches!(game.systems.npc.units.get(&returning.unit), Some(CampUnit {
                home: assigned, role: Role::Scout { report: Some(_) }
            }) if *assigned == home)
        {
            camp.scouting.returning = None;
            camp.scouting.return_tree_ended = true;
        }
    }
}

pub(super) fn valid_state(game: &Game) -> bool {
    let npc = &game.systems.npc;
    npc.scout_activation_pending
        .is_none_or(|owner| barbarian(game) == Some(owner))
        && npc
            .scout_birth_sight
            .keys()
            .all(|id| npc.units.contains_key(id))
        && npc
            .scout_sighting_turns
            .keys()
            .all(|&victim| game.players.get(victim).is_some())
        && game.world.camps.iter().all(|(&home, camp)| {
            let scouting = &camp.scouting;
            scouting.is_empty()
                || camp_tribe_name(game, home).is_some()
                    && scouting.returning.is_none_or(|returning| {
                        report_for(game, home, returning.unit).is_some()
                            && returning.city.valid(game)
                    })
                    && scouting
                        .reported_cities
                        .iter()
                        .all(|report| report.valid(game))
        })
}

/// Update outpost boldness and reinforcements before combat defeat removes assignments.
pub(crate) fn on_unit_combat(rules: &Ruleset, game: &mut Game, attacker: UnitId, defender: UnitId) {
    let Some((attacking, defending)) = game.units.get(attacker).zip(game.units.get(defender))
    else {
        return;
    };
    let casualty = if defending.hp <= 0 {
        defender
    } else if attacking.hp <= 0 {
        attacker
    } else {
        return;
    };
    let is_barbarian = |unit: &Unit| {
        game.players
            .get(unit.owner)
            .is_some_and(|player| player.kind == PlayerKind::Barbarian)
    };
    let attacker_is_barbarian = is_barbarian(attacking);
    let defender_is_barbarian = is_barbarian(defending);
    let participant = if attacker_is_barbarian {
        attacker
    } else if defender_is_barbarian {
        defender
    } else {
        return;
    };
    let Some(mission) = game.systems.npc.units.get(&participant) else {
        return;
    };
    let home = mission.home;
    if camp_tribe_name(game, home).is_none() {
        return;
    }
    let own_loss = if casualty == defender {
        defender_is_barbarian
    } else {
        attacker_is_barbarian
    };
    let defeated = if casualty == defender {
        defending
    } else {
        attacking
    };
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let explore = game
        .systems
        .npc
        .units
        .get(&casualty)
        .is_some_and(|mission| {
            matches!(mission.role, Role::Scout { .. })
                || game.world.camps.get(&mission.home)
                    .and_then(|camp| camp.stock_reinforcements.as_ref())
                    .is_some_and(|state| state.recruited_scouts.contains(&casualty))
        })
        // These recruits retain Explore AI even when they have no Scout mission.
        || (stock && matches!(defeated.kind.as_str(), "ranger" | "skirmisher"));
    if own_loss && !explore && stock {
        let support = rules
            .units
            .get_kind(&defeated.kind)
            .is_some_and(|def| def.formation_class() == FormationClass::Support);
        if !support {
            let reinforcements = camps::stock_reinforcements(game, home);
            reinforcements.military_count = reinforcements.military_count.wrapping_sub(1);
        }
    }
    let change = if !own_loss {
        15
    } else if explore {
        -5
    } else {
        -10
    };
    let scouting = &mut game.world.camps.get_mut(&home).unwrap().scouting;
    scouting.boldness = scouting.boldness.wrapping_add(change);
}

fn threshold(game: &Game, home: PlotId) -> Option<i32> {
    let tribe = camp_tribe_name(game, home)?;
    Some(
        if tribe.kind == CampKind::Naval && tribe.variant == CampTribeNameVariant::Three {
            NAVAL_TRIBE_THREE_RAID_BOLDNESS
        } else {
            ORDINARY_RAID_BOLDNESS
        },
    )
}

pub(super) fn activate_upkeep(rules: &Ruleset, game: &mut Game, home: PlotId) {
    let Some(threshold) = threshold(game, home) else {
        return;
    };
    let camp = game.world.camps.get_mut(&home).unwrap();
    let scouting = &mut camp.scouting;
    scouting.boldness = scouting.boldness.wrapping_add(BOLDNESS_PER_ACTIVATION);
    scouting.return_tree_ended = false;
    if rules.id == crate::content::STOCK_RULESET_ID {
        operations::refresh(camp);
        if handle_city_attack_queue(game, home) {
            return;
        }
    }
    let scouting = &game.world.camps[&home].scouting;
    if let Some(&target) = scouting.reported_cities.last()
        && try_start_raid(rules, game, home, target, threshold)
    {
        game.world
            .camps
            .get_mut(&home)
            .unwrap()
            .scouting
            .reported_cities
            .pop();
    }
}

fn handle_city_attack_queue(game: &mut Game, home: PlotId) -> bool {
    let camp = &game.world.camps[&home];
    let operations = &camp.stock_operations;
    let Some(&head) = operations.attack_targets.last() else {
        return false;
    };
    if operations
        .active
        .as_ref()
        .is_some_and(|op| op.kind == StockOperationKind::CityAttack)
    {
        return false;
    }
    if camp.scouting.boldness >= CITY_ATTACK_BOLDNESS {
        let target = head.resolve(game);
        if target.is_none() || operations.active.is_none() {
            game.world
                .camps
                .get_mut(&home)
                .unwrap()
                .stock_operations
                .attack_targets
                .pop();
            if let Some(target) = target {
                camps::start_stock_operation(
                    game,
                    home,
                    target,
                    head,
                    StockOperationKind::CityAttack,
                );
            }
        }
    }
    true
}

/// Run after initial unit sight, so a locally born Scout can participate this turn.
pub(crate) fn finish_scout_activation(rules: &Ruleset, game: &mut Game) {
    game.systems.npc.scout_birth_sight.clear();
    let Some(owner) = game.systems.npc.scout_activation_pending.take() else {
        return;
    };
    let returning: Vec<_> = game
        .world
        .camps
        .iter()
        .filter_map(|(&home, camp)| camp.scouting.returning.map(|returning| (home, returning)))
        .collect();
    for (home, returning) in returning {
        if let Some(threshold) = threshold(game, home) {
            run_return(rules, game, owner, home, returning, threshold);
        }
    }
}

fn run_return(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    home: PlotId,
    returning: ReturningScout,
    threshold: i32,
) {
    if let Some(target) = advance_return(rules, game, owner, home, returning) {
        game.systems
            .npc
            .units
            .get_mut(&returning.unit)
            .unwrap()
            .role = Role::Scout { report: None };
        if try_start_raid(rules, game, home, target, threshold) {
            camps::advance_stock_operation(rules, game, home);
        } else {
            game.world
                .camps
                .get_mut(&home)
                .unwrap()
                .scouting
                .reported_cities
                .push(target);
        }
    }
}

/// Returns true when a report has been handled and can be removed from the stack.
fn try_start_raid(
    rules: &Ruleset,
    game: &mut Game,
    home: PlotId,
    report: CityComponent,
    threshold: i32,
) -> bool {
    let camp = &game.world.camps[&home];
    if !matches!(camp.phase, CampPhase::Scouting)
        || camp.stock_operations.active.is_some()
        || camp.scouting.boldness < threshold
    {
        return false;
    }
    if let Some(target) = report.resolve(game) {
        camps::start_reported_raid(rules, game, home, target, report);
    }
    true
}

fn advance_return(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    home: PlotId,
    returning: ReturningScout,
) -> Option<CityComponent> {
    report_for(game, home, returning.unit)?;
    let unit = game.units.get(returning.unit).filter(|unit| unit.hp > 0)?;
    if unit.hp <= 75
        && captive_safety::influence(rules, game, owner)
            .get(&unit.plot)
            .is_some_and(|&threat| threat > 0)
    {
        return None;
    }
    let can_land_on_ring = |plot| {
        game.board.distance(plot, home) == Some(1)
            && (plot == unit.plot || !friendly_occupant(game, owner, plot))
    };
    let landings = captive_safety::one_turn_landings(rules, game, returning.unit, unit, &[]);
    let mut reaches_exact = false;
    let mut complete = false;
    for (plot, remaining) in landings {
        if returning.selected && can_land_on_ring(plot)
            || !returning.selected && plot == home && !remaining.is_empty()
        {
            complete = true;
            break;
        }
        reaches_exact |= plot == home && plot != unit.plot;
    }
    if complete {
        let scouting = &mut game.world.camps.get_mut(&home).unwrap().scouting;
        scouting.returning = None;
        scouting.return_tree_ended = true;
        return Some(returning.city);
    }
    if !returning.selected {
        let selected = reaches_exact || has_return_route(rules, game, returning.unit, unit, home);
        let scouting = &mut game.world.camps.get_mut(&home).unwrap().scouting;
        scouting.returning = selected.then_some(ReturningScout {
            selected: true,
            ..returning
        });
        scouting.return_tree_ended = !selected;
        if !selected {
            game.systems
                .npc
                .units
                .get_mut(&returning.unit)
                .unwrap()
                .role = Role::Scout { report: None };
        }
    }
    None
}

fn friendly_occupant(game: &Game, owner: PlayerId, plot: PlotId) -> bool {
    game.players
        .get(owner)
        .into_iter()
        .flat_map(|player| player.units.iter())
        .any(|&id| {
            game.units
                .get(id)
                .is_some_and(|unit| unit.hp > 0 && unit.plot == plot)
        })
}

fn has_return_route(
    rules: &Ruleset,
    game: &Game,
    scout: UnitId,
    unit: &Unit,
    home: PlotId,
) -> bool {
    // The initial move test has the exact land outpost as its destination.
    if unit.plot == home
        || rules
            .units
            .get_kind(&unit.kind)
            .is_none_or(|def| def.domain != Domain::Land)
    {
        return false;
    }
    let player = game.players.get(unit.owner).unwrap();
    let facts = Facts {
        game,
        actor: unit.owner,
        player,
    };
    let has_route = |destination| {
        crate::unit_orders::plan_move_to_route(rules, facts, true, scout, destination, false)
            .is_some()
    };
    if has_route(home) {
        return true;
    }
    let layer = crate::query::OccupancyLayer::for_unit(rules, &unit.kind, false);
    let guards: Vec<_> = player
        .units
        .iter()
        .copied()
        .filter(|&id| {
            game.units.get(id).is_some_and(|guard| {
                guard.hp > 0
                    && guard.plot == home
                    && crate::query::OccupancyLayer::for_unit(rules, &guard.kind, guard.embarked)
                        == layer
            })
        })
        .collect();
    // The formation planner permits a same-class friendly stack at the
    // destination from the second path turn. The one-turn search can isolate
    // first-turn collisions. A route to an approach with a legal final step
    // represents the later arrival without removing the actual guardian.
    if guards.is_empty()
        || captive_safety::one_turn_landings(rules, game, scout, unit, &guards)
            .any(|(plot, _)| plot == home)
    {
        return false;
    }
    let mut projected = unit.clone();
    projected.reset_movement(crate::readiness::movement_allowance(rules, game, scout));
    game.board.neighbors(home).into_iter().any(|plot| {
        if plot != unit.plot && !has_route(plot) {
            return false;
        }
        projected.plot = plot;
        projected.embarked = game.board.get(plot).is_some_and(crate::query::is_water)
            && !crate::bridges::stock_deck(rules, game, plot);
        crate::query::movement::quote_homeland_step(rules, game, scout, &projected, home, &guards)
            .is_some_and(|(_, landing)| landing.can_stop())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DistrictKind;
    use crate::{
        MovementPoints, air,
        engine::{AttackMode, AttackTarget, Command, Simulator},
        hex::Board,
        model::{City, District, Improvement, Player, Plot, Terrain, Unit},
        npc::{Camp, CampTribeName},
        setup::{DifficultySettings, GameConfig, new_game},
        systems::SystemCommand,
        tactics,
    };
    use std::{collections::BTreeSet, sync::Arc};

    const CAMP: PlotId = PlotId(65);

    fn fixture(kind: CampKind, variant: CampTribeNameVariant) -> (Ruleset, Game, PlayerId) {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(15, 15, false, Plot::default());
        game.systems.geography = Default::default();
        game.systems.environment = Default::default();
        game.systems.culture.people_effects.starting_plots.clear();
        game.units = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.visible.clear();
            player.discovered.clear();
            player.known_plots.clear();
            player.known_cliff_edges.clear();
        }
        game.turn = 4;
        let owner = game.players.insert(Player {
            kind: PlayerKind::Barbarian,
            alive: true,
            ..Player::default()
        });
        game.world.camps.insert(
            CAMP,
            Camp {
                kind,
                next_spawn_turn: 19,
                ..Camp::default()
            },
        );
        game.systems.npc.camp_history.push(CAMP);
        game.systems
            .npc
            .camp_tribe_names
            .insert(0, CampTribeName { kind, variant });
        (rules, game, owner)
    }

    fn add_unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
        let id = game.units.insert(Unit {
            owner,
            kind: kind.into(),
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(3),
            attacks_remaining: 1,
            ..Unit::default()
        });
        game.players.get_mut(owner).unwrap().units.push(id);
        id
    }

    fn scout(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
        let id = add_unit(game, owner, kind, plot);
        game.systems.npc.units.insert(
            id,
            CampUnit {
                home: CAMP,
                role: Role::Scout { report: None },
            },
        );
        id
    }

    fn city(game: &mut Game, owner: PlayerId, center: PlotId, farm: PlotId) -> RaidTarget {
        let city = game.cities.insert(City {
            owner,
            plot: center,
            territory: BTreeSet::from([center, farm]),
            ..City::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(city);
        for plot in [center, farm] {
            game.board.get_mut(plot).unwrap().owner = Some(owner);
        }
        game.board.get_mut(farm).unwrap().improvement = Some(Improvement {
            kind: "farm".into(),
            pillaged: false,
        });
        RaidTarget { city, plot: center }
    }

    fn queued_targets(game: &Game) -> Vec<RaidTarget> {
        game.world.camps[&CAMP]
            .scouting
            .reported_cities
            .iter()
            .filter_map(|report| report.resolve(game))
            .collect()
    }

    fn activate(rules: &Ruleset, game: &mut Game, owner: PlayerId, home: PlotId) {
        activate_upkeep(rules, game, home);
        game.systems.npc.scout_activation_pending = Some(owner);
        finish_scout_activation(rules, game);
    }

    #[test]
    fn unit_combat_uses_the_first_casualty_and_the_outpost_role() {
        let scout_role = Role::Scout { report: None };
        for (barbarian_attacks, major_hp, barbarian_hp, role, expected) in [
            (false, 100, 100, scout_role, 0),
            (false, 100, 1, scout_role, -5),
            (false, 100, 1, Role::Guardian, -10),
            (false, 1, 100, Role::Guardian, 15),
            (false, 1, 1, scout_role, -5),
            (true, 1, 1, scout_role, 15),
        ] {
            let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
            let major = add_unit(&mut game, PlayerId(0), "warrior", PlotId(72));
            let barbarian = add_unit(&mut game, owner, "warrior", PlotId(73));
            let (actor, attacker, defender) = if barbarian_attacks {
                (owner, barbarian, major)
            } else {
                (PlayerId(0), major, barbarian)
            };
            game.active_player = actor;
            game.units.get_mut(major).unwrap().hp = major_hp;
            game.units.get_mut(barbarian).unwrap().hp = barbarian_hp;
            game.systems
                .npc
                .units
                .insert(barbarian, CampUnit { home: CAMP, role });
            crate::visibility::refresh_visibility(&rules, &mut game);
            game.systems.district_pricing = Default::default();
            let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
            sim.decision_session()
                .execute(
                    actor,
                    Command::Attack {
                        attacker,
                        target: AttackTarget::Unit(defender),
                        mode: AttackMode::Melee,
                    },
                )
                .unwrap();
            if major_hp == 1 && barbarian_hp == 1 {
                // In both attack directions, the roll leaves the attacker at 1 HP.
                assert_eq!(sim.game.units.get(attacker).unwrap().hp, 1);
                assert!(!sim.game.units.contains(defender));
            } else {
                assert_eq!(sim.game.units.contains(major), major_hp > 1);
                assert_eq!(sim.game.units.contains(barbarian), barbarian_hp > 1);
            }
            assert_eq!(sim.game.world.camps[&CAMP].scouting.boldness, expected);
            if expected < 0 {
                let saved = sim.snapshot_json().unwrap();
                let mut restored =
                    Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
                assert_eq!(restored.game.world.camps[&CAMP].scouting.boldness, expected);
                activate_upkeep(&restored.rules, &mut restored.game, CAMP);
                assert_eq!(
                    restored.game.world.camps[&CAMP].scouting.boldness,
                    expected + 2
                );
            }
        }
    }

    #[test]
    fn the_attacking_tribe_processes_combat_between_two_barbarians() {
        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        let attacker = add_unit(&mut game, owner, "warrior", PlotId(72));
        let defender = scout(&mut game, owner, "scout", PlotId(73));
        game.units.get_mut(defender).unwrap().hp = 0;

        on_unit_combat(&rules, &mut game, attacker, defender);
        assert_eq!(game.world.camps[&CAMP].scouting.boldness, 0);

        let other_home = PlotId(69);
        game.world.camps.insert(other_home, Camp::default());
        game.systems.npc.units.insert(
            attacker,
            CampUnit {
                home: other_home,
                role: Role::Guardian,
            },
        );
        on_unit_combat(&rules, &mut game, attacker, defender);
        assert_eq!(game.world.camps[&other_home].scouting.boldness, 0);

        game.systems.npc.camp_history.push(other_home);
        game.systems.npc.camp_tribe_names.insert(
            1,
            CampTribeName {
                kind: CampKind::Land,
                variant: CampTribeNameVariant::Two,
            },
        );
        on_unit_combat(&rules, &mut game, attacker, defender);
        assert_eq!(game.world.camps[&CAMP].scouting.boldness, 0);
        assert_eq!(game.world.camps[&other_home].scouting.boldness, -5);
    }

    #[test]
    fn outpost_losses_decrement_the_signed_military_count_except_scouts_and_support() {
        let (mut rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        game.units.bind_types(&rules);
        rules
            .units
            .insert("authored_ram".into(), rules.units["battering_ram"].clone());
        let attacker = add_unit(&mut game, PlayerId(0), "warrior", PlotId(72));
        for (kind, role, count, boldness) in [
            ("spearman", Role::Guardian, -1, -10),
            ("scout", Role::Scout { report: None }, -1, -15),
            ("battering_ram", Role::Raider { target: None }, -1, -25),
            ("ranger", Role::Raider { target: None }, -1, -30),
            ("warrior", Role::Raider { target: None }, -2, -40),
            ("authored_ram", Role::Raider { target: None }, -2, -50),
            ("unknown_unit", Role::Raider { target: None }, -3, -60),
        ] {
            let casualty = add_unit(&mut game, owner, kind, PlotId(73));
            game.units.get_mut(casualty).unwrap().hp = 0;
            game.systems
                .npc
                .units
                .insert(casualty, CampUnit { home: CAMP, role });
            on_unit_combat(&rules, &mut game, attacker, casualty);
            let camp = &game.world.camps[&CAMP];
            assert_eq!(camp.scouting.boldness, boldness, "{kind}");
            assert_eq!(
                camp.stock_reinforcements.as_ref().unwrap().military_count,
                count,
                "{kind}",
            );
        }
    }

    fn operation(game: &Game) -> &crate::npc::StockOperation {
        game.world.camps[&CAMP]
            .stock_operations
            .active
            .as_ref()
            .unwrap()
    }

    fn operation_mut(game: &mut Game) -> &mut crate::npc::StockOperation {
        game.world
            .camps
            .get_mut(&CAMP)
            .unwrap()
            .stock_operations
            .active
            .as_mut()
            .unwrap()
    }

    fn plot_at_distance(game: &Game, center: PlotId, distance: u32) -> PlotId {
        (0..game.board.plots.len())
            .map(|index| PlotId(index as u32))
            .find(|&plot| game.board.distance(plot, center) == Some(distance))
            .unwrap()
    }

    fn recruit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
        let unit = add_unit(game, owner, kind, plot);
        game.systems.npc.units.insert(
            unit,
            CampUnit {
                home: CAMP,
                role: Role::Raider { target: None },
            },
        );
        unit
    }

    fn start_active_raid(
        rules: &Ruleset,
        game: &mut Game,
        owner: PlayerId,
        stage: crate::npc::StockOperationStage,
    ) -> CityComponent {
        let center = PlotId(145);
        let target = city(game, PlayerId(0), center, PlotId(144));
        game.board.get_mut(center).unwrap().city = Some(target.city);
        game.players
            .get_mut(owner)
            .unwrap()
            .discovered
            .insert(center);
        let report = CityComponent::for_target(game, target).unwrap();
        camps::start_reported_raid(rules, game, CAMP, target, report);
        operation_mut(game).stage = stage;
        game.world.camps.get_mut(&CAMP).unwrap().phase = CampPhase::Scouting;
        report
    }

    fn assign_raid_member(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
        let id = recruit(game, owner, kind, plot);
        let target = operation(game).target;
        let mission = game.systems.npc.units.get_mut(&id).unwrap();
        let original = std::mem::replace(
            &mut mission.role,
            Role::Raider {
                target: Some(target),
            },
        );
        operation_mut(game).members.insert(id, original);
        id
    }

    #[test]
    fn stock_raid_notices_the_city_only_after_a_physical_return() {
        use crate::npc::StockOperationStage::*;
        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        let center = PlotId(145);
        let target = city(&mut game, PlayerId(0), center, PlotId(144));
        let report = CityComponent::for_target(&game, target).unwrap();
        let pillager = recruit(&mut game, owner, "spearman", PlotId(142));
        let outsider = add_unit(&mut game, owner, "spearman", PlotId(144));
        let improvement = |game: &mut Game, plot: PlotId| {
            let tile = game.board.get_mut(plot).unwrap();
            tile.owner = Some(PlayerId(0));
            tile.improvement = Some(Improvement {
                kind: "farm".into(),
                pillaged: false,
            });
        };
        let pillage = |game: &mut Game, unit: UnitId, target| {
            game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(4);
            assert_eq!(
                tactics::apply(
                    &rules,
                    game,
                    owner,
                    tactics::Command::Pillage { unit, target }
                ),
                ["tactical action completed"],
            );
        };
        let raid_score = |game: &Game| game.world.camps[&CAMP].stock_operations.raid_pillage_score;

        use tactics::PillageTarget;
        improvement(&mut game, PlotId(142));
        pillage(&mut game, outsider, PillageTarget::Improvement);
        assert_eq!(raid_score(&game), 0);
        pillage(&mut game, pillager, PillageTarget::Improvement);
        assert_eq!(raid_score(&game), 5);

        let raider = recruit(&mut game, owner, "warrior", CAMP);
        recruit(&mut game, owner, "warrior", CAMP);
        recruit(&mut game, owner, "slinger", CAMP);
        camps::start_reported_raid(&rules, &mut game, CAMP, target, report);
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Approaching);
        assert_eq!(raid_score(&game), 0);
        assert!(!operation(&game).members.contains_key(&pillager));
        let farm = PlotId(143);
        improvement(&mut game, farm);
        let tile = game.board.get_mut(farm).unwrap();
        tile.road = crate::RouteTier::Ancient;
        game.units.get_mut(pillager).unwrap().plot = farm;
        pillage(&mut game, pillager, PillageTarget::Route);
        assert_eq!(raid_score(&game), 0);
        pillage(&mut game, pillager, PillageTarget::Improvement);
        assert_eq!(raid_score(&game), 5);

        let near_city = plot_at_distance(&game, center, 2);
        let unit = game.units.get_mut(raider).unwrap();
        unit.plot = near_city;
        unit.movement = MovementPoints::ZERO;
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Harassing { since: game.turn });

        improvement(&mut game, PlotId(144));
        game.units.get_mut(outsider).unwrap().plot = PlotId(141);
        game.units.get_mut(pillager).unwrap().plot = PlotId(144);
        pillage(&mut game, pillager, PillageTarget::Improvement);
        assert_eq!(raid_score(&game), 10);
        assert!(
            game.world.camps[&CAMP]
                .stock_operations
                .attack_targets
                .is_empty()
        );
        // A projected return from two tiles away does not count.
        let outside = plot_at_distance(&game, CAMP, 2);
        for id in operation(&game).members.keys().copied().collect::<Vec<_>>() {
            game.units.get_mut(id).unwrap().plot = outside;
        }
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Returning);
        assert!(
            game.world.camps[&CAMP]
                .stock_operations
                .attack_targets
                .is_empty()
        );

        let near_camp = plot_at_distance(&game, CAMP, 1);
        game.units.get_mut(raider).unwrap().plot = near_camp;
        game.world.camps.get_mut(&CAMP).unwrap().scouting.boldness = 30;
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Ended);
        assert_eq!(
            game.world.camps[&CAMP].stock_operations.attack_targets,
            [report]
        );
        assert_eq!(
            game.systems.npc.units[&raider].role,
            Role::Raider { target: None }
        );

        let saved = serde_json::to_string(&game).unwrap();
        let mut restored: Game = serde_json::from_str(&saved).unwrap();
        crate::npc::validate_state(&restored).unwrap();
        restored.turn += 1;
        activate_upkeep(&rules, &mut restored, CAMP);
        assert_eq!(operation(&restored).kind, StockOperationKind::CityAttack);
        assert_eq!(operation(&restored).target, target);
        assert_eq!(
            operation(&restored).stage,
            Recruiting {
                since: restored.turn
            }
        );
        assert!(
            restored.world.camps[&CAMP]
                .stock_operations
                .attack_targets
                .is_empty()
        );
    }

    #[test]
    fn stock_raid_returns_with_a_strict_majority_connected_across_the_map_seam() {
        use crate::npc::StockOperationStage::{Ended, Returning};
        let (mut rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        game.board = Board::new(30, 15, true, Plot::default());
        let report = start_active_raid(&rules, &mut game, owner, Returning);

        let arrival = assign_raid_member(&mut game, owner, "warrior", PlotId(64));
        for plot in [PlotId(64), PlotId(61)] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        let unit = game.units.get_mut(arrival).unwrap();
        unit.embarked = true;
        unit.movement = MovementPoints::ZERO;
        assign_raid_member(&mut game, owner, "galley", PlotId(61));
        let third = assign_raid_member(&mut game, owner, "warrior", PlotId(77));
        assign_raid_member(&mut game, owner, "warrior", PlotId(78));

        let mut paradrop = rules.units["warrior"].clone();
        paradrop.can_paradrop = true;
        rules.units.insert("authored_paradrop".into(), paradrop);
        for plot in [PlotId(76), PlotId(79)] {
            assign_raid_member(&mut game, owner, "authored_paradrop", plot);
        }

        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Returning, "two out of four");

        let across_seam = PlotId(87);
        assert_eq!(game.board.distance(CAMP, across_seam), Some(8));
        assert_eq!(game.board.distance(PlotId(61), across_seam), Some(4));
        game.units.get_mut(third).unwrap().plot = across_seam;
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Ended, "three out of four");
        assert_eq!(
            game.world.camps[&CAMP].stock_operations.attack_targets,
            [report]
        );
    }

    #[test]
    fn stock_raid_keeps_pending_return_members_across_save_and_team_refresh() {
        use crate::npc::StockOperationStage::{Ended, Returning};
        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        start_active_raid(&rules, &mut game, owner, Returning);
        assign_raid_member(&mut game, owner, "warrior", PlotId(64));
        assign_raid_member(&mut game, owner, "warrior", PlotId(73));
        let pending = assign_raid_member(&mut game, owner, "warrior", PlotId(74));
        operation_mut(&mut game).new_members.push(pending);
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).return_pending, [pending]);

        let saved = serde_json::to_string(&game).unwrap();
        let mut restored: Game = serde_json::from_str(&saved).unwrap();
        crate::npc::validate_state(&restored).unwrap();
        restored.turn += 1;
        activate_upkeep(&rules, &mut restored, CAMP);
        assert!(operation(&restored).new_members.is_empty());
        assert_eq!(operation(&restored).return_pending, [pending]);

        restored.units.get_mut(pending).unwrap().plot = PlotId(66);
        camps::advance_stock_operation(&rules, &mut restored, CAMP);
        assert_eq!(operation(&restored).stage, Returning);
        assert!(operation(&restored).return_pending.is_empty());

        restored.turn += 1;
        activate_upkeep(&rules, &mut restored, CAMP);
        camps::advance_stock_operation(&rules, &mut restored, CAMP);
        assert_eq!(operation(&restored).stage, Ended);
    }

    #[test]
    fn stock_raid_promotes_the_first_assigned_of_equally_close_pending_members() {
        use crate::npc::StockOperationStage::Returning;
        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        start_active_raid(&rules, &mut game, owner, Returning);
        let other = assign_raid_member(&mut game, owner, "warrior", PlotId(60));
        let first = assign_raid_member(&mut game, owner, "warrior", PlotId(70));
        assert_eq!(game.board.distance(CAMP, PlotId(60)), Some(5));
        assert_eq!(game.board.distance(CAMP, PlotId(70)), Some(5));
        operation_mut(&mut game).new_members = vec![first, other];

        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Returning);
        assert_eq!(operation(&game).return_pending, [other]);
    }

    #[test]
    fn stock_raid_promotes_all_pending_arrivals_when_no_regular_member_has_arrived() {
        use crate::npc::StockOperationStage::{Ended, Returning};
        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        start_active_raid(&rules, &mut game, owner, Returning);
        assign_raid_member(&mut game, owner, "warrior", PlotId(72));
        assign_raid_member(&mut game, owner, "warrior", PlotId(73));
        for plot in [PlotId(64), PlotId(66), PlotId(50)] {
            let id = assign_raid_member(&mut game, owner, "warrior", plot);
            assert_eq!(game.board.distance(CAMP, plot), Some(1));
            operation_mut(&mut game).new_members.push(id);
        }

        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Ended);
    }

    #[test]
    fn stock_raid_casualties_end_harassment_below_the_required_score() {
        use crate::npc::StockOperationStage::{Ended, Harassing, Returning};
        for (score, expected) in [(5, Ended), (10, Returning)] {
            let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
            let since = game.turn;
            start_active_raid(&rules, &mut game, owner, Harassing { since });
            let raider = assign_raid_member(&mut game, owner, "warrior", CAMP);
            game.units.get_mut(raider).unwrap().hp = 0;
            game.world
                .camps
                .get_mut(&CAMP)
                .unwrap()
                .stock_operations
                .raid_pillage_score = score;

            camps::advance_stock_operation(&rules, &mut game, CAMP);
            assert_eq!(operation(&game).stage, expected);
            assert!(
                game.world.camps[&CAMP]
                    .stock_operations
                    .attack_targets
                    .is_empty()
            );
            if expected == Returning {
                game.turn += 100;
                activate_upkeep(&rules, &mut game, CAMP);
                camps::advance_stock_operation(&rules, &mut game, CAMP);
                assert_eq!(operation(&game).stage, Returning);
                assert!(
                    game.world.camps[&CAMP]
                        .stock_operations
                        .attack_targets
                        .is_empty()
                );
            }
        }
    }

    #[test]
    fn stock_raid_harassment_timer_requires_the_raw_and_speed_adjusted_limits() {
        use crate::npc::StockOperationStage::{Harassing, Returning};
        for (speed, timeout) in [(50, 11), (67, 11), (100, 11), (150, 15), (300, 30)] {
            let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
            game.systems.environment.speed_percent = speed;
            let since = game.turn;
            start_active_raid(&rules, &mut game, owner, Harassing { since });
            assign_raid_member(&mut game, owner, "warrior", PlotId(73));

            game.turn = since + timeout - 1;
            camps::advance_stock_operation(&rules, &mut game, CAMP);
            assert_eq!(operation(&game).stage, Harassing { since }, "{speed}");
            game.turn += 1;
            camps::advance_stock_operation(&rules, &mut game, CAMP);
            assert_eq!(operation(&game).stage, Returning, "{speed}");
        }
    }

    fn install_city_district(
        game: &mut Game,
        target: RaidTarget,
        plot: PlotId,
        kind: DistrictKind,
    ) {
        let city = game.cities.get_mut(target.city).unwrap();
        let district = game.districts.insert(District {
            kind,
            plot,
            city: target.city,
            ..District::default()
        });
        city.districts.push(district);
        let tile = game.board.get_mut(plot).unwrap();
        tile.district = Some(district);
        tile.improvement = None;
    }

    fn stock_raid_after_city_loss(captured: bool) -> (Simulator, UnitId, CityComponent) {
        use crate::npc::StockOperationStage::Harassing;

        let (rules, mut game, barbarian) = fixture(CampKind::Land, CampTribeNameVariant::One);
        let victim = PlayerId(0);
        let third_party = PlayerId(1);
        game.world.difficulty = Some(DifficultySettings {
            level: GameDifficulty::Immortal,
            human_player: victim,
        });
        game.systems.environment.speed_percent = 300;
        game.systems.district_pricing = Default::default();

        let center = PlotId(145);
        let campus = PlotId(144);
        let target = city(&mut game, victim, center, campus);
        let remaining = city(&mut game, victim, PlotId(31), PlotId(32));
        for city in [target, remaining] {
            let state = game.cities.get_mut(city.city).unwrap();
            state.founder = victim;
            state.population = 1;
            state.hp = 200;
            state.loyalty = 100;
            game.board.get_mut(city.plot).unwrap().city = Some(city.city);
            install_city_district(&mut game, city, city.plot, DistrictKind::CityCenter);
        }
        install_city_district(&mut game, target, campus, DistrictKind::Campus);

        let component = CityComponent::for_target(&game, target).unwrap();
        camps::start_reported_raid(&rules, &mut game, CAMP, target, component);
        operation_mut(&mut game).stage = Harassing { since: game.turn };
        game.world.camps.get_mut(&CAMP).unwrap().phase = CampPhase::Scouting;
        let raider = assign_raid_member(&mut game, barbarian, "warrior", PlotId(142));
        crate::visibility::refresh_visibility(&rules, &mut game);
        let observer = game.players.get(barbarian).unwrap();
        assert!(observer.visible.contains(&campus));
        assert!(!observer.discovered.contains(&center));

        let raid_position = PlotId(148);
        assert_eq!(game.board.distance(raid_position, center), Some(3));
        assert!(game.board.distance(raid_position, CAMP).unwrap() > 1);
        game.units.get_mut(raider).unwrap().plot = raid_position;
        crate::visibility::refresh_visibility(&rules, &mut game);

        if captured {
            crate::lifecycle::CityTransfer::prepare(&rules, &game, target.city, third_party)
                .unwrap()
                .apply_military_capture(&rules, &mut game, 1, &mut Vec::new());
            let replacement = game.cities.get(target.city).unwrap();
            assert_eq!(replacement.owner, third_party);
            assert!(
                replacement
                    .districts
                    .iter()
                    .any(|&district| { game.districts.get(district).unwrap().plot == campus })
            );
        } else {
            let raze = crate::lifecycle::prepare_city_raze(&game, target.city).unwrap();
            crate::lifecycle::apply_city_raze(&rules, &mut game, raze);
            assert!(game.board.get(center).unwrap().city.is_none());
        }
        crate::visibility::refresh_visibility(&rules, &mut game);
        let observer = game.players.get(barbarian).unwrap();
        assert!(observer.discovered.contains(&campus));
        assert!(!observer.visible.contains(&campus));
        assert!(!observer.discovered.contains(&center));
        assert!(game.players.get(victim).unwrap().alive);
        assert!(component.resolve(&game).is_none());
        assert_eq!(operation(&game).target, target);

        let simulator = Simulator::new(Arc::new(rules), game).unwrap();
        (simulator, raider, component)
    }

    #[test]
    fn stock_raid_returns_early_after_raze_but_not_after_a_fogged_capture() {
        use crate::npc::StockOperationStage::{Harassing, Returning};

        for (captured, timeout) in [(false, 11), (true, 30)] {
            let (mut sim, _, _) = stock_raid_after_city_loss(captured);
            let target = operation(&sim.game).target;
            let since = sim.game.turn;
            for elapsed in [0, timeout - 1, timeout] {
                sim.game.turn = since + elapsed;
                camps::on_round(&sim.rules, &mut sim.game);
                let expected = if elapsed == timeout {
                    Returning
                } else {
                    Harassing { since }
                };
                assert_eq!(operation(&sim.game).stage, expected, "elapsed {elapsed}");
                assert_eq!(operation(&sim.game).target, target);
                assert_eq!(
                    sim.game.world.camps[&CAMP]
                        .stock_operations
                        .raid_pillage_score,
                    0
                );
            }
        }
    }

    #[test]
    fn stock_raid_requires_an_ordinary_nearby_member_to_return_early() {
        use crate::npc::StockOperationStage::{Harassing, Returning};

        let (mut sim, raider, _) = stock_raid_after_city_loss(false);
        let since = sim.game.turn;
        sim.game.turn += 11;
        let position = sim.game.units.get(raider).unwrap().plot;
        let target = operation(&sim.game).target.plot;
        sim.game.units.get_mut(raider).unwrap().plot = plot_at_distance(&sim.game, target, 4);
        camps::advance_stock_operation(&sim.rules, &mut sim.game, CAMP);
        assert_eq!(operation(&sim.game).stage, Harassing { since });

        sim.game.units.get_mut(raider).unwrap().plot = position;
        operation_mut(&mut sim.game).new_members.push(raider);
        camps::advance_stock_operation(&sim.rules, &mut sim.game, CAMP);
        assert_eq!(operation(&sim.game).stage, Harassing { since });

        camps::on_round(&sim.rules, &mut sim.game);
        assert_eq!(operation(&sim.game).stage, Returning);
    }

    #[test]
    fn stock_raid_load_clears_the_notice_for_an_empty_original_city_slot() {
        use crate::npc::StockOperationStage::{Ended, Returning};

        for (captured, timeout) in [(false, 11), (true, 30)] {
            let (mut live, raider, original) = stock_raid_after_city_loss(captured);
            live.game.turn += timeout;
            camps::on_round(&live.rules, &mut live.game);
            assert_eq!(operation(&live.game).stage, Returning);
            assert!(
                live.game.world.camps[&CAMP]
                    .stock_operations
                    .attack_targets
                    .is_empty()
            );

            let saved = live.snapshot_json().unwrap();
            let mut restored = Simulator::from_snapshot_json(live.rules.clone(), &saved).unwrap();
            for sim in [&mut live, &mut restored] {
                assert_eq!(operation(&sim.game).stage, Returning);
                sim.game.units.get_mut(raider).unwrap().plot = CAMP;
                sim.game.turn += 1;
                camps::on_round(&sim.rules, &mut sim.game);
                assert_eq!(operation(&sim.game).stage, Ended);
                assert!(sim.game.world.camps[&CAMP].scouting.boldness < CITY_ATTACK_BOLDNESS);
            }
            assert_eq!(
                live.game.world.camps[&CAMP].stock_operations.attack_targets,
                [original]
            );
            assert!(
                restored.game.world.camps[&CAMP]
                    .stock_operations
                    .attack_targets
                    .is_empty()
            );
        }
    }

    #[test]
    fn stock_raid_approach_projects_only_for_the_nearest_eligible_member() {
        use crate::npc::StockOperationStage::*;
        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        let center = PlotId(145);
        let target = city(&mut game, PlayerId(0), center, PlotId(144));
        let report = CityComponent::for_target(&game, target).unwrap();
        let closer = plot_at_distance(&game, center, 3);
        let farther = plot_at_distance(&game, center, 4);
        let ranged = recruit(&mut game, owner, "slinger", CAMP);
        let nearest = recruit(&mut game, owner, "warrior", closer);
        let other = recruit(&mut game, owner, "warrior", farther);
        game.units.get_mut(nearest).unwrap().movement = MovementPoints::ZERO;
        game.units.get_mut(other).unwrap().movement = MovementPoints::from_whole(4);
        camps::start_reported_raid(&rules, &mut game, CAMP, target, report);
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Approaching);
        assert_eq!(operation(&game).new_members, [nearest, other, ranged]);

        game.units.get_mut(nearest).unwrap().movement = MovementPoints::from_whole(3);
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Harassing { since: game.turn });
        assert_eq!(game.units.get(nearest).unwrap().plot, closer);
    }

    #[test]
    fn stock_city_attack_prioritizes_one_lifo_head_over_pending_raids() {
        let (rules, mut game, _) = fixture(CampKind::Land, CampTribeNameVariant::One);
        let first = city(&mut game, PlayerId(0), PlotId(145), PlotId(144));
        let second = city(&mut game, PlayerId(1), PlotId(112), PlotId(113));
        let first = CityComponent::for_target(&game, first).unwrap();
        let second = CityComponent::for_target(&game, second).unwrap();
        let camp = game.world.camps.get_mut(&CAMP).unwrap();
        camp.scouting.boldness = 20;
        camp.scouting.reported_cities.push(first);
        camp.stock_operations.attack_targets.extend([first, second]);

        activate_upkeep(&rules, &mut game, CAMP);
        let camp = &game.world.camps[&CAMP];
        assert!(camp.stock_operations.active.is_none());
        assert_eq!(camp.scouting.reported_cities, [first]);
        assert_eq!(camp.stock_operations.attack_targets, [first, second]);

        game.players.get_mut(PlayerId(1)).unwrap().alive = false;
        game.world.camps.get_mut(&CAMP).unwrap().scouting.boldness = 23;
        activate_upkeep(&rules, &mut game, CAMP);
        let camp = &game.world.camps[&CAMP];
        assert!(camp.stock_operations.active.is_none());
        assert_eq!(camp.stock_operations.attack_targets, [first]);
        assert_eq!(camp.scouting.reported_cities, [first]);

        activate_upkeep(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).kind, StockOperationKind::CityAttack);
        assert_eq!(operation(&game).city, first);
        assert_eq!(game.world.camps[&CAMP].scouting.reported_cities, [first]);
        assert!(!try_start_raid(
            &rules,
            &mut game,
            CAMP,
            first,
            ORDINARY_RAID_BOLDNESS
        ));
    }

    #[test]
    fn stock_city_attack_recruits_siege_and_support_then_keeps_attacking_fogged_center() {
        use crate::npc::{OutpostRecruit::*, StockOperationStage::*};
        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        game.world.difficulty = Some(DifficultySettings {
            level: GameDifficulty::Prince,
            human_player: PlayerId(0),
        });
        let center = PlotId(145);
        let target = city(&mut game, PlayerId(0), center, PlotId(144));
        game.board.get_mut(center).unwrap().city = Some(target.city);
        let report = CityComponent::for_target(&game, target).unwrap();
        game.players
            .get_mut(owner)
            .unwrap()
            .technologies
            .extend(["engineering".into(), "masonry".into()]);
        let outside = plot_at_distance(&game, CAMP, 3);
        let rallying = recruit(&mut game, owner, "warrior", outside);
        let near_city = plot_at_distance(&game, center, 2);
        let front = recruit(&mut game, owner, "warrior", near_city);
        let before_rally = plot_at_distance(&game, CAMP, 3);
        recruit(&mut game, owner, "warrior", before_rally);
        recruit(&mut game, owner, "slinger", before_rally);
        recruit(&mut game, owner, "slinger", before_rally);
        camps::start_stock_operation(
            &mut game,
            CAMP,
            target,
            report,
            StockOperationKind::CityAttack,
        );
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(
            game.world.camps[&CAMP]
                .stock_reinforcements
                .as_ref()
                .unwrap()
                .requested_recruits,
            [Siege, Support],
        );

        recruit(&mut game, owner, "catapult", before_rally);
        recruit(&mut game, owner, "battering_ram", before_rally);
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Rallying);

        let near_camp = plot_at_distance(&game, CAMP, 2);
        let unit = game.units.get_mut(rallying).unwrap();
        unit.plot = near_camp;
        unit.movement = MovementPoints::ZERO;
        game.units.get_mut(front).unwrap().movement = MovementPoints::ZERO;
        let barbarian = game.players.get_mut(owner).unwrap();
        assert!(!barbarian.visible.contains(&center));
        barbarian.discovered.insert(center);
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Attacking);

        game.turn += 100;
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Attacking);
        let replacement = city(&mut game, PlayerId(1), center, PlotId(144));
        game.board.get_mut(center).unwrap().city = Some(replacement.city);
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Attacking);
        game.board.get_mut(center).unwrap().city = None;
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(operation(&game).stage, Ended);
    }

    #[test]
    fn drafted_naval_scout_retains_its_combat_loss_classification() {
        let (rules, mut game, owner) = fixture(CampKind::Naval, CampTribeNameVariant::One);
        let enemy = PlayerId(0);
        game.world.difficulty = Some(DifficultySettings {
            level: GameDifficulty::Settler,
            human_player: enemy,
        });
        let target = city(&mut game, enemy, PlotId(90), PlotId(91));
        let berth = PlotId(73);
        game.board.get_mut(berth).unwrap().terrain = Terrain::Coast;
        let scout = scout(&mut game, owner, "galley", berth);
        let report = CityComponent::for_target(&game, target).unwrap();
        camps::start_reported_raid(&rules, &mut game, CAMP, target, report);
        camps::advance_stock_operation(&rules, &mut game, CAMP);
        assert_eq!(
            game.systems.npc.units[&scout].role,
            Role::Raider {
                target: Some(target)
            }
        );

        let attacker = add_unit(&mut game, enemy, "archer", PlotId(72));
        game.units.get_mut(scout).unwrap().hp = 0;
        on_unit_combat(&rules, &mut game, attacker, scout);
        let camp = &game.world.camps[&CAMP];
        assert_eq!(camp.scouting.boldness, -5);
        assert_eq!(
            camp.stock_reinforcements.as_ref().unwrap().military_count,
            0
        );

        game.units.remove(scout).unwrap();
        super::super::reconcile(&mut game);
        assert!(
            game.world.camps[&CAMP]
                .stock_reinforcements
                .as_ref()
                .unwrap()
                .recruited_scouts
                .is_empty()
        );
    }

    #[test]
    fn fortified_site_bombardment_does_not_change_boldness() {
        for city_center in [true, false] {
            let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
            let actor = game.active_player;
            let center = PlotId(90);
            let encampment = PlotId(92);
            let target = city(&mut game, actor, center, encampment);
            let city = game.cities.get_mut(target.city).unwrap();
            city.hp = 200;
            city.population = 1;
            game.board.get_mut(center).unwrap().city = Some(target.city);
            let mut center_district = District {
                kind: DistrictKind::CityCenter,
                plot: center,
                city: target.city,
                ..District::default()
            };
            center_district.buildings.install("ancient_walls".into());
            for district in [
                center_district,
                District {
                    kind: DistrictKind::Encampment,
                    plot: encampment,
                    city: target.city,
                    fortification: Some(Default::default()),
                    ..District::default()
                },
            ] {
                let plot = district.plot;
                let id = game.districts.insert(district);
                game.cities.get_mut(target.city).unwrap().districts.push(id);
                game.board.get_mut(plot).unwrap().district = Some(id);
                game.board.get_mut(plot).unwrap().improvement = None;
            }
            let defender = scout(&mut game, owner, "scout", PlotId(91));
            game.units.get_mut(defender).unwrap().hp = 1;
            crate::visibility::refresh_visibility(&rules, &mut game);
            let command = if city_center {
                tactics::Command::CityRangedAttack {
                    city: target.city,
                    target: defender,
                }
            } else {
                tactics::Command::DistrictRangedAttack {
                    district: game.board.get(encampment).unwrap().district.unwrap(),
                    target: defender,
                }
            };
            let mut sim = Simulator {
                rules: Arc::new(rules),
                game,
            };
            sim.execute(actor, Command::System(SystemCommand::Tactics(command)))
                .unwrap();
            assert!(!sim.game.units.contains(defender));
            assert_eq!(sim.game.world.camps[&CAMP].scouting.boldness, 0);
        }
    }

    #[test]
    fn air_strike_boldness_uses_the_main_target_even_after_interception() {
        for (intercepted, barbarian_target, expected) in
            [(false, true, -5), (true, true, 15), (true, false, 0)]
        {
            let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
            let actor = game.active_player;
            let base = PlotId(72);
            let tile = game.board.get_mut(base).unwrap();
            tile.owner = Some(actor);
            tile.improvement = Some(Improvement {
                kind: "airstrip".into(),
                pillaged: false,
            });
            let attacker = add_unit(&mut game, actor, "bomber", base);
            game.systems.air.aircraft.insert(
                attacker,
                air::Aircraft {
                    base: air::Base::Airstrip(base),
                    patrol: None,
                },
            );
            add_unit(&mut game, actor, "warrior", PlotId(59));
            let target_plot = PlotId(74);
            let target = if barbarian_target {
                scout(&mut game, owner, "tank", target_plot)
            } else {
                let rival = PlayerId(1);
                game.diplomacy.relation_mut(actor, rival).at_war = true;
                add_unit(&mut game, rival, "tank", target_plot)
            };
            // The strike still damages its target when interception destroys the bomber.
            let target_hp = if intercepted { 100 } else { 1 };
            game.units.get_mut(target).unwrap().hp = target_hp;
            if intercepted {
                game.units.get_mut(attacker).unwrap().hp = 1;
                scout(&mut game, owner, "anti_air_gun", PlotId(73));
            }
            crate::visibility::refresh_visibility(&rules, &mut game);
            let mut sim = Simulator {
                rules: Arc::new(rules),
                game,
            };
            sim.execute(
                actor,
                Command::System(SystemCommand::Air(air::Command::Strike {
                    unit: attacker,
                    target: air::Target::Unit(target),
                })),
            )
            .unwrap();
            assert_eq!(sim.game.units.contains(attacker), !intercepted);
            assert_eq!(sim.game.units.contains(target), intercepted);
            if intercepted {
                assert!(sim.game.units.get(target).unwrap().hp < target_hp);
            }
            assert_eq!(sim.game.world.camps[&CAMP].scouting.boldness, expected);
        }
    }

    #[test]
    fn qualifying_sight_uses_plot_city_and_first_report_keeps_control() {
        let (_, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        let scout = scout(&mut game, owner, "scout", PlotId(66));
        let first = city(&mut game, PlayerId(0), PlotId(100), PlotId(99));
        let second = city(&mut game, PlayerId(1), PlotId(82), PlotId(81));

        on_unit_sight(&mut game, scout, owner, first.plot);
        assert_eq!(report_for(&game, CAMP, scout), None);
        assert!(game.systems.npc.scout_sighting_turns.is_empty());

        on_unit_sight(&mut game, scout, owner, PlotId(99));
        on_unit_sight(&mut game, scout, owner, PlotId(81));
        assert_eq!(report_for(&game, CAMP, scout), Some(first));
        assert_ne!(first.city, second.city);
        assert_eq!(game.systems.npc.scout_sighting_turns[&PlayerId(0)], 13);
        assert_eq!(game.systems.npc.scout_sighting_turns[&PlayerId(1)], 13);
    }

    #[test]
    fn the_first_farm_in_stock_unit_sight_order_sets_the_scout_report() {
        use crate::visibility::{refresh_visibility_for_owners, refresh_visibility_with_passage};

        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        let scout = scout(&mut game, owner, "scout", PlotId(79));
        let first = city(&mut game, PlayerId(0), PlotId(126), PlotId(111));
        city(&mut game, PlayerId(1), PlotId(36), PlotId(51));
        crate::visibility::refresh_visibility(&rules, &mut game);
        assert_eq!(report_for(&game, CAMP, scout), None);

        game.units.get_mut(scout).unwrap().plot = PlotId(80);
        let mut full = game.clone();
        refresh_visibility_with_passage(&rules, &mut full, None, &[scout]);
        refresh_visibility_for_owners(&rules, &mut game, None, &BTreeSet::from([owner]), &[scout]);

        for publication in [&game, &full] {
            assert_eq!(report_for(publication, CAMP, scout), Some(first));
            assert!(
                publication
                    .systems
                    .npc
                    .scout_sighting_turns
                    .contains_key(&PlayerId(0))
            );
            assert!(
                publication
                    .systems
                    .npc
                    .scout_sighting_turns
                    .contains_key(&PlayerId(1))
            );
        }
    }

    #[test]
    fn a_city_state_sighting_consumes_cooldown_without_assigning_a_report() {
        let (_, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        let scout = scout(&mut game, owner, "scout", PlotId(66));
        let minor = game.players.insert(Player {
            alive: true,
            kind: PlayerKind::CityState,
            ..Player::default()
        });
        city(&mut game, minor, PlotId(100), PlotId(99));

        on_unit_sight(&mut game, scout, owner, PlotId(99));

        assert_eq!(report_for(&game, CAMP, scout), None);
        assert!(game.world.camps[&CAMP].scouting.returning.is_none());
        assert!(game.systems.npc.scout_sighting_turns.contains_key(&minor));
    }

    #[test]
    fn a_pending_report_resolves_the_victims_recycled_slot() {
        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        let scout = scout(&mut game, owner, "scout", PlotId(66));
        let victim = PlayerId(0);
        let original = city(&mut game, victim, PlotId(100), PlotId(99));
        on_unit_sight(&mut game, scout, owner, PlotId(99));
        activate(&rules, &mut game, owner, CAMP);
        assert_eq!(queued_targets(&game), [original]);

        game.cities.get_mut(original.city).unwrap().owner = PlayerId(1);
        let player = game.players.get_mut(victim).unwrap();
        player.cities.clear();
        player.free_city_slots.push(0);
        assert!(queued_targets(&game).is_empty());
        let replacement = crate::lifecycle::insert_city(
            &mut game,
            City {
                owner: victim,
                plot: PlotId(137),
                territory: BTreeSet::from([PlotId(137)]),
                ..City::default()
            },
        );
        assert_eq!(
            queued_targets(&game),
            [RaidTarget {
                city: replacement,
                plot: PlotId(137)
            }]
        );
    }

    #[test]
    fn a_naval_scout_gains_the_exploration_role_after_placement_sight() {
        let (rules, mut game, owner) = fixture(CampKind::Naval, CampTribeNameVariant::One);
        let berth = PlotId(66);
        game.board.get_mut(berth).unwrap().terrain = Terrain::Coast;
        let scout = scout(&mut game, owner, "galley", berth);
        game.systems
            .npc
            .scout_birth_sight
            .insert(scout, CampKind::Naval);
        let target = city(&mut game, PlayerId(0), PlotId(100), PlotId(99));
        on_unit_sight(&mut game, scout, owner, PlotId(99));
        assert_eq!(report_for(&game, CAMP, scout), None);
        assert!(game.systems.npc.scout_sighting_turns.is_empty());

        activate(&rules, &mut game, owner, CAMP);
        on_unit_sight(&mut game, scout, owner, PlotId(99));
        assert_eq!(report_for(&game, CAMP, scout), Some(target));
        activate(&rules, &mut game, owner, CAMP);
        assert_eq!(report_for(&game, CAMP, scout), None);
        assert!(queued_targets(&game).is_empty());
    }

    #[test]
    fn fresh_returns_queue_until_bold_enough_and_the_latest_report_starts_first() {
        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        let scout = scout(&mut game, owner, "scout", PlotId(66));
        let target = city(&mut game, PlayerId(0), PlotId(100), PlotId(99));
        on_unit_sight(&mut game, scout, owner, PlotId(99));

        activate(&rules, &mut game, owner, CAMP);
        let camp = &game.world.camps[&CAMP];
        assert!(camp.scouting.returning.is_none());
        assert_eq!(queued_targets(&game), [target]);
        assert_eq!(camp.phase, CampPhase::Scouting);

        game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        let latest = city(&mut game, PlayerId(1), PlotId(107), PlotId(108));
        game.turn += 1;
        activate_upkeep(&rules, &mut game, CAMP);
        on_unit_sight(&mut game, scout, owner, PlotId(108));
        game.systems.npc.scout_activation_pending = Some(owner);
        finish_scout_activation(&rules, &mut game);
        for _ in 0..2 {
            game.turn += 1;
            activate(&rules, &mut game, owner, CAMP);
            assert_eq!(game.world.camps[&CAMP].phase, CampPhase::Scouting);
        }
        assert_eq!(queued_targets(&game), [target, latest]);
        game.turn += 1;
        activate(&rules, &mut game, owner, CAMP);
        assert!(
            matches!(game.world.camps[&CAMP].phase, CampPhase::Raiding { target: city, .. } if city == latest)
        );
        assert_eq!(queued_targets(&game), [target]);
    }

    #[test]
    fn an_established_naval_scout_can_report_from_its_occupied_current_tile() {
        let (rules, mut game, owner) = fixture(CampKind::Naval, CampTribeNameVariant::Three);
        let shore = PlotId(66);
        game.board.get_mut(shore).unwrap().terrain = Terrain::Coast;
        let scout = scout(&mut game, owner, "galley", shore);
        let target = city(&mut game, PlayerId(0), PlotId(100), PlotId(99));
        on_unit_sight(&mut game, scout, owner, PlotId(99));
        game.world
            .camps
            .get_mut(&CAMP)
            .unwrap()
            .scouting
            .returning
            .as_mut()
            .unwrap()
            .selected = true;

        activate(&rules, &mut game, owner, CAMP);
        assert_eq!(queued_targets(&game), [target]);
        while game.world.camps[&CAMP].scouting.boldness < 98 {
            activate(&rules, &mut game, owner, CAMP);
        }
        assert_eq!(game.world.camps[&CAMP].phase, CampPhase::Scouting);
        activate(&rules, &mut game, owner, CAMP);
        assert!(
            matches!(game.world.camps[&CAMP].phase, CampPhase::Raiding { target: city, .. } if city == target)
        );
    }

    #[test]
    fn an_established_scout_can_report_with_a_one_turn_landing_on_the_ring() {
        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        let scout = scout(&mut game, owner, "scout", PlotId(67));
        game.units.get_mut(scout).unwrap().movement = MovementPoints::ONE;
        let target = city(&mut game, PlayerId(0), PlotId(100), PlotId(99));
        crate::visibility::refresh_visibility(&rules, &mut game);
        on_unit_sight(&mut game, scout, owner, PlotId(99));

        activate(&rules, &mut game, owner, CAMP);
        assert!(
            game.world.camps[&CAMP]
                .scouting
                .has_selected_returning_scout(scout)
        );
        activate(&rules, &mut game, owner, CAMP);
        assert_eq!(game.units.get(scout).unwrap().plot, PlotId(67));
        assert_eq!(queued_targets(&game), [target]);
    }

    #[test]
    fn an_exhausted_scout_can_select_a_later_route_to_a_guarded_outpost() {
        let (rules, mut game, owner) = fixture(CampKind::Land, CampTribeNameVariant::One);
        add_unit(&mut game, owner, "spearman", CAMP);
        let scout = scout(&mut game, owner, "scout", PlotId(66));
        let target = city(&mut game, PlayerId(0), PlotId(100), PlotId(99));
        on_unit_sight(&mut game, scout, owner, PlotId(99));
        game.units.get_mut(scout).unwrap().movement = MovementPoints::ZERO;

        activate(&rules, &mut game, owner, CAMP);
        assert!(
            game.world.camps[&CAMP]
                .scouting
                .has_selected_returning_scout(scout)
        );
        activate(&rules, &mut game, owner, CAMP);
        assert_eq!(queued_targets(&game), [target]);
    }
}
