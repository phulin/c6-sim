//! Approximate mission math shared by authoritative resolution and public estimates.
use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SecurityContext {
    pub offensive_levels: i32,
    pub defensive_levels: i32,
    pub counterspy_levels: i32,
    pub sources: bool,
}

pub(super) fn probability(spy: &Spy, mission: Mission, security: SecurityContext) -> u8 {
    let base = mission_def(mission).base_success;
    if base == 100 {
        return 100;
    }
    let specialist = match mission {
        Mission::SiphonFunds => Promotion::ConArtist,
        Mission::StealTechBoost => Promotion::Technologist,
        Mission::GreatWorkHeist => Promotion::CatBurglar,
        Mission::DisruptRocketry => Promotion::RocketScientist,
        Mission::BreachDam => Promotion::SatchelCharges,
        Mission::SabotageProduction => Promotion::Demolitions,
        Mission::RecruitPartisans => Promotion::GuerillaLeader,
        Mission::FomentUnrest => Promotion::CovertAction,
        Mission::NeutralizeGovernor => Promotion::LicenseToKill,
        Mission::FabricateScandal => Promotion::SmearCampaign,
        Mission::GainSources | Mission::ListeningPost | Mission::Counterspy => unreachable!(),
    };
    let levels = i32::from(spy.level)
        + 2 * i32::from(security.sources)
        + 2 * i32::from(spy.promotions.contains(&specialist))
        + security.offensive_levels
        - security.defensive_levels
        - security.counterspy_levels;
    (i32::from(base) + 12 * levels).clamp(5, 95) as u8
}

/// Apply game speed and additive time reductions, rounding once.
pub(super) fn duration(base: u32, speed: u32, percent: i32) -> u32 {
    (u64::from(base) * u64::from(speed.min(1000)) * percent.clamp(10, 100) as u64)
        .div_ceil(10_000)
        .clamp(1, u64::from(u32::MAX)) as u32
}

impl EscapeRoute {
    pub(super) fn district(self) -> Option<&'static str> {
        match self {
            Self::Foot => None,
            Self::Vehicle => Some("commercial_hub"),
            Self::Boat => Some("harbor"),
            Self::Air => Some("aerodrome"),
        }
    }

    pub(super) fn turns(self) -> u32 {
        match self {
            Self::Foot => 4,
            Self::Vehicle => 3,
            Self::Boat => 2,
            Self::Air => 1,
        }
    }

    pub(super) fn escape_probability(self, spy: &Spy) -> u32 {
        let base = match self {
            Self::Foot => 80,
            Self::Vehicle => 65,
            Self::Boat => 60,
            Self::Air => 50,
        };
        (base + 15 * u32::from(spy.promotions.contains(&Promotion::AceDriver))).min(95)
    }
}
