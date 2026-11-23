use super::*;
use crate::space_race::{ExpeditionDestination, SpaceRacePhase};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

pub(crate) const DIPLOMATIC_VICTORY_POINT_GOAL: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum MajorTeam {
    Explicit(u32),
    Solo(PlayerId),
}

impl MajorTeam {
    fn of(id: PlayerId, player: &Player) -> Self {
        player.team.map_or(Self::Solo(id), Self::Explicit)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DiplomaticVictoryState {
    requirements: Vec<DiplomaticTeamRequirement>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DiplomaticTeamRequirement {
    team: MajorTeam,
    satisfied: bool,
}

fn stock_diplomatic_victory_enabled(game: &Game) -> bool {
    game.ruleset_id == crate::content::STOCK_RULESET_ID
        && game
            .world
            .victory_conditions
            .is_enabled(VictoryKind::Diplomacy)
}

fn diplomatic_team_points(
    game: &Game,
    team: MajorTeam,
    disclosed: impl Fn(PlayerId) -> bool,
) -> u32 {
    game.players
        .iter()
        .filter(|&(id, player)| player.alive && MajorTeam::of(id, player) == team && disclosed(id))
        .map(|(_, player)| player.diplomatic_victory_points)
        .max()
        .unwrap_or(0)
}

pub(crate) fn diplomatic_victory_points(
    game: &Game,
    actor: PlayerId,
    player: &Player,
    disclosed: impl Fn(PlayerId) -> bool,
) -> u32 {
    if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        diplomatic_team_points(game, MajorTeam::of(actor, player), disclosed)
    } else {
        player.diplomatic_victory_points
    }
}

fn diplomatic_team_satisfied(game: &Game, team: MajorTeam) -> bool {
    diplomatic_team_points(game, team, |_| true) >= DIPLOMATIC_VICTORY_POINT_GOAL
}

pub(crate) fn initialize_diplomatic_victory(game: &mut Game) {
    if stock_diplomatic_victory_enabled(game)
        && game.world.diplomatic_victory.is_none()
        && game.phase != Phase::Finished
    {
        game.world.diplomatic_victory = Some(DiplomaticVictoryState {
            requirements: living_major_teams(game)
                .into_iter()
                .map(|(team, _)| DiplomaticTeamRequirement {
                    team,
                    satisfied: diplomatic_team_satisfied(game, team),
                })
                .collect(),
        });
    }
}

fn refresh_diplomatic_registration(game: &mut Game, subject: PlayerId) {
    if !stock_diplomatic_victory_enabled(game) || game.phase == Phase::Finished {
        return;
    }
    let Some(player) = game.players.get(subject) else {
        return;
    };
    let Some(mut state) = game.world.diplomatic_victory.take() else {
        return;
    };
    let team = MajorTeam::of(subject, player);
    if player.alive
        && player.kind == PlayerKind::Major
        && state
            .requirements
            .iter()
            .all(|requirement| requirement.team != team)
    {
        state.requirements.push(DiplomaticTeamRequirement {
            team,
            satisfied: diplomatic_team_satisfied(game, team),
        });
    } else if !player.alive
        && game
            .players
            .iter()
            .all(|(id, player)| !player.alive || MajorTeam::of(id, player) != team)
    {
        state
            .requirements
            .retain(|requirement| requirement.team != team);
    }
    game.world.diplomatic_victory = Some(state);
}

fn diplomatic_victory_at_activation(game: &mut Game, actor: PlayerId) -> Option<Victory> {
    if !stock_diplomatic_victory_enabled(game) {
        return None;
    }
    let team = MajorTeam::of(actor, game.players.get(actor)?);
    let representative = major_players(game)
        .find(|&(id, player)| player.alive && MajorTeam::of(id, player) == team)?
        .0;
    let satisfied = diplomatic_team_satisfied(game, team);
    let requirements = &mut game.world.diplomatic_victory.as_mut()?.requirements;
    let Some(requirement) = requirements
        .iter_mut()
        .find(|requirement| requirement.team == team)
    else {
        // Initialize a newly eligible team without issuing a victory notification.
        requirements.push(DiplomaticTeamRequirement { team, satisfied });
        return None;
    };
    let was_satisfied = std::mem::replace(&mut requirement.satisfied, satisfied);
    (!was_satisfied && satisfied).then_some(Victory {
        player: representative,
        kind: VictoryKind::Diplomacy,
        turn: game.turn,
    })
}

pub(crate) enum StockActivationResult {
    Victory(Victory),
    TimeDefeat,
}

pub(crate) fn stock_victory_at_activation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
) -> Option<StockActivationResult> {
    if game.ruleset_id != crate::content::STOCK_RULESET_ID {
        return None;
    }
    if game.world.turn_limit_reached_without_score(game.turn) {
        // The global Time Defeat callback is registered before any team callback.
        return Some(StockActivationResult::TimeDefeat);
    }
    let score = game
        .world
        .turn_limit_reached(game.turn)
        .then(|| score_victor(rules, game))
        .flatten()
        .map(|player| Victory {
            player,
            kind: VictoryKind::Score,
            turn: game.turn,
        });
    if let Some(score) = &score {
        let actor_team = MajorTeam::of(actor, game.players.get(actor)?);
        let score_team = MajorTeam::of(score.player, game.players.get(score.player)?);
        let diplomatic_callback_is_first = stock_diplomatic_victory_enabled(game)
            && game.world.diplomatic_victory.as_ref().is_some_and(|state| {
                state
                    .requirements
                    .iter()
                    .find(|requirement| {
                        requirement.team == score_team || requirement.team == actor_team
                    })
                    .is_some_and(|requirement| {
                        requirement.team == actor_team && actor_team != score_team
                    })
            });
        if !diplomatic_callback_is_first {
            return Some(StockActivationResult::Victory(score.clone()));
        }
    }
    diplomatic_victory_at_activation(game, actor)
        .or(score)
        .map(StockActivationResult::Victory)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DominationState {
    satisfied: BTreeSet<MajorTeam>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<MajorTeam>,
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

fn retest_domination_after_player_removed(game: &mut Game, removed: PlayerId) {
    let team = game
        .players
        .get(removed)
        .map(|player| MajorTeam::of(removed, player));
    retest_domination(game, team);
}

fn retest_domination(game: &mut Game, ignore_team: Option<MajorTeam>) {
    if !uses_stock_domination(game)
        || game.world.domination.is_none()
        || !domination_enabled(game)
        || game.phase == Phase::Finished
    {
        return;
    }
    let candidates = domination_candidates(game);
    let religious_pending = game
        .world
        .religious_victory
        .as_ref()
        .is_some_and(|state| state.pending.is_some());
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
        if !religious_pending && !previous.contains(&team) {
            state.pending.get_or_insert(team);
        }
    }
}

fn take_pending_domination(game: &mut Game) -> Option<Victory> {
    if !uses_stock_domination(game) {
        return None;
    }
    let team = game.world.domination.as_mut()?.pending.take()?;
    if !domination_enabled(game) {
        return None;
    }
    major_players(game)
        .filter(|(_, player)| player.alive)
        .find(|&(id, player)| MajorTeam::of(id, player) == team)
        .map(|(player, _)| Victory {
            player,
            kind: VictoryKind::Domination,
            turn: game.turn,
        })
}

/// Registered stock team requirements in their notification order.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReligiousVictoryState {
    requirements: Vec<ReligiousTeamRequirement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<MajorTeam>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ReligiousTeamRequirement {
    team: MajorTeam,
    /// Each living teammate has a separate cache of opposing major requirements.
    members: BTreeMap<PlayerId, BTreeMap<PlayerId, bool>>,
}

impl ReligiousTeamRequirement {
    fn initialize(game: &Game, team: MajorTeam) -> Self {
        let subjects = religious_opponents(game, team);
        let members = game
            .players
            .iter()
            .filter(|&(id, player)| player.alive && MajorTeam::of(id, player) == team)
            .map(|(id, _)| (id, subjects.clone()))
            .collect();
        Self { team, members }
    }

    fn satisfied(&self) -> bool {
        self.members
            .values()
            .any(|subjects| subjects.values().all(|&satisfied| satisfied))
    }
}

impl ReligiousVictoryState {
    fn retest(&mut self, game: &Game, mut update: impl FnMut(&mut ReligiousTeamRequirement)) {
        let living_teams = living_major_teams(game);
        let domination_pending = game
            .world
            .domination
            .as_ref()
            .is_some_and(|state| state.pending.is_some());
        for requirement in &mut self.requirements {
            let was_satisfied = requirement.satisfied();
            update(requirement);
            if !domination_pending
                && !was_satisfied
                && requirement.satisfied()
                && living_teams.len() > 1
                && living_teams
                    .iter()
                    .any(|&(team, _)| team == requirement.team)
            {
                self.pending.get_or_insert(requirement.team);
            }
        }
    }
}

fn uses_stock_religious_victory(game: &Game) -> bool {
    game.ruleset_id == crate::content::STOCK_RULESET_ID
}

fn religious_victory_enabled(game: &Game) -> bool {
    game.world
        .victory_conditions
        .is_enabled(VictoryKind::Religion)
}

fn religious_subject(game: &Game, subject: PlayerId) -> Option<MajorTeam> {
    religious_team_for_faith(game, crate::religion::empire_majority(game, subject)?)
}

fn religious_team_for_faith(game: &Game, faith: ReligionId) -> Option<MajorTeam> {
    let founder = game.world.religions.get(faith)?.founder;
    let player = game.players.get(founder)?;
    (player.kind == PlayerKind::Major).then(|| MajorTeam::of(founder, player))
}

fn religious_opponents(game: &Game, candidate: MajorTeam) -> BTreeMap<PlayerId, bool> {
    major_players(game)
        .filter(|&(id, player)| player.alive && MajorTeam::of(id, player) != candidate)
        .map(|(subject, _)| (subject, religious_subject(game, subject) == Some(candidate)))
        .collect()
}

fn living_major_teams(game: &Game) -> Vec<(MajorTeam, PlayerId)> {
    let mut registered = BTreeSet::new();
    major_players(game)
        .filter(|(_, player)| player.alive)
        .map(|(id, player)| (MajorTeam::of(id, player), id))
        .filter(|&(team, _)| registered.insert(team))
        .collect()
}

pub(crate) fn initialize_religious_victory(game: &mut Game) {
    if uses_stock_religious_victory(game)
        && religious_victory_enabled(game)
        && game.world.religious_victory.is_none()
        && game.phase != Phase::Finished
    {
        let requirements = living_major_teams(game)
            .into_iter()
            .map(|(team, _)| ReligiousTeamRequirement::initialize(game, team))
            .collect();
        game.world.religious_victory = Some(ReligiousVictoryState {
            requirements,
            pending: None,
        });
    }
}

fn update_religious_victory(
    game: &mut Game,
    update: impl FnOnce(&Game, &mut ReligiousVictoryState),
) {
    if uses_stock_religious_victory(game)
        && religious_victory_enabled(game)
        && game.phase != Phase::Finished
        && let Some(mut state) = game.world.religious_victory.take()
    {
        update(game, &mut state);
        game.world.religious_victory = Some(state);
    }
}

pub(crate) fn retest_after_city_religion_changed(game: &mut Game, subject: PlayerId) {
    retest_religious_subject(game, subject, |game| religious_subject(game, subject));
}

pub(crate) fn retest_after_city_religion_placement(game: &mut Game, city: CityId) {
    let Some(state) = game.cities.get(city).filter(|state| state.population > 0) else {
        return;
    };
    let owner = state.owner;
    retest_religious_subject(game, owner, |game| {
        let faith = crate::religion::empire_majority_with_secular_city(game, owner, Some(city))?;
        religious_team_for_faith(game, faith)
    });
}

fn retest_religious_subject(
    game: &mut Game,
    subject: PlayerId,
    calculate_faith_team: impl FnOnce(&Game) -> Option<MajorTeam>,
) {
    update_religious_victory(game, |game, state| {
        if state.requirements.is_empty()
            || !game
                .players
                .get(subject)
                .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
        {
            return;
        }
        let faith_team = calculate_faith_team(game);
        state.retest(game, |requirement| {
            for subjects in requirement.members.values_mut() {
                if let Some(satisfied) = subjects.get_mut(&subject) {
                    *satisfied = faith_team == Some(requirement.team);
                }
            }
        });
    });
}

pub(crate) fn retest_victory_after_player_change(game: &mut Game, subject: PlayerId) {
    if game
        .players
        .get(subject)
        .is_some_and(|player| !player.alive)
    {
        retest_domination_after_player_removed(game, subject);
    }
    retest_religion_after_player_change(game, subject);
    refresh_diplomatic_registration(game, subject);
}

fn retest_religion_after_player_change(game: &mut Game, subject: PlayerId) {
    update_religious_victory(game, |game, state| {
        let Some(player) = game.players.get(subject) else {
            return;
        };
        let team = MajorTeam::of(subject, player);
        let major = player.kind == PlayerKind::Major;
        if player.alive {
            let faith_team = major.then(|| religious_subject(game, subject)).flatten();
            state.retest(game, |requirement| {
                if requirement.team == team {
                    requirement
                        .members
                        .insert(subject, religious_opponents(game, team));
                } else if major {
                    for subjects in requirement.members.values_mut() {
                        subjects.insert(subject, faith_team == Some(requirement.team));
                    }
                }
            });
            if major
                && !state
                    .requirements
                    .iter()
                    .any(|requirement| requirement.team == team)
            {
                state
                    .requirements
                    .push(ReligiousTeamRequirement::initialize(game, team));
            }
        } else {
            if living_major_teams(game).len() < 2 {
                state.requirements.clear();
                return;
            }
            if !game
                .players
                .iter()
                .any(|(id, player)| player.alive && MajorTeam::of(id, player) == team)
            {
                state
                    .requirements
                    .retain(|requirement| requirement.team != team);
            }
            state.retest(game, |requirement| {
                if requirement.team == team {
                    requirement.members.remove(&subject);
                } else if major {
                    for subjects in requirement.members.values_mut() {
                        subjects.remove(&subject);
                    }
                }
            });
        }
    });
}

fn take_pending_religious_victory(game: &mut Game) -> Option<Victory> {
    let team = game.world.religious_victory.as_mut()?.pending.take()?;
    if !uses_stock_religious_victory(game) || !religious_victory_enabled(game) {
        return None;
    }
    major_players(game)
        .find(|&(id, player)| player.alive && MajorTeam::of(id, player) == team)
        .map(|(player, _)| Victory {
            player,
            kind: VictoryKind::Religion,
            turn: game.turn,
        })
}

fn stock_religious_victor(game: &Game) -> Option<PlayerId> {
    if !religious_victory_enabled(game) {
        return None;
    }
    let teams = living_major_teams(game);
    if teams.len() < 2 {
        return None;
    }
    let subjects: Vec<_> = major_players(game)
        .filter(|(_, player)| player.alive)
        .map(|(subject, player)| {
            (
                MajorTeam::of(subject, player),
                religious_subject(game, subject),
            )
        })
        .collect();
    teams.into_iter().find_map(|(team, representative)| {
        subjects
            .iter()
            .all(|&(owner, faith)| owner == team || faith == Some(team))
            .then_some(representative)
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
                MajorTeam::of(id, player)
            } else {
                MajorTeam::Solo(id)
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
    let stock_religious_victor = uses_stock_religious_victory(game)
        .then(|| stock_religious_victor(game))
        .flatten();
    evaluate_victories(rules, game, None, true, domination, stock_religious_victor)
}

/// Authored Diplomatic Victory uses the starting player. The turn limit uses the round boundary.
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
        None,
    )
}

pub(crate) fn take_pending_stock_victory(game: &mut Game) -> Option<Victory> {
    take_pending_domination(game).or_else(|| take_pending_religious_victory(game))
}

pub(crate) fn victory_after_action(game: &mut Game) -> Option<Victory> {
    if let Some(victory) = take_pending_stock_victory(game) {
        return Some(victory);
    }
    let domination_winner = authored_domination_winner(game);
    let prevailing_religion = authored_prevailing_religion(game);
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

fn domination_candidates(game: &Game) -> Vec<(MajorTeam, PlayerId)> {
    let living_majors = || major_players(game).filter(|(_, player)| player.alive);
    let Some((first, player)) = living_majors().next() else {
        return Vec::new();
    };
    let first_team = MajorTeam::of(first, player);
    if game
        .players
        .iter()
        .filter(|(_, player)| player.alive)
        .all(|(id, player)| MajorTeam::of(id, player) == first_team)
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
        let holding_team = MajorTeam::of(holder, player);
        if *controlling_team.get_or_insert(holding_team) != holding_team {
            return Vec::new();
        }
    }
    let mut known_teams = BTreeSet::new();
    living_majors()
        .map(|(id, player)| (MajorTeam::of(id, player), id))
        .filter(|&(team, _)| {
            controlling_team.is_none_or(|holder| holder == team) && known_teams.insert(team)
        })
        .collect()
}

fn authored_prevailing_religion(game: &Game) -> Option<ReligionId> {
    if uses_stock_religious_victory(game) || !religious_victory_enabled(game) || !has_rivals(game) {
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
    stock_religious_victor: Option<PlayerId>,
) -> Vec<Victory> {
    let enabled = |kind| game.world.victory_conditions.is_enabled(kind);
    let expedition_destination = crate::space_race::expedition_destination(game);
    let competing = has_rivals(game);
    let tourists =
        enabled(VictoryKind::Culture).then(|| crate::culture::TouristSettlement::new(game));
    let prevailing_religion = authored_prevailing_religion(game);
    let stock_diplomatic_winners: BTreeSet<_> =
        if diplomatic_candidate.is_none() && stock_diplomatic_victory_enabled(game) {
            living_major_teams(game)
                .into_iter()
                .filter(|&(team, _)| diplomatic_team_satisfied(game, team))
                .map(|(_, player)| player)
                .collect()
        } else {
            BTreeSet::new()
        };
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
        if stock_religious_victor == Some(id)
            || (p.religion.is_some() && p.religion == prevailing_religion)
        {
            won.push(VictoryKind::Religion);
        }
        if stock_diplomatic_winners.contains(&id)
            || (game.ruleset_id != crate::content::STOCK_RULESET_ID
                && enabled(VictoryKind::Diplomacy)
                && p.diplomatic_victory_points >= DIPLOMATIC_VICTORY_POINT_GOAL
                && diplomatic_candidate.is_none_or(|next| next == id))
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

#[cfg(test)]
mod religious_tests;
