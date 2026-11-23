use super::{
    CampKind, CampPhase, CampTribeNameVariant, CampUnit, RaidTarget, Role, barbarian,
    camp_tribe_name, camps::start_reported_raid, captive_safety,
};
use crate::{
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, Player, PlayerKind},
    rules::Ruleset,
    setup::GameDifficulty,
};
use serde::{Deserialize, Serialize};

const BOLDNESS_PER_ACTIVATION: u32 = 2;
const ORDINARY_RAID_BOLDNESS: u32 = 10;
const NAVAL_TRIBE_THREE_RAID_BOLDNESS: u32 = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scouting {
    boldness: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    returning: Option<ReturningScout>,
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ReturningScout {
    unit: UnitId,
    city: CityComponent,
    selected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CityComponent {
    owner: PlayerId,
    slot: u32,
}

impl CityComponent {
    fn resolve(self, game: &Game) -> Option<RaidTarget> {
        let player = game.players.get(self.owner)?;
        if !player.alive || player.kind != PlayerKind::Major {
            return None;
        }
        let (_, city) = occupied_slots(player).find(|&(slot, _)| slot == self.slot)?;
        let state = game.cities.get(city)?;
        (state.owner == self.owner).then_some(RaidTarget {
            city,
            plot: state.plot,
        })
    }

    fn valid(self, game: &Game) -> bool {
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
    if major && scouting.returning.is_none() {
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

fn threshold(game: &Game, home: PlotId) -> Option<u32> {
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
    let scouting = &mut game.world.camps.get_mut(&home).unwrap().scouting;
    scouting.boldness = scouting.boldness.saturating_add(BOLDNESS_PER_ACTIVATION);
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
    threshold: u32,
) {
    if let Some(target) = advance_return(rules, game, owner, home, returning) {
        if !try_start_raid(rules, game, home, target, threshold) {
            game.world
                .camps
                .get_mut(&home)
                .unwrap()
                .scouting
                .reported_cities
                .push(target);
        }
        game.systems
            .npc
            .units
            .get_mut(&returning.unit)
            .unwrap()
            .role = Role::Scout { report: None };
    }
}

/// Returns true when a report has been handled and can be removed from the stack.
fn try_start_raid(
    rules: &Ruleset,
    game: &mut Game,
    home: PlotId,
    report: CityComponent,
    threshold: u32,
) -> bool {
    let camp = &game.world.camps[&home];
    if !matches!(camp.phase, CampPhase::Scouting) || camp.scouting.boldness < threshold {
        return false;
    }
    if let Some(target) = report.resolve(game) {
        start_reported_raid(rules, game, home, target);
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
    let mut landings = captive_safety::one_turn_landings(rules, game, returning.unit, unit);
    let complete = if returning.selected {
        landings.any(|(plot, _)| {
            game.board.distance(plot, home) == Some(1)
                && (plot == unit.plot
                    || !game.units.iter().any(|(_, other)| {
                        other.owner == owner && other.hp > 0 && other.plot == plot
                    }))
        })
    } else {
        landings.any(|(plot, remaining)| plot == home && !remaining.is_empty())
    };
    let scouting = &mut game.world.camps.get_mut(&home).unwrap().scouting;
    if complete {
        scouting.returning = None;
        Some(returning.city)
    } else {
        scouting.returning = Some(ReturningScout {
            selected: true,
            ..returning
        });
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MovementPoints,
        hex::Board,
        model::{City, Improvement, Player, Plot, Terrain, Unit},
        npc::{Camp, CampTribeName},
        setup::{GameConfig, new_game},
    };
    use std::collections::BTreeSet;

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
        game.units = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.visible.clear();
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
        on_unit_sight(&mut game, scout, owner, PlotId(108));
        for _ in 0..3 {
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
        activate(&rules, &mut game, owner, CAMP);
        assert!(game.world.camps[&CAMP].scouting.returning.unwrap().selected);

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
}
