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
        if game.schema_version != 1 || game.ruleset_id != rules.id {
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
            version: 1,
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
            || snapshot.version != 1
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
        crate::visibility::refresh_visibility(&self.rules, &mut self.game);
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
