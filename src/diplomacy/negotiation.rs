use super::*;

/// Receipt of an offer authorizes its response even before reciprocal map contact.
/// Asset eligibility remains deferred to acceptance; this grant reveals no inventory.
pub(super) fn pending_offer_response(game: &Game, actor: PlayerId, offer: &Offer) -> bool {
    offer.target == actor
        && !offer.resolved
        && offer.expires > game.turn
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
    pub remaining: i32,
    pub reason: String,
}
/// Outstanding directed balance, offset by transgressions in the opposite direction.
pub fn grievances(game: &Game, victim: PlayerId, offender: PlayerId) -> i32 {
    let sum = |a, b| {
        game.systems
            .diplomacy
            .grievances
            .iter()
            .filter(|g| g.victim == a && g.offender == b)
            .map(|g| i64::from(g.remaining))
            .sum::<i64>()
    };
    grievance_balance(sum(victim, offender), sum(offender, victim))
}

pub(super) fn grievance_balance(victim_total: i64, offender_total: i64) -> i32 {
    (victim_total - offender_total).clamp(0, i64::from(i32::MAX)) as i32
}

/// Approximate recurring Favor deduction from outstanding Grievances.
pub(crate) fn grievance_favor_penalty(game: &Game, offender: PlayerId) -> i32 {
    let total = game
        .players
        .iter()
        .filter(|(id, player)| *id != offender && player.alive && player.kind == PlayerKind::Major)
        .map(|(victim, _)| i64::from(grievances(game, victim, offender)))
        .sum::<i64>();
    if total < 200 {
        return 0;
    }
    (1 + (total - 200) / 50).min(10) as i32
}

fn append_grievances(
    game: &mut Game,
    victim: PlayerId,
    offender: PlayerId,
    mut amount: i32,
    reason: &str,
) {
    if victim == offender || amount <= 0 {
        return;
    }
    for old in &mut game.systems.diplomacy.grievances {
        if old.victim == offender && old.offender == victim {
            let offset = old.remaining.min(amount);
            old.remaining -= offset;
            amount -= offset;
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
pub(super) fn add_direct_grievances(
    game: &mut Game,
    victim: PlayerId,
    offender: PlayerId,
    amount: i32,
    reason: &str,
) {
    let percent = (100 + crate::congress::grievance_percent(game, offender, victim)).max(0);
    let adjusted = (i64::from(amount) * i64::from(percent) / 100).clamp(0, i64::from(i32::MAX));
    append_grievances(game, victim, offender, adjusted as i32, reason);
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
            let relation = game.diplomacy.relation(id, victim);
            let percent = if relation.is_some_and(|r| r.alliance) {
                50
            } else if relation.is_some_and(|r| r.friendship) {
                25
            } else {
                0
            };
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
        p.gold,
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
            .filter(|p| p.by == actor && p.accepted.is_none() && p.expires > game.turn)
            .filter(|p| p.to != actor && game.players.get(p.to).is_some())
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

pub(crate) fn record_battle(
    rules: &Ruleset,
    game: &mut Game,
    attacker: PlayerId,
    defender: PlayerId,
    location: BattleLocation,
    attacker_lost: bool,
    defender_lost: bool,
) {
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
    let mut policy_modifier = 0;
    let mut home_immune = false;
    for effect in crate::ordinary_content::active_policy_effects(rules, game, actor) {
        match effect {
            crate::ordinary_content::PolicyEffect::HomeWarWearinessImmune => home_immune = true,
            crate::ordinary_content::PolicyEffect::WarWeariness(percent) => {
                policy_modifier += percent;
            }
            _ => {}
        }
    }
    game.systems.diplomacy.battle_turn.insert(actor, game.turn);
    if !foreign && home_immune {
        return;
    }
    let government_modifier =
        crate::government::abilities(rules, game, actor).map_or(0, |a| a.war_weariness_percent);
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
    let points =
        base * factor * crate::civilization::complete::weariness_percent(game, actor, opponent)
            / 100
            * (100
                + government_modifier
                + policy_modifier
                + crate::congress::emergency_weariness_percent(game, actor, opponent)
                - crate::culture::empire_bonus(
                    game,
                    actor,
                    crate::culture::EmpireBonusKind::WarWearinessReduction,
                ))
            .max(0)
            / 100;
    let old = game
        .systems
        .diplomacy
        .weariness_by_war
        .iter()
        .filter(|(key, _)| (**key >> 32) as u32 == actor.0)
        .map(|(_, v)| *v)
        .max()
        .unwrap_or(0);
    *game
        .systems
        .diplomacy
        .weariness_by_war
        .entry(directed_key(actor, opponent))
        .or_default() += points;
    let new = game
        .systems
        .diplomacy
        .weariness_by_war
        .iter()
        .filter(|(key, _)| (**key >> 32) as u32 == actor.0)
        .map(|(_, v)| *v)
        .max()
        .unwrap_or(0);
    let state = &mut game.systems.diplomacy;
    *state.weariness.entry(actor).or_default() += new - old;
    if new > old
        && let Some(plot) = plot
    {
        state.weariness_battle_plots.insert(actor, plot);
    }
}
pub fn war_weariness_amenities(game: &Game, actor: PlayerId) -> i32 {
    -(game
        .systems
        .diplomacy
        .weariness
        .get(&actor)
        .copied()
        .unwrap_or(0)
        / 400)
}

pub(super) fn reduce_war_weariness(game: &mut Game, actor: PlayerId, amount: i32) {
    let state = &mut game.systems.diplomacy;
    if let Some(points) = state.weariness.get_mut(&actor) {
        *points = points.saturating_sub(amount).max(0);
        if *points == 0 {
            state.weariness_battle_plots.remove(&actor);
        }
    }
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
    // Only diplomatic wars delay peacetime decay. Barbarians and Free Cities
    // can be hostile even when there is no diplomatic war.
    let peace: Vec<_> = game
        .players
        .iter()
        .map(|(id, _)| {
            (
                id,
                !game.players.iter().any(|(other, player)| {
                    player.alive
                        && game
                            .diplomacy
                            .relation(id, other)
                            .is_some_and(|relation| relation.at_war)
                }),
            )
        })
        .collect();
    game.systems.diplomacy.weariness_by_war.clear();
    for (p, peace) in peace {
        let decay = if peace {
            200
        } else if game
            .systems
            .diplomacy
            .battle_turn
            .get(&p)
            .is_none_or(|&turn| turn.saturating_add(1) < game.turn)
        {
            50
        } else {
            0
        };
        reduce_war_weariness(game, p, decay);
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
                        .get(&u.kind)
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
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Observation {
    pub eligibility: DiplomacyEligibility,
    pub governors_citystates: GovernorCitystateObservation,
    pub conquests: Vec<Conquest>,
    pub offers: BTreeMap<u32, Offer>,
    pub treaties: Vec<Treaty>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gold_installments: BTreeMap<u32, GoldInstallments>,
    pub alliances: BTreeMap<u64, Alliance>,
    /// Derived progress for the same participant-owned alliance records.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub alliance_progress: BTreeMap<u64, AllianceProgress>,
    pub promises: BTreeMap<u32, Promise>,
    pub missions: Vec<DiplomaticMission>,
    pub grievances: Vec<Grievance>,
    pub weariness: i32,
    pub gossip: Vec<Gossip>,
}
pub fn observe(rules: &Ruleset, game: &Game, actor: PlayerId) -> Observation {
    let s = &game.systems.diplomacy;
    let alliances: BTreeMap<_, _> = s
        .alliances
        .iter()
        .filter(|(_, a)| a.partner(actor).is_some())
        .map(|(&key, a)| (key, a.clone()))
        .collect();
    let alliance_progress = alliances
        .iter()
        .map(|(&key, a)| (key, a.progress(game)))
        .collect();
    Observation {
        eligibility:observe_eligibility(rules,game,actor),
        governors_citystates: observe_governors_citystates(rules, game, actor),
        conquests: s
            .conquests
            .iter()
            .filter(|c| {
                c.conqueror == actor
                    || c.victim == actor
                    || s.gossip.iter().any(|g| {
                        g.recipients.contains(&actor) && g.subject==c.conqueror && g.turn==c.turn
                            && matches!(g.kind,GossipKind::CityCaptured{city,previous_owner} if city==c.city && previous_owner==c.victim)
                    })
            })
            .map(|conquest| {
                let mut visible = conquest.clone();
                visible.city_state_observers.clear();
                visible
            })
            .collect(),
        offers: s
            .offers
            .iter()
            .enumerate()
            .filter(|(_, o)| o.proposer == actor || o.target == actor)
            .map(|(i, o)| (i as u32, o.clone()))
            .collect(),
        treaties: s
            .treaties
            .iter()
            .filter(|t| t.from == actor || t.to == actor)
            .cloned()
            .collect(),
        gold_installments: s
            .treaties
            .iter()
            .filter(|t| t.from == actor || t.to == actor)
            .filter_map(|t| {
                s.gold_installments
                    .get(&t.agreement)
                    .map(|&gold| (t.agreement, gold))
            })
            .collect(),
        alliances,
        alliance_progress,
        promises: s
            .promises
            .iter()
            .enumerate()
            .filter(|(_, p)| p.by == actor || p.to == actor)
            .map(|(i, p)| (i as u32, p.clone()))
            .collect(),
        missions: s
            .missions
            .values()
            .filter(|m| m.from == actor || m.to == actor)
            .cloned()
            .collect(),
        grievances: s
            .grievances
            .iter()
            .filter(|g| g.victim == actor || g.offender == actor)
            .cloned()
            .collect(),
        weariness: s.weariness.get(&actor).copied().unwrap_or(0),
        gossip: s
            .gossip
            .iter()
            .filter(|g| g.recipients.contains(&actor))
            .map(|g| {
                let mut g = g.clone();
                g.recipients = [actor].into();
                g
            })
            .collect(),
    }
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
/// The city's share of its current owner's War Weariness penalty.
pub fn war_weariness_city_amenities(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    WarWeariness::new(game, c.owner).map_or(0, |weariness| weariness.for_city(city, c))
}

/// Shares War Weariness calculations when evaluating competing cities' Amenity balances.
pub(crate) fn war_weariness_for_cities(
    game: &Game,
    owner: PlayerId,
    city_count: usize,
) -> impl Fn(CityId, &City) -> i32 + '_ {
    let weariness = WarWeariness::new(game, owner);
    let allocation = weariness.as_ref().and_then(|weariness| {
        // Small groups can evaluate directly without allocating or sorting.
        const MIN_BATCH_CITIES: usize = 12;
        (city_count >= MIN_BATCH_CITIES && weariness.player.cities.len() >= MIN_BATCH_CITIES)
            .then(|| weariness.remaining_by_priority())
    });
    move |id, city| {
        weariness.as_ref().map_or(0, |weariness| {
            let Some(allocation) = &allocation else {
                return weariness.for_city(id, city);
            };
            let priority = weariness.priority(id, city);
            let ahead = allocation.partition_point(|&(other, _)| other < priority);
            let remaining = ahead
                .checked_sub(1)
                .map_or(weariness.remaining, |index| allocation[index].1);
            -remaining.min(war_weariness_cap(city))
        })
    }
}

type WarWearinessPriority = (bool, std::cmp::Reverse<u32>, u32, CityId);

struct WarWeariness<'a> {
    game: &'a Game,
    player: &'a Player,
    owner: PlayerId,
    battle: Option<PlotId>,
    remaining: i32,
}

impl<'a> WarWeariness<'a> {
    fn new(game: &'a Game, owner: PlayerId) -> Option<Self> {
        let remaining = -war_weariness_amenities(game, owner);
        if remaining <= 0 {
            return None;
        }
        Some(Self {
            game,
            player: game.players.get(owner)?,
            owner,
            battle: game
                .systems
                .diplomacy
                .weariness_battle_plots
                .get(&owner)
                .copied(),
            remaining,
        })
    }

    fn priority(&self, id: CityId, city: &City) -> WarWearinessPriority {
        (
            city.founder == city.owner,
            std::cmp::Reverse(city.population),
            self.battle
                .and_then(|plot| self.game.board.distance(city.plot, plot))
                .unwrap_or(u32::MAX),
            id,
        )
    }

    fn cities(&self) -> impl Iterator<Item = (CityId, &City)> + '_ {
        self.player.cities.iter().filter_map(|&id| {
            let city = self
                .game
                .cities
                .get(id)
                .filter(|city| city.owner == self.owner)?;
            Some((id, city))
        })
    }

    fn for_city(&self, id: CityId, city: &City) -> i32 {
        let mut remaining = self.remaining;
        let priority = self.priority(id, city);
        for (id, other) in self.cities() {
            if self.priority(id, other) < priority {
                remaining -= war_weariness_cap(other);
                if remaining <= 0 {
                    return 0;
                }
            }
        }
        -remaining.min(war_weariness_cap(city))
    }

    fn remaining_by_priority(&self) -> Vec<(WarWearinessPriority, i32)> {
        let mut cities: Vec<_> = self
            .cities()
            .map(|(id, city)| (self.priority(id, city), war_weariness_cap(city)))
            .collect();
        cities.sort_unstable_by_key(|&(priority, _)| priority);
        let mut remaining = self.remaining;
        let mut used = 0;
        for (_, cap) in &mut cities {
            remaining = (remaining - *cap).max(0);
            *cap = remaining;
            used += 1;
            if remaining == 0 {
                break;
            }
        }
        // A city's penalty depends on the caps strictly ahead of its priority.
        // Keeping the exhausted entry also handles a queried city absent from the roster.
        cities.truncate(used);
        cities
    }
}

fn war_weariness_cap(city: &City) -> i32 {
    let demand = crate::city_economy::amenity_demand(city.population);
    if city.founder == city.owner {
        demand
    } else {
        demand.saturating_mul(4)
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
        if g.victim == g.offender || !exists(g.victim) || !exists(g.offender) || g.remaining < 0 {
            return Err("invalid directional grievance".into());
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
                .and_then(|u| rules.units.get(&u.kind))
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
                kind: kind.clone(),
            },
            1,
        ),
        _ => {}
    }
    events
}
