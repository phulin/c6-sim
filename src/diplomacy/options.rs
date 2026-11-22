//! External decisions from owned state and explicitly disclosed diplomatic facts.
use super::*;
use crate::{
    action_space::{
        ActionFamily, Amount, Availability, DealOptions, Family, JointWarOption, Knowledge,
        TermsBudget, TermsOptions,
    },
    engine::Obligation,
    visibility::Observation as PlayerObservation,
};
use std::collections::BTreeSet;
mod borrowed;
mod governor;
pub(crate) use borrowed::{BorrowedDiplomacy, DecisionScope};
use governor::*;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiplomaticPeer {
    /// Leader/civilization identities and the observer's own relationship are public.
    pub civilization: String,
    pub leader: String,
    pub relation: Relationship,
    pub denouncements: Vec<Denouncement>,
    pub war: Option<War>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiplomacyEligibility {
    pub finished: bool,
    /// Recipient-owned response grants; receipt does not require reciprocal map contact.
    /// Historical observations without grants cannot advertise a confirmed response.
    #[serde(default)]
    pub pending_offer_responses: BTreeSet<u32>,
    /// The observer's own admissible commitments. Partner civics, contacts and
    /// treaties remain undisclosed and are rechecked only when accepting.
    /// Missing historical context advertises no confirmed commitments.
    #[serde(default)]
    pub joint_war_commitments: Vec<JointWarOption>,
    pub peers: BTreeMap<PlayerId, DiplomaticPeer>,
    pub incidents: Vec<DiplomaticIncident>,
    pub defections: BTreeSet<CityId>,
    #[serde(default)]
    pub defection_intents: BTreeMap<CityId, DefectionIntent>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub refusable_defections: BTreeSet<CityId>,
    pub pending_dispositions: BTreeSet<CityId>,
    pub issued_quests: BTreeMap<PlayerId, Quest>,
    pub quest_completed: BTreeSet<PlayerId>,
    /// City-states to which the observer may send Envoys during its own aligned wars.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub wartime_envoy_targets: BTreeSet<PlayerId>,
    /// Issuer-owned grant: available requests, without recipient private inventories.
    /// Missing historical observation context yields no confirmed issuance choices.
    #[serde(default)]
    pub quest_offers: BTreeMap<PlayerId, Vec<Quest>>,
    /// Only overrides caused by this actor's own public identity.
    pub early_civics: Vec<(CasusBelli, String)>,
    pub budget: Knowledge<TermsBudget>,
    /// Only this actor's uncommitted domestic copies; imports cannot be re-exported.
    pub luxury_exports: BTreeMap<String, i32>,
    /// Capacity of the observer's own strategic resource stockpile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategic_stockpile_capacity: Option<i32>,
}
impl Default for DiplomacyEligibility {
    fn default() -> Self {
        Self {
            finished: false,
            pending_offer_responses: BTreeSet::new(),
            joint_war_commitments: Vec::new(),
            peers: BTreeMap::new(),
            incidents: Vec::new(),
            defections: BTreeSet::new(),
            defection_intents: BTreeMap::new(),
            refusable_defections: BTreeSet::new(),
            pending_dispositions: BTreeSet::new(),
            issued_quests: BTreeMap::new(),
            quest_completed: BTreeSet::new(),
            wartime_envoy_targets: BTreeSet::new(),
            quest_offers: BTreeMap::new(),
            early_civics: Vec::new(),
            budget: Knowledge::Unknown,
            luxury_exports: BTreeMap::new(),
            strategic_stockpile_capacity: None,
        }
    }
}

pub(super) fn observe_eligibility(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> DiplomacyEligibility {
    let state = &game.systems.diplomacy;
    let defection_intents: BTreeMap<_, _> = state
        .defections
        .iter()
        .filter(|(city, intent)| intent.recipient == actor && valid_defection(game, **city, intent))
        .map(|(&city, &intent)| (city, intent))
        .collect();
    let peers: BTreeMap<_, _> = game
        .players
        .get(actor)
        .into_iter()
        .flat_map(|p| p.met.iter())
        .filter_map(|&id| {
            let p = game.players.get(id)?;
            let mut relation = game
                .diplomacy
                .relation(actor, id)
                .cloned()
                .unwrap_or_default();
            relation.at_war = crate::systems::is_at_war(game, actor, id);
            Some((
                id,
                DiplomaticPeer {
                    civilization: p.civilization.clone(),
                    leader: p.leader.clone(),
                    relation,
                    denouncements: pair_denouncements(state, actor, id).cloned().collect(),
                    war: state.wars.get(&Diplomacy::key(actor, id)).cloned(),
                },
            ))
        })
        .collect();
    DiplomacyEligibility {
        finished: game.phase == Phase::Finished,
        pending_offer_responses: state
            .offers
            .iter()
            .enumerate()
            .filter(|(_, offer)| super::negotiation::pending_offer_response(game, actor, offer))
            .map(|(id, _)| id as u32)
            .collect(),
        joint_war_commitments: joint_war_options(game, actor).collect(),
        wartime_envoy_targets: peers
            .iter()
            .filter(|&(&target, peer)| {
                peer.relation.at_war
                    && is_living_city_state(game, target)
                    && aligned_enemy_suzerain(game, actor, target).is_some()
            })
            .map(|(&target, _)| target)
            .collect(),
        peers,
        incidents: state
            .incidents
            .iter()
            .filter(|i| i.victim == actor)
            .cloned()
            .collect(),
        defections: defection_intents.keys().copied().collect(),
        refusable_defections: defection_intents
            .keys()
            .copied()
            .filter(|&city| crate::lifecycle::FreeCityTransfer::prepare(rules, game, city).is_ok())
            .collect(),
        defection_intents,
        pending_dispositions: game
            .systems
            .pending_captures
            .iter()
            .filter(|(_, p)| p.captor == actor)
            .map(|(&c, _)| c)
            .collect(),
        issued_quests: state
            .city_states
            .get(&actor)
            .map(|s| s.quests.clone())
            .unwrap_or_default(),
        quest_completed: state
            .quest_completed_era
            .iter()
            .filter(|(cs, _, era)| *cs == actor && *era == game.world.era)
            .map(|(_, p, _)| *p)
            .collect(),
        quest_offers: observe_quest_offers(rules, game, actor),
        early_civics: CAUSES
            .iter()
            .filter_map(|&c| {
                crate::civilization::complete::early_casus(game, actor, c).map(|k| (c, k.into()))
            })
            .collect(),
        budget: Knowledge::Unknown,
        luxury_exports: crate::resources::luxury_export_capacity(rules, game, actor),
        strategic_stockpile_capacity: Some(crate::ordinary_content::resource_stockpile_capacity(
            rules, game, actor,
        )),
    }
}
/// Rules-aware projection publishes the observer's economy and payable levy quotes.
pub fn observe_with_rules(rules: &Ruleset, game: &Game, actor: PlayerId) -> Observation {
    // Loyalty and the terms budget sample the same owner city yields; compute them once.
    let city_facts: Option<Vec<_>> = game
        .players
        .get(actor)
        .map(|p| crate::query::owner_city_yield_facts(rules, game, actor, &p.cities).collect());
    let city_gold = city_facts.as_ref().map(|facts| {
        facts
            .iter()
            .map(|(_, facts)| i64::from(facts.yields.gold))
            .sum::<i64>()
    });
    let mut view = super::negotiation::observe_with_city_facts(rules, game, actor, city_facts);
    let Some(budget) = city_gold.and_then(|city_gold| {
        super::treaties::project_terms_budget_with_city_gold(rules, game, actor, city_gold)
    }) else {
        return view;
    };
    view.eligibility.budget = Knowledge::Known(budget);
    if !view.eligibility.finished {
        for state in &mut view.governors_citystates.city_states {
            state.levy_gold = levy_offer_gold(rules, game, actor, state.player);
        }
    }
    view
}
/// The residual Paradrop adapter reads friendly territory at its own unit origins.
pub(crate) fn observe_paradrop_territory(
    rules: &Ruleset,
    game: &Game,
    player: &PlayerObservation,
) -> Option<Observation> {
    let actor = player.player_id;
    if !player.player.alive {
        return None;
    }
    let owners: BTreeSet<_> = player
        .units
        .iter()
        .filter_map(|(_, view)| {
            let unit = view.owned.as_ref()?;
            if unit.hp <= 0
                || unit.movement.is_empty()
                || unit.embarked
                || rules
                    .units
                    .get(unit.kind.as_str())
                    .is_none_or(|def| !def.can_paradrop || def.domain != crate::rules::Domain::Land)
            {
                return None;
            }
            player.known_tiles.get(&unit.plot)?.owner
        })
        .filter(|&owner| owner != actor)
        .collect();
    let mut facts = Observation::default();
    for owner in owners {
        let Some(peer) = player
            .known_players
            .get(&owner)
            .filter(|p| p.alive && !p.at_war)
        else {
            continue;
        };
        if let Some(alliance) = super::alliance(game, actor, owner) {
            facts
                .alliances
                .insert(Diplomacy::key(actor, owner), alliance.clone());
        }
        if peer.kind == PlayerKind::CityState
            && let Some(state) = game.systems.diplomacy.city_states.get(&owner)
            && suzerain(game, owner) == Some(actor)
        {
            facts
                .governors_citystates
                .city_states
                .push(super::citystates::observe_city_state(
                    game,
                    actor,
                    &player.player,
                    owner,
                    state,
                ));
        }
    }

    (!facts.alliances.is_empty() || !facts.governors_citystates.city_states.is_empty())
        .then_some(facts)
}

const CAUSES: [CasusBelli; 11] = [
    CasusBelli::Surprise,
    CasusBelli::Formal,
    CasusBelli::HolyWar,
    CasusBelli::Liberation,
    CasusBelli::Reconquest,
    CasusBelli::Protectorate,
    CasusBelli::Colonial,
    CasusBelli::TerritorialExpansion,
    CasusBelli::GoldenAge,
    CasusBelli::Retribution,
    CasusBelli::Ideological,
];
const ALLIANCES: [AllianceKind; 5] = [
    AllianceKind::Research,
    AllianceKind::Cultural,
    AllianceKind::Economic,
    AllianceKind::Religious,
    AllianceKind::Military,
];
#[derive(Clone, Copy)]
enum Admission {
    Known,
    Conditional(&'static str),
}

impl Admission {
    fn into_availability(self) -> Availability {
        match self {
            Self::Known => Availability::Known,
            Self::Conditional(reason) => conditional(reason),
        }
    }
}

fn conditional(reason: &str) -> Availability {
    Availability::Conditional {
        reason: reason.into(),
    }
}
fn finite(out: &mut Vec<Family>, command: Command, availability: Availability) {
    out.push(Family {
        availability,
        resolves: vec![],
        choices: ActionFamily::Diplomacy(vec![command]),
    });
}
fn pair_denouncements(
    state: &State,
    actor: PlayerId,
    target: PlayerId,
) -> impl Iterator<Item = &Denouncement> {
    let mut directions = [(actor, target), (target, actor)];
    directions.sort_unstable();
    directions.into_iter().filter_map(|(from, to)| {
        state
            .denouncements
            .get(&directed_key(from, to))
            .filter(|d| d.by == from)
    })
}

fn joint_war_options(game: &Game, actor: PlayerId) -> impl Iterator<Item = JointWarOption> {
    game.players.iter().filter_map(move |(target, p)| {
        if !joint_war_target(game, actor, target, p) {
            return None;
        }
        let casus: Vec<_> = CAUSES
            .into_iter()
            .filter(|&casus| {
                super::treaties::validate_joint_war_commitment(game, actor, target, casus).is_ok()
            })
            .collect();
        (!casus.is_empty()).then_some(JointWarOption { target, casus })
    })
}

fn joint_war_target(game: &Game, actor: PlayerId, target: PlayerId, player: &Player) -> bool {
    target != actor
        && player.alive
        && matches!(player.kind, PlayerKind::Major | PlayerKind::CityState)
        && (game
            .players
            .get(actor)
            .is_some_and(|p| p.met.contains(&target))
            || crate::systems::is_at_war(game, actor, target))
}

fn diplomatic_player(player: &Player) -> bool {
    player.alive && matches!(player.kind, PlayerKind::Major | PlayerKind::CityState)
}

fn proposal_pending(offer: &Offer, actor: PlayerId, target: PlayerId, turn: u32) -> bool {
    offer.proposer == actor && offer.target == target && !offer.resolved && offer.expires > turn
}

fn recently_broken_promise<'a>(
    turn: u32,
    actor: PlayerId,
    target: PlayerId,
    mut promises: impl Iterator<Item = &'a Promise>,
) -> bool {
    promises.any(|p| {
        p.by == target && p.to == actor && p.broken.is_some_and(|t| turn.saturating_sub(t) <= 30)
    })
}

struct PeerFacts<'a> {
    actor: PlayerId,
    target: PlayerId,
    player: &'a Player,
    kind: PlayerKind,
    civilization: &'a str,
    turn: u32,
    relation: &'a Relationship,
    war: Option<&'a War>,
    denouncements: [Option<&'a Denouncement>; 2],
}

impl PeerFacts<'_> {
    fn denounced(&self) -> bool {
        self.denouncements
            .iter()
            .flatten()
            .any(|d| d.is_active(self.turn))
    }

    fn can_denounce(&self) -> bool {
        self.kind == PlayerKind::Major
            && denouncement_expiry(
                self.turn,
                Some(self.relation),
                self.denouncements
                    .iter()
                    .flatten()
                    .any(|d| d.by == self.actor && d.is_active(self.turn)),
            )
            .is_ok()
    }

    fn can_negotiate_mission(&self, pending: bool) -> bool {
        self.kind == PlayerKind::Major
            && !self.relation.at_war
            && !self.denounced()
            && !pending
            && proposed_offer_expiry(self.turn).is_ok()
    }

    fn can_propose(&self, pending: bool) -> bool {
        proposed_offer_expiry(self.turn).is_ok()
            && (self.kind == PlayerKind::Major || self.relation.at_war)
            && !pending
            && (!self.relation.at_war
                || self
                    .war
                    .is_none_or(|w| self.turn.saturating_sub(w.started) >= 10))
    }

    fn war_availability(
        &self,
        rules: &Ruleset,
        cause: CasusBelli,
        pact_locked: impl FnOnce() -> bool,
        own_civic: Option<&str>,
        broken_promise: impl FnOnce() -> bool,
        golden_war: impl FnOnce() -> bool,
    ) -> Option<Admission> {
        if self.relation.at_war
            || self.relation.friendship
            || self.relation.alliance
            || self.relation.peace_until > self.turn
            || pact_locked()
            || self.kind == PlayerKind::CityState && cause != CasusBelli::Surprise
            || own_civic
                .or(cause.civic())
                .is_some_and(|key| !self.player.civics.contains(key))
        {
            return None;
        }
        let broken =
            matches!(cause, CasusBelli::Formal | CasusBelli::Retribution) && broken_promise();
        if cause != CasusBelli::Surprise
            && !(cause == CasusBelli::Formal && broken)
            && !self
                .denouncements
                .iter()
                .flatten()
                .any(|d| d.supports_casus(self.turn, cause))
        {
            return None;
        }
        let peaceful = self.player.civilization == "canada"
            || crate::civilization::traits::has(
                rules,
                self.player,
                crate::civilization::traits::Trait::FourFacesPeace,
            );
        if peaceful && (self.kind == PlayerKind::CityState || cause == CasusBelli::Surprise)
            || cause == CasusBelli::Surprise && self.civilization == "canada"
        {
            return None;
        }
        match cause {
            CasusBelli::HolyWar if self.player.religion.is_none() => None,
            CasusBelli::Ideological
                if !matches!(
                    self.player.government.as_str(),
                    "democracy" | "fascism" | "communism"
                ) =>
            {
                None
            }
            CasusBelli::Colonial if self.player.era < Era::Medieval => None,
            CasusBelli::Retribution if !broken => None,
            CasusBelli::GoldenAge if !golden_war() => None,
            CasusBelli::Surprise | CasusBelli::Formal => Some(Admission::Known),
            _ => Some(Admission::Conditional(
                "Casus eligibility depends on disclosed history and current target conditions",
            )),
        }
    }
}

pub(crate) fn defection_family(city: CityId, can_refuse: bool) -> Family {
    let choices = [false, true]
        .into_iter()
        .filter(|accept| *accept || can_refuse)
        .map(|accept| Command::RespondDefection { city, accept })
        .collect();
    Family {
        availability: Availability::Known,
        resolves: vec![Obligation::Defection(city)],
        choices: ActionFamily::Diplomacy(choices),
    }
}

/// No reconstructed Game, RNG, validation probes or private counterpart inventory.
pub fn action_options(rules: &Ruleset, o: &PlayerObservation) -> Vec<Family> {
    let mut out = vec![];
    let Some(view) = o.domains.diplomacy.as_ref() else {
        return out;
    };
    let actor = o.player_id;
    if view.eligibility.finished
        || !o.player.alive
        || !matches!(o.player.kind, PlayerKind::Major | PlayerKind::CityState)
    {
        return out;
    }
    for (&id, offer) in &view.offers {
        offer_families(
            &mut out,
            id,
            offer.withdrawable(actor, o.turn, o.player.kind),
            offer.pending_for(actor, o.turn)
                && view.eligibility.pending_offer_responses.contains(&id),
        );
    }
    if o.player.kind == PlayerKind::CityState {
        for (&target, quests) in &view.eligibility.quest_offers {
            quest_families(&mut out, target, quests.iter().cloned());
        }
        return out;
    }
    for (&id, promise) in &view.promises {
        if promise.pending_for(actor, o.turn) {
            promise_families(&mut out, id);
        }
    }
    for &city in &view.eligibility.defections {
        out.push(defection_family(
            city,
            view.eligibility.refusable_defections.contains(&city),
        ));
    }
    governor_options(o, &mut out);
    for (&target, known) in &o.known_players {
        if !known.alive
            || target == actor
            || !matches!(known.kind, PlayerKind::Major | PlayerKind::CityState)
        {
            continue;
        }
        let Some(peer) = view.eligibility.peers.get(&target) else {
            continue;
        };
        let mut denunciations = peer.denouncements.iter();
        let facts = PeerFacts {
            actor,
            target,
            player: &o.player,
            kind: known.kind,
            civilization: &peer.civilization,
            turn: o.turn,
            relation: &peer.relation,
            war: peer.war.as_ref(),
            denouncements: [denunciations.next(), denunciations.next()],
        };
        if known.kind == PlayerKind::CityState {
            city_state_families(
                &mut out,
                target,
                can_dispatch_envoy(o.player.unassigned_envoys, known.at_war, || {
                    view.eligibility.wartime_envoy_targets.contains(&target)
                }),
                view.governors_citystates
                    .city_states
                    .iter()
                    .any(|cs| cs.player == target && cs.levy_gold.is_some()),
            );
        }
        let pact_locked = || {
            o.domains.congress.as_ref().is_some_and(|congress| {
                congress.emergencies.iter().any(|emergency| {
                    emergency.started
                        && !emergency.resolved
                        && emergency.deadline > o.turn
                        && !emergency.kind.aid()
                        && emergency.members.contains(&actor)
                        && emergency.members.contains(&target)
                })
            }) || view
                .governors_citystates
                .city_states
                .iter()
                .any(|cs| cs.player == target && cs.known_suzerain == Some(actor))
        };
        let civic = |cause| {
            view.eligibility
                .early_civics
                .iter()
                .find_map(|(key, civic)| (*key == cause).then_some(civic.as_str()))
        };
        let broken = || recently_broken_promise(o.turn, actor, target, view.promises.values());
        let golden_war = || {
            o.domains
                .environment
                .as_ref()
                .and_then(|e| e.era.as_ref())
                .is_some_and(|e| {
                    matches!(
                        e.age,
                        crate::environment::Age::Golden | crate::environment::Age::Heroic
                    ) && e
                        .dedications
                        .contains(&crate::environment::Dedication::ToArms)
                })
        };
        let pending = view
            .offers
            .values()
            .any(|offer| proposal_pending(offer, actor, target, o.turn));
        let existing = view
            .missions
            .iter()
            .find(|m| m.from == actor && m.to == target);
        relationship_families(
            &mut out,
            &facts,
            pending,
            existing,
            |cause| {
                facts.war_availability(rules, cause, pact_locked, civic(cause), broken, golden_war)
            },
            |kind| {
                assess_promise_request(
                    o.turn,
                    actor,
                    target,
                    kind,
                    &view.eligibility.incidents,
                    view.promises.values(),
                )
                .is_ok()
            },
        );
        if facts.can_propose(pending) {
            out.push(deal_family(deal_options(rules, o, view, &facts)));
        }
    }
    out
}
const ACCEPTANCE_CONDITIONS: &str =
    "Both baskets are rechecked at acceptance; the proposer may have changed assets";
const DEAL_CONDITIONS: &str = "Counterpart assets and coupled treaty conditions may be undisclosed";

fn offer_families(out: &mut Vec<Family>, offer: u32, can_withdraw: bool, can_respond: bool) {
    if can_withdraw {
        finite(out, Command::Withdraw { offer }, Availability::Known);
    }
    if can_respond {
        finite(
            out,
            Command::Respond {
                offer,
                accept: false,
            },
            Availability::Known,
        );
        finite(
            out,
            Command::Respond {
                offer,
                accept: true,
            },
            conditional(ACCEPTANCE_CONDITIONS),
        );
    }
}

fn promise_families(out: &mut Vec<Family>, promise: u32) {
    for accept in [false, true] {
        finite(
            out,
            Command::RespondPromise { promise, accept },
            Availability::Known,
        );
    }
}

fn relationship_families(
    out: &mut Vec<Family>,
    facts: &PeerFacts<'_>,
    pending: bool,
    mission: Option<&DiplomaticMission>,
    mut war: impl FnMut(CasusBelli) -> Option<Admission>,
    mut promise: impl FnMut(PromiseKind) -> bool,
) {
    let target = facts.target;
    if facts.can_denounce() {
        finite(out, Command::Denounce { target }, Availability::Known);
    }
    for cause in CAUSES {
        if let Some(availability) = war(cause) {
            finite(
                out,
                Command::DeclareWar {
                    target,
                    casus_belli: cause,
                },
                availability.into_availability(),
            );
        }
    }
    if facts.can_negotiate_mission(pending) {
        for embassy in [false, true] {
            if mission_available(
                facts.player.gold,
                facts.player.civics.contains("diplomatic_service"),
                mission,
                embassy,
            ) {
                finite(
                    out,
                    Command::SendMission { target, embassy },
                    Availability::Known,
                );
            }
        }
    }
    if facts.kind == PlayerKind::Major
        && !facts.relation.at_war
        && facts.player.diplomatic_favor >= 30
    {
        for kind in PromiseKind::ALL {
            if promise(kind) {
                finite(
                    out,
                    Command::RequestPromise { target, kind },
                    Availability::Known,
                );
            }
        }
    }
}

fn deal_family(options: DealOptions) -> Family {
    Family {
        availability: conditional(DEAL_CONDITIONS),
        resolves: vec![],
        choices: ActionFamily::NegotiatedDeal(Box::new(options)),
    }
}

/// A city-state is entitled to know which requests it can issue. This domain
/// grant is published only to that issuer, not to a major or another city-state.
fn observe_quest_offers(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<PlayerId, Vec<Quest>> {
    let Some(issuer) = quest_issuer(game, actor) else {
        return BTreeMap::new();
    };
    let targets: Vec<_> = issuer
        .met
        .iter()
        .copied()
        .filter(|target| validate_quest_recipient(game, actor, target).is_ok())
        .collect();
    if targets.is_empty() {
        return BTreeMap::new();
    }
    let choices: Vec<_> = quest_candidates(rules, game, actor).collect();

    targets
        .into_iter()
        .filter_map(|target| {
            let offers: Vec<_> = choices
                .iter()
                .filter(|quest| eligible_quest_kind(rules, game, actor, &target, quest))
                .cloned()
                .collect();
            (!offers.is_empty()).then_some((target, offers))
        })
        .collect()
}
fn quest_candidates<'a>(
    rules: &'a Ruleset,
    game: &Game,
    actor: PlayerId,
) -> impl Iterator<Item = Quest> + 'a {
    rules
        .technologies
        .keys()
        .flat_map(|k| {
            [
                Quest::Research(k.clone()),
                Quest::BoostTechnology(k.clone()),
            ]
        })
        .chain(rules.civics.keys().cloned().map(Quest::BoostCivic))
        .chain(
            rules
                .districts
                .keys()
                .cloned()
                .map(Quest::ConstructDistrict),
        )
        .chain(rules.units.keys().cloned().map(Quest::TrainUnit))
        .chain(
            crate::culture::Class::ALL
                .into_iter()
                .map(Quest::RecruitGreatPerson),
        )
        .chain([Quest::TradeRoute, Quest::ConvertReligion])
        .chain(nearby_quest_outposts(game, actor))
        .filter(|quest| match quest {
            Quest::BoostTechnology(key) => {
                key != crate::research::ResearchKind::Technology.repeatable_key()
            }
            Quest::BoostCivic(key) => key != crate::research::ResearchKind::Civic.repeatable_key(),
            _ => true,
        })
}

fn quest_families(out: &mut Vec<Family>, target: PlayerId, quests: impl Iterator<Item = Quest>) {
    for quest in quests {
        finite(
            out,
            Command::IssueQuest { target, quest },
            Availability::Known,
        );
    }
}

fn city_state_families(
    out: &mut Vec<Family>,
    city_state: PlayerId,
    can_send_envoy: bool,
    can_levy: bool,
) {
    if can_send_envoy {
        finite(out, Command::SendEnvoy { city_state }, Availability::Known);
    }
    if can_levy {
        finite(out, Command::LevyArmy { city_state }, Availability::Known);
    }
}

fn amount(max: i32) -> Amount {
    Amount {
        maximum: Knowledge::Known(max.max(0)),
    }
}
fn own_work_ids(o: &PlayerObservation) -> Vec<u32> {
    let Some(culture) = o.domains.culture.as_ref() else {
        return vec![];
    };
    culture
        .works
        .iter()
        .filter(|(id, w)| match w.kind {
            crate::culture::WorkKind::Art(_) => culture.actions.as_ref().is_none_or(|f| {
                f.work_placed_turn
                    .get(id)
                    .is_none_or(|&t| o.turn.saturating_sub(t) >= 10)
            }),
            crate::culture::WorkKind::Artifact => {
                if matches!(w.location, crate::culture::WorkLocation::Reserve { .. }) {
                    return true;
                }
                culture
                    .works
                    .iter()
                    .filter(|(_, a)| {
                        a.location.city() == w.location.city()
                            && a.location.building() == w.location.building()
                    })
                    .count()
                    == culture
                        .slots
                        .iter()
                        .filter(|s| {
                            Some(s.city) == w.location.city()
                                && Some(s.building.as_str()) == w.location.building()
                        })
                        .count()
            }
            _ => true,
        })
        .map(|(id, _)| *id)
        .collect()
}
fn basic_deal_options(
    facts: &PeerFacts<'_>,
    speed_percent: u32,
    budget: Knowledge<TermsBudget>,
) -> DealOptions {
    let duration = negotiated_deal_duration(speed_percent);
    let mut give = TermsOptions {
        gold: amount(facts.player.gold),
        gold_per_turn: amount(facts.player.gold.max(0)),
        diplomatic_favor: amount(facts.player.diplomatic_favor),
        budget,
        ..TermsOptions::default()
    };
    // The exact budget varies with duration; the broad scalar cap must not
    // silently remove feasible income-backed contracts from the factored domain.
    give.gold_per_turn.maximum = Knowledge::Unknown;
    let mut receive = TermsOptions {
        gold: Amount {
            maximum: Knowledge::Unknown,
        },
        gold_per_turn: Amount {
            maximum: Knowledge::Unknown,
        },
        diplomatic_favor: Amount {
            maximum: Knowledge::Unknown,
        },
        cities: Knowledge::Unknown,
        ..TermsOptions::default()
    };
    if facts.kind == PlayerKind::CityState {
        give.gold_per_turn = amount(0);
        give.diplomatic_favor = amount(0);
        receive.gold_per_turn = amount(0);
        receive.diplomatic_favor = amount(0);
        receive.cities = Knowledge::Known(vec![]);
        give.peace = true;
        receive.peace = true;
    }
    let peace_required = facts.relation.at_war || facts.kind == PlayerKind::CityState;
    give.peace = peace_required;
    receive.peace = peace_required;
    DealOptions {
        target: facts.target,
        give,
        receive,
        duration,
        peace_required,
    }
}

fn set_resource_option(
    resource: &str,
    class: crate::rules::ResourceClass,
    player: &Player,
    capacity: Option<i32>,
    luxury_exports: &BTreeMap<String, i32>,
    give: &mut TermsOptions,
    receive: &mut TermsOptions,
) {
    match class {
        crate::rules::ResourceClass::Strategic => {
            let own =
                crate::unit_economy::strategic_offer_limit(player, resource, capacity.unwrap_or(0));
            give.resources.insert(resource.into(), amount(own));
            let incoming = capacity.map_or(
                Amount {
                    maximum: Knowledge::Unknown,
                },
                |cap| amount(cap.saturating_sub(player.available_resource(resource))),
            );
            receive.resources.insert(resource.into(), incoming);
        }
        crate::rules::ResourceClass::Luxury => {
            give.luxuries.insert(
                resource.into(),
                amount(luxury_exports.get(resource).copied().unwrap_or(0)),
            );
            receive.luxuries.insert(
                resource.into(),
                Amount {
                    maximum: Knowledge::Unknown,
                },
            );
        }
        _ => {}
    }
}

fn set_relationship_terms<'a>(
    options: &mut DealOptions,
    facts: &PeerFacts<'_>,
    missions: [Option<&DiplomaticMission>; 2],
    border_treaties: [bool; 2],
    alliances: impl Iterator<Item = &'a Alliance>,
    joint_wars: impl FnOnce() -> Vec<JointWarOption>,
) {
    if options.peace_required || facts.denounced() {
        return;
    }
    let give = &mut options.give;
    let receive = &mut options.receive;
    let player = facts.player;
    let relation = facts.relation;
    give.friendship = !relation.friendship && !relation.alliance;
    receive.friendship = give.friendship;
    if relation.friendship && !relation.alliance && player.civics.contains("civil_service") {
        let active: Vec<_> = alliances
            .filter(|a| a.until > facts.turn)
            .map(|a| a.kind)
            .collect();
        let kinds: Vec<_> = ALLIANCES
            .into_iter()
            .filter(|k| !active.contains(k))
            .collect();
        give.alliances = kinds.clone();
        receive.alliances = kinds;
    }
    // Counterpart civics and affordability remain conditional.
    if player.civics.contains("early_empire") && !relation.alliance {
        give.open_borders = !border_treaties[0];
        receive.open_borders = !border_treaties[1];
    }
    let service = player.civics.contains("diplomatic_service");
    give.delegation = mission_available(player.gold, service, missions[0], false);
    give.embassy = mission_available(player.gold, service, missions[0], true);
    receive.delegation = missions[1].is_none();
    receive.embassy = missions[1].is_none_or(|m| !m.embassy);
    if player.civics.contains("foreign_trade") {
        give.joint_wars = joint_wars();
        receive.joint_wars = give.joint_wars.clone();
    }
}

fn open_border_terms(
    treaties: &[Treaty],
    actor: PlayerId,
    target: PlayerId,
    turn: u32,
) -> [bool; 2] {
    let terms = |from, to| {
        treaties
            .iter()
            .any(|t| t.from == from && t.to == to && t.until > turn && t.terms.open_borders)
    };
    [terms(actor, target), terms(target, actor)]
}

fn deal_options(
    rules: &Ruleset,
    o: &PlayerObservation,
    v: &Observation,
    facts: &PeerFacts<'_>,
) -> DealOptions {
    let mut options = basic_deal_options(
        facts,
        o.game_speed_percent.unwrap_or(100),
        v.eligibility.budget.clone(),
    );
    if facts.kind == PlayerKind::CityState {
        return options;
    }
    let target = facts.target;
    let give = &mut options.give;
    let receive = &mut options.receive;
    for (key, resource) in &rules.resources {
        set_resource_option(
            key,
            resource.class,
            &o.player,
            v.eligibility.strategic_stockpile_capacity,
            &v.eligibility.luxury_exports,
            give,
            receive,
        );
    }
    give.cities = Knowledge::Known(
        o.cities
            .iter()
            .filter(|(id, c)| {
                c.owned.is_some()
                    && c.owner == o.player_id
                    && !c.protected_capital
                    && o.player.capital != Some(*id)
                    && c.hp >= 200
                    && !v.eligibility.pending_dispositions.contains(id)
                    && c.walls
                        >= o.owned_districts
                            .iter()
                            .filter(|(_, d)| d.city == *id)
                            .flat_map(|(_, d)| d.buildings.unpillaged())
                            .filter_map(|k| rules.buildings.get(k))
                            .map(|b| b.defense)
                            .sum::<i32>()
            })
            .map(|(id, _)| *id)
            .collect(),
    );
    give.prisoners = Knowledge::Known(
        o.espionage
            .prisoners
            .iter()
            .filter(|(_, owner)| **owner == target)
            .map(|(&id, _)| id)
            .collect(),
    );
    receive.prisoners=Knowledge::Known(o.espionage.agents.iter().filter(|(_,s)|matches!(s.status,crate::espionage::MissionState::Captured{captor} if captor==target)).map(|(&id,_)|id).collect());
    give.great_works = Knowledge::Unknown;
    give.work_options = Some(crate::action_space::WorkOptions {
        sources: if o.domains.culture.is_some() {
            Knowledge::Known(own_work_ids(o))
        } else {
            Knowledge::Unknown
        },
        destinations: Knowledge::Unknown,
    });
    receive.great_works = Knowledge::Unknown;
    receive.work_options = Some(crate::action_space::WorkOptions {
        sources: Knowledge::Unknown,
        destinations: o
            .domains
            .culture
            .as_ref()
            .map_or(Knowledge::Unknown, |c| Knowledge::Known(c.slots.clone())),
    });
    let mission = |from, to| v.missions.iter().find(|m| m.from == from && m.to == to);
    set_relationship_terms(
        &mut options,
        facts,
        [mission(o.player_id, target), mission(target, o.player_id)],
        open_border_terms(&v.treaties, o.player_id, target, o.turn),
        v.alliances.values(),
        || {
            v.eligibility
                .joint_war_commitments
                .iter()
                .filter(|option| option.target != target)
                .cloned()
                .collect()
        },
    );
    options
}
