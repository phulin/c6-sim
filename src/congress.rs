//! World Congress resolutions, emergencies, and scored competitions.
//! See `docs/diplomacy.md#world-congress`.
use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap};
mod catalog;
pub use catalog::*;
mod scoring;
pub use scoring::{CompetitionBonuses, CompetitionStanding, PrizeCredits, Prizes, ScoreEvent};
mod competitions;
pub use competitions::*;
mod emergency_profile;
pub use emergency_profile::*;
mod emergency_effects;
pub use emergency_effects::*;
mod ordinary_effects;
pub use ordinary_effects::*;
mod resolutions;
pub use resolutions::targets;
use resolutions::{regular_agenda, stored_target_valid};
mod choices;
pub use choices::*;
mod effects;
mod emergency;
pub use effects::*;
pub use emergency::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Side {
    A,
    B,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ballot {
    pub side: Side,
    pub target: Target,
    pub votes: u32,
    pub cost: i32,
    pub favor_before: i32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agenda {
    pub resolution: Resolution,
    pub ballots: BTreeMap<PlayerId, Option<Ballot>>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub opened: u32,
    pub participants: Vec<PlayerId>,
    pub agenda: Vec<Agenda>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
enum OpeningTargets {
    Shared(Vec<Target>),
    PerVoter(BTreeMap<PlayerId, Vec<Target>>),
}

impl OpeningTargets {
    fn for_voter(&self, actor: PlayerId) -> &[Target] {
        match self {
            Self::Shared(list) => list,
            Self::PerVoter(lists) => lists.get(&actor).map(Vec::as_slice).unwrap_or_default(),
        }
    }

    fn is_valid(
        &self,
        rules: &Ruleset,
        game: &Game,
        participants: &[PlayerId],
        resolution: Resolution,
    ) -> bool {
        let valid_targets = |list: &[Target]| {
            let mut unique = std::collections::BTreeSet::new();
            list.iter().all(|target| {
                stored_target_valid(rules, game, resolution, target) && unique.insert(target)
            })
        };
        match self {
            Self::Shared(list) => valid_targets(list),
            Self::PerVoter(lists) => {
                lists.len() == participants.len()
                    && participants
                        .iter()
                        .all(|actor| lists.get(actor).is_some_and(|list| valid_targets(list)))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VotingSession {
    Regular,
    Special { agenda: Vec<usize> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum SessionKind {
    Regular,
    Special,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct PendingSession {
    turn: u32,
    kind: SessionKind,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct RegularClock {
    counted_through: u32,
    rounds: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enactment {
    pub resolution: Resolution,
    pub side: Side,
    pub target: Target,
    pub expires: u32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub last_any_session: u32,
    last_special_session: Option<u32>,
    regular_clock: Option<RegularClock>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    previous_ordinary_resolutions: Vec<Resolution>,
    /// The stock target validator keeps these choices until the match is reloaded.
    #[serde(skip)]
    luxury_targets: Option<Vec<Target>>,
    pending_session: Option<PendingSession>,
    queued_emergencies: Vec<PendingEmergency>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    stock_emergencies: Vec<StockEmergency>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    scored_discussions: BTreeMap<ScoredKind, ScoredDiscussion>,
    pub scored: Vec<ScoredCompetition>,
    /// Indices of competitions started under the stock discussion lifecycle.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    stock_scored: std::collections::BTreeSet<usize>,
    /// Live enrollment for stock Aid Requests, keyed by their append-only index.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    stock_aid_members: BTreeMap<usize, Vec<PlayerId>>,
    pub(crate) last_favor_round: Option<u32>,
    pub(crate) favor_snapshots: BTreeMap<PlayerId, FavorSnapshot>,
    pub bonuses: BTreeMap<PlayerId, CompetitionBonuses>,
    pub prize_credits: BTreeMap<PlayerId, PrizeCredits>,
    pub emergency_results: Vec<ArmedResult>,
    pub session: Option<Session>,
    #[serde(skip_serializing_if = "Option::is_none")]
    regular_opening_targets: Option<Vec<OpeningTargets>>,
    pub active: Vec<Enactment>,
    pub history: Vec<Enactment>,
    pub last_session: u32,
    pub opportunities: Vec<Opportunity>,
    pub competitions: Vec<Competition>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Vote {
        agenda: usize,
        side: Side,
        target: Target,
        votes: u32,
    },
    /// Kept for deserializing older commands. Regular Sessions require a vote.
    Abstain {
        agenda: usize,
    },
    Emergency(EmergencyCommand),
}
/// Full lazy ballot space: choose either side, any listed target, and 1..=max_votes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BallotOptions {
    pub agenda: usize,
    pub resolution: Resolution,
    pub targets: Vec<Target>,
    pub max_votes: u32,
    #[serde(default, skip_serializing_if = "VotePrice::is_standard")]
    pub price: VotePrice,
}
/// The complete Diplomatic Favor price of a ballot at the saved game speed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VotePrice(u32);

impl Default for VotePrice {
    fn default() -> Self {
        Self(100)
    }
}

impl VotePrice {
    pub fn for_game(game: &Game) -> Self {
        Self(crate::environment::speed_percent(game))
    }

    pub(crate) fn is_standard(&self) -> bool {
        *self == Self::default()
    }

    pub fn cost(self, votes: u32) -> i64 {
        if votes <= 1 {
            return 0;
        }
        let standard = 5 * u128::from(votes) * u128::from(votes - 1);
        let scaled = standard * u128::from(self.0.max(1)) / 100;
        i64::try_from(scaled.max(1)).unwrap_or(i64::MAX)
    }

    pub fn affordable_cost(self, votes: u32, favor: i32) -> Option<i32> {
        let cost = i32::try_from(self.cost(votes)).ok()?;
        (votes > 0 && cost <= favor).then_some(cost)
    }

    pub fn max_votes(self, favor: i32) -> u32 {
        let favor = favor.max(0);
        let (mut low, mut high) = (0, u32::MAX);
        while low < high {
            let middle = high - (high - low) / 2;
            if self.affordable_cost(middle, favor).is_some() {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        low
    }
}

/// Standard-speed compatibility quote. Use `VotePrice::for_game` for a match.
pub fn vote_cost(votes: u32) -> i64 {
    VotePrice::default().cost(votes)
}
fn is_living_major(player: &Player) -> bool {
    player.alive && player.kind == PlayerKind::Major
}
fn majors(game: &Game) -> Vec<PlayerId> {
    game.players
        .iter()
        .filter(|(_, p)| is_living_major(p))
        .map(|(id, _)| id)
        .collect()
}
fn target_offered_to(game: &Game, actor: PlayerId, target: &Target) -> bool {
    match target {
        Target::Player(target) => {
            *target == actor
                || game
                    .players
                    .get(actor)
                    .is_some_and(|voter| voter.met.contains(target))
        }
        _ => true,
    }
}

fn opening_targets<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    agenda: usize,
    resolution: Resolution,
) -> Cow<'a, [Target]> {
    game.systems
        .congress
        .regular_opening_targets
        .as_ref()
        .and_then(|lists| lists.get(agenda))
        .map_or_else(
            || {
                let mut list = targets(rules, game, resolution);
                list.retain(|target| target_offered_to(game, actor, target));
                Cow::Owned(list)
            },
            |list| Cow::Borrowed(list.for_voter(actor)),
        )
}

fn unanswered_regular_agendas(
    game: &Game,
    actor: PlayerId,
) -> impl Iterator<Item = (usize, &Agenda)> {
    game.systems
        .congress
        .session
        .as_ref()
        .filter(move |s| s.participants.contains(&actor) && living_major(game, actor).is_ok())
        .into_iter()
        .flat_map(|s| s.agenda.iter().enumerate())
        .filter(move |(_, a)| !a.ballots.contains_key(&actor))
}

fn has_regular_target(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    agenda: usize,
    resolution: Resolution,
) -> bool {
    !opening_targets(rules, game, actor, agenda, resolution).is_empty()
}

pub(crate) fn ballot_resolution(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    agenda: usize,
) -> Option<Resolution> {
    if game.phase != Phase::WorldCongress(VotingSession::Regular) {
        return None;
    }
    unanswered_regular_agendas(game, actor)
        .find(|(index, item)| {
            *index == agenda && has_regular_target(rules, game, actor, agenda, item.resolution)
        })
        .map(|(_, item)| item.resolution)
}

pub fn ballot_options(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<BallotOptions> {
    if game.phase != Phase::WorldCongress(VotingSession::Regular) {
        return vec![];
    }
    let favor = game.players.get(actor).map_or(0, |p| p.diplomatic_favor);
    let price = VotePrice::for_game(game);
    let max_votes = price.max_votes(favor);
    unanswered_regular_agendas(game, actor)
        .filter_map(|(agenda, item)| {
            let resolution = item.resolution;
            let targets = opening_targets(rules, game, actor, agenda, resolution).into_owned();
            (!targets.is_empty()).then_some(BallotOptions {
                agenda,
                resolution,
                targets,
                max_votes,
                price,
            })
        })
        .collect()
}
pub fn pending_decision(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<String> {
    match &game.phase {
        Phase::WorldCongress(VotingSession::Regular) => unanswered_regular_agendas(game, actor)
            .any(|(agenda, item)| has_regular_target(rules, game, actor, agenda, item.resolution))
            .then(|| "World Congress ballot: choose an option, target, and vote count".into()),
        Phase::WorldCongress(VotingSession::Special { agenda }) => {
            emergency_pending(game, actor, agenda)
        }
        _ => None,
    }
}

pub fn is_required(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::Vote { .. }
            | Command::Emergency(EmergencyCommand::Respond { .. } | EmergencyCommand::Vote { .. })
    )
}
pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    if let Command::Emergency(c) = cmd {
        living_major(game, actor)?;
        return validate_emergency(game, actor, c);
    }
    prepare_ballot(rules, game, actor, cmd).map(|_| ())
}

fn living_major(game: &Game, actor: PlayerId) -> Result<&Player, String> {
    game.players
        .get(actor)
        .filter(|p| is_living_major(p))
        .ok_or_else(|| "living major required".into())
}

pub(crate) struct BallotPlan {
    actor: PlayerId,
    agenda: usize,
    ballot: Ballot,
}

pub(crate) fn prepare_ballot(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<BallotPlan, String> {
    let Command::Vote {
        agenda,
        side,
        target,
        votes,
    } = cmd
    else {
        return Err("Regular Sessions require an explicit vote".into());
    };
    let player = living_major(game, actor)?;
    if game.phase != Phase::WorldCongress(VotingSession::Regular) {
        return Err("Regular Session voting is closed".into());
    }
    let agenda = *agenda;
    let resolution = unanswered_regular_agendas(game, actor)
        .find(|(index, _)| *index == agenda)
        .map(|(_, item)| item.resolution)
        .ok_or("no unanswered ballot")?;
    if !resolution.supported() {
        return Err("Congress resolution integration is incomplete".into());
    }
    let favor_before = player.diplomatic_favor.max(0);
    let cost = VotePrice::for_game(game)
        .affordable_cost(*votes, favor_before)
        .filter(|_| opening_targets(rules, game, actor, agenda, resolution).contains(target))
        .ok_or("invalid target or unaffordable vote count")?;
    let ballot = Ballot {
        side: *side,
        target: target.clone(),
        votes: *votes,
        cost,
        favor_before,
    };
    Ok(BallotPlan {
        actor,
        agenda,
        ballot,
    })
}

pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    let mut events = if let Command::Emergency(c) = cmd {
        match prepare_emergency(game, actor, &c) {
            Ok(plan) => plan.apply(game),
            Err(error) => return vec![format!("rejected Congress emergency: {error}")],
        }
    } else {
        match prepare_ballot(rules, game, actor, &cmd) {
            Ok(plan) => plan.apply(game),
            Err(error) => return vec![format!("rejected Congress ballot: {error}")],
        }
    };
    advance_voting(rules, game, &mut events);
    events
}

impl BallotPlan {
    pub(crate) fn apply(self, game: &mut Game) -> Vec<String> {
        game.players.get_mut(self.actor).unwrap().diplomatic_favor -= self.ballot.cost;
        game.systems.congress.session.as_mut().unwrap().agenda[self.agenda]
            .ballots
            .insert(self.actor, Some(self.ballot));
        vec!["Congress ballot recorded".into()]
    }
}

/// Publish the next unanswered voter, or resolve the complete session.
pub(crate) fn advance_voting(rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) {
    let Phase::WorldCongress(_) = game.phase else {
        return;
    };
    if let Some(next) = majors(game)
        .into_iter()
        .find(|&actor| pending_decision(rules, game, actor).is_some())
    {
        game.active_player = next;
        return;
    }
    if let Phase::WorldCongress(session) = std::mem::take(&mut game.phase) {
        match session {
            VotingSession::Regular => events.extend(resolve(rules, game)),
            VotingSession::Special { agenda } => resolve_special(game, agenda, events),
        }
    }
}

fn scaled_thirty_turn_duration(game: &Game) -> u32 {
    match crate::environment::speed_percent(game) {
        50 => 20,
        67 => 25,
        100 => 30,
        150 => 40,
        300 => 60,
        _ => scaled_turns(game, 30),
    }
}

fn count_regular_round(game: &mut Game) -> u32 {
    let opening = game
        .world
        .start_era
        .opening_turn_at_speed_percent(crate::environment::speed_percent(game));
    let state = &mut game.systems.congress;
    let clock = state.regular_clock.get_or_insert_with(|| {
        let rounds = if state.last_session > 0 {
            game.turn.saturating_sub(state.last_session)
        } else {
            game.turn.saturating_sub(opening).saturating_add(1)
        };
        RegularClock {
            counted_through: game.turn,
            rounds,
        }
    });
    clock.rounds = clock
        .rounds
        .saturating_add(game.turn.saturating_sub(clock.counted_through));
    clock.counted_through = game.turn;
    clock.rounds
}

fn select_session(game: &mut Game) {
    if game.world.era < Era::Medieval {
        return;
    }
    let regular_due = count_regular_round(game) >= scaled_thirty_turn_duration(game);
    let state = &mut game.systems.congress;
    if state
        .pending_session
        .is_some_and(|session| session.turn == game.turn)
    {
        return;
    }
    state.pending_session = None;
    let kind = if state.session.is_some() {
        SessionKind::Regular
    } else if !state.queued_emergencies.is_empty()
        || state
            .competitions
            .iter()
            .any(|c| legacy_special_due(c, game.turn))
    {
        SessionKind::Special
    } else if regular_due {
        SessionKind::Regular
    } else {
        return;
    };
    state.pending_session = Some(PendingSession {
        turn: game.turn,
        kind,
    });
}

/// Open voting at the close of the normal round. Empty agendas resolve inline.
pub fn open_voting(rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) -> bool {
    if game.phase != Phase::Decisions {
        return false;
    }
    let state = &mut game.systems.congress;
    let kind = state
        .pending_session
        .take()
        .filter(|pending| pending.turn == game.turn)
        .map(|pending| pending.kind)
        .or_else(|| {
            // Older snapshots could be taken mid-round with the ballots already open.
            if state.session.is_some() {
                Some(SessionKind::Regular)
            } else if state
                .competitions
                .iter()
                .any(|c| c.announced && legacy_special_due(c, game.turn))
            {
                Some(SessionKind::Special)
            } else {
                None
            }
        });
    match kind {
        Some(SessionKind::Regular) => {
            if state.session.is_none() {
                let agenda = regular_agenda(rules, game);
                if agenda.is_empty() {
                    return false;
                }
                let participants = majors(game);
                let state = &mut game.systems.congress;
                state.regular_clock = Some(RegularClock {
                    counted_through: game.turn,
                    rounds: 0,
                });
                state.last_session = game.turn;
                state.last_any_session = game.turn;
                state.session = Some(Session {
                    opened: game.turn,
                    participants,
                    agenda,
                });
            }
            capture_regular_targets(rules, game);
            game.phase = Phase::WorldCongress(VotingSession::Regular);
            events.push("World Congress session opened".into());
        }
        Some(SessionKind::Special) => {
            let agenda = open_special(game);
            if agenda.is_empty() {
                return false;
            }
            let state = &mut game.systems.congress;
            state.last_special_session = Some(game.turn);
            state.last_any_session = game.turn;
            game.phase = Phase::WorldCongress(VotingSession::Special { agenda });
            events.push("Special Congress session opened".into());
        }
        None => return false,
    }
    advance_voting(rules, game, events);
    true
}

fn capture_regular_targets(rules: &Ruleset, game: &mut Game) {
    let state = &game.systems.congress;
    if state.regular_opening_targets.is_none()
        && let Some(session) = &state.session
    {
        game.systems.congress.regular_opening_targets = Some(
            session
                .agenda
                .iter()
                .map(|item| collect_opening_targets(rules, game, session, item.resolution))
                .collect(),
        );
    }
}

fn collect_opening_targets(
    rules: &Ruleset,
    game: &Game,
    session: &Session,
    resolution: Resolution,
) -> OpeningTargets {
    let shared = targets(rules, game, resolution);
    if matches!(shared.first(), Some(Target::Player(_))) {
        let lists: BTreeMap<_, _> = session
            .participants
            .iter()
            .copied()
            .map(|actor| {
                let choices = shared
                    .iter()
                    .filter(|target| target_offered_to(game, actor, target))
                    .cloned()
                    .collect();
                (actor, choices)
            })
            .collect();
        if lists.values().any(|choices| choices != &shared) {
            return OpeningTargets::PerVoter(lists);
        }
    }
    OpeningTargets::Shared(shared)
}

fn next_regular_session_turn(game: &Game) -> Option<u32> {
    let opened = game.systems.congress.last_session;
    (opened != 0).then(|| opened.saturating_add(scaled_thirty_turn_duration(game)))
}

fn resolve(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let previous_slots: Vec<_> = majors(game)
        .into_iter()
        .map(|actor| {
            (
                actor,
                crate::ordinary_content::policy_slots(rules, game, actor).ok(),
            )
        })
        .collect();
    capture_regular_targets(rules, game);
    let state = &mut game.systems.congress;
    let s = state.session.take().unwrap();
    let opening_targets = state.regular_opening_targets.take().unwrap();
    // Authored and older scored agendas use the saved Regular Session clock.
    let scored_deadline = next_regular_session_turn(game)
        .map(|next| next.saturating_sub(1))
        .filter(|deadline| *deadline > game.turn);
    // Use session-close balances for every agenda item, before refunds and effects.
    let remaining_favor: BTreeMap<_, _> = game
        .players
        .iter()
        .map(|(id, player)| (id, player.diplomatic_favor))
        .collect();
    let compare_ballots = |(id, ballot): &(PlayerId, &Ballot),
                           (other_id, other): &(PlayerId, &Ballot)| {
        (i64::from(ballot.cost) * i64::from(other.favor_before.max(1)))
            .cmp(&(i64::from(other.cost) * i64::from(ballot.favor_before.max(1))))
            .then_with(|| remaining_favor[other_id].cmp(&remaining_favor[id]))
            .then_with(|| other_id.cmp(id))
    };
    let mut events = vec![];
    for (a, targets) in s.agenda.into_iter().zip(opening_targets) {
        if let Resolution::ScoredCompetition(kind) = a.resolution
            && resolve_scored_discussion(game, kind, &a.ballots, &mut events)
        {
            continue;
        }
        let mut effective_ballots = a.ballots;
        if !matches!(a.resolution, Resolution::ScoredCompetition(_)) {
            for &actor in &s.participants {
                if living_major(game, actor).is_err() {
                    continue;
                }
                let Some(target) = targets.for_voter(actor).first() else {
                    continue;
                };
                let ballot = effective_ballots.entry(actor).or_default();
                if ballot.as_ref().is_none_or(|ballot| ballot.votes == 0) {
                    *ballot = Some(Ballot {
                        side: Side::A,
                        target: target.clone(),
                        votes: 1,
                        cost: 0,
                        favor_before: remaining_favor[&actor].max(0),
                    });
                }
            }
        }
        let ballots: Vec<_> = effective_ballots
            .iter()
            .filter_map(|(&actor, ballot)| {
                ballot
                    .as_ref()
                    .filter(|ballot| ballot.votes > 0)
                    .map(|ballot| (actor, ballot))
            })
            .collect();
        if ballots.is_empty() {
            continue;
        }
        let sum = |side| {
            ballots
                .iter()
                .filter(|(_, b)| b.side == side)
                .map(|(_, b)| u64::from(b.votes))
                .sum::<u64>()
        };
        let side = match sum(Side::A).cmp(&sum(Side::B)) {
            std::cmp::Ordering::Greater => Side::A,
            std::cmp::Ordering::Less => Side::B,
            std::cmp::Ordering::Equal => {
                ballots
                    .iter()
                    .copied()
                    .max_by(compare_ballots)
                    .unwrap()
                    .1
                    .side
            }
        };
        let mut totals: BTreeMap<Target, u64> = BTreeMap::new();
        for (_, b) in &ballots {
            if b.side == side {
                *totals.entry(b.target.clone()).or_default() += u64::from(b.votes);
            }
        }
        let target = totals
            .into_iter()
            .max_by(|(t, n), (u, m)| {
                n.cmp(m).then_with(|| {
                    let target_ballot = ballots
                        .iter()
                        .copied()
                        .filter(|(_, b)| b.side == side && b.target == *t)
                        .max_by(compare_ballots)
                        .unwrap();
                    let other_ballot = ballots
                        .iter()
                        .copied()
                        .filter(|(_, b)| b.side == side && b.target == *u)
                        .max_by(compare_ballots)
                        .unwrap();
                    compare_ballots(&target_ballot, &other_ballot)
                })
            })
            .unwrap()
            .0;
        if a.resolution == Resolution::DiplomaticVictory
            && let Target::Player(id) = target
        {
            let p = game.players.get_mut(id).unwrap();
            p.diplomatic_victory_points = if side == Side::A {
                p.diplomatic_victory_points.saturating_add(2)
            } else {
                p.diplomatic_victory_points.saturating_sub(2)
            };
        }
        for (id, b) in ballots {
            let mut refund = if b.side != side {
                b.cost
            } else if b.target != target {
                b.cost / 2
            } else {
                0
            };
            if a.resolution == Resolution::DiplomaticVictory
                && side == Side::B
                && b.side == side
                && b.target == target
            {
                let percent: i32 = crate::ordinary_content::active_policy_effects(rules, game, id)
                    .filter_map(|effect| {
                        if let crate::ordinary_content::PolicyEffect::CongressRefundPercent(n) =
                            effect
                        {
                            Some(n)
                        } else {
                            None
                        }
                    })
                    .sum();
                refund = refund.saturating_add(
                    (i64::from(b.cost) * i64::from(percent.clamp(0, 100)) / 100) as i32,
                );
            }
            let player = game.players.get_mut(id).unwrap();
            player.diplomatic_favor = player.diplomatic_favor.saturating_add(refund);
            if b.side == side
                && b.target == target
                && !matches!(a.resolution, Resolution::ScoredCompetition(_))
            {
                let p = game.players.get_mut(id).unwrap();
                p.diplomatic_victory_points = p.diplomatic_victory_points.saturating_add(1);
            }
        }
        let e = Enactment {
            resolution: a.resolution,
            side,
            target,
            expires: game.turn.saturating_add(scaled_turns(game, 30)),
        };
        events.push(format!(
            "Congress enacted {:?} {:?} {:?}",
            e.resolution, e.side, e.target
        ));
        immediate_effect(rules, game, &e, &mut events);
        if let Resolution::ScoredCompetition(kind) = e.resolution {
            if side == Side::A {
                let members = effective_ballots
                    .into_iter()
                    .filter_map(|(id, ballot)| {
                        ballot
                            .filter(|ballot| ballot.votes > 0 && ballot.side == Side::A)
                            .filter(|_| game.players.get(id).is_some_and(|p| p.alive))
                            .map(|_| id)
                    })
                    .collect();
                // Late ballots can leave no scoring turns before the next regular session.
                if let Some(deadline) = scored_deadline {
                    start_scored(game, kind, deadline, members);
                } else {
                    events.push(format!(
                        "Scored competition {kind:?} skipped because no scoring turns remain"
                    ));
                }
            }
        } else if e.resolution != Resolution::DiplomaticVictory {
            if e.resolution == Resolution::TradePolicy && e.side == Side::B {
                let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
                let interrupted: Vec<_> = game
                    .trade_routes
                    .iter()
                    .filter(|(_, r)| {
                        game.cities
                            .get(r.origin)
                            .zip(game.cities.get(r.destination))
                            .is_some_and(|(a, b)| {
                                effects::trade_policy_applies(game, a.owner, b.owner)
                                    && (!stock || trade_allowed(game, a.owner, b.owner))
                                    && !trade_allowed_from_facts(
                                        std::slice::from_ref(&e),
                                        game.turn,
                                        a.owner,
                                        b.owner,
                                    )
                            })
                    })
                    .map(|(id, _)| id)
                    .collect();
                for id in interrupted {
                    crate::trade::cancel(game, id);
                }
            }
            game.systems
                .congress
                .active
                .retain(|old| old.resolution != e.resolution);
            game.systems.congress.active.push(e.clone());
        }
        game.systems.congress.history.push(e);
    }
    for (actor, slots) in previous_slots {
        crate::government::slots_changed(rules, game, actor, slots, true);
    }
    events
}
fn settle_diplomatic_favor(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let suzerain_favor = game
        .players
        .iter()
        .filter(|(id, p)| {
            p.alive
                && p.kind == PlayerKind::CityState
                && crate::diplomacy::suzerain(game, *id) == Some(actor)
        })
        .map(|(id, _)| {
            let base = 1;
            let modifier = game
                .systems
                .diplomacy
                .city_states
                .get(&id)
                .map_or(0, |state| suzerain_favor_delta(game, state.category, base));
            i64::from(base) + i64::from(modifier)
        })
        .sum::<i64>();
    // The wonder scales suzerainty after Treaty Organization sets the payout.
    let suzerain_percent = 100
        + i64::from(crate::ordinary_content::suzerain_favor_percent(
            rules, game, actor,
        ));
    let suzerain_favor = suzerain_favor * suzerain_percent / 100;
    let occupied_capitals = crate::capital::occupied_foreign_major_claims(game, actor);
    let favor = crate::ordinary_content::government_and_policy_favor(rules, game, actor)
        + crate::civilization::complete::recurring_favor(rules, game, actor)
        + suzerain_favor
        + crate::diplomacy::alliance_favor(game, actor)
        + crate::religion::pagoda_favor(rules, game, actor)
        + crate::ordinary_content::infrastructure_favor(rules, game, actor)
        + i64::from(policy_favor(rules, game, actor))
        - i64::from(pollution_favor_penalty(game, actor))
        - i64::from(crate::diplomacy::recurring_grievance_favor_penalty(
            game, actor,
        ))
        - 5 * i64::from(occupied_capitals);
    add_favor(
        game,
        actor,
        favor.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
    );
}
fn award_round_favor(rules: &Ruleset, game: &mut Game) -> bool {
    if game.systems.congress.last_favor_round == Some(game.turn) {
        return false;
    }
    game.systems.congress.last_favor_round = Some(game.turn);
    for actor in majors(game) {
        settle_diplomatic_favor(rules, game, actor);
    }
    true
}

pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    if game.phase != Phase::Decisions {
        return Vec::new();
    }
    crate::environment::sample_carbon_round(game);
    let mut events = emergency_round(rules, game);
    let new_favor_round = award_round_favor(rules, game);
    let previous_slots: Vec<_> = majors(game)
        .into_iter()
        .map(|actor| {
            (
                actor,
                crate::ordinary_content::policy_slots_at_turn(
                    rules,
                    game,
                    actor,
                    game.turn.saturating_sub(1),
                )
                .ok(),
            )
        })
        .collect();
    game.systems
        .congress
        .active
        .retain(|e| e.expires > game.turn);
    for (actor, slots) in previous_slots {
        crate::government::slots_changed(rules, game, actor, slots, true);
    }
    events.extend(scored_round(rules, game));
    select_session(game);
    if new_favor_round {
        score_nobel_peace_round(game);
    }
    score_aid_round(game);
    events
}
pub fn on_player_turn(_rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let gold = emergency_envoy_gold(game, actor);
    if let Some(player) = game.players.get_mut(actor) {
        player.add_generated_gold_saturating(gold);
    }
    vec![]
}
/// One Diplomatic Favor per three whole CO₂ above this round's average, capped at twenty.
pub fn pollution_favor_penalty(game: &Game, actor: PlayerId) -> i32 {
    (round_carbon_excess(game, actor).max(0) / 3).min(20) as i32
}

fn round_carbon_excess(game: &Game, actor: PlayerId) -> i64 {
    crate::environment::carbon_round_sample(game)
        .filter(|sample| sample.turn == game.turn)
        .and_then(|sample| {
            sample
                .changes
                .get(&actor)
                .map(|change| change.saturating_sub(sample.mean))
        })
        .unwrap_or_default()
}
pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let state = &game.systems.congress;
    if state
        .regular_clock
        .is_some_and(|clock| clock.counted_through > game.turn)
        || state.pending_session.is_some_and(|session| {
            session.turn != game.turn
                || matches!(game.phase, Phase::WorldCongress(_))
                || (session.kind == SessionKind::Special
                    && state.queued_emergencies.is_empty()
                    && !state
                        .competitions
                        .iter()
                        .any(|c| legacy_special_due(c, game.turn)))
        })
        || state
            .last_special_session
            .is_some_and(|turn| turn > game.turn)
    {
        return Err("invalid pending World Congress timing".into());
    }
    let voting = match &game.phase {
        Phase::WorldCongress(VotingSession::Regular) => {
            if state.session.is_none() {
                return Err("Regular Session voting requires an active agenda".into());
            }
            true
        }
        Phase::WorldCongress(VotingSession::Special { agenda }) => {
            if state.session.is_some()
                || agenda.is_empty()
                || !agenda.windows(2).all(|pair| pair[0] < pair[1])
                || agenda.iter().any(|&index| {
                    state.competitions.get(index).is_none_or(|c| {
                        !c.announced || c.started || c.resolved || c.opens != game.turn
                    })
                })
            {
                return Err("invalid Special Session voting agenda".into());
            }
            true
        }
        _ => false,
    };
    if voting
        && (!game
            .players
            .get(game.active_player)
            .is_some_and(is_living_major)
            || pending_decision(rules, game, game.active_player).is_none())
    {
        return Err("active Congress voter has no unanswered ballot".into());
    }
    let price = VotePrice::for_game(game);
    if let Some(s) = &game.systems.congress.session {
        if s.opened > game.turn
            || s.agenda.is_empty()
            || s.participants.iter().any(|id| {
                game.players
                    .get(*id)
                    .is_none_or(|p| p.kind != PlayerKind::Major)
            })
            || s.participants
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != s.participants.len()
        {
            return Err("invalid Congress session participants or opening turn".into());
        }
        if let Some(lists) = &state.regular_opening_targets
            && (lists.len() != s.agenda.len()
                || lists.iter().zip(&s.agenda).any(|(targets, agenda)| {
                    !targets.is_valid(rules, game, &s.participants, agenda.resolution)
                }))
        {
            return Err("invalid Congress opening targets".into());
        }
        for a in &s.agenda {
            if !a.resolution.supported() {
                return Err(
                    "Congress session contains an incompletely integrated resolution".into(),
                );
            }
            for (id, b) in &a.ballots {
                if !s.participants.contains(id) {
                    return Err("Congress ballot by nonparticipant".into());
                }
                if let Some(b) = b
                    && (if b.votes == 0 {
                        b.cost != 0
                    } else {
                        price.affordable_cost(b.votes, b.favor_before) != Some(b.cost)
                    } || !stored_target_valid(rules, game, a.resolution, &b.target))
                {
                    return Err("invalid persisted Congress ballot".into());
                }
            }
        }
    } else if state.regular_opening_targets.is_some() {
        return Err("Congress opening targets require an active regular session".into());
    }
    for e in game
        .systems
        .congress
        .active
        .iter()
        .chain(&game.systems.congress.history)
    {
        if !stored_target_valid(rules, game, e.resolution, &e.target) {
            return Err("invalid Congress enactment target".into());
        }
    }
    validate_emergency_state(game)?;
    validate_competition_state(game)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::{GameConfig, new_game};

    fn regular_session(resolution: Resolution) -> (Ruleset, Game) {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 4,
                city_states: 0,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        let participants = majors(&game);
        for (_, player) in game.players.iter_mut() {
            player.met.extend(participants.iter().copied());
        }
        game.systems.congress.session = Some(Session {
            opened: game.turn,
            participants,
            agenda: vec![Agenda {
                resolution,
                ballots: BTreeMap::new(),
            }],
        });
        (rules, game)
    }

    #[test]
    fn regular_tally_defaults_absent_null_and_zero_ballots_to_the_saved_opening_target() {
        let (rules, mut game) = regular_session(Resolution::TradePolicy);
        let mut events = vec![];
        assert!(open_voting(&rules, &mut game, &mut events));
        let [target, legacy, zero, absent] = [PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3)];
        let target_player = Target::Player(target);
        assert_eq!(
            ballot_options(&rules, &game, absent)[0].targets[0],
            target_player
        );
        let ballots = &mut game.systems.congress.session.as_mut().unwrap().agenda[0].ballots;
        ballots.insert(legacy, None);
        ballots.insert(
            zero,
            Some(Ballot {
                side: Side::B,
                target: Target::Player(zero),
                votes: 0,
                cost: 0,
                favor_before: 0,
            }),
        );
        game.players.get_mut(target).unwrap().alive = false;
        advance_voting(&rules, &mut game, &mut events);
        assert_eq!(game.active_player, absent);
        assert_eq!(
            ballot_options(&rules, &game, absent)[0].targets[0],
            target_player
        );

        let mut restored: Game =
            serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        assert!(validate_state(&rules, &restored).is_ok());
        let rng = restored.rng.clone();
        let favor = |game: &Game| {
            game.players
                .iter()
                .map(|(_, player)| player.diplomatic_favor)
                .collect::<Vec<_>>()
        };
        let original_favor = favor(&restored);
        restored.phase = Phase::Decisions;
        resolve(&rules, &mut restored);
        let enactment = &restored.systems.congress.history[0];
        assert_eq!(
            (enactment.side, &enactment.target),
            (Side::A, &target_player)
        );
        for (actor, expected) in [(target, 0), (legacy, 1), (zero, 1), (absent, 1)] {
            assert_eq!(
                restored
                    .players
                    .get(actor)
                    .unwrap()
                    .diplomatic_victory_points,
                expected
            );
        }
        assert_eq!(favor(&restored), original_favor);
        assert_eq!(restored.rng, rng);
    }

    #[test]
    fn player_target_choices_and_default_use_each_voters_opening_contacts() {
        let (rules, mut game) = regular_session(Resolution::TradePolicy);
        let isolated = PlayerId(0);
        let met = PlayerId(1);
        let unrelated = PlayerId(3);
        // This voter has met only player 1. Self is still first.
        game.players.get_mut(isolated).unwrap().met = [met].into();
        // These voters cannot target player 0, so their default is player 1.
        for actor in [met, PlayerId(2), unrelated] {
            game.players.get_mut(actor).unwrap().met.remove(&isolated);
        }
        assert!(open_voting(&rules, &mut game, &mut vec![]));
        assert_eq!(
            ballot_options(&rules, &game, isolated)[0].targets,
            [Target::Player(isolated), Target::Player(met)]
        );
        assert_eq!(
            ballot_options(&rules, &game, unrelated)[0].targets,
            [
                Target::Player(met),
                Target::Player(PlayerId(2)),
                Target::Player(unrelated)
            ]
        );
        assert!(
            validate(
                &rules,
                &game,
                isolated,
                &Command::Vote {
                    agenda: 0,
                    side: Side::A,
                    target: Target::Player(unrelated),
                    votes: 1,
                }
            )
            .is_err()
        );
        game.players
            .get_mut(unrelated)
            .unwrap()
            .met
            .insert(isolated);
        let mut restored: Game =
            serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        assert!(validate_state(&rules, &restored).is_ok());
        restored.phase = Phase::Decisions;
        resolve(&rules, &mut restored);
        assert_eq!(
            restored.systems.congress.history[0].target,
            Target::Player(met)
        );
        assert_eq!(
            restored
                .players
                .get(unrelated)
                .unwrap()
                .diplomatic_victory_points,
            1
        );
        assert_eq!(
            restored
                .players
                .get(isolated)
                .unwrap()
                .diplomatic_victory_points,
            0
        );
    }

    #[test]
    fn scored_competition_tally_enrolls_only_explicit_yes_voters() {
        let kind = ScoredKind::WorldGames;
        let (rules, mut game) = regular_session(Resolution::ScoredCompetition(kind));
        game.turn = 30;
        game.systems.congress.last_session = game.turn;
        assert!(open_voting(&rules, &mut game, &mut vec![]));

        let voter = PlayerId(0);
        game.players.get_mut(voter).unwrap().diplomatic_favor = vote_cost(4) as i32;
        let ballot = Command::Vote {
            agenda: 0,
            side: Side::A,
            target: Target::Competition(kind),
            votes: 4,
        };
        assert!(validate(&rules, &game, voter, &ballot).is_ok());
        apply(&rules, &mut game, voter, ballot);
        game.systems.congress.session.as_mut().unwrap().agenda[0]
            .ballots
            .insert(PlayerId(1), None);

        game.phase = Phase::Decisions;
        resolve(&rules, &mut game);
        let competition = &game.systems.congress.scored[0];
        assert_eq!(competition.kind, kind);
        assert_eq!(competition.members, [voter]);
    }

    fn stock_world_games() -> (Ruleset, Game) {
        let (rules, mut game) =
            regular_session(Resolution::ScoredCompetition(ScoredKind::WorldGames));
        game.world.era = Era::Atomic;
        game.turn = 100;
        for (_, player) in game.players.iter_mut() {
            player.civilization = "rome".into();
            player.diplomatic_favor = 100;
        }
        (rules, game)
    }

    fn submit_scored_ballot(
        rules: &Ruleset,
        game: &mut Game,
        actor: PlayerId,
        side: Side,
        votes: u32,
    ) {
        prepare_ballot(
            rules,
            game,
            actor,
            &Command::Vote {
                agenda: 0,
                side,
                target: Target::Competition(ScoredKind::WorldGames),
                votes,
            },
        )
        .unwrap()
        .apply(game);
    }

    #[test]
    fn stock_scored_creation_requires_two_living_majors() {
        let (rules, mut game) = stock_world_games();
        for actor in [PlayerId(1), PlayerId(2), PlayerId(3)] {
            crate::lifecycle::eliminate_player(&rules, &mut game, actor);
        }
        let rng = game.rng.clone();
        assert_eq!(draw_scored_discussion(&rules, &mut game), None);
        assert_eq!(game.rng, rng);
        assert!(game.systems.congress.scored_discussions.is_empty());
    }

    #[test]
    fn stock_scored_missing_and_zero_votes_reject_a_tie_and_refund_the_losing_side() {
        let (rules, mut game) = stock_world_games();
        let kind = ScoredKind::WorldGames;
        assert_eq!(draw_scored_discussion(&rules, &mut game), Some(kind));
        game.turn += 30;
        assert!(open_voting(&rules, &mut game, &mut vec![]));
        let mut approved = game.clone();
        for (state, yes, outcome) in [(&mut game, 4, Side::B), (&mut approved, 5, Side::A)] {
            submit_scored_ballot(&rules, state, PlayerId(0), Side::A, yes);
            submit_scored_ballot(&rules, state, PlayerId(1), Side::B, 2);
            state.systems.congress.session.as_mut().unwrap().agenda[0]
                .ballots
                .insert(
                    PlayerId(2),
                    Some(Ballot {
                        side: Side::A,
                        target: Target::Competition(kind),
                        votes: 0,
                        cost: 0,
                        favor_before: 100,
                    }),
                );
            state.phase = Phase::Decisions;
            resolve(&rules, state);
            assert_eq!(state.systems.congress.history[0].side, outcome);
            let yes_balance = if outcome == Side::A { 0 } else { 100 };
            let no_balance = if outcome == Side::A { 100 } else { 90 };
            assert_eq!(
                state.players.get(PlayerId(0)).unwrap().diplomatic_favor,
                yes_balance
            );
            assert_eq!(
                state.players.get(PlayerId(1)).unwrap().diplomatic_favor,
                no_balance
            );
            assert!(
                state
                    .players
                    .iter()
                    .all(|(_, p)| p.diplomatic_victory_points == 0)
            );
        }
        assert!(game.systems.congress.scored.is_empty());
        assert!(matches!(
            game.systems.congress.scored_discussions[&kind],
            ScoredDiscussion::Rejected { end: 100 }
        ));
        assert_eq!(approved.systems.congress.scored[0].members, [PlayerId(0)]);
        approved.turn = approved.systems.congress.scored[0].deadline;
        assert_eq!(approved.turn, 160);
        scored_round(&rules, &mut approved);
        assert!(approved.systems.congress.scored[0].resolved);
        assert_eq!(approved.systems.congress.scored[0].deadline, 159);

        for (state, ready, speed) in [(&mut game, 160, 50), (&mut approved, 219, 300)] {
            state.systems.environment.speed_percent = speed;
            state.turn = ready - 1;
            scored_round(&rules, state);
            assert_eq!(draw_scored_discussion(&rules, state), None);
            let snapshot = serde_json::to_string(state).unwrap();
            let mut restored: Game = serde_json::from_str(&snapshot).unwrap();
            restored.turn = ready;
            scored_round(&rules, &mut restored);
            assert_eq!(draw_scored_discussion(&rules, &mut restored), Some(kind));
            assert!(
                matches!(restored.systems.congress.scored_discussions[&kind], ScoredDiscussion::Pending { created, .. } if created == ready)
            );
            validate_state(&rules, &restored).unwrap();
        }
    }

    #[test]
    fn stock_scored_explicit_votes_from_defeated_and_nonmember_majors_still_count() {
        let (rules, mut game) = stock_world_games();
        let kind = ScoredKind::WorldGames;
        let [member, defeated, opposing, outsider] =
            [PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3)];
        crate::lifecycle::eliminate_player(&rules, &mut game, outsider);
        assert_eq!(draw_scored_discussion(&rules, &mut game), Some(kind));
        game.players.get_mut(outsider).unwrap().alive = true;
        assert!(open_voting(&rules, &mut game, &mut vec![]));

        let mut absent_outsider = game.clone();
        submit_scored_ballot(&rules, &mut absent_outsider, member, Side::A, 1);
        submit_scored_ballot(&rules, &mut absent_outsider, defeated, Side::A, 3);
        submit_scored_ballot(&rules, &mut absent_outsider, opposing, Side::B, 3);
        crate::lifecycle::eliminate_player(&rules, &mut absent_outsider, defeated);
        absent_outsider.phase = Phase::Decisions;
        resolve(&rules, &mut absent_outsider);
        assert_eq!(absent_outsider.systems.congress.scored[0].members, [member]);

        let mut no_positive_member = game.clone();
        submit_scored_ballot(&rules, &mut no_positive_member, defeated, Side::A, 2);
        submit_scored_ballot(&rules, &mut no_positive_member, outsider, Side::A, 3);
        crate::lifecycle::eliminate_player(&rules, &mut no_positive_member, defeated);
        no_positive_member.phase = Phase::Decisions;
        resolve(&rules, &mut no_positive_member);
        assert!(no_positive_member.systems.congress.scored.is_empty());
        assert_eq!(
            no_positive_member
                .players
                .get(defeated)
                .unwrap()
                .diplomatic_favor,
            90
        );
        assert_eq!(
            no_positive_member
                .players
                .get(outsider)
                .unwrap()
                .diplomatic_favor,
            100
        );

        submit_scored_ballot(&rules, &mut game, member, Side::A, 1);
        submit_scored_ballot(&rules, &mut game, defeated, Side::B, 2);
        submit_scored_ballot(&rules, &mut game, outsider, Side::A, 3);
        crate::lifecycle::eliminate_player(&rules, &mut game, defeated);
        game.phase = Phase::Decisions;
        resolve(&rules, &mut game);
        assert_eq!(game.systems.congress.scored[0].members, [member]);
        assert_eq!(game.players.get(defeated).unwrap().diplomatic_favor, 90);
        assert_eq!(game.players.get(outsider).unwrap().diplomatic_favor, 70);

        on_competition_project(&mut game, member, "train_athletes");
        let leaderboard = scored_competition_views(&game).next().unwrap();
        assert_eq!(leaderboard.scores[&member], 50_000);
        assert_eq!(
            leaderboard.standings.unwrap()[&member],
            CompetitionStanding::Gold
        );

        crate::lifecycle::eliminate_player(&rules, &mut game, member);
        game.players.get_mut(member).unwrap().alive = true;
        let leaderboard = scored_competition_views(&game).next().unwrap();
        assert!(leaderboard.members.is_empty());
        assert!(!leaderboard.standings.unwrap().contains_key(&member));
        assert_eq!(leaderboard.scores[&member], 50_000);
        validate_state(&rules, &game).unwrap();
        game.turn += 30;
        scored_round(&rules, &mut game);
        assert!(game.systems.congress.scored[0].resolved);
        assert_eq!(game.systems.congress.scored[0].scores[&member], 50_000);
        assert_eq!(
            game.players.get(member).unwrap().diplomatic_victory_points,
            0
        );
        validate_state(&rules, &game).unwrap();
    }

    #[test]
    fn a_legacy_agenda_with_no_opening_targets_resolves_without_a_ballot() {
        let (rules, mut game) = regular_session(Resolution::WorldReligion);
        assert!(game.world.religions.is_empty());
        assert!(open_voting(&rules, &mut game, &mut vec![]));
        assert_eq!(game.phase, Phase::Decisions);
        assert!(game.systems.congress.session.is_none());
        assert!(game.systems.congress.history.is_empty());
    }
}
