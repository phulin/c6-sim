mod actions;
pub(crate) mod capture;
mod combat_context;
mod knowledge;
pub(crate) use actions::{obligations as observed_obligations, remove_unit};
pub(crate) use knowledge::observed_primitive_choices;
mod events;
pub use events::{Flow, GameEvent, ProductionSource, ResolutionPhase, emit_game_event};
/// Pre-release simulator snapshot contract; incompatible schemas reject explicitly.
pub const SNAPSHOT_VERSION: u32 = 11;
mod commands;
mod turn;
use crate::{
    ids::*,
    model::{City, District, Feature, Game, Improvement, Phase, PlayerKind, Terrain, Unit},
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
    pub fn new(rules: Arc<Ruleset>, game: Game) -> Result<Self, Error> {
        if game.schema_version != SNAPSHOT_VERSION || game.ruleset_id != rules.id {
            return Err(Error::Snapshot(
                "schema or ruleset identity mismatch".into(),
            ));
        }
        crate::validation::validate_game(&rules, &game).map_err(Error::Snapshot)?;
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
        let acquisition =
            actions::prepare(&self.rules, &self.game, actor, &command).map_err(Error::Invalid)?;
        let attempted_move = match &command {
            Command::MoveUnit { unit, to } => {
                Some((*unit, self.game.units.get(*unit).unwrap().plot, *to))
            }
            _ => None,
        };
        let mut events = actions::apply(&self.rules, &mut self.game, actor, command, acquisition);
        if !self
            .game
            .players
            .iter()
            .any(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        {
            self.game.phase = Phase::Finished;
            self.game.world.winner = None;
            events.push("Game finished without a winner: no surviving major civilizations".into());
        }
        events::resolve_transition(&self.rules, &mut self.game, &mut events);
        let movement = attempted_move.map(|(unit, from, attempted)| MovementOutcome {
            unit,
            from,
            attempted,
            remaining: self.game.units.get(unit).map(|u| u.movement),
            result: match self.game.units.get(unit) {
                Some(u) if u.plot != from => MovementResult::Moved { to: u.plot },
                Some(_) => MovementResult::Stopped,
                None => MovementResult::UnitRemoved,
            },
        });
        Ok(Report {
            movement,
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
    for b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    Ok(format!("fnv1a64:{hash:016x}"))
}

/// Transfer ownership while keeping authoritative membership and plot references coherent.
/// Callers choose the recipient externally or through an explicit NPC system.
pub fn transfer_city(game: &mut Game, city: CityId, new_owner: PlayerId) -> Result<(), String> {
    let old_owner = game.cities.get(city).ok_or("unknown city")?.owner;
    if !game.players.get(new_owner).is_some_and(|p| p.alive) {
        return Err("recipient must be alive".into());
    }
    if old_owner == new_owner {
        return Err("city already owned".into());
    }
    crate::trade::city_owner_changed(game, city);
    let territory = game.cities.get(city).unwrap().territory.clone();
    let old = game
        .players
        .get_mut(old_owner)
        .ok_or("missing previous owner")?;
    old.cities.retain(|c| *c != city);
    crate::capital::city_lost(game, old_owner, city);
    for (_, p) in game.players.iter_mut() {
        for g in &mut p.governors {
            if g.city == Some(city) {
                g.city = None;
                g.established_turn = 0;
            }
        }
    }
    game.players.get_mut(new_owner).unwrap().cities.push(city);
    crate::environment::disconnect_city_power(game, old_owner, city);
    let c = game.cities.get_mut(city).unwrap();
    c.owner = new_owner;
    c.governor = None;
    c.worked_plots.clear();
    crate::capital::city_gained(game, new_owner, city);
    crate::production::owner_changed(game, city);
    for p in territory {
        game.board.get_mut(p).unwrap().owner = Some(new_owner);
    }
    game.systems.diplomacy.defections.remove(&city);
    game.systems.diplomacy.defection_rejections.remove(&city);
    game.systems.diplomacy.free_city_pressure.remove(&city);
    Ok(())
}

/// Complete the selected item when its investment and deployment permit it.
pub fn complete_city_production(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    trace: &mut Vec<String>,
) -> bool {
    resolve_city_production(rules, game, city, trace) == ProductionResolution::Completed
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
    trace: &mut Vec<String>,
) -> ProductionResolution {
    let Some(item) = game.cities.get(city).and_then(|c| c.production.clone()) else {
        return ProductionResolution::NotReady;
    };
    let Some(cost) = crate::query::production_cost_in_city(rules, game, city, &item) else {
        return ProductionResolution::NotReady;
    };
    if crate::production::progress(game, city) < cost {
        return ProductionResolution::NotReady;
    }
    if crate::query::can_continue_production(rules, game, city, &item).is_err() {
        return ProductionResolution::Unavailable;
    }
    let placement = if let Production::Unit(key) = &item {
        let Some(plot) = crate::query::deployment_plot(rules, game, city, key) else {
            return ProductionResolution::DeploymentBlocked;
        };
        actions::CompletionPlacement::Unit(plot)
    } else {
        actions::CompletionPlacement::Default
    };
    crate::production::finish(game, city, &item, cost).expect("ready production investment");
    actions::complete_production(
        rules,
        game,
        city,
        item,
        ProductionSource::Production,
        placement,
        trace,
    );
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
                tile.road = tile.road.max(road);
            }
        }
    }
    emit_game_event(
        game,
        GameEvent::ResearchCompleted {
            actor,
            key: key.into(),
            civic,
        },
    );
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
pub fn transfer_unit(game: &mut Game, unit: UnitId, new_owner: PlayerId) -> Result<(), String> {
    let old_owner = game.units.get(unit).ok_or("unknown unit")?.owner;
    if old_owner == new_owner || !game.players.get(new_owner).is_some_and(|p| p.alive) {
        return Err("invalid unit recipient".into());
    }
    game.players
        .get_mut(old_owner)
        .ok_or("missing previous owner")?
        .units
        .retain(|id| *id != unit);
    game.players.get_mut(new_owner).unwrap().units.push(unit);
    let u = game.units.get_mut(unit).unwrap();
    u.owner = new_owner;
    u.movement = crate::MovementPoints::ZERO;
    u.attacks_remaining = 0;
    u.fortified = false;
    u.fortified_turns = 0;
    for (&id, state) in &mut game.systems.tactics.units {
        if id == unit || state.escort == Some(unit) {
            state.escort = None;
        }
    }
    game.systems.tactics.liberation.remove(&unit);
    Ok(())
}

/// Apply a free building effect through the same authoritative construction callback.
/// The granting ability validates its own prerequisites; existing buildings are explicit no-ops.
pub fn grant_building(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    key: &str,
) -> Result<bool, String> {
    let c = game.cities.get(city).ok_or("unknown city")?;
    let definition = rules.buildings.get(key).ok_or("unknown building")?;
    let district = c
        .districts
        .iter()
        .copied()
        .find(|id| {
            game.districts.get(*id).is_some_and(|d| {
                crate::production::district_completed(d)
                    && crate::civilization::is_kind(
                        rules,
                        crate::civilization::ContentKind::District,
                        &d.kind,
                        &definition.district,
                    )
            })
        })
        .ok_or("grant requires matching district")?;
    if game
        .districts
        .get(district)
        .unwrap()
        .buildings
        .is_installed(key)
    {
        return Ok(false);
    }
    if definition.mutually_exclusive_buildings.iter().any(|key| {
        game.districts
            .get(district)
            .unwrap()
            .buildings
            .is_installed(key)
    }) {
        return Err("grant conflicts with existing building".into());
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
    actions::spawn_unit_with_origin(
        rules,
        game,
        actor,
        key,
        plot,
        Some(city),
        ProductionSource::Grant,
    )
}
