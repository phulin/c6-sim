//! External decisions from owned state and explicitly disclosed diplomatic facts.
use super::*;
use crate::model::CivilizationKind;
use crate::model::GovernmentKind;
use crate::model::ResourceKind;
use crate::research::membership::{CivicId, TechnologyId};
use crate::{
    action_space::{
        ActionFamily, Amount, Availability, DealOptions, Family, JointWarOption, Knowledge,
        TermsBudget, TermsOptions,
    },
    engine::Obligation,
};
use std::collections::BTreeSet;
mod borrowed;
mod governor;
pub(crate) use borrowed::BorrowedDiplomacy;
pub use borrowed::DecisionScope;
use governor::*;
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
pub(crate) fn pair_denouncements(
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
    civilization: Option<CivilizationKind>,
    turn: u32,
    relation: &'a Relationship,
    permanent_alliance: bool,
    war_allows_peace_offer: bool,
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
            && !self.permanent_alliance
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
            && (self.kind == PlayerKind::Major)
            && !pending
            && self.war_allows_peace_offer
    }

    fn war_availability(
        &self,
        rules: &Ruleset,
        cause: CasusBelli,
        pact_locked: impl FnOnce() -> bool,
        own_civic: Option<CivicId>,
        broken_promise: impl FnOnce() -> bool,
        golden_war: impl FnOnce() -> bool,
    ) -> Option<Admission> {
        if self.permanent_alliance
            || self.relation.at_war
            || self.relation.friendship
            || self.relation.alliance
            || self.relation.peace_until > self.turn
            || pact_locked()
            || self.kind == PlayerKind::CityState && cause != CasusBelli::Surprise
            || own_civic
                .or(cause.civic())
                .is_some_and(|key| !self.player.civics.contains(&key))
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
        let peaceful = self.player.major_civilization() == Some(CivilizationKind::Canada)
            || crate::civilization::traits::has(
                rules,
                self.player,
                crate::civilization::traits::Trait::FourFacesPeace,
            );
        if peaceful && (self.kind == PlayerKind::CityState || cause == CasusBelli::Surprise)
            || cause == CasusBelli::Surprise && self.civilization == Some(CivilizationKind::Canada)
        {
            return None;
        }
        match cause {
            CasusBelli::HolyWar if self.player.religion.is_none() => None,
            CasusBelli::Ideological
                if !matches!(
                    self.player.government,
                    Some(
                        GovernmentKind::Democracy
                            | GovernmentKind::Fascism
                            | GovernmentKind::Communism
                    )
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
                facts.player.gold.spendable_cents(),
                facts
                    .player
                    .civics
                    .contains(&crate::research::membership::CivicId::DiplomaticService),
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

fn quest_candidates<'a>(
    rules: &'a Ruleset,
    game: &Game,
    actor: PlayerId,
) -> impl Iterator<Item = Quest> + 'a {
    rules
        .technologies
        .keys()
        .filter_map(|key| key.technology())
        .flat_map(|id| [Quest::Research(id), Quest::BoostTechnology(id)])
        .chain(
            rules
                .civics
                .keys()
                .filter_map(|key| key.civic())
                .map(Quest::BoostCivic),
        )
        .chain(rules.districts.keys().map(Quest::ConstructDistrict))
        .chain(rules.units.keys().cloned().map(Quest::TrainUnit))
        .chain(
            crate::culture::Class::ALL
                .into_iter()
                .map(Quest::RecruitGreatPerson),
        )
        .chain([Quest::TradeRoute, Quest::ConvertReligion])
        .chain(nearby_quest_outposts(game, actor))
        .filter(|quest| match quest {
            Quest::BoostTechnology(key) => *key != TechnologyId::FutureTech,
            Quest::BoostCivic(key) => *key != CivicId::FutureCivic,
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
fn basic_deal_options(
    facts: &PeerFacts<'_>,
    speed_percent: u32,
    budget: Knowledge<TermsBudget>,
) -> DealOptions {
    let duration = negotiated_deal_duration(speed_percent);
    let mut give = TermsOptions {
        gold: amount(facts.player.gold.spendable_cents()),
        gold_per_turn: amount(facts.player.gold.spendable_cents().max(0)),
        diplomatic_favor: amount(facts.player.diplomatic_favor),
        budget,
        ..TermsOptions::default()
    };
    // The exact budget varies with duration; the broad scalar cap must not
    // silently remove feasible income-backed contracts from the factored domain.
    give.gold_per_turn.maximum = match &give.budget {
        Knowledge::Known(budget) => Knowledge::Known(budget.gold_per_turn_limit.unwrap_or(0)),
        Knowledge::Unknown => Knowledge::Unknown,
    };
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
    resource: ResourceKind,
    class: crate::rules::ResourceClass,
    player: &Player,
    capacity: Option<i32>,
    luxury_exports: &BTreeMap<ResourceKind, i32>,
    give: &mut TermsOptions,
    receive: &mut TermsOptions,
) {
    match class {
        crate::rules::ResourceClass::Strategic => {
            let own =
                crate::unit_economy::strategic_offer_limit(player, resource, capacity.unwrap_or(0));
            give.resources.insert(resource, amount(own));
            let incoming = capacity.map_or(
                Amount {
                    maximum: Knowledge::Unknown,
                },
                |cap| amount(cap.saturating_sub(player.available_resource(resource))),
            );
            receive.resources.insert(resource, incoming);
        }
        crate::rules::ResourceClass::Luxury => {
            give.luxuries.insert(
                resource,
                amount(luxury_exports.get(&resource).copied().unwrap_or(0)),
            );
            receive.luxuries.insert(
                resource,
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
    let declared_friends = facts.permanent_alliance || relation.friendship;
    give.friendship = !declared_friends && !relation.alliance;
    receive.friendship = give.friendship;
    if declared_friends
        && !relation.alliance
        && player
            .civics
            .contains(&crate::research::membership::CivicId::CivilService)
    {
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
    if player
        .civics
        .contains(&crate::research::membership::CivicId::EarlyEmpire)
        && !relation.alliance
    {
        give.open_borders = !border_treaties[0];
        receive.open_borders = !border_treaties[1];
    }
    let service = player
        .civics
        .contains(&crate::research::membership::CivicId::DiplomaticService);
    give.delegation = mission_available(player.gold.spendable_cents(), service, missions[0], false);
    give.embassy = mission_available(player.gold.spendable_cents(), service, missions[0], true);
    receive.delegation = missions[1].is_none();
    receive.embassy = missions[1].is_none_or(|m| !m.embassy);
    if player
        .civics
        .contains(&crate::research::membership::CivicId::ForeignTrade)
    {
        give.joint_wars = joint_wars();
        receive.joint_wars = give.joint_wars.clone();
    }
}

fn open_border_terms(game: &Game, actor: PlayerId, target: PlayerId) -> [bool; 2] {
    if treaties::has_permanent_alliance(game, actor, target) {
        return [true; 2];
    }
    [
        has_explicit_open_borders(game, actor, target),
        has_explicit_open_borders(game, target, actor),
    ]
}
