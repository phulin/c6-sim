//! Scored competition contributions and reward requirements.
use super::catalog::ScoredKind;
use crate::{culture::Class, ids::PlayerId, model::Era, research::ResearchKind};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BTreeMap};

/// Values are whole game units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScoreEvent {
    GreatPersonPoints {
        class: Class,
        points: i64,
    },
    FavorGained(i64),
    SendAidProject,
    TrainAthletes,
    TrainAstronauts,
    DecommissionPowerPlant,
    AidGold(i64),
    /// Number of qualifying installed Stadium and Aquatics Center buildings this round.
    AthleticBuildings(i64),
    /// Whole CO₂ avoided relative to this round's highest nonnegative CO₂ change.
    AvoidedEmissions(i64),
    SpaceInfrastructure {
        campuses: i64,
        spaceports: i64,
    },
}
impl ScoredKind {
    pub fn event_score(self, event: ScoreEvent) -> i64 {
        use ScoreEvent::*;
        match (self, event) {
            (Self::WorldsFair, GreatPersonPoints { points, .. }) => points.max(0),
            (
                Self::NobelLiterature,
                GreatPersonPoints {
                    class: Class::Writer | Class::Artist | Class::Musician,
                    points,
                },
            )
            | (
                Self::NobelPhysics,
                GreatPersonPoints {
                    class: Class::Scientist | Class::Engineer | Class::Merchant,
                    points,
                },
            ) => points.max(0),
            (Self::NobelPeace, FavorGained(points)) => points.max(0),
            (Self::WorldGames, TrainAthletes) => 50,
            (Self::WorldGames, AthleticBuildings(n)) => n.max(0),
            (Self::ClimateAccords, AvoidedEmissions(n)) => n.max(0),
            (Self::ClimateAccords, DecommissionPowerPlant) => 100,
            (Self::InternationalSpaceStation, TrainAstronauts) => 30,
            (
                Self::InternationalSpaceStation,
                SpaceInfrastructure {
                    campuses,
                    spaceports,
                },
            ) => campuses
                .max(0)
                .saturating_add(spaceports.max(0).saturating_mul(5)),
            _ => 0,
        }
    }
}

pub(super) fn stock_worlds_fair_score(class: Class, whole_points: i64) -> i64 {
    match class {
        Class::General
        | Class::Admiral
        | Class::Engineer
        | Class::Merchant
        | Class::Scientist
        | Class::Writer
        | Class::Artist
        | Class::Musician => whole_points.max(0).saturating_mul(1000),
        Class::Prophet => 0,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Medals {
    pub gold: bool,
    pub silver: bool,
    pub bronze: bool,
}
/// Display tier for one stock Scored Competition or Aid Request member.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(i8)]
pub enum CompetitionStanding {
    #[default]
    Unranked = -1,
    NoPrize = 0,
    Gold = 1,
    Silver = 2,
    Bronze = 3,
}

pub(super) fn stock_standings(
    members: &[PlayerId],
    scores: &BTreeMap<PlayerId, i64>,
) -> BTreeMap<PlayerId, CompetitionStanding> {
    let enrollment = members
        .iter()
        .map(|&actor| (actor, scores.get(&actor).copied().unwrap_or_default()));
    let medals = stock_medals(enrollment.clone());
    enrollment
        .map(|(actor, score)| {
            let standing = match medals.get(&actor).copied().unwrap_or_default() {
                Medals { gold: true, .. } => CompetitionStanding::Gold,
                Medals { silver: true, .. } => CompetitionStanding::Silver,
                Medals { bronze: true, .. } => CompetitionStanding::Bronze,
                _ if score == 0 => CompetitionStanding::Unranked,
                _ => CompetitionStanding::NoPrize,
            };
            (actor, standing)
        })
        .collect()
}

/// First place and the two positional brackets are independent requirements.
/// Equal scores retain enrollment order within the positional brackets.
pub(super) fn stock_medals(
    enrollment: impl IntoIterator<Item = (PlayerId, i64)>,
) -> BTreeMap<PlayerId, Medals> {
    let mut standings: Vec<_> = enrollment
        .into_iter()
        .filter(|&(_, score)| score > 0)
        .collect();
    let top_end = standings.len() / 4;
    let bottom_end = standings.len() / 2;
    standings.sort_by_key(|&(_, score)| Reverse(score));
    let Some(&(_, highest)) = standings.first() else {
        return BTreeMap::new();
    };

    standings
        .into_iter()
        .enumerate()
        .map(|(index, (actor, score))| {
            (
                actor,
                Medals {
                    gold: score == highest,
                    silver: index <= top_end,
                    bronze: index > top_end && index <= bottom_end,
                },
            )
        })
        .collect()
}

/// Rank is one plus the number strictly ahead. Zero scores earn nothing; all
/// enrolled civilizations count towards percentile widths, including zeroes.
pub fn medals(scores: &BTreeMap<PlayerId, i64>) -> BTreeMap<PlayerId, Medals> {
    let n = scores.len();
    let silver_end = n.div_ceil(4).max(1);
    let bronze_end = n.div_ceil(2).max(1);
    let highest = scores.values().copied().max().unwrap_or(0);
    scores
        .iter()
        .map(|(&actor, &score)| {
            let rank = scores.values().filter(|&&other| other > score).count();
            let positive = score > 0;
            (
                actor,
                Medals {
                    gold: positive && score == highest,
                    silver: positive && rank < silver_end,
                    bronze: positive && rank >= silver_end && rank < bronze_end,
                },
            )
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(super) enum PrizeRequirement {
    First,
    Top,
    Bottom,
}

impl PrizeRequirement {
    pub(super) fn met(self, medals: Medals) -> bool {
        match self {
            Self::First => medals.gold,
            Self::Top => medals.silver,
            Self::Bottom => medals.bronze,
        }
    }
}

pub(super) enum StockPrize {
    VictoryPoints(u32),
    Favor(i32),
    GreatPerson(Class),
    ResearchBoosts {
        kind: ResearchKind,
        count: u32,
        first_era: Era,
        last_era: Era,
    },
    Bonus(CompetitionBonuses),
}

pub(super) const STOCK_AID_PRIZES: &[(PrizeRequirement, StockPrize)] = &[
    (PrizeRequirement::First, StockPrize::VictoryPoints(2)),
    (PrizeRequirement::Top, StockPrize::Favor(100)),
    (PrizeRequirement::Bottom, StockPrize::Favor(50)),
];

/// Each row applies to all qualifying members before the next row is applied.
pub(super) fn stock_prizes(kind: ScoredKind) -> &'static [(PrizeRequirement, StockPrize)] {
    use PrizeRequirement::{Bottom, First, Top};
    use StockPrize::*;

    const FAIR_INSPIRATIONS: StockPrize = ResearchBoosts {
        kind: ResearchKind::Civic,
        count: 1,
        first_era: Era::Industrial,
        last_era: Era::Information,
    };
    const PHYSICS_EUREKA: StockPrize = ResearchBoosts {
        kind: ResearchKind::Technology,
        count: 1,
        first_era: Era::Industrial,
        last_era: Era::Information,
    };
    match kind {
        ScoredKind::WorldsFair => &[
            (First, VictoryPoints(1)),
            (
                First,
                Bonus(CompetitionBonuses {
                    free_great_person_points: 100,
                    ..CompetitionBonuses::ZERO
                }),
            ),
            (Top, Favor(50)),
            (
                Top,
                ResearchBoosts {
                    kind: ResearchKind::Civic,
                    count: 2,
                    first_era: Era::Industrial,
                    last_era: Era::Information,
                },
            ),
            (Bottom, FAIR_INSPIRATIONS),
        ],
        ScoredKind::WorldGames => &[
            (First, VictoryPoints(1)),
            (
                First,
                Bonus(CompetitionBonuses {
                    campus_tourism: 2,
                    ..CompetitionBonuses::ZERO
                }),
            ),
            (Top, Favor(50)),
            (
                Top,
                Bonus(CompetitionBonuses {
                    athletic_tourism: 2,
                    ..CompetitionBonuses::ZERO
                }),
            ),
            (
                Bottom,
                Bonus(CompetitionBonuses {
                    athletic_tourism: 1,
                    ..CompetitionBonuses::ZERO
                }),
            ),
        ],
        ScoredKind::ClimateAccords => &[
            (First, VictoryPoints(2)),
            (Top, Favor(100)),
            (Bottom, Favor(50)),
        ],
        ScoredKind::InternationalSpaceStation => &[
            (First, VictoryPoints(1)),
            (
                First,
                Bonus(CompetitionBonuses {
                    expedition_speed: 3,
                    ..CompetitionBonuses::ZERO
                }),
            ),
            (Top, Favor(50)),
            (
                Top,
                Bonus(CompetitionBonuses {
                    space_production_percent: 40,
                    ..CompetitionBonuses::ZERO
                }),
            ),
            (
                Bottom,
                Bonus(CompetitionBonuses {
                    space_production_percent: 20,
                    ..CompetitionBonuses::ZERO
                }),
            ),
        ],
        ScoredKind::NobelPeace => &[
            (First, VictoryPoints(1)),
            (First, GreatPerson(Class::Musician)),
            (First, GreatPerson(Class::Scientist)),
            (Top, GreatPerson(Class::Engineer)),
            (Top, GreatPerson(Class::Artist)),
            (Bottom, GreatPerson(Class::Artist)),
        ],
        ScoredKind::NobelLiterature => &[
            (
                First,
                Bonus(CompetitionBonuses {
                    rock_purchase_discount: 20,
                    ..CompetitionBonuses::ZERO
                }),
            ),
            (
                First,
                Bonus(CompetitionBonuses {
                    rock_album_sales: 50,
                    ..CompetitionBonuses::ZERO
                }),
            ),
            (
                Top,
                Bonus(CompetitionBonuses {
                    rock_album_sales: 75,
                    ..CompetitionBonuses::ZERO
                }),
            ),
            (
                Bottom,
                Bonus(CompetitionBonuses {
                    rock_album_sales: 25,
                    ..CompetitionBonuses::ZERO
                }),
            ),
        ],
        ScoredKind::NobelPhysics => &[
            (
                First,
                ResearchBoosts {
                    kind: ResearchKind::Technology,
                    count: 1,
                    first_era: Era::Industrial,
                    last_era: Era::Future,
                },
            ),
            (
                First,
                Bonus(CompetitionBonuses {
                    university_resources: 1,
                    ..CompetitionBonuses::ZERO
                }),
            ),
            (Top, PHYSICS_EUREKA),
            (
                Top,
                Bonus(CompetitionBonuses {
                    laboratory_resources: 1,
                    ..CompetitionBonuses::ZERO
                }),
            ),
            (Bottom, PHYSICS_EUREKA),
        ],
    }
}

/// Unclaimed free civics remain explicit choices. Fixed-class person grants
/// and random technology boosts are mechanical rewards, not invented choices.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrizeCredits {
    pub free_civics: u32,
}
/// Persistent non-choice prizes, consumed by actual tourism/space/resource and
/// Rock Band queries. Favor/victory-point/GP-point prizes are awarded at finish.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompetitionBonuses {
    pub recruitment_point_credit: i32,
    #[serde(default, skip_serializing_if = "zero")]
    pub free_great_person_points: i32,
    pub campus_tourism: i32,
    pub athletic_tourism: i32,
    pub rock_album_sales: u32,
    pub rock_purchase_discount: i32,
    pub university_resources: i32,
    pub laboratory_resources: i32,
    pub expedition_speed: u32,
    pub space_production_percent: i32,
}

impl CompetitionBonuses {
    const ZERO: Self = Self {
        recruitment_point_credit: 0,
        free_great_person_points: 0,
        campus_tourism: 0,
        athletic_tourism: 0,
        rock_album_sales: 0,
        rock_purchase_discount: 0,
        university_resources: 0,
        laboratory_resources: 0,
        expedition_speed: 0,
        space_production_percent: 0,
    };
}

fn zero(amount: &i32) -> bool {
    *amount == 0
}

/// Public-profile prize quantities; selection mechanics are implemented by the
/// owner of each domain. Amounts here use whole units, unlike engine yields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prizes {
    pub favor: i32,
    pub victory_points: u32,
    pub free_civics: u32,
    pub random_technology_boosts: u32,
    pub great_people: BTreeMap<Class, u32>,
    pub bonuses: CompetitionBonuses,
}
pub fn prizes(kind: ScoredKind, medals: Medals) -> Prizes {
    let mut p = Prizes::default();
    if medals.gold {
        match kind {
            ScoredKind::WorldsFair => {
                p.victory_points = 1;
                p.bonuses.recruitment_point_credit = 100;
            }
            ScoredKind::WorldGames => {
                p.victory_points = 1;
                p.bonuses.campus_tourism = 2;
            }
            ScoredKind::ClimateAccords => p.victory_points = 2,
            // The general competition article includes the post-June-2019 point;
            // the individual ISS article omits it from its reward summary.
            ScoredKind::InternationalSpaceStation => {
                p.victory_points = 1;
                p.bonuses.expedition_speed = 3;
            }
            ScoredKind::NobelPeace => {
                p.victory_points = 1;
                p.great_people.insert(Class::Musician, 1);
                p.great_people.insert(Class::Scientist, 1);
            }
            ScoredKind::NobelLiterature => {
                p.bonuses.rock_album_sales = 50;
                p.bonuses.rock_purchase_discount = 20;
            }
            ScoredKind::NobelPhysics => {
                p.random_technology_boosts += 1;
                p.bonuses.university_resources = 1;
            }
        }
    }
    if medals.silver {
        match kind {
            ScoredKind::WorldsFair => p.favor += 50,
            ScoredKind::WorldGames => {
                p.favor += 50;
                p.bonuses.athletic_tourism += 2;
            }
            ScoredKind::ClimateAccords => p.favor += 100,
            ScoredKind::InternationalSpaceStation => {
                p.favor += 50;
                p.bonuses.space_production_percent += 40;
            }
            ScoredKind::NobelPeace => {
                p.great_people.insert(Class::Engineer, 1);
                p.great_people.insert(Class::Artist, 1);
            }
            ScoredKind::NobelLiterature => p.bonuses.rock_album_sales += 75,
            ScoredKind::NobelPhysics => {
                p.random_technology_boosts += 1;
                p.bonuses.laboratory_resources = 1;
            }
        }
    }
    if medals.bronze {
        match kind {
            ScoredKind::WorldsFair => p.free_civics += 1,
            ScoredKind::WorldGames => p.bonuses.athletic_tourism += 1,
            ScoredKind::ClimateAccords => p.favor += 50,
            ScoredKind::InternationalSpaceStation => p.bonuses.space_production_percent += 20,
            ScoredKind::NobelPeace => {
                p.great_people.insert(Class::Artist, 1);
            }
            ScoredKind::NobelLiterature => p.bonuses.rock_album_sales += 25,
            ScoredKind::NobelPhysics => p.random_technology_boosts += 1,
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_first_place_ties_receive_their_individual_positional_prizes() {
        let awards = stock_medals([
            (PlayerId(7), 100),
            (PlayerId(6), 100),
            (PlayerId(5), 100),
            (PlayerId(4), 100),
            (PlayerId(3), 100),
            (PlayerId(2), 100),
            (PlayerId(1), 90),
            (PlayerId(0), 80),
        ]);
        for actor in [PlayerId(7), PlayerId(6), PlayerId(5)] {
            assert_eq!(
                awards[&actor],
                Medals {
                    gold: true,
                    silver: true,
                    bronze: false,
                }
            );
        }
        for actor in [PlayerId(4), PlayerId(3)] {
            assert_eq!(
                awards[&actor],
                Medals {
                    gold: true,
                    silver: false,
                    bronze: true,
                }
            );
        }
        assert_eq!(
            awards[&PlayerId(2)],
            Medals {
                gold: true,
                ..Default::default()
            }
        );
        assert_eq!(awards[&PlayerId(1)], Medals::default());
    }

    #[test]
    fn stock_bracket_widths_count_only_positive_contributors() {
        let awards = stock_medals([
            (PlayerId(0), 10),
            (PlayerId(1), 0),
            (PlayerId(2), -1),
            (PlayerId(3), 0),
            (PlayerId(4), 12),
            (PlayerId(5), 0),
        ]);
        assert_eq!(awards.len(), 2);
        assert_eq!(
            awards[&PlayerId(0)],
            Medals {
                bronze: true,
                ..Default::default()
            }
        );
        assert_eq!(
            awards[&PlayerId(4)],
            Medals {
                gold: true,
                silver: true,
                bronze: false,
            }
        );
        assert!(stock_medals([(PlayerId(0), 0), (PlayerId(1), -1)]).is_empty());
    }

    #[test]
    fn stock_standings_distinguish_zero_negative_and_prize_tiers() {
        use CompetitionStanding::*;
        let members: Vec<_> = (0..9).map(PlayerId).collect();
        let scores = BTreeMap::from([
            (PlayerId(0), 100),
            (PlayerId(1), 100),
            (PlayerId(2), 90),
            (PlayerId(3), 80),
            (PlayerId(4), 70),
            (PlayerId(5), 60),
            (PlayerId(6), 50),
            (PlayerId(7), -1),
            (PlayerId(8), 0),
            (PlayerId(9), 200),
        ]);
        let standings = stock_standings(&members, &scores);
        assert_eq!(
            standings.values().copied().collect::<Vec<_>>(),
            [
                Gold, Gold, Bronze, Bronze, NoPrize, NoPrize, NoPrize, NoPrize, Unranked
            ]
        );
        let silver = stock_standings(&members[1..], &scores);
        assert_eq!(silver[&PlayerId(2)], Silver);
        assert!(!standings.contains_key(&PlayerId(9)));
    }

    #[test]
    fn gold_and_silver_prizes_are_both_applied_without_bronze() {
        let both = Medals {
            gold: true,
            silver: true,
            bronze: false,
        };
        let peace = prizes(ScoredKind::NobelPeace, both);
        assert_eq!(peace.victory_points, 1);
        assert_eq!(peace.great_people.len(), 4);
        let literature = prizes(ScoredKind::NobelLiterature, both);
        assert_eq!(literature.bonuses.rock_album_sales, 125);
        assert_eq!(literature.bonuses.rock_purchase_discount, 20);
        assert_eq!(literature.victory_points, 0);
        let fair = prizes(ScoredKind::WorldsFair, both);
        assert_eq!(fair.bonuses.recruitment_point_credit, 100);
        assert_eq!(fair.free_civics, 0);
        assert_eq!(fair.favor, 50);
    }
    #[test]
    fn tied_positive_scores_share_tiers_and_gold_includes_silver() {
        let scores = [
            (PlayerId(0), 10),
            (PlayerId(1), 10),
            (PlayerId(2), 8),
            (PlayerId(3), 0),
            (PlayerId(4), 0),
            (PlayerId(5), 0),
            (PlayerId(6), 0),
            (PlayerId(7), 0),
        ]
        .into_iter()
        .collect();
        let result = medals(&scores);
        for actor in [PlayerId(0), PlayerId(1)] {
            assert_eq!(
                result[&actor],
                Medals {
                    gold: true,
                    silver: true,
                    bronze: false
                }
            );
        }
        assert_eq!(
            result[&PlayerId(2)],
            Medals {
                gold: false,
                silver: false,
                bronze: true
            }
        );
        assert_eq!(result[&PlayerId(3)], Medals::default());
    }
    #[test]
    fn no_contribution_never_awards_medals() {
        let scores = [(PlayerId(0), 0), (PlayerId(1), 0)].into_iter().collect();
        assert!(medals(&scores).values().all(|m| *m == Medals::default()));
    }
    #[test]
    fn score_events_cannot_spill_into_an_unrelated_competition() {
        assert_eq!(
            ScoredKind::WorldsFair.event_score(ScoreEvent::TrainAthletes),
            0
        );
        assert_eq!(
            ScoredKind::NobelLiterature.event_score(ScoreEvent::GreatPersonPoints {
                class: Class::Engineer,
                points: 40
            }),
            0
        );
        assert_eq!(
            ScoredKind::NobelPhysics.event_score(ScoreEvent::GreatPersonPoints {
                class: Class::Engineer,
                points: 40
            }),
            40
        );
        assert_eq!(
            ScoredKind::NobelPeace.event_score(ScoreEvent::FavorGained(-20)),
            0
        );
        assert_eq!(
            ScoredKind::InternationalSpaceStation.event_score(ScoreEvent::SpaceInfrastructure {
                campuses: 3,
                spaceports: 2
            }),
            13
        );
    }
}
