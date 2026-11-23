use crate::{
    action_space::ActionSpace,
    engine::{Decision, Error, Obligation, Simulator},
    ids::PlayerId,
    player_view::PlayerView,
    research::planning::Compiled,
    rules::{DecisionRules, compiled_units::CompiledUnits},
    visibility::Observation,
};

/// An owned export of a player's observation and choices at one decision boundary.
#[derive(Debug)]
pub struct DecisionFrame {
    observation: Observation,
    action_space: ActionSpace,
}

impl DecisionFrame {
    pub(crate) fn new(observation: Observation, action_space: ActionSpace) -> Self {
        Self {
            observation,
            action_space,
        }
    }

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
}

impl From<DecisionFrame> for Decision {
    fn from(frame: DecisionFrame) -> Self {
        Decision::from_action_space(frame.player(), frame.turn(), frame.action_space)
    }
}

impl Simulator {
    /// Borrow the current actor's knowledge at this decision boundary.
    pub fn player_view(&self) -> Result<PlayerView<'_>, Error> {
        PlayerView::new(&self.rules, &self.game)
    }

    /// Export the active player's observation and structured choices.
    ///
    /// Returns `Error::GameOver` when play has ended and `Error::Invalid`
    /// if the active player's observation cannot be constructed.
    pub fn decision_frame(&self) -> Result<DecisionFrame, Error> {
        self.player_view()?.export_frame()
    }
}

pub(crate) struct DecisionIndexes<'a, 'r> {
    pub(crate) research: &'a Compiled,
    pub(crate) unit_types: &'a CompiledUnits<'r>,
}

impl<'a, 'r> DecisionIndexes<'a, 'r> {
    pub(crate) fn new(rules: &'a DecisionRules<'r>, research: &'a Compiled) -> Self {
        Self {
            research,
            unit_types: &rules.units,
        }
    }
}
