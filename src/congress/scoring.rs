//! Pure, explicit scored-competition scoring and percentile classification.
use super::catalog::ScoredKind;
use crate::{culture::Class, ids::PlayerId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Values are whole game units: fixed-point engine yields must be divided at
/// their award boundary, with remainders retained by the competition owner.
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
    /// Number of active Stadium/Aquatics Center buildings this turn.
    AthleticBuildings(i64),
    /// Positive difference from the highest cumulative polluter this round.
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Medals {
    /// Gold winners also receive silver prizes. Ties share each tier.
    pub gold: bool,
    pub silver: bool,
    pub bronze: bool,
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
    pub campus_tourism: i32,
    pub athletic_tourism: i32,
    pub rock_album_sales: u32,
    pub rock_purchase_discount: i32,
    pub university_resources: i32,
    pub laboratory_resources: i32,
    pub expedition_speed: u32,
    pub space_production_percent: i32,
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
