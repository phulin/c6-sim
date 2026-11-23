use super::{
    MajorTeam, cull_religious_teams, cultural, diplomatic_team_satisfied, domination_enabled,
    has_living_team_member, initialize_domination_team, initialize_religious_team,
    living_major_teams, major_players, other_stock_victory_pending, religious_victory_enabled,
    retest_domination_after_player_removed, science_enabled, science_team_satisfied, score_victor,
    stock_diplomatic_victory_enabled, update_religious_member, update_religious_opponent,
};
use crate::{
    content::STOCK_RULESET_ID,
    culture::TouristSettlement,
    ids::PlayerId,
    model::{Game, Phase, PlayerKind, Victory, VictoryKind},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

/// Legacy activation state retained for snapshot migration.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DiplomaticVictoryState {
    requirements: Vec<DiplomaticTeamRequirement>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DiplomaticTeamRequirement {
    team: MajorTeam,
    satisfied: bool,
}

/// Stock activation and roster subscriptions in their registration order.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StockActivationVictoryState {
    teams: Vec<MajorTeam>,
    requirements: Vec<StockVictoryRequirement>,
    #[serde(
        default,
        alias = "pending_culture",
        skip_serializing_if = "Option::is_none"
    )]
    pending: Option<Victory>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum StockVictoryRequirement {
    Score(MajorTeam),
    Culture(cultural::CultureComparison),
    Diplomatic { team: MajorTeam, satisfied: bool },
    Roster(RosterRequirement),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum RosterRequirement {
    Domination(MajorTeam),
    CultureTeam(MajorTeam),
    CultureMember(MajorTeam, PlayerId),
    ReligiousTeam(MajorTeam),
    ReligiousMember(MajorTeam, PlayerId),
    Science { team: MajorTeam, satisfied: bool },
}

impl RosterRequirement {
    fn team(self) -> MajorTeam {
        match self {
            Self::Domination(team)
            | Self::CultureTeam(team)
            | Self::CultureMember(team, _)
            | Self::ReligiousTeam(team)
            | Self::ReligiousMember(team, _)
            | Self::Science { team, .. } => team,
        }
    }
}

impl StockVictoryRequirement {
    fn requires_competing_teams(&self) -> bool {
        !matches!(
            self,
            Self::Score(_)
                | Self::Diplomatic { .. }
                | Self::Roster(
                    RosterRequirement::Domination(_) | RosterRequirement::Science { .. }
                )
        )
    }

    fn team(&self) -> MajorTeam {
        match self {
            Self::Score(team) | Self::Diplomatic { team, .. } => *team,
            Self::Culture(comparison) => comparison.team,
            Self::Roster(requirement) => requirement.team(),
        }
    }
}

impl StockActivationVictoryState {
    fn register_team(
        &mut self,
        game: &Game,
        team: MajorTeam,
        tourists: Option<&TouristSettlement<'_>>,
        diplomatic_satisfied: Option<bool>,
    ) {
        self.teams.push(team);
        if game.world.victory_conditions.is_enabled(VictoryKind::Score) {
            self.requirements.push(StockVictoryRequirement::Score(team));
        }
        if domination_enabled(game) {
            self.subscribe_roster(RosterRequirement::Domination(team));
        }
        if let Some(tourists) = tourists {
            self.subscribe_roster(RosterRequirement::CultureTeam(team));
            for (id, player) in game.players.iter() {
                if player.alive && MajorTeam::of(id, player) == team {
                    self.subscribe_culture_member(game, team, id, tourists);
                }
            }
        }
        if religious_victory_enabled(game) {
            self.subscribe_roster(RosterRequirement::ReligiousTeam(team));
            for (id, player) in game.players.iter() {
                if player.alive && MajorTeam::of(id, player) == team {
                    self.subscribe_roster(RosterRequirement::ReligiousMember(team, id));
                }
            }
        }
        if science_enabled(game) {
            self.requirements
                .push(Self::science_requirement(game, team));
        }
        if stock_diplomatic_victory_enabled(game) {
            self.requirements.push(StockVictoryRequirement::Diplomatic {
                team,
                satisfied: diplomatic_satisfied
                    .unwrap_or_else(|| diplomatic_team_satisfied(game, team)),
            });
        }
    }

    fn science_requirement(game: &Game, team: MajorTeam) -> StockVictoryRequirement {
        StockVictoryRequirement::Roster(RosterRequirement::Science {
            team,
            satisfied: science_team_satisfied(game, team),
        })
    }

    fn add_missing_science_requirements(&mut self, game: &Game) {
        for (index, &team) in self.teams.iter().enumerate() {
            if self.requirements.iter().any(|requirement| {
                matches!(requirement, StockVictoryRequirement::Roster(
                    RosterRequirement::Science { team: registered, .. }
                ) if *registered == team)
            }) {
                continue;
            }
            let later_teams = &self.teams[index + 1..];
            let insert_at = self.requirements.iter().position(|requirement| {
                matches!(requirement, StockVictoryRequirement::Diplomatic { team: registered, .. }
                    if *registered == team)
                    || later_teams.contains(&requirement.team())
            }).unwrap_or(self.requirements.len());
            self.requirements
                .insert(insert_at, Self::science_requirement(game, team));
        }
    }

    fn retest_science(&mut self, game: &Game, team: MajorTeam) {
        if !science_enabled(game) {
            return;
        }
        for requirement in &mut self.requirements {
            let StockVictoryRequirement::Roster(RosterRequirement::Science {
                team: candidate,
                satisfied,
            }) = requirement
            else {
                continue;
            };
            if *candidate == team {
                let current = science_team_satisfied(game, team);
                let previous = std::mem::replace(satisfied, current);
                if !previous && current {
                    self.pending = victory(game, team, VictoryKind::Science);
                }
                break;
            }
        }
    }

    fn subscribe_roster(&mut self, requirement: RosterRequirement) {
        self.requirements
            .push(StockVictoryRequirement::Roster(requirement));
    }

    fn subscribe_culture_member(
        &mut self,
        game: &Game,
        team: MajorTeam,
        member: PlayerId,
        tourists: &TouristSettlement<'_>,
    ) {
        self.subscribe_roster(RosterRequirement::CultureMember(team, member));
        self.requirements.extend(
            major_players(game)
                .filter(|&(rival, player)| player.alive && MajorTeam::of(rival, player) != team)
                .map(|(rival, _)| cultural::CultureComparison::new(team, member, rival, tourists))
                .map(StockVictoryRequirement::Culture),
        );
    }

    fn roster_callbacks(&self) -> Vec<RosterRequirement> {
        self.requirements
            .iter()
            .filter_map(|requirement| match requirement {
                StockVictoryRequirement::Roster(requirement) => Some(*requirement),
                _ => None,
            })
            .collect()
    }

    fn culture_member_satisfied(&self, member: PlayerId) -> bool {
        self.requirements.iter().all(|requirement| {
            !matches!(requirement, StockVictoryRequirement::Culture(leaf)
                if leaf.member == member && !leaf.satisfied)
        })
    }

    fn culture_team_satisfied(
        &self,
        game: &Game,
        team: MajorTeam,
        except: Option<PlayerId>,
    ) -> bool {
        self.requirements.iter().any(|requirement| {
            matches!(requirement,
                StockVictoryRequirement::Roster(RosterRequirement::CultureMember(candidate, member))
                    if *candidate == team && Some(*member) != except
                        && game.players.get(*member).is_some_and(|player| player.alive)
                        && self.culture_member_satisfied(*member))
        })
    }

    fn at_activation(&mut self, rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<Victory> {
        let player = game.players.get(actor)?;
        let actor_team = MajorTeam::of(actor, player);
        let score = (game.world.victory_conditions.is_enabled(VictoryKind::Score)
            && game.world.turn_limit_reached(game.turn))
        .then(|| score_victor(rules, game))
        .flatten()
        .map(|winner| {
            (
                MajorTeam::of(winner, game.players.get(winner).unwrap()),
                winner,
            )
        });
        let check_culture = player.kind == PlayerKind::Major
            && cultural::enabled(game)
            && living_major_teams(game).len() > 1;
        let mut tourists = None;
        let mut diplomatic_satisfied = None;
        for index in 0..self.requirements.len() {
            match &mut self.requirements[index] {
                StockVictoryRequirement::Score(team) => {
                    if let Some((_, player)) = score.filter(|(winner, _)| winner == team) {
                        return Some(Victory {
                            player,
                            kind: VictoryKind::Score,
                            turn: game.turn,
                        });
                    }
                }
                StockVictoryRequirement::Culture(leaf) if check_culture => {
                    let tourists = tourists.get_or_insert_with(|| TouristSettlement::new(game));
                    let satisfied = tourists.visiting_exceeds_domestic(leaf.member, leaf.rival);
                    let was_satisfied = std::mem::replace(&mut leaf.satisfied, satisfied);
                    let (team, member) = (leaf.team, leaf.member);
                    if !was_satisfied && satisfied && self.culture_member_satisfied(member) {
                        // A different teammate may have kept the OR requirement satisfied.
                        if !self.culture_team_satisfied(game, team, Some(member)) {
                            return victory(game, team, VictoryKind::Culture);
                        }
                    }
                }
                StockVictoryRequirement::Diplomatic { team, satisfied }
                    if *team == actor_team && stock_diplomatic_victory_enabled(game) =>
                {
                    let current = *diplomatic_satisfied
                        .get_or_insert_with(|| diplomatic_team_satisfied(game, actor_team));
                    let previous = std::mem::replace(satisfied, current);
                    if !previous && current {
                        return victory(game, actor_team, VictoryKind::Diplomacy);
                    }
                }
                _ => (),
            }
        }
        None
    }
}

fn victory(game: &Game, team: MajorTeam, kind: VictoryKind) -> Option<Victory> {
    major_players(game)
        .find(|&(id, player)| player.alive && MajorTeam::of(id, player) == team)
        .map(|(player, _)| Victory {
            player,
            kind,
            turn: game.turn,
        })
}

pub(crate) fn initialize_stock_activation_victory(game: &mut Game) {
    if game.ruleset_id != STOCK_RULESET_ID
        || game.phase == Phase::Finished
        || !(cultural::enabled(game)
            || stock_diplomatic_victory_enabled(game)
            || domination_enabled(game)
            || religious_victory_enabled(game)
            || science_enabled(game)
            || game.world.victory_conditions.is_enabled(VictoryKind::Score))
    {
        return;
    }

    if let Some(mut state) = game.world.stock_activation_victory.take() {
        if science_enabled(game) {
            state.add_missing_science_requirements(game);
        }
        game.world.stock_activation_victory = Some(state);
        return;
    }

    let mut state = StockActivationVictoryState::default();
    let teams = living_major_teams(game);
    let legacy = game.world.diplomatic_victory.take();
    let tourists = cultural::enabled(game).then(|| TouristSettlement::new(game));
    if let Some(legacy) = legacy {
        for requirement in legacy.requirements {
            if has_living_team_member(game, requirement.team)
                && !state.teams.contains(&requirement.team)
            {
                state.register_team(
                    game,
                    requirement.team,
                    tourists.as_ref(),
                    Some(requirement.satisfied),
                );
            }
        }
    }
    for (team, _) in teams {
        if !state.teams.contains(&team) {
            state.register_team(game, team, tourists.as_ref(), None);
        }
    }
    game.world.stock_activation_victory = Some(state);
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
    if game.ruleset_id != STOCK_RULESET_ID {
        return None;
    }
    if game.world.turn_limit_reached_without_score(game.turn) {
        // The global Time Defeat callback is registered before any team callback.
        return Some(StockActivationResult::TimeDefeat);
    }
    let mut state = game.world.stock_activation_victory.take()?;
    let winner = state.at_activation(rules, game, actor);
    game.world.stock_activation_victory = Some(state);
    winner.map(StockActivationResult::Victory)
}

pub(super) fn roster_victory_pending(game: &Game) -> bool {
    game.world
        .stock_activation_victory
        .as_ref()
        .is_some_and(|state| state.pending.is_some())
}

pub(super) fn take_pending_roster_victory(game: &mut Game) -> Option<Victory> {
    game.world.stock_activation_victory.as_mut()?.pending.take()
}

pub(crate) fn retest_science_after_arrival(game: &mut Game, owner: PlayerId) {
    if !science_enabled(game)
        || game.phase == Phase::Finished
        || game.world.winner.is_some()
        || other_stock_victory_pending(game)
    {
        return;
    }
    let Some(player) = game
        .players
        .get(owner)
        .filter(|player| player.alive && player.kind == PlayerKind::Major)
    else {
        return;
    };
    let team = MajorTeam::of(owner, player);
    let Some(mut state) = game.world.stock_activation_victory.take() else {
        return;
    };
    if state.pending.is_none() {
        state.retest_science(game, team);
    }
    game.world.stock_activation_victory = Some(state);
}

pub(super) fn refresh_registration(game: &mut Game, subject: PlayerId) {
    if game.phase == Phase::Finished || game.world.winner.is_some() {
        return;
    }
    let Some(player) = game.players.get(subject) else {
        return;
    };
    let (alive, major, team) = (
        player.alive,
        player.kind == PlayerKind::Major,
        MajorTeam::of(subject, player),
    );
    let Some(mut state) = game.world.stock_activation_victory.take() else {
        return;
    };
    if state.pending.is_none() && !other_stock_victory_pending(game) {
        if alive {
            state.revive(game, subject, team, major);
        } else {
            state.remove(game, subject, team, major);
        }
    }
    game.world.stock_activation_victory = Some(state);
}

impl StockActivationVictoryState {
    fn revive(&mut self, game: &mut Game, subject: PlayerId, team: MajorTeam, major: bool) {
        if major && !self.teams.contains(&team) {
            if domination_enabled(game) {
                initialize_domination_team(game, team);
            }
            if religious_victory_enabled(game) {
                initialize_religious_team(game, team);
            }
            let tourists = cultural::enabled(game).then(|| TouristSettlement::new(game));
            self.register_team(game, team, tourists.as_ref(), None);
        }

        // The manager registered any new root before the existing collections learn of revival.
        for requirement in self.roster_callbacks() {
            match requirement {
                RosterRequirement::CultureTeam(candidate) if candidate == team => {
                    if !self.requirements.iter().any(|requirement| matches!(
                        requirement, StockVictoryRequirement::Roster(RosterRequirement::CultureMember(_, member))
                            if *member == subject
                    )) {
                        let tourists = TouristSettlement::new(game);
                        let was_satisfied = self.culture_team_satisfied(game, team, None);
                        self.subscribe_culture_member(game, team, subject, &tourists);
                        self.notify_culture_transition(game, team, was_satisfied);
                    }
                }
                RosterRequirement::CultureMember(candidate, member) if major && candidate != team => {
                    if !self.requirements.iter().any(|requirement| matches!(
                        requirement, StockVictoryRequirement::Culture(leaf)
                            if leaf.member == member && leaf.rival == subject
                    )) {
                        let tourists = TouristSettlement::new(game);
                        self.requirements.push(StockVictoryRequirement::Culture(
                            cultural::CultureComparison::new(candidate, member, subject, &tourists)
                        ));
                    }
                }
                RosterRequirement::ReligiousTeam(candidate) if candidate == team => {
                    if !self.requirements.iter().any(|requirement| matches!(
                        requirement, StockVictoryRequirement::Roster(RosterRequirement::ReligiousMember(_, member))
                            if *member == subject
                    )) {
                        self.subscribe_roster(RosterRequirement::ReligiousMember(team, subject));
                        update_religious_member(game, team, subject, true);
                    }
                }
                RosterRequirement::ReligiousMember(candidate, member) if major && candidate != team => {
                    update_religious_opponent(game, candidate, member, subject, true);
                }
                RosterRequirement::Science { team: candidate, .. } if candidate == team => {
                    self.retest_science(game, team);
                }
                _ => (),
            }
            if self.pending.is_some() || other_stock_victory_pending(game) {
                break;
            }
        }
    }

    fn remove(&mut self, game: &mut Game, subject: PlayerId, team: MajorTeam, major: bool) {
        // The manager culls whole roots before the surviving collections receive Removed.
        let competing = living_major_teams(game).len() > 1;
        self.teams
            .retain(|&team| has_living_team_member(game, team));
        self.requirements.retain(|requirement| {
            self.teams.contains(&requirement.team())
                && (competing || !requirement.requires_competing_teams())
        });
        self.teams.retain(|&team| {
            self.requirements
                .iter()
                .any(|requirement| requirement.team() == team)
        });
        cull_religious_teams(game, competing);
        if let Some(state) = game.world.domination.as_mut() {
            state.satisfied.retain(|team| self.teams.contains(team));
        }
        for requirement in self.roster_callbacks() {
            match requirement {
                RosterRequirement::Domination(candidate) if candidate != team => {
                    retest_domination_after_player_removed(game, candidate);
                }
                RosterRequirement::CultureTeam(candidate) if candidate == team => {
                    self.requirements.retain(|requirement| match requirement {
                        StockVictoryRequirement::Culture(leaf) => leaf.member != subject,
                        StockVictoryRequirement::Roster(RosterRequirement::CultureMember(
                            _,
                            member,
                        )) => *member != subject,
                        _ => true,
                    });
                }
                RosterRequirement::CultureMember(candidate, member)
                    if major && candidate != team =>
                {
                    let was_satisfied = self.culture_team_satisfied(game, candidate, None);
                    self.requirements.retain(|requirement| {
                        !matches!(
                            requirement, StockVictoryRequirement::Culture(leaf)
                                if leaf.member == member && leaf.rival == subject
                        )
                    });
                    self.notify_culture_transition(game, candidate, was_satisfied);
                }
                RosterRequirement::ReligiousTeam(candidate) if candidate == team => {
                    self.requirements.retain(|requirement| !matches!(
                        requirement, StockVictoryRequirement::Roster(RosterRequirement::ReligiousMember(_, member))
                            if *member == subject
                    ));
                    update_religious_member(game, team, subject, false);
                }
                RosterRequirement::ReligiousMember(candidate, member)
                    if major && candidate != team =>
                {
                    update_religious_opponent(game, candidate, member, subject, false);
                }
                RosterRequirement::Science {
                    team: candidate, ..
                } if candidate == team => {
                    self.retest_science(game, team);
                }
                _ => (),
            }
            if self.pending.is_some() || other_stock_victory_pending(game) {
                break;
            }
        }
    }

    fn notify_culture_transition(&mut self, game: &Game, team: MajorTeam, was_satisfied: bool) {
        if !was_satisfied
            && living_major_teams(game).len() > 1
            && self.culture_team_satisfied(game, team, None)
        {
            self.pending = victory(game, team, VictoryKind::Culture);
        }
    }
}
