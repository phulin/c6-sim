use super::*;

/// Receipt of an offer authorizes its response even before reciprocal map contact.
/// Asset eligibility remains deferred to acceptance; this grant reveals no inventory.
pub(super) fn pending_offer_response(game: &Game, actor: PlayerId, offer: &Offer) -> bool {
    offer.pending_for(actor, game.turn)
        && game
            .players
            .get(actor)
            .is_some_and(|p| p.alive && matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
        && game
            .players
            .get(offer.proposer)
            .is_some_and(|p| p.alive && matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
}

/// Directional key; unlike relationship keys, reversing the pair changes identity.
pub fn directed_key(from: PlayerId, to: PlayerId) -> u64 {
    (u64::from(from.0) << 32) | u64::from(to.0)
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiplomaticMission {
    pub from: PlayerId,
    pub to: PlayerId,
    pub embassy: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PromiseKind {
    StopConverting,
    StopSettling,
    MoveTroops,
    StopSpying,
    StopDigging,
}
impl PromiseKind {
    pub const ALL: [Self; 5] = [
        Self::StopConverting,
        Self::StopSettling,
        Self::MoveTroops,
        Self::StopSpying,
        Self::StopDigging,
    ];
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Promise {
    pub by: PlayerId,
    pub to: PlayerId,
    pub kind: PromiseKind,
    pub requested: u32,
    /// One-based occurrence within this offender/victim/kind's append-only incidents.
    /// Required on load: older saves cannot invent the originating occurrence.
    pub source_occurrence: u32,
    pub expires: u32,
    pub accepted: Option<bool>,
    #[serde(default)]
    pub accepted_turn: Option<u32>,
    pub broken: Option<u32>,
    pub offenses: u32,
    #[serde(default)]
    pub refunded: bool,
}
impl Promise {
    pub(super) fn pending_for(&self, actor: PlayerId, turn: u32) -> bool {
        self.by == actor && self.to != actor && self.accepted.is_none() && self.expires > turn
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Conversion {
    pub by: PlayerId,
    pub victim: PlayerId,
    pub city: CityId,
    pub turn: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Grievance {
    pub victim: PlayerId,
    pub offender: PlayerId,
    pub turn: u32,
    /// Signed amount posted in stock games. Older snapshots and authored games store the unpaid remainder.
    pub remaining: i32,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrievanceBalance {
    pub amount: i64,
    pub holder: Option<PlayerId>,
}

impl GrievanceBalance {
    fn from_signed(amount: i64, victim: PlayerId, offender: PlayerId) -> Self {
        Self {
            amount: amount.saturating_abs(),
            holder: match amount.cmp(&0) {
                std::cmp::Ordering::Greater => Some(victim),
                std::cmp::Ordering::Less => Some(offender),
                std::cmp::Ordering::Equal => None,
            },
        }
    }

    fn signed(self, victim: PlayerId) -> i64 {
        match self.holder {
            Some(holder) if holder == victim => self.amount,
            Some(_) => -self.amount,
            None => 0,
        }
    }

    fn post(&mut self, victim: PlayerId, amount: i64) {
        if self.holder.is_some_and(|holder| holder != victim) {
            if amount > self.amount {
                self.amount = amount - self.amount;
                self.holder = Some(victim);
            } else {
                self.amount -= amount;
            }
        } else {
            self.amount = self.amount.saturating_add(amount);
            self.holder = Some(victim);
        }
    }
}

fn grievance_pair(key: u64) -> (PlayerId, PlayerId) {
    (PlayerId((key >> 32) as u32), PlayerId(key as u32))
}

/// Outstanding directed balance, offset by transgressions in the opposite direction.
pub fn grievances(game: &Game, victim: PlayerId, offender: PlayerId) -> i32 {
    signed_grievance_balance(game, victim, offender).clamp(0, i64::from(i32::MAX)) as i32
}

pub(crate) fn signed_grievance_balance(game: &Game, victim: PlayerId, offender: PlayerId) -> i64 {
    if let Some(balance) = game
        .systems
        .diplomacy
        .grievance_balances
        .get(&Diplomacy::key(victim, offender))
    {
        return balance.signed(victim);
    }
    legacy_grievance_balance(&game.systems.diplomacy.grievances, victim, offender)
}

fn legacy_grievance_balance(grievances: &[Grievance], victim: PlayerId, offender: PlayerId) -> i64 {
    let sum = |a, b| {
        grievances
            .iter()
            .filter(|g| g.victim == a && g.offender == b)
            .map(|g| i64::from(g.remaining))
            .sum::<i64>()
    };
    sum(victim, offender) - sum(offender, victim)
}

fn legacy_grievance_totals(state: &State) -> BTreeMap<u64, i64> {
    let mut totals = BTreeMap::new();
    for g in &state.grievances {
        let key = Diplomacy::key(g.victim, g.offender);
        if g.remaining == 0 || state.grievance_balances.contains_key(&key) {
            continue;
        }
        let amount = i64::from(g.remaining);
        *totals.entry(key).or_default() += if g.victim < g.offender {
            amount
        } else {
            -amount
        };
    }
    totals
}

pub(super) fn grievance_totals(game: &Game) -> BTreeMap<u64, i64> {
    let state = &game.systems.diplomacy;
    let mut totals = legacy_grievance_totals(state);
    totals.extend(
        state
            .grievance_balances
            .iter()
            .map(|(&key, balance)| (key, balance.signed(grievance_pair(key).0))),
    );
    totals
}

fn stock_grievance_balance_mut(
    game: &mut Game,
    victim: PlayerId,
    offender: PlayerId,
) -> &mut GrievanceBalance {
    let key = Diplomacy::key(victim, offender);
    let state = &mut game.systems.diplomacy;
    state.grievance_balances.entry(key).or_insert_with(|| {
        let amount = legacy_grievance_balance(&state.grievances, victim, offender);
        GrievanceBalance::from_signed(amount, victim, offender)
    })
}

pub(super) fn reduce_stock_grievances(
    game: &mut Game,
    victim: PlayerId,
    offender: PlayerId,
    amount: i32,
) {
    if amount > 0 && signed_grievance_balance(game, victim, offender) > 0 {
        let balance = stock_grievance_balance_mut(game, victim, offender);
        balance.amount = (balance.amount - i64::from(amount)).max(0);
        if balance.amount == 0 {
            balance.holder = None;
        }
    }
}

/// Recurring Diplomatic Favor deduction after offsetting Grievances across living majors.
pub(crate) fn recurring_grievance_favor_penalty(game: &Game, actor: PlayerId) -> i32 {
    let total = game
        .players
        .iter()
        .filter(|(id, player)| *id != actor && player.alive && player.kind == PlayerKind::Major)
        .map(|(other, _)| i128::from(signed_grievance_balance(game, other, actor)))
        .sum::<i128>();
    (total.saturating_sub(200) / 50).clamp(0, 10) as i32
}

fn append_grievances(
    game: &mut Game,
    victim: PlayerId,
    offender: PlayerId,
    mut amount: i32,
    reason: &str,
) {
    if victim == offender {
        return;
    }
    if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        let holder = if amount < 0 { offender } else { victim };
        stock_grievance_balance_mut(game, victim, offender).post(holder, i64::from(amount).abs());
    } else {
        if amount <= 0 {
            return;
        }
        for old in &mut game.systems.diplomacy.grievances {
            if old.victim == offender && old.offender == victim {
                let offset = old.remaining.min(amount);
                old.remaining -= offset;
                amount -= offset;
            }
        }
    }
    game.systems.diplomacy.grievances.push(Grievance {
        victim,
        offender,
        turn: game.turn,
        remaining: amount,
        reason: reason.into(),
    });
}
pub(crate) fn add_direct_grievances(
    game: &mut Game,
    victim: PlayerId,
    offender: PlayerId,
    amount: i32,
    reason: &str,
) {
    let percent = (100 + crate::congress::grievance_percent(game, offender, victim)).max(0);
    let adjusted = (i64::from(amount) * i64::from(percent) / 100).clamp(0, i64::from(i32::MAX));
    if adjusted != 0 {
        append_grievances(game, victim, offender, adjusted as i32, reason);
    }
}

fn scaled_city_grievance(game: &Game, observer: PlayerId, owner: PlayerId, raw: i32) -> i32 {
    let percent = 100_i32.wrapping_add(crate::congress::grievance_percent(game, owner, observer));
    let product = raw.wrapping_mul(percent);
    (f64::from(product) * 0.01) as i32
}

pub(super) fn apply_stock_city_grievance(
    game: &mut Game,
    observer: PlayerId,
    owner: PlayerId,
    raw: i32,
    reason: &str,
) {
    if raw != 0 {
        let amount = scaled_city_grievance(game, observer, owner, raw);
        append_grievances(game, observer, owner, amount, reason);
    }
}

pub(super) fn refund_stock_city_grievance(
    game: &mut Game,
    observer: PlayerId,
    former_owner: PlayerId,
    raw: i32,
) {
    let amount = i64::from(scaled_city_grievance(game, observer, former_owner, raw))
        .min(signed_grievance_balance(game, observer, former_owner));
    if amount > 0 {
        append_grievances(
            game,
            observer,
            former_owner,
            -(amount as i32),
            "city returned",
        );
    }
}

pub(super) fn cache_stock_city_grievance(
    game: &mut Game,
    city: CityId,
    observer: PlayerId,
    raw: i32,
) {
    game.cities
        .get_mut(city)
        .unwrap()
        .capture_grievance_penalties
        .get_or_insert_with(BTreeMap::new)
        .insert(observer, raw);
}

pub(super) fn add_grievances_from_city_disposition(
    game: &mut Game,
    victim: PlayerId,
    offender: PlayerId,
    amount: i32,
    reason: &str,
    legacy: bool,
    capture: Option<CityId>,
) {
    let recipients: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| {
            p.kind == PlayerKind::Major && p.met.contains(&offender) && (!legacy || p.alive)
        })
        .map(|(id, _)| id)
        .collect();
    // Recipients resolve in player-slot order. The victim's full award can
    // settle an outstanding balance before a later observer checks it.
    for recipient in recipients {
        if recipient == offender {
            continue;
        }
        let (raw, event) = if recipient == victim {
            (amount, reason)
        } else {
            let raw = if legacy {
                amount * sympathy_percent(game, recipient, victim) / 100
            } else {
                city_disposition_sympathy_grievances(game, recipient, victim, offender, amount)
            };
            (raw, "transgression against friend or ally")
        };
        if let Some(city) = capture {
            cache_stock_city_grievance(game, city, recipient, raw);
            apply_stock_city_grievance(game, recipient, offender, raw, event);
        } else {
            add_direct_grievances(game, recipient, offender, raw, event);
        }
    }
}

pub(super) fn city_disposition_sympathy_grievances(
    game: &Game,
    recipient: PlayerId,
    victim: PlayerId,
    offender: PlayerId,
    amount: i32,
) -> i32 {
    let amount = if signed_grievance_balance(game, offender, victim) > 0 {
        amount * 25 / 100
    } else {
        amount
    };
    amount * sympathy_percent(game, recipient, victim) / 100
}

pub fn add_grievances(
    game: &mut Game,
    victim: PlayerId,
    offender: PlayerId,
    amount: i32,
    reason: &str,
) {
    let sympathizers: Vec<_> = game
        .players
        .iter()
        .filter(|(id, p)| {
            *id != victim && *id != offender && p.alive && p.kind == PlayerKind::Major
        })
        .filter_map(|(id, _)| {
            let percent = sympathy_percent(game, id, victim);
            (percent > 0).then_some((id, (i64::from(amount) * i64::from(percent) / 100) as i32))
        })
        .collect();
    add_direct_grievances(game, victim, offender, amount, reason);
    for (player, points) in sympathizers {
        add_direct_grievances(
            game,
            player,
            offender,
            points,
            "transgression against friend or ally",
        );
    }
}

fn sympathy_percent(game: &Game, recipient: PlayerId, victim: PlayerId) -> i32 {
    let relation = game.diplomacy.relation(recipient, victim);
    if relation.is_some_and(|r| r.alliance) {
        50
    } else if relation.is_some_and(|r| r.friendship) {
        25
    } else {
        0
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiplomaticIncident {
    pub offender: PlayerId,
    pub victim: PlayerId,
    pub kind: PromiseKind,
    pub turn: u32,
}
pub fn record_diplomatic_incident(
    game: &mut Game,
    offender: PlayerId,
    victim: PlayerId,
    kind: PromiseKind,
) {
    if offender == victim {
        return;
    }
    game.systems.diplomacy.incidents.push(DiplomaticIncident {
        offender,
        victim,
        kind,
        turn: game.turn,
    });
    record_promise_offense(game, offender, victim, kind);
}
pub(super) fn mission_available(
    gold: i32,
    has_diplomatic_service: bool,
    existing: Option<&DiplomaticMission>,
    embassy: bool,
) -> bool {
    i64::from(gold) >= mission_terms(embassy).mission_fee()
        && (!embassy || has_diplomatic_service)
        && existing.is_none_or(|mission| embassy && !mission.embassy)
}

fn mission_terms(embassy: bool) -> Terms {
    Terms {
        delegation: !embassy,
        embassy,
        ..Terms::default()
    }
}

pub(super) fn validate_mission(
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
    embassy: bool,
) -> Result<(), String> {
    if !contact(game, actor, target)
        || crate::systems::is_at_war(game, actor, target)
        || game
            .players
            .get(target)
            .is_none_or(|p| p.kind != PlayerKind::Major)
    {
        return Err("peaceful major contact required".into());
    }
    if super::treaties::has_active_denouncement(game, actor, target) {
        return Err("missions unavailable while denounced".into());
    }
    let p = game.players.get(actor).unwrap();
    if !mission_available(
        p.gold.spendable_cents(),
        p.civics.contains("diplomatic_service"),
        game.systems
            .diplomacy
            .missions
            .get(&directed_key(actor, target)),
        embassy,
    ) {
        return Err("mission unavailable or unaffordable".into());
    }
    Ok(())
}

pub(crate) struct MissionProposal {
    offer: OfferProposal,
    embassy: bool,
}

impl MissionProposal {
    pub(crate) fn prepare(
        game: &Game,
        proposer: PlayerId,
        target: PlayerId,
        embassy: bool,
    ) -> Result<Self, String> {
        require_diplomatic_actor_kind(diplomatic_actor(game, proposer)?, false)?;
        require_no_pending_offer(game, proposer, target)?;
        validate_mission(game, proposer, target, embassy)?;
        Ok(Self {
            offer: OfferProposal {
                proposer,
                target,
                duration: negotiated_deal_duration(crate::environment::speed_percent(game)).max,
                expires: proposed_offer_expiry(game.turn)?,
                alliance_renewal: None,
            },
            embassy,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        self.offer
            .apply(rules, game, mission_terms(self.embassy), Terms::default())
    }
}
const PROMISE_FAVOR: i32 = 30;
const PROMISE_TURNS: u32 = 30;

/// Victim-redacted incident lists preserve pair-local ordinals.
pub(super) fn assess_promise_request<'a>(
    turn: u32,
    actor: PlayerId,
    target: PlayerId,
    kind: PromiseKind,
    incidents: &[DiplomaticIncident],
    promises: impl Iterator<Item = &'a Promise>,
) -> Result<(u32, u32), &'static str> {
    let occurrence = incidents
        .iter()
        .filter(|i| i.offender == target && i.victim == actor && i.kind == kind)
        .count();
    let occurrence = u32::try_from(occurrence).map_err(|_| "too many diplomatic incidents")?;
    if occurrence == 0 {
        return Err("promise requires an observed prior incident");
    }
    let mut latest_resolved = None;
    let mut already_requested = false;
    for promise in promises.filter(|p| p.by == target && p.to == actor && p.kind == kind) {
        if promise.accepted.is_some() {
            latest_resolved = Some(promise);
        } else if promise.expires > turn {
            return Err("promise request already pending or accepted");
        }
        already_requested |= promise.source_occurrence >= occurrence;
    }
    if latest_resolved.is_some_and(|p| p.expires > turn && p.accepted == Some(true)) {
        return Err("promise request already pending or accepted");
    }
    if already_requested {
        return Err("this incident already prompted a promise request");
    }
    let expires = turn
        .checked_add(PROMISE_TURNS)
        .ok_or("promise expiry exceeds the supported turn range")?;
    Ok((occurrence, expires))
}

pub(crate) struct PromiseRequest(Promise);

impl PromiseRequest {
    pub(crate) fn prepare(
        game: &Game,
        actor: PlayerId,
        target: PlayerId,
        kind: PromiseKind,
    ) -> Result<Self, String> {
        let requester = diplomatic_actor(game, actor)?;
        require_diplomatic_actor_kind(requester, false)?;
        if !contact(game, actor, target)
            || is_at_war(game, actor, target)
            || requester.diplomatic_favor < PROMISE_FAVOR
        {
            return Err("promise request unavailable (30 favor required)".into());
        }
        let diplomacy = &game.systems.diplomacy;
        let (source_occurrence, expires) = assess_promise_request(
            game.turn,
            actor,
            target,
            kind,
            &diplomacy.incidents,
            diplomacy.promises.iter(),
        )?;
        Ok(Self(Promise {
            by: target,
            to: actor,
            kind,
            requested: game.turn,
            source_occurrence,
            expires,
            accepted: None,
            accepted_turn: None,
            broken: None,
            offenses: 0,
            refunded: false,
        }))
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        game.players.get_mut(self.0.to).unwrap().diplomatic_favor -= PROMISE_FAVOR;
        game.systems.diplomacy.promises.push(self.0);
        let mut events = Vec::new();
        finish_action(rules, game, &mut events);
        events
    }
}

pub(crate) struct PromiseResponse {
    index: usize,
    requester: PlayerId,
    responder: PlayerId,
    outcome: PromiseResponseOutcome,
}

enum PromiseResponseOutcome {
    Accepted { turn: u32, expires: u32 },
    Refused,
}

impl PromiseResponse {
    pub(crate) fn prepare(
        game: &Game,
        actor: PlayerId,
        index: u32,
        accept: bool,
    ) -> Result<Self, String> {
        require_diplomatic_actor_kind(diplomatic_actor(game, actor)?, false)?;
        let index = index as usize;
        let promise = game
            .systems
            .diplomacy
            .promises
            .get(index)
            .filter(|p| p.pending_for(actor, game.turn) && game.players.get(p.to).is_some())
            .ok_or("no pending promise request")?;
        let outcome = if accept {
            PromiseResponseOutcome::Accepted {
                turn: game.turn,
                expires: game.turn.saturating_add(PROMISE_TURNS),
            }
        } else {
            PromiseResponseOutcome::Refused
        };
        Ok(Self {
            index,
            requester: promise.to,
            responder: promise.by,
            outcome,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let promise = &mut game.systems.diplomacy.promises[self.index];
        match self.outcome {
            PromiseResponseOutcome::Accepted { turn, expires } => {
                promise.accepted = Some(true);
                promise.accepted_turn = Some(turn);
                promise.expires = expires;
                crate::congress::add_favor(game, self.responder, PROMISE_FAVOR);
            }
            PromiseResponseOutcome::Refused => {
                promise.accepted = Some(false);
                refund_promise_favor(game, self.requester);
                add_grievances(game, self.requester, self.responder, 25, "promise refused");
            }
        }
        let mut events = Vec::new();
        finish_action(rules, game, &mut events);
        events
    }
}

fn refund_promise_favor(game: &mut Game, requester: PlayerId) {
    if let Some(player) = game.players.get_mut(requester) {
        player.diplomatic_favor = player.diplomatic_favor.saturating_add(PROMISE_FAVOR);
    }
}

/// Gameplay systems call this after an actual transgression, never as a policy choice.
pub fn record_promise_offense(
    game: &mut Game,
    offender: PlayerId,
    victim: PlayerId,
    kind: PromiseKind,
) {
    // New pending rows do not supersede resolved undertakings. The latest resolved
    // row supersedes older history even after its own expiry; never revive an old row.
    let index = effective_promise(&game.systems.diplomacy.promises, offender, victim, kind);
    let Some(index) = index else {
        return;
    };
    let p = &mut game.systems.diplomacy.promises[index];
    if p.expires <= game.turn {
        return;
    }
    let amount = if p.accepted == Some(true) {
        if p.kind == PromiseKind::MoveTroops
            && p.accepted_turn.unwrap_or(p.requested).saturating_add(10) > game.turn
        {
            return;
        }
        p.broken = Some(game.turn);
        if p.offenses == 0 { 100 } else { 25 }
    } else {
        25
    };
    p.offenses = p.offenses.saturating_add(1);
    add_grievances(game, victim, offender, amount, "promise transgression");
}
fn effective_promise(
    promises: &[Promise],
    offender: PlayerId,
    victim: PlayerId,
    kind: PromiseKind,
) -> Option<usize> {
    promises
        .iter()
        .rposition(|p| p.by == offender && p.to == victim && p.kind == kind && p.accepted.is_some())
}

pub fn record_conversion(game: &mut Game, converter: PlayerId, city: CityId) {
    if let Some(c) = game.cities.get(city) {
        let victim = c.owner;
        if victim != converter {
            game.systems.diplomacy.conversions.push(Conversion {
                by: converter,
                victim,
                city,
                turn: game.turn,
            });
            record_diplomatic_incident(game, converter, victim, PromiseKind::StopConverting);
        }
    }
}
pub fn diplomatic_visibility(game: &Game, observer: PlayerId, target: PlayerId) -> i32 {
    if observer == target {
        return 4;
    }
    let p = game.players.get(observer);
    let war = crate::systems::is_at_war(game, observer, target);
    let mission = (!war
        && game
            .systems
            .diplomacy
            .missions
            .contains_key(&directed_key(observer, target))) as i32;
    let trade = (!war
        && game.trade_routes.iter().any(|(_, r)| {
            r.owner == observer
                && game
                    .cities
                    .get(r.destination)
                    .is_some_and(|c| c.owner == target)
        })) as i32;
    let alliance_or_listening_post = if alliance(game, observer, target).is_some() {
        1
    } else {
        crate::espionage::diplomatic_visibility(game, observer, target)
    };
    (mission
        + crate::culture::empire_bonus(
            game,
            observer,
            crate::culture::EmpireBonusKind::DiplomaticVisibility,
        )
        + crate::civilization::complete::visibility_bonus(game, observer, target)
        + trade
        + p.is_some_and(|p| p.technologies.contains("printing")) as i32
        + alliance_or_listening_post)
        .min(4)
}
pub fn visibility_combat_bonus(game: &Game, actor: PlayerId, target: PlayerId) -> i32 {
    crate::civilization::complete::visibility_strength_multiplier(game, actor)
        * (diplomatic_visibility(game, actor, target) - diplomatic_visibility(game, target, actor))
            .max(0)
}
pub(crate) enum WearinessSource {
    Combat { lost: bool },
    CityCenterCombat,
    NuclearLaunch,
    NuclearCasualty,
}

pub(crate) enum BattleLocation {
    Plot(PlotId),
    CityCenter {
        /// Where the attack lands, including when the City Center fires on a unit.
        target_plot: PlotId,
        city_owner: PlayerId,
    },
}

pub(crate) enum BattleParticipant {
    Unit { owner: PlayerId, killed: bool },
    District(PlayerId),
    Location(PlayerId),
}

impl BattleParticipant {
    fn owner(&self) -> PlayerId {
        match *self {
            Self::Unit { owner, .. } | Self::District(owner) | Self::Location(owner) => owner,
        }
    }

    fn factor(&self, game: &Game, territory: Option<PlayerId>) -> (i64, bool) {
        let Self::Unit { owner, killed } = *self else {
            return (2, false);
        };
        let domestic = territory.is_some_and(|territory| {
            territory == owner || alliance(game, owner, territory).is_some()
        });
        (2 - i64::from(domestic) + 3 * i64::from(killed), domestic)
    }
}

/// The stock battle result uses the original participants and the battle plot's final owner.
pub(crate) fn record_stock_battle(
    rules: &Ruleset,
    game: &mut Game,
    target_plot: PlotId,
    attacker: BattleParticipant,
    defender: BattleParticipant,
    wmd: bool,
) {
    let a = attacker.owner();
    let d = defender.owner();
    if rules.id != crate::content::STOCK_RULESET_ID
        || a == d
        || [a, d].into_iter().any(|owner| {
            game.players
                .get(owner)
                .is_none_or(|player| player.kind != PlayerKind::Major)
        })
        || matches!(
            (&attacker, &defender),
            (
                BattleParticipant::District(_),
                BattleParticipant::District(_)
            )
        )
    {
        return;
    }
    let war_type = stock_weariness_war_type(game, a, d);
    let era_points = match game.world.era {
        Era::Ancient => 0,
        Era::Classical => 6,
        Era::Medieval => 12,
        Era::Renaissance => 18,
        Era::Industrial | Era::Modern | Era::Atomic | Era::Information | Era::Future => 24,
    };
    let attacker_base = 16 + era_points * capped_war_type(game, a, war_type) / 100;
    let defender_base = 16 - capped_war_type(game, d, war_type);
    let territory = game.board.get(target_plot).and_then(|tile| tile.owner);
    for (participant, opponent, base, launch_factor) in [
        (&attacker, d, attacker_base, if wmd { 10 } else { 0 }),
        (&defender, a, defender_base, 0),
    ] {
        let actor = participant.owner();
        let (factor, domestic) = participant.factor(game, territory);
        let (modifiers, home_immune) = weariness_modifiers(rules, game, actor, opponent);
        let modifier = 100 + modifiers + stock_leader_weariness_modifier(game, actor, opponent)
            - 100 * i64::from(domestic && home_immune);
        let numerator = base * (factor + launch_factor) * modifier;
        if modifier > 0 && numerator >= 100 {
            let points = (numerator / 100).min(i64::from(i32::MAX)) as i32;
            add_weariness(game, actor, opponent, points, Some(target_plot));
        }
    }
}

fn stock_weariness_war_type(game: &Game, a: PlayerId, b: PlayerId) -> i64 {
    if !is_at_war(game, a, b) {
        return 0;
    }
    game.systems
        .diplomacy
        .wars
        .get(&Diplomacy::key(a, b))
        .map_or(0, |war| match war.kind {
            WarKind::CasusBelli => i64::from(war_declaration_grievances(war.casus_belli)),
            WarKind::Joint => 100,
            WarKind::Nuclear => 150,
            WarKind::DefensivePact
            | WarKind::Suzerain
            | WarKind::Emergency
            | WarKind::Obligation => 0,
        })
}

fn capped_war_type(game: &Game, owner: PlayerId, percent: i64) -> i64 {
    if game
        .players
        .get(owner)
        .is_some_and(|player| player.leader == "cyrus")
    {
        percent.min(100)
    } else {
        percent
    }
}

fn stock_leader_weariness_modifier(game: &Game, actor: PlayerId, opponent: PlayerId) -> i64 {
    let has_leader = |owner, leader| {
        game.players
            .get(owner)
            .is_some_and(|player| player.leader == leader)
    };
    100 * (i64::from(has_leader(opponent, "gandhi")) - i64::from(has_leader(actor, "alexander")))
}

pub(crate) fn record_battle(
    rules: &Ruleset,
    game: &mut Game,
    attacker: PlayerId,
    defender: PlayerId,
    location: BattleLocation,
    attacker_lost: bool,
    defender_lost: bool,
) {
    if rules.id == crate::content::STOCK_RULESET_ID {
        return;
    }
    let (plot, city_owner) = match location {
        BattleLocation::Plot(plot) => (plot, None),
        BattleLocation::CityCenter {
            target_plot,
            city_owner,
        } => (target_plot, Some(city_owner)),
    };
    for (actor, opponent, lost) in [
        (attacker, defender, attacker_lost),
        (defender, attacker, defender_lost),
    ] {
        let source = if city_owner == Some(actor) {
            WearinessSource::CityCenterCombat
        } else {
            WearinessSource::Combat { lost }
        };
        record_weariness_at(rules, game, actor, opponent, plot, source);
    }
}

pub(crate) fn record_weariness_at(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    opponent: PlayerId,
    plot: PlotId,
    source: WearinessSource,
) {
    if rules.id == crate::content::STOCK_RULESET_ID {
        return;
    }
    let territory = game.board.get(plot).and_then(|p| p.owner);
    record_weariness(
        rules,
        game,
        actor,
        opponent,
        territory != Some(actor),
        source,
        Some(plot),
    );
}

pub fn record_combat(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    opponent: PlayerId,
    foreign: bool,
    lost: bool,
) {
    record_weariness(
        rules,
        game,
        actor,
        opponent,
        foreign,
        WearinessSource::Combat { lost },
        None,
    );
}

fn record_weariness(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    opponent: PlayerId,
    foreign: bool,
    source: WearinessSource,
    plot: Option<PlotId>,
) {
    if !crate::systems::is_at_war(game, actor, opponent) {
        return;
    }
    if game
        .players
        .get(opponent)
        .is_none_or(|p| p.kind != PlayerKind::Major)
    {
        return;
    }
    let (modifier, home_immune) = weariness_modifiers(rules, game, actor, opponent);
    if !foreign && home_immune {
        return;
    }
    let era = (game.world.era as usize).min(4);
    let surprise = game
        .systems
        .diplomacy
        .wars
        .get(&Diplomacy::key(actor, opponent))
        .is_some_and(|w| w.casus_belli == CasusBelli::Surprise);
    let base = if surprise {
        [16, 25, 34, 43, 52][era]
    } else {
        [16, 22, 28, 34, 40][era]
    };
    let territory_factor = if foreign { 2 } else { 1 };
    let factor = match source {
        WearinessSource::Combat { lost } => territory_factor + if lost { 3 } else { 0 },
        WearinessSource::CityCenterCombat => 2,
        WearinessSource::NuclearLaunch => 12,
        // The Civilopedia describes heavier losses without giving a numeric bonus.
        WearinessSource::NuclearCasualty => territory_factor + 4,
    };
    let points = base
        * factor
        * i64::from(crate::civilization::complete::weariness_percent(
            game, actor, opponent,
        ))
        / 100
        * (100 + modifier).max(0)
        / 100;
    if points == 0 {
        return;
    }
    add_weariness(
        game,
        actor,
        opponent,
        points.min(i64::from(i32::MAX)) as i32,
        plot,
    );
}

fn weariness_modifiers(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    opponent: PlayerId,
) -> (i64, bool) {
    let mut modifier = 0;
    let mut home_immune = false;
    for effect in crate::ordinary_content::active_policy_effects(rules, game, actor) {
        match effect {
            crate::ordinary_content::PolicyEffect::HomeWarWearinessImmune => home_immune = true,
            crate::ordinary_content::PolicyEffect::WarWeariness(percent) => {
                modifier += i64::from(*percent);
            }
            _ => {}
        }
    }
    modifier += crate::government::abilities(rules, game, actor)
        .map_or(0, |ability| i64::from(ability.war_weariness_percent));
    modifier += i64::from(crate::congress::emergency_weariness_percent(
        game, actor, opponent,
    ));
    modifier -= i64::from(crate::culture::empire_bonus(
        game,
        actor,
        crate::culture::EmpireBonusKind::WarWearinessReduction,
    ));
    (modifier, home_immune)
}

fn add_weariness(
    game: &mut Game,
    actor: PlayerId,
    opponent: PlayerId,
    points: i32,
    plot: Option<PlotId>,
) {
    let state = &mut game.systems.diplomacy;
    let balance = state
        .weariness_by_war
        .entry(directed_key(actor, opponent))
        .or_default();
    *balance = balance.saturating_add(points);
    refresh_war_weariness_total(state, actor);
    if let Some(plot) = plot {
        state.weariness_battle_plots.insert(actor, plot);
    }
}

fn weariness_balances(
    state: &State,
    owner: PlayerId,
) -> impl Iterator<Item = (PlayerId, i32)> + '_ {
    state
        .weariness_by_war
        .range(directed_key(owner, PlayerId(0))..=directed_key(owner, PlayerId(u32::MAX)))
        .map(|(&key, &points)| (PlayerId(key as u32), points))
}

fn refresh_war_weariness_total(state: &mut State, owner: PlayerId) {
    let total = weariness_balances(state, owner)
        .map(|(_, points)| points)
        .fold(0_i32, i32::saturating_add);
    state.weariness.insert(owner, total);
    if total == 0 {
        state.weariness_battle_plots.remove(&owner);
    }
}

pub(super) fn reduce_war_weariness(
    game: &mut Game,
    owner: PlayerId,
    opponent: PlayerId,
    amount: i32,
) {
    let state = &mut game.systems.diplomacy;
    let key = directed_key(owner, opponent);
    if let Some(points) = state.weariness_by_war.get_mut(&key) {
        *points = points.saturating_sub(amount).max(0);
        if *points == 0 {
            state.weariness_by_war.remove(&key);
        }
        refresh_war_weariness_total(state, owner);
    }
}

fn decay_authored_grievances(rules: &Ruleset, game: &mut Game) {
    let mut decay = BTreeMap::new();
    for g in &game.systems.diplomacy.grievances {
        // A defeated player's historical war relation can outlast its participation.
        let active_war = [g.victim, g.offender]
            .iter()
            .all(|&id| game.players.get(id).is_some_and(|p| p.alive))
            && crate::systems::is_at_war(game, g.victim, g.offender);
        if !active_war && !crate::ordinary_content::grievances_do_not_decay(rules, game, g.offender)
        {
            let occupation = |owner, founder| {
                if crate::capital::domination_city(game, founder)
                    .and_then(|city| game.cities.get(city))
                    .is_some_and(|city| city.owner == owner)
                {
                    3
                } else {
                    i32::from(
                        game.cities
                            .iter()
                            .any(|(_, city)| city.owner == owner && city.founder == founder),
                    )
                }
            };
            let rate = 10 - game.world.era as i32 - occupation(g.offender, g.victim)
                + occupation(g.victim, g.offender)
                + ibrahim_grievance_decay(game, g.offender, g.victim);
            decay
                .entry(directed_key(g.victim, g.offender))
                .or_insert(rate.max(0));
        }
    }
    for g in &mut game.systems.diplomacy.grievances {
        if let Some(left) = decay.get_mut(&directed_key(g.victim, g.offender)) {
            let d = (*left).min(g.remaining);
            g.remaining -= d;
            *left -= d;
        }
    }
}

fn stock_occupation_pairs(game: &Game) -> impl Iterator<Item = (PlayerId, PlayerId)> + '_ {
    let state = &game.systems.diplomacy;
    game.cities.iter().filter_map(move |(id, city)| {
        if !city.occupied {
            return None;
        }
        let previous = city.owner_before_occupation.or_else(|| {
            state
                .occupations
                .get(&id)
                .filter(|occupation| occupation.occupier == city.owner)
                .map(|occupation| occupation.victim)
        })?;
        (city.owner != previous).then_some((city.owner, previous))
    })
}

pub(super) fn has_stock_occupation(game: &Game, occupier: PlayerId, previous: PlayerId) -> bool {
    game.systems
        .diplomacy
        .grievance_occupations
        .as_ref()
        .map_or_else(
            || stock_occupation_pairs(game).any(|pair| pair == (occupier, previous)),
            |occupations| occupations.contains(&directed_key(occupier, previous)),
        )
}

pub(crate) fn preserve_stock_grievance_occupations(game: &mut Game) {
    if game.ruleset_id == crate::content::STOCK_RULESET_ID
        && game.systems.diplomacy.grievance_occupations.is_none()
    {
        let pairs = stock_occupation_pairs(game)
            .map(|(occupier, previous)| directed_key(occupier, previous))
            .collect();
        game.systems.diplomacy.grievance_occupations = Some(pairs);
    }
}

pub(crate) fn refresh_stock_grievance_occupation(
    game: &mut Game,
    occupier: PlayerId,
    other: PlayerId,
) {
    if game.ruleset_id != crate::content::STOCK_RULESET_ID || occupier == other {
        return;
    }
    let occupied = stock_occupation_pairs(game).any(|pair| pair == (occupier, other));
    set_stock_grievance_occupation(game, occupier, other, occupied);
}

pub(super) fn set_stock_grievance_occupation(
    game: &mut Game,
    occupier: PlayerId,
    other: PlayerId,
    occupied: bool,
) {
    if game.ruleset_id != crate::content::STOCK_RULESET_ID || occupier == other {
        return;
    }
    preserve_stock_grievance_occupations(game);
    let occupations = game
        .systems
        .diplomacy
        .grievance_occupations
        .as_mut()
        .unwrap();
    let key = directed_key(occupier, other);
    if occupied {
        occupations.insert(key);
    } else {
        occupations.remove(&key);
    }
}

fn decay_stock_grievances(rules: &Ruleset, game: &mut Game) {
    let majors: Vec<_> = game
        .players
        .iter()
        .filter_map(|(id, player)| (player.kind == PlayerKind::Major).then_some(id))
        .collect();
    let state = &game.systems.diplomacy;
    let legacy = legacy_grievance_totals(state);
    let mut occupations: BTreeMap<u64, i64> = match &state.grievance_occupations {
        Some(occupations) => occupations.iter().map(|&key| (key, 1)).collect(),
        None => stock_occupation_pairs(game)
            .map(|(occupier, previous)| (directed_key(occupier, previous), 1))
            .collect(),
    };
    for &major in &majors {
        if let Some(city) =
            crate::capital::domination_city(game, major).and_then(|id| game.cities.get(id))
            && city.founder == major
            && city.owner != major
        {
            occupations.insert(directed_key(city.owner, major), 3);
        }
    }

    let mut updates = Vec::new();
    for (index, &first) in majors.iter().enumerate() {
        for &second in &majors[index + 1..] {
            if crate::systems::is_at_war(game, first, second)
                || (!game.players.get(first).unwrap().met.contains(&second)
                    && !game.players.get(second).unwrap().met.contains(&first))
            {
                continue;
            }
            let key = Diplomacy::key(first, second);
            let old = state
                .grievance_balances
                .get(&key)
                .copied()
                .unwrap_or_else(|| {
                    GrievanceBalance::from_signed(
                        legacy.get(&key).copied().unwrap_or_default(),
                        first,
                        second,
                    )
                });
            let holder = old.holder.unwrap_or(first);
            let offender = if holder == first { second } else { first };
            let decay_blocker = if old.holder.is_some() {
                offender
            } else {
                first
            };
            if crate::ordinary_content::grievances_do_not_decay(rules, game, decay_blocker) {
                continue;
            }
            let era_decay = if old.amount == 0 {
                0
            } else {
                10 - game.world.era as i64
            };
            let held = |owner, previous| {
                occupations
                    .get(&directed_key(owner, previous))
                    .copied()
                    .unwrap_or(0)
            };
            let mut delta = held(offender, holder) - held(holder, offender) - era_decay;
            if let Some(holder) = old.holder {
                delta -= i64::from(ibrahim_grievance_decay(game, offender, holder));
                if matches!(
                    agendas::historical_agenda(&game.players.get(holder).unwrap().leader),
                    Some(
                        HistoricalAgenda::WithYourShieldOrOnIt | HistoricalAgenda::ShortLifeOfGlory
                    )
                ) {
                    delta *= 2;
                }
            }
            let amount = old.amount.saturating_add(delta).max(0);
            let balance = GrievanceBalance {
                amount,
                holder: old.holder.filter(|_| amount > 0),
            };
            if balance != old || legacy.contains_key(&key) {
                updates.push((key, balance));
            }
        }
    }
    game.systems.diplomacy.grievance_balances.extend(updates);
}

pub(super) fn advance_negotiation(rules: &Ruleset, game: &mut Game) {
    let refunds: Vec<_> = game
        .systems
        .diplomacy
        .promises
        .iter_mut()
        .filter(|p| p.expires <= game.turn && p.accepted.is_none() && !p.refunded)
        .map(|p| {
            p.refunded = true;
            p.to
        })
        .collect();
    for player in refunds {
        refund_promise_favor(game, player);
    }
    for offer in &mut game.systems.diplomacy.offers {
        if !offer.resolved && offer.expires <= game.turn {
            offer.resolved = true;
            offer.outcome = Some(OfferOutcome::Expired);
        }
    }
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    if !stock {
        decay_authored_grievances(rules, game);
    }
    // Batch the latest resolved troop undertaking per directional pair. Select
    // before checking expiry so expired newer rows never revive older history.
    let promises = &game.systems.diplomacy.promises;
    let mut latest_troops = BTreeMap::new();
    for (index, promise) in promises.iter().enumerate() {
        if promise.kind == PromiseKind::MoveTroops && promise.accepted.is_some() {
            latest_troops.insert((promise.by, promise.to), index);
        }
    }
    // Pair order differs from history order; preserve the original callback order.
    let mut selected: Vec<_> = latest_troops.into_values().collect();
    selected.sort_unstable();
    let lingering: Vec<_> = selected
        .into_iter()
        .map(|index| &promises[index])
        .filter(|p| {
            p.accepted == Some(true)
                && p.broken.is_none()
                && p.expires > game.turn
                && p.accepted_turn.unwrap_or(p.requested).saturating_add(10) <= game.turn
        })
        .filter(|p| {
            game.units.iter().any(|(_, u)| {
                u.owner == p.by
                    && rules
                        .units
                        .get(u.kind.as_str())
                        .is_some_and(|d| d.melee > 0 || d.ranged > 0 || d.bombard > 0)
                    && game
                        .players
                        .get(p.to)
                        .is_some_and(|v| v.visible.contains(&u.plot))
                    && game
                        .board
                        .neighbors(u.plot)
                        .into_iter()
                        .chain([u.plot])
                        .any(|plot| game.board.get(plot).is_some_and(|t| t.owner == Some(p.to)))
            })
        })
        .map(|p| (p.by, p.to))
        .collect();
    for (offender, victim) in lingering {
        record_promise_offense(game, offender, victim, PromiseKind::MoveTroops);
    }
    if stock {
        decay_stock_grievances(rules, game);
    }
}
/// The capture facts disclosed to a participant or a recipient of matching Gossip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ConquestReport {
    pub city: CityId,
    pub conqueror: PlayerId,
    pub victim: PlayerId,
    pub founder: PlayerId,
    pub turn: u32,
}

/// Gossip received by the active player.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct GossipReport<'g> {
    pub turn: u32,
    pub subject: PlayerId,
    pub kind: &'g GossipKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum GossipKind {
    CityCaptured {
        city: CityId,
        previous_owner: PlayerId,
    },
    WarDeclared {
        target: PlayerId,
    },
    Peace {
        target: PlayerId,
    },
    Alliance {
        target: PlayerId,
        kind: AllianceKind,
    },
    CityFounded {
        city: CityId,
    },
    Research {
        key: String,
        civic: bool,
    },
    Wonder {
        city: CityId,
        kind: String,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Gossip {
    pub turn: u32,
    pub subject: PlayerId,
    pub kind: GossipKind,
    pub recipients: std::collections::BTreeSet<PlayerId>,
}
/// Capture recipients at occurrence, so later visibility cannot reveal past secrets.
pub fn record_gossip(
    game: &mut Game,
    subject: PlayerId,
    kind: GossipKind,
    minimum_visibility: i32,
) {
    let recipients = game
        .players
        .iter()
        .filter(|(id, p)| {
            *id == subject
                || p.met.contains(&subject)
                    && diplomatic_visibility(game, *id, subject) >= minimum_visibility
        })
        .map(|(id, _)| id)
        .collect();
    game.systems.diplomacy.gossip.push(Gossip {
        turn: game.turn,
        subject,
        kind,
        recipients,
    });
}
/// The city's share of its current owner's last published War Weariness penalty.
pub fn war_weariness_city_amenities(game: &Game, city: CityId) -> i32 {
    -game
        .systems
        .diplomacy
        .weariness_city_losses
        .get(&city)
        .copied()
        .unwrap_or(0)
}

/// The last published total Amenity penalty across the actor's cities.
pub fn war_weariness_amenities(game: &Game, actor: PlayerId) -> i32 {
    game.players.get(actor).map_or(0, |player| {
        player
            .cities
            .iter()
            .map(|&city| war_weariness_city_amenities(game, city))
            .fold(0, i32::saturating_add)
    })
}

/// Decay directed balances and publish losses before the owner's cities settle.
pub fn settle_war_weariness(game: &mut Game, owner: PlayerId) -> bool {
    let Some(player) = game.players.get(owner).filter(|player| player.alive) else {
        return false;
    };
    let mut opponents = BTreeMap::new();
    let mut decayed = Vec::new();
    for (opponent, points) in weariness_balances(&game.systems.diplomacy, owner) {
        if points <= 0
            || !game
                .players
                .get(opponent)
                .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
        {
            continue;
        }
        let at_war = crate::systems::is_at_war(game, owner, opponent);
        let points = if player.met.contains(&opponent) {
            let points = (points - if at_war { 50 } else { 200 }).max(0);
            decayed.push((directed_key(owner, opponent), points));
            points
        } else {
            points
        };
        if points > 0 {
            opponents.insert(opponent, (points / 400, if at_war { 3 } else { 1 }));
        }
    }
    let state = &mut game.systems.diplomacy;
    if !decayed.is_empty() {
        for (key, points) in decayed {
            if points == 0 {
                state.weariness_by_war.remove(&key);
            } else {
                state.weariness_by_war.insert(key, points);
            }
        }
        refresh_war_weariness_total(state, owner);
    }
    if opponents.is_empty() && state.weariness_city_losses.is_empty() {
        return false;
    }

    let mut allocation = BTreeMap::new();
    if opponents.values().any(|&(remaining, _)| remaining > 0) {
        let mut cities: Vec<_> = player
            .cities
            .iter()
            .filter_map(|&id| game.cities.get(id).map(|city| (id, city)))
            .filter(|(_, city)| city.owner == owner && city.population > 0)
            .collect();
        // Equal populations follow the owner's live slot order. The native
        // sort can reorder ties in groups of more than 28 cities.
        cities.sort_by_key(|&(_, city)| std::cmp::Reverse(city.population));

        for &(id, city) in &cities {
            if let Some((remaining, extra)) = opponents.get_mut(&city.founder) {
                allocate_weariness(&mut allocation, id, city.population, *extra, remaining);
            }
        }
        let mut pooled = opponents
            .values()
            .map(|&(remaining, _)| remaining)
            .fold(0_i32, i32::saturating_add);
        for &(id, city) in &cities {
            if city.founder != owner && !opponents.contains_key(&city.founder) {
                allocate_weariness(&mut allocation, id, city.population, 1, &mut pooled);
            }
        }
        for &(id, city) in &cities {
            if city.founder == owner {
                allocate_weariness(&mut allocation, id, city.population, 0, &mut pooled);
            }
        }
    }

    let published = &mut state.weariness_city_losses;
    let mut changed = false;
    for &city in &player.cities {
        let loss = allocation.remove(&city);
        let previous = match loss {
            Some(loss) => published.insert(city, loss),
            None => published.remove(&city),
        };
        changed |= previous != loss;
    }
    changed
}

fn allocate_weariness(
    allocation: &mut BTreeMap<CityId, i32>,
    city: CityId,
    population: u32,
    extra: i32,
    remaining: &mut i32,
) {
    let capacity = crate::city_economy::amenity_demand(population).saturating_add(extra);
    let loss = (*remaining).min(capacity);
    if loss > 0 {
        allocation.insert(city, loss);
        *remaining -= loss;
    }
}

pub(super) fn validate_negotiation_state(game: &Game) -> Result<(), String> {
    let exists = |id| game.players.contains(id);
    let s = &game.systems.diplomacy;
    for c in &s.conquests {
        if c.conqueror == c.victim
            || [c.conqueror, c.victim, c.founder]
                .iter()
                .any(|&id| !exists(id))
            || c.city_state_observers.iter().any(|&id| {
                id == c.conqueror
                    || id == c.victim
                    || game
                        .players
                        .get(id)
                        .is_none_or(|p| p.kind != PlayerKind::Major)
            })
        {
            return Err("invalid conquest history".into());
        }
    }
    for (&key, a) in &s.alliances {
        if a.a == a.b || !exists(a.a) || !exists(a.b) || key != Diplomacy::key(a.a, a.b) {
            return Err("invalid alliance identity".into());
        }
    }
    for (&key, m) in &s.missions {
        if m.from == m.to || !exists(m.from) || !exists(m.to) || key != directed_key(m.from, m.to) {
            return Err("invalid diplomatic mission identity".into());
        }
    }
    for g in &s.grievances {
        if g.victim == g.offender
            || !exists(g.victim)
            || !exists(g.offender)
            || g.remaining < 0
                && (game.ruleset_id != crate::content::STOCK_RULESET_ID
                    || !s
                        .grievance_balances
                        .contains_key(&Diplomacy::key(g.victim, g.offender)))
        {
            return Err("invalid directional grievance".into());
        }
    }
    for (&key, balance) in &s.grievance_balances {
        let (first, second) = grievance_pair(key);
        if game.ruleset_id != crate::content::STOCK_RULESET_ID
            || first >= second
            || !exists(first)
            || !exists(second)
            || balance.amount < 0
            || balance
                .holder
                .is_some_and(|holder| holder != first && holder != second)
        {
            return Err("invalid bilateral grievance balance".into());
        }
    }
    if let Some(occupations) = &s.grievance_occupations {
        for &key in occupations {
            let (occupier, previous) = grievance_pair(key);
            if game.ruleset_id != crate::content::STOCK_RULESET_ID
                || occupier == previous
                || !exists(occupier)
                || !exists(previous)
            {
                return Err("invalid grievance occupation identity".into());
            }
        }
    }
    for (index, p) in s.promises.iter().enumerate() {
        let source = s
            .incidents
            .iter()
            .filter(|i| i.offender == p.by && i.victim == p.to && i.kind == p.kind)
            .nth(p.source_occurrence.saturating_sub(1) as usize);
        if p.source_occurrence == 0
            || source.is_none_or(|i| i.turn > p.requested)
            || s.promises[..index].iter().any(|old| {
                old.by == p.by
                    && old.to == p.to
                    && old.kind == p.kind
                    && (old.source_occurrence >= p.source_occurrence || old.requested > p.requested)
            })
            || p.accepted_turn
                .is_some_and(|t| p.accepted != Some(true) || t < p.requested || t > game.turn)
            || p.accepted == Some(true) && p.accepted_turn.is_none()
            || p.by == p.to
            || !exists(p.by)
            || !exists(p.to)
            || p.requested > game.turn
            || p.expires < p.requested
            || p.broken.is_some_and(|t| t < p.requested)
            || p.broken.is_some() && p.accepted != Some(true)
        {
            return Err("invalid promise history".into());
        }
    }
    for incident in &s.incidents {
        if incident.offender == incident.victim
            || !exists(incident.offender)
            || !exists(incident.victim)
            || incident.turn > game.turn
        {
            return Err("invalid diplomatic incident history".into());
        }
    }
    for (&key, &points) in &s.weariness_by_war {
        let owner = PlayerId((key >> 32) as u32);
        let opponent = PlayerId(key as u32);
        if points <= 0
            || owner == opponent
            || !exists(owner)
            || game
                .players
                .get(opponent)
                .is_none_or(|p| p.kind != PlayerKind::Major)
        {
            return Err("invalid directed war weariness balance".into());
        }
    }
    for (&city, &loss) in &s.weariness_city_losses {
        if loss <= 0 || !game.cities.contains(city) {
            return Err("invalid city war weariness loss".into());
        }
    }
    for v in s.weariness.values() {
        if *v < 0 {
            return Err("negative war weariness".into());
        }
    }
    for (&actor, &plot) in &s.weariness_battle_plots {
        if !exists(actor)
            || game.board.get(plot).is_none()
            || s.weariness.get(&actor).is_none_or(|&points| points == 0)
        {
            return Err("invalid war weariness battle location".into());
        }
    }
    Ok(())
}
/// Called once by the core semantic-event dispatcher; policy responses remain commands.
pub fn on_game_event(
    rules: &Ruleset,
    game: &mut Game,
    event: &crate::engine::GameEvent,
) -> Vec<String> {
    use crate::engine::GameEvent;
    let mut events = Vec::new();
    match event {
        GameEvent::CityFounded { actor, city } => {
            record_gossip(game, *actor, GossipKind::CityFounded { city: *city }, 1);
            if let Some(c) = game.cities.get(*city) {
                let plot = c.plot;
                let victims: std::collections::BTreeSet<_> = game
                    .cities
                    .iter()
                    .filter(|(_, c)| {
                        c.owner != *actor
                            && game.board.distance(plot, c.plot).is_some_and(|d| d <= 8)
                    })
                    .map(|(_, c)| c.owner)
                    .filter(|victim| {
                        game.players
                            .get(*victim)
                            .is_some_and(|p| p.visible.contains(&plot))
                    })
                    .collect();
                for victim in victims {
                    record_diplomatic_incident(game, *actor, victim, PromiseKind::StopSettling);
                }
            }
        }
        GameEvent::UnitMoved {
            actor, unit, to, ..
        } => {
            if game
                .units
                .get(*unit)
                .and_then(|u| rules.units.get(u.kind.as_str()))
                .is_some_and(|u| u.melee > 0 || u.ranged > 0 || u.bombard > 0)
            {
                let victims: std::collections::BTreeSet<_> = game
                    .board
                    .neighbors(*to)
                    .into_iter()
                    .chain([*to])
                    .filter_map(|p| game.board.get(p)?.owner)
                    .filter(|p| *p != *actor)
                    .collect();
                for victim in victims {
                    if game
                        .players
                        .get(victim)
                        .is_some_and(|p| p.visible.contains(to))
                        && game
                            .players
                            .get(*actor)
                            .is_some_and(|p| p.met.contains(&victim))
                    {
                        record_diplomatic_incident(game, *actor, victim, PromiseKind::MoveTroops);
                    }
                }
            }
        }
        GameEvent::CityCaptured {
            actor,
            city,
            previous_owner,
        } => {
            record_gossip(
                game,
                *actor,
                GossipKind::CityCaptured {
                    city: *city,
                    previous_owner: *previous_owner,
                },
                1,
            );
            record_city_capture(game, *actor, *city, *previous_owner);
            if game
                .players
                .get(*actor)
                .is_some_and(|p| p.kind != PlayerKind::Major)
                && game
                    .cities
                    .get(*city)
                    .is_some_and(|state| state.owner == *actor)
            {
                record_city_occupation(game, *actor, *city, *previous_owner);
            }
        }
        GameEvent::CityLiberated { actor, city } => record_city_liberation(game, *actor, *city),
        GameEvent::ResearchCompleted { actor, key, civic } => {
            record_gossip(
                game,
                *actor,
                GossipKind::Research {
                    key: key.clone(),
                    civic: *civic,
                },
                3,
            );
            if *civic {
                super::agendas::on_civic_completed(game, *actor, key);
            }
            if *civic
                && key == "early_empire"
                && game
                    .players
                    .get(*actor)
                    .is_some_and(|player| player.kind == PlayerKind::Major)
            {
                super::border_expulsion::relocate(
                    rules,
                    game,
                    super::border_expulsion::AccessLoss::EarlyEmpire(*actor),
                    &mut events,
                );
            }
        }
        GameEvent::ProductionCompleted {
            actor,
            city,
            item: Production::Wonder { kind, .. },
            ..
        } => record_gossip(
            game,
            *actor,
            GossipKind::Wonder {
                city: *city,
                kind: kind.as_str().to_owned(),
            },
            1,
        ),
        _ => {}
    }
    events
}
