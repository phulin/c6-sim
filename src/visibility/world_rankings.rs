//! Public victory progress for the observer and contacted major civilizations.

pub use crate::systems::ScienceVictoryMilestone;
use crate::{
    culture::{CultureRivalProgress, TouristSettlement},
    ids::PlayerId,
    model::{Game, PlayerKind, VictoryKind},
    rules::Ruleset,
    space_race::expedition_destination,
    systems::{
        DIPLOMATIC_VICTORY_POINT_GOAL, diplomatic_victory_points, domination_capital_counts,
        religious_majority_counts, scoring_breakdowns,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldRankings {
    /// Surviving major civilizations, indexed in PlayerId order.
    pub civilizations: BTreeMap<PlayerId, VictoryProgress>,
    /// The observer's own directed Tourism and Cultural Dominance.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub culture_rivals: BTreeMap<PlayerId, CultureRivalProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diplomatic_victory_point_goal: Option<u32>,
    /// Extant capital claims and living never-founded majors among known civilizations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_capital_claimants: Option<u32>,
}

/// Each field is present only when its victory condition is enabled.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VictoryProgress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<u64>,
    /// Highest Diplomatic Victory Point balance among disclosed living teammates in stock games.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diplomatic_victory_points: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub science_milestone: Option<ScienceVictoryMilestone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub culture: Option<CultureVictoryProgress>,
    /// Victory capitals of known majors currently held by known members of this team.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_capitals_held: Option<u32>,
    /// Living known majors following this civilization's religion, including itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_civilizations_converted: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CultureVictoryProgress {
    pub domestic_tourists: u32,
    pub visiting_tourists: u32,
}

pub(crate) fn observe(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<WorldRankings> {
    let observer = game
        .players
        .get(actor)
        .filter(|p| p.kind == PlayerKind::Major)?;
    let known: Vec<_> = game
        .players
        .iter()
        .filter(|(id, p)| {
            p.kind == PlayerKind::Major && (*id == actor || observer.met.contains(id))
        })
        .collect();
    let enabled = |kind| game.world.victory_conditions.is_enabled(kind);
    let diplomacy = enabled(VictoryKind::Diplomacy);
    let domination = enabled(VictoryKind::Domination);
    let religion = enabled(VictoryKind::Religion);
    let destination = enabled(VictoryKind::Science).then(|| expedition_destination(game));
    let mut civilizations: BTreeMap<_, _> = known
        .iter()
        .filter(|(_, player)| player.alive)
        .map(|&(id, player)| {
            (
                id,
                VictoryProgress {
                    score: None,
                    diplomatic_victory_points: diplomacy.then(|| {
                        diplomatic_victory_points(game, id, player, |member| {
                            member == actor || observer.met.contains(&member)
                        })
                    }),
                    science_milestone: destination
                        .map(|goal| ScienceVictoryMilestone::from_phase(player.space_race, goal)),
                    culture: None,
                    known_capitals_held: domination.then_some(0),
                    known_civilizations_converted: religion.then_some(0),
                },
            )
        })
        .collect();

    if enabled(VictoryKind::Score) {
        let scores = scoring_breakdowns(rules, game, civilizations.keys().copied());
        for (player, score) in scores {
            if let Some(progress) = civilizations.get_mut(&player) {
                progress.score = Some(score.total());
            }
        }
    }
    let culture_rivals = if enabled(VictoryKind::Culture) {
        let tourists = TouristSettlement::new(game);
        for (&player, progress) in &mut civilizations {
            progress.culture = Some(CultureVictoryProgress {
                domestic_tourists: tourists.domestic(player),
                visiting_tourists: tourists.visiting(player),
            });
        }
        tourists.rival_progress(game, actor)
    } else {
        BTreeMap::new()
    };
    let known_capital_claimants = domination.then(|| {
        let (claimants, counts) = domination_capital_counts(game, &known);
        for (holder, count) in counts {
            if let Some(progress) = civilizations.get_mut(&holder) {
                progress.known_capitals_held = Some(count);
            }
        }
        claimants
    });
    if religion {
        let conversions = religious_majority_counts(game, civilizations.keys().copied());
        for (id, player) in known {
            if let Some(faith) = player.religion
                && let Some(progress) = civilizations.get_mut(&id)
            {
                progress.known_civilizations_converted =
                    Some(conversions.get(&faith).copied().unwrap_or_default());
            }
        }
    }

    Some(WorldRankings {
        civilizations,
        culture_rivals,
        diplomatic_victory_point_goal: diplomacy.then_some(DIPLOMATIC_VICTORY_POINT_GOAL),
        known_capital_claimants,
    })
}
