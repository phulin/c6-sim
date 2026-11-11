//! Approximate, public-documentation-inspired air operations. Decisions are external.
mod airlift;
pub(crate) use airlift::{
    Plan as AirliftPlan, apply_prepared as apply_airlift, prepare as prepare_airlift,
};
mod wmd;
use crate::lifecycle::remove_unit;
use crate::research_boosts::{self, Event as ResearchEvent, Historical};
use crate::{
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use wmd::{Device, Launcher, on_project_completed, validate_project};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Base {
    City(CityId),
    Aerodrome(DistrictId),
    Airstrip(PlotId),
    Carrier(UnitId),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aircraft {
    pub base: Base,
    pub patrol: Option<PlotId>,
    pub intercepted: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Arsenal {
    pub manhattan: bool,
    pub ivy: bool,
    pub nuclear: u32,
    pub thermonuclear: u32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub aircraft: BTreeMap<UnitId, Aircraft>,
    pub arsenals: BTreeMap<PlayerId, Arsenal>,
    pub fallout: BTreeMap<PlotId, u32>,
    pub detonations: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Unit(UnitId),
    City(CityId),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Airlift {
        unit: UnitId,
        airport: DistrictId,
        plot: PlotId,
    },
    Rebase {
        unit: UnitId,
        base: Base,
    },
    Patrol {
        unit: UnitId,
        plot: PlotId,
    },
    ReturnToBase {
        unit: UnitId,
    },
    Strike {
        unit: UnitId,
        target: Target,
    },
    Launch {
        launcher: Launcher,
        device: Device,
        plot: PlotId,
    },
    CleanFallout {
        unit: UnitId,
    },
}
pub fn base_info(rules: &Ruleset, game: &Game, base: Base) -> Option<(PlayerId, PlotId, usize)> {
    match base {
        Base::City(id) => game.cities.get(id).map(|c| (c.owner, c.plot, 1)),
        Base::Aerodrome(id) => game
            .districts
            .get(id)
            .filter(|d| d.kind == "aerodrome" && crate::production::district_operational(d))
            .and_then(|d| {
                game.cities.get(d.city).map(|c| {
                    (
                        c.owner,
                        d.plot,
                        2 + 3 * usize::from(d.building_operational("hangar"))
                            + 3 * usize::from(d.building_operational("airport"))
                            + crate::culture::district_bonus(
                                game,
                                id,
                                crate::culture::DistrictBonusKind::AirSlots,
                            )
                            .max(0) as usize,
                    )
                })
            }),
        Base::Airstrip(id) => game
            .board
            .get(id)
            .filter(|p| {
                p.improvement
                    .as_ref()
                    .is_some_and(|i| i.kind == "airstrip" && !i.pillaged)
            })
            .and_then(|p| p.owner.map(|o| (o, id, 3))),
        Base::Carrier(id) => game
            .units
            .get(id)
            .filter(|u| {
                rules
                    .units
                    .get(&u.kind)
                    .is_some_and(|d| d.class == UnitClass::NavalCarrier)
            })
            .map(|u| {
                (
                    u.owner,
                    u.plot,
                    2 + ["flight_deck", "hangar_deck", "folding_wings"]
                        .iter()
                        .filter(|k| u.promotions.contains(**k))
                        .count(),
                )
            }),
    }
}
pub fn bases(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Base> {
    let mut out: Vec<_> = game
        .cities
        .iter()
        .map(|(i, _)| Base::City(i))
        .chain(game.districts.iter().map(|(i, _)| Base::Aerodrome(i)))
        .chain(game.board.ids().map(Base::Airstrip))
        .chain(game.units.iter().map(|(i, _)| Base::Carrier(i)))
        .collect();
    out.retain(|b| base_info(rules, game, *b).is_some_and(|(o, _, _)| o == actor));
    out
}
fn occupancy(game: &Game, base: Base) -> usize {
    game.systems
        .air
        .aircraft
        .values()
        .filter(|a| a.base == base)
        .count()
}
pub fn can_deploy(rules: &Ruleset, game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    bases(rules, game, actor).into_iter().any(|b| {
        base_info(rules, game, b).is_some_and(|(_, p, n)| p == plot && occupancy(game, b) < n)
    })
}
fn ready<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
) -> Result<&'a Unit, String> {
    let u = game
        .units
        .get(id)
        .filter(|u| u.owner == actor && u.hp > 0 && !u.movement.is_empty())
        .ok_or("aircraft not ready")?;
    if !rules
        .units
        .get(&u.kind)
        .is_some_and(|d| d.domain == Domain::Air)
        || !game.systems.air.aircraft.contains_key(&id)
    {
        return Err("unit is not a based aircraft".into());
    }
    Ok(u)
}
fn target_info(game: &Game, t: &Target) -> Option<(PlayerId, PlotId)> {
    match t {
        Target::Unit(id) => game.units.get(*id).map(|u| (u.owner, u.plot)),
        Target::City(id) => game.cities.get(*id).map(|c| (c.owner, c.plot)),
    }
}
pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    if !game.players.get(actor).is_some_and(|p| p.alive) {
        return Err("unknown or eliminated player".into());
    }
    match cmd {
        Command::Airlift {
            unit,
            airport,
            plot,
        } => {
            return airlift::validate(rules, game, actor, *unit, *airport, *plot);
        }
        Command::Launch {
            launcher,
            device,
            plot,
        } => return wmd::validate_launch(rules, game, actor, *launcher, *device, *plot),
        Command::CleanFallout { unit } => {
            let u = game.units.get(*unit).ok_or("missing cleanup unit")?;
            if u.owner == actor
                && !u.movement.is_empty()
                && u.charges > 0
                && matches!(u.kind.as_str(), "builder" | "military_engineer")
                && (game.systems.air.fallout.contains_key(&u.plot)
                    || crate::environment::has_fallout(game, u.plot))
                && game
                    .board
                    .get(u.plot)
                    .is_some_and(|p| p.owner == Some(actor))
            {
                return Ok(());
            }
            return Err("cleanup requires charged builder or engineer on owned fallout".into());
        }
        Command::Rebase { unit, base } => {
            let u = ready(rules, game, actor, *unit)?;
            let (owner, plot, cap) = base_info(rules, game, *base).ok_or("invalid air base")?;
            if owner != actor
                || occupancy(game, *base) >= cap
                || game.systems.air.aircraft[unit].base == *base
                || !game
                    .board
                    .distance(u.plot, plot)
                    .is_some_and(|d| d <= rules.units[&u.kind].movement.max(0) as u32 * 2)
            {
                return Err("rebase capacity, ownership or range failed".into());
            }
        }
        Command::Patrol { unit, plot } => {
            let u = ready(rules, game, actor, *unit)?;
            let (_, home, _) = base_info(rules, game, game.systems.air.aircraft[unit].base)
                .ok_or("missing base")?;
            if rules.units[&u.kind].class != UnitClass::AirFighter
                || !game.players.get(actor).unwrap().visible.contains(plot)
                || !game
                    .board
                    .distance(home, *plot)
                    .is_some_and(|d| d <= rules.units[&u.kind].movement.max(0) as u32)
            {
                return Err("fighter patrol needs visible destination in range".into());
            }
        }
        Command::ReturnToBase { unit } => {
            let u = game.units.get(*unit).ok_or("missing aircraft")?;
            if u.owner != actor
                || !game
                    .systems
                    .air
                    .aircraft
                    .get(unit)
                    .is_some_and(|a| a.patrol.is_some())
            {
                return Err("aircraft is not patrolling".into());
            }
        }
        Command::Strike { unit, target } => {
            let u = ready(rules, game, actor, *unit)?;
            let (owner, plot) = target_info(game, target).ok_or("missing strike target")?;
            if u.attacks_remaining == 0
                || !crate::systems::is_at_war(game, actor, owner)
                || !game.players.get(actor).unwrap().visible.contains(&plot)
                || !game.board.distance(u.plot, plot).is_some_and(|d| {
                    d <= rules.units[&u.kind].range
                        + crate::tactics::range_bonus(rules, game, *unit)
                })
                || matches!(target,Target::Unit(id) if !crate::visibility::unit_visible(rules, game, actor, *id) || !crate::tactics::support_attack_allowed(rules, game, *unit, *id))
                || matches!(target,Target::Unit(id) if game.units.get(*id).is_some_and(|v|rules.units[&v.kind].domain==Domain::Air||matches!(rules.units[&v.kind].class,UnitClass::Civilian|UnitClass::Religious)))
            {
                return Err("invalid strike target or range".into());
            }
        }
    }
    Ok(())
}
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    if let Command::Airlift {
        unit,
        airport,
        plot,
    } = cmd
    {
        return match prepare_airlift(rules, game, actor, unit, airport, plot) {
            Ok(plan) => apply_airlift(rules, game, plan),
            Err(error) => vec![error],
        };
    }
    if let Err(e) = validate(rules, game, actor, &cmd) {
        return vec![e];
    }
    let mut combat_events = Vec::new();
    match cmd {
        Command::Airlift { .. } => unreachable!("airlift has a prepared operation"),
        Command::Rebase { unit, base } => {
            let plot = base_info(rules, game, base).unwrap().1;
            let u = game.units.get_mut(unit).unwrap();
            u.plot = plot;
            u.movement = crate::MovementPoints::ZERO;
            let a = game.systems.air.aircraft.get_mut(&unit).unwrap();
            a.base = base;
            a.patrol = None;
        }
        Command::Patrol { unit, plot } => {
            game.units.get_mut(unit).unwrap().plot = plot;
            game.units.get_mut(unit).unwrap().movement = crate::MovementPoints::ZERO;
            game.systems.air.aircraft.get_mut(&unit).unwrap().patrol = Some(plot);
        }
        Command::ReturnToBase { unit } => {
            let base = game.systems.air.aircraft[&unit].base;
            let plot = base_info(rules, game, base).unwrap().1;
            game.units.get_mut(unit).unwrap().plot = plot;
            game.systems.air.aircraft.get_mut(&unit).unwrap().patrol = None;
        }
        Command::Strike { unit, target } => {
            research_boosts::record(
                game,
                actor,
                ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
            );
            let fighter =
                rules.units[&game.units.get(unit).unwrap().kind].class == UnitClass::AirFighter;
            let plot = target_info(game, &target).unwrap().1;
            intercept(rules, game, actor, unit, plot, &mut combat_events);
            if let Some(u) = game.units.get(unit) {
                let killer = crate::engine::defeat::Killer::unit(game, unit);
                let defender_owner = target_info(game, &target).unwrap().0;
                let ctx = crate::tactics::CombatContext {
                    attacking: true,
                    method: if fighter {
                        crate::tactics::AttackMethod::AirRanged
                    } else {
                        crate::tactics::AttackMethod::AirBombard
                    },
                    target_city: match target {
                        Target::City(c) => Some(c),
                        _ => None,
                    },
                    opponent: match target {
                        Target::Unit(id) => Some(id),
                        _ => None,
                    },
                    from: u.plot,
                    to: plot,
                };
                let city_was_zero = matches!(target,Target::City(id) if game.cities.get(id).is_some_and(|c|c.hp<=0));
                let hostile_minor = game.players.get(defender_owner).is_some_and(|p| {
                    matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities)
                });
                let stats = crate::query::unit_stats(rules, game, unit).unwrap();
                let attack = stats.ranged.max(stats.bombard)
                    + crate::query::diplomatic_combat_bonus(game, actor, defender_owner)
                    + crate::tactics::combat_modifier(rules, game, unit, &ctx);
                let defense = match target {
                    Target::Unit(id) => {
                        crate::query::unit_stats(rules, game, id)
                            .unwrap()
                            .melee
                            .max(10)
                            + crate::tactics::combat_modifier(
                                rules,
                                game,
                                id,
                                &crate::tactics::CombatContext {
                                    attacking: false,
                                    opponent: Some(unit),
                                    ..ctx
                                },
                            )
                    }
                    Target::City(id) => crate::tactics::city_defense_strength(rules, game, id),
                };
                let damage = if matches!(target, Target::Unit(id) if rules.units[&game.units.get(id).unwrap().kind].class == UnitClass::Support)
                {
                    65
                } else {
                    let roll = 24 + game.rng.gameplay.below(13).unwrap();
                    crate::tactics::combat_damage(attack - defense, roll)
                };
                let defender_lost = matches!(target, Target::Unit(id) if game.units.get(id).is_some_and(|u| u.hp <= damage));
                crate::diplomacy::record_battle(
                    rules,
                    game,
                    actor,
                    defender_owner,
                    plot,
                    false,
                    defender_lost,
                );
                match target {
                    Target::Unit(id) => {
                        game.units.get_mut(id).unwrap().hp -= damage;
                        if game.units.get(id).unwrap().hp <= 0 {
                            crate::engine::defeat::resolve(
                                rules,
                                game,
                                id,
                                &killer,
                                &mut combat_events,
                            );
                            if fighter {
                                research_boosts::record(
                                    game,
                                    actor,
                                    ResearchEvent::Occurred(Historical::FighterKill),
                                );
                            }
                        }
                    }
                    Target::City(id) => {
                        let c = game.cities.get_mut(id).unwrap();
                        let wall = damage.min(c.walls);
                        c.walls -= wall;
                        c.hp = (c.hp - (damage - wall)).max(1)
                    }
                }
                let context = match target {
                    Target::Unit(id) => crate::tactics::Experience::Unit {
                        own_strength: attack,
                        enemy_strength: defense,
                        ranged: true,
                        initiated: true,
                        defeated_enemy: !game.units.contains(id),
                        barbarian_or_free_city: hostile_minor,
                    },
                    Target::City(id) => crate::tactics::Experience::CityAttack {
                        reduced_to_zero: game.cities.get(id).is_some_and(|c| c.hp <= 0),
                        already_zero: city_was_zero,
                    },
                };
                let gain = crate::tactics::experience_gain(rules, game, unit, context);
                if let Target::Unit(id) = target
                    && game.units.contains(id)
                {
                    let minor = game.players.get(actor).is_some_and(|p| {
                        matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities)
                    });
                    let defensive_gain = crate::tactics::experience_gain(
                        rules,
                        game,
                        id,
                        crate::tactics::Experience::Unit {
                            own_strength: defense,
                            enemy_strength: attack,
                            ranged: true,
                            initiated: false,
                            defeated_enemy: false,
                            barbarian_or_free_city: minor,
                        },
                    );
                    let u = game.units.get_mut(id).unwrap();
                    u.experience = u.experience.saturating_add(defensive_gain);
                }
                let u = game.units.get_mut(unit).unwrap();
                u.experience = u.experience.saturating_add(gain);
                u.attacks_remaining -= 1;
                u.movement = crate::MovementPoints::ZERO;
            }
        }
        Command::Launch {
            launcher,
            device,
            plot,
        } => wmd::launch(rules, game, actor, launcher, device, plot),
        Command::CleanFallout { unit } => {
            let plot = game.units.get(unit).unwrap().plot;
            crate::environment::clear_fallout(game, plot);
            let u = game.units.get_mut(unit).unwrap();
            game.systems.air.fallout.remove(&u.plot);
            u.charges -= 1;
            u.movement = crate::MovementPoints::ZERO;
            if u.charges == 0 {
                remove_unit(game, unit)
            }
        }
    }
    let mut e = combat_events;
    e.extend(reconcile(rules, game));
    e.push("air operation completed (approximate rules)".into());
    e
}
fn aa_strength(rules: &Ruleset, u: &Unit) -> i32 {
    match u.kind.as_str() {
        "anti_air_gun" => 90,
        "mobile_sam" => 100,
        "battleship" => 70,
        "missile_cruiser" => 110,
        "destroyer" => 90,
        _ => {
            if rules
                .units
                .get(&u.kind)
                .is_some_and(|d| d.class == UnitClass::GiantDeathRobot)
            {
                90
            } else {
                0
            }
        }
    }
}
/// One strongest eligible defender, stable ID tie order; a single explicit gameplay draw.
fn intercept(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    attacker: UnitId,
    plot: PlotId,
    trace: &mut Vec<String>,
) -> i32 {
    let mut best = None;
    for (id, u) in game.units.iter() {
        if !crate::systems::is_at_war(game, actor, u.owner) {
            continue;
        }
        let patrol = game
            .systems
            .air
            .aircraft
            .get(&id)
            .filter(|a| a.patrol.is_some() && !a.intercepted);
        let method = if patrol.is_some() {
            crate::tactics::AttackMethod::AirInterception
        } else {
            crate::tactics::AttackMethod::AntiAir
        };
        let strength = patrol.map_or_else(
            || aa_strength(rules, u),
            |_| crate::query::unit_stats(rules, game, id).unwrap().melee,
        );
        let strength = if crate::tactics::gdr_upgrade(rules, game, id, "advanced_ai") {
            130
        } else {
            strength
        };
        let strength = if strength > 0 {
            strength
                + if patrol.is_none() {
                    crate::tactics::formation_anti_air_bonus(game, id)
                } else {
                    0
                }
                + crate::diplomacy::anti_air_bonus(game, u.owner, u.plot)
                + crate::tactics::combat_modifier(
                    rules,
                    game,
                    id,
                    &crate::tactics::CombatContext {
                        attacking: true,
                        method,
                        target_city: None,
                        opponent: Some(attacker),
                        from: u.plot,
                        to: plot,
                    },
                )
        } else {
            0
        };
        if strength > 0
            && game.board.distance(u.plot, plot).is_some_and(|d| d <= 1)
            && best.is_none_or(|(_, s, _)| strength > s)
        {
            best = Some((id, strength, method));
        }
    }
    let Some((id, strength, method)) = best else {
        return 0;
    };
    let Some(u) = game.units.get(attacker) else {
        return 0;
    };
    let defense = crate::query::unit_stats(rules, game, attacker)
        .unwrap()
        .melee
        .max(10)
        + crate::tactics::combat_modifier(
            rules,
            game,
            attacker,
            &crate::tactics::CombatContext {
                attacking: false,
                method,
                target_city: None,
                opponent: Some(id),
                from: plot,
                to: u.plot,
            },
        );
    let defending_fighter = game
        .units
        .get(id)
        .filter(|u| rules.units[&u.kind].class == UnitClass::AirFighter)
        .map(|u| u.owner);
    let defense = defense
        + if defending_fighter.is_none() {
            crate::tactics::anti_air_defense_bonus(game, attacker)
        } else {
            0
        };
    if let Some(owner) = defending_fighter {
        research_boosts::record(
            game,
            owner,
            ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
        );
    }
    let roll = 24 + game.rng.gameplay.below(13).unwrap();
    let damage = crate::tactics::combat_damage(strength - defense, roll);
    if let Some(a) = game.systems.air.aircraft.get_mut(&id) {
        a.intercepted = true
    }
    game.units.get_mut(attacker).unwrap().hp -= damage;
    let killed = game.units.get(attacker).unwrap().hp <= 0;
    let interceptor = game.units.get(id).unwrap().owner;
    crate::diplomacy::record_battle(rules, game, actor, interceptor, plot, killed, false);
    let attacker_minor = game
        .players
        .get(actor)
        .is_some_and(|p| matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities));
    if rules
        .units
        .get(&game.units.get(id).unwrap().kind)
        .is_some_and(|d| d.class != UnitClass::Support)
    {
        let gain = crate::tactics::experience_gain(
            rules,
            game,
            id,
            crate::tactics::Experience::Unit {
                own_strength: strength,
                enemy_strength: defense,
                ranged: defending_fighter.is_none(),
                initiated: false,
                defeated_enemy: killed,
                barbarian_or_free_city: attacker_minor,
            },
        );
        let u = game.units.get_mut(id).unwrap();
        u.experience = u.experience.saturating_add(gain);
    }
    if !killed {
        let owner = game.units.get(id).unwrap().owner;
        let hostile_minor = game
            .players
            .get(owner)
            .is_some_and(|p| matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities));
        let gain = crate::tactics::experience_gain(
            rules,
            game,
            attacker,
            crate::tactics::Experience::Unit {
                own_strength: defense,
                enemy_strength: strength,
                ranged: defending_fighter.is_none(),
                initiated: true,
                defeated_enemy: false,
                barbarian_or_free_city: hostile_minor,
            },
        );
        let u = game.units.get_mut(attacker).unwrap();
        u.experience = u.experience.saturating_add(gain);
    }
    if killed {
        let killer = crate::engine::defeat::Killer::unit(game, id);
        crate::engine::defeat::resolve(rules, game, attacker, &killer, trace);
        if let Some(owner) = defending_fighter {
            research_boosts::record(
                game,
                owner,
                ResearchEvent::Occurred(Historical::FighterKill),
            );
        }
    }
    damage
}
/// Synchronizes cargo after carrier movement; loss/capture of home base destroys its aircraft.
pub fn reconcile(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let ids: Vec<_> = game.systems.air.aircraft.keys().copied().collect();
    let mut e = vec![];
    let mut occupied: BTreeMap<Base, usize> = BTreeMap::new();
    for id in ids {
        let a = game.systems.air.aircraft[&id].clone();
        let Some(u) = game.units.get(id) else {
            game.systems.air.aircraft.remove(&id);
            continue;
        };
        let owner = u.owner;
        match base_info(rules, game, a.base) {
            Some((o, p, capacity)) if o == owner => {
                let count = occupied.entry(a.base).or_default();
                if *count >= capacity {
                    remove_unit(game, id);
                    e.push("aircraft lost after air base capacity reduction".into());
                    continue;
                }
                *count += 1;
                if a.patrol.is_none() {
                    game.units.get_mut(id).unwrap().plot = p
                } else if matches!(a.base, Base::Carrier(_))
                    && !game
                        .board
                        .distance(p, u.plot)
                        .is_some_and(|d| d <= rules.units[&u.kind].movement.max(0) as u32)
                {
                    game.units.get_mut(id).unwrap().plot = p;
                    game.systems.air.aircraft.get_mut(&id).unwrap().patrol = None;
                }
            }
            _ => {
                remove_unit(game, id);
                e.push("aircraft lost with air base".into())
            }
        }
    }
    let unbased: Vec<_> = game
        .units
        .iter()
        .filter(|(id, u)| {
            rules
                .units
                .get(&u.kind)
                .is_some_and(|d| d.domain == Domain::Air)
                && !game.systems.air.aircraft.contains_key(id)
        })
        .map(|(id, u)| (id, u.owner, u.plot))
        .collect();
    for (id, owner, plot) in unbased {
        if let Some(base) = bases(rules, game, owner).into_iter().find(|b| {
            base_info(rules, game, *b).is_some_and(|(_, p, n)| p == plot && occupancy(game, *b) < n)
        }) {
            game.systems.air.aircraft.insert(
                id,
                Aircraft {
                    base,
                    patrol: None,
                    intercepted: false,
                },
            );
        } else {
            remove_unit(game, id);
            e.push("unbased aircraft lost: no available air slot".into())
        }
    }
    e
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let e = reconcile(rules, game);
    if let Some(a) = game.systems.air.arsenals.get(&actor) {
        let discount: i32 = crate::ordinary_content::active_policy_effects(rules, game, actor)
            .filter_map(|effect| match effect {
                crate::ordinary_content::PolicyEffect::NuclearMaintenanceDiscount(percent) => {
                    Some(percent)
                }
                _ => None,
            })
            .sum();
        let maintenance = (i64::from(a.nuclear) * 1400 + i64::from(a.thermonuclear) * 1600)
            * i64::from(100 - discount.clamp(0, 100))
            / 100;
        if let Some(p) = game.players.get_mut(actor) {
            p.gold = (i64::from(p.gold) - maintenance)
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        }
    }
    for (&id, a) in &mut game.systems.air.aircraft {
        if game.units.get(id).is_some_and(|u| u.owner == actor) {
            a.intercepted = false;
        }
    }
    let ids: Vec<_> = game
        .units
        .iter()
        .filter(|(_, u)| u.owner == actor && game.systems.air.fallout.contains_key(&u.plot))
        .map(|(id, _)| id)
        .collect();
    for id in ids {
        let u = game.units.get_mut(id).unwrap();
        u.hp -= 50;
        if u.hp <= 0 {
            remove_unit(game, id)
        }
    }
    e
}
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    game.systems
        .air
        .fallout
        .retain(|_, until| *until > game.turn);
    reconcile(rules, game)
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out = vec![];
    let bs = bases(rules, game, actor);
    for &unit in &p.units {
        out.push(Command::CleanFallout { unit });
        out.push(Command::ReturnToBase { unit });
        if game.systems.air.aircraft.contains_key(&unit) {
            out.extend(bs.iter().map(|&base| Command::Rebase { unit, base }));
            out.extend(p.visible.iter().map(|&plot| Command::Patrol { unit, plot }));
            for (target, u) in game.units.iter() {
                if p.visible.contains(&u.plot) {
                    out.push(Command::Strike {
                        unit,
                        target: Target::Unit(target),
                    })
                }
            }
            for (target, c) in game.cities.iter() {
                if p.visible.contains(&c.plot) {
                    out.push(Command::Strike {
                        unit,
                        target: Target::City(target),
                    })
                }
            }
        }
    }
    wmd::legal_candidates(game, actor, &mut out);
    out.retain(|c| validate(rules, game, actor, c).is_ok());
    out.extend(airlift::legal_commands(rules, game, actor));
    out
}
pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (id, u) in game.units.iter() {
        if rules
            .units
            .get(&u.kind)
            .is_some_and(|d| d.domain == Domain::Air)
            && !game.systems.air.aircraft.contains_key(&id)
        {
            return Err("aircraft missing typed basing state".into());
        }
    }
    for (&id, a) in &game.systems.air.aircraft {
        let u = game
            .units
            .get(id)
            .ok_or("aircraft state references missing unit")?;
        let (o, p, n) = base_info(rules, game, a.base).ok_or("aircraft references invalid base")?;
        if rules.units[&u.kind].domain != Domain::Air
            || o != u.owner
            || occupancy(game, a.base) > n
            || a.patrol.unwrap_or(p) != u.plot
        {
            return Err("invalid aircraft basing or capacity".into());
        }
        if let Some(patrol) = a.patrol
            && (rules.units[&u.kind].class != UnitClass::AirFighter
                || !game
                    .board
                    .distance(p, patrol)
                    .is_some_and(|d| d <= rules.units[&u.kind].movement.max(0) as u32))
        {
            return Err("invalid fighter patrol".into());
        }
    }
    for (&p, &until) in &game.systems.air.fallout {
        if game.board.get(p).is_none() || until <= game.turn {
            return Err("invalid fallout lifetime or tile".into());
        }
    }
    for a in game.systems.air.arsenals.values() {
        if a.ivy && !a.manhattan || a.nuclear > 0 && !a.manhattan || a.thermonuclear > 0 && !a.ivy {
            return Err("nuclear inventory missing project prerequisites".into());
        }
    }
    if game
        .systems
        .air
        .arsenals
        .keys()
        .any(|p| !game.players.contains(*p))
    {
        return Err("arsenal references missing player".into());
    }
    Ok(())
}
pub fn install_rules(rules: &mut Ruleset) {
    wmd::install_rules(rules);
}
pub fn fallout_at(game: &Game, plot: PlotId) -> bool {
    game.systems
        .air
        .fallout
        .get(&plot)
        .is_some_and(|until| *until > game.turn)
        || crate::environment::has_fallout(game, plot)
}

/// Air choices derived from owned units, infrastructure and visible tiles.
/// Conditional families describe uncertainty in resolution.
pub fn action_options(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
) -> Vec<crate::action_space::Family> {
    use crate::action_space::{ActionFamily, Availability, Family, distance};
    if !o.player.alive {
        return Vec::new();
    }
    let mut known = Vec::new();
    let mut conditional = Vec::new();
    let mut bases: Vec<(Base, PlotId)> = o
        .cities
        .iter()
        .filter(|(_, c)| c.owner == o.player_id)
        .map(|(id, c)| (Base::City(*id), c.plot))
        .collect();
    bases.extend(
        o.owned_districts
            .iter()
            .filter(|(_, d)| d.kind == "aerodrome" && crate::production::district_operational(d))
            .map(|(id, d)| (Base::Aerodrome(*id), d.plot)),
    );
    bases.extend(
        o.known_tiles
            .iter()
            .filter(|(_, t)| {
                t.owner == Some(o.player_id)
                    && t.improvement
                        .as_ref()
                        .is_some_and(|i| i.kind == "airstrip" && !i.pillaged)
            })
            .map(|(plot, _)| (Base::Airstrip(*plot), *plot)),
    );
    bases.extend(
        o.units
            .iter()
            .filter(|(_, u)| {
                u.owner == o.player_id
                    && rules
                        .units
                        .get(&u.kind)
                        .is_some_and(|d| d.class == UnitClass::NavalCarrier)
            })
            .map(|(id, u)| (Base::Carrier(*id), u.plot)),
    );
    let mut launchers = Vec::new();
    for (id, view) in &o.units {
        let Some(u) = view
            .owned
            .as_ref()
            .filter(|u| u.owner == o.player_id && u.hp > 0)
        else {
            continue;
        };
        let Some(d) = rules.units.get(&u.kind) else {
            continue;
        };
        if let Some(aircraft) = o.air.aircraft.get(id) {
            if aircraft.patrol.is_some() {
                known.push(Command::ReturnToBase { unit: *id });
            }
            if !u.movement.is_empty() {
                conditional.extend(
                    bases
                        .iter()
                        .filter(|(b, p)| {
                            *b != aircraft.base
                                && distance(o, u.plot, *p)
                                    .is_some_and(|n| n <= d.movement.max(0) as u32 * 2)
                        })
                        .map(|(base, _)| Command::Rebase {
                            unit: *id,
                            base: *base,
                        }),
                );
                if d.class == UnitClass::AirFighter
                    && let Some((_, home)) = bases.iter().find(|(b, _)| *b == aircraft.base)
                {
                    known.extend(
                        o.visible
                            .iter()
                            .filter(|p| {
                                distance(o, *home, **p)
                                    .is_some_and(|n| n <= d.movement.max(0) as u32)
                            })
                            .map(|plot| Command::Patrol {
                                unit: *id,
                                plot: *plot,
                            }),
                    );
                }
                if u.attacks_remaining > 0 {
                    let range = o.owned_unit_stats.get(id).map_or(d.range, |s| s.range);
                    conditional.extend(
                        o.units
                            .iter()
                            .filter(|(target, v)| {
                                o.known_players.get(&v.owner).is_some_and(|p| p.at_war)
                                    && crate::tactics::support_attack_allowed_observed(
                                        rules, o, *id, *target,
                                    )
                                    && rules.units.get(&v.kind).is_some_and(|d| {
                                        d.domain != Domain::Air
                                            && !matches!(
                                                d.class,
                                                UnitClass::Civilian | UnitClass::Religious
                                            )
                                    })
                                    && distance(o, u.plot, v.plot).is_some_and(|n| n <= range)
                            })
                            .map(|(target, _)| Command::Strike {
                                unit: *id,
                                target: Target::Unit(*target),
                            }),
                    );
                    conditional.extend(
                        o.cities
                            .iter()
                            .filter(|(_, c)| {
                                o.known_players.get(&c.owner).is_some_and(|p| p.at_war)
                                    && distance(o, u.plot, c.plot).is_some_and(|n| n <= range)
                            })
                            .map(|(target, _)| Command::Strike {
                                unit: *id,
                                target: Target::City(*target),
                            }),
                    );
                    if d.class == UnitClass::AirBomber {
                        launchers.push((Launcher::Bomber(*id), u.plot, d.range));
                    }
                }
            }
        }
        if !u.movement.is_empty() && u.attacks_remaining > 0 && u.kind == "nuclear_submarine" {
            launchers.push((Launcher::NuclearSubmarine(*id), u.plot, 12));
        }
        if !u.movement.is_empty()
            && u.charges > 0
            && matches!(u.kind.as_str(), "builder" | "military_engineer")
            && o.air.fallout.contains_key(&u.plot)
            && o.known_tiles
                .get(&u.plot)
                .is_some_and(|t| t.owner == Some(o.player_id))
        {
            known.push(Command::CleanFallout { unit: *id });
        }
    }
    launchers.extend(
        o.known_tiles
            .iter()
            .filter(|(_, t)| {
                t.owner == Some(o.player_id)
                    && t.improvement
                        .as_ref()
                        .is_some_and(|i| i.kind == "missile_silo" && !i.pillaged)
            })
            .map(|(plot, _)| (Launcher::MissileSilo(*plot), *plot, 12)),
    );
    if let Some(arsenal) = o.air.arsenals.get(&o.player_id) {
        for (launcher, from, range) in launchers {
            for device in [Device::Nuclear, Device::Thermonuclear] {
                if match device {
                    Device::Nuclear => arsenal.nuclear == 0,
                    Device::Thermonuclear => arsenal.thermonuclear == 0,
                } {
                    continue;
                }
                conditional.extend(
                    o.visible
                        .iter()
                        .filter(|p| distance(o, from, **p).is_some_and(|n| n > 0 && n <= range))
                        .map(|plot| Command::Launch {
                            launcher,
                            device,
                            plot: *plot,
                        }),
                );
            }
        }
    }
    let mut out = Vec::new();
    if !known.is_empty() {
        out.push(Family {
            availability: Availability::Known,
            resolves: Vec::new(),
            choices: ActionFamily::Air(known),
        });
    }
    if !conditional.is_empty() {
        out.push(Family {
            availability: Availability::Conditional {
                reason:
                    "Airbase capacity, interception or diplomatic protection may prevent the order"
                        .into(),
            },
            resolves: Vec::new(),
            choices: ActionFamily::Air(conditional),
        });
    }
    let airlifts = airlift::action_options(rules, o);
    if !airlifts.is_empty() {
        out.push(Family {
            availability: Availability::Conditional {
                reason: "A concealed obstruction may abort the airlift and spend the movement"
                    .into(),
            },
            resolves: Vec::new(),
            choices: ActionFamily::Air(airlifts),
        });
    }
    out
}
