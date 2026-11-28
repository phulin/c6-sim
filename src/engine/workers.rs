//! Charged work uses one actor-known assessment for commands and action menus.
//! Feature removal shares prerequisites and credits with construction and harvesting.
use super::*;
use crate::{
    civilization::{self, ContentKind},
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
) -> Option<&'a str> {
    let key = tile.resource.as_deref()?;
    let player = game.players.get(actor)?;
    let hidden = rules
        .resources
        .get(key)
        .and_then(|d| d.reveal_technology.as_ref())
        .is_some_and(|tech| !player.technologies.contains(tech));
    (!hidden || crate::culture::resource_revealed(game, actor, key)).then_some(key)
}

pub(crate) fn capabilities(rules: &Ruleset, unit: &Unit) -> WorkerCapabilities {
    let definition = rules.units.get_kind(&unit.kind);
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
    let kind = unit.kind.as_str();
    // Unit::charges also represents spreads, artifacts, parks and founding a religion.
    match kind {
        "builder" | "military_engineer" | "legion" | "toa" | "nau" => true,
        "archaeologist" | "great_prophet" | "naturalist" | "mountie" => false,
        _ if crate::religion::religious_kind(kind) => false,
        _ => {
            unit.inherited_worker.repair
                || rules
                    .units
                    .get_kind(&unit.kind)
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
    resource: Option<&'a str>,
    target: PlotId,
    geometry: crate::hex::HexGeometry,
    ready: bool,
    unrestricted: bool,
    clear_allowed: bool,
}

fn requirements(
    player: &Player,
    r: &crate::rules::Requirements,
    has_resource: impl FnOnce(&str) -> bool,
) -> bool {
    r.technology
        .as_ref()
        .is_none_or(|k| player.technologies.contains(k))
        && r.civic.as_ref().is_none_or(|k| player.civics.contains(k))
        && r.resource.as_deref().is_none_or(has_resource)
}

fn stored_resource(player: &Player, key: &str) -> bool {
    player.resources.get(key).copied().unwrap_or(0) > 0
}

#[derive(Clone, Copy)]
enum Work<'a> {
    Improve { plot: PlotId, improvement: &'a str },
    Repair,
    Clear,
}

impl<'a> Work<'a> {
    fn from_command(command: &'a Command) -> Option<(UnitId, Self)> {
        match command {
            Command::ImproveTile {
                builder,
                plot,
                improvement,
            } => Some((
                *builder,
                Self::Improve {
                    plot: *plot,
                    improvement,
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
    (kind, definition): (&ImprovementKind, &ImprovementDef),
    tile: &Plot,
    ns: &[(&Plot, Option<&str>)],
    city_tiles: Option<Vec<&Plot>>,
    appeal: Option<i32>,
) -> Result<(), &'static str> {
    let adjacent = || {
        ns.iter()
            .any(|(t, _)| t.improvement.as_ref().is_some_and(|i| &i.kind == kind))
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
                .all(|t| !t.improvement.as_ref().is_some_and(|i| &i.kind == kind))
        })
    };
    let kind = kind.as_str();
    let valid = match kind {
        "chemamull" => appeal.is_some_and(|v| v >= 4),
        "open_air_museum" => unique_city(),
        "hacienda" => matches!(
            tile.terrain,
            crate::model::Terrain::Grassland | crate::model::Terrain::Plains
        ),
        "outback_station" => {
            matches!(
                tile.terrain,
                crate::model::Terrain::Grassland | crate::model::Terrain::Plains
            ) && !tile.hills
                || tile.terrain == crate::model::Terrain::Desert
        }
        "terrace_farm" => {
            tile.hills
                && matches!(
                    tile.terrain,
                    crate::model::Terrain::Grassland
                        | crate::model::Terrain::Plains
                        | crate::model::Terrain::Desert
                )
        }
        "stepwell" => !tile.hills && !adjacent(),
        "kurgan" | "ziggurat" => !tile.hills,
        "mekewap" | "chateau" => bonus_or_luxury() && !adjacent(),
        "sphinx" => tile.terrain != crate::model::Terrain::Snow && !adjacent(),
        "rock_hewn_church" => tile.hills && !adjacent(),
        "pairidaeza" => {
            !matches!(
                tile.terrain,
                crate::model::Terrain::Snow | crate::model::Terrain::Tundra
            ) && !adjacent()
        }
        "polder" => {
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
        "kampung" => ns.iter().any(|(_, resource)| {
            resource
                .and_then(|k| rules.resources.get(k))
                .is_some_and(|d| d.improvement == "fishing_boats")
        }),
        "great_wall" => ns.iter().any(|(t, _)| t.owner != Some(actor)),
        "golf_course" | "ice_hockey_rink" => {
            (kind != "golf_course" || tile.terrain != crate::model::Terrain::Desert)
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
    resource: Option<&'a str>,
    target: PlotId,
}

impl ImprovementSite<'_> {
    fn assess(
        &self,
        rules: &Ruleset,
        kind: &ImprovementKind,
        definition: &ImprovementDef,
        has_resource: impl FnOnce(&str) -> bool,
    ) -> Result<(), &'static str> {
        let improvement = kind.as_str();
        let tile = self.tile;
        let resource = self.resource;
        if !civilization::content_available(rules, self.player, ContentKind::Improvement, improvement)
            || !requirements(self.player, &definition.requirements, has_resource)
        {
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
        if improvement == "lumber_mill"
            && !(tile.feature == Some(Feature::Woods)
                || (tile.feature == Some(Feature::Rainforest)
                    && self.player.civics.contains("mercantilism")))
        {
            return Err("lumber mill requires woods or rainforest with Mercantilism");
        }
        if definition.requires_hills
            && !tile.hills
            && !resource.is_some_and(|r| definition.valid_resources.iter().any(|key| key == r))
        {
            return Err("improvement requires hills");
        }
        if !definition.valid_terrains.is_empty() && !definition.valid_terrains.contains(&tile.terrain)
        {
            return Err("invalid improvement terrain");
        }
        if !definition.valid_resources.is_empty()
            && !matches!(improvement, "farm" | "mine")
            && !resource.is_some_and(|r| definition.valid_resources.iter().any(|key| key == r))
        {
            return Err("improvement requires matching resource");
        }
        // Placement may depend on a hidden blocker. Keep the rejection local.
        placement_truth_for(rules, self.game, self.actor, self.target, (kind, definition))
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
    kind: &ImprovementKind,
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
    .assess(rules, kind, definition, |key| stored_resource(player, key))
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

fn assess_core<'a>(
    rules: &Ruleset,
    input: Input<'_>,
    builder: UnitId,
    work: Work<'_>,
    has_resource: impl FnOnce(&str) -> bool,
    resolve_improvement: impl FnOnce(&str) -> Option<(ImprovementKind, &'a ImprovementDef)>,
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
            let (kind, d) = resolve_improvement(improvement).ok_or("unknown improvement")?;
            let actor_def = rules
                .units
                .get_kind(&u.kind)
                .ok_or("unknown worker definition")?;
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
            .assess(rules, &kind, d, has_resource)?;
            Ok(Plan::Construct {
                unit: builder,
                plot,
                improvement: kind,
            })
        }
        Work::Repair => unreachable!("repair has its own prerequisites"),
        Work::Clear => {
            if super::harvest::uses_stock_credits(rules) {
                if tile.improvement.is_some() {
                    return Err("feature removal needs an unimproved plot");
                }
                if u.kind == "great_prophet" {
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
                        || player.technologies.contains(removal.technology),
                        |catalog| {
                            catalog.feature_removal_researched(
                                feature,
                                &catalog.technology_completions(player),
                            )
                        },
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
    kind: &str,
) -> Result<(), &'static str> {
    if matches!(kind, "industry" | "corporation") {
        return Err("use the dedicated Industry or Corporation action");
    }
    let definition = rules.improvements.get(kind).ok_or("unknown improvement")?;
    let kind = game.improvement_kind_for_key(kind);
    placement_truth_for(rules, game, actor, plot, (&kind, definition))
}

fn placement_truth_for(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
    candidate: (&ImprovementKind, &ImprovementDef),
) -> Result<(), &'static str> {
    let kind = candidate.0.as_str();
    if matches!(kind, "industry" | "corporation") {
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
    let city_tiles = if matches!(kind, "open_air_museum" | "golf_course" | "ice_hockey_rink") {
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
    let appeal =
        (kind == "chemamull").then(|| i32::from(crate::geography::appeal_value(game, plot)));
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
        |key| resolve_improvement(rules, game, catalog, key),
        catalog,
    )
    .map_err(str::to_owned)
}

fn resolve_improvement<'r>(
    rules: &'r Ruleset,
    game: &Game,
    catalog: Option<&ConstructionCatalog<'_, 'r>>,
    key: &str,
) -> Option<(ImprovementKind, &'r ImprovementDef)> {
    match catalog {
        Some(catalog) => catalog.improvements().resolve(key),
        None => rules
            .improvements
            .get(key)
            .map(|def| (game.improvement_kind_for_key(key), def)),
    }
}

#[cfg(test)]
pub(crate) fn builder(command: &Command) -> Option<UnitId> {
    match command {
        Command::RemoveImprovement { builder } | Command::HarvestResource { builder, .. } => {
            Some(*builder)
        }
        _ => Work::from_command(command).map(|(builder, _)| builder),
    }
}

/// Worker permission at an actor-owned unit, using the same visible remembered
/// plots and bounded work permissions.
pub(crate) struct Orders<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    luxuries: OnceCell<BTreeMap<String, i32>>,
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
                .get_kind(&unit.kind)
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
            resource: tile.resource.as_deref(),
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
        work: Work<'_>,
        candidate: Option<(&ImprovementKind, &'a ImprovementDef)>,
    ) -> bool {
        assess_core(
            self.rules,
            site,
            builder,
            work,
            |key| self.has_resource(key),
            |key| match candidate {
                Some((kind, def)) => Some((kind.clone(), def)),
                None => resolve_improvement(self.rules, self.game, self.catalog.as_ref(), key),
            },
            self.catalog.as_ref(),
        )
        .is_ok()
    }

    fn has_resource(&self, key: &str) -> bool {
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
                .contains_key(key)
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
        match &self.catalog {
            Some(catalog) => {
                self.extend_choices(builder, unit, under, out, catalog.improvements().iter())
            }
            None => self.extend_choices(
                builder,
                unit,
                under,
                out,
                self.rules
                    .improvements
                    .iter()
                    .map(|(key, def)| (key.into(), def)),
            ),
        }
    }

    fn extend_choices(
        &self,
        builder: UnitId,
        unit: &'a Unit,
        under: Option<Input<'a>>,
        out: &mut Vec<Command>,
        candidates: impl Iterator<Item = (ImprovementKind, &'a ImprovementDef)>,
    ) {
        let adjacent = OnceCell::new();
        for (kind, def) in candidates {
            let improvement = kind.as_str();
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
                    Some((&kind, def)),
                ) {
                    out.push(Command::ImproveTile {
                        builder,
                        plot,
                        improvement: improvement.to_owned(),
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
                let changes_free_power = crate::environment::improvement_power(&improvement)
                    .is_some()
                    || crate::environment::plot_has_renewable_improvement(game, plot);
                game.install_improvement(plot, improvement.clone(), actor);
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
                    &improvement,
                    events,
                );
                crate::tactics::grant_built_improvement_fortification(rules, game, plot);
                crate::npc::city_state_improvements::constructed_improvement(
                    game, actor, plot, improvement.as_str(),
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
                let stock = super::harvest::uses_stock_credits(rules);
                let city = if stock {
                    super::harvest::recipient(game, actor, plot, owner)
                } else {
                    game.cities.iter().find_map(|(id, city)| {
                        (city.owner == actor && city.territory.contains(&plot)).then_some(id)
                    })
                };
                let food = super::harvest::scaled_credit(rules, game, actor, city, removal.food);
                let production =
                    super::harvest::scaled_credit(rules, game, actor, city, removal.production);
                let gold = if stock || city.is_some() {
                    crate::congress::feature_clear_gold(game, feature, food, production)
                } else {
                    0
                };
                let authored_production = if stock {
                    None
                } else {
                    city.filter(|_| production > 0).map(|city| {
                        super::harvest::Credit::quote(
                            rules,
                            game,
                            city,
                            crate::rules::HarvestYield::Production,
                            production,
                        )
                    })
                };
                crate::vegetation::set_feature(game, plot, None);
                // The Builder operation reports a second removal after the plot setter.
                crate::environment::record_removed_feature(game, owner);
                if !stock {
                    super::actions::consume_charge(rules, game, unit);
                    super::harvest::credit_gold(rules, game, actor, gold);
                }
                if let Some(city) = city {
                    let production = if stock && production > 0 {
                        Some(super::harvest::Credit::quote(
                            rules,
                            game,
                            city,
                            crate::rules::HarvestYield::Production,
                            production,
                        ))
                    } else {
                        authored_production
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
                    let credits = if stock {
                        [production, food]
                    } else {
                        [food, production]
                    };
                    for credit in credits.into_iter().flatten() {
                        super::harvest::credit_yield(rules, game, actor, city, credit, events);
                    }
                    if !crate::city_economy::uses_stored_workforce(rules)
                        && (removal.food > 0 || removal.production > 0)
                    {
                        crate::city_economy::assign_citizens(rules, game, city);
                    }
                }
                if stock {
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
pub(crate) fn environment_placement(tile: &Plot, kind: &str) -> bool {
    match kind {
        "geothermal_plant" => tile.feature == Some(Feature::Geothermal),
        "solar_farm" => !tile.hills && !crate::query::is_water(tile),
        "wind_farm" => tile.hills && !crate::query::is_water(tile),
        "offshore_wind_farm" => tile.terrain == crate::model::Terrain::Coast,
        _ => true,
    }
}
