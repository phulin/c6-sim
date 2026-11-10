//! Explicit approximate tactical choices; no native game dependency.
use crate::{
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TacticsState {
    pub units: BTreeMap<UnitId, UnitTactics>,
    pub city_attacks: BTreeSet<CityId>,
    pub pillaged_buildings: BTreeMap<DistrictId, BTreeSet<String>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnitTactics {
    pub formation: u8,
    pub escort: Option<UnitId>,
}
impl Default for UnitTactics {
    fn default() -> Self {
        Self {
            formation: 1,
            escort: None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PillageTarget {
    Improvement,
    Route,
    District,
    Building(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Pillage { unit: UnitId, target: PillageTarget },
    Repair { unit: UnitId, target: PillageTarget },
    CityRangedAttack { city: CityId, target: UnitId },
    CaptureCivilian { unit: UnitId, target: UnitId },
    FormFormation { unit: UnitId, other: UnitId },
    LinkEscort { military: UnitId, civilian: UnitId },
    UnlinkEscort { unit: UnitId },
    Promote { unit: UnitId, promotion: String },
}
fn military(rules: &Ruleset, u: &Unit) -> bool {
    rules.units.get(&u.kind).is_some_and(|d| {
        d.melee > 0
            && !matches!(
                d.class,
                UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
            )
    })
}
fn civilian(rules: &Ruleset, u: &Unit) -> bool {
    rules
        .units
        .get(&u.kind)
        .is_some_and(|d| d.class == UnitClass::Civilian)
}
pub fn formation(game: &Game, id: UnitId) -> u8 {
    game.systems
        .tactics
        .units
        .get(&id)
        .map_or(1, |s| s.formation)
}
pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    let p = game.players.get(actor).ok_or("unknown player")?;
    if !p.alive {
        return Err("player eliminated".into());
    }
    let own = |id| game.units.get(id).filter(|u| u.owner == actor && u.hp > 0);
    let ready = |id| own(id).filter(|u| u.movement > 0);
    let valid = match cmd {
        Command::Pillage { unit, target } | Command::Repair { unit, target } => ready(*unit)
            .is_some_and(|u| {
                let repair = matches!(cmd, Command::Repair { .. });
                let Some(tile) = game.board.get(u.plot) else {
                    return false;
                };
                if repair {
                    if !rules.units.get(&u.kind).is_some_and(|d| d.can_improve)
                        || u.charges == 0
                        || tile.owner != Some(actor)
                    {
                        return false;
                    }
                } else if !military(rules, u)
                    || u.embarked
                    || tile
                        .owner
                        .is_none_or(|o| !crate::systems::is_at_war(game, actor, o))
                {
                    return false;
                }
                match target {
                    PillageTarget::Improvement => tile
                        .improvement
                        .as_ref()
                        .is_some_and(|i| i.pillaged == repair),
                    PillageTarget::Route => tile.road > 0 && tile.pillaged == repair,
                    PillageTarget::District => tile
                        .district
                        .and_then(|d| game.districts.get(d))
                        .is_some_and(|d| {
                            d.kind != "city_center"
                                && d.pillaged == repair
                                && (repair || d.buildings.is_empty())
                        }),
                    PillageTarget::Building(k) => tile.district.is_some_and(|id| {
                        if repair {
                            game.systems
                                .tactics
                                .pillaged_buildings
                                .get(&id)
                                .is_some_and(|s| s.contains(k))
                        } else {
                            game.districts
                                .get(id)
                                .is_some_and(|d| !d.pillaged && d.buildings.contains(k))
                        }
                    }),
                }
            }),
        Command::CityRangedAttack { city, target } => game.cities.get(*city).is_some_and(|c| {
            c.owner == actor
                && c.walls > 0
                && !game.systems.tactics.city_attacks.contains(city)
                && game.units.get(*target).is_some_and(|u| {
                    military(rules, u)
                        && p.visible.contains(&u.plot)
                        && crate::systems::is_at_war(game, actor, u.owner)
                        && game.board.distance(c.plot, u.plot).is_some_and(|d| d <= 2)
                })
        }),
        Command::CaptureCivilian { unit, target } => ready(*unit).is_some_and(|u| {
            military(rules, u)
                && !u.embarked
                && escort(game, *unit).is_none()
                && game.units.get(*target).is_some_and(|v| {
                    civilian(rules, v)
                        && p.visible.contains(&v.plot)
                        && crate::systems::is_at_war(game, actor, v.owner)
                        && game.board.distance(u.plot, v.plot).is_some_and(|d| d <= 1)
                        && !game.units.iter().any(|(id, w)| {
                            id != *unit
                                && w.plot == v.plot
                                && (military(rules, w) || w.owner == actor && civilian(rules, w))
                        })
                        && game.board.get(v.plot).is_some_and(|t| {
                            t.city.is_none()
                                && t.terrain != Terrain::Mountain
                                && rules.units[&u.kind].domain
                                    == if matches!(t.terrain, Terrain::Coast | Terrain::Ocean) {
                                        Domain::Sea
                                    } else {
                                        Domain::Land
                                    }
                        })
                })
        }),
        Command::FormFormation { unit, other } => {
            unit != other
                && ready(*unit).is_some_and(|u| {
                    military(rules, u)
                        && rules.units[&u.kind].domain != Domain::Air
                        && ready(*other).is_some_and(|v| {
                            v.kind == u.kind
                                && game.board.distance(u.plot, v.plot).is_some_and(|d| d <= 1)
                                && formation(game, *unit) + formation(game, *other) <= 3
                        })
                        && p.civics.contains(
                            if formation(game, *unit) + formation(game, *other) == 2 {
                                "nationalism"
                            } else {
                                "mobilization"
                            },
                        )
                })
        }
        Command::LinkEscort {
            military: m,
            civilian: c,
        } => {
            m != c
                && own(*m).is_some_and(|u| {
                    military(rules, u)
                        && own(*c).is_some_and(|v| civilian(rules, v) && u.plot == v.plot)
                        && escort(game, *m).is_none()
                        && escort(game, *c).is_none()
                })
        }
        Command::UnlinkEscort { unit } => own(*unit).is_some() && escort(game, *unit).is_some(),
        Command::Promote { unit, promotion } => ready(*unit).is_some_and(|u| {
            u.experience >= 15 * (u.promotions.len() as u32 + 1)
                && promotion_choices(rules, u).contains(&promotion.as_str())
                && !u.promotions.contains(promotion)
        }),
    };
    if valid {
        Ok(())
    } else {
        Err("tactical prerequisites unmet".into())
    }
}
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    if let Err(e) = validate(rules, game, actor, &cmd) {
        return vec![e];
    }
    let mut events = vec![];
    let repair = matches!(cmd, Command::Repair { .. });
    match cmd {
        Command::Pillage { unit, target } | Command::Repair { unit, target } => {
            let plot = game.units.get(unit).unwrap().plot;
            let district = game.board.get(plot).unwrap().district;
            let kind = match &target {
                PillageTarget::Improvement => game
                    .board
                    .get(plot)
                    .unwrap()
                    .improvement
                    .as_ref()
                    .unwrap()
                    .kind
                    .clone(),
                PillageTarget::District | PillageTarget::Building(_) => {
                    game.districts.get(district.unwrap()).unwrap().kind.clone()
                }
                PillageTarget::Route => "route".into(),
            };
            let kind = rules
                .unique_content
                .get(&kind)
                .and_then(|u| u.replaces.as_deref())
                .unwrap_or(&kind)
                .to_owned();
            match target {
                PillageTarget::Improvement => {
                    game.board
                        .get_mut(plot)
                        .unwrap()
                        .improvement
                        .as_mut()
                        .unwrap()
                        .pillaged = !repair
                }
                PillageTarget::Route => game.board.get_mut(plot).unwrap().pillaged = !repair,
                PillageTarget::District => {
                    game.districts.get_mut(district.unwrap()).unwrap().pillaged = !repair
                }
                PillageTarget::Building(k) => {
                    let id = district.unwrap();
                    if repair {
                        game.systems
                            .tactics
                            .pillaged_buildings
                            .entry(id)
                            .or_default()
                            .remove(&k);
                        game.districts.get_mut(id).unwrap().buildings.insert(k);
                    } else {
                        game.districts.get_mut(id).unwrap().buildings.remove(&k);
                        game.systems
                            .tactics
                            .pillaged_buildings
                            .entry(id)
                            .or_default()
                            .insert(k);
                    }
                }
            }
            let u = game.units.get_mut(unit).unwrap();
            if repair {
                u.movement = 0;
            } else {
                u.movement = (u.movement
                    - if u.promotions.contains("depredation") {
                        1
                    } else {
                        3
                    })
                .max(0);
            }
            if !repair {
                let amount = 2500 + game.players.get(actor).unwrap().era as i32 * 500;
                match kind.as_str() {
                    "farm" | "pasture" | "fishing_boats" => {
                        game.units.get_mut(unit).unwrap().hp =
                            (game.units.get(unit).unwrap().hp + 50).min(100)
                    }
                    "campus" => game.players.get_mut(actor).unwrap().science_progress += amount,
                    "theater_square" => {
                        game.players.get_mut(actor).unwrap().culture_progress += amount
                    }
                    "holy_site" => game.players.get_mut(actor).unwrap().faith += amount,
                    "route" => {}
                    _ => game.players.get_mut(actor).unwrap().gold += amount,
                }
            }
        }
        Command::CaptureCivilian { unit, target } => {
            let plot = game.units.get(target).unwrap().plot;
            capture(rules, game, actor, target);
            let u = game.units.get_mut(unit).unwrap();
            u.plot = plot;
            u.movement = 0;
            events.extend(on_unit_enter(rules, game, unit));
        }
        Command::CityRangedAttack { city, target } => {
            let c = game.cities.get(city).unwrap();
            let garrison = game
                .units
                .iter()
                .filter(|(_, u)| u.owner == actor && u.plot == c.plot)
                .filter_map(|(_, u)| rules.units.get(&u.kind))
                .map(|d| d.melee / 5)
                .max()
                .unwrap_or(0);
            let strength = game
                .players
                .get(actor)
                .unwrap()
                .units
                .iter()
                .filter_map(|id| game.units.get(*id))
                .filter_map(|u| rules.units.get(&u.kind))
                .map(|d| d.ranged)
                .max()
                .unwrap_or(0)
                .max(20)
                + garrison;
            let defender = game.units.get(target).unwrap();
            let defense = rules.units[&defender.kind].melee
                + combat_bonus(rules, game, target, None, false, true);
            let roll = game.rng.gameplay.below(11).unwrap() as i32 - 5;
            let damage =
                ((30.0 * ((strength - defense) as f64 * 0.04).exp()) as i32 + roll).clamp(1, 100);
            game.units.get_mut(target).unwrap().hp -= damage;
            if game.units.get(target).unwrap().hp <= 0 {
                remove_unit(game, target)
            }
            game.systems.tactics.city_attacks.insert(city);
        }
        Command::FormFormation { unit, other } => {
            let n = formation(game, unit) + formation(game, other);
            let source = game.units.get(other).unwrap().clone();
            let dest = game.units.get_mut(unit).unwrap();
            dest.promotions.extend(source.promotions);
            dest.experience = dest.experience.max(source.experience);
            dest.hp = dest.hp.max(source.hp);
            dest.movement = 0;
            unlink(game, unit);
            remove_unit(game, other);
            game.systems
                .tactics
                .units
                .entry(unit)
                .or_default()
                .formation = n;
        }
        Command::LinkEscort { military, civilian } => {
            game.systems
                .tactics
                .units
                .entry(military)
                .or_default()
                .escort = Some(civilian);
            game.systems
                .tactics
                .units
                .entry(civilian)
                .or_default()
                .escort = Some(military);
        }
        Command::UnlinkEscort { unit } => unlink(game, unit),
        Command::Promote { unit, promotion } => {
            let u = game.units.get_mut(unit).unwrap();
            u.promotions.insert(promotion);
            u.hp = (u.hp + 50).min(100);
            u.movement = 0;
            crate::research_boosts::record(
                game,
                actor,
                crate::research_boosts::Event::Occurred(
                    crate::research_boosts::Historical::UnitPromoted,
                ),
            );
        }
    }
    cleanup(game);
    events.push("tactical action completed".into());
    events
}
fn capture(_rules: &Ruleset, game: &mut Game, actor: PlayerId, id: UnitId) {
    unlink(game, id);
    let u = game.units.get_mut(id).unwrap();
    let old = u.owner;
    u.owner = actor;
    u.movement = 0;
    u.asleep = false;
    u.fortified = false;
    game.players
        .get_mut(old)
        .unwrap()
        .units
        .retain(|&i| i != id);
    game.players.get_mut(actor).unwrap().units.push(id);
}
pub fn on_unit_enter(rules: &Ruleset, game: &mut Game, id: UnitId) -> Vec<String> {
    let Some(u) = game.units.get(id) else {
        return vec![];
    };
    if !military(rules, u) || u.embarked {
        return vec![];
    }
    let (actor, plot) = (u.owner, u.plot);
    let mut events = vec![];
    if game
        .players
        .get(actor)
        .is_some_and(|p| p.kind != PlayerKind::Barbarian)
        && game.world.camps.remove(&plot).is_some()
    {
        game.players.get_mut(actor).unwrap().gold += 5000;
        game.players.get_mut(actor).unwrap().era_score += 2;
        game.units.get_mut(id).unwrap().movement = 0;
        crate::research_boosts::record(
            game,
            actor,
            crate::research_boosts::Event::Occurred(
                crate::research_boosts::Historical::CampCleared,
            ),
        );
        events.push("barbarian camp cleared".into());
    }
    let targets: Vec<_> = game
        .units
        .iter()
        .filter(|(_, v)| {
            v.plot == plot && civilian(rules, v) && crate::systems::is_at_war(game, actor, v.owner)
        })
        .map(|(id, _)| id)
        .collect();
    for target in targets {
        if game
            .units
            .iter()
            .any(|(_, u)| u.owner == actor && u.plot == plot && civilian(rules, u))
        {
            remove_unit(game, target);
            events.push("hostile civilian removed: civilian slot occupied".into());
        } else {
            capture(rules, game, actor, target);
            events.push("civilian captured".into());
        }
    }
    events
}
fn remove_unit(game: &mut Game, id: UnitId) {
    unlink(game, id);
    if let Some(u) = game.units.remove(id) {
        game.players
            .get_mut(u.owner)
            .unwrap()
            .units
            .retain(|&i| i != id);
    }
    game.systems.tactics.units.remove(&id);
}
pub fn escort(game: &Game, id: UnitId) -> Option<UnitId> {
    game.systems.tactics.units.get(&id).and_then(|s| s.escort)
}
fn unlink(game: &mut Game, id: UnitId) {
    if let Some(other) = escort(game, id)
        && let Some(s) = game.systems.tactics.units.get_mut(&other)
    {
        s.escort = None;
    }
    if let Some(s) = game.systems.tactics.units.get_mut(&id) {
        s.escort = None;
    }
}
pub fn cleanup(game: &mut Game) {
    game.systems
        .tactics
        .units
        .retain(|id, _| game.units.contains(*id));
    let invalid: Vec<_> = game
        .systems
        .tactics
        .units
        .iter()
        .filter_map(|(&id, s)| {
            s.escort
                .filter(|&other| {
                    game.units
                        .get(id)
                        .zip(game.units.get(other))
                        .is_none_or(|(u, v)| u.owner != v.owner || u.plot != v.plot)
                })
                .map(|_| id)
        })
        .collect();
    for id in invalid {
        unlink(game, id)
    }
    game.systems
        .tactics
        .city_attacks
        .retain(|id| game.cities.contains(*id));
    game.systems
        .tactics
        .pillaged_buildings
        .retain(|id, _| game.districts.contains(*id));
}
pub fn on_player_turn(_rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    game.systems
        .tactics
        .city_attacks
        .retain(|id| game.cities.get(*id).is_some_and(|c| c.owner != actor));
    cleanup(game);
}
pub fn promotion_choices(rules: &Ruleset, u: &Unit) -> Vec<&'static str> {
    use UnitClass::*;
    match rules.units.get(&u.kind).map(|d| d.class) {
        Some(Melee) => vec!["battlecry", "tortoise"],
        Some(Ranged) => vec!["volley", "garrison"],
        Some(AntiCavalry) => vec!["echelon", "thrust"],
        Some(LightCavalry) => vec!["coursers", "depredation"],
        Some(HeavyCavalry) => vec!["charge", "barding"],
        Some(Siege) => vec!["grape_shot", "crew_weapons"],
        Some(Recon) => vec!["ranger", "alpine"],
        Some(NavalMelee) => vec!["helmsman", "embolon"],
        Some(NavalRanged) => vec!["line_of_battle", "bombardment"],
        Some(NavalRaider) => vec!["boarding", "homing_torpedoes"],
        Some(AirFighter) => vec!["dogfighting", "strafe"],
        Some(AirBomber) => vec!["box_formation", "evasive_maneuvers"],
        _ => vec![],
    }
}
pub fn combat_bonus(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    opponent: Option<UnitId>,
    attacking: bool,
    ranged: bool,
) -> i32 {
    let Some(u) = game.units.get(id) else {
        return 0;
    };
    let enemy = opponent
        .and_then(|i| game.units.get(i))
        .and_then(|v| rules.units.get(&v.kind))
        .map(|d| d.class);
    let mut bonus = match formation(game, id) {
        2 => 10,
        3 => 17,
        _ => 0,
    };
    for k in &u.promotions {
        bonus += match k.as_str() {
            "battlecry"
                if matches!(
                    enemy,
                    Some(UnitClass::Melee | UnitClass::Ranged | UnitClass::AntiCavalry)
                ) =>
            {
                7
            }
            "tortoise" | "barding" | "crew_weapons" if !attacking && ranged => 10,
            "volley" if attacking && opponent.is_some() => 5,
            "garrison"
                if game
                    .board
                    .get(u.plot)
                    .is_some_and(|p| p.district.is_some() || p.city.is_some()) =>
            {
                10
            }
            "echelon"
                if matches!(
                    enemy,
                    Some(UnitClass::LightCavalry | UnitClass::HeavyCavalry)
                ) =>
            {
                5
            }
            "thrust" if matches!(enemy, Some(UnitClass::Melee)) => 10,
            "coursers"
                if attacking && matches!(enemy, Some(UnitClass::Ranged | UnitClass::Siege)) =>
            {
                5
            }
            "charge"
                if attacking
                    && opponent
                        .and_then(|id| game.units.get(id))
                        .is_some_and(|u| u.fortified) =>
            {
                10
            }
            "grape_shot" if attacking && opponent.is_some() => 7,
            "embolon"
                if matches!(
                    enemy,
                    Some(UnitClass::NavalMelee | UnitClass::NavalRanged | UnitClass::NavalRaider)
                ) =>
            {
                7
            }
            "line_of_battle" if opponent.is_some() => 7,
            "bombardment" if attacking && opponent.is_none() => 7,
            "boarding" if attacking && opponent.is_some() => 7,
            "homing_torpedoes"
                if matches!(enemy, Some(UnitClass::NavalMelee | UnitClass::NavalRanged)) =>
            {
                10
            }
            "dogfighting"
                if matches!(enemy, Some(UnitClass::AirFighter | UnitClass::AirBomber)) =>
            {
                7
            }
            "strafe" if attacking && opponent.is_some() => 5,
            "box_formation" if !attacking => 7,
            "evasive_maneuvers" if !attacking => 7,
            _ => 0,
        };
    }
    bonus
}
pub fn movement_bonus(_rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    game.units
        .get(id)
        .map_or(0, |u| i32::from(u.promotions.contains("helmsman")))
}
pub fn range_bonus(_rules: &Ruleset, _game: &Game, _id: UnitId) -> u32 {
    0
}
pub fn terrain_movement_cost(game: &Game, id: UnitId, to: PlotId, base: i32) -> i32 {
    let Some(u) = game.units.get(id) else {
        return base;
    };
    let Some(p) = game.board.get(to) else {
        return base;
    };
    if u.promotions.contains("ranger")
        && matches!(p.feature, Some(Feature::Woods | Feature::Rainforest))
        || u.promotions.contains("alpine") && p.hills
    {
        1
    } else {
        base
    }
}
pub fn escort_destination(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
) -> Result<Option<UnitId>, String> {
    let Some(other) = escort(game, id) else {
        return Ok(None);
    };
    let v = game.units.get(other).ok_or("missing escort")?;
    if v.movement <= 0 || !crate::query::can_enter(rules, game, other, to) {
        return Err("escort cannot enter destination".into());
    }
    Ok(Some(other))
}
pub fn move_escort(rules: &Ruleset, game: &mut Game, other: UnitId, to: PlotId, cost: i32) {
    let water = game
        .board
        .get(to)
        .is_some_and(|p| matches!(p.terrain, Terrain::Coast | Terrain::Ocean));
    if let Some(v) = game.units.get_mut(other) {
        v.plot = to;
        v.embarked = water
            && rules
                .units
                .get(&v.kind)
                .is_some_and(|d| d.domain == Domain::Land);
        v.movement = (v.movement - cost).max(0);
        v.asleep = false;
        v.fortified = false;
    }
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out = vec![];
    for &unit in &p.units {
        let Some(u) = game.units.get(unit) else {
            continue;
        };
        let mut targets = vec![
            PillageTarget::Improvement,
            PillageTarget::Route,
            PillageTarget::District,
        ];
        if let Some(d) = game.board.get(u.plot).and_then(|p| p.district) {
            if let Some(district) = game.districts.get(d) {
                targets.extend(
                    district
                        .buildings
                        .iter()
                        .cloned()
                        .map(PillageTarget::Building),
                );
            }
            if let Some(s) = game.systems.tactics.pillaged_buildings.get(&d) {
                targets.extend(s.iter().cloned().map(PillageTarget::Building));
            }
        }
        for target in targets {
            out.push(Command::Pillage {
                unit,
                target: target.clone(),
            });
            out.push(Command::Repair { unit, target });
        }
        out.push(Command::UnlinkEscort { unit });
        for promotion in promotion_choices(rules, u) {
            out.push(Command::Promote {
                unit,
                promotion: promotion.into(),
            });
        }
        for &other in &p.units {
            out.push(Command::FormFormation { unit, other });
            out.push(Command::LinkEscort {
                military: unit,
                civilian: other,
            });
        }
        for (target, v) in game.units.iter() {
            if p.visible.contains(&v.plot) {
                out.push(Command::CaptureCivilian { unit, target });
            }
        }
    }
    for &city in &p.cities {
        for (target, v) in game.units.iter() {
            if p.visible.contains(&v.plot) {
                out.push(Command::CityRangedAttack { city, target });
            }
        }
    }
    out.retain(|c| validate(rules, game, actor, c).is_ok());
    out
}

/// Structural checks for imported typed tactical state; never draws randomness.
pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (&id, state) in &game.systems.tactics.units {
        let unit = game
            .units
            .get(id)
            .ok_or("tactics references missing unit")?;
        if !(1..=3).contains(&state.formation)
            || state.formation > 1
                && (!military(rules, unit) || rules.units[&unit.kind].domain == Domain::Air)
        {
            return Err("invalid military formation".into());
        }
        if let Some(other) = state.escort {
            let companion = game.units.get(other).ok_or("missing escort companion")?;
            if id == other
                || unit.owner != companion.owner
                || unit.plot != companion.plot
                || escort(game, other) != Some(id)
                || !(military(rules, unit) && civilian(rules, companion)
                    || civilian(rules, unit) && military(rules, companion))
            {
                return Err("invalid reciprocal escort".into());
            }
        }
    }
    if game
        .systems
        .tactics
        .city_attacks
        .iter()
        .any(|id| !game.cities.contains(*id))
    {
        return Err("city attack references missing city".into());
    }
    for (&id, buildings) in &game.systems.tactics.pillaged_buildings {
        let district = game
            .districts
            .get(id)
            .ok_or("pillaged buildings reference missing district")?;
        for kind in buildings {
            let building = rules
                .buildings
                .get(kind)
                .ok_or("unknown pillaged building")?;
            let family = rules
                .unique_content
                .get(&district.kind)
                .and_then(|u| u.replaces.as_deref())
                .unwrap_or(&district.kind);
            if district.buildings.contains(kind) || building.district != family {
                return Err("invalid pillaged building membership".into());
            }
        }
    }
    Ok(())
}
