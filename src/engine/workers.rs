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
use std::collections::{BTreeMap, BTreeSet};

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

pub(crate) fn observe(rules: &Ruleset, game: &Game, view: &Observation) -> Facts {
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
        if crate::tactics::unit_pending(game, *id) || crate::trade::is_active_trader(game, *id) {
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
        if !construction_targets.contains(&plot) {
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
                || !requirements(&view.player, &definition.requirements)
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

pub(super) enum Plan {
    Construct {
        unit: UnitId,
        plot: PlotId,
        improvement: String,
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
    placement_allowed: bool,
    drought: bool,
    clear_allowed: bool,
}

fn requirements(player: &Player, r: &crate::rules::Requirements) -> bool {
    r.technology
        .as_ref()
        .is_none_or(|k| player.technologies.contains(k))
        && r.civic.as_ref().is_none_or(|k| player.civics.contains(k))
        && r.resource
            .as_ref()
            .is_none_or(|k| player.resources.get(k).copied().unwrap_or(0) > 0)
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

fn assess_core(rules: &Ruleset, input: Input<'_>, command: &Command) -> Result<Plan, String> {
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
        placement_allowed,
        drought,
        clear_allowed,
    } = input;
    if !ready || u.owner != actor || u.movement.is_empty() || u.charges == 0 {
        return Err("worker needs a charge and movement without pending orders".into());
    }
    if tile.feature.is_some_and(Feature::is_fire_affected) {
        return Err("wait for vegetation to regrow before working this tile".into());
    }
    if !unrestricted
        || (tile.owner != Some(actor)
            && !(matches!(command, Command::RepairTile { .. })
                && crate::tactics::pillage::neutral_engineer_infrastructure(tile)))
        || tile.city.is_some()
        || tile.district.is_some()
        || tile.wonder.is_some()
    {
        return Err("work target must be owned, undeveloped and unprotected".into());
    }
    match command {
        Command::ImproveTile {
            builder,
            plot,
            improvement,
        } => {
            if *plot != target {
                return Err("inconsistent worker target".into());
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
                return Err("unit cannot construct ordinary improvements".into());
            }
            let adjacent = geometry.neighbors(u.plot).contains(plot);
            if *plot != u.plot && !(d.work_target == WorkTarget::AdjacentOrUnderUnit && adjacent) {
                return Err("improvement work target is out of range".into());
            }
            if !civilization::content_available(
                rules,
                player,
                ContentKind::Improvement,
                improvement,
            ) || !requirements(player, &d.requirements)
            {
                return Err("improvement unavailable or prerequisites missing".into());
            }
            if tile.improvement.is_some() {
                return Err("plot already improved".into());
            }
            if d.requires_resource_free && resource.is_some() {
                return Err("improvement requires a resource-free plot".into());
            }
            if tile
                .feature
                .is_some_and(|f| f == Feature::Ice || d.forbidden_features.contains(&f))
            {
                return Err("improvement forbids this feature".into());
            }
            if improvement == "lumber_mill"
                && !(tile.feature == Some(Feature::Woods)
                    || (tile.feature == Some(Feature::Rainforest)
                        && player.civics.contains("mercantilism")))
            {
                return Err("lumber mill requires woods or rainforest with Mercantilism".into());
            }
            if d.requires_hills
                && !tile.hills
                && !resource.is_some_and(|r| d.valid_resources.iter().any(|key| key == r))
            {
                return Err("improvement requires hills".into());
            }
            if !d.valid_terrains.is_empty() && !d.valid_terrains.contains(&tile.terrain) {
                return Err("invalid improvement terrain".into());
            }
            if !d.valid_resources.is_empty()
                && !matches!(improvement.as_str(), "farm" | "mine")
                && !resource.is_some_and(|r| d.valid_resources.iter().any(|key| key == r))
            {
                return Err("improvement requires matching resource".into());
            }
            if !placement_allowed {
                return Err("improvement placement permission unavailable".into());
            }
            Ok(Plan::Construct {
                unit: *builder,
                plot: *plot,
                improvement: improvement.clone(),
            })
        }
        Command::RepairTile { builder } => {
            if !capabilities(rules, u).repair {
                return Err("unit cannot repair improvements".into());
            }
            let repair_improvement = improvement_repair_available(tile, drought);
            if !tile.route_is_pillaged() && !repair_improvement {
                return Err("nothing to repair".into());
            }
            Ok(Plan::Repair {
                unit: *builder,
                plot: u.plot,
                repair_improvement,
            })
        }
        Command::RemoveFeature { builder } => {
            let feature = tile.feature.ok_or("feature cannot be removed")?;
            if !capabilities(rules, u).clear_features.contains(&feature) {
                return Err("unit cannot clear this feature".into());
            }
            if !clear_allowed {
                return Err("feature clearing banned by World Congress".into());
            }
            Ok(Plan::Clear {
                unit: *builder,
                plot: u.plot,
                feature,
                removal: crate::feature_removal::assess_plot(player, tile)?,
            })
        }
        _ => Err("not a worker command".into()),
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

fn command_site(command: &Command) -> Result<(UnitId, Option<PlotId>), &'static str> {
    match command {
        Command::ImproveTile { builder, plot, .. } => Ok((*builder, Some(*plot))),
        Command::RepairTile { builder } | Command::RemoveFeature { builder } => {
            Ok((*builder, None))
        }
        _ => Err("not a worker command"),
    }
}

pub(super) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    command: &Command,
) -> Result<Plan, String> {
    let (id, target) = command_site(command)?;
    let player = game.players.get(actor).ok_or("unknown player")?;
    let unit = game
        .units
        .get(id)
        .filter(|u| u.owner == actor)
        .ok_or("worker is not owned")?;
    let target = target.unwrap_or(unit.plot);
    if !player.visible.contains(&target) {
        return Err("work target must be visible".into());
    }
    let tile = game.board.get(target).ok_or("unknown work target")?;
    let placement_allowed = if let Command::ImproveTile { improvement, .. } = command {
        rules.improvements.contains_key(improvement)
            && placement_truth(rules, game, actor, target, improvement).is_ok()
    } else {
        true
    };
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
            ready: !crate::tactics::unit_pending(game, id)
                && !crate::trade::is_active_trader(game, id),
            unrestricted: unrestricted(game, target),
            placement_allowed,
            drought: crate::environment::drought_at(game, target),
            clear_allowed: tile
                .feature
                .is_some_and(|f| crate::congress::feature_clear_allowed(game, f)),
        },
        command,
    )
}

fn assess(rules: &Ruleset, view: &Observation, command: &Command) -> Result<Plan, String> {
    let (id, target) = command_site(command)?;
    let unit = view
        .units
        .iter()
        .find(|(key, _)| *key == id)
        .and_then(|(_, u)| u.owned.as_ref())
        .ok_or("worker is not owned")?;
    let target = target.unwrap_or(unit.plot);
    if !view.visible.contains(&target) {
        return Err("work target must be visible".into());
    }
    let tile = view.known_tiles.get(&target).ok_or("unknown work target")?;
    let facts = view.worker.as_ref().ok_or("worker facts unavailable")?;
    let placement_allowed = if let Command::ImproveTile { improvement, .. } = command {
        facts
            .placement
            .get(&target)
            .is_some_and(|kinds| kinds.contains(improvement))
    } else {
        true
    };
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
            placement_allowed,
            drought: crate::environment::known_drought_at(view, target),
            clear_allowed: tile
                .feature
                .is_some_and(|f| facts.clear_allowed.contains(&f)),
        },
        command,
    )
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
                crate::vegetation::remove(game.board.get_mut(plot).unwrap());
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
