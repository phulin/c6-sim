//! Explicit civilization decisions. Validation never spends charges or chooses player policy.
use super::{
    complete::Event,
    traits::{Trait, has},
};
use crate::{ids::*, model::*, rules::*};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    RushDistrict {
        unit: UnitId,
        city: CityId,
    },
    RushWonder {
        unit: UnitId,
        city: CityId,
    },
    ConvertBarbarians {
        unit: UnitId,
    },
    CreateInfrastructure {
        unit: UnitId,
        kind: String,
        plot: PlotId,
    },
    PlantWoods {
        unit: UnitId,
    },
    RetireGeneral {
        unit: UnitId,
        target: Option<UnitId>,
    },
}
pub fn validate(r: &Ruleset, g: &Game, actor: PlayerId, cmd: &Command) -> Result<(), String> {
    let p = g.players.get(actor).ok_or("unknown player")?;
    let unit = |id| {
        g.units
            .get(id)
            .filter(|u| u.owner == actor && u.hp > 0 && !u.movement.is_empty())
    };
    match cmd {
        Command::RushDistrict { unit: id, city } | Command::RushWonder { unit: id, city } => {
            let u = unit(*id).ok_or("unit not ready")?;
            let c = g
                .cities
                .get(*city)
                .filter(|c| c.owner == actor)
                .ok_or("city not owned")?;
            if u.kind != "builder" || u.charges == 0 {
                return Err("a Builder charge is required".into());
            }
            if !c.territory.contains(&u.plot) {
                return Err("Builder must be in target city territory".into());
            }
            let item = c
                .production
                .as_ref()
                .ok_or("city has no construction to rush")?;
            crate::query::can_continue_production(r, g, *city, item)?;
            crate::query::production_cost_in_city(r, g, *city, item)
                .ok_or("construction cost unavailable")?;
            match (cmd, &c.production) {
                (Command::RushDistrict { .. }, Some(Production::District { .. }))
                    if has(r, p, Trait::FiveSuns) => {}
                (Command::RushWonder { .. }, Some(Production::Wonder { kind, .. }))
                    if has(r, p, Trait::MandateHeaven)
                        && r.wonders.get(kind).is_some_and(|d| {
                            d.requirements
                                .technology
                                .as_ref()
                                .and_then(|k| r.technologies.get(k))
                                .or_else(|| {
                                    d.requirements.civic.as_ref().and_then(|k| r.civics.get(k))
                                })
                                .is_none_or(|d| d.era <= Era::Classical)
                        }) => {}
                _ => {
                    return Err(
                        "identity or current construction cannot use this rush action".into(),
                    );
                }
            }
        }
        Command::ConvertBarbarians { unit: id } => {
            let u = unit(*id).ok_or("unit not ready")?;
            if !has(r, p, Trait::ThirtySixStratagems)
                || r.units
                    .get(&u.kind)
                    .is_none_or(|d| d.class != UnitClass::Melee)
            {
                return Err("Qin Unifier requires a melee unit".into());
            }
            if !g.units.iter().any(|(_, v)| {
                g.players
                    .get(v.owner)
                    .is_some_and(|p| p.kind == PlayerKind::Barbarian)
                    && g.board.distance(u.plot, v.plot).is_some_and(|d| d <= 1)
            }) {
                return Err("no adjacent Barbarian units".into());
            }
        }
        Command::CreateInfrastructure {
            unit: id,
            kind,
            plot,
        } => {
            let u = unit(*id).ok_or("unit not ready")?;
            let t = g.board.get(*plot).ok_or("unknown plot")?;
            if kind == "qhapaq_nan" {
                if g.board.distance(u.plot, *plot).is_none_or(|d| d > 1) {
                    return Err("Qhapaq Nan target must be adjacent".into());
                }
            } else if u.plot != *plot {
                return Err("charged infrastructure must be built under its unit".into());
            }
            if crate::geography::natural_wonder_at(g, *plot).is_some() {
                return Err("cannot replace a natural wonder".into());
            }
            if u.charges == 0
                || t.improvement.is_some()
                || t.city.is_some()
                || t.district.is_some()
                || t.wonder.is_some()
            {
                return Err("charged unit requires an empty tile".into());
            }
            let valid = match (kind.as_str(), u.kind.as_str()) {
                ("roman_fort", "legion") => !matches!(
                    t.terrain,
                    Terrain::Mountain | Terrain::Coast | Terrain::Ocean
                ),
                ("pa", "toa") => !matches!(
                    t.terrain,
                    Terrain::Mountain | Terrain::Coast | Terrain::Ocean
                ),
                ("qhapaq_nan", "builder") => {
                    has(r, p, Trait::QhapaqNan)
                        && p.civics.contains("foreign_trade")
                        && t.terrain == Terrain::Mountain
                }
                ("feitoria", "nau") => {
                    t.terrain == Terrain::Coast
                        && t.owner
                            .is_some_and(|o| o != actor && !crate::systems::is_at_war(g, actor, o))
                        && g.board
                            .neighbors(u.plot)
                            .iter()
                            .any(|id| g.board.get(*id).is_some_and(|t| t.resource.is_some()))
                        && g.board.neighbors(u.plot).iter().any(|id| {
                            g.board.get(*id).is_some_and(|t| {
                                !matches!(
                                    t.terrain,
                                    Terrain::Mountain | Terrain::Coast | Terrain::Ocean
                                )
                            })
                        })
                        && !g.board.neighbors(u.plot).iter().any(|id| {
                            g.board.get(*id).is_some_and(|t| {
                                t.improvement.as_ref().is_some_and(|i| i.kind == "feitoria")
                            })
                        })
                }
                _ => false,
            };
            if !valid {
                return Err("invalid unique infrastructure action or placement".into());
            }
        }
        Command::PlantWoods { unit: id } => {
            let u = unit(*id)
                .filter(|u| u.kind == "builder" && u.charges > 0)
                .ok_or("a ready Builder charge is required")?;
            let t = g.board.get(u.plot).ok_or("unknown tile")?;
            if !(p.civics.contains("conservation")
                || has(r, p, Trait::NineDragonRiverDelta) && p.civics.contains("medieval_faires"))
            {
                return Err("Woods planting civic not researched".into());
            }
            if t.owner != Some(actor)
                || t.feature.is_some()
                || t.district.is_some()
                || t.wonder.is_some()
                || t.city.is_some()
                || !matches!(
                    t.terrain,
                    Terrain::Grassland | Terrain::Plains | Terrain::Tundra
                )
            {
                return Err(
                    "Woods require an owned empty Grassland, Plains, or Tundra tile".into(),
                );
            }
        }
        Command::RetireGeneral { unit: id, target } => {
            super::complete::validate_retirement(r, g, actor, *id, *target)?;
        }
    }
    Ok(())
}
fn charge(g: &mut Game, id: UnitId) {
    let u = g.units.get_mut(id).unwrap();
    u.charges -= 1;
    u.movement = crate::MovementPoints::ZERO;
    if u.charges == 0 && u.kind == "builder" {
        let owner = u.owner;
        g.units.remove(id);
        g.players.get_mut(owner).unwrap().units.retain(|x| *x != id);
    }
}
pub fn apply(r: &Ruleset, g: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    let mut events = Vec::new();
    match cmd {
        Command::RushDistrict { unit, city } | Command::RushWonder { unit, city } => {
            let item = g.cities.get(city).unwrap().production.clone().unwrap();
            let cost = crate::query::production_cost_in_city(r, g, city, &item)
                .expect("validated rush production cost");
            let percent = if matches!(item, Production::District { .. }) {
                20
            } else {
                15
            };
            crate::production::add(r, g, city, cost.saturating_mul(percent) / 100)
                .expect("validated rush commitment");
            charge(g, unit);
            crate::engine::complete_city_production(r, g, city, &mut events);
        }
        Command::ConvertBarbarians { unit } => {
            let plot = g.units.get(unit).unwrap().plot;
            let targets: Vec<_> = g
                .units
                .iter()
                .filter(|(_, v)| {
                    g.players
                        .get(v.owner)
                        .is_some_and(|p| p.kind == PlayerKind::Barbarian)
                        && g.board.distance(plot, v.plot).is_some_and(|d| d <= 1)
                })
                .map(|(id, u)| (id, u.owner))
                .collect();
            for (id, _) in targets {
                crate::engine::transfer_unit(g, id, actor)
                    .expect("validated conversion actors and units exist");
            }
            g.units.remove(unit);
            g.players
                .get_mut(actor)
                .unwrap()
                .units
                .retain(|id| *id != unit);
        }
        Command::CreateInfrastructure { unit, kind, plot } => {
            g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                kind: kind.clone(),
                pillaged: false,
            });
            charge(g, unit);
            crate::engine::emit_game_event(g, Event::ImprovementBuilt { actor, plot, kind });
        }
        Command::RetireGeneral { unit, target } => {
            super::complete::retire_general(r, g, actor, unit, target)
        }
        Command::PlantWoods { unit } => {
            let plot = g.units.get(unit).unwrap().plot;
            g.board.get_mut(plot).unwrap().feature = Some(Feature::Woods);
            charge(g, unit);
        }
    }
    events.push("civilization decision applied".into());
    events
}
pub fn legal_commands(r: &Ruleset, g: &Game, actor: PlayerId) -> Vec<Command> {
    let Some(p) = g.players.get(actor) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &id in &p.units {
        let Some(u) = g.units.get(id).filter(|u| !u.movement.is_empty()) else {
            continue;
        };
        if u.kind == "builder" {
            let cmd = Command::PlantWoods { unit: id };
            if validate(r, g, actor, &cmd).is_ok() {
                out.push(cmd);
            }

            for &city in &p.cities {
                for cmd in [
                    Command::RushDistrict { unit: id, city },
                    Command::RushWonder { unit: id, city },
                ] {
                    if validate(r, g, actor, &cmd).is_ok() {
                        out.push(cmd);
                    }
                }
            }
        }
        if has(r, p, Trait::ThirtySixStratagems) {
            let cmd = Command::ConvertBarbarians { unit: id };
            if validate(r, g, actor, &cmd).is_ok() {
                out.push(cmd);
            }
        }
        if let Some(general) = g.systems.civilization.generals.get(&id) {
            let targets: Vec<_> = if general.identity.needs_target() {
                p.units.iter().copied().map(Some).collect()
            } else {
                vec![None]
            };
            for target in targets {
                let cmd = Command::RetireGeneral { unit: id, target };
                if validate(r, g, actor, &cmd).is_ok() {
                    out.push(cmd);
                }
            }
        }
        for kind in match u.kind.as_str() {
            "legion" => &["roman_fort"][..],
            "toa" => &["pa"][..],
            "nau" => &["feitoria"][..],
            "builder" => &["qhapaq_nan"][..],
            _ => &[],
        } {
            let plots = if *kind == "qhapaq_nan" {
                g.board.neighbors(u.plot)
            } else {
                vec![u.plot]
            };
            for plot in plots {
                let cmd = Command::CreateInfrastructure {
                    unit: id,
                    kind: (*kind).into(),
                    plot,
                };
                if validate(r, g, actor, &cmd).is_ok() {
                    out.push(cmd);
                }
            }
        }
    }
    out
}
