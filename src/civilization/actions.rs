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
                    && r.wonders.get(kind.as_str()).is_some_and(|def| {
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

pub(crate) struct Plan {
    actor: PlayerId,
    operation: Operation,
}

enum Operation {
    Rush {
        unit: UnitId,
        city: CityId,
        production: i32,
    },
    ConvertBarbarians {
        unit: UnitId,
        targets: Vec<UnitId>,
    },
    CreateInfrastructure {
        unit: UnitId,
        infrastructure: Infrastructure,
        plot: PlotId,
    },
    PlantWoods {
        unit: UnitId,
        plot: PlotId,
    },
    RetireGeneral {
        unit: UnitId,
        target: Option<UnitId>,
    },
}

pub(crate) fn prepare(
    r: &Ruleset,
    g: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<Plan, String> {
    let p = g.players.get(actor).ok_or("unknown player")?;
    let unit = |id| g.units.get(id).filter(|u| ready(actor, u));
    let operation = match cmd {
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
            let cost = crate::query::production_cost_in_city(r, g, *city, item)
                .ok_or("construction cost unavailable")?;
            let action = if matches!(cmd, Command::RushDistrict { .. }) {
                Rush::District
            } else {
                Rush::Wonder
            };
            if Rush::for_production(r, p, item) != Some(action) {
                return Err("identity or current construction cannot use this rush action".into());
            }
            let percent = match action {
                Rush::District => 20,
                Rush::Wonder => 15,
            };
            Operation::Rush {
                unit: *id,
                city: *city,
                production: cost.saturating_mul(percent) / 100,
            }
        }
        Command::ConvertBarbarians { unit: id } => {
            let u = unit(*id).ok_or("unit not ready")?;
            if !can_convert(r, p, u) {
                return Err("Qin Unifier requires a melee unit".into());
            }
            let targets: Vec<_> = g
                .units
                .iter()
                .filter(|(_, target)| {
                    g.players
                        .get(target.owner)
                        .is_some_and(|p| p.kind == PlayerKind::Barbarian)
                        && g.board
                            .distance(u.plot, target.plot)
                            .is_some_and(|d| d <= 1)
                })
                .map(|(id, _)| id)
                .collect();
            if targets.is_empty() {
                return Err("no adjacent Barbarian units".into());
            }
            Operation::ConvertBarbarians { unit: *id, targets }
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
            let infrastructure = Infrastructure::for_unit(r, p, u)
                .filter(|infrastructure| {
                    infrastructure.key() == kind && infrastructure.supports(t.terrain)
                })
                .filter(|infrastructure| {
                    *infrastructure != Infrastructure::Feitoria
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
                })
                .ok_or("invalid unique infrastructure action or placement")?;
            Operation::CreateInfrastructure {
                unit: *id,
                infrastructure,
                plot: *plot,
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
            Operation::PlantWoods {
                unit: *id,
                plot: u.plot,
            }
        }
        Command::RetireGeneral { unit, target } => {
            super::complete::validate_retirement(r, g, actor, *unit, *target)?;
            Operation::RetireGeneral {
                unit: *unit,
                target: *target,
            }
        }
    };
    Ok(Plan { actor, operation })
}

pub fn validate(r: &Ruleset, g: &Game, actor: PlayerId, cmd: &Command) -> Result<(), String> {
    prepare(r, g, actor, cmd).map(|_| ())
}

/// Apply a checked civilization command, returning its validation error on rejection.
pub fn apply(r: &Ruleset, g: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    match prepare(r, g, actor, &cmd) {
        Ok(plan) => plan.apply(r, g),
        Err(error) => vec![error],
    }
}

impl Plan {
    pub(crate) fn apply(self, r: &Ruleset, g: &mut Game) -> Vec<String> {
        let Self { actor, operation } = self;
        let mut events = Vec::new();
        match operation {
            Operation::Rush {
                unit,
                city,
                production,
            } => {
                crate::production::add(r, g, city, production).expect("validated rush commitment");
                crate::engine::workers::consume_charge(r, g, unit);
                crate::engine::complete_city_production(r, g, city, &mut events);
            }
            Operation::ConvertBarbarians { unit, targets } => {
                for target in targets {
                    crate::engine::transfer_unit(r, g, target, actor)
                        .expect("validated conversion actors and units exist");
                }
                crate::lifecycle::remove_unit(r, g, unit);
            }
            Operation::CreateInfrastructure {
                unit,
                infrastructure,
                plot,
            } => {
                let kind = infrastructure.key().to_owned();
                g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                    kind: g.improvement_kind_for_key(&kind),
                    pillaged: false,
                });
                crate::engine::workers::consume_charge(r, g, unit);
                crate::engine::emit_game_event(g, Event::ImprovementBuilt { actor, plot, kind });
            }
            Operation::RetireGeneral { unit, target } => {
                super::complete::retire_general(r, g, actor, unit, target)
            }
            Operation::PlantWoods { unit, plot } => {
                crate::vegetation::set_feature(g, plot, Some(Feature::Woods));
                crate::engine::workers::consume_charge(r, g, unit);
            }
        }
        events.push("civilization decision applied".into());
        events
    }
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
