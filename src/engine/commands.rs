use crate::ids::{CityId, DistrictId, PlayerId, PlotId, UnitId};
use crate::model::GovernmentKind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttackTarget {
    Unit(UnitId),
    City(CityId),
    District(DistrictId),
    /// Resolve the defender of a plot for ordinary stock unit combat.
    Plot(PlotId),
}
pub use crate::model::Production;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Currency {
    Gold,
    Faith,
}
pub use crate::model::CitizenFocus;
pub use crate::rules::AttackMode;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
// Direct command payloads preserve the allocation-free public action representation.
#[allow(clippy::large_enum_variant)]
pub enum Command {
    MoveUnit {
        unit: UnitId,
        to: PlotId,
    },
    /// Swap with the eligible friendly unit on the adjacent plot.
    SwapUnits {
        unit: UnitId,
        to: PlotId,
    },
    MoveTo {
        unit: UnitId,
        destination: PlotId,
    },
    /// Stock Free City tactical fallback for a defender associated with a city.
    WanderNearCamp {
        unit: UnitId,
    },
    AutomateExploration {
        unit: UnitId,
    },
    Attack {
        mode: AttackMode,
        attacker: UnitId,
        target: AttackTarget,
    },
    /// Select the defender for a stock Spec Ops Priority Target strike.
    PriorityTarget {
        unit: UnitId,
        plot: PlotId,
    },
    FoundCity {
        settler: UnitId,
        name: String,
    },
    SkipUnit {
        unit: UnitId,
    },
    SleepUnit {
        unit: UnitId,
    },
    AlertUnit {
        unit: UnitId,
    },
    WakeUnit {
        unit: UnitId,
    },
    DisbandUnit {
        unit: UnitId,
    },
    FortifyUnit {
        unit: UnitId,
    },
    FortifyUntilHealed {
        unit: UnitId,
    },
    RestAndRepair {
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
        plot: PlotId,
        improvement: crate::model::ImprovementKind,
    },
    RepairTile {
        builder: UnitId,
    },
    RemoveFeature {
        builder: UnitId,
    },
    HarvestResource {
        builder: UnitId,
        /// Stock rules can choose the recipient from the Builder's plot.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        city: Option<CityId>,
    },
    RemoveImprovement {
        builder: UnitId,
    },
    SetProduction {
        city: CityId,
        production: Production,
    },
    EditProductionQueue {
        city: CityId,
        edit: crate::production::QueueEdit,
    },
    Purchase {
        city: CityId,
        item: Production,
        currency: Currency,
    },
    ChooseResearch {
        technology: crate::research::membership::TechnologyId,
    },
    ChooseCivic {
        civic: crate::research::membership::CivicId,
    },
    ChooseResearchDestination {
        kind: crate::research::ResearchKind,
        destination: crate::research::ResearchKey,
    },
    AppendResearchDestination {
        kind: crate::research::ResearchKind,
        destination: crate::research::ResearchKey,
    },
    CancelResearchDestination {
        kind: crate::research::ResearchKind,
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
        government: GovernmentKind,
    },
    UnlockPolicies,
    SetPolicies {
        policies: Vec<crate::model::PolicyKind>,
    },
    System(crate::systems::SystemCommand),
    EndTurn,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Obligation {
    CapturedCity(CityId),
    Defection(CityId),
    SpyEscape(UnitId),
    Congress,
    PolicyLoadout,
    Dedication,
    Research,
    Civic,
    Production(CityId),
    GreatPerson(crate::culture::Class),
    ArtifactOrigin,
}

/// Higher priorities take precedence when several decisions are pending.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ObligationPriority {
    BeforeEndTurn,
    PolicyLoadout,
    CapturedCity,
}

impl ObligationPriority {
    pub(crate) fn blocking_message(self) -> Option<&'static str> {
        match self {
            Self::CapturedCity => Some("resolve captured city disposition before other actions"),
            Self::PolicyLoadout => Some("resolve policy loadout before other actions"),
            Self::BeforeEndTurn => None,
        }
    }

    pub(crate) fn resolved_by(self, need: &Obligation, command: &Command) -> bool {
        need.priority() == self && need.resolves(command)
    }
}

impl Obligation {
    pub(crate) fn priority(&self) -> ObligationPriority {
        match self {
            Self::CapturedCity(_) => ObligationPriority::CapturedCity,
            Self::PolicyLoadout => ObligationPriority::PolicyLoadout,
            _ => ObligationPriority::BeforeEndTurn,
        }
    }

    pub(crate) fn resolves(&self, command: &Command) -> bool {
        use crate::research::ResearchKind;
        use crate::systems::SystemCommand as S;
        match (self, command) {
            (Self::Research, Command::ChooseResearch { .. })
            | (
                Self::Research,
                Command::ChooseResearchDestination {
                    kind: ResearchKind::Technology,
                    ..
                }
                | Command::AppendResearchDestination {
                    kind: ResearchKind::Technology,
                    ..
                },
            )
            | (Self::Civic, Command::ChooseCivic { .. })
            | (
                Self::Civic,
                Command::ChooseResearchDestination {
                    kind: ResearchKind::Civic,
                    ..
                }
                | Command::AppendResearchDestination {
                    kind: ResearchKind::Civic,
                    ..
                },
            )
            | (Self::PolicyLoadout, Command::SetPolicies { .. })
            | (Self::PolicyLoadout, Command::SetGovernment { .. }) => true,
            (Self::Production(a), Command::SetProduction { city, .. }) => a == city,
            (
                Self::Production(a),
                Command::EditProductionQueue {
                    city,
                    edit: crate::production::QueueEdit::Append { .. },
                },
            ) => a == city,
            (
                Self::Defection(a),
                Command::System(S::Diplomacy(crate::diplomacy::Command::RespondDefection {
                    city,
                    ..
                })),
            ) => a == city,
            (Self::CapturedCity(a), Command::System(S::ResolveCapturedCity { city, .. })) => {
                a == city
            }
            (
                Self::SpyEscape(a),
                Command::System(S::Espionage(crate::espionage::Command::Escape { spy, .. })),
            ) => a == spy,
            (Self::Congress, Command::System(S::Congress(c))) => crate::congress::is_required(c),
            (
                Self::GreatPerson(a),
                Command::System(S::Culture(
                    crate::culture::Command::Pass { class }
                    | crate::culture::Command::Recruit {
                        class,
                        payment: crate::culture::Payment::Points,
                    },
                )),
            ) => a == class,
            (
                Self::ArtifactOrigin,
                Command::System(S::Culture(crate::culture::Command::ChooseArtifactOrigin {
                    ..
                })),
            ) => true,
            (
                Self::Dedication,
                Command::System(S::Environment(crate::environment::Command::ChooseDedication {
                    ..
                })),
            ) => true,
            _ => false,
        }
    }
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
    /// Exact movement available to the surviving unit or its Escort Formation.
    #[serde(default)]
    pub remaining: Option<crate::MovementPoints>,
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

impl From<crate::fortifications::FortifiedSiteId> for AttackTarget {
    fn from(site: crate::fortifications::FortifiedSiteId) -> Self {
        match site {
            crate::fortifications::FortifiedSiteId::City(id) => Self::City(id),
            crate::fortifications::FortifiedSiteId::District(id) => Self::District(id),
        }
    }
}
impl From<crate::air::Target> for AttackTarget {
    fn from(target: crate::air::Target) -> Self {
        match target {
            crate::air::Target::City(id) => Self::City(id),
            crate::air::Target::District(id) => Self::District(id),
            crate::air::Target::Unit(id) => Self::Unit(id),
            crate::air::Target::Plot(id) => Self::Plot(id),
        }
    }
}
