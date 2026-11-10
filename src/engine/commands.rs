use crate::ids::{CityId, PlayerId, PlotId, UnitId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttackTarget {
    Unit(UnitId),
    City(CityId),
}
pub use crate::model::Production;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Currency {
    Gold,
    Faith,
}
pub use crate::model::CitizenFocus;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
// Direct command payloads preserve the allocation-free public action representation.
#[allow(clippy::large_enum_variant)]
pub enum Command {
    MoveUnit {
        unit: UnitId,
        to: PlotId,
    },
    Attack {
        attacker: UnitId,
        target: AttackTarget,
    },
    FoundCity {
        settler: UnitId,
        name: String,
    },
    SkipUnit {
        unit: UnitId,
    },
    FortifyUnit {
        unit: UnitId,
    },
    PromoteUnit {
        unit: UnitId,
    },
    UpgradeUnit {
        unit: UnitId,
    },
    ImproveTile {
        builder: UnitId,
        improvement: String,
    },
    RepairTile {
        builder: UnitId,
    },
    RemoveFeature {
        builder: UnitId,
    },
    SetProduction {
        city: CityId,
        production: Production,
    },
    Purchase {
        city: CityId,
        item: Production,
        currency: Currency,
    },
    ChooseResearch {
        technology: String,
    },
    ChooseCivic {
        civic: String,
    },
    AssignCitizen {
        city: CityId,
        plot: PlotId,
        worked: bool,
    },
    SetCitizenFocus {
        city: CityId,
        focus: CitizenFocus,
    },
    SetGovernment {
        government: String,
    },
    SetPolicies {
        policies: Vec<String>,
    },
    System(crate::systems::SystemCommand),
    EndTurn,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Obligation {
    CapturedCity(CityId),
    Civilian(UnitId),
    SpyEscape(UnitId),
    Congress,
    Dedication,
    Research,
    Civic,
    Production(CityId),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Decision {
    pub player: PlayerId,
    pub turn: u32,
    pub mandatory: Vec<Obligation>,
    /// Structured actor-knowledge choices; this is the primary policy contract.
    pub action_space: crate::action_space::ActionSpace,
    /// Deterministic representatives, not a complete parameter enumeration.
    pub legal_commands: Vec<Command>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MovementResult {
    Moved { to: PlotId },
    Stopped,
    UnitRemoved,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovementOutcome {
    pub unit: UnitId,
    pub from: PlotId,
    pub attempted: PlotId,
    pub result: MovementResult,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub movement: Option<MovementOutcome>,
    pub events: Vec<String>,
    pub next_player: Option<PlayerId>,
    pub round: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Error {
    GameOver,
    WrongPlayer,
    Invalid(String),
    Snapshot(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

impl Decision {
    /// Whether this command resolves a currently mandatory decision.
    pub fn is_required_command(&self, command: &Command) -> bool {
        self.mandatory.iter().any(|need| match (need, command) {
            (
                Obligation::Civilian(required),
                Command::System(crate::systems::SystemCommand::Tactics(
                    crate::tactics::Command::ResolveCivilian { unit, .. },
                )),
            ) => required == unit,
            (
                Obligation::CapturedCity(required),
                Command::System(crate::systems::SystemCommand::ResolveCapturedCity {
                    city, ..
                }),
            ) => required == city,
            (
                Obligation::SpyEscape(required),
                Command::System(crate::systems::SystemCommand::Espionage(
                    crate::espionage::Command::Escape { spy, .. },
                )),
            ) => required == spy,
            (Obligation::Congress, Command::System(crate::systems::SystemCommand::Congress(c))) => {
                crate::congress::is_required(c)
            }
            (
                Obligation::Dedication,
                Command::System(crate::systems::SystemCommand::Environment(
                    crate::environment::Command::ChooseDedication { .. },
                )),
            ) => true,
            (Obligation::Research, Command::ChooseResearch { .. })
            | (Obligation::Civic, Command::ChooseCivic { .. }) => true,
            (Obligation::Production(required), Command::SetProduction { city, .. }) => {
                required == city
            }
            _ => false,
        })
    }
}
