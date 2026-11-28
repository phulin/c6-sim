use crate::{
    MovementPoints,
    action_space::{ActionFamily, Availability},
    content::STOCK_RULESET_ID,
    engine::{AttackTarget, Command},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, PlayerKind, Unit, UnitActivity},
    player_view::PlayerView,
    query,
    rules::{Domain, FormationClass, Ruleset, UnitDef},
    unit_orders::{PlannedRoute, plan_move_to_route},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const THREAT_RADIUS: u32 = 3;
const MIN_ATTACK_RADIUS: u32 = 2;
const GARRISON_ADVANTAGE: i64 = 10;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CityStateDefenses(BTreeMap<CityId, CityDefense>);

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CityDefense {
    owner: PlayerId,
    members: BTreeSet<UnitId>,
}

#[derive(Clone, Copy)]
struct DefenseSite {
    city: CityId,
    owner: PlayerId,
    center: PlotId,
}

impl CityStateDefenses {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn contains_member(&self, unit: UnitId) -> bool {
        self.0
            .values()
            .any(|defense| defense.members.contains(&unit))
    }
}

fn owned_city(game: &Game, city: CityId, owner: PlayerId) -> bool {
    game.cities
        .get(city)
        .is_some_and(|city| city.owner == owner)
        && game.players.get(owner).is_some_and(|player| {
            player.alive && player.kind == PlayerKind::CityState && player.cities.contains(&city)
        })
}

pub(super) fn reconcile(game: &mut Game) {
    let defenses = std::mem::take(&mut game.systems.npc.city_state_defenses.0);
    for (city, mut defense) in defenses {
        if !owned_city(game, city, defense.owner) {
            continue;
        }
        defense.members.retain(|&id| {
            game.units
                .get(id)
                .is_some_and(|unit| unit.owner == defense.owner && unit.hp > 0)
        });
        game.systems.npc.city_state_defenses.0.insert(city, defense);
    }
}

pub(super) fn valid(game: &Game) -> bool {
    if game.ruleset_id != STOCK_RULESET_ID {
        return game.systems.npc.city_state_defenses.is_empty();
    }
    let mut assigned = BTreeSet::new();
    game.systems
        .npc
        .city_state_defenses
        .0
        .iter()
        .all(|(&city, defense)| {
            owned_city(game, city, defense.owner)
                && defense.members.iter().all(|&id| {
                    assigned.insert(id)
                        && game
                            .units
                            .get(id)
                            .is_some_and(|unit| unit.owner == defense.owner && unit.hp > 0)
                })
        })
}

fn inland(game: &Game, center: PlotId) -> bool {
    !game
        .board
        .neighbors(center)
        .into_iter()
        .any(|plot| game.board.get(plot).is_some_and(query::is_water))
}

pub(crate) fn start_from_city_build(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    if rules.id != STOCK_RULESET_ID {
        return;
    }
    let Some(player) = game
        .players
        .get(owner)
        .filter(|player| player.alive && player.kind == PlayerKind::CityState)
    else {
        return;
    };
    for &city in &player.cities {
        if game.systems.npc.city_state_threats.published(city) == Some(true)
            && game
                .cities
                .get(city)
                .is_some_and(|city| city.owner == owner && inland(game, city.plot))
        {
            game.systems
                .npc
                .city_state_defenses
                .0
                .entry(city)
                .or_insert_with(|| CityDefense {
                    owner,
                    members: BTreeSet::new(),
                });
        }
    }
}

pub(crate) fn has_active_operation(game: &Game, owner: PlayerId) -> bool {
    game.systems
        .npc
        .city_state_defenses
        .0
        .values()
        .any(|defense| defense.owner == owner)
}

pub(crate) fn run_behavior(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    mut execute: impl FnMut(&mut Game, Command) -> bool,
) {
    if rules.id != STOCK_RULESET_ID {
        return;
    }
    let cities: Vec<_> = game
        .systems
        .npc
        .city_state_defenses
        .0
        .iter()
        .filter_map(|(&city, defense)| (defense.owner == owner).then_some(city))
        .collect();
    for city in cities {
        if game.systems.npc.city_state_threats.published(city) == Some(false) {
            game.systems.npc.city_state_defenses.0.remove(&city);
            continue;
        }
        let Some(center) = game.cities.get(city).map(|city| city.plot) else {
            continue;
        };
        let site = DefenseSite {
            city,
            owner,
            center,
        };
        let threats = known_wartime_strength(rules, game, owner, center);
        let trained = game
            .systems
            .tactics
            .strongest_melee
            .get(&owner)
            .copied()
            .unwrap_or_default();
        let team = recruit(rules, game, site, threats + i64::from(trained));
        let advantage = team_strength(rules, game, &team) - threats;
        garrison(rules, game, site, &team, advantage, &mut execute);
        attack_nearby(rules, game, &team, &mut execute);
        move_toward_center(rules, game, site, &team, &mut execute);
    }
}

fn known_wartime_strength(rules: &Ruleset, game: &Game, owner: PlayerId, center: PlotId) -> i64 {
    super::opening_combat::targets_sightings(game, owner)
        .into_iter()
        .flatten()
        .filter(|sighting| {
            sighting.age <= 2
                && sighting.hp > 0
                && game
                    .players
                    .get(sighting.owner)
                    .is_some_and(|player| player.alive)
                && query::at_war(game, owner, sighting.owner)
                && game
                    .board
                    .distance(center, sighting.plot)
                    .is_some_and(|distance| distance <= THREAT_RADIUS)
        })
        .filter_map(|sighting| rules.units.get_kind(sighting.kind))
        .filter(|def| def.formation_class() != FormationClass::Civilian)
        .map(|def| i64::from(def.melee.max(def.ranged)))
        .sum()
}

fn eligible_definition<'a>(rules: &'a Ruleset, unit: &Unit) -> Option<&'a UnitDef> {
    rules.units.get_kind(&unit.kind).filter(|def| {
        def.domain == Domain::Land && def.formation_class() == FormationClass::LandCombat
    })
}

fn controlled<'a>(
    rules: &Ruleset,
    game: &'a Game,
    owner: PlayerId,
    id: UnitId,
) -> Option<&'a Unit> {
    game.units.get(id).filter(|unit| {
        unit.owner == owner && unit.hp > 0 && eligible_definition(rules, unit).is_some()
    })
}

fn team_strength(rules: &Ruleset, game: &Game, members: &[UnitId]) -> i64 {
    members
        .iter()
        .filter_map(|&id| power(rules, game, id))
        .sum()
}

fn power(rules: &Ruleset, game: &Game, id: UnitId) -> Option<i64> {
    let unit = game.units.get(id)?;
    let def = eligible_definition(rules, unit)?;
    Some(i64::from(def.melee.max(def.ranged)))
}

fn recruit(rules: &Ruleset, game: &mut Game, site: DefenseSite, goal: i64) -> Vec<UnitId> {
    let DefenseSite {
        city,
        owner,
        center,
    } = site;
    let defenses = &game.systems.npc.city_state_defenses;
    let mut team: Vec<_> = defenses.0[&city]
        .members
        .iter()
        .copied()
        .filter(|&id| controlled(rules, game, owner, id).is_some())
        .collect();
    let mut strength = team_strength(rules, game, &team);
    if strength >= goal {
        return team;
    }
    let Some(player) = game.players.get(owner) else {
        return team;
    };
    let mut candidates: Vec<_> = player
        .units
        .iter()
        .filter_map(|&id| {
            let unit = controlled(rules, game, owner, id)?;
            if unit.activity != UnitActivity::Idle
                || !unit.needs_orders()
                || unit.embarked
                || game.systems.npc.units.contains_key(&id)
                || game.systems.npc.captives.contains_key(&id)
                || defenses.contains_member(id)
                || crate::tactics::is_escorted(game, id)
            {
                return None;
            }
            Some((
                game.board.distance(unit.plot, center)?,
                id,
                power(rules, game, id)?,
            ))
        })
        .collect();
    candidates.sort_unstable();
    let operation = game
        .systems
        .npc
        .city_state_defenses
        .0
        .get_mut(&city)
        .unwrap();
    for (_, id, power) in candidates {
        if strength >= goal {
            break;
        }
        operation.members.insert(id);
        team.push(id);
        strength += power;
    }
    team
}

fn route(rules: &Ruleset, game: &Game, unit: UnitId, destination: PlotId) -> Option<PlannedRoute> {
    let view = PlayerView::new(rules, game).ok()?;
    let route = plan_move_to_route(
        rules,
        view.movement_facts(),
        false,
        unit,
        destination,
        false,
    )?;
    route.first_ready().then_some(route)
}

fn movable<'a>(rules: &Ruleset, game: &'a Game, owner: PlayerId, id: UnitId) -> Option<&'a Unit> {
    controlled(rules, game, owner, id)
        .filter(|unit| !unit.embarked && !query::remaining_movement(rules, game, id).is_empty())
}

fn garrison(
    rules: &Ruleset,
    game: &mut Game,
    site: DefenseSite,
    team: &[UnitId],
    advantage: i64,
    execute: &mut impl FnMut(&mut Game, Command) -> bool,
) {
    let DefenseSite { owner, center, .. } = site;
    if let Some(id) = game
        .players
        .get(owner)
        .into_iter()
        .flat_map(|player| player.units.iter().copied())
        .find(|&id| controlled(rules, game, owner, id).is_some_and(|unit| unit.plot == center))
    {
        if advantage <= GARRISON_ADVANTAGE
            && team.contains(&id)
            && let Some(unit) = movable(rules, game, owner, id)
            && eligible_definition(rules, unit).is_some_and(|def| def.ranged == 0)
        {
            execute(game, Command::FortifyUnit { unit: id });
            game.units.get_mut(id).unwrap().movement = MovementPoints::ZERO;
        }
        return;
    }
    let best = team
        .iter()
        .filter_map(|&id| {
            let unit = movable(rules, game, owner, id)?;
            let path = route(rules, game, id, center)?;
            if path.first_turn_end() != Some(center) {
                return None;
            }
            let ranged = eligible_definition(rules, unit)?.ranged > 0;
            Some((!ranged, game.board.distance(unit.plot, center)?, id))
        })
        .min();
    if let Some((melee, _, id)) = best {
        execute(
            game,
            Command::MoveTo {
                unit: id,
                destination: center,
            },
        );
        if melee && let Some(unit) = game.units.get_mut(id).filter(|unit| unit.plot == center) {
            unit.movement = MovementPoints::ZERO;
        }
    }
}

fn attack_nearby(
    rules: &Ruleset,
    game: &mut Game,
    team: &[UnitId],
    execute: &mut impl FnMut(&mut Game, Command) -> bool,
) {
    for &attacker in team {
        let commands = nearby_attacks(rules, game, attacker);
        for (_, command) in commands {
            if execute(game, command) {
                break;
            }
        }
    }
}

fn nearby_attacks(rules: &Ruleset, game: &Game, attacker: UnitId) -> Vec<(i32, Command)> {
    let owner = game.active_player;
    let Some(unit) =
        movable(rules, game, owner, attacker).filter(|unit| unit.attacks_remaining > 0)
    else {
        return Vec::new();
    };
    let movement = query::remaining_movement(rules, game, attacker);
    let radius = MIN_ATTACK_RADIUS.max(movement.scaled_whole(1) as u32);
    let Ok(view) = PlayerView::new(rules, game) else {
        return Vec::new();
    };
    let facts = view.npc_policy_facts();
    let mut commands = Vec::new();
    for family in view.npc_attack_options(attacker) {
        if matches!(family.availability, Availability::Unconfirmed { .. }) {
            continue;
        }
        let ActionFamily::Attack(attack) = family.choices else {
            continue;
        };
        let mode = attack.mode;
        for target in attack.targets {
            if !view.npc_attack_owner_disclosed(Some((attacker, mode)), target)
                || facts.attacks_city(attacker, mode, target)
            {
                continue;
            }
            let (plot, hp) = match target {
                AttackTarget::Plot(plot) => (
                    Some(plot),
                    facts
                        .plot_defender(attacker, mode, plot)
                        .and_then(|target| target.hp),
                ),
                AttackTarget::Unit(id) => (
                    game.units.get(id).map(|unit| unit.plot),
                    facts.attack_target_hp(target),
                ),
                AttackTarget::District(id) => (
                    game.districts.get(id).map(|district| district.plot),
                    facts.attack_target_hp(target),
                ),
                AttackTarget::City(_) => continue,
            };
            if plot
                .and_then(|plot| game.board.distance(unit.plot, plot))
                .is_some_and(|distance| distance <= radius)
            {
                commands.push((
                    hp.unwrap_or(200),
                    Command::Attack {
                        attacker,
                        mode,
                        target,
                    },
                ));
            }
        }
    }
    commands.sort_by_key(|(hp, _)| *hp);
    commands
}

fn move_toward_center(
    rules: &Ruleset,
    game: &mut Game,
    site: DefenseSite,
    team: &[UnitId],
    execute: &mut impl FnMut(&mut Game, Command) -> bool,
) {
    let DefenseSite { owner, center, .. } = site;
    // The Move node clears any previous movement order before issuing its own.
    for &id in team {
        if let Some(unit) = game.units.get_mut(id)
            && unit.owner == owner
            && unit.standing_order.automates_movement()
        {
            unit.resume_attention();
        }
    }
    for &id in team {
        let Some(unit) = movable(rules, game, owner, id).filter(|unit| unit.plot != center) else {
            continue;
        };
        let from = unit.plot;
        let Some(distance) = game.board.distance(from, center) else {
            continue;
        };
        let destination = [center]
            .into_iter()
            .chain(game.board.neighbors(center))
            .filter(|&plot| {
                game.board
                    .distance(plot, center)
                    .is_some_and(|d| d < distance)
            })
            .filter_map(|plot| {
                let route = route(rules, game, id, plot)?;
                let landing = route.first_turn_end()?;
                let advance = game.board.distance(landing, center)?;
                (advance < distance).then_some((game.board.distance(plot, center)?, advance, plot))
            })
            .min()
            .map(|(_, _, plot)| plot);
        if let Some(destination) = destination {
            execute(
                game,
                Command::MoveTo {
                    unit: id,
                    destination,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests;
