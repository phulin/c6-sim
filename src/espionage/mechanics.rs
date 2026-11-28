//! Mission math shared by authoritative resolution and public estimates.
use super::*;
use crate::model::DistrictKind;

const DICE_COMBINATIONS: u32 = 6 * 6 * 6;
// Counts of three-dice sums strictly below each threshold from 3 through 19.
const DICE_CUMULATIVE: [u32; 17] = [
    0,
    1,
    4,
    10,
    20,
    35,
    56,
    81,
    108,
    135,
    160,
    181,
    196,
    206,
    212,
    215,
    DICE_COMBINATIONS,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MissionOutcome {
    Killed,
    Captured,
    FailureDetected,
    FailureUndetected,
    SuccessDetected,
    SuccessUndetected,
}

impl MissionOutcome {
    const ALL: [Self; 6] = [
        Self::Killed,
        Self::Captured,
        Self::FailureDetected,
        Self::FailureUndetected,
        Self::SuccessDetected,
        Self::SuccessUndetected,
    ];

    pub(super) fn succeeds(self) -> bool {
        matches!(self, Self::SuccessUndetected | Self::SuccessDetected)
    }

    pub(super) fn detected(self) -> bool {
        !matches!(self, Self::SuccessUndetected | Self::FailureUndetected)
    }

    pub(super) fn intercepted(self) -> bool {
        matches!(self, Self::Captured | Self::Killed)
    }
}

pub(super) struct OutcomeTable([u32; 6]);

impl OutcomeTable {
    fn from_needed_roll(needed: i64) -> Self {
        // Include 19 as the exclusive upper end of the last outcome.
        let starts = [
            3,
            (needed - 7).clamp(4, 14),
            (needed - 5).clamp(5, 15),
            (needed - 3).clamp(6, 16),
            (needed - 2).clamp(7, 17),
            needed.clamp(8, 18),
            19,
        ];
        Self(std::array::from_fn(|i| {
            DICE_CUMULATIVE[(starts[i + 1] - 3) as usize]
                - DICE_CUMULATIVE[(starts[i] - 3) as usize]
        }))
    }

    pub(super) fn success_percent(&self) -> u8 {
        let successes: u32 = MissionOutcome::ALL
            .into_iter()
            .zip(self.0)
            .filter_map(|(outcome, weight)| outcome.succeeds().then_some(weight))
            .sum();
        (100 * successes / DICE_COMBINATIONS) as u8
    }

    pub(super) fn draw(&self, rng: &mut crate::rng::Rng) -> MissionOutcome {
        self.outcome_at(rng.below(DICE_COMBINATIONS).unwrap())
    }

    fn outcome_at(&self, mut roll: u32) -> MissionOutcome {
        for (outcome, weight) in MissionOutcome::ALL.into_iter().zip(self.0) {
            if roll < weight {
                return outcome;
            }
            roll -= weight;
        }
        unreachable!("espionage outcome weights must cover every dice combination");
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SecurityContext {
    pub offensive_levels: i32,
    pub defensive_levels: i32,
    pub counterspy_levels: i32,
    pub sources: bool,
}

pub(super) fn outcome_table(
    spy: &Spy,
    mission: Mission,
    security: SecurityContext,
) -> Option<OutcomeTable> {
    let base_needed = match mission_def(mission).base_success {
        50 => 13_i64,
        37 => 14,
        25 => 15,
        16 => 16,
        100 => return None,
        _ => unreachable!("risk-bearing mission base must be on the success ladder"),
    };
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
    let levels = i64::from(spy.level)
        + 2 * i64::from(security.sources)
        + 2 * i64::from(spy.promotions.contains(&specialist))
        + i64::from(security.offensive_levels)
        - i64::from(security.defensive_levels)
        - i64::from(security.counterspy_levels);
    Some(OutcomeTable::from_needed_roll(base_needed - levels))
}

/// Scale a whole-turn clock by game speed.
pub(super) fn duration(base: u32, speed: u32) -> u32 {
    (u64::from(base) * u64::from(speed.min(1000)))
        .div_ceil(100)
        .clamp(1, u64::from(u32::MAX)) as u32
}

/// Replace the saved estimate only for an increase of at least 2 whole Gold.
pub(super) fn updated_siphon_estimate(city_gold: i32, turns: u32, stored: i64) -> Option<i64> {
    let candidate = (i64::from(city_gold.div_euclid(100)) + 1) * i64::from(turns);
    (candidate.saturating_sub(stored) >= 2).then_some(candidate)
}

impl EscapeRoute {
    pub(super) fn stock_district(self) -> DistrictKind {
        self.district().unwrap_or(DistrictKind::CityCenter)
    }

    pub(super) fn district(self) -> Option<DistrictKind> {
        match self {
            Self::Foot => None,
            Self::Vehicle => Some(DistrictKind::CommercialHub),
            Self::Boat => Some(DistrictKind::Harbor),
            Self::Air => Some(DistrictKind::Aerodrome),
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

const POLICE_DISTRICTS: [(DistrictKind, u16); 7] = [
    (DistrictKind::CityCenter, 1),
    (DistrictKind::Harbor, 3),
    (DistrictKind::Aerodrome, 4),
    (DistrictKind::CommercialHub, 2),
    (DistrictKind::RoyalNavyDockyard, 3),
    (DistrictKind::Cothon, 3),
    (DistrictKind::Suguba, 2),
];

pub(super) fn completed_districts(game: &Game, city: CityId) -> impl Iterator<Item = &District> {
    game.cities
        .get(city)
        .into_iter()
        .flat_map(|host| &host.districts)
        .filter_map(move |&id| game.districts.get(id))
        .filter(move |d| d.city == city && crate::production::district_completed(d))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EscapeOutcome {
    Killed,
    Captured,
    Escaped,
}

pub(super) fn stock_escape_outcome(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    city: CityId,
    route: EscapeRoute,
) -> EscapeOutcome {
    let police = POLICE_DISTRICTS.map(|(kind, weight)| {
        let matches = |actual, candidate| {
            crate::civilization::is_kind(
                rules,
                crate::civilization::ContentKind::District,
                actual,
                candidate,
            )
        };
        let present = kind == DistrictKind::CityCenter
            || completed_districts(game, city).any(|d| {
                matches(d.kind.as_str(), kind.as_str()) || matches(kind.as_str(), d.kind.as_str())
            });
        (kind, if present { weight } else { 0 })
    });
    let mut ticket = game
        .rng
        .gameplay
        .native_below(police.iter().map(|(_, weight)| weight).sum());
    let police = police
        .into_iter()
        .find_map(|(kind, weight)| {
            if ticket < u32::from(weight) {
                return Some(kind);
            }
            ticket -= u32::from(weight);
            None
        })
        .expect("the City Center always supplies an escape pursuit weight");
    let spy = &game.systems.espionage.spies[&id];
    let needed =
        10 - i32::from(spy.level) - 4 * i32::from(spy.promotions.contains(&Promotion::AceDriver))
            + 4 * i32::from(route.stock_district() == police);
    let roll = game.rng.gameplay.native_below(DICE_COMBINATIONS as u16);
    let minor_center = deployed_plot(game, id).is_some_and(|plot| {
        game.cities.get(city).is_some_and(|city| city.plot == plot)
            && game
                .board
                .get(plot)
                .and_then(|tile| tile.owner)
                .and_then(|owner| game.players.get(owner))
                .is_some_and(|p| p.kind == PlayerKind::CityState)
    });
    escape_outcome(needed, roll, minor_center)
}

fn escape_outcome(needed: i32, roll: u32, minor_center: bool) -> EscapeOutcome {
    let cumulative =
        |exclusive_end: i32| DICE_CUMULATIVE[(exclusive_end.clamp(3, 19) - 3) as usize];
    if roll < cumulative(needed - 2) {
        EscapeOutcome::Killed
    } else if roll < cumulative(needed) {
        if minor_center {
            EscapeOutcome::Killed
        } else {
            EscapeOutcome::Captured
        }
    } else {
        EscapeOutcome::Escaped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needed_roll_thirteen_partitions_the_three_dice_distribution() {
        let table = OutcomeTable::from_needed_roll(13);
        let expected = [10, 25, 46, 27, 52, 56];
        let mut counts = [0; 6];
        let cutoffs = [6, 8, 10, 11, 13];
        for a in 1..=6 {
            for b in 1..=6 {
                for c in 1..=6 {
                    let bin = cutoffs.partition_point(|&cutoff| a + b + c >= cutoff);
                    counts[bin] += 1;
                }
            }
        }
        assert_eq!(counts, expected);
        assert_eq!(table.0, expected);
        assert_eq!(table.success_percent(), 50);
        let mut roll = 0;
        for (outcome, weight) in MissionOutcome::ALL.into_iter().zip(expected) {
            for _ in 0..weight {
                assert_eq!(table.outcome_at(roll), outcome, "result for {roll}");
                roll += 1;
            }
        }
        assert_eq!(roll, DICE_COMBINATIONS);
        assert_eq!(
            OutcomeTable::from_needed_roll(-100).0,
            [1, 3, 6, 10, 15, 181]
        );
        assert_eq!(
            OutcomeTable::from_needed_roll(100).0,
            [181, 15, 10, 6, 3, 1]
        );
    }

    #[test]
    fn siphon_estimate_uses_whole_city_gold_and_requires_a_two_gold_increase() {
        assert_eq!(updated_siphon_estimate(375, 4, 0), Some(16));
        assert_eq!(updated_siphon_estimate(375, 4, 14), Some(16));
        assert_eq!(updated_siphon_estimate(375, 4, 15), None);
        assert_eq!(updated_siphon_estimate(375, 4, 17), None);
        assert_eq!(updated_siphon_estimate(0, 1, 0), None);
        assert_eq!(updated_siphon_estimate(0, 2, 0), Some(2));
    }

    #[test]
    fn mission_odds_move_one_step_per_effective_level() {
        let spy = fresh(PlayerId(0));
        let expected = [1, 4, 9, 16, 25, 37, 50, 62, 74, 83, 90, 90];
        for (levels, chance) in (-6_i32..).zip(expected) {
            let security = SecurityContext {
                offensive_levels: levels.max(0),
                counterspy_levels: (-levels).max(0),
                ..SecurityContext::default()
            };
            assert_eq!(
                outcome_table(&spy, Mission::SiphonFunds, security)
                    .unwrap()
                    .success_percent(),
                chance,
                "effective level {levels}"
            );
        }
    }
}
