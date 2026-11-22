use super::*;
use crate::space_race::{ExpeditionDestination, SpaceRacePhase};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

pub(crate) const DIPLOMATIC_VICTORY_POINT_GOAL: u32 = 20;

pub(crate) fn is_domination_claimant(player: &Player) -> bool {
    player.kind == PlayerKind::Major && (player.alive || player.capital_identity.is_some())
}

pub(crate) fn domination_capital_holder(game: &Game, claimant: &Player) -> Option<PlayerId> {
    claimant
        .capital_identity
        .and_then(|identity| game.cities.get(identity.domination_city))
        .map(|city| city.owner)
}

pub(crate) fn domination_capital_counts<'a>(
    game: &Game,
    players: impl IntoIterator<Item = &'a Player>,
) -> (u32, BTreeMap<PlayerId, u32>) {
    let mut claimants = 0;
    let mut counts = BTreeMap::new();
    for claimant in players.into_iter().filter(|p| is_domination_claimant(p)) {
        claimants += 1;
        if let Some(holder) = domination_capital_holder(game, claimant) {
            *counts.entry(holder).or_default() += 1;
        }
    }
    (claimants, counts)
}

pub(crate) fn religious_majority_counts(
    game: &Game,
    players: impl IntoIterator<Item = PlayerId>,
) -> BTreeMap<ReligionId, u32> {
    let mut counts = BTreeMap::new();
    for id in players {
        if let Some(faith) = crate::religion::empire_majority(game, id) {
            *counts.entry(faith).or_default() += 1;
        }
    }
    counts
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
    pub(crate) fn from_phase(phase: SpaceRacePhase, destination: ExpeditionDestination) -> Self {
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

/// All satisfied conditions in deterministic player/condition order, independent of activation.
pub fn victories(rules: &Ruleset, game: &Game) -> Vec<Victory> {
    evaluate_victories(rules, game, None, true)
}

/// Diplomatic Victory uses the starting player. The turn limit uses the round boundary.
pub(crate) fn victories_at_activation(
    rules: &Ruleset,
    game: &Game,
    next: PlayerId,
    check_turn_limit: bool,
) -> Vec<Victory> {
    evaluate_victories(rules, game, Some(next), check_turn_limit)
}

pub(crate) fn victory_after_action(game: &Game) -> Option<Victory> {
    let (domination_owner, prevailing_religion) = competitive_conditions(game, has_rivals(game));
    if domination_owner.is_none() && prevailing_religion.is_none() {
        return None;
    }
    major_players(game)
        .filter(|(_, p)| p.alive)
        .find_map(|(id, p)| {
            let kind = if domination_owner == Some(id) {
                VictoryKind::Domination
            } else if p.religion.is_some() && p.religion == prevailing_religion {
                VictoryKind::Religion
            } else {
                return None;
            };
            Some(Victory {
                player: id,
                kind,
                turn: game.turn,
            })
        })
}

fn major_players(game: &Game) -> impl Iterator<Item = (PlayerId, &Player)> {
    game.players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
}

fn has_rivals(game: &Game) -> bool {
    major_players(game).nth(1).is_some()
}

fn score_victor(rules: &Ruleset, game: &Game) -> Option<PlayerId> {
    let explicit_teams: BTreeSet<_> = major_players(game).filter_map(|(_, p)| p.team).collect();
    let mut unused_teams = (0..=u32::MAX).filter(|id| !explicit_teams.contains(id));
    let scores = scoring_breakdowns(rules, game, major_players(game).map(|(id, _)| id));
    let mut teams = BTreeMap::new();
    for (id, player) in major_players(game) {
        // An unassigned seat has its own team number, even if it has been eliminated.
        let team = player
            .team
            .unwrap_or_else(|| unused_teams.next().expect("team ID space exhausted"));
        if let Some(score) = scores.get(&id) {
            let (_, total) = teams.entry(team).or_insert((id, 0));
            *total += score.total();
        }
    }
    teams
        .into_iter()
        .max_by_key(|(team, (_, total))| (*total, Reverse(*team)))
        .map(|(_, (representative, _))| representative)
}

fn competitive_conditions(game: &Game, competing: bool) -> (Option<PlayerId>, Option<ReligionId>) {
    let enabled = |kind| game.world.victory_conditions.is_enabled(kind);
    let domination_owner = if competing && enabled(VictoryKind::Domination) {
        let mut holders = major_players(game)
            .filter(|(_, p)| is_domination_claimant(p))
            .map(|(_, p)| domination_capital_holder(game, p));
        holders
            .next()
            .flatten()
            .filter(|&owner| holders.all(|holder| holder == Some(owner)))
    } else {
        None
    };
    let prevailing_religion = if competing && enabled(VictoryKind::Religion) {
        prevailing_religion(game)
    } else {
        None
    };
    (domination_owner, prevailing_religion)
}

fn prevailing_religion(game: &Game) -> Option<ReligionId> {
    let living = || major_players(game).filter(|(_, p)| p.alive);
    if !living().any(|(_, p)| p.religion.is_some()) {
        return None;
    }
    let mut civilizations = living();
    let (first, _) = civilizations.next()?;
    let faith = crate::religion::empire_majority(game, first)?;
    civilizations
        .all(|(id, _)| crate::religion::has_empire_majority(game, id, faith))
        .then_some(faith)
}

fn evaluate_victories(
    rules: &Ruleset,
    game: &Game,
    diplomatic_candidate: Option<PlayerId>,
    check_turn_limit: bool,
) -> Vec<Victory> {
    let enabled = |kind| game.world.victory_conditions.is_enabled(kind);
    let expedition_destination = crate::space_race::expedition_destination(game);
    let competing = has_rivals(game);
    let tourists =
        enabled(VictoryKind::Culture).then(|| crate::culture::TouristSettlement::new(game));
    let (domination_owner, prevailing_religion) = competitive_conditions(game, competing);
    let mut result = Vec::new();
    for (id, p) in major_players(game).filter(|(_, p)| p.alive) {
        let mut won = Vec::new();
        if domination_owner == Some(id) {
            won.push(VictoryKind::Domination);
        }
        if enabled(VictoryKind::Science) && p.space_race.has_arrived_at(expedition_destination) {
            won.push(VictoryKind::Science);
        }
        if competing
            && tourists
                .as_ref()
                .is_some_and(|tourists| tourists.has_culture_victory(game, id))
        {
            won.push(VictoryKind::Culture);
        }
        if p.religion.is_some() && p.religion == prevailing_religion {
            won.push(VictoryKind::Religion);
        }
        if enabled(VictoryKind::Diplomacy)
            && p.diplomatic_victory_points >= DIPLOMATIC_VICTORY_POINT_GOAL
            && diplomatic_candidate.is_none_or(|next| next == id)
        {
            won.push(VictoryKind::Diplomacy);
        }
        for kind in won {
            result.push(Victory {
                player: id,
                kind,
                turn: game.turn,
            });
        }
    }
    if check_turn_limit
        && enabled(VictoryKind::Score)
        && result.is_empty()
        && game.world.turn_limit_reached(game.turn)
        && let Some(id) = score_victor(rules, game)
    {
        result.push(Victory {
            player: id,
            kind: VictoryKind::Score,
            turn: game.turn,
        });
    }
    result
}
