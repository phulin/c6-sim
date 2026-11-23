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
impl Command {
    pub(crate) fn unit(&self) -> UnitId {
        match *self {
            Self::RushDistrict { unit, .. }
            | Self::RushWonder { unit, .. }
            | Self::ConvertBarbarians { unit }
            | Self::CreateInfrastructure { unit, .. }
            | Self::PlantWoods { unit }
            | Self::RetireGeneral { unit, .. } => unit,
        }
    }
}

pub(super) fn ready(actor: PlayerId, unit: &Unit) -> bool {
    unit.owner == actor && unit.hp > 0 && !unit.movement.is_empty()
}

pub(super) fn charged_builder(unit: &Unit) -> bool {
    unit.kind == "builder" && unit.charges > 0
}

pub(super) fn can_convert(r: &Ruleset, p: &Player, unit: &Unit) -> bool {
    has(r, p, Trait::ThirtySixStratagems)
        && r.units
            .get(unit.kind.as_str())
            .is_some_and(|d| d.class == UnitClass::Melee)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rush {
    District,
    Wonder,
}

impl Rush {
    pub(super) fn for_production(r: &Ruleset, p: &Player, item: &Production) -> Option<Self> {
        match item {
            Production::District { .. } if has(r, p, Trait::FiveSuns) => Some(Self::District),
            Production::Wonder { kind, .. }
                if has(r, p, Trait::MandateHeaven)
                    && r.wonders.get(kind).is_some_and(|def| {
                        def.requirements
                            .technology
                            .as_ref()
                            .and_then(|key| r.technologies.get(key))
                            .or_else(|| {
                                def.requirements
                                    .civic
                                    .as_ref()
                                    .and_then(|key| r.civics.get(key))
                            })
                            .is_none_or(|unlock| unlock.era <= Era::Classical)
                    }) =>
            {
                Some(Self::Wonder)
            }
            _ => None,
        }
    }

    pub(super) fn command(self, unit: UnitId, city: CityId) -> Command {
        match self {
            Self::District => Command::RushDistrict { unit, city },
            Self::Wonder => Command::RushWonder { unit, city },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Infrastructure {
    RomanFort,
    Pa,
    QhapaqNan,
    Feitoria,
}

impl Infrastructure {
    pub(super) fn for_unit(r: &Ruleset, p: &Player, unit: &Unit) -> Option<Self> {
        match unit.kind.as_str() {
            "legion" => Some(Self::RomanFort),
            "toa" => Some(Self::Pa),
            "nau" if r.improvements.contains_key("feitoria") => Some(Self::Feitoria),
            "builder" if has(r, p, Trait::QhapaqNan) && p.civics.contains("foreign_trade") => {
                Some(Self::QhapaqNan)
            }
            _ => None,
        }
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::RomanFort => "roman_fort",
            Self::Pa => "pa",
            Self::QhapaqNan => "qhapaq_nan",
            Self::Feitoria => "feitoria",
        }
    }

    pub(super) fn supports(self, terrain: Terrain) -> bool {
        match self {
            Self::RomanFort | Self::Pa => {
                !matches!(terrain, Terrain::Mountain | Terrain::Coast | Terrain::Ocean)
            }
            Self::QhapaqNan => terrain == Terrain::Mountain,
            Self::Feitoria => terrain == Terrain::Coast,
        }
    }
}

pub(super) fn empty(tile: &Plot) -> bool {
    tile.improvement.is_none()
        && tile.city.is_none()
        && tile.district.is_none()
        && tile.wonder.is_none()
}

pub fn validate(r: &Ruleset, g: &Game, actor: PlayerId, cmd: &Command) -> Result<(), String> {
    let p = g.players.get(actor).ok_or("unknown player")?;
    let unit = |id| g.units.get(id).filter(|u| ready(actor, u));
    match cmd {
        Command::RushDistrict { unit: id, city } | Command::RushWonder { unit: id, city } => {
            let u = unit(*id).ok_or("unit not ready")?;
            let c = g
                .cities
                .get(*city)
                .filter(|c| c.owner == actor)
                .ok_or("city not owned")?;
            if !charged_builder(u) {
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
            let action = if matches!(cmd, Command::RushDistrict { .. }) {
                Rush::District
            } else {
                Rush::Wonder
            };
            if Rush::for_production(r, p, item) != Some(action) {
                return Err("identity or current construction cannot use this rush action".into());
            }
        }
        Command::ConvertBarbarians { unit: id } => {
            let u = unit(*id).ok_or("unit not ready")?;
            if !can_convert(r, p, u) {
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
            if u.charges == 0 || crate::production::wonder_site_reserved(g, *plot) || !empty(t) {
                return Err("charged unit requires an empty tile".into());
            }
            let valid = Infrastructure::for_unit(r, p, u)
                .filter(|infrastructure| {
                    infrastructure.key() == kind && infrastructure.supports(t.terrain)
                })
                .is_some_and(|infrastructure| {
                    infrastructure != Infrastructure::Feitoria
                        || feitoria_site(
                            r,
                            actor,
                            t,
                            g.board
                                .neighbors(*plot)
                                .iter()
                                .filter_map(|id| g.board.get(*id)),
                            t.owner.is_some_and(|owner| {
                                crate::diplomacy::has_open_borders(r, g, owner, actor)
                            }),
                        )
                });
            if !valid {
                return Err("invalid unique infrastructure action or placement".into());
            }
        }
        Command::PlantWoods { unit: id } => {
            let u = g.units.get(*id).ok_or("unknown unit")?;
            let t = g.board.get(u.plot).ok_or("unknown tile")?;
            crate::vegetation::planting(
                r,
                actor,
                p,
                u,
                t,
                crate::engine::workers::revealed_resource(r, g, actor, t),
                crate::vegetation::planting_ready_site(g, actor, *id),
            )?;
        }
        Command::RetireGeneral { unit: id, target } => {
            super::complete::validate_retirement(r, g, actor, *id, *target)?;
        }
    }
    Ok(())
}
fn charge(r: &Ruleset, g: &mut Game, id: UnitId) {
    crate::engine::workers::consume_charge(r, g, id);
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
            charge(r, g, unit);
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
                crate::engine::transfer_unit(r, g, id, actor)
                    .expect("validated conversion actors and units exist");
            }
            crate::lifecycle::remove_unit(r, g, unit);
        }
        Command::CreateInfrastructure { unit, kind, plot } => {
            g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                kind: kind.clone(),
                pillaged: false,
            });
            charge(r, g, unit);
            crate::engine::emit_game_event(g, Event::ImprovementBuilt { actor, plot, kind });
        }
        Command::RetireGeneral { unit, target } => {
            super::complete::retire_general(r, g, actor, unit, target)
        }
        Command::PlantWoods { unit } => {
            let plot = g.units.get(unit).unwrap().plot;
            crate::vegetation::set_feature(g, plot, Some(Feature::Woods));
            charge(r, g, unit);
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
        if let Some(infrastructure) = Infrastructure::for_unit(r, p, u) {
            let plots = if infrastructure == Infrastructure::QhapaqNan {
                g.board.neighbors(u.plot)
            } else {
                vec![u.plot]
            };
            for plot in plots {
                let cmd = Command::CreateInfrastructure {
                    unit: id,
                    kind: infrastructure.key().into(),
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

/// Shared truth/observation placement predicate. Observers call only with current
/// neighbor facts; incomplete neighborhoods remain conditional rather than legal.
pub(crate) fn feitoria_site<'a>(
    r: &Ruleset,
    actor: PlayerId,
    tile: &Plot,
    adjacent: impl Iterator<Item = &'a Plot>,
    open_borders: bool,
) -> bool {
    if !r.improvements.contains_key("feitoria")
        || tile.terrain != Terrain::Coast
        || !tile.owner.is_some_and(|owner| owner != actor)
        || !open_borders
    {
        return false;
    }
    let mut resource = false;
    let mut land = false;
    for tile in adjacent {
        if tile
            .improvement
            .as_ref()
            .is_some_and(|i| i.kind == "feitoria")
        {
            return false;
        }
        resource |= tile
            .resource
            .as_deref()
            .and_then(|key| r.resources.get(key))
            .is_some_and(|d| matches!(d.class, ResourceClass::Bonus | ResourceClass::Luxury));
        land |= !matches!(tile.terrain, Terrain::Coast | Terrain::Ocean);
    }
    resource && land
}
