mod actions;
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
        if game.schema_version != 2 || game.ruleset_id != rules.id {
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
            version: 2,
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
            || snapshot.version != 2
            || snapshot.ruleset != rules.id
            || snapshot.rules_digest != rules_digest(&rules)?
        {
            return Err(Error::Snapshot("snapshot format or rules mismatch".into()));
        }
        Self::new(rules, snapshot.game)
    }
    pub fn validate(&self, actor: PlayerId, command: &Command) -> Result<(), Error> {
        if self.game.phase == Phase::Finished || self.game.world.winner.is_some() {
            return Err(Error::GameOver);
        }
        if actor != self.game.active_player {
            return Err(Error::WrongPlayer);
        }
        actions::validate(&self.rules, &self.game, actor, command).map_err(Error::Invalid)
    }
    pub fn execute(&mut self, actor: PlayerId, command: Command) -> Result<Report, Error> {
        self.validate(actor, &command)?;
        let mut events = actions::apply(&self.rules, &mut self.game, actor, command);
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
        events.extend(crate::air::reconcile(&self.rules, &mut self.game));
        events.extend(crate::city_economy::reconcile(&self.rules, &mut self.game));
        crate::espionage::reconcile(&self.rules, &mut self.game);
        crate::tactics::cleanup(&mut self.game);
        crate::visibility::refresh_visibility(&self.rules, &mut self.game);
        let players: Vec<_> = self.game.players.ids().collect();
        let mut boosted = false;
        for owner in players {
            for _ in 0..self.rules.technologies.len() + self.rules.civics.len() {
                let boosts = crate::research_boosts::apply(&self.rules, &mut self.game, owner);
                if boosts.is_empty() {
                    break;
                }
                boosted = true;
                for b in boosts {
                    events.push(format!("Research boost: {}", b.key));
                    turn::finish_boosted_research(
                        &self.rules,
                        &mut self.game,
                        owner,
                        &b.key,
                        b.civic,
                        &mut events,
                    );
                }
            }
        }
        if boosted {
            crate::visibility::refresh_visibility(&self.rules, &mut self.game);
        }
        Ok(Report {
            events,
            next_player: (self.game.phase != Phase::Finished).then_some(self.game.active_player),
            round: self.game.turn,
        })
    }
    pub fn decision(&self) -> Decision {
        let player = self.game.active_player;
        Decision {
            player,
            turn: self.game.turn,
            mandatory: actions::obligations(&self.rules, &self.game, player),
            legal_commands: actions::legal_commands(&self.rules, &self.game, player),
        }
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
    let territory = game.cities.get(city).unwrap().territory.clone();
    let old = game
        .players
        .get_mut(old_owner)
        .ok_or("missing previous owner")?;
    old.cities.retain(|c| *c != city);
    if old.capital == Some(city) {
        old.capital = old.cities.first().copied();
    }
    for g in &mut old.governors {
        if g.city == Some(city) {
            g.city = None;
        }
    }
    for (_, p) in game.players.iter_mut() {
        for g in &mut p.governors {
            if g.city == Some(city) {
                g.city = None;
            }
        }
    }
    let new = game.players.get_mut(new_owner).unwrap();
    new.cities.push(city);
    if new.capital.is_none() {
        new.capital = Some(city);
    }
    let c = game.cities.get_mut(city).unwrap();
    c.owner = new_owner;
    c.production = None;
    c.production_progress = 0;
    c.governor = None;
    c.worked_plots.clear();
    for p in territory {
        game.board.get_mut(p).unwrap().owner = Some(new_owner);
    }
    let routes: Vec<_> = game
        .trade_routes
        .iter()
        .filter(|(_, r)| r.origin == city || r.destination == city)
        .map(|(id, _)| id)
        .collect();
    for id in routes {
        game.trade_routes.remove(id);
    }
    game.systems.governor_established.remove(&city);
    game.systems.diplomacy.defections.remove(&city);
    Ok(())
}
