//! Approximate, public-documentation-inspired air operations. Decisions are external.
mod airlift;
pub use airlift::LandingRestriction as AirliftLandingRestriction;
pub(crate) use airlift::{
    Plan as AirliftPlan, apply_prepared as apply_airlift,
    observe_restrictions as observe_airlift_restrictions, prepare as prepare_airlift,
};
mod combat;
mod pillage;
pub use pillage::BombingTarget;
pub(crate) use pillage::{
    Plan as AirPillagePlan, apply_prepared as apply_pillage, prepare as prepare_pillage,
};
mod wmd;
use crate::lifecycle::remove_unit;
use crate::research_boosts::{self, Event as ResearchEvent, Historical};
use crate::{
    fortifications::{self, FortifiedSiteId},
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass},
    tactics::{CombatDamageRoll, roll_damage_base},
};
use combat::intercept;
pub use combat::{direct_target_allowed, protected_patrol_observed, ranged_target_allowed};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
pub use wmd::{Device, Launcher, on_project_completed, validate_project};
pub(crate) use wmd::{LaunchPlan, apply_launch, prepare_launch};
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Unit(UnitId),
    City(CityId),
    District(DistrictId),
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
    Pillage {
        unit: UnitId,
        target: BombingTarget,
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
pub fn base_info(
    rules: &Ruleset,
    game: &Game,
    base: Base,
) -> Option<(Option<PlayerId>, PlotId, usize)> {
    match base {
        Base::City(id) => game.cities.get(id).map(|c| (Some(c.owner), c.plot, 1)),
        Base::Aerodrome(id) => game
            .districts
            .get(id)
            .filter(|d| d.kind == "aerodrome" && crate::production::district_operational(d))
            .and_then(|d| {
                game.cities.get(d.city).map(|c| {
                    (
                        Some(c.owner),
                        d.plot,
                        2 + usize::from(d.building_operational("hangar"))
                            + usize::from(d.building_operational("airport"))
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
            .filter(|p| intact_airstrip(p))
            .map(|p| (p.owner, id, 3)),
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
                    Some(u.owner),
                    u.plot,
                    2 + ["flight_deck", "hangar_deck", "folding_wings"]
                        .iter()
                        .filter(|k| u.promotions.contains(**k))
                        .count(),
                )
            }),
    }
}
/// Neutral airstrips are shared infrastructure in this approximate profile.
/// Capacity belongs to the base, not to each civilization. Territorial bases
/// retain owner-only access and hostile surface units can close fixed airfields.
pub fn base_access(rules: &Ruleset, game: &Game, actor: PlayerId, base: Base) -> bool {
    accessible_base_plot(rules, game, actor, base).is_some()
}

fn accessible_base_plot(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    base: Base,
) -> Option<PlotId> {
    let (owner, plot, _) = base_info(rules, game, base)?;
    has_base_access(rules, game, actor, base, owner, plot).then_some(plot)
}

pub(crate) fn recovery_base(rules: &Ruleset, game: &Game, id: UnitId) -> Option<i32> {
    let unit = game.units.get(id)?;
    if unit.hp >= 100 {
        return None;
    }
    let &Aircraft { base, patrol } = game.systems.air.aircraft.get(&id)?;
    let (owner, home, capacity) = base_info(rules, game, base)?;
    if unit.plot != patrol.unwrap_or(home)
        || !has_base_access(rules, game, unit.owner, base, owner, home)
        || occupancy(game, base) > capacity
    {
        return None;
    }
    if let Some(plot) = patrol {
        let definition = rules.units.get(&unit.kind)?;
        if definition.class != UnitClass::AirFighter
            || !unit.promotions.contains("ground_crews")
            || !patrol_territory_allowed(game, unit.owner, plot)
            || !game
                .board
                .distance(home, plot)
                .is_some_and(|distance| distance <= definition.movement.max(0) as u32)
        {
            return None;
        }
    }
    // Public descriptions establish the relative rates. The HP amounts are simulator choices.
    Some(match base {
        Base::Aerodrome(_) => 25,
        Base::City(_) => 20,
        Base::Airstrip(_) => 15,
        Base::Carrier(_) => 10,
    })
}

/// Defensive combat prevents patrol recovery without changing readiness or policy attention.
pub(crate) fn mark_patrol_combat(game: &mut Game, id: UnitId) {
    if game
        .systems
        .air
        .aircraft
        .get(&id)
        .is_some_and(|aircraft| aircraft.patrol.is_some())
    {
        game.units.get_mut(id).unwrap().activity = UnitActivity::Attacked;
    }
}

fn fixed_airfield(base: Base) -> bool {
    matches!(base, Base::Aerodrome(_) | Base::Airstrip(_))
}

fn owner_access(actor: PlayerId, owner: Option<PlayerId>) -> bool {
    owner.is_none_or(|owner| owner == actor)
}

fn has_base_access(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    base: Base,
    owner: Option<PlayerId>,
    plot: PlotId,
) -> bool {
    owner_access(actor, owner)
        && (!fixed_airfield(base)
            || !game.units.iter().any(|(id, unit)| {
                ((unit.plot == plot
                    && (owner.is_none() || !unit.embarked)
                    && blocking_surface_unit(rules, &unit.kind))
                    || owner.is_none() && airstrip_home(game, id) == Some(base))
                    && hostile_occupant(game, actor, unit)
            }))
}

fn hostile_occupant(game: &Game, actor: PlayerId, unit: &Unit) -> bool {
    unit.hp > 0 && crate::systems::is_at_war(game, actor, unit.owner)
}

fn airstrip_home(game: &Game, id: UnitId) -> Option<Base> {
    let base = game.systems.air.aircraft.get(&id)?.base;
    matches!(base, Base::Airstrip(_)).then_some(base)
}

#[derive(Default)]
struct FixedBaseBlockers {
    surface_plots: BTreeSet<PlotId>,
    embarked_plots: BTreeSet<PlotId>,
    airstrip_homes: BTreeSet<Base>,
}

/// A full observation can share one occupant scan across rebase and recruitment.
pub(crate) struct BaseAccessIndex<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    blockers: OnceCell<FixedBaseBlockers>,
}

impl<'a> BaseAccessIndex<'a> {
    pub(crate) fn new(rules: &'a Ruleset, game: &'a Game, actor: PlayerId) -> Self {
        Self {
            rules,
            game,
            actor,
            blockers: OnceCell::new(),
        }
    }

    pub(crate) fn allows(&self, base: Base, owner: Option<PlayerId>, plot: PlotId) -> bool {
        let owner_allowed = owner_access(self.actor, owner);
        if !owner_allowed || !fixed_airfield(base) {
            return owner_allowed;
        }
        let blockers = self.blockers.get_or_init(|| {
            let mut blockers = FixedBaseBlockers::default();
            for (id, unit) in self.game.units.iter() {
                if !hostile_occupant(self.game, self.actor, unit) {
                    continue;
                }
                if blocking_surface_unit(self.rules, &unit.kind) {
                    if unit.embarked {
                        blockers.embarked_plots.insert(unit.plot);
                    } else {
                        blockers.surface_plots.insert(unit.plot);
                    }
                }
                blockers.airstrip_homes.extend(airstrip_home(self.game, id));
            }
            blockers
        });
        !blockers.surface_plots.contains(&plot)
            && (owner.is_some()
                || !blockers.embarked_plots.contains(&plot)
                    && !blockers.airstrip_homes.contains(&base))
    }
}

/// A visible plane at an intact fixed airfield can yield to ground occupation.
pub(crate) fn grounded_at_airfield(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
    unit.hp > 0
        && game.systems.air.aircraft.get(&id).is_some_and(|aircraft| {
            aircraft.patrol.is_none()
                && fixed_airfield(aircraft.base)
                && base_info(rules, game, aircraft.base)
                    .is_some_and(|(_, plot, _)| plot == unit.plot)
        })
}
pub(crate) fn blocking_surface_unit(rules: &Ruleset, kind: &str) -> bool {
    rules.units.get(kind).is_some_and(|d| {
        d.domain != Domain::Air
            && d.melee > 0
            && !matches!(
                d.class,
                UnitClass::Civilian | UnitClass::Support | UnitClass::Religious
            )
    })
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
    out.retain(|b| base_access(rules, game, actor, *b));
    out
}
pub(crate) fn occupancy(game: &Game, base: Base) -> usize {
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

fn completed_aerodrome(game: &Game, city: CityId) -> Option<DistrictId> {
    game.cities.get(city)?.districts.iter().copied().find(|id| {
        game.districts.get(*id).is_some_and(|d| {
            d.city == city && d.kind == "aerodrome" && crate::production::district_completed(d)
        })
    })
}

pub(crate) fn check_training(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> Result<(), &'static str> {
    let (base, (owner, plot, capacity)) = completed_aerodrome(game, city)
        .map(Base::Aerodrome)
        .and_then(|base| base_info(rules, game, base).map(|info| (base, info)))
        .ok_or("aircraft training requires an operational Aerodrome in this city")?;
    if fallout_at(game, plot) {
        return Err("the Aerodrome is contaminated by fallout");
    }
    if owner.is_some_and(|actor| !has_base_access(rules, game, actor, base, owner, plot)) {
        return Err("the Aerodrome is occupied by an enemy combat unit");
    }
    if occupancy(game, base) >= capacity {
        return Err("the Aerodrome has no free aircraft slots");
    }
    Ok(())
}

/// Deployment tries the city's Aerodrome and can fall back to its City Center.
pub(crate) fn recruitment_slots(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    occupied: impl Fn(Base) -> usize,
    access_index: Option<&BaseAccessIndex<'_>>,
) -> impl Iterator<Item = (Base, PlotId)> {
    completed_aerodrome(game, city)
        .into_iter()
        .flat_map(move |id| [Base::Aerodrome(id), Base::City(city)])
        .filter_map(move |base| {
            let (owner, plot, capacity) = base_info(rules, game, base)?;
            let actor = owner?;
            (occupied(base) < capacity
                && (!matches!(base, Base::Aerodrome(_)) || !fallout_at(game, plot))
                && access_index.map_or_else(
                    || has_base_access(rules, game, actor, base, owner, plot),
                    |index| index.allows(base, owner, plot),
                ))
            .then_some((base, plot))
        })
}

fn ready<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
) -> Result<&'a Unit, String> {
    ready_at_base(rules, game, actor, id).map(|(unit, _, _)| unit)
}

fn ready_at_base<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
) -> Result<(&'a Unit, Base, PlotId), String> {
    ready_with_access(rules, game, actor, id, |base| {
        accessible_base_plot(rules, game, actor, base)
    })
}

fn ready_with_access<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
    resolve_home: impl FnOnce(Base) -> Option<PlotId>,
) -> Result<(&'a Unit, Base, PlotId), String> {
    let u = game
        .units
        .get(id)
        .filter(|u| u.owner == actor && u.hp > 0 && !u.movement.is_empty())
        .ok_or("aircraft not ready")?;
    let aircraft = game
        .systems
        .air
        .aircraft
        .get(&id)
        .filter(|_| {
            rules
                .units
                .get(&u.kind)
                .is_some_and(|d| d.domain == Domain::Air)
        })
        .ok_or("unit is not a based aircraft")?;
    let home = resolve_home(aircraft.base).ok_or("unit is not a based aircraft")?;
    Ok((u, aircraft.base, home))
}
fn target_info(game: &Game, t: &Target) -> Option<(PlayerId, PlotId)> {
    match t {
        Target::Unit(id) => game.units.get(*id).map(|u| (u.owner, u.plot)),
        Target::City(id) => game.cities.get(*id).map(|c| (c.owner, c.plot)),
        Target::District(id) => game
            .districts
            .get(*id)
            .filter(|d| d.fortification.as_ref().is_some_and(|f| f.inner_hp > 0))
            .and_then(|d| Some((game.cities.get(d.city)?.owner, d.plot))),
    }
}
fn patrol_territory_allowed(game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    game.board.get(plot).is_some_and(|tile| {
        tile.owner.is_none_or(|owner| {
            owner == actor || crate::diplomacy::alliance(game, actor, owner).is_some()
        })
    })
}

pub(crate) struct FlightPlan {
    unit: UnitId,
    plot: PlotId,
    aircraft: Aircraft,
    spend_movement: bool,
}

pub(crate) fn prepare_flight(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<FlightPlan, String> {
    let player = game
        .players
        .get(actor)
        .filter(|p| p.alive)
        .ok_or("unknown or eliminated player")?;
    match *cmd {
        Command::Rebase { unit, base } => {
            let (u, current_base, _) = ready_at_base(rules, game, actor, unit)?;
            if let Base::Airstrip(plot) = base
                && !player.visible.contains(&plot)
                && !player
                    .known_plots
                    .get(&plot)
                    .is_some_and(|tile| known_airstrip_site(tile, actor))
            {
                return Err("airstrip is not known as an available base".into());
            }
            let (owner, plot, capacity) = base_info(rules, game, base).ok_or("invalid air base")?;
            if !has_base_access(rules, game, actor, base, owner, plot)
                || occupancy(game, base) >= capacity
                || current_base == base
                || !game.board.distance(u.plot, plot).is_some_and(|distance| {
                    distance <= rules.units[&u.kind].movement.max(0) as u32 * 2
                })
            {
                return Err("rebase capacity, access or range failed".into());
            }
            Ok(FlightPlan {
                unit,
                plot,
                aircraft: Aircraft { base, patrol: None },
                spend_movement: true,
            })
        }
        Command::Patrol { unit, plot } => {
            let (u, base, home) = ready_at_base(rules, game, actor, unit)?;
            let definition = &rules.units[&u.kind];
            if definition.class != UnitClass::AirFighter
                || !player.visible.contains(&plot)
                || !patrol_territory_allowed(game, actor, plot)
                || !game
                    .board
                    .distance(home, plot)
                    .is_some_and(|d| d <= definition.movement.max(0) as u32)
            {
                return Err(
                    "fighter patrol needs a visible owned, neutral or allied destination in range"
                        .into(),
                );
            }
            Ok(FlightPlan {
                unit,
                plot,
                aircraft: Aircraft {
                    base,
                    patrol: Some(plot),
                },
                spend_movement: true,
            })
        }
        Command::ReturnToBase { unit } => {
            let u = game.units.get(unit).ok_or("missing aircraft")?;
            let aircraft = game
                .systems
                .air
                .aircraft
                .get(&unit)
                .filter(|a| u.owner == actor && a.patrol.is_some())
                .ok_or("aircraft is not patrolling")?;
            let base = aircraft.base;
            let plot = accessible_base_plot(rules, game, actor, base)
                .ok_or("aircraft is not patrolling")?;
            Ok(FlightPlan {
                unit,
                plot,
                aircraft: Aircraft { base, patrol: None },
                spend_movement: false,
            })
        }
        _ => unreachable!("flight preparation requires a flight command"),
    }
}

pub(crate) fn apply_flight(rules: &Ruleset, game: &mut Game, plan: FlightPlan) -> Vec<String> {
    let u = game.units.get_mut(plan.unit).unwrap();
    u.mark_activity();
    u.plot = plan.plot;
    if plan.spend_movement {
        u.movement = crate::MovementPoints::ZERO;
    }
    *game.systems.air.aircraft.get_mut(&plan.unit).unwrap() = plan.aircraft;
    complete_operation(rules, game, Vec::new())
}

pub(crate) struct StrikePlan {
    actor: PlayerId,
    unit: UnitId,
    target: Target,
    plot: PlotId,
}

pub(crate) fn prepare_strike(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    target: Target,
) -> Result<StrikePlan, String> {
    let player = game
        .players
        .get(actor)
        .filter(|p| p.alive)
        .ok_or("unknown or eliminated player")?;
    let u = ready(rules, game, actor, unit)?;
    let (owner, plot) = target_info(game, &target).ok_or("missing strike target")?;
    if u.attacks_remaining == 0
        || !crate::systems::is_at_war(game, actor, owner)
        || !player.visible.contains(&plot)
        || !game.board.distance(u.plot, plot).is_some_and(|d| {
            d <= rules.units[&u.kind].range + crate::tactics::range_bonus(rules, game, unit)
        })
        || matches!(target,Target::Unit(id) if !crate::visibility::unit_visible(rules, game, actor, id) || !crate::tactics::support_attack_allowed(rules, game, unit, id))
        || matches!(target, Target::Unit(id) if !combat::strike_target_allowed(rules, game, actor, unit, id))
    {
        return Err("invalid strike target or range".into());
    }
    Ok(StrikePlan {
        actor,
        unit,
        target,
        plot,
    })
}

pub(crate) fn apply_strike(rules: &Ruleset, game: &mut Game, plan: StrikePlan) -> Vec<String> {
    let StrikePlan {
        actor,
        unit,
        target,
        plot,
    } = plan;
    let mut combat_events = Vec::new();
    research_boosts::record(
        game,
        actor,
        ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
    );
    let class = rules.units[&game.units.get(unit).unwrap().kind].class;
    let fighter = class == UnitClass::AirFighter;
    let dogfight = matches!(target, Target::Unit(id) if rules.units[&game.units.get(id).unwrap().kind].domain == Domain::Air);
    // Admission is complete: spend the initiating order even when intercepted or diverted.
    let u = game.units.get_mut(unit).unwrap();
    u.attacks_remaining -= 1;
    u.mark_attack();
    u.movement = crate::MovementPoints::ZERO;
    let interception = intercept(
        rules,
        game,
        actor,
        unit,
        plot,
        if dogfight {
            match target {
                Target::Unit(id) => Some(id),
                _ => None,
            }
        } else {
            None
        },
        &mut combat_events,
    );
    if dogfight && !interception.fighter && game.units.contains(unit) {
        if let Target::Unit(id) = target {
            combat::dogfight(rules, game, unit, id, true, &mut combat_events);
        }
    } else if let Some(u) = game
        .units
        .get(unit)
        .filter(|_| !(fighter && interception.fighter))
    {
        let killer = crate::engine::defeat::Killer::unit(game, unit);
        // Read the defender's current owner after interception and its defeat callbacks.
        let defender_owner = target_info(game, &target).unwrap().0;
        let ctx = crate::tactics::CombatContext {
            opponent: Some(target.into()),
            attacking: true,
            method: if fighter {
                crate::tactics::AttackMethod::AirRanged
            } else {
                crate::tactics::AttackMethod::AirBombard
            },
            from: u.plot,
            to: plot,
        };
        let city_was_zero =
            matches!(target,Target::City(id) if game.cities.get(id).is_some_and(|c|c.hp<=0));
        let opponent_kind = game.players.get(defender_owner).unwrap().kind;
        let stats = crate::query::unit_stats(rules, game, unit).unwrap();
        let diplomacy = match target {
            Target::Unit(_) => combat::diplomatic_strength(game, actor, defender_owner),
            Target::City(_) | Target::District(_) => {
                crate::query::diplomatic_combat_bonus(game, actor, defender_owner)
                    + crate::diplomacy::alliance_combat_bonus(game, actor, defender_owner)
            }
        };
        let target_modifier = match (class, target) {
            (UnitClass::AirFighter, Target::City(_) | Target::District(_)) => -17,
            (UnitClass::AirBomber, Target::Unit(id))
                if rules.units[&game.units.get(id).unwrap().kind].domain == Domain::Land =>
            {
                -17
            }
            _ => 0,
        };
        let attack = if fighter { stats.ranged } else { stats.bombard }
            + target_modifier
            + diplomacy
            + crate::tactics::combat_modifier(rules, game, unit, &ctx);
        let defense = match target {
            Target::Unit(id) => {
                combat::strike_defense(rules, game, id)
                    + combat::diplomatic_strength(game, defender_owner, actor)
                    + crate::tactics::combat_modifier(
                        rules,
                        game,
                        id,
                        &crate::tactics::CombatContext {
                            opponent: Some(crate::engine::AttackTarget::Unit(unit)),
                            attacking: false,
                            ..ctx
                        },
                    )
            }
            Target::City(id) => crate::tactics::city_defense_strength(rules, game, id),
            Target::District(id) => fortifications::district_defense(rules, game, id),
        };
        let rolled_damage = if matches!(target, Target::Unit(id) if rules.units[&game.units.get(id).unwrap().kind].class == UnitClass::Support)
        {
            CombatDamageRoll::Rounded(65)
        } else {
            let roll = roll_damage_base(&mut game.rng.gameplay);
            CombatDamageRoll::from_strengths(attack, defense, roll)
        };
        let damage = rolled_damage.against_unit();
        let defender_lost = matches!(target, Target::Unit(id) if game.units.get(id).is_some_and(|u| u.hp <= damage));
        let location = match target {
            Target::City(_) => crate::diplomacy::BattleLocation::CityCenter {
                target_plot: plot,
                city_owner: defender_owner,
            },
            _ => crate::diplomacy::BattleLocation::Plot(plot),
        };
        crate::diplomacy::record_battle(
            rules,
            game,
            actor,
            defender_owner,
            location,
            false,
            defender_lost,
        );
        match target {
            Target::Unit(id) => {
                game.units.get_mut(id).unwrap().hp -= damage;
                if game.units.get(id).unwrap().hp <= 0 {
                    crate::engine::defeat::resolve(rules, game, id, &killer, &mut combat_events);
                    if fighter {
                        research_boosts::record(
                            game,
                            actor,
                            ResearchEvent::Occurred(Historical::FighterKill),
                        );
                    }
                }
            }
            Target::City(_) | Target::District(_) => {
                let site = match target {
                    Target::City(id) => FortifiedSiteId::City(id),
                    Target::District(id) => FortifiedSiteId::District(id),
                    _ => unreachable!(),
                };
                let outer_defenses_remaining =
                    fortifications::site(rules, game, site).unwrap().remaining;
                let wall_amount = if outer_defenses_remaining > 0 {
                    let roll = roll_damage_base(&mut game.rng.gameplay);
                    Some(CombatDamageRoll::from_strengths(attack, defense, roll))
                } else {
                    None
                };
                fortifications::damage_rolled(
                    rules,
                    game,
                    site,
                    fortifications::Damage {
                        inner_amount: Some(rolled_damage),
                        wall_amount,
                        wall_percent: if fighter { 50 } else { 100 },
                        bypass: false,
                        full_inner: false,
                        melee: false,
                    },
                );
            }
        }
        let context = match target {
            Target::Unit(id) => crate::tactics::Experience::Unit {
                own_strength: attack,
                enemy_strength: defense,
                ranged: true,
                initiated: true,
                defeated_enemy: !game.units.contains(id),
                opponent: opponent_kind,
            },
            Target::District(_) => crate::tactics::Experience::CityAttack {
                reduced_to_zero: false,
                already_zero: false,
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
                    opponent: game.players.get(actor).unwrap().kind,
                },
            );
            crate::tactics::award_experience(game, id, defensive_gain);
        }
        crate::tactics::award_experience(game, unit, gain);
    }
    complete_operation(rules, game, combat_events)
}

pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    if matches!(
        cmd,
        Command::Rebase { .. } | Command::Patrol { .. } | Command::ReturnToBase { .. }
    ) {
        return prepare_flight(rules, game, actor, cmd).map(|_| ());
    }
    if let Command::Strike { unit, target } = *cmd {
        return prepare_strike(rules, game, actor, unit, target).map(|_| ());
    }
    if let Command::Launch {
        launcher,
        device,
        plot,
    } = *cmd
    {
        return prepare_launch(rules, game, actor, launcher, device, plot).map(|_| ());
    }
    game.players
        .get(actor)
        .filter(|p| p.alive)
        .ok_or("unknown or eliminated player")?;
    match cmd {
        Command::Pillage { unit, target } => {
            prepare_pillage(rules, game, actor, *unit, target.clone()).map(|_| ())
        }
        Command::Airlift {
            unit,
            airport,
            plot,
        } => airlift::validate(rules, game, actor, *unit, *airport, *plot),
        Command::CleanFallout { unit } => {
            let u = game.units.get(*unit).ok_or("missing cleanup unit")?;
            if u.owner == actor
                && !u.movement.is_empty()
                && u.charges > 0
                && !crate::tactics::unit_pending(game, *unit)
                && !crate::trade::is_active_trader(game, *unit)
                && crate::engine::workers::capabilities(rules, u).clean_fallout
                && (game.systems.air.fallout.contains_key(&u.plot)
                    || crate::environment::has_fallout(game, u.plot))
                && game
                    .board
                    .get(u.plot)
                    .is_some_and(|p| p.owner == Some(actor))
            {
                Ok(())
            } else {
                Err("cleanup requires charged capable worker on owned fallout".into())
            }
        }
        Command::Rebase { .. } | Command::Patrol { .. } | Command::ReturnToBase { .. } => {
            unreachable!("flight has a prepared operation")
        }
        Command::Strike { .. } => unreachable!("strike has a prepared operation"),
        Command::Launch { .. } => unreachable!("launch has a prepared operation"),
    }
}
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    if let Command::Pillage { unit, target } = &cmd {
        return match prepare_pillage(rules, game, actor, *unit, target.clone()) {
            Ok(plan) => apply_pillage(rules, game, plan),
            Err(error) => vec![error],
        };
    }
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
    if matches!(
        cmd,
        Command::Rebase { .. } | Command::Patrol { .. } | Command::ReturnToBase { .. }
    ) {
        return match prepare_flight(rules, game, actor, &cmd) {
            Ok(plan) => apply_flight(rules, game, plan),
            Err(error) => vec![error],
        };
    }
    if let Command::Strike { unit, target } = cmd {
        return match prepare_strike(rules, game, actor, unit, target) {
            Ok(plan) => apply_strike(rules, game, plan),
            Err(error) => vec![error],
        };
    }
    if let Command::Launch {
        launcher,
        device,
        plot,
    } = cmd
    {
        return match prepare_launch(rules, game, actor, launcher, device, plot) {
            Ok(plan) => apply_launch(rules, game, plan),
            Err(error) => vec![error],
        };
    }
    if let Err(e) = validate(rules, game, actor, &cmd) {
        return vec![e];
    }
    match cmd {
        Command::Pillage { .. } => unreachable!("pillage has a prepared operation"),
        Command::Airlift { .. } => unreachable!("airlift has a prepared operation"),
        Command::Rebase { .. } | Command::Patrol { .. } | Command::ReturnToBase { .. } => {
            unreachable!("flight has a prepared operation")
        }
        Command::Strike { .. } => unreachable!("strike has a prepared operation"),
        Command::Launch { .. } => unreachable!("launch has a prepared operation"),
        Command::CleanFallout { unit } => {
            let plot = game.units.get(unit).unwrap().plot;
            crate::environment::clear_fallout(game, plot);
            game.systems.air.fallout.remove(&plot);
            crate::engine::workers::consume_charge(rules, game, unit);
        }
    }
    complete_operation(rules, game, Vec::new())
}

fn complete_operation(rules: &Ruleset, game: &mut Game, mut events: Vec<String>) -> Vec<String> {
    events.extend(reconcile(rules, game));
    events.push("air operation completed (approximate rules)".into());
    events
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
/// Synchronizes cargo and recalls patrols that lose access to their airspace.
/// Occupied fixed airfields evacuate their planes. City and carrier loss destroys them.
pub fn reconcile(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let airfields: BTreeSet<_> = game
        .systems
        .air
        .aircraft
        .values()
        .filter_map(|a| fixed_airfield(a.base).then_some(a.base))
        .collect();
    let mut occupied_aerodromes = BTreeSet::new();
    for base in airfields {
        if matches!(base, Base::Airstrip(_)) {
            evacuate_base_overflow(rules, game, base);
        } else if let Some((Some(owner), plot, _)) = base_info(rules, game, base)
            && !has_base_access(rules, game, owner, base, Some(owner), plot)
        {
            occupied_aerodromes.insert(base);
            // Occupation affects the based aircraft even when its fighter patrol
            // is currently over a different tile.
            evacuate_base(rules, game, base, Some(plot), None);
        }
    }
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
        let accessible_base = base_info(rules, game, a.base).filter(|&(base_owner, plot, _)| {
            if matches!(a.base, Base::Aerodrome(_)) {
                // An Aerodrome gained during evacuation was already checked
                // as a destination. Neither transition moves surface units.
                owner_access(owner, base_owner) && !occupied_aerodromes.contains(&a.base)
            } else {
                has_base_access(rules, game, owner, a.base, base_owner, plot)
            }
        });
        match accessible_base {
            Some((_, p, capacity)) => {
                let count = occupied.entry(a.base).or_default();
                if *count >= capacity {
                    remove_unit(rules, game, id);
                    e.push("aircraft lost after air base capacity reduction".into());
                    continue;
                }
                *count += 1;
                if a.patrol.is_some_and(|plot| {
                    !patrol_territory_allowed(game, owner, plot)
                        || matches!(a.base, Base::Carrier(_))
                            && !game
                                .board
                                .distance(p, plot)
                                .is_some_and(|d| d <= rules.units[&u.kind].movement.max(0) as u32)
                }) {
                    let u = game.units.get_mut(id).unwrap();
                    u.mark_activity();
                    u.plot = p;
                    game.systems.air.aircraft.get_mut(&id).unwrap().patrol = None;
                } else if a.patrol.is_none() && u.plot != p {
                    // Carried aircraft have not flown: transport does not break their rest.
                    game.units.get_mut(id).unwrap().plot = p;
                }
            }
            None => {
                remove_unit(rules, game, id);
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
            game.systems
                .air
                .aircraft
                .insert(id, Aircraft { base, patrol: None });
        } else {
            remove_unit(rules, game, id);
            e.push("unbased aircraft lost: no available air slot".into())
        }
    }
    e
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let events = reconcile(rules, game);
    settle_arsenal_maintenance(rules, game, actor);
    apply_fallout_damage(rules, game, actor);
    events
}

pub(crate) fn settle_end_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let events = reconcile(rules, game);
    apply_fallout_damage(rules, game, actor);
    events
}

pub(crate) fn settle_arsenal_maintenance(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let maintenance = arsenal_gold_maintenance(rules, game, actor);
    if let Some(p) = game.players.get_mut(actor) {
        p.gold = (i64::from(p.gold) - maintenance).clamp(i64::from(i32::MIN), i64::from(i32::MAX))
            as i32;
    }
}

pub(crate) fn arsenal_gold_maintenance(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    let Some(arsenal) = game.systems.air.arsenals.get(&actor) else {
        return 0;
    };
    let discount: i32 = crate::ordinary_content::active_policy_effects(rules, game, actor)
        .filter_map(|effect| match effect {
            crate::ordinary_content::PolicyEffect::NuclearMaintenanceDiscount(percent) => {
                Some(percent)
            }
            _ => None,
        })
        .sum();
    (i64::from(arsenal.nuclear) * 1400 + i64::from(arsenal.thermonuclear) * 1600)
        * i64::from(100 - discount.clamp(0, 100))
        / 100
}

pub(crate) fn apply_fallout_damage(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let Some(player) = game.players.get(actor) else {
        return;
    };
    let mut affected: Vec<_> = player
        .units
        .iter()
        .copied()
        .filter(|&id| fallout_at(game, game.units.get(id).unwrap().plot))
        .collect();
    affected.sort_unstable();
    for id in affected {
        let u = game.units.get_mut(id).unwrap();
        u.hp -= 50;
        u.recovery_eligible = Some(false);
        if u.hp <= 0 {
            remove_unit(rules, game, id)
        }
    }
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
            for (target, d) in game.districts.iter() {
                if d.fortification.as_ref().is_some_and(|f| f.inner_hp > 0)
                    && p.visible.contains(&d.plot)
                {
                    out.push(Command::Strike {
                        unit,
                        target: Target::District(target),
                    });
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
    // Strategic targets use the same actor-known adapter as policy discovery.
    if let Ok(o) = crate::visibility::observe_with_rules(rules, game, actor) {
        out.extend(pillage::action_options(rules, &o));
    }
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
        let (_, p, n) = base_info(rules, game, a.base).ok_or("aircraft references invalid base")?;
        if rules.units[&u.kind].domain != Domain::Air
            || !base_access(rules, game, u.owner, a.base)
            || occupancy(game, a.base) > n
            || a.patrol.unwrap_or(p) != u.plot
        {
            return Err("invalid aircraft basing or capacity".into());
        }
        // Validate the patrol's structure here. Reconciliation enforces current
        // ownership and alliance access, which may change during settlement.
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

fn intact_airstrip(tile: &Plot) -> bool {
    tile.improvement
        .as_ref()
        .is_some_and(|i| i.kind == "airstrip" && !i.pillaged)
}

pub(crate) fn known_airstrip_site(tile: &Plot, actor: PlayerId) -> bool {
    tile.owner.is_none_or(|owner| owner == actor) && intact_airstrip(tile)
}

/// Only remembered/observed actor-known base identities are permission candidates.
fn known_bases(rules: &Ruleset, o: &crate::visibility::Observation) -> Vec<(Base, PlotId)> {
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
            .filter(|(_, t)| known_airstrip_site(t, o.player_id))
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
    bases
}

/// Bounded UI permission profile: current eligibility and free slots for known
/// destinations are public; hidden occupant identities and unknown bases are not.
pub(crate) fn rebase_permissions(
    rules: &Ruleset,
    game: &Game,
    o: &crate::visibility::Observation,
    access_index: &BaseAccessIndex<'_>,
) -> BTreeMap<UnitId, Vec<Base>> {
    let ready_planes: Vec<_> = o
        .air
        .aircraft
        .keys()
        .filter_map(|id| {
            ready_with_access(rules, game, o.player_id, *id, |base| {
                let (owner, plot, _) = base_info(rules, game, base)?;
                access_index.allows(base, owner, plot).then_some(plot)
            })
            .ok()
            .map(|(u, _, _)| (*id, u))
        })
        .collect();
    if !o.player.alive || ready_planes.is_empty() {
        return BTreeMap::new();
    }
    let mut occupied = BTreeMap::<Base, usize>::new();
    for aircraft in game.systems.air.aircraft.values() {
        *occupied.entry(aircraft.base).or_default() += 1;
    }
    let candidates: Vec<_> = known_bases(rules, o)
        .into_iter()
        .filter_map(|(base, _)| {
            let (owner, plot, capacity) = base_info(rules, game, base)?;
            (occupied.get(&base).copied().unwrap_or(0) < capacity
                && access_index.allows(base, owner, plot))
            .then_some((base, plot))
        })
        .collect();
    ready_planes
        .into_iter()
        .filter_map(|(id, u)| {
            let granted: Vec<_> = candidates
                .iter()
                .filter_map(|(base, plot)| {
                    (game.systems.air.aircraft[&id].base != *base
                        && game.board.distance(u.plot, *plot).is_some_and(|distance| {
                            distance <= rules.units[&u.kind].movement.max(0) as u32 * 2
                        }))
                    .then_some(*base)
                })
                .collect();
            (!granted.is_empty()).then_some((id, granted))
        })
        .collect()
}

fn patrol_territory_allowed_observed(o: &crate::visibility::Observation, plot: PlotId) -> bool {
    o.known_tiles.get(&plot).is_some_and(|tile| {
        tile.owner.is_none_or(|owner| {
            owner == o.player_id
                || o.known_players
                    .get(&owner)
                    .is_some_and(|p| p.alive && !p.at_war)
                    && o.domains
                        .diplomacy
                        .as_ref()
                        .and_then(|view| view.alliances.get(&Diplomacy::key(o.player_id, owner)))
                        .is_some_and(|alliance| alliance.until > o.turn)
        })
    })
}

fn observed_home_clear(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
    base: Base,
    plot: PlotId,
) -> bool {
    let neutral = matches!(base, Base::Airstrip(id) if o.known_tiles[&id].owner.is_none());
    !fixed_airfield(base)
        || !o.units.iter().any(|(_, unit)| {
            unit.plot == plot
                && unit.hp > 0
                && (neutral || !unit.embarked)
                && blocking_surface_unit(rules, &unit.kind)
                && o.known_players.get(&unit.owner).is_some_and(|p| p.at_war)
        })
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
    // Rebase uses published grants. Only a ready fighter's Patrol choices need
    // remembered base locations; keep other air orders independent of discovery.
    let mut bases: Option<Vec<(Base, PlotId)>> = None;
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
                known.extend(
                    o.domains
                        .air_rebase
                        .as_ref()
                        .and_then(|grants| grants.get(id))
                        .into_iter()
                        .flatten()
                        .map(|base| Command::Rebase {
                            unit: *id,
                            base: *base,
                        }),
                );
                if d.class == UnitClass::AirFighter
                    && let Some((base, home)) = bases
                        .get_or_insert_with(|| known_bases(rules, o))
                        .iter()
                        .find(|(b, _)| *b == aircraft.base)
                    && observed_home_clear(rules, o, *base, *home)
                {
                    known.extend(
                        o.visible
                            .iter()
                            .filter(|p| {
                                patrol_territory_allowed_observed(o, **p)
                                    && distance(o, *home, **p)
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
                                        !matches!(
                                            d.class,
                                            UnitClass::Civilian | UnitClass::Religious
                                        ) && combat::strike_target_allowed_observed(
                                            rules, o, *id, *target,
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
                    if let Some(tactics) = &o.domains.tactics {
                        conditional.extend(
                            tactics
                                .fortified_sites
                                .iter()
                                .filter(|(_, site)| {
                                    site.inner_hp > 0
                                        && o.known_players
                                            .get(&site.owner)
                                            .is_some_and(|p| p.at_war)
                                        && distance(o, u.plot, site.plot)
                                            .is_some_and(|n| n <= range)
                                })
                                .map(|(target, _)| Command::Strike {
                                    unit: *id,
                                    target: Target::District(*target),
                                }),
                        );
                    }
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
            && crate::engine::workers::capabilities(rules, u).clean_fallout
            && o.worker
                .as_ref()
                .is_some_and(|facts| facts.ready_units.contains(id))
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
    let bombing = pillage::action_options(rules, o);
    if !bombing.is_empty() {
        out.push(Family {
            availability: Availability::Conditional {
                reason: "Concealed occupants or interception may abort strategic bombing".into(),
            },
            resolves: Vec::new(),
            choices: ActionFamily::Air(bombing),
        });
    }
    let airlifts = airlift::action_options(rules, o);
    if !airlifts.is_empty() {
        out.push(Family {
            availability: Availability::Conditional {
                reason: "Airlift can spend movement even when a defended landing or concealed obstruction prevents relocation"
                    .into(),
            },
            resolves: Vec::new(),
            choices: ActionFamily::Air(airlifts),
        });
    }
    out
}

/// Record the base plots before captured infrastructure can change or disappear.
pub(crate) fn city_transfer_bases(game: &Game, city: CityId) -> BTreeMap<Base, PlotId> {
    if game.systems.air.aircraft.is_empty() {
        return BTreeMap::new();
    }
    let city = game.cities.get(city).unwrap();
    city.districts
        .iter()
        .filter_map(|&id| {
            game.districts
                .get(id)
                .filter(|district| district.kind == "aerodrome")
                .map(|district| (Base::Aerodrome(id), district.plot))
        })
        .chain(
            city.territory
                .iter()
                .copied()
                .filter(|&plot| game.board.get(plot).is_some_and(intact_airstrip))
                .map(|plot| (Base::Airstrip(plot), plot)),
        )
        .collect()
}

pub(crate) fn evacuate_transferred_bases(
    rules: &Ruleset,
    game: &mut Game,
    bases: BTreeMap<Base, PlotId>,
) {
    for (base, origin) in bases {
        // Check access after ownership changes. Capacity enforcement belongs to
        // ordinary reconciliation and pillage, not to the transfer itself.
        evacuate_base(rules, game, base, Some(origin), None);
    }
}

/// Pillaged bases evacuate aircraft to the nearest accessible slot within rebase
/// range. Stable aircraft/base order resolves ties; carrier loss is separate.
pub(crate) fn scatter_pillaged_base(rules: &Ruleset, game: &mut Game, base: Base) {
    if !fixed_airfield(base) {
        return;
    }
    evacuate_base_overflow(rules, game, base);
}

fn evacuate_base_overflow(rules: &Ruleset, game: &mut Game, base: Base) {
    let capacity = base_info(rules, game, base).map_or(0, |(_, _, capacity)| capacity);
    let origin = match base {
        Base::Aerodrome(id) => game.districts.get(id).map(|d| d.plot),
        Base::Airstrip(plot) => Some(plot),
        _ => None,
    };
    evacuate_base(rules, game, base, origin, Some(capacity));
}

fn evacuate_base(
    rules: &Ruleset,
    game: &mut Game,
    base: Base,
    origin: Option<PlotId>,
    retained_capacity: Option<usize>,
) {
    let aircraft: Vec<_> = game
        .systems
        .air
        .aircraft
        .iter()
        .filter(|(_, a)| a.base == base)
        .map(|(id, _)| *id)
        .collect();
    let mut retained = 0;
    for id in aircraft {
        let accessible = game
            .units
            .get(id)
            .is_some_and(|u| base_access(rules, game, u.owner, base));
        if accessible && retained_capacity.is_none_or(|capacity| retained < capacity) {
            retained += 1;
            continue;
        }
        let Some(u) = game.units.get(id) else {
            continue;
        };
        let (owner, from, range) = (
            u.owner,
            origin.unwrap_or(u.plot),
            rules.units[&u.kind].movement.max(0) as u32 * 2,
        );
        let destination = bases(rules, game, owner)
            .into_iter()
            .filter_map(|b| {
                let (_, plot, capacity) = base_info(rules, game, b)?;
                let distance = game.board.distance(from, plot)?;
                (b != base && occupancy(game, b) < capacity && distance <= range)
                    .then_some((distance, b, plot))
            })
            .min();
        if let Some((_, destination, plot)) = destination {
            let u = game.units.get_mut(id).unwrap();
            u.mark_activity();
            u.plot = plot;
            u.movement = crate::MovementPoints::ZERO;
            let a = game.systems.air.aircraft.get_mut(&id).unwrap();
            a.base = destination;
            a.patrol = None;
        } else {
            remove_unit(rules, game, id);
        }
    }
}
