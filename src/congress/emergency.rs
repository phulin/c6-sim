//! Ordinary emergency lifecycle; public-profile approximations are documented.
use super::*;
use std::collections::BTreeSet;

const AID_LOCKOUT_TURNS: u32 = 30;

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

    fn same_aid_request(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::Aid { .. }, Self::Aid { .. })
                | (Self::MilitaryAid { .. }, Self::MilitaryAid { .. })
        ) && self.victim() == other.victim()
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
    fn voting_target(&self, game: &Game) -> Option<PlayerId> {
        match *self {
            Self::Aid { victim } | Self::MilitaryAid { victim, .. } => Some(victim),
            Self::Religious { religion, .. } => {
                game.world.religions.get(religion).map(|r| r.founder)
            }
            _ => self.aggressor(),
        }
    }

    fn uses_trigger_sponsors(&self) -> bool {
        matches!(
            self,
            Self::Military { .. } | Self::CityState { .. } | Self::Religious { .. }
        )
    }

    fn stock_key(&self, game: &Game) -> Option<StockEmergencyKey> {
        Some(match *self {
            Self::Military { aggressor, .. } => StockEmergencyKey::Military(aggressor),
            Self::CityState { aggressor, .. } => StockEmergencyKey::CityState(aggressor),
            Self::Religious { .. } => StockEmergencyKey::Religious(self.voting_target(game)?),
            _ => return None,
        })
    }

    fn turns(&self) -> u32 {
        self.armed().map_or(30, ArmedKind::standard_turns)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum StockEmergencyKey {
    Military(PlayerId),
    CityState(PlayerId),
    Religious(PlayerId),
}

impl StockEmergencyKey {
    fn target(self) -> PlayerId {
        match self {
            Self::Military(target) | Self::CityState(target) | Self::Religious(target) => target,
        }
    }

    fn lockout(self) -> u32 {
        match self {
            Self::Military(_) | Self::CityState(_) => 1,
            Self::Religious(_) => 10,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum StockEmergencyTiming {
    Pending { start: u32 },
    Active { start: u32 },
    Complete { end: u32, completed_at: u32 },
    Retired,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct StockEmergency {
    key: StockEmergencyKey,
    // Retired records preserve whether an existing opportunity ID is closed.
    opportunity: Option<usize>,
    timing: StockEmergencyTiming,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Opportunity {
    pub kind: EmergencyKind,
    pub expires: u32,
    pub proposed: bool,
    /// The eligible sponsors saved when the event registered.
    #[serde(default)]
    pub eligible_proposers: Vec<PlayerId>,
    /// Stock opportunities recheck the stored plot. Older opportunities used
    /// event-specific sponsorship and validation rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_plot: Option<PlotId>,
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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Competition {
    pub kind: EmergencyKind,
    pub invited: Vec<PlayerId>,
    /// Whether the electorate was prepared at Special Session opening.
    /// Older open sessions retain their saved invitees as the full electorate.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prepared_electorate: bool,
    /// Invitees' responses. The designated target can vote independently in `ballots`.
    pub responses: BTreeMap<PlayerId, bool>,
    /// Stock Aid retains raw signed scores for former members.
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
#[derive(Clone, Copy)]
pub(super) enum EmergencyVoter {
    Invitee,
    Target { approve: bool },
}

impl EmergencyVoter {
    pub(super) fn required_approval(self) -> Option<bool> {
        match self {
            Self::Invitee => None,
            Self::Target { approve } => Some(approve),
        }
    }
}

impl Competition {
    fn awaiting_preparation(&self) -> bool {
        !self.announced
            && !self.started
            && !self.resolved
            && self.responses.is_empty()
            && self.ballots.is_empty()
    }

    fn awaiting_stock_activation(&self) -> bool {
        self.kind.uses_trigger_sponsors()
            && self.announced
            && self.prepared_electorate
            && !self.started
            && !self.resolved
            && self.deadline != 0
    }

    fn voter(&self, game: &Game, actor: PlayerId) -> Option<EmergencyVoter> {
        if self.prepared_electorate && self.kind.voting_target(game) == Some(actor) {
            return Some(EmergencyVoter::Target {
                approve: self.kind.aid(),
            });
        }
        self.invited
            .contains(&actor)
            .then_some(EmergencyVoter::Invitee)
    }

    fn aid_open(&self, turn: u32) -> bool {
        self.kind.aid() && self.started && !self.resolved && turn < self.deadline
    }

    pub(super) fn aid_contribution_open(&self, game: &Game, index: usize, actor: PlayerId) -> bool {
        self.aid_open(game.turn)
            && self.aid_member(
                game.systems
                    .congress
                    .stock_aid_members
                    .get(&index)
                    .map(Vec::as_slice),
                actor,
            )
            && game.players.get(actor).is_some_and(is_living_major)
    }

    fn aid_member(&self, enrollment: Option<&[PlayerId]>, actor: PlayerId) -> bool {
        if let Some(members) = enrollment {
            return members.contains(&actor);
        }
        self.aid_invitee_approved(actor)
            && (!self.started || !self.prepared_electorate || self.scores.contains_key(&actor))
    }

    fn aid_invitee_approved(&self, actor: PlayerId) -> bool {
        actor != self.kind.victim() && self.responses.get(&actor) == Some(&true)
    }

    fn legacy_aid_members(&self) -> Vec<PlayerId> {
        self.invited
            .iter()
            .copied()
            .filter(|&actor| self.aid_invitee_approved(actor) && self.scores.contains_key(&actor))
            .collect()
    }

    pub(super) fn stock_aid_members<'a>(
        &self,
        state: &'a State,
        index: usize,
    ) -> Cow<'a, [PlayerId]> {
        match state.stock_aid_members.get(&index) {
            Some(members) => Cow::Borrowed(members),
            None => Cow::Owned(self.legacy_aid_members()),
        }
    }

    pub(super) fn stock_aid(&self, game: &Game) -> bool {
        self.kind.aid()
            && self.prepared_electorate
            && game.ruleset_id == crate::content::STOCK_RULESET_ID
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
    if eligible.is_empty() {
        return;
    }
    let state = &mut game.systems.congress;
    let stock_aid = game.ruleset_id == crate::content::STOCK_RULESET_ID && kind.aid();
    let duplicate = |other: &EmergencyKind| {
        if stock_aid {
            kind.same_aid_request(other)
        } else {
            &kind == other
        }
    };
    let pending = state
        .opportunities
        .iter()
        .any(|o| !o.proposed && duplicate(&o.kind));
    let blocked_stock_aid = stock_aid
        && (state
            .queued_emergencies
            .iter()
            .any(|request| duplicate(&request.kind))
            || state.competitions.iter().any(|c| {
                let cooling_down =
                    c.deadline != 0 && game.turn.saturating_sub(c.deadline) < AID_LOCKOUT_TURNS;
                c.prepared_electorate && duplicate(&c.kind) && (!c.resolved || cooling_down)
            }));
    if pending || blocked_stock_aid {
        return;
    }
    state.opportunities.push(Opportunity {
        kind,
        expires,
        proposed: false,
        eligible_proposers: eligible,
        trigger_plot: None,
    });
}
pub fn disaster(game: &mut Game, victim: PlayerId) {
    if majors(game).contains(&victim) {
        let expires = game.turn.saturating_add(scaled_turns(game, 10));
        opportunity(game, EmergencyKind::Aid { victim }, vec![victim], expires);
    }
}
fn trigger_opportunity(game: &mut Game, kind: EmergencyKind) {
    let Some(target) = kind.voting_target(game) else {
        return;
    };
    if living_major(game, target).is_err() || !legacy_reason_valid(game, &kind) {
        return;
    }
    let Some(plot) = kind
        .city()
        .and_then(|id| game.cities.get(id))
        .map(|city| city.plot)
    else {
        return;
    };
    let Some(key) = kind.stock_key(game) else {
        return;
    };
    let same_group = |other: &EmergencyKind| other.stock_key(game) == Some(key);
    let state = &game.systems.congress;
    if state
        .stock_emergencies
        .iter()
        .any(|record| record.key == key && record.timing != StockEmergencyTiming::Retired)
        || state.opportunities.iter().enumerate().any(|(index, o)| {
            !o.proposed
                && o.expires >= game.turn
                && same_group(&o.kind)
                && !state
                    .stock_emergencies
                    .iter()
                    .any(|record| record.opportunity == Some(index))
        })
        || state
            .queued_emergencies
            .iter()
            .any(|request| same_group(&request.kind))
        || state
            .competitions
            .iter()
            .any(|c| !c.resolved && same_group(&c.kind))
    {
        return;
    }
    let eligible_proposers = emergency_invitees(game, &kind);
    if eligible_proposers.len() >= 2 {
        let state = &mut game.systems.congress;
        state.stock_emergencies.push(StockEmergency {
            key,
            opportunity: Some(state.opportunities.len()),
            timing: StockEmergencyTiming::Pending { start: game.turn },
        });
        state.opportunities.push(Opportunity {
            kind,
            expires: u32::MAX,
            proposed: false,
            eligible_proposers,
            trigger_plot: Some(plot),
        });
    }
}

pub(crate) fn remove_emergency_sponsor(game: &mut Game, player: PlayerId) {
    for opportunity in &mut game.systems.congress.opportunities {
        if opportunity.trigger_plot.is_some() && !opportunity.proposed {
            opportunity.eligible_proposers.retain(|id| *id != player);
        }
    }
    if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        let state = &mut game.systems.congress;
        for (index, c) in state.competitions.iter().enumerate() {
            let expired = c.resolved && game.turn.saturating_sub(c.deadline) >= AID_LOCKOUT_TURNS;
            if c.started
                && c.prepared_electorate
                && c.kind.aid()
                && c.kind.victim() != player
                && !expired
            {
                state
                    .stock_aid_members
                    .entry(index)
                    .or_insert_with(|| c.legacy_aid_members())
                    .retain(|&member| member != player);
            }
        }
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
        Some(PlayerKind::CityState)
            if crate::capital::domination_city(game, victim) == Some(city)
                && game.cities.get(city).is_some_and(|c| c.founder == victim) =>
        {
            trigger_opportunity(
                game,
                EmergencyKind::CityState {
                    victim,
                    aggressor,
                    city,
                },
            );
        }
        Some(PlayerKind::Major)
            if !game.systems.congress.competitions.iter().any(|c| {
                c.started
                    && !c.resolved
                    && c.deadline > game.turn
                    && c.kind.voting_target(game) == Some(victim)
                    && c.responses.get(&aggressor) == Some(&true)
            }) =>
        {
            // Stock Gathering Storm checks a victory with missing progress.
            // Its NaN progress ratio allows the captor to pass the standings check.
            trigger_opportunity(
                game,
                EmergencyKind::Military {
                    victim,
                    aggressor,
                    city,
                },
            );
        }
        _ => {}
    }
    record_emergency_contribution(game, aggressor, victim, 10);
}

pub(crate) fn holy_city_converted(
    game: &mut Game,
    city: CityId,
    previous: ReligionId,
    religion: ReligionId,
) {
    let Some(victim) = game.cities.get(city).map(|c| c.owner) else {
        return;
    };
    let Some(aggressor) = game
        .world
        .religions
        .get(religion)
        .map(|faith| faith.founder)
    else {
        return;
    };
    if previous != religion
        && victim != aggressor
        && game
            .world
            .religions
            .get(previous)
            .is_some_and(|faith| faith.founder == victim && faith.holy_city == Some(city))
    {
        trigger_opportunity(
            game,
            EmergencyKind::Religious {
                victim,
                aggressor,
                city,
                religion,
            },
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
fn legacy_reason_valid(game: &Game, kind: &EmergencyKind) -> bool {
    match *kind {
        EmergencyKind::Aid { .. } => true,
        EmergencyKind::MilitaryAid { victim, aggressor } => {
            crate::systems::is_at_war(game, victim, aggressor)
        }
        EmergencyKind::Religious { city, religion, .. } => {
            kind.voting_target(game)
                .is_some_and(|target| game.players.contains(target))
                && game
                    .cities
                    .get(city)
                    .is_some_and(|c| crate::religion::majority(c) == Some(religion))
        }
        _ => kind
            .city()
            .zip(kind.aggressor())
            .is_some_and(|(city, target)| game.cities.get(city).is_some_and(|c| c.owner == target)),
    }
}
fn stock_proposal_kind(
    game: &Game,
    opportunity: &Opportunity,
    plot: PlotId,
) -> Option<EmergencyKind> {
    let mut kind = opportunity.kind.clone();
    let city = kind
        .city()
        .filter(|id| game.cities.get(*id).is_some_and(|c| c.plot == plot))
        .or_else(|| game.board.get(plot).and_then(|tile| tile.city))?;
    let state = game.cities.get(city).filter(|c| c.plot == plot)?;
    let previous_owner = state
        .owner_before_occupation
        .or_else(|| {
            game.systems
                .diplomacy
                .occupations
                .get(&city)
                .map(|o| o.victim)
        })
        .unwrap_or_else(|| kind.victim());
    let occupied_by_new_owner = state.owner != state.founder && state.owner != previous_owner;
    match &mut kind {
        EmergencyKind::Military { city: original, .. } if occupied_by_new_owner => {
            *original = city;
        }
        EmergencyKind::CityState {
            aggressor,
            city: original,
            ..
        } if state.owner == *aggressor && occupied_by_new_owner => {
            *original = city;
        }
        EmergencyKind::Religious { city: original, .. } => *original = city,
        _ => return None,
    }
    Some(kind)
}

pub(crate) fn refresh_stock_emergency_proposals(game: &mut Game, actor: PlayerId) {
    if game.phase != Phase::Decisions {
        return;
    }
    for index in 0..game.systems.congress.stock_emergencies.len() {
        let state = &game.systems.congress;
        let record = &state.stock_emergencies[index];
        let StockEmergencyTiming::Pending { start } = record.timing else {
            continue;
        };
        let target = record.key.target();
        let Some(player) = game.players.get(target).filter(|p| is_living_major(p)) else {
            continue;
        };
        if target != actor && !player.met.contains(&actor) {
            continue;
        }
        let Some(opportunity) = record.opportunity.and_then(|i| state.opportunities.get(i)) else {
            continue;
        };
        if let Some(plot) = opportunity.trigger_plot
            && stock_proposal_kind(game, opportunity, plot).is_none()
        {
            let queued = state
                .queued_emergencies
                .iter()
                .position(|request| request.kind.stock_key(game) == Some(record.key));
            let state = &mut game.systems.congress;
            state.stock_emergencies[index].timing = StockEmergencyTiming::Complete {
                end: start,
                completed_at: game.turn,
            };
            if let Some(queued) = queued {
                state.queued_emergencies.remove(queued);
                if state
                    .pending_session
                    .is_some_and(|session| session.kind == SessionKind::Special)
                    && state.queued_emergencies.is_empty()
                    && !state
                        .competitions
                        .iter()
                        .any(|c| legacy_special_due(c, game.turn))
                {
                    state.pending_session = None;
                    select_session(game);
                }
            }
        }
    }
}

fn complete_stock_emergency(game: &mut Game, index: usize, end: Option<u32>) {
    let Some(key) = game.systems.congress.competitions[index]
        .kind
        .stock_key(game)
    else {
        return;
    };
    let state = &mut game.systems.congress;
    if let Some(record) = state
        .stock_emergencies
        .iter_mut()
        .find(|record| record.key == key && record.timing != StockEmergencyTiming::Retired)
    {
        let end = match (record.timing, end) {
            (StockEmergencyTiming::Pending { start }, None)
                if record
                    .opportunity
                    .is_some_and(|i| state.opportunities.get(i).is_some_and(|o| o.proposed)) =>
            {
                start
            }
            (StockEmergencyTiming::Active { .. }, Some(end)) => end,
            (StockEmergencyTiming::Complete { end: previous, .. }, Some(end)) => previous.max(end),
            _ => return,
        };
        record.timing = StockEmergencyTiming::Complete {
            end,
            completed_at: game.turn,
        };
    } else if let Some(end) = end {
        state.stock_emergencies.push(StockEmergency {
            key,
            opportunity: None,
            timing: StockEmergencyTiming::Complete {
                end,
                completed_at: game.turn,
            },
        });
    }
}

fn retire_stock_emergencies(game: &mut Game) {
    for record in &mut game.systems.congress.stock_emergencies {
        if let StockEmergencyTiming::Complete { end, completed_at } = record.timing
            && game.turn > completed_at
            && u64::from(game.turn) >= u64::from(end) + u64::from(record.key.lockout())
        {
            record.timing = StockEmergencyTiming::Retired;
        }
    }
}

fn eligible_sponsor(game: &Game, actor: PlayerId, kind: &EmergencyKind) -> bool {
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
fn emergency_invitees(game: &Game, kind: &EmergencyKind) -> Vec<PlayerId> {
    let Some(target) = kind.voting_target(game) else {
        return Vec::new();
    };
    let target_team = game.players.get(target).and_then(|p| p.team);
    game.players
        .iter()
        .filter(|(actor, player)| {
            if !is_living_major(player) || *actor == target || !player.met.contains(&target) {
                return false;
            }
            if kind.aid() {
                return true;
            }
            if target_team.is_some() && player.team == target_team {
                return false;
            }
            if matches!(kind, EmergencyKind::Betrayal { .. }) {
                return true;
            }
            if game
                .diplomacy
                .relation(*actor, target)
                .is_some_and(|r| r.friendship || r.alliance)
            {
                return false;
            }
            match *kind {
                EmergencyKind::Military { city, .. } => {
                    let continent = game
                        .cities
                        .get(city)
                        .and_then(|c| crate::geography::continent(game, c.plot));
                    continent.is_some_and(|continent| {
                        game.cities.iter().any(|(_, c)| {
                            c.owner == *actor
                                && crate::geography::continent(game, c.plot) == Some(continent)
                        })
                    })
                }
                EmergencyKind::CityState { city, .. } => {
                    game.cities.get(city).is_some_and(|city| {
                        game.players
                            .get(city.founder)
                            .is_some_and(|p| p.kind == PlayerKind::CityState)
                            && crate::diplomacy::has_received_city_state_envoy(
                                game,
                                *actor,
                                city.founder,
                            )
                    })
                }
                EmergencyKind::Religious { .. } => game
                    .world
                    .religions
                    .iter()
                    .any(|(_, r)| r.founder == *actor),
                _ => true,
            }
        })
        .map(|(actor, _)| actor)
        .collect()
}

fn unanswered_special_ballot(
    game: &Game,
    c: &Competition,
    actor: PlayerId,
) -> Option<EmergencyVoter> {
    let player = game.players.get(actor).filter(|p| is_living_major(p))?;
    if c.resolved
        || c.started
        || c.opens > game.turn
        || c.responses.contains_key(&actor)
        || c.ballots.contains_key(&actor)
    {
        return None;
    }
    let voter = c.voter(game, actor)?;
    if c.prepared_electorate
        && matches!(voter, EmergencyVoter::Invitee)
        && c.kind
            .voting_target(game)
            .is_none_or(|target| !player.met.contains(&target))
    {
        return None;
    }
    Some(voter)
}

pub(super) fn emergency_ballot_options(
    game: &Game,
    actor: PlayerId,
    competition: usize,
) -> Option<EmergencyVoter> {
    if !matches!(
        &game.phase,
        Phase::WorldCongress(VotingSession::Special { agenda }) if agenda.contains(&competition)
    ) {
        return None;
    }
    let c = game.systems.congress.competitions.get(competition)?;
    unanswered_special_ballot(game, c, actor)
}

pub(super) fn emergency_pending(game: &Game, actor: PlayerId, agenda: &[usize]) -> Option<String> {
    agenda
        .iter()
        .any(|&index| {
            let c = &game.systems.congress.competitions[index];
            unanswered_special_ballot(game, c, actor).is_some()
        })
        .then(|| "Congress emergency ballot: choose an available side".into())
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
        voter: EmergencyVoter,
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
) -> Result<EmergencyKind, String> {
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
    let sponsor = if o.trigger_plot.is_some() {
        o.eligible_proposers.contains(&actor)
            && o.kind.voting_target(game).is_some_and(|target| {
                player.met.contains(&target) && living_major(game, target).is_ok()
            })
    } else if matches!(o.kind, EmergencyKind::Religious { .. }) {
        actor == o.kind.victim() || eligible_sponsor(game, actor, &o.kind)
    } else {
        (o.eligible_proposers.contains(&actor)
            || (o.eligible_proposers.is_empty() && o.kind.victim() == actor))
            && (o.kind.aid() || eligible_sponsor(game, actor, &o.kind))
    };
    let unavailable = "emergency unavailable or sponsor ineligible";
    if o.proposed
        || o.expires < game.turn
        || !sponsor
        || player.diplomatic_favor < PROPOSAL_COST
        || state.stock_emergencies.iter().any(|record| {
            record.opportunity == Some(opportunity)
                && !matches!(record.timing, StockEmergencyTiming::Pending { .. })
        })
    {
        return Err(unavailable.into());
    }
    if let Some(plot) = o.trigger_plot {
        stock_proposal_kind(game, o, plot).ok_or_else(|| unavailable.into())
    } else if legacy_reason_valid(game, &o.kind) {
        Ok(o.kind.clone())
    } else {
        Err(unavailable.into())
    }
}

fn prepare_emergency_action(
    game: &Game,
    actor: PlayerId,
    cmd: &EmergencyCommand,
) -> Result<EmergencyAction, String> {
    let state = &game.systems.congress;
    Ok(match *cmd {
        EmergencyCommand::Propose { opportunity } => {
            let kind = proposal_kind(game, actor, opportunity)?;
            EmergencyAction::Propose {
                opportunity,
                request: PendingEmergency { kind },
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
            if !c.aid_contribution_open(game, competition, actor)
                || gold <= 0
                || game
                    .players
                    .get(actor)
                    .is_none_or(|p| p.gold.cents() < gold)
                || game
                    .players
                    .get(recipient)
                    .is_none_or(|p| !p.gold.can_add_cents(gold))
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
    let voter = unanswered_special_ballot(game, c, actor).ok_or("invitation unavailable")?;
    if voter
        .required_approval()
        .is_some_and(|required| approve != required)
    {
        return Err("this side is unavailable for the emergency ballot".into());
    }
    let favor_before = player.diplomatic_favor.max(0);
    let cost = VotePrice::for_game(game)
        .affordable_cost(votes, favor_before)
        .ok_or("invalid or unaffordable emergency votes")?;
    Ok(EmergencyAction::Ballot {
        competition,
        voter,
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
                voter,
                ballot,
            } => {
                game.players.get_mut(actor).unwrap().diplomatic_favor -= ballot.cost;
                let c = &mut state.competitions[competition];
                if matches!(voter, EmergencyVoter::Invitee) {
                    c.responses.insert(actor, ballot.approve);
                }
                c.ballots.insert(actor, ballot);
            }
            EmergencyAction::SendAid {
                competition,
                recipient,
                gold,
                score,
            } => {
                state.competitions[competition].scores.insert(actor, score);
                game.players.get_mut(actor).unwrap().gold.spend_cents(gold);
                game.players
                    .get_mut(recipient)
                    .unwrap()
                    .gold
                    .add_cents(i64::from(gold));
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
        .enumerate()
        .any(|(index, c)| c.aid_contribution_open(game, index, actor))
}
pub fn send_aid_project_completed(game: &mut Game, actor: PlayerId) {
    if game.players.get(actor).is_none_or(|p| !is_living_major(p)) {
        return;
    }
    let state = &mut game.systems.congress;
    for (index, c) in state.competitions.iter_mut().enumerate() {
        if c.aid_open(game.turn)
            && c.aid_member(
                state.stock_aid_members.get(&index).map(Vec::as_slice),
                actor,
            )
        {
            let score = c.scores.entry(actor).or_default();
            *score = score.saturating_add(200_000);
            if let Some(p) = game.players.get_mut(c.kind.victim()) {
                p.add_generated_gold_saturating(20_000);
            }
        }
    }
}

pub(super) fn legacy_special_due(c: &Competition, turn: u32) -> bool {
    !c.started && !c.resolved && !c.awaiting_stock_activation() && c.opens <= turn
}

pub(super) fn open_special(game: &mut Game) -> Vec<usize> {
    let mut agenda = Vec::new();
    let mut distinct = Vec::new();
    for index in 0..game.systems.congress.competitions.len() {
        let c = &game.systems.congress.competitions[index];
        if !legacy_special_due(c, game.turn) {
            continue;
        }
        let invited = c
            .awaiting_preparation()
            .then(|| emergency_invitees(game, &c.kind));
        let c = &mut game.systems.congress.competitions[index];
        if let Some(invited) = invited {
            c.invited = invited;
            c.prepared_electorate = true;
        }
        c.announced = true;
        c.opens = game.turn;
        agenda.push(index);
        distinct.push(c.kind.clone());
    }
    let queued = std::mem::take(&mut game.systems.congress.queued_emergencies);
    for PendingEmergency { kind } in queued {
        if distinct.contains(&kind) {
            continue;
        }
        distinct.push(kind.clone());
        agenda.push(game.systems.congress.competitions.len());
        let invited = emergency_invitees(game, &kind);
        game.systems.congress.competitions.push(Competition {
            kind,
            invited,
            prepared_electorate: true,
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
        let mut net_votes = 0_i64;
        let mut invitee_support = false;
        for (&id, &approve) in &c.responses {
            if !game.players.get(id).is_some_and(is_living_major) {
                continue;
            }
            let votes = match c.ballots.get(&id) {
                Some(ballot) => i64::from(ballot.votes),
                None if !c.prepared_electorate => 1,
                None => continue,
            };
            net_votes += if approve { votes } else { -votes };
            invitee_support |= approve && votes > 0;
        }
        if c.prepared_electorate
            && let Some(target) = c.kind.voting_target(game)
            && let Some(ballot) = c.ballots.get(&target)
            && game.players.get(target).is_some_and(is_living_major)
        {
            let votes = i64::from(ballot.votes);
            net_votes += if ballot.approve { votes } else { -votes };
        }
        let passed = net_votes > 0 && invitee_support;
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
            let c = &game.systems.congress.competitions[i];
            let aid_end = c.stock_aid(game).then(|| {
                // Aid opportunities save their expiry as creation plus ten scaled turns.
                game.systems
                    .congress
                    .opportunities
                    .iter()
                    .rev()
                    .find(|opportunity| opportunity.proposed && opportunity.kind == c.kind)
                    .map_or(c.opens, |opportunity| {
                        opportunity.expires.saturating_sub(scaled_turns(game, 10))
                    })
            });
            let c = &mut game.systems.congress.competitions[i];
            c.resolved = true;
            if let Some(end) = aid_end {
                c.deadline = end;
            }
            complete_stock_emergency(game, i, None);
            events.push("Emergency proposal rejected".into());
            continue;
        }
        let kind = &game.systems.congress.competitions[i].kind;
        let stock_key = kind.stock_key(game);
        let duration = if kind.aid() || stock_key.is_some() {
            scaled_thirty_turn_duration(game).saturating_add(1)
        } else {
            scaled_turns(game, kind.turns())
        };
        let state = &mut game.systems.congress;
        state.competitions[i].deadline = game.turn.saturating_add(duration);
        if let Some(record) = state.stock_emergencies.iter_mut().find(|record| {
            Some(record.key) == stock_key
                && matches!(record.timing, StockEmergencyTiming::Pending { .. })
                && record
                    .opportunity
                    .is_some_and(|i| state.opportunities.get(i).is_some_and(|o| o.proposed))
        }) {
            record.timing = StockEmergencyTiming::Active { start: game.turn };
            events.push("Emergency proposal approved".into());
        } else {
            activate_emergency(game, i, events);
        }
    }
}

fn activate_emergency(game: &mut Game, index: usize, events: &mut Vec<String>) {
    let previous_movement = emergency_movement_grants(game);
    let stock_aid = game.systems.congress.competitions[index].stock_aid(game);
    let state = &mut game.systems.congress;
    let c = &mut state.competitions[index];
    c.last_scored_turn = game.turn;
    for (&id, &join) in &c.responses {
        if game.players.get(id).is_some_and(|p| {
            if c.kind.aid() {
                c.aid_invitee_approved(id) && is_living_major(p)
            } else {
                join && p.alive
            }
        }) {
            c.scores.entry(id).or_default();
        }
    }
    c.started = true;
    if stock_aid {
        let members = c
            .invited
            .iter()
            .copied()
            .filter(|&actor| {
                c.aid_invitee_approved(actor)
                    && game.players.get(actor).is_some_and(is_living_major)
            })
            .collect();
        state.stock_aid_members.insert(index, members);
    }
    start_emergency_diplomacy(game, index);
    reconcile_emergency_movement_grants(game, previous_movement);
    events.push("Emergency started".into());
}

fn stock_activation_record<'g>(game: &'g Game, c: &Competition) -> Option<(u32, &'g Opportunity)> {
    let state = &game.systems.congress;
    let key = c.kind.stock_key(game)?;
    state.stock_emergencies.iter().find_map(|record| {
        if record.key == key
            && let StockEmergencyTiming::Active { start } = record.timing
        {
            return Some((start, state.opportunities.get(record.opportunity?)?));
        }
        None
    })
}

fn activate_stock_emergency(game: &mut Game, index: usize, events: &mut Vec<String>) {
    let c = &game.systems.congress.competitions[index];
    let Some((start, opportunity)) = stock_activation_record(game, c) else {
        return;
    };
    if start.checked_add(1) != Some(game.turn) {
        return;
    }
    let has_members = c
        .responses
        .iter()
        .any(|(&id, &join)| join && game.players.get(id).is_some_and(is_living_major));
    if has_members
        && let Some(plot) = opportunity.trigger_plot
        && let Some(kind) = stock_proposal_kind(game, opportunity, plot)
    {
        game.systems.congress.competitions[index].kind = kind;
        activate_emergency(game, index, events);
        return;
    }
    game.systems.congress.competitions[index].resolved = true;
    complete_stock_emergency(game, index, Some(start));
    if has_members {
        events.push("Emergency averted".into());
    }
}

pub(super) fn emergency_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    retire_stock_emergencies(game);
    let mut events = vec![];
    for i in 0..game.systems.congress.competitions.len() {
        let c = &game.systems.congress.competitions[i];
        if c.resolved {
            continue;
        }
        if !c.started {
            if c.awaiting_stock_activation() {
                activate_stock_emergency(game, i, &mut events);
            }
            continue;
        }
        if c.stock_aid(game) {
            let has_members = c
                .stock_aid_members(&game.systems.congress, i)
                .iter()
                .any(|&actor| game.players.get(actor).is_some_and(is_living_major));
            let activation_round = c.deadline.saturating_sub(scaled_thirty_turn_duration(game));
            if game.turn <= activation_round {
                if game.turn == activation_round && !has_members {
                    finish_emergency(rules, game, i, false, &mut events);
                }
                continue;
            }
            let beneficiary_alive = game
                .players
                .get(c.kind.victim())
                .is_some_and(is_living_major);
            if !beneficiary_alive || !has_members || game.turn >= c.deadline {
                finish_emergency(
                    rules,
                    game,
                    i,
                    !beneficiary_alive || has_members,
                    &mut events,
                );
            }
            continue;
        }
        if c.kind
            .stock_key(game)
            .is_some_and(|key| game.players.get(key.target()).is_none_or(|p| !p.alive))
        {
            finish_emergency(rules, game, i, true, &mut events);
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
    if game.ruleset_id != crate::content::STOCK_RULESET_ID
        && !religious
        && let Some(target) = target
    {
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
            .filter(|&actor| c.aid_contribution_open(game, index, actor))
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
    complete_stock_emergency(game, index, Some(game.turn.saturating_sub(1)));
    let stock_aid = game.systems.congress.competitions[index].stock_aid(game);
    let state = &mut game.systems.congress;
    let c = &mut state.competitions[index];
    c.resolved = true;
    if stock_aid {
        c.deadline = game.turn.saturating_sub(1);
    }
    let c = &state.competitions[index];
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
    if stock_aid {
        let enrollment: Vec<_> = c
            .stock_aid_members(state, index)
            .iter()
            .copied()
            .filter(|&actor| game.players.get(actor).is_some_and(is_living_major))
            .map(|actor| (actor, scores.get(&actor).copied().unwrap_or(0)))
            .collect();
        award_stock_prizes(rules, game, &enrollment, scoring::STOCK_AID_PRIZES, events);
    } else if kind.aid() {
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
pub(super) fn validate_emergency_state(game: &Game) -> Result<(), String> {
    let price = VotePrice::for_game(game);
    let mut tracked_opportunities = BTreeSet::new();
    let mut occupied_keys = BTreeSet::new();
    let state = &game.systems.congress;
    for record in &state.stock_emergencies {
        let valid_opportunity = record.opportunity.map_or(
            matches!(
                record.timing,
                StockEmergencyTiming::Complete { .. } | StockEmergencyTiming::Retired
            ),
            |index| {
                tracked_opportunities.insert(index)
                    && state.opportunities.get(index).is_some_and(|opportunity| {
                        opportunity.trigger_plot.is_some()
                            && opportunity.kind.stock_key(game) == Some(record.key)
                    })
            },
        );
        let valid_timing = match record.timing {
            StockEmergencyTiming::Pending { start } | StockEmergencyTiming::Active { start } => {
                start <= game.turn
            }
            StockEmergencyTiming::Complete { end, completed_at } => {
                end <= completed_at && completed_at <= game.turn
            }
            StockEmergencyTiming::Retired => true,
        };
        if !game.players.contains(record.key.target())
            || !valid_opportunity
            || !valid_timing
            || record.timing != StockEmergencyTiming::Retired && !occupied_keys.insert(record.key)
        {
            return Err("invalid stock emergency lifecycle".into());
        }
    }
    for request in &game.systems.congress.queued_emergencies {
        if !game.players.contains(request.kind.victim())
            || request
                .kind
                .aggressor()
                .is_some_and(|id| !game.players.contains(id))
        {
            return Err("invalid pending Special Session request".into());
        }
        if request
            .kind
            .voting_target(game)
            .is_none_or(|target| !game.players.contains(target))
        {
            return Err("pending Special Session request has no valid voting target".into());
        }
    }
    for opportunity in &game.systems.congress.opportunities {
        if !game.players.contains(opportunity.kind.victim())
            || opportunity.trigger_plot.is_some_and(|plot| {
                game.board.get(plot).is_none()
                    || !opportunity.kind.uses_trigger_sponsors()
                    || opportunity.kind.voting_target(game).is_none_or(|target| {
                        !game.players.contains(target)
                            || opportunity.eligible_proposers.contains(&target)
                    })
                    || opportunity.eligible_proposers.is_empty() && opportunity.proposed
                    || !opportunity
                        .eligible_proposers
                        .windows(2)
                        .all(|pair| pair[0] < pair[1])
            })
            || opportunity
                .eligible_proposers
                .iter()
                .any(|id| !game.players.contains(*id))
        {
            return Err("invalid emergency opportunity".into());
        }
    }
    if game
        .systems
        .congress
        .stock_aid_members
        .iter()
        .any(|(&index, members)| {
            let Some(c) = game.systems.congress.competitions.get(index) else {
                return true;
            };
            !c.stock_aid(game)
                || !c.started
                || c.scores.contains_key(&c.kind.victim())
                || members.iter().collect::<BTreeSet<_>>().len() != members.len()
                || members.iter().copied().ne(c
                    .invited
                    .iter()
                    .copied()
                    .filter(|id| members.contains(id)))
                || members
                    .iter()
                    .any(|&actor| !c.aid_invitee_approved(actor) || !c.scores.contains_key(&actor))
        })
    {
        return Err("invalid persisted stock Aid enrollment".into());
    }
    for c in &game.systems.congress.competitions {
        if c.awaiting_stock_activation()
            && !stock_activation_record(game, c)
                .is_some_and(|(start, o)| c.opens == start && o.proposed && game.turn == start)
        {
            return Err("invalid approved stock emergency waiting for activation".into());
        }
        if c.awaiting_preparation()
            && c.kind
                .voting_target(game)
                .is_none_or(|target| !game.players.contains(target))
        {
            return Err("pending Special Session competition has no valid voting target".into());
        }
        if !game.players.contains(c.kind.victim())
            || c.kind
                .aggressor()
                .is_some_and(|id| !game.players.contains(id))
            || (c.prepared_electorate
                && (c.kind.voting_target(game).is_none_or(|target| {
                    !game.players.contains(target) || c.invited.contains(&target)
                }) || c.invited.iter().any(|&id| {
                    game.players
                        .get(id)
                        .is_none_or(|p| p.kind != PlayerKind::Major)
                })))
            || c.responses.keys().any(|id| {
                !c.invited.contains(id) || (c.prepared_electorate && !c.ballots.contains_key(id))
            })
            || c.scores.iter().any(|(id, score)| {
                c.responses.get(id) != Some(&true) || (!c.kind.aid() && *score < 0)
            })
            || c.ballots.iter().any(|(id, b)| {
                (match c.voter(game, *id) {
                    Some(EmergencyVoter::Invitee) => c.responses.get(id) != Some(&b.approve),
                    Some(EmergencyVoter::Target { approve }) => approve != b.approve,
                    None => true,
                }) || (c.prepared_electorate
                    && game
                        .players
                        .get(*id)
                        .is_none_or(|p| p.kind != PlayerKind::Major))
                    || price.affordable_cost(b.votes, b.favor_before) != Some(b.cost)
            })
            || c.started && c.deadline == 0
        {
            return Err("invalid emergency state".into());
        }
    }
    Ok(())
}
