mod actions;
pub(crate) mod capture;
mod combat_context;
pub(crate) mod defeat;
mod harvest;
pub(crate) mod workers;
pub(crate) use harvest::{
    observe_work as observed_harvest_work, observed_choices as observed_harvest_choices,
};
mod knowledge;
pub(crate) use crate::lifecycle::remove_unit;
pub(crate) use actions::obligations as observed_obligations;
pub(crate) use combat_context::terrain_and_fortification_defense;
pub(crate) use knowledge::observed_primitive_choices;
mod events;
pub use events::{
    CombatKiller, Flow, GameEvent, ProductionSource, ResolutionPhase, emit_game_event,
};
/// Pre-release simulator snapshot contract; incompatible schemas reject explicitly.
pub const SNAPSHOT_VERSION: u32 = 55;
mod commands;
mod routes;
mod turn;
use crate::{
    ids::*,
    model::{City, District, Feature, Game, Improvement, Phase, PlayerKind, Unit},
    modifier::UnitAcquisitionSource,
    rules::Ruleset,
};
pub use commands::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
pub(crate) use turn::initialize_first_activation;

pub struct Simulator {
    pub rules: Arc<Ruleset>,
    pub game: Game,
}
#[derive(Serialize, Deserialize)]
struct Snapshot {
    format: String,
    version: u32,
    ruleset: String,
    rules_digest: String,
    game: Game,
}
impl Simulator {
    pub fn new(rules: Arc<Ruleset>, mut game: Game) -> Result<Self, Error> {
        if game.schema_version != SNAPSHOT_VERSION || game.ruleset_id != rules.id {
            return Err(Error::Snapshot(
                "schema or ruleset identity mismatch".into(),
            ));
        }
        if matches!(
            game.systems.district_pricing,
            crate::district_pricing::State::Uninitialized
        ) {
            crate::district_pricing::initialize(&rules, &mut game);
        }
        crate::validation::validate_game(&rules, &game).map_err(Error::Snapshot)?;
        crate::environment::initialize_river_flood_history(&mut game);
        crate::culture::initialize_visiting_tourists(&mut game);
        crate::culture::settle_dominance(&mut game);
        Ok(Self { rules, game })
    }
    pub fn snapshot_json(&self) -> Result<String, Error> {
        #[derive(Serialize)]
        struct SnapshotRef<'a> {
            format: &'a str,
            version: u32,
            ruleset: &'a str,
            rules_digest: String,
            game: &'a Game,
        }
        serde_json::to_string(&SnapshotRef {
            format: "c6-sim",
            version: SNAPSHOT_VERSION,
            ruleset: &self.rules.id,
            rules_digest: rules_digest(&self.rules)?,
            game: &self.game,
        })
        .map_err(|e| Error::Snapshot(e.to_string()))
    }
    pub fn from_snapshot_json(rules: Arc<Ruleset>, json: &str) -> Result<Self, Error> {
        let snapshot: Snapshot =
            serde_json::from_str(json).map_err(|e| Error::Snapshot(e.to_string()))?;
        if snapshot.format != "c6-sim"
            || snapshot.version != SNAPSHOT_VERSION
            || snapshot.ruleset != rules.id
            || snapshot.rules_digest != rules_digest(&rules)?
        {
            return Err(Error::Snapshot("snapshot format or rules mismatch".into()));
        }
        if matches!(
            snapshot.game.systems.district_pricing,
            crate::district_pricing::State::Uninitialized
        ) {
            return Err(Error::Snapshot(
                "uninitialized district pricing history".into(),
            ));
        }
        Self::new(rules, snapshot.game)
    }
    fn validate_actor(&self, actor: PlayerId) -> Result<(), Error> {
        if self.game.phase == Phase::Finished || self.game.world.winner.is_some() {
            return Err(Error::GameOver);
        }
        if actor != self.game.active_player {
            return Err(Error::WrongPlayer);
        }
        Ok(())
    }
    pub fn validate(&self, actor: PlayerId, command: &Command) -> Result<(), Error> {
        self.validate_actor(actor)?;
        actions::validate(&self.rules, &self.game, actor, command).map_err(Error::Invalid)
    }
    pub fn execute(&mut self, actor: PlayerId, command: Command) -> Result<Report, Error> {
        self.validate_actor(actor)?;
        let opening_turn = self.game.turn;
        let action =
            actions::prepare(&self.rules, &self.game, actor, command).map_err(Error::Invalid)?;
        let routed_unit = match &action {
            actions::PreparedAction::UnitOrder(plan) => plan.routed_unit(),
            _ => None,
        };
        let resume_routes = routes::resolves_gate(&self.rules, &self.game, actor, &action);
        let actions::AppliedAction {
            mut events,
            movement,
        } = actions::apply(&self.rules, &mut self.game, actor, action);
        if let Some(unit) = routed_unit {
            routes::advance(&self.rules, &mut self.game, unit, &mut events);
        }
        events::publish_decisions(&self.rules, &mut self.game, &mut events);
        if resume_routes || (opening_turn, actor) != (self.game.turn, self.game.active_player) {
            routes::advance_activation(&self.rules, &mut self.game, &mut events);
        }
        Ok(Report {
            movement: movement.map(|attempt| attempt.finish(&self.game)),
            events,
            next_player: (self.game.phase != Phase::Finished).then_some(self.game.active_player),
            round: self.game.turn,
        })
    }
    pub fn decision(&self) -> Decision {
        self.decision_frame()
            .map(Decision::from)
            .unwrap_or_else(|error| match error {
                Error::GameOver => Decision {
                    player: self.game.active_player,
                    turn: self.game.turn,
                    mandatory: Vec::new(),
                    action_space: Default::default(),
                    legal_commands: Vec::new(),
                },
                error => panic!("validated game has an actor observation: {error}"),
            })
    }
}

fn rules_digest(rules: &Ruleset) -> Result<String, Error> {
    let bytes = serde_json::to_vec(rules).map_err(|e| Error::Snapshot(e.to_string()))?;
    let mut hash = 0xcbf29ce484222325u64;
    // Bind snapshots to the mechanics revision as well as installed definitions.
    for b in b"c6-sim/rules/mechanics/v330\0".iter().copied().chain(bytes) {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    Ok(format!("fnv1a64:{hash:016x}"))
}

/// Transfer ownership while keeping authoritative membership and plot references coherent.
/// Callers choose the recipient externally or through an explicit NPC system.
pub fn transfer_city(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    new_owner: PlayerId,
) -> Result<(), String> {
    crate::lifecycle::transfer_city(rules, game, city, new_owner)
}

/// Resolve completion of the selected order once it has enough work.
pub fn complete_city_production(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    trace: &mut Vec<String>,
) -> bool {
    let result = resolve_city_production(rules, game, city, false, trace);
    if result == ProductionResolution::NotReady {
        // Direct production credits can finish outer-defense recovery in place.
        crate::production::advance_queue(rules, game, city);
    }
    result == ProductionResolution::Completed
}

#[derive(PartialEq, Eq)]
enum ProductionResolution {
    NotReady,
    Unavailable,
    DeploymentBlocked,
    Completed,
}

fn resolve_city_production(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    defer_citizens: bool,
    trace: &mut Vec<String>,
) -> ProductionResolution {
    let Some(c) = game.cities.get(city) else {
        return ProductionResolution::NotReady;
    };
    let Some(item) = c.production.clone() else {
        return ProductionResolution::NotReady;
    };
    if !game.players.contains(c.owner) {
        return ProductionResolution::Unavailable;
    }
    if crate::fortifications::recovery(rules, &item) {
        return ProductionResolution::NotReady;
    }
    let Some(cost) = crate::query::production_cost_in_city(rules, game, city, &item) else {
        return ProductionResolution::NotReady;
    };
    if crate::production::progress(game, city) < cost {
        return ProductionResolution::NotReady;
    }
    let placement = if let Production::Unit(key) = &item {
        // Direct completion can encounter a ready order after a museum changes.
        // Check that the simulator can record a home before spending its investment.
        if key.as_str() == "archaeologist"
            && let Err(reason) = crate::culture::archaeologist_home_capacity(game, city)
        {
            trace.push(format!("City {} production blocked: {reason}", city.0));
            return ProductionResolution::Unavailable;
        }
        // Training checks run when work arrives. A ready front still tries to deploy.
        let deployment =
            crate::query::construction::truth_unit_recruitment(rules, game, city, key.as_str());
        if deployment.is_none()
            && !rules
                .units
                .get(key.as_str())
                .is_some_and(|unit| unit.domain == crate::rules::Domain::Air)
        {
            return ProductionResolution::DeploymentBlocked;
        }
        deployment.map(|deployment| actions::CompletionPlacement::Unit {
            deployment,
            defer_citizens,
        })
    } else {
        if crate::query::can_continue_production(rules, game, city, &item).is_err() {
            return ProductionResolution::Unavailable;
        }
        Some(actions::CompletionPlacement::Default)
    };
    crate::production::finish(game, city, &item, cost).expect("ready production investment");
    if let Some(placement) = placement {
        actions::complete_production(
            rules,
            game,
            city,
            item,
            ProductionSource::Production,
            placement,
            trace,
        );
    } else {
        trace.push(format!(
            "City {} completed aircraft production without a legal deployment slot",
            city.0
        ));
    }
    crate::production::advance_queue(rules, game, city);
    ProductionResolution::Completed
}

/// Complete one research cycle, preserving first discovery and repeat history.
/// Ordinary grants are idempotent. Each explicit repeatable grant advances a cycle.
pub fn grant_research(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    civic: bool,
) -> Result<bool, String> {
    let definition = if civic {
        rules.civics.get(key)
    } else {
        rules.technologies.get(key)
    }
    .ok_or("unknown research")?;
    let p = game.players.get_mut(actor).ok_or("unknown player")?;
    let kind = crate::research::ResearchKind::from_civic(civic);
    let repeatable = key == kind.repeatable_key();
    let changed = if civic {
        p.civics.insert(key.into())
    } else {
        p.technologies.insert(key.into())
    };
    let track = kind.track_mut(p);
    if !changed {
        if !repeatable {
            return Ok(false);
        }
        track.additional_completions = track
            .additional_completions
            .checked_add(1)
            .ok_or("too many repeat research completions")?;
    }
    track.clear_completed(key);
    if civic && p.kind == PlayerKind::Major {
        p.free_configuration = true;
        if changed {
            crate::government::open_new_governments(rules, p, key);
        }
    }
    if changed
        && p.kind == PlayerKind::Major
        && let Some(reward) = rules.research_completion_rewards.get(kind, key)
    {
        p.unassigned_envoys = p.unassigned_envoys.saturating_add(reward.envoys);
        p.governor_titles = p.governor_titles.saturating_add(reward.governor_titles);
        p.diplomatic_victory_points = p
            .diplomatic_victory_points
            .saturating_add(reward.diplomatic_victory_points);
    }
    let previous_road = crate::RouteTier::for_era(p.era);
    p.era = p.era.max(definition.era);
    let road = crate::RouteTier::for_era(p.era);
    if repeatable && civic {
        p.governor_titles = p.governor_titles.saturating_add(1);
        crate::congress::add_favor(game, actor, 50);
    }
    if road > previous_road {
        for tile in &mut game.board.plots {
            if tile.owner == Some(actor) && tile.road.exists() {
                tile.upgrade_route(road);
            }
        }
    }
    crate::research::share_completion_boost(rules, game, actor, key, kind);
    emit_game_event(
        game,
        GameEvent::ResearchCompleted {
            actor,
            key: key.into(),
            civic,
        },
    );
    crate::research::advance_destination(rules, game, actor, kind);
    Ok(true)
}

/// Internal constructor; callers preflight owner, rule identity and deployment.
pub(crate) fn create_unit(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    plot: PlotId,
) -> UnitId {
    actions::spawn_unit(rules, game, actor, key, plot)
}

/// Change a unit's owner while preserving identity and clearing incompatible orders.
pub fn transfer_unit(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    new_owner: PlayerId,
) -> Result<(), String> {
    crate::lifecycle::transfer_unit(
        rules,
        game,
        unit,
        new_owner,
        crate::lifecycle::UnitTransfer::Exhaust,
    )
}

fn completed_building_site<'a>(
    rules: &Ruleset,
    game: &'a Game,
    city: &City,
    key: &str,
) -> Option<(DistrictId, &'a District)> {
    use crate::civilization::{ContentKind, is_kind};

    let required = &rules.buildings.get(key)?.district;
    let hydroelectric = key == "hydroelectric_dam";
    let mut districts = city
        .districts
        .iter()
        .filter_map(|&id| game.districts.get(id).map(|district| (id, district)))
        .filter(|(_, district)| {
            crate::production::district_completed(district)
                && (!hydroelectric || !district.pillaged)
                && is_kind(rules, ContentKind::District, &district.kind, required)
        });
    if hydroelectric {
        districts.min_by_key(|&(id, _)| id)
    } else {
        districts.next()
    }
}

fn installed_and_pending_buildings<'a>(
    district: &'a District,
    pending: &'a [(PlotId, &'a str)],
) -> impl Iterator<Item = &'a str> {
    district.buildings.installed().map(String::as_str).chain(
        pending
            .iter()
            .filter_map(|(plot, key)| (*plot == district.plot).then_some(*key)),
    )
}

/// Prepare a free building, accounting for earlier grants in the same ability.
pub(crate) fn prepare_building_grant(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: &str,
    pending: &[(PlotId, &str)],
) -> Result<Option<PlotId>, String> {
    use crate::civilization::{ContentKind, infrastructure};

    let c = game.cities.get(city).ok_or("unknown city")?;
    let definition = rules.buildings.get(key).ok_or("unknown building")?;
    if key == "hydroelectric_dam"
        && c.districts
            .iter()
            .filter_map(|&id| game.districts.get(id))
            .any(|district| {
                installed_and_pending_buildings(district, pending).any(|actual| {
                    infrastructure::same_family(rules, ContentKind::Building, actual, key)
                })
            })
    {
        return Ok(None);
    }
    let (_, district) =
        completed_building_site(rules, game, c, key).ok_or("grant requires matching district")?;
    infrastructure::check_building_grant(
        rules,
        key,
        definition,
        installed_and_pending_buildings(district, pending),
    )
    .map(|install| install.then_some(district.plot))
}

/// Apply a free building through the authoritative construction callback.
/// The granting ability validates its own prerequisites; existing buildings are explicit no-ops.
pub fn grant_building(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    key: &str,
) -> Result<bool, String> {
    if prepare_building_grant(rules, game, city, key, &[])?.is_none() {
        return Ok(false);
    }
    let mut trace = Vec::new();
    actions::complete_production(
        rules,
        game,
        city,
        Production::Building(key.into()),
        ProductionSource::Grant,
        actions::CompletionPlacement::Default,
        &mut trace,
    );
    Ok(true)
}

/// Internal free-unit constructor with its actual source city, even on adjacent deployment.
pub(crate) fn create_unit_in_city(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    plot: PlotId,
    city: CityId,
) -> UnitId {
    create_unit_in_city_with_origin(
        rules,
        game,
        actor,
        key,
        plot,
        city,
        UnitAcquisitionSource::Grant,
    )
}

pub(crate) fn create_unit_in_city_with_origin(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    plot: PlotId,
    city: CityId,
    source: UnitAcquisitionSource,
) -> UnitId {
    actions::spawn_unit_with_origin(rules, game, actor, key, plot, Some(city), source)
}

/// A district completion grant acquires permanent movement instruction, without
/// production/purchase experience training or spending unit production resources.
pub(crate) fn create_district_granted_unit_in_city(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    plot: PlotId,
    city: CityId,
) -> UnitId {
    create_unit_in_city_with_origin(
        rules,
        game,
        actor,
        key,
        plot,
        city,
        UnitAcquisitionSource::DistrictGrant,
    )
}
