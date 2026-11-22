//! Public victory progress for the observer and contacted major civilizations.

use crate::{
    culture::CultureObservation,
    ids::PlayerId,
    model::{Game, PlayerKind, VictoryKind},
    rules::Ruleset,
    space_race::{ExpeditionDestination, SpaceRacePhase, expedition_destination},
    systems::{
        DIPLOMATIC_VICTORY_POINT_GOAL, domination_capital_holder, is_domination_claimant,
        scoring_breakdowns,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldRankings {
    /// Surviving major civilizations, indexed in PlayerId order.
    pub civilizations: BTreeMap<PlayerId, VictoryProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diplomatic_victory_point_goal: Option<u32>,
    /// Known majors whose capital is required, including eliminated claimants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_capital_claimants: Option<u32>,
}

/// Each field is present only when its victory condition is enabled.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VictoryProgress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diplomatic_victory_points: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub science_milestone: Option<ScienceVictoryMilestone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub culture: Option<CultureVictoryProgress>,
    /// Victory capitals of known majors currently held, including the holder's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_capitals_held: Option<u32>,
    /// Living known majors following this civilization's religion, including itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_civilizations_converted: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ScienceVictoryMilestone {
    BeforeLaunch,
    EarthSatellite,
    MoonLanding,
    MarsColony,
    ExoplanetExpeditionLaunched,
    ExoplanetExpeditionArrived,
}

impl ScienceVictoryMilestone {
    fn from_phase(phase: SpaceRacePhase, destination: ExpeditionDestination) -> Self {
        match phase {
            SpaceRacePhase::BeforeLaunch => Self::BeforeLaunch,
            SpaceRacePhase::EarthSatellite => Self::EarthSatellite,
            SpaceRacePhase::MoonLanding => Self::MoonLanding,
            SpaceRacePhase::MarsColony => Self::MarsColony,
            SpaceRacePhase::Expedition(_) if phase.has_arrived_at(destination) => {
                Self::ExoplanetExpeditionArrived
            }
            SpaceRacePhase::Expedition(_) => Self::ExoplanetExpeditionLaunched,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CultureVictoryProgress {
    pub domestic_tourists: u32,
    pub visiting_tourists: u32,
}

pub(super) fn observe(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    culture: &CultureObservation,
) -> Option<WorldRankings> {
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
                    diplomatic_victory_points: diplomacy
                        .then_some(player.diplomatic_victory_points),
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
    if enabled(VictoryKind::Culture) {
        for &(player, domestic_tourists, visiting_tourists) in &culture.race {
            if let Some(progress) = civilizations.get_mut(&player) {
                progress.culture = Some(CultureVictoryProgress {
                    domestic_tourists,
                    visiting_tourists,
                });
            }
        }
    }
    let known_capital_claimants = domination.then(|| {
        let mut claimants = 0;
        for (_, claimant) in known.iter().filter(|(_, p)| is_domination_claimant(p)) {
            claimants += 1;
            if let Some(holder) = domination_capital_holder(game, claimant)
                && let Some(progress) = civilizations.get_mut(&holder)
                && let Some(held) = &mut progress.known_capitals_held
            {
                *held += 1;
            }
        }
        claimants
    });
    if religion {
        let mut conversions = BTreeMap::new();
        for &id in civilizations.keys() {
            if let Some(faith) = crate::religion::empire_majority(game, id) {
                *conversions.entry(faith).or_insert(0) += 1;
            }
        }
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
        diplomatic_victory_point_goal: diplomacy.then_some(DIPLOMATIC_VICTORY_POINT_GOAL),
        known_capital_claimants,
    })
}
