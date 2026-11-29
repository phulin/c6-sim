//! Charged work uses one actor-known assessment for commands and action menus.
//! Feature removal shares prerequisites and credits with construction and harvesting.
use super::*;
use crate::model::ResourceKind;
use crate::{
    civilization::{ImprovementAccess, improvement_available},
    model::{ImprovementKind, Player, Plot},
    rules::{
        ImprovementDef, WorkTarget, WorkerCapabilities, compiled_construction::ConstructionCatalog,
    },
    tactics::{PillageTarget, pillage},
};
use std::{cell::OnceCell, collections::BTreeMap};

pub(crate) fn unrestricted(game: &Game, plot: PlotId) -> bool {
    !crate::production::wonder_site_reserved(game, plot)
        && crate::geography::natural_wonder_at(game, plot).is_none()
        && !crate::culture::protected_plot(game, plot)
        && !crate::air::fallout_at(game, plot)
}
pub(crate) fn revealed_resource<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    tile: &'a Plot,
) -> Option<ResourceKind> {
    let key = tile.resource?;
    let player = game.players.get(actor)?;
    let hidden = rules
        .resources
        .get(key)
        .and_then(|d| d.reveal_technology.as_ref())
        .is_some_and(|tech| !player.technologies.contains(tech));
    (!hidden || crate::culture::resource_revealed(game, actor, key)).then_some(key)
}

pub(crate) fn capabilities(rules: &Ruleset, unit: &Unit) -> WorkerCapabilities {
    let definition = rules.units.get(unit.kind);
    let mut out = definition.map(|d| d.worker.clone()).unwrap_or_default();
    out.remove_improvements |= definition.is_some_and(|d| d.can_remove_improvements)
        || unit.inherited_worker.remove_improvements;
    out.repair |= unit.inherited_worker.repair;
    out.clean_fallout |= unit.inherited_worker.clean_fallout;
    out.survives_last_charge |= unit.inherited_worker.survives_last_charge;
    for &feature in &unit.inherited_worker.clear_features {
        if !out.clear_features.contains(&feature) {
            out.clear_features.push(feature);
        }
    }
    out
}

pub(crate) fn has_build_charge(rules: &Ruleset, unit: &Unit) -> bool {
    if unit.charges == 0 {
        return false;
    }
    let kind = unit.kind;
    // Unit::charges also represents spreads, artifacts, parks and founding a religion.
    match kind {
        UnitKind::Builder
        | UnitKind::MilitaryEngineer
        | UnitKind::Legion
        | UnitKind::Toa
        | UnitKind::Nau => true,
        UnitKind::Archaeologist
        | UnitKind::GreatProphet
        | UnitKind::Naturalist
        | UnitKind::Mountie => false,
        _ if crate::religion::religious_kind(kind) => false,
        _ => {
            unit.inherited_worker.repair
                || rules
                    .units
                    .get(unit.kind)
                    .is_some_and(|definition| definition.can_improve || definition.worker.repair)
        }
    }
}

pub(super) enum Plan {
    Construct {
        unit: UnitId,
        plot: PlotId,
        improvement: ImprovementKind,
    },
    Repair {
        unit: UnitId,
        plot: PlotId,
    },
    Clear {
        unit: UnitId,
        plot: PlotId,
        feature: Feature,
        removal: crate::feature_removal::Removal,
    },
}

#[derive(Clone, Copy)]
struct Input<'a> {
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    unit: &'a Unit,
    tile: &'a Plot,
    resource: Option<ResourceKind>,
    target: PlotId,
    geometry: crate::hex::HexGeometry,
    ready: bool,
    unrestricted: bool,
    clear_allowed: bool,
}

fn requirements(
    player: &Player,
    r: &crate::rules::Requirements,
    has_resource: impl FnOnce(ResourceKind) -> bool,
) -> bool {
    r.technology
        .as_ref()
        .is_none_or(|k| player.technologies.contains(k))
        && r.civic.as_ref().is_none_or(|k| player.civics.contains(k))
        && r.resource.is_none_or(has_resource)
}

fn stored_resource(player: &Player, key: ResourceKind) -> bool {
    player.resources.get(key).copied().unwrap_or(0) > 0
}

#[derive(Clone, Copy)]
enum Work {
    Improve {
        plot: PlotId,
        improvement: ImprovementKind,
    },
    Repair,
    Clear,
}

impl Work {
    fn from_command(command: &Command) -> Option<(UnitId, Self)> {
        match command {
            Command::ImproveTile {
                builder,
                plot,
                improvement,
            } => Some((
                *builder,
                Self::Improve {
                    plot: *plot,
                    improvement: *improvement,
                },
            )),
            Command::RepairTile { builder } => Some((*builder, Self::Repair)),
            Command::RemoveFeature { builder } => Some((*builder, Self::Clear)),
            _ => None,
        }
    }

    fn target(self, unit: &Unit) -> PlotId {
        match self {
            Self::Improve { plot, .. } => plot,
            Self::Repair | Self::Clear => unit.plot,
        }
    }
}

/// Existing unique-placement conditions, now evaluated solely from visible facts.
fn placement(
    rules: &Ruleset,
    actor: PlayerId,
    (kind, definition): (ImprovementKind, &ImprovementDef),
    tile: &Plot,
    ns: &[(&Plot, Option<ResourceKind>)],
    city_tiles: Option<Vec<&Plot>>,
    appeal: Option<i32>,
) -> Result<(), &'static str> {
    let adjacent = || {
        ns.iter()
            .any(|(t, _)| t.improvement.as_ref().is_some_and(|i| i.kind == kind))
    };
    if definition.disallow_adjacent_same_kind && adjacent() {
        return Err("improvement cannot border its own kind");
    }
    let bonus_or_luxury = || {
        ns.iter().any(|(_, resource)| {
            resource
                .and_then(|k| rules.resources.get(k))
                .is_some_and(|d| {
                    matches!(
                        d.class,
                        crate::rules::ResourceClass::Bonus | crate::rules::ResourceClass::Luxury
                    )
                })
        })
    };
    let unique_city = || {
        city_tiles.as_ref().is_some_and(|tiles| {
            tiles
                .iter()
                .all(|t| !t.improvement.as_ref().is_some_and(|i| i.kind == kind))
        })
    };
    let valid = match kind {
        ImprovementKind::Chemamull => appeal.is_some_and(|v| v >= 4),
        ImprovementKind::OpenAirMuseum => unique_city(),
        ImprovementKind::Hacienda => matches!(
            tile.terrain,
            crate::model::Terrain::Grassland | crate::model::Terrain::Plains
        ),
        ImprovementKind::OutbackStation => {
            matches!(
                tile.terrain,
                crate::model::Terrain::Grassland | crate::model::Terrain::Plains
            ) && !tile.hills
                || tile.terrain == crate::model::Terrain::Desert
        }
        ImprovementKind::TerraceFarm => {
            tile.hills
                && matches!(
                    tile.terrain,
                    crate::model::Terrain::Grassland
                        | crate::model::Terrain::Plains
                        | crate::model::Terrain::Desert
                )
        }
        ImprovementKind::Stepwell => !tile.hills && !adjacent(),
        ImprovementKind::Kurgan | ImprovementKind::Ziggurat => !tile.hills,
        ImprovementKind::Mekewap | ImprovementKind::Chateau => bonus_or_luxury() && !adjacent(),
        ImprovementKind::Sphinx => tile.terrain != crate::model::Terrain::Snow && !adjacent(),
        ImprovementKind::RockHewnChurch => tile.hills && !adjacent(),
        ImprovementKind::Pairidaeza => {
            !matches!(
                tile.terrain,
                crate::model::Terrain::Snow | crate::model::Terrain::Tundra
            ) && !adjacent()
        }
        ImprovementKind::Polder => {
            tile.terrain == crate::model::Terrain::Coast
                && ns
                    .iter()
                    .filter(|(t, _)| {
                        !matches!(
                            t.terrain,
                            crate::model::Terrain::Coast
                                | crate::model::Terrain::Ocean
                                | crate::model::Terrain::Mountain
                        )
                    })
                    .count()
                    >= 3
        }
        ImprovementKind::Kampung => ns.iter().any(|(_, resource)| {
            resource
                .and_then(|k| rules.resources.get(k))
                .is_some_and(|d| d.improvement == Some(ImprovementKind::FishingBoats))
        }),
        ImprovementKind::GreatWall => ns.iter().any(|(t, _)| t.owner != Some(actor)),
        ImprovementKind::GolfCourse | ImprovementKind::IceHockeyRink => {
            (kind != ImprovementKind::GolfCourse || tile.terrain != crate::model::Terrain::Desert)
                && unique_city()
        }
        _ => true,
    };
    if valid && environment_placement(tile, kind) {
        Ok(())
    } else {
        Err("improvement placement requirements unmet")
    }
}

struct ImprovementSite<'a> {
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    tile: &'a Plot,
    resource: Option<ResourceKind>,
    target: PlotId,
}

impl ImprovementSite<'_> {
    fn assess(
        &self,
        rules: &Ruleset,
        kind: ImprovementKind,
        definition: &ImprovementDef,
        owner_eligible: bool,
        has_resource: impl FnOnce(ResourceKind) -> bool,
    ) -> Result<(), &'static str> {
        let improvement = kind;
        let tile = self.tile;
        let resource = self.resource;
        if !owner_eligible || !requirements(self.player, &definition.requirements, has_resource) {
            return Err("improvement unavailable or prerequisites missing");
        }
        if tile.improvement.is_some() {
            return Err("plot already improved");
        }
        if definition.requires_resource_free && resource.is_some() {
            return Err("improvement requires a resource-free plot");
        }
        if tile
            .feature
            .is_some_and(|f| f == Feature::Ice || definition.forbidden_features.contains(&f))
        {
            return Err("improvement forbids this feature");
        }
        if improvement == ImprovementKind::LumberMill
            && !(tile.feature == Some(Feature::Woods)
                || (tile.feature == Some(Feature::Rainforest)
                    && self
                        .player
                        .civics
                        .contains(&crate::research::membership::CivicId::Mercantilism)))
        {
            return Err("lumber mill requires woods or rainforest with Mercantilism");
        }
        if definition.requires_hills
            && !tile.hills
            && !resource.is_some_and(|r| definition.valid_resources.contains(&r))
        {
            return Err("improvement requires hills");
        }
        if !definition.valid_terrains.is_empty()
            && !definition.valid_terrains.contains(&tile.terrain)
        {
            return Err("invalid improvement terrain");
        }
        if !definition.valid_resources.is_empty()
            && !matches!(improvement, ImprovementKind::Farm | ImprovementKind::Mine)
            && !resource.is_some_and(|r| definition.valid_resources.contains(&r))
        {
            return Err("improvement requires matching resource");
        }
        // Placement may depend on a hidden blocker. Keep the rejection local.
        placement_truth_for(
            rules,
            self.game,
            self.actor,
            self.target,
            (kind, definition),
        )
        .map_err(|_| "improvement placement permission unavailable")
    }
}

fn check_work_site(tile: &Plot, actor: PlayerId, unrestricted: bool) -> Result<(), &'static str> {
    if tile.feature.is_some_and(Feature::is_fire_affected) {
        return Err("wait for vegetation to regrow before working this tile");
    }
    if !unrestricted
        || tile.owner != Some(actor)
        || tile.city.is_some()
        || tile.district.is_some()
        || tile.wonder.is_some()
    {
        return Err("work target must be owned, undeveloped and unprotected");
    }
    Ok(())
}

/// Check the site without requiring an existing Builder to stand on it.
pub(crate) fn assess_improvement_site(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: PlotId,
    kind: ImprovementKind,
    definition: &ImprovementDef,
) -> Result<(), &'static str> {
    let player = game.players.get(actor).ok_or("unknown player")?;
    let tile = game.board.get(target).ok_or("unknown work target")?;
    check_work_site(tile, actor, unrestricted(game, target))?;
    ImprovementSite {
        game,
        actor,
        player,
        tile,
        resource: revealed_resource(rules, game, actor, tile),
        target,
    }
    .assess(
        rules,
        kind,
        definition,
        improvement_available(rules, player, kind),
        |key| stored_resource(player, key),
    )
}

/// Value a future clear without changing the execution technology gate.
pub(crate) fn forecast_feature_harvest(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    plot: PlotId,
) -> Option<crate::yields::Yields> {
    let tile = game.board.get(plot)?;
    let feature = tile.feature?;
    let removal = crate::feature_removal::definition(feature)?;
    if feature == Feature::Woods && !crate::vegetation::old_growth(tile) {
        return Some(crate::yields::Yields::ZERO);
    }
    let food = super::harvest::scaled_credit(rules, game, actor, Some(city), removal.food);
    let production =
        super::harvest::scaled_credit(rules, game, actor, Some(city), removal.production);
    Some(crate::yields::Yields {
        food,
        production,
        gold: crate::congress::feature_clear_gold(game, feature, food, production),
        ..crate::yields::Yields::ZERO
    })
}

fn assess_core(
    rules: &Ruleset,
    input: Input<'_>,
    builder: UnitId,
    work: Work,
    has_resource: impl FnOnce(ResourceKind) -> bool,
    eligible_definition: Option<&ImprovementDef>,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<Plan, &'static str> {
    let Input {
        game,
        actor,
        player,
        unit: u,
        tile,
        resource,
        target,
        geometry,
        ready,
        unrestricted,
        clear_allowed,
    } = input;
    if matches!(work, Work::Repair) {
        if !ready
            || !pillage::repair_allowed(rules, game, actor, u, tile, &PillageTarget::Improvement)
        {
            return Err("improvement repair prerequisites unmet");
        }
        return Ok(Plan::Repair {
            unit: builder,
            plot: target,
        });
    }
    if !ready || u.owner != actor || u.movement.is_empty() || u.charges == 0 {
        return Err("worker needs a charge and movement without pending orders");
    }
    check_work_site(tile, actor, unrestricted)?;
    match work {
        Work::Improve { plot, improvement } => {
            if plot != target {
                return Err("inconsistent worker target");
            }
            let kind = improvement;
            let d = eligible_definition
                .or_else(|| rules.improvements.get(kind))
                .ok_or("unknown improvement")?;
            let actor_def = rules.units.get(u.kind).ok_or("unknown worker definition")?;
            if !actor_def.can_improve {
                return Err("unit cannot construct ordinary improvements");
            }
            if plot != u.plot
                && !(d.work_target == WorkTarget::AdjacentOrUnderUnit
                    && geometry
                        .neighbors_into(u.plot, &mut [PlotId(0); 6])
                        .contains(&plot))
            {
                return Err("improvement work target is out of range");
            }
            ImprovementSite {
                game,
                actor,
                player,
                tile,
                resource,
                target,
            }
            .assess(
                rules,
                kind,
                d,
                eligible_definition.is_some() || improvement_available(rules, player, kind),
                has_resource,
            )?;
            Ok(Plan::Construct {
                unit: builder,
                plot,
                improvement: kind,
            })
        }
        Work::Repair => unreachable!("repair has its own prerequisites"),
        Work::Clear => {
            {
                if tile.improvement.is_some() {
                    return Err("feature removal needs an unimproved plot");
                }
                if u.kind == UnitKind::GreatProphet {
                    return Err("Great People cannot remove features");
                }
            }
            let feature = tile.feature.ok_or("feature cannot be removed")?;
            if !capabilities(rules, u).clear_features.contains(&feature) {
                return Err("unit cannot clear this feature");
            }
            if !clear_allowed {
                return Err("feature clearing banned by World Congress");
            }
            Ok(Plan::Clear {
                unit: builder,
                plot: u.plot,
                feature,
                removal: crate::feature_removal::assess_plot(tile, |feature, removal| {
                    catalog.map_or_else(
                        || player.technologies.contains(&removal.technology),
                        |catalog| catalog.feature_removal_researched(feature, &player.technologies),
                    )
                })?,
            })
        }
    }
}

pub(crate) fn placement_truth(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
    kind: ImprovementKind,
) -> Result<(), &'static str> {
    if matches!(
        kind,
        ImprovementKind::Industry | ImprovementKind::Corporation
    ) {
        return Err("use the dedicated Industry or Corporation action");
    }
    let definition = rules.improvements.get(kind).ok_or("unknown improvement")?;
    placement_truth_for(rules, game, actor, plot, (kind, definition))
}

fn placement_truth_for(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
    candidate: (ImprovementKind, &ImprovementDef),
) -> Result<(), &'static str> {
    let kind = candidate.0;
    if matches!(
        kind,
        ImprovementKind::Industry | ImprovementKind::Corporation
    ) {
        return Err("use the dedicated Industry or Corporation action");
    }
    if crate::environment::drought_affects_improvement(kind)
        && crate::environment::drought_at(game, plot)
    {
        return Err("cannot build this improvement during a drought");
    }
    let tile = game.board.get(plot).ok_or("unknown work target")?;
    let neighbors: Vec<_> = game
        .board
        .neighbors(plot)
        .into_iter()
        .filter_map(|id| game.board.get(id))
        .map(|tile| (tile, revealed_resource(rules, game, actor, tile)))
        .collect();
    let city_tiles = if matches!(
        kind,
        ImprovementKind::OpenAirMuseum
            | ImprovementKind::GolfCourse
            | ImprovementKind::IceHockeyRink
    ) {
        game.players
            .get(actor)
            .and_then(|p| {
                p.cities
                    .iter()
                    .filter_map(|&id| game.cities.get(id))
                    .find(|c| c.territory.contains(&plot))
            })
            .map(|c| {
                c.territory
                    .iter()
                    .filter_map(|&id| game.board.get(id))
                    .collect()
            })
    } else {
        None
    };
    let appeal = (kind == ImprovementKind::Chemamull)
        .then(|| i32::from(crate::geography::appeal_value(game, plot)));
    placement(
        rules, actor, candidate, tile, &neighbors, city_tiles, appeal,
    )
}

pub(super) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    command: &Command,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<Plan, String> {
    let (id, work) = Work::from_command(command).ok_or("not a worker command")?;
    let player = game.players.get(actor).ok_or("unknown player")?;
    let unit = game
        .units
        .get(id)
        .filter(|u| u.owner == actor)
        .ok_or("worker is not owned")?;
    let target = work.target(unit);
    if !player.visible.contains(&target) {
        return Err("work target must be visible".into());
    }
    let tile = game.board.get(target).ok_or("unknown work target")?;
    assess_core(
        rules,
        Input {
            game,
            actor,
            player,
            unit,
            tile,
            resource: revealed_resource(rules, game, actor, tile),
            target,
            geometry: game.board.geometry(),
            ready: !crate::trade::is_active_trader(game, id),
            unrestricted: unrestricted(game, target),
            clear_allowed: tile
                .feature
                .is_some_and(|f| crate::congress::feature_clear_allowed(game, f)),
        },
        id,
        work,
        |key| stored_resource(player, key),
        None,
        catalog,
    )
    .map_err(str::to_owned)
}

/// Worker permission at an actor-owned unit, using the same visible remembered
/// plots and bounded work permissions.
pub(crate) struct Orders<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    luxuries: OnceCell<BTreeMap<ResourceKind, i32>>,
    catalog: Option<ConstructionCatalog<'a, 'a>>,
}

impl<'a> Orders<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        catalog: Option<ConstructionCatalog<'a, 'a>>,
    ) -> Self {
        Self {
            rules,
            game,
            actor,
            player,
            luxuries: OnceCell::new(),
            catalog,
        }
    }

    pub(crate) fn allows(&self, builder: UnitId, command: &Command) -> bool {
        let Some(unit) = self.ready_unit(builder) else {
            return false;
        };
        if let Some((_, work)) = Work::from_command(command) {
            return self
                .site(unit, work.target(unit))
                .is_some_and(|site| self.assess(builder, site, work, None));
        }
        self.site(unit, unit.plot).is_some_and(|site| {
            self.harvest(site)
                .allows(self.rules, self.game, command, self.catalog.as_ref())
        })
    }

    pub(crate) fn options(&self, builder: UnitId) -> Vec<Command> {
        let Some(unit) = self.ready_unit(builder) else {
            return Vec::new();
        };
        let under = self.site(unit, unit.plot);
        let mut out = Vec::new();
        if unit.charges > 0 {
            if let Some(site) = under {
                if self.assess(builder, site, Work::Repair, None) {
                    out.push(Command::RepairTile { builder });
                }
                if self.assess(builder, site, Work::Clear, None) {
                    out.push(Command::RemoveFeature { builder });
                }
            }
            if self
                .rules
                .units
                .get(unit.kind)
                .is_some_and(|d| d.can_improve)
            {
                self.extend_improvements(builder, unit, under, &mut out);
            }
        }
        if let Some(site) = under {
            self.harvest(site).extend_options(
                self.rules,
                self.game,
                builder,
                &mut out,
                self.catalog.as_ref(),
            );
        }
        out
    }

    fn ready_unit(&self, builder: UnitId) -> Option<&'a Unit> {
        self.game.units.get(builder).filter(|unit| {
            unit.owner == self.actor
                && !unit.movement.is_empty()
                && !crate::trade::is_active_trader(self.game, builder)
        })
    }

    fn site(&self, unit: &'a Unit, target: PlotId) -> Option<Input<'a>> {
        if !self.player.visible.contains(&target) {
            return None;
        }
        let tile = self.player.known_plots.get(&target)?;
        Some(Input {
            game: self.game,
            actor: self.actor,
            player: self.player,
            unit,
            tile,
            resource: tile.resource,
            target,
            geometry: self.game.board.geometry(),
            ready: true,
            unrestricted: unrestricted(self.game, target),
            clear_allowed: tile.feature.is_some_and(|feature| {
                matches!(
                    feature,
                    Feature::Woods | Feature::Rainforest | Feature::Marsh
                ) && crate::congress::feature_clear_allowed(self.game, feature)
            }),
        })
    }

    fn assess(
        &self,
        builder: UnitId,
        site: Input<'a>,
        work: Work,
        eligible_definition: Option<&'a ImprovementDef>,
    ) -> bool {
        assess_core(
            self.rules,
            site,
            builder,
            work,
            |key| self.has_resource(key),
            eligible_definition,
            self.catalog.as_ref(),
        )
        .is_ok()
    }

    fn has_resource(&self, key: ResourceKind) -> bool {
        if self
            .rules
            .resources
            .get(key)
            .is_some_and(|d| d.class == crate::rules::ResourceClass::Luxury)
        {
            // The observation replaces raw luxury counts with net availability.
            // Only custom improvements with such a requirement need this quote.
            self.luxuries
                .get_or_init(|| {
                    crate::resources::luxury_availability(self.rules, self.game, self.actor)
                })
                .contains_key(&key)
        } else {
            stored_resource(self.player, key)
        }
    }

    fn extend_improvements(
        &self,
        builder: UnitId,
        unit: &'a Unit,
        under: Option<Input<'a>>,
        out: &mut Vec<Command>,
    ) {
        let adjacent = OnceCell::new();
        let access = ImprovementAccess::new(self.rules, self.player);
        for (improvement, def) in access.sources(self.rules) {
            let nearby = if def.work_target == WorkTarget::AdjacentOrUnderUnit {
                adjacent
                    .get_or_init(|| {
                        self.game
                            .board
                            .neighbors_into(unit.plot, &mut [PlotId(0); 6])
                            .iter()
                            .copied()
                            .filter_map(|plot| self.site(unit, plot))
                            .collect::<Vec<_>>()
                    })
                    .as_slice()
            } else {
                &[]
            };
            for site in under.into_iter().chain(nearby.iter().copied()) {
                let plot = site.target;
                if self.assess(
                    builder,
                    site,
                    Work::Improve { plot, improvement },
                    Some(def),
                ) {
                    out.push(Command::ImproveTile {
                        builder,
                        plot,
                        improvement,
                    });
                }
            }
        }
    }

    fn harvest(&self, site: Input<'a>) -> super::harvest::Site<'a> {
        super::harvest::Site::observed(
            self.actor,
            self.player,
            site.unit,
            site.tile,
            !site.unrestricted,
        )
    }
}

impl Plan {
    pub(super) fn apply(
        self,
        rules: &Ruleset,
        game: &mut Game,
        actor: PlayerId,
        events: &mut Vec<String>,
    ) {
        match self {
            Self::Construct {
                unit,
                plot,
                improvement,
            } => {
                let changes_free_power = crate::environment::improvement_power(improvement)
                    .is_some()
                    || crate::environment::plot_has_renewable_improvement(game, plot);
                game.install_improvement(plot, improvement, actor);
                crate::research_boosts::improvement_created(rules, game, plot);
                if changes_free_power {
                    crate::environment::refresh_plot_free_power(rules, game, plot);
                }
                super::actions::construction_effects(
                    rules,
                    game,
                    actor,
                    unit,
                    plot,
                    improvement,
                    events,
                );
                crate::tactics::grant_built_improvement_fortification(rules, game, plot);
                crate::npc::city_state_improvements::constructed_improvement(
                    game,
                    actor,
                    plot,
                    improvement,
                );
            }
            Self::Repair { unit, plot } => {
                if pillage::apply_repair(rules, game, unit, plot, PillageTarget::Improvement) {
                    events.push("Repaired plot".into());
                }
            }
            Self::Clear {
                unit,
                plot,
                feature,
                removal,
            } => {
                let owner = game.board.get(plot).unwrap().owner;

                let city = { super::harvest::recipient(game, actor, plot, owner) };
                let food = super::harvest::scaled_credit(rules, game, actor, city, removal.food);
                let production =
                    super::harvest::scaled_credit(rules, game, actor, city, removal.production);
                let gold = { crate::congress::feature_clear_gold(game, feature, food, production) };
                crate::vegetation::set_feature(game, plot, None);
                // The Builder operation reports a second removal after the plot setter.
                crate::environment::record_removed_feature(game, owner);
                if let Some(city) = city {
                    let production = if production > 0 {
                        Some(super::harvest::Credit::quote(
                            rules,
                            game,
                            city,
                            crate::rules::HarvestYield::Production,
                            production,
                        ))
                    } else {
                        None
                    };
                    let food = (food > 0).then(|| {
                        super::harvest::Credit::quote(
                            rules,
                            game,
                            city,
                            crate::rules::HarvestYield::Food,
                            food,
                        )
                    });
                    let credits = [production, food];
                    for credit in credits.into_iter().flatten() {
                        super::harvest::credit_yield(rules, game, actor, city, credit, events);
                    }
                }
                {
                    super::harvest::credit_gold(rules, game, actor, gold);
                    super::actions::consume_charge(rules, game, unit);
                }
                crate::city_economy::builder_plot_changed(rules, game, plot);
                events.push("Removed feature".into());
            }
        }
    }
}

pub(crate) fn consume_charge(rules: &Ruleset, game: &mut Game, unit: UnitId) {
    super::actions::consume_charge(rules, game, unit);
}

/// Compatibility for callers asking only the environment-specific placement rules.
pub(crate) fn environment_placement(tile: &Plot, kind: ImprovementKind) -> bool {
    match kind {
        ImprovementKind::GeothermalPlant => tile.feature == Some(Feature::Geothermal),
        ImprovementKind::SolarFarm => !tile.hills && !crate::query::is_water(tile),
        ImprovementKind::WindFarm => tile.hills && !crate::query::is_water(tile),
        ImprovementKind::OffshoreWindFarm => tile.terrain == crate::model::Terrain::Coast,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MovementPoints,
        civilization::UniqueImprovement,
        model::{CivilizationKind, LeaderKind, PlayerCivilization, Terrain},
        setup::{GameConfig, new_game},
    };

    #[test]
    fn improvement_sources_preserve_replacement_priority_and_worker_order() {
        use ImprovementKind::{Camp, Farm, Mine, Pasture};

        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let (under, next) = game
            .board
            .ids()
            .filter(|&plot| unrestricted(&game, plot))
            .find_map(|plot| {
                let next = game
                    .board
                    .neighbors(plot)
                    .into_iter()
                    .find(|&id| unrestricted(&game, id))?;
                Some((plot, next))
            })
            .unwrap();
        let builder = game.units.insert(Unit {
            owner: actor,
            kind: UnitKind::Builder,
            plot: under,
            hp: 100,
            movement: MovementPoints::ONE,
            charges: 1,
            ..Unit::default()
        });
        let player = game.players.get_mut(actor).unwrap();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Germany));
        player.leader = Some(LeaderKind::LudwigIi);
        player.known_plots.clear();
        for plot in [under, next] {
            let site = Plot {
                owner: Some(actor),
                terrain: Terrain::Grassland,
                ..Plot::default()
            };
            *game.board.get_mut(plot).unwrap() = site.clone();
            player.known_plots.insert(plot, site);
            player.visible.insert(plot);
        }
        let adjacent = ImprovementDef {
            work_target: WorkTarget::AdjacentOrUnderUnit,
            ..ImprovementDef::default()
        };
        rules.improvements = [
            (Farm, adjacent.clone()),
            (Mine, ImprovementDef::default()),
            (Pasture, adjacent.clone()),
        ]
        .into_iter()
        .collect();
        let replacement = UniqueImprovement {
            constructible: true,
            replaces: Some(Farm),
            ..UniqueImprovement::default()
        };
        rules.unique_content.improvements = [
            (Farm, replacement.clone()),
            (Mine, replacement.clone()),
            (
                Camp,
                UniqueImprovement {
                    civilization: player.major_civilization(),
                    leader: player.leader,
                    ..replacement
                },
            ),
        ]
        .into_iter()
        .collect();
        let improve = |improvement, plot| Command::ImproveTile {
            builder,
            plot,
            improvement,
        };
        let check = |rules: &Ruleset, game: &Game, farm, camp| {
            let orders = Orders::new(rules, game, actor, game.players.get(actor).unwrap(), None);
            let expected = [(Farm, under), (Farm, next)]
                .into_iter()
                .filter(|_| farm)
                .chain([(Mine, under), (Pasture, under), (Pasture, next)])
                .map(|(kind, plot)| improve(kind, plot))
                .collect::<Vec<_>>();
            assert_eq!(orders.options(builder), expected);
            for (kind, plot) in [(Camp, under), (Farm, next), (Mine, next), (Pasture, next)] {
                let command = improve(kind, plot);
                let allowed = expected.contains(&command);
                assert_eq!(orders.allows(builder, &command), allowed);
                let prepared = prepare(rules, game, actor, &command, None);
                assert_eq!(prepared.is_ok(), allowed);
                if kind == Camp {
                    assert_eq!(prepared.err().as_deref(), Some(camp));
                }
            }
        };

        check(&rules, &game, false, "unknown improvement");
        rules.improvements.insert(Camp, adjacent);
        rules
            .unique_content
            .improvements
            .get_mut(Camp)
            .unwrap()
            .constructible = false;
        check(
            &rules,
            &game,
            false,
            "improvement unavailable or prerequisites missing",
        );

        // Either ownership mismatch skips Camp. Farm's declaration then wins
        // its own replacement priority ahead of Mine.
        game.players.get_mut(actor).unwrap().leader = Some(LeaderKind::FrederickBarbarossa);
        check(
            &rules,
            &game,
            true,
            "improvement unavailable or prerequisites missing",
        );
        let player = game.players.get_mut(actor).unwrap();
        player.leader = Some(LeaderKind::LudwigIi);
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::France));
        check(
            &rules,
            &game,
            true,
            "improvement unavailable or prerequisites missing",
        );
    }
}
