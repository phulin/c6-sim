//! Ordinary emergency lifecycle; public-profile approximations are documented.
use super::*;
use std::collections::BTreeSet;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmergencyKind {
    Aid {
        victim: PlayerId,
    },
    MilitaryAid {
        victim: PlayerId,
        aggressor: PlayerId,
    },
    Military {
        victim: PlayerId,
        aggressor: PlayerId,
        city: CityId,
    },
    CityState {
        victim: PlayerId,
        aggressor: PlayerId,
        city: CityId,
    },
    Betrayal {
        victim: PlayerId,
        aggressor: PlayerId,
        city: CityId,
    },
    Nuclear {
        victim: PlayerId,
        aggressor: PlayerId,
        city: CityId,
    },
    Religious {
        victim: PlayerId,
        aggressor: PlayerId,
        city: CityId,
        religion: ReligionId,
    },
}
impl EmergencyKind {
    pub fn supported(&self) -> bool {
        true
    }

    pub fn victim(&self) -> PlayerId {
        match *self {
            Self::Aid { victim }
            | Self::MilitaryAid { victim, .. }
            | Self::Military { victim, .. }
            | Self::CityState { victim, .. }
            | Self::Betrayal { victim, .. }
            | Self::Nuclear { victim, .. }
            | Self::Religious { victim, .. } => victim,
        }
    }
    pub fn aggressor(&self) -> Option<PlayerId> {
        match *self {
            Self::Aid { .. } => None,
            Self::MilitaryAid { aggressor, .. }
            | Self::Military { aggressor, .. }
            | Self::CityState { aggressor, .. }
            | Self::Betrayal { aggressor, .. }
            | Self::Nuclear { aggressor, .. }
            | Self::Religious { aggressor, .. } => Some(aggressor),
        }
    }
    pub fn city(&self) -> Option<CityId> {
        match *self {
            Self::Aid { .. } | Self::MilitaryAid { .. } => None,
            Self::Military { city, .. }
            | Self::CityState { city, .. }
            | Self::Betrayal { city, .. }
            | Self::Nuclear { city, .. }
            | Self::Religious { city, .. } => Some(city),
        }
    }
    pub fn aid(&self) -> bool {
        matches!(self, Self::Aid { .. } | Self::MilitaryAid { .. })
    }
    pub fn armed(&self) -> Option<ArmedKind> {
        match self {
            Self::Military { .. } => Some(ArmedKind::Military),
            Self::CityState { .. } => Some(ArmedKind::CityState),
            Self::Betrayal { .. } => Some(ArmedKind::Betrayal),
            Self::Nuclear { .. } => Some(ArmedKind::Nuclear),
            _ => None,
        }
    }
    fn turns(&self) -> u32 {
        self.armed().map_or(30, ArmedKind::standard_turns)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Opportunity {
    pub kind: EmergencyKind,
    pub expires: u32,
    pub proposed: bool,
    /// Sponsors recorded at the event. Religious third parties qualify through participation.
    #[serde(default)]
    pub eligible_proposers: Vec<PlayerId>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EmergencyBallot {
    pub approve: bool,
    pub votes: u32,
    pub cost: i32,
    pub favor_before: i32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct PendingEmergency {
    kind: EmergencyKind,
    invited: Vec<PlayerId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Competition {
    pub kind: EmergencyKind,
    pub invited: Vec<PlayerId>,
    pub responses: BTreeMap<PlayerId, bool>,
    pub scores: BTreeMap<PlayerId, i64>,
    pub deadline: u32,
    pub started: bool,
    pub resolved: bool,
    #[serde(default)]
    pub ballots: BTreeMap<PlayerId, EmergencyBallot>,
    #[serde(default)]
    pub opens: u32,
    #[serde(default)]
    pub announced: bool,
    #[serde(default)]
    pub last_scored_turn: u32,
    #[serde(default)]
    pub away_turns: u32,
    #[serde(default)]
    pub previous_open_borders: BTreeMap<u64, bool>,
}
impl Competition {
    fn aid_open(&self, turn: u32) -> bool {
        self.kind.aid() && self.started && !self.resolved && turn < self.deadline
    }

    pub(super) fn aid_contribution_open(&self, game: &Game, actor: PlayerId) -> bool {
        self.aid_open(game.turn)
            && self.aid_member(actor)
            && game.players.get(actor).is_some_and(is_living_major)
    }

    fn aid_member(&self, actor: PlayerId) -> bool {
        actor != self.kind.victim() && self.responses.get(&actor) == Some(&true)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmergencyCommand {
    Propose {
        opportunity: usize,
    },
    Respond {
        competition: usize,
        join: bool,
    },
    Vote {
        competition: usize,
        approve: bool,
        votes: u32,
    },
    SendAid {
        competition: usize,
        gold: i32,
    },
}
fn opportunity(game: &mut Game, kind: EmergencyKind, eligible: Vec<PlayerId>, expires: u32) {
    if eligible.is_empty()
        || game
            .systems
            .congress
            .opportunities
            .iter()
            .any(|o| !o.proposed && o.kind == kind)
    {
        return;
    }
    game.systems.congress.opportunities.push(Opportunity {
        kind,
        expires,
        proposed: false,
        eligible_proposers: eligible,
    });
}
pub fn disaster(game: &mut Game, victim: PlayerId) {
    if majors(game).contains(&victim) {
        let expires = game.turn.saturating_add(scaled_turns(game, 10));
        opportunity(game, EmergencyKind::Aid { victim }, vec![victim], expires);
    }
}
pub fn city_captured(
    _rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    victim: PlayerId,
    aggressor: PlayerId,
) {
    if victim == aggressor || living_major(game, aggressor).is_err() {
        return;
    }
    match game.players.get(victim).map(|player| player.kind) {
        Some(PlayerKind::CityState) => {
            let eligible = game
                .players
                .iter()
                .filter(|(id, player)| {
                    *id != aggressor
                        && is_living_major(player)
                        && player.envoys.get(&victim).copied().unwrap_or(0) > 0
                })
                .map(|(id, _)| id)
                .collect();
            opportunity(
                game,
                EmergencyKind::CityState {
                    victim,
                    aggressor,
                    city,
                },
                eligible,
                u32::MAX,
            );
        }
        Some(PlayerKind::Major) => {
            // Stock Gathering Storm always checks a victory with missing progress.
            // Its NaN progress ratio allows the captor to pass the standings check.
            opportunity(
                game,
                EmergencyKind::Military {
                    victim,
                    aggressor,
                    city,
                },
                vec![victim],
                u32::MAX,
            );
        }
        _ => {}
    }
    record_emergency_contribution(game, aggressor, victim, 10);
}
pub fn holy_city_converted(
    game: &mut Game,
    city: CityId,
    victim: PlayerId,
    aggressor: PlayerId,
    religion: ReligionId,
) {
    if victim != aggressor
        && game
            .world
            .religions
            .iter()
            .any(|(id, r)| id != religion && r.founder == victim && r.holy_city == Some(city))
    {
        opportunity(
            game,
            EmergencyKind::Religious {
                victim,
                aggressor,
                city,
                religion,
            },
            vec![victim],
            u32::MAX,
        );
    }
}
pub fn nuclear_used(
    game: &mut Game,
    aggressor: PlayerId,
    cities_hit: &[CityId],
    affected: &BTreeSet<PlayerId>,
) {
    let city_owners: BTreeSet<_> = cities_hit
        .iter()
        .filter_map(|&city| game.cities.get(city).map(|c| c.owner))
        .filter(|&owner| owner != aggressor)
        .collect();
    if city_owners.is_empty() {
        return;
    }
    let Some(city) = game.players.get(aggressor).and_then(|p| p.capital) else {
        return;
    };
    // Living majors affected by the blast or with contact may sponsor. Prefer
    // a major whose city center was hit as the representative victim.
    let eligible: Vec<_> = majors(game)
        .into_iter()
        .filter(|id| {
            *id != aggressor
                && (affected.contains(id)
                    || game
                        .players
                        .get(*id)
                        .is_some_and(|p| p.met.contains(&aggressor)))
        })
        .collect();
    let victim = city_owners
        .iter()
        .find(|id| eligible.contains(id))
        .copied()
        .or_else(|| eligible.first().copied());
    if let Some(victim) = victim {
        opportunity(
            game,
            EmergencyKind::Nuclear {
                victim,
                aggressor,
                city,
            },
            eligible,
            u32::MAX,
        );
    }
}
pub fn war_declared(
    game: &mut Game,
    victim: PlayerId,
    aggressor: PlayerId,
    previous_alliance_level: u32,
) {
    if victim != aggressor
        && majors(game).contains(&victim)
        && majors(game).contains(&aggressor)
        && previous_alliance_level >= 2
        && let Some(city) = game.players.get(aggressor).and_then(|p| p.capital)
    {
        opportunity(
            game,
            EmergencyKind::Betrayal {
                victim,
                aggressor,
                city,
            },
            vec![victim],
            u32::MAX,
        );
    }
    if crate::diplomacy::grievances(game, victim, aggressor) >= 200 {
        let expires = game.turn.saturating_add(scaled_turns(game, 10));
        opportunity(
            game,
            EmergencyKind::MilitaryAid { victim, aggressor },
            vec![victim],
            expires,
        );
    }
}
fn reason_valid(game: &Game, kind: &EmergencyKind) -> bool {
    match *kind {
        EmergencyKind::Aid { .. } => true,
        EmergencyKind::MilitaryAid { victim, aggressor } => {
            crate::systems::is_at_war(game, victim, aggressor)
        }
        EmergencyKind::Religious { city, religion, .. } => game
            .cities
            .get(city)
            .is_some_and(|c| crate::religion::majority(c) == Some(religion)),
        _ => kind
            .city()
            .zip(kind.aggressor())
            .is_some_and(|(city, target)| game.cities.get(city).is_some_and(|c| c.owner == target)),
    }
}
fn eligible(game: &Game, actor: PlayerId, kind: &EmergencyKind) -> bool {
    let Some(player) = game.players.get(actor).filter(|p| is_living_major(p)) else {
        return false;
    };
    if actor == kind.victim() && kind.aid() {
        return false;
    }
    if let Some(target) = kind.aggressor() {
        if actor == target {
            return false;
        }
        if !matches!(kind, EmergencyKind::Betrayal { .. })
            && game
                .diplomacy
                .relation(actor, target)
                .is_some_and(|r| r.friendship || r.alliance)
        {
            return false;
        }
    }
    match *kind {
        EmergencyKind::CityState { victim, .. } => {
            player.met.contains(&victim)
                && (player.envoys.get(&victim).copied().unwrap_or(0) > 0
                    || game
                        .systems
                        .congress
                        .opportunities
                        .iter()
                        .any(|o| o.kind == *kind && o.eligible_proposers.contains(&actor)))
        }
        EmergencyKind::Religious { city, religion, .. } => {
            (actor == kind.victim() || player.met.contains(&kind.victim()))
                && player.religion.is_some_and(|faith| {
                    faith != religion
                        && game
                            .world
                            .religions
                            .get(faith)
                            .is_some_and(|r| r.founder == actor)
                })
                && game.cities.get(city).is_some()
        }
        EmergencyKind::Nuclear { aggressor, .. } | EmergencyKind::Betrayal { aggressor, .. } => {
            actor == kind.victim() || player.met.contains(&aggressor)
        }
        _ => actor == kind.victim() || player.met.contains(&kind.victim()),
    }
}
pub(super) fn emergency_pending(game: &Game, actor: PlayerId, agenda: &[usize]) -> Option<String> {
    agenda
        .iter()
        .any(|&index| {
            let c = &game.systems.congress.competitions[index];
            c.invited.contains(&actor) && !c.responses.contains_key(&actor)
        })
        .then(|| "Congress emergency ballot: explicitly approve/join or reject".into())
}
const PROPOSAL_COST: i32 = 30;

pub(crate) struct EmergencyPlan {
    actor: PlayerId,
    action: EmergencyAction,
}

enum EmergencyAction {
    Propose {
        opportunity: usize,
        request: PendingEmergency,
    },
    Ballot {
        competition: usize,
        ballot: EmergencyBallot,
    },
    SendAid {
        competition: usize,
        recipient: PlayerId,
        gold: i32,
        score: i64,
    },
}

pub(crate) fn prepare_emergency(
    game: &Game,
    actor: PlayerId,
    cmd: &EmergencyCommand,
) -> Result<EmergencyPlan, String> {
    living_major(game, actor)?;
    let action = prepare_emergency_action(game, actor, cmd)?;
    Ok(EmergencyPlan { actor, action })
}

pub(super) fn validate_emergency(
    game: &Game,
    actor: PlayerId,
    cmd: &EmergencyCommand,
) -> Result<(), String> {
    if let EmergencyCommand::Propose { opportunity } = *cmd {
        return proposal_kind(game, actor, opportunity).map(|_| ());
    }
    prepare_emergency_action(game, actor, cmd).map(|_| ())
}

fn proposal_kind(
    game: &Game,
    actor: PlayerId,
    opportunity: usize,
) -> Result<&EmergencyKind, String> {
    let player = living_major(game, actor)?;
    if game.phase != Phase::Decisions {
        return Err("emergency requests are available during normal play".into());
    }
    let state = &game.systems.congress;
    let last_special = state
        .last_special_session
        .or_else(|| {
            state
                .competitions
                .iter()
                .filter(|c| c.announced)
                .map(|c| c.opens)
                .max()
        })
        .map_or(-1, i64::from);
    let turn = i64::from(game.turn);
    if game.world.era < Era::Medieval || (turn != last_special && turn - last_special <= 15) {
        return Err("Special Session request is outside the eligible era or turn".into());
    }
    let o = state
        .opportunities
        .get(opportunity)
        .ok_or("unknown emergency opportunity")?;
    if !o.kind.supported() {
        return Err("emergency effect integration is incomplete".into());
    }
    let sponsor = if matches!(o.kind, EmergencyKind::Religious { .. }) {
        actor == o.kind.victim() || eligible(game, actor, &o.kind)
    } else {
        (o.eligible_proposers.contains(&actor)
            || (o.eligible_proposers.is_empty() && o.kind.victim() == actor))
            && (o.kind.aid() || eligible(game, actor, &o.kind))
    };
    if o.proposed
        || o.expires < game.turn
        || !sponsor
        || !reason_valid(game, &o.kind)
        || player.diplomatic_favor < PROPOSAL_COST
    {
        return Err("emergency unavailable or sponsor ineligible".into());
    }
    Ok(&o.kind)
}

fn prepare_emergency_action(
    game: &Game,
    actor: PlayerId,
    cmd: &EmergencyCommand,
) -> Result<EmergencyAction, String> {
    let state = &game.systems.congress;
    Ok(match *cmd {
        EmergencyCommand::Propose { opportunity } => {
            let kind = proposal_kind(game, actor, opportunity)?.clone();
            let invited = majors(game)
                .into_iter()
                .filter(|&actor| eligible(game, actor, &kind))
                .collect();
            EmergencyAction::Propose {
                opportunity,
                request: PendingEmergency { kind, invited },
            }
        }
        EmergencyCommand::Respond { competition, join } => {
            prepare_emergency_ballot(game, actor, competition, join, 1)?
        }
        EmergencyCommand::Vote {
            competition,
            approve,
            votes,
        } => prepare_emergency_ballot(game, actor, competition, approve, votes)?,
        EmergencyCommand::SendAid { competition, gold } => {
            if game.phase != Phase::Decisions {
                return Err("aid contributions are available during normal play".into());
            }
            let c = state
                .competitions
                .get(competition)
                .ok_or("unknown emergency")?;
            let recipient = c.kind.victim();
            let unavailable = "aid unavailable or unaffordable";
            if !c.aid_contribution_open(game, actor)
                || gold <= 0
                || game.players.get(actor).is_none_or(|p| p.gold < gold)
                || game
                    .players
                    .get(recipient)
                    .is_none_or(|p| p.gold.checked_add(gold).is_none())
            {
                return Err(unavailable.into());
            }
            let score = c
                .scores
                .get(&actor)
                .copied()
                .unwrap_or_default()
                .checked_add(i64::from(gold) * 10)
                .ok_or(unavailable)?;
            EmergencyAction::SendAid {
                competition,
                recipient,
                gold,
                score,
            }
        }
    })
}

fn prepare_emergency_ballot(
    game: &Game,
    actor: PlayerId,
    competition: usize,
    approve: bool,
    votes: u32,
) -> Result<EmergencyAction, String> {
    if !matches!(
        &game.phase,
        Phase::WorldCongress(VotingSession::Special { agenda }) if agenda.contains(&competition)
    ) {
        return Err("Special Session voting is closed for this emergency".into());
    }
    let c = game
        .systems
        .congress
        .competitions
        .get(competition)
        .ok_or("unknown emergency")?;
    let player = game
        .players
        .get(actor)
        .filter(|p| is_living_major(p))
        .ok_or("invitation unavailable")?;
    if c.resolved
        || c.started
        || c.opens > game.turn
        || !c.invited.contains(&actor)
        || c.responses.contains_key(&actor)
    {
        return Err("invitation unavailable".into());
    }
    let favor_before = player.diplomatic_favor.max(0);
    let cost = VotePrice::for_game(game)
        .affordable_cost(votes, favor_before)
        .ok_or("invalid or unaffordable emergency votes")?;
    Ok(EmergencyAction::Ballot {
        competition,
        ballot: EmergencyBallot {
            approve,
            votes,
            cost,
            favor_before,
        },
    })
}

impl EmergencyPlan {
    pub(crate) fn apply(self, game: &mut Game) -> Vec<String> {
        let actor = self.actor;
        let state = &mut game.systems.congress;
        match self.action {
            EmergencyAction::Propose {
                opportunity,
                request,
            } => {
                game.players.get_mut(actor).unwrap().diplomatic_favor -= PROPOSAL_COST;
                state.opportunities[opportunity].proposed = true;
                state.queued_emergencies.push(request);
            }
            EmergencyAction::Ballot {
                competition,
                ballot,
            } => {
                game.players.get_mut(actor).unwrap().diplomatic_favor -= ballot.cost;
                let c = &mut state.competitions[competition];
                c.responses.insert(actor, ballot.approve);
                c.ballots.insert(actor, ballot);
            }
            EmergencyAction::SendAid {
                competition,
                recipient,
                gold,
                score,
            } => {
                state.competitions[competition].scores.insert(actor, score);
                game.players.get_mut(actor).unwrap().gold -= gold;
                game.players.get_mut(recipient).unwrap().gold += gold;
            }
        }
        vec!["Congress emergency decision recorded".into()]
    }
}
pub fn record_emergency_contribution(
    game: &mut Game,
    actor: PlayerId,
    target: PlayerId,
    points: i32,
) {
    if points <= 0 || game.players.get(actor).is_none_or(|p| !p.alive) {
        return;
    }
    for c in &mut game.systems.congress.competitions {
        if c.started
            && !c.resolved
            && c.deadline > game.turn
            && c.kind.aggressor() == Some(target)
            && !c.kind.aid()
            && c.responses.get(&actor) == Some(&true)
        {
            let s = c.scores.entry(actor).or_default();
            *s = s.saturating_add(i64::from(points) * 1000);
        }
    }
}
pub fn send_aid_project_allowed(game: &Game, actor: PlayerId) -> bool {
    game.systems
        .congress
        .competitions
        .iter()
        .any(|c| c.aid_contribution_open(game, actor))
}
pub fn send_aid_project_completed(game: &mut Game, actor: PlayerId) {
    if game.players.get(actor).is_none_or(|p| !is_living_major(p)) {
        return;
    }
    for c in &mut game.systems.congress.competitions {
        if c.aid_open(game.turn) && c.aid_member(actor) {
            let score = c.scores.entry(actor).or_default();
            *score = score.saturating_add(200_000);
            if let Some(p) = game.players.get_mut(c.kind.victim()) {
                p.add_generated_gold_saturating(20_000);
            }
        }
    }
}

pub(super) fn legacy_special_due(c: &Competition, turn: u32) -> bool {
    !c.started && !c.resolved && c.opens <= turn
}

pub(super) fn open_special(game: &mut Game) -> Vec<usize> {
    let mut agenda = Vec::new();
    let mut distinct = Vec::new();
    for (index, c) in game.systems.congress.competitions.iter_mut().enumerate() {
        if legacy_special_due(c, game.turn) {
            c.announced = true;
            c.opens = game.turn;
            agenda.push(index);
            distinct.push(c.kind.clone());
        }
    }
    let queued = std::mem::take(&mut game.systems.congress.queued_emergencies);
    for PendingEmergency { kind, invited } in queued {
        if distinct.contains(&kind) {
            continue;
        }
        distinct.push(kind.clone());
        agenda.push(game.systems.congress.competitions.len());
        game.systems.congress.competitions.push(Competition {
            kind,
            invited,
            responses: BTreeMap::new(),
            scores: BTreeMap::new(),
            deadline: 0,
            started: false,
            resolved: false,
            ballots: BTreeMap::new(),
            opens: game.turn,
            announced: true,
            last_scored_turn: game.turn,
            away_turns: 0,
            previous_open_borders: BTreeMap::new(),
        });
    }
    agenda
}

pub(super) fn resolve_special(game: &mut Game, agenda: Vec<usize>, events: &mut Vec<String>) {
    for i in agenda {
        let c = &game.systems.congress.competitions[i];
        let sum = |approve| {
            c.responses
                .iter()
                .filter(|(id, b)| **b == approve && game.players.get(**id).is_some_and(|p| p.alive))
                .map(|(id, _)| u64::from(c.ballots.get(id).map_or(1, |b| b.votes)))
                .sum::<u64>()
        };
        let (yes, no) = (sum(true), sum(false));
        let best = c
            .ballots
            .iter()
            .filter(|(id, _)| game.players.get(**id).is_some_and(|p| p.alive))
            .max_by(|(a, b), (d, e)| {
                (i64::from(b.cost) * i64::from(e.favor_before.max(1)))
                    .cmp(&(i64::from(e.cost) * i64::from(b.favor_before.max(1))))
                    .then_with(|| d.cmp(a))
            });
        let passed = yes > no || (yes == no && best.is_some_and(|(_, b)| b.cost > 0 && b.approve));
        let refunds: Vec<_> = c
            .ballots
            .iter()
            .filter(|(_, b)| b.approve != passed)
            .map(|(id, b)| (*id, b.cost))
            .collect();
        for (id, cost) in refunds {
            if let Some(p) = game.players.get_mut(id) {
                p.diplomatic_favor = p.diplomatic_favor.saturating_add(cost);
            }
        }
        if !passed {
            game.systems.congress.competitions[i].resolved = true;
            events.push("Emergency proposal rejected".into());
            continue;
        }
        let previous_movement = emergency_movement_grants(game);
        let kind = &game.systems.congress.competitions[i].kind;
        let duration = if kind.aid() {
            regular_session_interval(game).saturating_add(1)
        } else {
            scaled_turns(game, kind.turns())
        };
        let c = &mut game.systems.congress.competitions[i];
        c.started = true;
        c.deadline = game.turn.saturating_add(duration);
        c.last_scored_turn = game.turn;
        for (&id, &join) in &c.responses {
            if game.players.get(id).is_some_and(|p| {
                if c.kind.aid() {
                    c.aid_member(id) && is_living_major(p)
                } else {
                    join && p.alive
                }
            }) {
                c.scores.entry(id).or_default();
            }
        }
        start_emergency_diplomacy(game, i);
        reconcile_emergency_movement_grants(game, previous_movement);
        events.push("Emergency started".into());
    }
}

pub(super) fn emergency_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = vec![];
    for i in 0..game.systems.congress.competitions.len() {
        let c = &game.systems.congress.competitions[i];
        if c.resolved || !c.started {
            continue;
        }
        if !game.systems.congress.competitions[i].kind.aid() {
            score_emergency_round(game, i);
        }
        let c = &game.systems.congress.competitions[i];
        let success = match &c.kind {
            EmergencyKind::Military { victim, city, .. }
            | EmergencyKind::CityState { victim, city, .. } => game
                .cities
                .get(*city)
                .is_some_and(|city| city.owner == *victim),
            EmergencyKind::Betrayal {
                aggressor, city, ..
            }
            | EmergencyKind::Nuclear {
                aggressor, city, ..
            } => game.cities.get(*city).is_some_and(|city| {
                city.owner != *aggressor && c.responses.get(&city.owner) == Some(&true)
            }),
            EmergencyKind::Religious { .. } => c.away_turns >= scaled_turns(game, 16),
            _ => false,
        };
        let success = success
            && c.kind
                .city()
                .is_none_or(|city| !game.systems.pending_captures.contains_key(&city));
        if !success && game.turn < c.deadline {
            continue;
        }
        finish_emergency(rules, game, i, success, &mut events);
    }
    events
}
fn start_emergency_diplomacy(game: &mut Game, index: usize) {
    let c = &game.systems.congress.competitions[index];
    if c.kind.aid() {
        return;
    }
    let members: Vec<_> = c
        .responses
        .iter()
        .filter(|(id, join)| **join && game.players.get(**id).is_some_and(|p| p.alive))
        .map(|(id, _)| *id)
        .collect();
    let target = c.kind.aggressor();
    let religious = matches!(c.kind, EmergencyKind::Religious { .. });
    let mut borders = BTreeMap::new();
    for &actor in &members {
        if !religious && let Some(target) = target {
            crate::diplomacy::enact_emergency_war(game, actor, target);
        }
        for &other in &members {
            if actor < other {
                let key = Diplomacy::key(actor, other);
                let baseline = game
                    .systems
                    .congress
                    .competitions
                    .iter()
                    .filter(|c| c.started && !c.resolved)
                    .find_map(|c| c.previous_open_borders.get(&key).copied());
                let relation = game.diplomacy.relation_mut(actor, other);
                borders.insert(key, baseline.unwrap_or(relation.open_borders));
                relation.at_war = false;
                relation.open_borders = true;
            }
        }
    }
    game.systems.congress.competitions[index].previous_open_borders = borders;
    if !religious && let Some(target) = target {
        let routes: Vec<_> = game
            .trade_routes
            .iter()
            .filter(|(_, route)| {
                game.cities
                    .get(route.origin)
                    .zip(game.cities.get(route.destination))
                    .is_some_and(|(a, b)| {
                        (a.owner == target && members.contains(&b.owner))
                            || (b.owner == target && members.contains(&a.owner))
                    })
            })
            .map(|(id, _)| id)
            .collect();
        for route in routes {
            crate::trade::cancel(game, route);
        }
    }
}
pub(super) fn score_aid_round(game: &mut Game) {
    for index in 0..game.systems.congress.competitions.len() {
        let c = &game.systems.congress.competitions[index];
        if !c.aid_open(game.turn) || c.last_scored_turn >= game.turn {
            continue;
        }
        let target = c.kind.victim();
        let target_alive = game.players.get(target).is_some_and(is_living_major);
        let military = matches!(c.kind, EmergencyKind::MilitaryAid { .. });
        let scores: Vec<_> = c
            .responses
            .keys()
            .copied()
            .filter(|&actor| c.aid_contribution_open(game, actor))
            .map(|actor| {
                let war_points = if target_alive && crate::systems::is_at_war(game, actor, target) {
                    if military { -200 } else { -30 }
                } else {
                    0
                };
                let carbon_points = if military {
                    0
                } else {
                    let excess = round_carbon_excess(game, actor).max(0);
                    // Apply the stock thousandths coefficient in f32 before truncating to points.
                    (excess as f32 * (-400.0_f32 * 0.001_f32)) as i64
                };
                let points = carbon_points.saturating_add(war_points);
                (actor, points.saturating_mul(1000))
            })
            .collect();
        let c = &mut game.systems.congress.competitions[index];
        c.last_scored_turn = game.turn;
        for (actor, score) in scores {
            let entry = c.scores.entry(actor).or_default();
            *entry = entry.saturating_add(score);
        }
    }
}

fn score_emergency_round(game: &mut Game, index: usize) {
    let c = &game.systems.congress.competitions[index];
    if c.last_scored_turn >= game.turn {
        return;
    }
    let kind = c.kind.clone();
    let mut scores = vec![];
    for (&actor, &joined) in &c.responses {
        if !joined || game.players.get(actor).is_none_or(|p| !p.alive) {
            continue;
        }
        let territory = kind
            .city()
            .and_then(|city| game.cities.get(city))
            .map(|city| &city.territory);
        let n = game
            .units
            .iter()
            .filter(|(_, unit)| {
                unit.owner == actor
                    && if matches!(kind, EmergencyKind::Religious { .. }) {
                        unit.religion.is_some()
                            && territory.is_some_and(|plots| plots.contains(&unit.plot))
                    } else {
                        game.board
                            .get(unit.plot)
                            .is_some_and(|plot| plot.owner == kind.aggressor())
                    }
            })
            .count();
        let score = i64::try_from(n)
            .unwrap_or(i64::MAX / 1000)
            .saturating_mul(1000);
        scores.push((actor, score));
    }
    let away = match kind {
        EmergencyKind::Religious { city, religion, .. } => game
            .cities
            .get(city)
            .is_some_and(|city| crate::religion::majority(city) != Some(religion)),
        _ => false,
    };
    let c = &mut game.systems.congress.competitions[index];
    c.last_scored_turn = game.turn;
    if matches!(c.kind, EmergencyKind::Religious { .. }) {
        c.away_turns = if away {
            c.away_turns.saturating_add(1)
        } else {
            0
        };
    }
    for (actor, score) in scores {
        let entry = c.scores.entry(actor).or_default();
        *entry = entry.saturating_add(score);
    }
}
fn finish_emergency(
    rules: &Ruleset,
    game: &mut Game,
    index: usize,
    success: bool,
    events: &mut Vec<String>,
) {
    let previous_movement = emergency_movement_grants(game);
    let c = &mut game.systems.congress.competitions[index];
    c.resolved = true;
    let kind = c.kind.clone();
    let scores = c.scores.clone();
    let members: BTreeSet<_> = c
        .responses
        .iter()
        .filter(|(_, join)| **join)
        .map(|(id, _)| *id)
        .collect();
    let contributors: BTreeSet<_> = scores
        .iter()
        .filter(|(id, score)| **score > 0 && game.players.get(**id).is_some_and(|p| p.alive))
        .map(|(id, _)| *id)
        .collect();
    let previous = c.previous_open_borders.clone();
    if kind.aid() {
        for (actor, medals) in scoring::medals(&scores) {
            if medals.gold
                && let Some(p) = game.players.get_mut(actor)
            {
                p.diplomatic_victory_points = p.diplomatic_victory_points.saturating_add(2);
            }
            award_completion_favor(
                rules,
                game,
                actor,
                if medals.silver {
                    100
                } else if medals.bronze {
                    50
                } else {
                    0
                },
            );
        }
    } else {
        if success {
            for &actor in &contributors {
                award_completion_favor(rules, game, actor, 100);
                if matches!(kind, EmergencyKind::Religious { .. }) {
                    crate::culture::create_relic(game, actor, None);
                }
            }
        } else if let Some(target) = kind
            .aggressor()
            .filter(|id| game.players.get(*id).is_some_and(|p| p.alive))
        {
            award_completion_favor(rules, game, target, 200);
        }
        if let Some(armed) = kind.armed() {
            game.systems.congress.emergency_results.push(ArmedResult {
                kind: armed,
                target: kind.aggressor().unwrap(),
                city: kind.city().unwrap(),
                restored_owner: kind.victim(),
                members: members.clone(),
                contributors,
                members_won: success,
            });
        }
        if !success
            && let EmergencyKind::Religious { city, religion, .. } = kind
            && let Some(plot) = game.cities.get(city).map(|city| city.plot)
        {
            let cities: Vec<_> = game
                .cities
                .iter()
                .filter(|(_, city)| {
                    game.board
                        .distance(plot, city.plot)
                        .is_some_and(|distance| distance <= 10)
                })
                .map(|(id, _)| id)
                .collect();
            // Public sources establish a nearby pressure burst, not its amount.
            // This independent profile uses +1000 pressure in a ten-tile radius.
            for city in cities {
                crate::religion::add_pressure(game, city, religion, 1000);
            }
        }
        for (key, was_open) in previous {
            let a = PlayerId((key >> 32) as u32);
            let b = PlayerId(key as u32);
            let still_shared = game.systems.congress.competitions.iter().any(|other| {
                other.started
                    && !other.resolved
                    && other.responses.get(&a) == Some(&true)
                    && other.responses.get(&b) == Some(&true)
            });
            if !still_shared {
                game.diplomacy.relation_mut(a, b).open_borders = was_open;
            }
        }
    }
    reconcile_emergency_movement_grants(game, previous_movement);
    events.push(format!(
        "Emergency completed: {kind:?}, members won: {success}"
    ));
}
pub(super) fn legal_emergency(game: &Game, actor: PlayerId) -> Vec<EmergencyCommand> {
    let mut commands = vec![];
    for (opportunity, _) in game.systems.congress.opportunities.iter().enumerate() {
        commands.push(EmergencyCommand::Propose { opportunity });
    }
    for (competition, _) in game.systems.congress.competitions.iter().enumerate() {
        for join in [false, true] {
            commands.push(EmergencyCommand::Respond { competition, join });
        }
        // Compatibility samples only; observation AidOptions exposes every amount.
        for gold in [100, 1000, 10000] {
            commands.push(EmergencyCommand::SendAid { competition, gold });
        }
    }
    commands.retain(|command| validate_emergency(game, actor, command).is_ok());
    commands
}
pub(super) fn validate_emergency_state(game: &Game) -> Result<(), String> {
    let price = VotePrice::for_game(game);
    for request in &game.systems.congress.queued_emergencies {
        if !game.players.contains(request.kind.victim())
            || request
                .kind
                .aggressor()
                .is_some_and(|id| !game.players.contains(id))
            || request.invited.iter().any(|&id| {
                game.players
                    .get(id)
                    .is_none_or(|player| player.kind != PlayerKind::Major)
            })
            || !request.invited.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err("invalid pending Special Session request".into());
        }
    }
    for opportunity in &game.systems.congress.opportunities {
        if !game.players.contains(opportunity.kind.victim())
            || opportunity
                .eligible_proposers
                .iter()
                .any(|id| !game.players.contains(*id))
        {
            return Err("invalid emergency opportunity".into());
        }
    }
    for c in &game.systems.congress.competitions {
        if !game.players.contains(c.kind.victim())
            || c.kind
                .aggressor()
                .is_some_and(|id| !game.players.contains(id))
            || c.responses.keys().any(|id| !c.invited.contains(id))
            || c.scores.iter().any(|(id, score)| {
                c.responses.get(id) != Some(&true) || (!c.kind.aid() && *score < 0)
            })
            || c.ballots.iter().any(|(id, b)| {
                c.responses.get(id) != Some(&b.approve)
                    || price.affordable_cost(b.votes, b.favor_before) != Some(b.cost)
            })
            || c.started && c.deadline == 0
        {
            return Err("invalid emergency state".into());
        }
    }
    Ok(())
}
