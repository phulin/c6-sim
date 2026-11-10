use crate::{
    action_space::{ActionSpace, from_observation},
    engine::{Decision, Error, Obligation, Simulator},
    ids::PlayerId,
    model::Phase,
    visibility::{Observation, observe_with_rules},
};

/// The active player's observation and choices at one decision boundary.
#[derive(Debug)]
pub struct DecisionFrame {
    observation: Observation,
    action_space: ActionSpace,
}

impl DecisionFrame {
    pub fn player(&self) -> PlayerId {
        self.observation.player_id
    }

    pub fn turn(&self) -> u32 {
        self.observation.turn
    }

    pub fn observation(&self) -> &Observation {
        &self.observation
    }

    pub fn action_space(&self) -> &ActionSpace {
        &self.action_space
    }

    pub fn obligations(&self) -> &[Obligation] {
        &self.action_space.obligations
    }

    pub(super) fn to_legacy(&self) -> Decision {
        Self::legacy_decision(&self.observation, self.action_space.clone())
    }

    fn legacy_decision(observation: &Observation, action_space: ActionSpace) -> Decision {
        Decision {
            player: observation.player_id,
            turn: observation.turn,
            mandatory: action_space.obligations.clone(),
            legal_commands: action_space.representative_commands(),
            action_space,
        }
    }
}

impl From<DecisionFrame> for Decision {
    fn from(frame: DecisionFrame) -> Self {
        DecisionFrame::legacy_decision(&frame.observation, frame.action_space)
    }
}

impl Simulator {
    /// Build a decision for the active player from a single rules-aware observation.
    ///
    /// Returns `Error::GameOver` when play has ended and `Error::Invalid`
    /// if the active player's observation cannot be constructed.
    pub fn decision_frame(&self) -> Result<DecisionFrame, Error> {
        if self.game.phase == Phase::Finished || self.game.world.winner.is_some() {
            return Err(Error::GameOver);
        }
        let observation = observe_with_rules(&self.rules, &self.game, self.game.active_player)
            .map_err(Error::Invalid)?;
        let action_space = from_observation(&self.rules, &observation);
        Ok(DecisionFrame {
            observation,
            action_space,
        })
    }
}
