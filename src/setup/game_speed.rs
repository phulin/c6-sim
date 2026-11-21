use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// The cost and timing profile selected when setting up a new game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GameSpeed {
    Online,
    Quick,
    #[default]
    Standard,
    Epic,
    Marathon,
}

impl GameSpeed {
    /// Percentage of the Standard cost or duration for speed-aware systems.
    pub const fn percent(self) -> u32 {
        match self {
            Self::Online => 50,
            Self::Quick => 67,
            Self::Standard => 100,
            Self::Epic => 150,
            Self::Marathon => 300,
        }
    }

    pub(super) fn is_standard(&self) -> bool {
        *self == Self::Standard
    }
}

impl FromStr for GameSpeed {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "online" => Ok(Self::Online),
            "quick" => Ok(Self::Quick),
            "standard" => Ok(Self::Standard),
            "epic" => Ok(Self::Epic),
            "marathon" => Ok(Self::Marathon),
            _ => Err("game speed must be online, quick, standard, epic, or marathon"),
        }
    }
}
