use super::*;
use crate::space_race::{ExpeditionDestination, SpaceRacePhase};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

pub(crate) const DIPLOMATIC_VICTORY_POINT_GOAL: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum DominationTeam {
    Explicit(u32),
    Solo(PlayerId),
}

impl DominationTeam {
    fn of(id: PlayerId, player: &Player) -> Self {
        player.team.map_or(Self::Solo(id), Self::Explicit)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DominationState {
    satisfied: BTreeSet<DominationTeam>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<DominationTeam>,
}

fn uses_stock_domination(game: &Game) -> bool {
    game.ruleset_id == crate::content::STOCK_RULESET_ID
}

fn domination_enabled(game: &Game) -> bool {
    game.world
        .victory_conditions
        .is_enabled(VictoryKind::Domination)
}

pub(crate) fn initialize_domination(game: &mut Game) {
    if uses_stock_domination(game)
        && domination_enabled(game)
        && game.world.domination.is_none()
        && game.phase != Phase::Finished
    {
        game.world.domination = Some(DominationState {
            satisfied: domination_candidates(game)
                .into_iter()
                .map(|(team, _)| team)
                .collect(),
            pending: None,
        });
    }
}

pub(crate) fn retest_domination_after_city_change(game: &mut Game) {
    retest_domination(game, None);
}

pub(crate) fn retest_domination_after_player_removed(game: &mut Game, removed: PlayerId) {
    let team = game
        .players
        .get(removed)
        .map(|player| DominationTeam::of(removed, player));
    retest_domination(game, team);
}

fn retest_domination(game: &mut Game, ignore_team: Option<DominationTeam>) {
    if !uses_stock_domination(game)
        || game.world.domination.is_none()
        || !domination_enabled(game)
        || game.phase == Phase::Finished
    {
        return;
    }
    let candidates = domination_candidates(game);
    let state = game.world.domination.as_mut().unwrap();
    let mut previous = std::mem::take(&mut state.satisfied);
    if let Some(team) = ignore_team.filter(|team| previous.remove(team)) {
        state.satisfied.insert(team);
    }
    for (team, _) in candidates
        .into_iter()
        .filter(|&(team, _)| Some(team) != ignore_team)
    {
        state.satisfied.insert(team);
        if !previous.contains(&team) {
            state.pending.get_or_insert(team);
        }
    }
}

pub(crate) fn take_pending_domination(game: &mut Game) -> Option<Victory> {
    if !uses_stock_domination(game) {
        return None;
    }
    let team = game.world.domination.as_mut()?.pending.take()?;
    if !domination_enabled(game) {
        return None;
    }
    major_players(game)
        .filter(|(_, player)| player.alive)
        .find(|&(id, player)| DominationTeam::of(id, player) == team)
        .map(|(player, _)| Victory {
            player,
            kind: VictoryKind::Domination,
            turn: game.turn,
        })
}

fn domination_capital_holder(game: &Game, claimant: &Player) -> Option<PlayerId> {
    claimant
        .capital_identity
        .and_then(|identity| game.cities.get(identity.domination_city))
        .map(|city| city.owner)
}

fn stock_domination_capital_holder(game: &Game, claimant: &Player) -> Option<PlayerId> {
    domination_capital_holder(game, claimant)
        .filter(|&id| game.players.get(id).is_some_and(|player| player.alive))
}

fn has_ever_owned_city(player: &Player) -> bool {
    // Vacated city slots survive ownership loss, including cities gained by transfer.
    !player.cities.is_empty()
        || !player.free_city_slots.is_empty()
        || player.capital_identity.is_some()
}

pub(crate) fn domination_capital_counts(
    game: &Game,
    known_majors: &[(PlayerId, &Player)],
) -> (u32, BTreeMap<PlayerId, u32>) {
    let stock = uses_stock_domination(game);
    let known_teams: BTreeMap<_, _> = known_majors
        .iter()
        .filter(|(_, player)| player.alive)
        .map(|&(id, player)| {
            let team = if stock {
                DominationTeam::of(id, player)
            } else {
                DominationTeam::Solo(id)
            };
            (id, team)
        })
        .collect();
    let mut claimants = 0;
    let mut team_counts = BTreeMap::<_, u32>::new();
    for &(_, claimant) in known_majors {
        let holder = if stock {
            stock_domination_capital_holder(game, claimant)
        } else {
            domination_capital_holder(game, claimant)
        };
        if let Some(holder) = holder {
            claimants += 1;
            if let Some(team) = known_teams.get(&holder) {
                *team_counts.entry(*team).or_default() += 1;
            }
        } else if (stock && claimant.alive && !has_ever_owned_city(claimant))
            || (!stock && (claimant.alive || claimant.capital_identity.is_some()))
        {
            claimants += 1;
        }
    }
    let counts = known_teams
        .into_iter()
        .map(|(id, team)| (id, team_counts.get(&team).copied().unwrap_or(0)))
        .collect();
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
    let domination = if uses_stock_domination(game) && domination_enabled(game) {
        domination_candidates(game)
            .into_iter()
            .next()
            .map(|(_, id)| id)
    } else {
        authored_domination_winner(game)
    };
    evaluate_victories(rules, game, None, true, domination)
}

/// Diplomatic Victory uses the starting player. The turn limit uses the round boundary.
pub(crate) fn victories_at_activation(
    rules: &Ruleset,
    game: &Game,
    next: PlayerId,
    check_turn_limit: bool,
) -> Vec<Victory> {
    evaluate_victories(
        rules,
        game,
        Some(next),
        check_turn_limit,
        authored_domination_winner(game),
    )
}

pub(crate) fn victory_after_action(game: &mut Game) -> Option<Victory> {
    let domination_winner = take_pending_domination(game)
        .map(|victory| victory.player)
        .or_else(|| authored_domination_winner(game));
    let prevailing_religion = prevailing_religion(game);
    if domination_winner.is_none() && prevailing_religion.is_none() {
        return None;
    }
    major_players(game)
        .filter(|(_, p)| p.alive)
        .find_map(|(id, p)| {
            let kind = if domination_winner == Some(id) {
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

fn authored_domination_winner(game: &Game) -> Option<PlayerId> {
    if uses_stock_domination(game) || !domination_enabled(game) || !has_rivals(game) {
        return None;
    }
    let mut holders = major_players(game)
        .filter(|(_, major)| major.alive || major.capital_identity.is_some())
        .map(|(_, major)| domination_capital_holder(game, major));
    holders
        .next()
        .flatten()
        .filter(|&owner| holders.all(|holder| holder == Some(owner)))
}

fn domination_candidates(game: &Game) -> Vec<(DominationTeam, PlayerId)> {
    let living_majors = || major_players(game).filter(|(_, player)| player.alive);
    let Some((first, player)) = living_majors().next() else {
        return Vec::new();
    };
    let first_team = DominationTeam::of(first, player);
    if game
        .players
        .iter()
        .filter(|(_, player)| player.alive)
        .all(|(id, player)| DominationTeam::of(id, player) == first_team)
    {
        return vec![(first_team, first)];
    }
    if living_majors().any(|(_, player)| !has_ever_owned_city(player)) {
        return Vec::new();
    }

    let mut controlling_team = None;
    for holder in
        major_players(game).filter_map(|(_, major)| stock_domination_capital_holder(game, major))
    {
        let player = game.players.get(holder).unwrap();
        let holding_team = DominationTeam::of(holder, player);
        if *controlling_team.get_or_insert(holding_team) != holding_team {
            return Vec::new();
        }
    }
    let mut known_teams = BTreeSet::new();
    living_majors()
        .map(|(id, player)| (DominationTeam::of(id, player), id))
        .filter(|&(team, _)| {
            controlling_team.is_none_or(|holder| holder == team) && known_teams.insert(team)
        })
        .collect()
}

fn prevailing_religion(game: &Game) -> Option<ReligionId> {
    if !game
        .world
        .victory_conditions
        .is_enabled(VictoryKind::Religion)
        || !has_rivals(game)
    {
        return None;
    }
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
    domination_winner: Option<PlayerId>,
) -> Vec<Victory> {
    let enabled = |kind| game.world.victory_conditions.is_enabled(kind);
    let expedition_destination = crate::space_race::expedition_destination(game);
    let competing = has_rivals(game);
    let tourists =
        enabled(VictoryKind::Culture).then(|| crate::culture::TouristSettlement::new(game));
    let prevailing_religion = prevailing_religion(game);
    let mut result = Vec::new();
    for (id, p) in major_players(game).filter(|(_, p)| p.alive) {
        let mut won = Vec::new();
        if domination_winner == Some(id) {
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
