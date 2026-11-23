//! World Congress resolutions, emergencies, and scored competitions.
//! See `docs/diplomacy.md#world-congress`.
use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
mod catalog;
pub use catalog::*;
mod scoring;
pub use scoring::{CompetitionBonuses, PrizeCredits, Prizes, ScoreEvent};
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
use resolutions::{live_target_valid, regular_agenda, stored_target_valid};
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
    pending_session: Option<PendingSession>,
    queued_emergencies: Vec<PendingEmergency>,
    pub scored: Vec<ScoredCompetition>,
    pub(crate) last_favor_round: Option<u32>,
    pub(crate) favor_snapshots: BTreeMap<PlayerId, FavorSnapshot>,
    pub bonuses: BTreeMap<PlayerId, CompetitionBonuses>,
    pub prize_credits: BTreeMap<PlayerId, PrizeCredits>,
    pub emergency_results: Vec<ArmedResult>,
    pub session: Option<Session>,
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
pub fn ballot_options(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<BallotOptions> {
    let (Phase::WorldCongress(VotingSession::Regular), Some(s)) =
        (&game.phase, &game.systems.congress.session)
    else {
        return vec![];
    };
    if !s.participants.contains(&actor) {
        return vec![];
    }
    let favor = game.players.get(actor).map_or(0, |p| p.diplomatic_favor);
    let price = VotePrice::for_game(game);
    let max_votes = price.max_votes(favor);
    s.agenda
        .iter()
        .enumerate()
        .filter(|(_, a)| !a.ballots.contains_key(&actor))
        .map(|(i, a)| BallotOptions {
            agenda: i,
            resolution: a.resolution,
            targets: targets(rules, game, a.resolution),
            max_votes,
            price,
        })
        .collect()
}
pub fn pending_decision(game: &Game, actor: PlayerId) -> Option<String> {
    match &game.phase {
        Phase::WorldCongress(VotingSession::Regular) => game
            .systems
            .congress
            .session
            .as_ref()
            .is_some_and(|s| {
                s.participants.contains(&actor)
                    && s.agenda.iter().any(|a| !a.ballots.contains_key(&actor))
            })
            .then(|| "World Congress ballot: vote with explicit option/target or abstain".into()),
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
            | Command::Abstain { .. }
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
    ballot: Option<Ballot>,
}

pub(crate) fn prepare_ballot(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<BallotPlan, String> {
    let player = living_major(game, actor)?;
    if game.phase != Phase::WorldCongress(VotingSession::Regular) {
        return Err("Regular Session voting is closed".into());
    }
    let agenda = match cmd {
        Command::Vote { agenda, .. } | Command::Abstain { agenda } => *agenda,
        Command::Emergency(_) => unreachable!("only ordinary ballots are prepared"),
    };
    let resolution = game
        .systems
        .congress
        .session
        .as_ref()
        .filter(|s| s.participants.contains(&actor))
        .and_then(|s| s.agenda.get(agenda))
        .filter(|a| !a.ballots.contains_key(&actor))
        .map(|a| a.resolution)
        .ok_or("no unanswered ballot")?;
    if !resolution.supported() {
        return Err("Congress resolution integration is incomplete".into());
    }
    let ballot = if let Command::Vote {
        side,
        target,
        votes,
        ..
    } = cmd
    {
        let favor_before = player.diplomatic_favor.max(0);
        let cost = VotePrice::for_game(game)
            .affordable_cost(*votes, favor_before)
            .filter(|_| live_target_valid(rules, game, resolution, target))
            .ok_or("invalid target or unaffordable vote count")?;
        Some(Ballot {
            side: *side,
            target: target.clone(),
            votes: *votes,
            cost,
            favor_before,
        })
    } else {
        None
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
        if let Some(ballot) = &self.ballot {
            game.players.get_mut(self.actor).unwrap().diplomatic_favor -= ballot.cost;
        }
        game.systems.congress.session.as_mut().unwrap().agenda[self.agenda]
            .ballots
            .insert(self.actor, self.ballot);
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
        .find(|&actor| pending_decision(game, actor).is_some())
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

fn regular_session_interval(game: &Game) -> u32 {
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
    let regular_due = count_regular_round(game) >= regular_session_interval(game);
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

fn next_regular_session_turn(game: &Game) -> Option<u32> {
    let opened = game.systems.congress.last_session;
    (opened != 0).then(|| opened.saturating_add(regular_session_interval(game)))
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
    let s = game.systems.congress.session.take().unwrap();
    // A scored competition needs the next session date from a real opening.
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
    for a in s.agenda {
        let ballots: Vec<_> = a
            .ballots
            .iter()
            .filter_map(|(p, b)| b.as_ref().map(|b| (*p, b)))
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
                let members = a
                    .ballots
                    .iter()
                    .filter_map(|(id, ballot)| {
                        ballot
                            .as_ref()
                            .filter(|ballot| ballot.side == Side::A)
                            .filter(|_| game.players.get(*id).is_some_and(|p| p.alive))
                            .map(|_| *id)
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
                let interrupted: Vec<_> = game
                    .trade_routes
                    .iter()
                    .filter(|(_, r)| {
                        game.cities
                            .get(r.origin)
                            .zip(game.cities.get(r.destination))
                            .is_some_and(|(a, b)| {
                                a.owner != b.owner
                                    && (e.target == Target::Player(a.owner)
                                        || e.target == Target::Player(b.owner))
                            })
                    })
                    .map(|(id, _)| id)
                    .collect();
                for id in interrupted {
                    // Use the simulator's usual interruption rules to return the Trader.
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
        crate::government::slots_changed(rules, game, actor, slots);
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
        crate::government::slots_changed(rules, game, actor, slots);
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
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let mut out = vec![];
    for o in ballot_options(rules, game, actor) {
        out.push(Command::Abstain { agenda: o.agenda });
        for side in [Side::A, Side::B] {
            for target in &o.targets {
                for votes in [1, 2, 3, o.max_votes]
                    .into_iter()
                    .collect::<std::collections::BTreeSet<_>>()
                {
                    if votes <= o.max_votes {
                        out.push(Command::Vote {
                            agenda: o.agenda,
                            side,
                            target: target.clone(),
                            votes,
                        });
                    }
                }
            }
        }
    }
    out.extend(
        legal_emergency(game, actor)
            .into_iter()
            .map(Command::Emergency),
    );
    out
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
            || pending_decision(game, game.active_player).is_none())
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
                    && (price.affordable_cost(b.votes, b.favor_before) != Some(b.cost)
                        || !stored_target_valid(rules, game, a.resolution, &b.target))
                {
                    return Err("invalid persisted Congress ballot".into());
                }
            }
        }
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
