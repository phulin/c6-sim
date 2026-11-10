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
    Research,
    Civic,
    Production(CityId),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Decision {
    pub player: PlayerId,
    pub turn: u32,
    pub mandatory: Vec<Obligation>,
    pub legal_commands: Vec<Command>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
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
