//! Charged work uses one actor-known assessment for commands and action menus.
//! Feature removal shares prerequisites and credits with construction and harvesting.
use super::*;
use crate::{
    civilization::{self, ContentKind},
    model::{Player, Plot},
    rules::{WorkTarget, WorkerCapabilities},
    visibility::Observation,
};
use serde::{Deserialize, Serialize};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
};

/// Derived bounded permission facts for external decisions, not authoritative state.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Facts {
    pub ready_units: BTreeSet<UnitId>,
    pub unrestricted_sites: BTreeSet<PlotId>,
    pub clear_allowed: Vec<Feature>,
    /// Bounded placement permissions at reachable work targets. Like founding
    /// permission, this reveals constructibility without hidden blocker records.
    pub placement: BTreeMap<PlotId, BTreeSet<String>>,
}

pub(crate) fn unrestricted(game: &Game, plot: PlotId) -> bool {
    !crate::production::wonder_site_reserved(game, plot)
        && crate::geography::natural_wonder_at(game, plot).is_none()
        && !crate::culture::protected_plot(game, plot)
        && !crate::air::fallout_at(game, plot)
}
pub(crate) fn improvement_repair_available(tile: &Plot, drought: bool) -> bool {
    tile.improvement.as_ref().is_some_and(|i| {
        i.pillaged && !(drought && crate::environment::drought_affects_improvement(&i.kind))
    })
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

pub(crate) fn observe(
    rules: &Ruleset,
    game: &Game,
    view: &Observation,
    include_placement: bool,
) -> Facts {
    let actor = view.player_id;
    let mut facts = Facts {
        clear_allowed: [Feature::Woods, Feature::Rainforest, Feature::Marsh]
            .into_iter()
            .filter(|&feature| crate::congress::feature_clear_allowed(game, feature))
            .collect(),
        ..Facts::default()
    };
    let mut targets = BTreeSet::new();
    let mut construction_targets = BTreeSet::new();
    let adjacent_work = rules
        .improvements
        .values()
        .any(|d| d.work_target == WorkTarget::AdjacentOrUnderUnit);
    for (id, observed) in &view.units {
        let Some(unit) = &observed.owned else {
            continue;
        };
        if crate::trade::is_active_trader(game, *id) {
            continue;
        }
        facts.ready_units.insert(*id);
        if unit.charges == 0 || unit.movement.is_empty() {
            continue;
        }
        let can_construct = rules
            .units
            .get(unit.kind.as_str())
            .is_some_and(|d| d.can_improve);
        let work = capabilities(rules, unit);
        if can_construct
            || unit.kind == "military_engineer"
            || work.repair
            || !work.clear_features.is_empty()
        {
            targets.insert(unit.plot);
        }
        if can_construct {
            construction_targets.insert(unit.plot);
            if adjacent_work {
                construction_targets.extend(game.board.neighbors(unit.plot));
            }
        }
    }
    targets.extend(construction_targets.iter().copied());
    for plot in targets {
        if !view.visible.contains(&plot) {
            continue;
        }
        if unrestricted(game, plot) {
            facts.unrestricted_sites.insert(plot);
        }
        if !include_placement || !construction_targets.contains(&plot) {
            continue;
        }
        let Some(tile) = view.known_tiles.get(&plot) else {
            continue;
        };
        if !facts.unrestricted_sites.contains(&plot)
            || tile.owner != Some(actor)
            || tile.city.is_some()
            || tile.district.is_some()
            || tile.wonder.is_some()
            || tile.improvement.is_some()
        {
            continue;
        }
        for (kind, definition) in &rules.improvements {
            if !civilization::content_available(rules, &view.player, ContentKind::Improvement, kind)
                || !requirements(&view.player, &definition.requirements, |key| {
                    stored_resource(&view.player, key)
                })
            {
                continue;
            }
            // Only constructibility is public. Hidden blocker identities and
            // unrevealed resource records never leave this bounded adapter.
            if placement_truth(rules, game, actor, plot, kind).is_ok() {
                facts
                    .placement
                    .entry(plot)
                    .or_default()
                    .insert(kind.clone());
            }
        }
    }
    facts
}

pub(crate) fn capabilities(rules: &Ruleset, unit: &Unit) -> WorkerCapabilities {
    let mut out = rules
        .units
        .get(unit.kind.as_str())
        .map(|d| d.worker.clone())
        .unwrap_or_default();
    out.remove_improvements |= rules
        .units
        .get(unit.kind.as_str())
        .is_some_and(|d| d.can_remove_improvements)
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

pub(super) enum Plan<K = String> {
    Construct {
        unit: UnitId,
        plot: PlotId,
        improvement: K,
    },
    Repair {
        unit: UnitId,
        plot: PlotId,
        repair_improvement: bool,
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
    actor: PlayerId,
    player: &'a Player,
    unit: &'a Unit,
    tile: &'a Plot,
    resource: Option<&'a str>,
    target: PlotId,
    geometry: crate::hex::HexGeometry,
    ready: bool,
    unrestricted: bool,
    drought: bool,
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
    kind: &str,
    tile: &Plot,
    ns: &[(&Plot, Option<&str>)],
    city_tiles: Option<Vec<&Plot>>,
    appeal: Option<i32>,
) -> Result<(), &'static str> {
    let adjacent = || {
        ns.iter()
            .any(|(t, _)| t.improvement.as_ref().is_some_and(|i| i.kind == kind))
    };
    if rules.improvements[kind].disallow_adjacent_same_kind && adjacent() {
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

fn assess_core<'a>(
    rules: &Ruleset,
    input: Input<'_>,
    builder: UnitId,
    work: Work<'a>,
    has_resource: impl FnOnce(&str) -> bool,
    placement_allowed: impl FnOnce(&str) -> bool,
) -> Result<Plan<&'a str>, &'static str> {
    let Input {
        actor,
        player,
        unit: u,
        tile,
        resource,
        target,
        geometry,
        ready,
        unrestricted,
        drought,
        clear_allowed,
    } = input;
    if !ready || u.owner != actor || u.movement.is_empty() || u.charges == 0 {
        return Err("worker needs a charge and movement without pending orders");
    }
    if tile.feature.is_some_and(Feature::is_fire_affected) {
        return Err("wait for vegetation to regrow before working this tile");
    }
    if !unrestricted
        || (tile.owner != Some(actor)
            && !(matches!(work, Work::Repair)
                && crate::tactics::pillage::neutral_engineer_infrastructure(tile)))
        || tile.city.is_some()
        || tile.district.is_some()
        || tile.wonder.is_some()
    {
        return Err("work target must be owned, undeveloped and unprotected");
    }
    match work {
        Work::Improve { plot, improvement } => {
            if plot != target {
                return Err("inconsistent worker target");
            }
            let d = rules
                .improvements
                .get(improvement)
                .ok_or("unknown improvement")?;
            let actor_def = rules
                .units
                .get(u.kind.as_str())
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
            if !civilization::content_available(
                rules,
                player,
                ContentKind::Improvement,
                improvement,
            ) || !requirements(player, &d.requirements, has_resource)
            {
                return Err("improvement unavailable or prerequisites missing");
            }
            if tile.improvement.is_some() {
                return Err("plot already improved");
            }
            if d.requires_resource_free && resource.is_some() {
                return Err("improvement requires a resource-free plot");
            }
            if tile
                .feature
                .is_some_and(|f| f == Feature::Ice || d.forbidden_features.contains(&f))
            {
                return Err("improvement forbids this feature");
            }
            if improvement == "lumber_mill"
                && !(tile.feature == Some(Feature::Woods)
                    || (tile.feature == Some(Feature::Rainforest)
                        && player.civics.contains("mercantilism")))
            {
                return Err("lumber mill requires woods or rainforest with Mercantilism");
            }
            if d.requires_hills
                && !tile.hills
                && !resource.is_some_and(|r| d.valid_resources.iter().any(|key| key == r))
            {
                return Err("improvement requires hills");
            }
            if !d.valid_terrains.is_empty() && !d.valid_terrains.contains(&tile.terrain) {
                return Err("invalid improvement terrain");
            }
            if !d.valid_resources.is_empty()
                && !matches!(improvement, "farm" | "mine")
                && !resource.is_some_and(|r| d.valid_resources.iter().any(|key| key == r))
            {
                return Err("improvement requires matching resource");
            }
            if !placement_allowed(improvement) {
                return Err("improvement placement permission unavailable");
            }
            Ok(Plan::Construct {
                unit: builder,
                plot,
                improvement,
            })
        }
        Work::Repair => {
            if !capabilities(rules, u).repair {
                return Err("unit cannot repair improvements");
            }
            let repair_improvement = improvement_repair_available(tile, drought);
            if !tile.route_is_pillaged() && !repair_improvement {
                return Err("nothing to repair");
            }
            Ok(Plan::Repair {
                unit: builder,
                plot: u.plot,
                repair_improvement,
            })
        }
        Work::Clear => {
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
                removal: crate::feature_removal::assess_plot(player, tile)?,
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
    if !rules.improvements.contains_key(kind) {
        return Err("unknown improvement");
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
    placement(rules, actor, kind, tile, &neighbors, city_tiles, appeal)
}

pub(super) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    command: &Command,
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
            actor,
            player,
            unit,
            tile,
            resource: revealed_resource(rules, game, actor, tile),
            target,
            geometry: game.board.geometry(),
            ready: !crate::trade::is_active_trader(game, id),
            unrestricted: unrestricted(game, target),
            drought: crate::environment::drought_at(game, target),
            clear_allowed: tile
                .feature
                .is_some_and(|f| crate::congress::feature_clear_allowed(game, f)),
        },
        id,
        work,
        |key| stored_resource(player, key),
        |improvement| placement_truth(rules, game, actor, target, improvement).is_ok(),
    )
    .map(Plan::into_owned)
    .map_err(str::to_owned)
}

fn assess(rules: &Ruleset, view: &Observation, command: &Command) -> Result<(), &'static str> {
    let (id, work) = Work::from_command(command).ok_or("not a worker command")?;
    let unit = view
        .units
        .iter()
        .find(|(key, _)| *key == id)
        .and_then(|(_, u)| u.owned.as_ref())
        .ok_or("worker is not owned")?;
    let target = work.target(unit);
    if !view.visible.contains(&target) {
        return Err("work target must be visible");
    }
    let tile = view.known_tiles.get(&target).ok_or("unknown work target")?;
    let facts = view.worker.as_ref().ok_or("worker facts unavailable")?;
    assess_core(
        rules,
        Input {
            actor: view.player_id,
            player: &view.player,
            unit,
            tile,
            resource: tile.resource.as_deref(),
            target,
            geometry: crate::hex::HexGeometry::new(view.width, view.height, view.wrap_x)
                .ok_or("invalid board dimensions")?,
            ready: facts.ready_units.contains(&id),
            unrestricted: facts.unrestricted_sites.contains(&target),
            drought: crate::environment::known_drought_at(view, target),
            clear_allowed: tile
                .feature
                .is_some_and(|f| facts.clear_allowed.contains(&f)),
        },
        id,
        work,
        |key| stored_resource(&view.player, key),
        |improvement| {
            facts
                .placement
                .get(&target)
                .is_some_and(|kinds| kinds.contains(improvement))
        },
    )
    .map(|_| ())
}

pub(crate) fn observed_choices(rules: &Ruleset, view: &Observation) -> Vec<Command> {
    let mut out = Vec::new();
    if view
        .pending_obligations
        .iter()
        .any(|need| need.priority().blocking_message().is_some())
    {
        return out;
    }
    for (builder, u) in &view.units {
        let Some(unit) = &u.owned else { continue };
        if unit.charges == 0
            || unit.movement.is_empty()
            || !view
                .worker
                .as_ref()
                .is_some_and(|f| f.ready_units.contains(builder))
        {
            continue;
        }
        for command in [
            Command::RepairTile { builder: *builder },
            Command::RemoveFeature { builder: *builder },
        ] {
            if assess(rules, view, &command).is_ok() {
                out.push(command);
            }
        }
        if !rules
            .units
            .get(unit.kind.as_str())
            .is_some_and(|d| d.can_improve)
        {
            continue;
        }
        for (improvement, definition) in &rules.improvements {
            let mut plots = vec![u.plot];
            if definition.work_target == WorkTarget::AdjacentOrUnderUnit
                && let Some(g) = crate::hex::HexGeometry::new(view.width, view.height, view.wrap_x)
            {
                plots.extend(g.neighbors(u.plot));
            }
            for plot in plots {
                let command = Command::ImproveTile {
                    builder: *builder,
                    plot,
                    improvement: improvement.clone(),
                };
                if assess(rules, view, &command).is_ok() {
                    out.push(command);
                }
            }
        }
    }
    out
}

pub(crate) fn builder(command: &Command) -> Option<UnitId> {
    match command {
        Command::RemoveImprovement { builder } | Command::HarvestResource { builder, .. } => {
            Some(*builder)
        }
        _ => Work::from_command(command).map(|(builder, _)| builder),
    }
}

/// Worker permission at an actor-owned unit, using the same visible remembered
/// plots and bounded work permissions as the observation export.
pub(crate) struct Orders<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    luxuries: OnceCell<BTreeMap<String, i32>>,
}

impl<'a> Orders<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
    ) -> Self {
        Self {
            rules,
            game,
            actor,
            player,
            luxuries: OnceCell::new(),
        }
    }

    pub(crate) fn allows(&self, builder: UnitId, command: &Command) -> bool {
        let Some(unit) = self.ready_unit(builder) else {
            return false;
        };
        if let Some((_, work)) = Work::from_command(command) {
            return self
                .site(unit, work.target(unit))
                .is_some_and(|site| self.assess(builder, site, work));
        }
        self.site(unit, unit.plot)
            .is_some_and(|site| self.harvest(site).allows(self.rules, self.game, command))
    }

    pub(crate) fn options(&self, builder: UnitId) -> Vec<Command> {
        let Some(unit) = self.ready_unit(builder) else {
            return Vec::new();
        };
        let under = self.site(unit, unit.plot);
        let mut out = Vec::new();
        if unit.charges > 0 {
            if let Some(site) = under {
                if self.assess(builder, site, Work::Repair) {
                    out.push(Command::RepairTile { builder });
                }
                if self.assess(builder, site, Work::Clear) {
                    out.push(Command::RemoveFeature { builder });
                }
            }
            if self
                .rules
                .units
                .get(unit.kind.as_str())
                .is_some_and(|d| d.can_improve)
            {
                self.extend_improvements(builder, unit, under, &mut out);
            }
        }
        if let Some(site) = under {
            self.harvest(site)
                .extend_options(self.rules, self.game, builder, &mut out);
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
            actor: self.actor,
            player: self.player,
            unit,
            tile,
            resource: tile.resource.as_deref(),
            target,
            geometry: self.game.board.geometry(),
            ready: true,
            unrestricted: unrestricted(self.game, target),
            drought: crate::environment::drought_at(self.game, target),
            clear_allowed: tile.feature.is_some_and(|feature| {
                matches!(
                    feature,
                    Feature::Woods | Feature::Rainforest | Feature::Marsh
                ) && crate::congress::feature_clear_allowed(self.game, feature)
            }),
        })
    }

    fn assess(&self, builder: UnitId, site: Input<'a>, work: Work<'_>) -> bool {
        assess_core(
            self.rules,
            site,
            builder,
            work,
            |key| self.has_resource(key),
            |improvement| {
                // Use the export's local permission even when a placement rule
                // depends on a hidden blocker. Its identity stays undisclosed.
                placement_truth(self.rules, self.game, self.actor, site.target, improvement).is_ok()
            },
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
        let adjacent = OnceCell::new();
        for (improvement, def) in &self.rules.improvements {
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
                if self.assess(builder, site, Work::Improve { plot, improvement }) {
                    out.push(Command::ImproveTile {
                        builder,
                        plot,
                        improvement: improvement.clone(),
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

impl Plan<&str> {
    fn into_owned(self) -> Plan {
        match self {
            Self::Construct {
                unit,
                plot,
                improvement,
            } => Plan::Construct {
                unit,
                plot,
                improvement: improvement.to_owned(),
            },
            Self::Repair {
                unit,
                plot,
                repair_improvement,
            } => Plan::Repair {
                unit,
                plot,
                repair_improvement,
            },
            Self::Clear {
                unit,
                plot,
                feature,
                removal,
            } => Plan::Clear {
                unit,
                plot,
                feature,
                removal,
            },
        }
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
                game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                    kind: improvement.clone(),
                    pillaged: false,
                });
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
            }
            Self::Repair {
                unit,
                plot,
                repair_improvement,
            } => {
                let tile = game.board.get_mut(plot).unwrap();
                tile.route_pillaged = false;
                if repair_improvement {
                    tile.improvement.as_mut().unwrap().pillaged = false;
                    if crate::environment::plot_has_renewable_improvement(game, plot) {
                        crate::environment::refresh_plot_free_power(rules, game, plot);
                    }
                }
                let unit = game.units.get_mut(unit).unwrap();
                unit.resume_attention();
                unit.movement = crate::MovementPoints::ZERO;
                events.push("Repaired plot".into());
            }
            Self::Clear {
                unit,
                plot,
                feature,
                removal,
            } => {
                let credit = game
                    .cities
                    .iter()
                    .find(|(_, c)| c.owner == actor && c.territory.contains(&plot))
                    .filter(|_| removal.food > 0 || removal.production > 0)
                    .map(|(id, _)| {
                        // Quote both yields before clearing, charge consumption or callbacks.
                        let food =
                            super::harvest::scaled_credit(rules, game, actor, id, removal.food);
                        let raw_production = super::harvest::scaled_credit(
                            rules,
                            game,
                            actor,
                            id,
                            removal.production,
                        );
                        let production = (raw_production > 0).then(|| {
                            super::harvest::Credit::quote(
                                rules,
                                game,
                                id,
                                crate::rules::HarvestYield::Production,
                                raw_production,
                            )
                        });
                        let gold = crate::congress::feature_clear_gold(
                            game,
                            feature,
                            food,
                            raw_production,
                        );
                        (id, food, production, gold)
                    });
                crate::vegetation::set_feature(game, plot, None);
                let owner = game.board.get(plot).unwrap().owner;
                // The Builder operation reports a second removal after the plot setter.
                crate::environment::record_feature_notifications(game, owner, 1, None);
                super::actions::consume_charge(rules, game, unit);
                if let Some((id, food, production, gold)) = credit {
                    let p = game.players.get_mut(actor).unwrap();
                    p.add_generated_gold_saturating(gold);
                    if food > 0 {
                        super::harvest::credit_yield(
                            rules,
                            game,
                            actor,
                            id,
                            super::harvest::Credit::quote(
                                rules,
                                game,
                                id,
                                crate::rules::HarvestYield::Food,
                                food,
                            ),
                            events,
                        );
                    }
                    if let Some(production) = production {
                        super::harvest::credit_yield(rules, game, actor, id, production, events);
                    }
                    crate::city_economy::assign_citizens(rules, game, id);
                }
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
