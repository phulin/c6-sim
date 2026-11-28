//! Approximate, deterministic diplomatic rules. Decisions are external commands.
use crate::model::DistrictKind;
pub(crate) mod agendas;
mod alliances;
pub(crate) mod border_expulsion;
mod citystates;
mod disposition;
pub(crate) use disposition::{DefectionResponse, prepare_defection_response};
pub(crate) mod first_impressions;
mod governors;
mod loyalty;
mod negotiation;
pub(crate) mod opinion;
mod options;
pub use options::*;
mod treaties;
use crate::{
    civilization::{self, ContentKind},
    environment::{HistoricMoment, historic_moment},
    ids::*,
    model::*,
    rules::Ruleset,
    systems::is_at_war,
    yields::Yields,
};
pub use agendas::{
    AgendaVisibility, HiddenAgenda, HiddenAgendaAssignment, HistoricalAgenda, LeaderAgendas,
};
pub use alliances::*;
pub use citystates::*;
pub use governors::*;
pub use loyalty::*;
pub use negotiation::*;
pub use opinion::{OpinionContribution, OpinionSource};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use treaties::*;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    #[serde(skip_serializing_if = "first_impressions::FirstImpressions::is_empty")]
    pub(crate) first_impressions: first_impressions::FirstImpressions,
    /// Hidden Agendas in assignment order, indexed by their major seat.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    hidden_agendas: BTreeMap<PlayerId, agendas::HiddenAgendaAssignments>,
    #[serde(skip_serializing_if = "opinion::AgendaObservations::is_empty")]
    agenda_observations: opinion::AgendaObservations,
    pub offers: Vec<Offer>,
    pub alliances: BTreeMap<u64, Alliance>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    stock_alliance_declarations: BTreeMap<u64, alliances::StockAllianceDeclaration>,
    pub missions: BTreeMap<u64, DiplomaticMission>,
    pub grievances: Vec<Grievance>,
    /// Stock bilateral balances by relationship key. Older pairs fall back to their event rows.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub grievance_balances: BTreeMap<u64, GrievanceBalance>,
    /// Directed ordinary occupation flags used by stock Grievance decay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grievance_occupations: Option<BTreeSet<u64>>,
    pub promises: Vec<Promise>,
    pub incidents: Vec<DiplomaticIncident>,
    pub gossip: Vec<Gossip>,
    pub conversions: Vec<Conversion>,
    pub occupations: BTreeMap<CityId, Occupation>,
    pub conquests: Vec<Conquest>,
    pub fez_converted: std::collections::BTreeSet<(PlayerId, CityId)>,
    /// Total raw War Weariness for diplomacy observations.
    pub weariness: BTreeMap<PlayerId, i32>,
    /// Persistent raw points keyed by the directed owner and opponent pair.
    pub weariness_by_war: BTreeMap<u64, i32>,
    /// Positive Amenity losses published at the current owner's last activation.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub weariness_city_losses: BTreeMap<CityId, i32>,
    /// The most recent located battle to increase each owner's War Weariness.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub weariness_battle_plots: BTreeMap<PlayerId, PlotId>,
    pub envoy_influence: BTreeMap<PlayerId, i32>,
    /// Majors that have held at least one assigned Envoy at each city-state.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    envoy_history: BTreeMap<PlayerId, BTreeSet<PlayerId>>,
    /// Completion milestones for authored rulesets and compatibility with older saves.
    pub nihang_training: BTreeMap<PlayerId, std::collections::BTreeSet<String>>,
    pub nalanda_technology_granted: std::collections::BTreeSet<PlayerId>,
    pub levies: Vec<ArmyLevy>,
    pub first_meet_envoys: BTreeMap<PlayerId, PlayerId>,
    /// Cities that have transferred and await their new owner's disposition.
    pub defections: BTreeMap<CityId, DefectionIntent>,
    pub defection_rejections: BTreeMap<CityId, std::collections::BTreeSet<PlayerId>>,
    /// Accumulated pressure in units of 1/256, by city and major source.
    /// Retained on accession until the recipient decides whether to keep the city.
    pub free_city_pressure_units: BTreeMap<CityId, BTreeMap<PlayerId, i64>>,
    pub treaties: Vec<Treaty>,
    /// Ongoing terms indexed by accepted offer. Keeps the legacy serialized key.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub gold_installments: BTreeMap<u32, OngoingDealTerms>,
    pub denouncements: BTreeMap<u64, Denouncement>,
    pub wars: BTreeMap<u64, War>,
    /// Target of the most recent Joint War committed to by each pair of partners.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub joint_war_targets: BTreeMap<u64, PlayerId>,
    pub aligned_wars: BTreeMap<u64, PlayerId>,
    pub city_states: BTreeMap<PlayerId, CityState>,
    /// Failed requests block replacement in their resolution era, without counting as success.
    pub quest_failed_era: std::collections::BTreeSet<(PlayerId, PlayerId, Era)>,
    /// War cancellation renews only at a World Era transition while the pair is at peace.
    pub quest_war_suspended: std::collections::BTreeSet<(PlayerId, PlayerId)>,
    pub quest_completed_era: std::collections::BTreeSet<(PlayerId, PlayerId, Era)>,
    /// Most recently completed stock quest kind, indexed by issuer then recipient.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    last_completed_stock_quest: BTreeMap<PlayerId, BTreeMap<PlayerId, StockQuestKind>>,
}
/// The route by which a city joined its new owner at zero Loyalty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DefectionKind {
    FreeCity,
    CourtOfLove,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefectionIntent {
    pub recipient: PlayerId,
    pub previous_owner: PlayerId,
    pub kind: DefectionKind,
}
pub(crate) fn valid_defection(game: &Game, city: CityId, intent: &DefectionIntent) -> bool {
    intent.previous_owner != intent.recipient
        && game
            .cities
            .get(city)
            .is_some_and(|state| state.owner == intent.recipient && !state.occupied)
        && game
            .players
            .get(intent.recipient)
            .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
        && game
            .players
            .get(intent.previous_owner)
            .is_some_and(|player| match intent.kind {
                DefectionKind::FreeCity => player.kind == PlayerKind::FreeCities,
                DefectionKind::CourtOfLove => {
                    matches!(player.kind, PlayerKind::Major | PlayerKind::CityState)
                }
            })
        && !game.systems.pending_captures.contains_key(&city)
}
// Preserve the public by-value Terms constructors; boxing proposal fields belongs
// to a deliberate API migration rather than this mechanical lint cleanup.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Withdraw {
        offer: u32,
    },
    SendMission {
        target: PlayerId,
        embassy: bool,
    },
    RequestPromise {
        target: PlayerId,
        kind: PromiseKind,
    },
    RespondPromise {
        promise: u32,
        accept: bool,
    },
    LevyArmy {
        city_state: PlayerId,
    },
    Propose {
        target: PlayerId,
        give: Terms,
        receive: Terms,
        /// Actual rounds for other negotiated terms at the current Game Speed.
        /// Gold per Turn always has its own duration.
        duration: u32,
    },
    RenewAlliance {
        target: PlayerId,
    },
    Respond {
        offer: u32,
        accept: bool,
    },
    Denounce {
        target: PlayerId,
    },
    DeclareWar {
        target: PlayerId,
        casus_belli: CasusBelli,
    },
    MakePeace {
        city_state: PlayerId,
    },
    AppointGovernor {
        kind: GovernorKind,
        city: CityId,
    },
    AssignGovernor {
        kind: GovernorKind,
        city: Option<CityId>,
    },
    PromoteGovernor {
        kind: GovernorKind,
        promotion: Promotion,
    },
    SendEnvoy {
        city_state: PlayerId,
    },
    IssueQuest {
        target: PlayerId,
        quest: Quest,
    },
    RespondDefection {
        city: CityId,
        accept: bool,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CityStateCategory {
    Scientific,
    Cultural,
    Religious,
    Militaristic,
    Industrial,
    Trade,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CityStateIdentity {
    Geneva,
    Kumasi,
    Jerusalem,
    Kabul,
    Brussels,
    Zanzibar,
    Antananarivo,
    Other(String),
}
impl CityStateIdentity {
    pub fn key(&self) -> &str {
        match self {
            Self::Geneva => "geneva",
            Self::Kumasi => "kumasi",
            Self::Jerusalem => "jerusalem",
            Self::Kabul => "kabul",
            Self::Brussels => "brussels",
            Self::Zanzibar => "zanzibar",
            Self::Antananarivo => "antananarivo",
            Self::Other(key) => key,
        }
    }
    fn from_key(key: String) -> Self {
        match key.as_str() {
            "geneva" => Self::Geneva,
            "kumasi" => Self::Kumasi,
            "jerusalem" => Self::Jerusalem,
            "kabul" => Self::Kabul,
            "brussels" => Self::Brussels,
            "zanzibar" => Self::Zanzibar,
            "antananarivo" => Self::Antananarivo,
            _ => Self::Other(key),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CityState {
    pub identity: CityStateIdentity,
    pub category: CityStateCategory,
    pub quests: BTreeMap<PlayerId, Quest>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quest {
    BoostTechnology(String),
    BoostCivic(String),
    RecruitGreatPerson(crate::culture::Class),
    TrainUnit(String),
    ConvertReligion,
    Research(String),
    ConstructDistrict(DistrictKind),
    TradeRoute,
    /// A particular live outpost; centralized removal resolves this before plot reuse.
    DestroyBarbarianOutpost(PlotId),
    /// Convert the issuing City-State's capital to the requested religion.
    ConvertCityStateReligion(ReligionId),
    /// Clear any Barbarian Outpost within five hexes of the issuing capital.
    ClearBarbarianOutpost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum StockQuestKind {
    ConvertReligion,
    TradeRoute,
    ClearBarbarianOutpost,
    TrainUnit,
    ConstructDistrict,
    BoostTechnology,
    BoostCivic,
    RecruitGreatPerson,
}

impl Quest {
    fn stock_kind(&self) -> Option<StockQuestKind> {
        Some(match self {
            Self::ConvertReligion | Self::ConvertCityStateReligion(_) => {
                StockQuestKind::ConvertReligion
            }
            Self::TradeRoute => StockQuestKind::TradeRoute,
            Self::DestroyBarbarianOutpost(_) | Self::ClearBarbarianOutpost => {
                StockQuestKind::ClearBarbarianOutpost
            }
            Self::TrainUnit(_) => StockQuestKind::TrainUnit,
            Self::ConstructDistrict(_) => StockQuestKind::ConstructDistrict,
            Self::BoostTechnology(_) => StockQuestKind::BoostTechnology,
            Self::BoostCivic(_) => StockQuestKind::BoostCivic,
            Self::RecruitGreatPerson(_) => StockQuestKind::RecruitGreatPerson,
            Self::Research(_) => return None,
        })
    }
}

pub fn install_rules(rules: &mut Ruleset) {
    install_citystate_rules(rules);
}

fn record_contact(game: &mut Game, observer: PlayerId, subject: PlayerId) {
    first_impressions::on_contact(game, observer, subject);
    opinion::on_contact(game, observer, subject);
}

fn contact(game: &Game, actor: PlayerId, target: PlayerId) -> bool {
    target != actor
        && game
            .players
            .get(actor)
            .is_some_and(|p| p.met.contains(&target))
        && game
            .players
            .get(target)
            .is_some_and(|p| p.alive && matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
}

fn aligned_enemy_suzerain(game: &Game, actor: PlayerId, city_state: PlayerId) -> Option<PlayerId> {
    game.systems
        .diplomacy
        .aligned_wars
        .get(&Diplomacy::key(actor, city_state))
        .copied()
        .filter(|&suzerain| is_at_war(game, actor, suzerain))
}
/// The issuer owns the resulting quest-offer grant; recipient private state is
/// used here only to establish that grant, never exposed as a foreign inventory.
fn quest_issuer(game: &Game, actor: PlayerId) -> Option<&Player> {
    game.players.get(actor).filter(|p| {
        p.alive
            && p.kind == PlayerKind::CityState
            && p.cities
                .iter()
                .any(|&id| game.cities.get(id).is_some_and(|c| c.owner == actor))
    })
}

fn quest_major_recipient(game: &Game, actor: PlayerId) -> Option<&Player> {
    game.players
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
}

fn validate_quest_recipient(game: &Game, actor: PlayerId, target: &PlayerId) -> Result<(), String> {
    quest_issuer(game, actor).ok_or("city-state quest prerequisites unmet")?;
    if game
        .systems
        .diplomacy
        .quest_completed_era
        .contains(&(actor, *target, game.world.era))
        || game
            .systems
            .diplomacy
            .quest_failed_era
            .contains(&(actor, *target, game.world.era))
        || game
            .systems
            .diplomacy
            .quest_war_suspended
            .contains(&(actor, *target))
        || !contact(game, actor, *target)
        || quest_major_recipient(game, *target).is_none()
        || crate::systems::is_at_war(game, actor, *target)
        || game
            .systems
            .diplomacy
            .city_states
            .get(&actor)
            .is_some_and(|s| s.quests.contains_key(target))
    {
        return Err("city-state quest prerequisites unmet".into());
    }
    Ok(())
}

fn eligible_quest_kind(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: &PlayerId,
    quest: &Quest,
) -> bool {
    match quest {
        Quest::BoostTechnology(k) => {
            rules.technologies.contains_key(k)
                && game.players.get(*target).is_some_and(|p| {
                    crate::research::ResearchKind::Technology.can_receive_boost(p, k)
                })
        }
        Quest::BoostCivic(k) => {
            rules.civics.contains_key(k)
                && game
                    .players
                    .get(*target)
                    .is_some_and(|p| crate::research::ResearchKind::Civic.can_receive_boost(p, k))
        }
        Quest::RecruitGreatPerson(class) => {
            crate::culture::race_is_open(game, *class)
                && crate::culture::eligible_to_earn_person(rules, game, *target, *class)
        }
        Quest::TrainUnit(k) => eligible_train_unit_quest(rules, game, *target, k),
        Quest::ConvertReligion => game
            .players
            .get(*target)
            .and_then(|p| p.religion)
            .is_some_and(|faith| {
                game.world
                    .religions
                    .get(faith)
                    .is_some_and(|religion| religion.founder == *target)
                    && crate::religion::empire_majority(game, actor) != Some(faith)
            }),
        Quest::Research(k) => {
            rules.technologies.contains_key(k)
                && game
                    .players
                    .get(*target)
                    .is_some_and(|p| !p.technologies.contains(k))
        }
        Quest::ConstructDistrict(k) => game.players.get(*target).is_some_and(|player| {
            use civilization::traits::{Trait, has};
            *k != DistrictKind::CityCenter
                && civilization::content_available(rules, player, ContentKind::District, k.as_str())
                && civilization::complete::validate_new_district_owner(
                    rules,
                    *k,
                    has(rules, player, Trait::ReligiousConvert),
                )
                .is_ok()
                && !owns_completed_district(rules, game, *target, *k)
        }),
        Quest::TradeRoute => !has_active_route_to(game, *target, actor),
        Quest::DestroyBarbarianOutpost(plot) => nearby_quest_outpost(game, actor, *plot),
        Quest::ConvertCityStateReligion(_) | Quest::ClearBarbarianOutpost => false,
    }
}

/// Independent profile: within five hexes of an issuer-owned City Center.
/// Issuers may request hidden camps; the quest discloses only its chosen target.
fn nearby_quest_outpost(game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    game.world.camps.contains_key(&plot)
        && game.board.get(plot).is_some_and(|tile| {
            crate::query::is_passable_land(tile) && tile.owner.is_none() && tile.city.is_none()
        })
        && game.cities.iter().any(|(_, city)| {
            city.owner == actor && game.board.distance(city.plot, plot).is_some_and(|d| d <= 5)
        })
}
fn nearby_quest_outposts(game: &Game, actor: PlayerId) -> Vec<Quest> {
    game.world
        .camps
        .keys()
        .copied()
        .filter(|&plot| nearby_quest_outpost(game, actor, plot))
        .map(Quest::DestroyBarbarianOutpost)
        .collect()
}

fn validate_quest_offer(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: &PlayerId,
    quest: &Quest,
) -> Result<(), String> {
    diplomatic_actor(game, actor)?;
    validate_quest_recipient(game, actor, target)?;
    if matches!(
        quest,
        Quest::ConvertCityStateReligion(_) | Quest::ClearBarbarianOutpost
    ) {
        return Err("this City-State quest is assigned automatically".into());
    }
    if eligible_quest_kind(rules, game, actor, target, quest) {
        Ok(())
    } else {
        Err("quest is unknown or already completed".into())
    }
}

pub(crate) struct QuestIssuePlan {
    issuer: PlayerId,
    target: PlayerId,
    registration: Option<CityStateRegistration>,
}

impl QuestIssuePlan {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        issuer: PlayerId,
        target: PlayerId,
        quest: &Quest,
    ) -> Result<Self, String> {
        validate_quest_offer(rules, game, issuer, &target, quest)?;
        let registration = (!game.systems.diplomacy.city_states.contains_key(&issuer)).then(|| {
            let index = game
                .players
                .iter()
                .take_while(|(id, _)| *id != issuer)
                .filter(|(_, p)| p.kind == PlayerKind::CityState)
                .count();
            CityStateRegistration::new(game.players.get(issuer).unwrap(), index)
        });
        Ok(Self {
            issuer,
            target,
            registration,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game, quest: Quest) -> Vec<String> {
        if let Some(registration) = self.registration {
            registration.insert(game, self.issuer);
        }
        game.systems
            .diplomacy
            .city_states
            .get_mut(&self.issuer)
            .unwrap()
            .quests
            .insert(self.target, quest);
        let mut events = Vec::new();
        finish_action(rules, game, &mut events);
        events
    }
}

fn diplomatic_actor(game: &Game, actor: PlayerId) -> Result<&Player, String> {
    let p = game.players.get(actor).ok_or("unknown diplomatic actor")?;
    if !p.alive {
        return Err("eliminated diplomatic actor".into());
    }
    Ok(p)
}

fn require_diplomatic_actor_kind(p: &Player, allow_city_state: bool) -> Result<(), String> {
    if p.kind == PlayerKind::Major || allow_city_state && p.kind == PlayerKind::CityState {
        Ok(())
    } else {
        Err("major civilization required, except city-state treaty responses".into())
    }
}

fn response_offer(game: &Game, actor: PlayerId, id: u32) -> Result<&Offer, String> {
    require_diplomatic_actor_kind(diplomatic_actor(game, actor)?, true)?;
    let offer = game
        .systems
        .diplomacy
        .offers
        .get(id as usize)
        .ok_or("unknown offer")?;
    if !pending_offer_response(game, actor, offer) {
        return Err("offer is not pending for this player".into());
    }
    Ok(offer)
}

pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    if let Command::Respond { offer, .. } = cmd {
        return response_offer(game, actor, *offer).map(|_| ());
    }
    if let Command::RespondDefection { city, accept } = cmd {
        return prepare_defection_response(rules, game, actor, *city, *accept).map(|_| ());
    }
    match cmd {
        Command::Propose {
            target,
            give,
            receive,
            duration,
        } => {
            return OfferProposal::prepare(rules, game, actor, *target, (give, receive), *duration)
                .map(|_| ());
        }
        Command::RenewAlliance { target } => {
            return OfferProposal::prepare_renewal(game, actor, *target).map(|_| ());
        }
        Command::SendMission { target, embassy } => {
            return MissionProposal::prepare(game, actor, *target, *embassy).map(|_| ());
        }
        Command::Withdraw { offer } => {
            return OfferWithdrawal::prepare(game, actor, *offer).map(|_| ());
        }
        Command::Denounce { target } => {
            return DenouncementPlan::prepare(game, actor, *target).map(|_| ());
        }
        Command::DeclareWar {
            target,
            casus_belli,
        } => {
            return WarDeclarationPlan::prepare(rules, game, actor, *target, *casus_belli)
                .map(|_| ());
        }
        Command::MakePeace { city_state } => {
            return CityStatePeacePlan::prepare(game, actor, *city_state).map(|_| ());
        }
        Command::RequestPromise { target, kind } => {
            return PromiseRequest::prepare(game, actor, *target, *kind).map(|_| ());
        }
        Command::RespondPromise { promise, accept } => {
            return PromiseResponse::prepare(game, actor, *promise, *accept).map(|_| ());
        }
        Command::AppointGovernor { .. }
        | Command::AssignGovernor { .. }
        | Command::PromoteGovernor { .. } => {
            return GovernorPlan::prepare(game, actor, cmd).map(|_| ());
        }
        Command::SendEnvoy { city_state } => {
            return EnvoyDispatch::validate(game, actor, *city_state).map(|_| ());
        }
        Command::IssueQuest { target, quest } => {
            return validate_quest_offer(rules, game, actor, target, quest);
        }
        _ => {}
    }
    let p = diplomatic_actor(game, actor)?;
    require_diplomatic_actor_kind(p, false)?;
    match cmd {
        Command::LevyArmy { city_state } => validate_levy(rules, game, actor, *city_state),
        Command::Propose { .. }
        | Command::RenewAlliance { .. }
        | Command::SendMission { .. }
        | Command::Withdraw { .. }
        | Command::Denounce { .. }
        | Command::DeclareWar { .. }
        | Command::MakePeace { .. }
        | Command::IssueQuest { .. }
        | Command::Respond { .. }
        | Command::RespondDefection { .. }
        | Command::RequestPromise { .. }
        | Command::RespondPromise { .. }
        | Command::AppointGovernor { .. }
        | Command::AssignGovernor { .. }
        | Command::PromoteGovernor { .. }
        | Command::SendEnvoy { .. } => unreachable!(),
    }
}

fn require_no_pending_offer(game: &Game, actor: PlayerId, target: PlayerId) -> Result<(), String> {
    if game.systems.diplomacy.offers.iter().any(|offer| {
        offer.proposer == actor
            && offer.target == target
            && !offer.resolved
            && offer.expires > game.turn
    }) {
        return Err("an offer is already pending for this pair".into());
    }
    Ok(())
}

const OFFER_RESPONSE_TURNS: u32 = 10;

fn proposed_offer_expiry(turn: u32) -> Result<u32, &'static str> {
    turn.checked_add(OFFER_RESPONSE_TURNS)
        .ok_or("diplomatic offer expiry exceeds the supported turn range")
}

pub(crate) struct OfferProposal {
    proposer: PlayerId,
    target: PlayerId,
    duration: u32,
    expires: u32,
    alliance_renewal: Option<AllianceKind>,
}

impl OfferProposal {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        proposer: PlayerId,
        target: PlayerId,
        (give, receive): (&Terms, &Terms),
        duration: u32,
    ) -> Result<Self, String> {
        require_diplomatic_actor_kind(diplomatic_actor(game, proposer)?, false)?;
        require_no_pending_offer(game, proposer, target)?;
        validate_proposal(rules, game, proposer, target, give, receive, duration)?;
        let expires = proposed_offer_expiry(game.turn)?;
        Ok(Self {
            proposer,
            target,
            duration,
            expires,
            alliance_renewal: None,
        })
    }

    pub(crate) fn prepare_renewal(
        game: &Game,
        proposer: PlayerId,
        target: PlayerId,
    ) -> Result<Self, String> {
        let renewal = alliances::AllianceRenewal::prepare(game, proposer, target)?;
        require_no_pending_offer(game, proposer, target)?;
        Ok(Self {
            proposer,
            target,
            duration: 0,
            expires: proposed_offer_expiry(game.turn)?,
            alliance_renewal: Some(renewal.kind),
        })
    }

    pub(crate) fn apply(
        self,
        rules: &Ruleset,
        game: &mut Game,
        give: Terms,
        receive: Terms,
    ) -> Vec<String> {
        game.systems.diplomacy.offers.push(Offer {
            proposer: self.proposer,
            target: self.target,
            give,
            receive,
            alliance_renewal: self.alliance_renewal,
            duration: self.duration,
            expires: self.expires,
            resolved: false,
            outcome: None,
        });
        let mut events = Vec::new();
        finish_action(rules, game, &mut events);
        events
    }

    pub(crate) fn apply_renewal(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        self.apply(rules, game, Terms::default(), Terms::default())
    }
}

pub(crate) struct OfferWithdrawal(u32);

impl OfferWithdrawal {
    pub(crate) fn prepare(game: &Game, actor: PlayerId, id: u32) -> Result<Self, String> {
        let player = diplomatic_actor(game, actor)?;
        require_diplomatic_actor_kind(player, false)?;
        game.systems
            .diplomacy
            .offers
            .get(id as usize)
            .filter(|offer| offer.withdrawable(actor, game.turn, player.kind))
            .ok_or("no pending own offer")?;
        Ok(Self(id))
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let offer = &mut game.systems.diplomacy.offers[self.0 as usize];
        offer.resolved = true;
        offer.outcome = Some(OfferOutcome::Withdrawn);
        let mut events = Vec::new();
        finish_action(rules, game, &mut events);
        events
    }
}

pub(crate) struct OfferResponse {
    id: u32,
    outcome: ResponseOutcome,
}

enum ResponseOutcome {
    Accepted(Box<AcceptedOffer>),
    AllianceRenewed(alliances::AllianceRenewal),
    Declined,
    Unavailable,
}

pub(crate) fn prepare_offer_response(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: u32,
    accept: bool,
) -> Result<OfferResponse, String> {
    let offer = response_offer(game, actor, id)?;
    Ok(OfferResponse::prepare(rules, game, id, offer, accept))
}

impl OfferResponse {
    fn prepare(rules: &Ruleset, game: &Game, id: u32, offer: &Offer, accept: bool) -> Self {
        let outcome = if !accept {
            ResponseOutcome::Declined
        } else if let Some(kind) = offer.alliance_renewal {
            let renewal = alliances::AllianceRenewal::prepare(game, offer.proposer, offer.target);
            match renewal {
                Ok(plan) if plan.kind == kind && offer.has_valid_renewal_shape(game) => {
                    ResponseOutcome::AllianceRenewed(plan)
                }
                _ => ResponseOutcome::Unavailable,
            }
        } else {
            match prepare_acceptance(rules, game, offer) {
                Ok(plan) => ResponseOutcome::Accepted(Box::new(plan)),
                Err(_) => ResponseOutcome::Unavailable,
            }
        };
        Self { id, outcome }
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let offer = &mut game.systems.diplomacy.offers[self.id as usize];
        offer.resolved = true;
        offer.outcome = Some(match &self.outcome {
            ResponseOutcome::Accepted(_) | ResponseOutcome::AllianceRenewed(_) => {
                OfferOutcome::Accepted
            }
            ResponseOutcome::Declined => OfferOutcome::Declined,
            ResponseOutcome::Unavailable => OfferOutcome::Unavailable,
        });
        match self.outcome {
            ResponseOutcome::Accepted(plan) => accept_offer(rules, game, self.id, *plan),
            ResponseOutcome::AllianceRenewed(plan) => plan.apply(game, self.id),
            ResponseOutcome::Declined => {
                let mut events = Vec::new();
                finish_action(rules, game, &mut events);
                events
            }
            ResponseOutcome::Unavailable => {
                vec!["Offer resolved unavailable; no assets transferred".into()]
            }
        }
    }
}

pub(crate) fn prepare_levy_command(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city_state: PlayerId,
) -> Result<LevyPlan, String> {
    require_diplomatic_actor_kind(diplomatic_actor(game, actor)?, false)?;
    prepare_levy(rules, game, actor, city_state).map_err(str::to_owned)
}

impl LevyPlan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        self.execute(rules, game);
        let mut events = Vec::new();
        finish_action(rules, game, &mut events);
        events
    }
}

fn denouncement_expiry(
    turn: u32,
    relation: Option<&Relationship>,
    own_denouncement_active: bool,
) -> Result<u32, &'static str> {
    if own_denouncement_active || relation.is_some_and(|r| r.at_war || r.friendship || r.alliance) {
        return Err("cannot denounce this player");
    }
    turn.checked_add(30)
        .ok_or("denouncement expiry exceeds the supported turn range")
}

pub(crate) struct DenouncementPlan {
    target: PlayerId,
    denouncement: Denouncement,
}

impl DenouncementPlan {
    pub(crate) fn prepare(game: &Game, actor: PlayerId, target: PlayerId) -> Result<Self, String> {
        require_diplomatic_actor_kind(diplomatic_actor(game, actor)?, false)?;
        if !contact(game, actor, target)
            || treaties::has_permanent_alliance(game, actor, target)
            || game
                .players
                .get(target)
                .is_none_or(|p| p.kind != PlayerKind::Major)
        {
            return Err("cannot denounce this player".into());
        }
        let until = denouncement_expiry(
            game.turn,
            game.diplomacy.relation(actor, target),
            game.systems
                .diplomacy
                .denouncements
                .get(&directed_key(actor, target))
                .is_some_and(|d| d.is_active(game.turn)),
        )?;
        Ok(Self {
            target,
            denouncement: Denouncement {
                by: actor,
                since: game.turn,
                until,
            },
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let actor = self.denouncement.by;
        let direction = directed_key(actor, self.target);
        add_grievances(game, self.target, actor, 25, "denouncement");
        let state = &mut game.systems.diplomacy;
        state.missions.remove(&direction);
        state.missions.remove(&directed_key(self.target, actor));
        state.denouncements.insert(direction, self.denouncement);
        let mut events = Vec::new();
        finish_action(rules, game, &mut events);
        events
    }
}

pub fn apply(_rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    match cmd {
        offer @ (Command::Propose { .. }
        | Command::RenewAlliance { .. }
        | Command::SendMission { .. }
        | Command::Withdraw { .. }
        | Command::Respond { .. }) => match apply_offer_command(_rules, game, actor, offer) {
            Ok(events) => events,
            Err(e) => vec![format!("diplomatic offer command rejected: {e}")],
        },
        Command::RequestPromise { target, kind } => {
            match PromiseRequest::prepare(game, actor, target, kind) {
                Ok(plan) => plan.apply(_rules, game),
                Err(e) => vec![format!("promise request rejected: {e}")],
            }
        }
        Command::RespondPromise { promise, accept } => {
            match PromiseResponse::prepare(game, actor, promise, accept) {
                Ok(plan) => plan.apply(_rules, game),
                Err(e) => vec![format!("promise response rejected: {e}")],
            }
        }
        Command::LevyArmy { city_state } => match prepare_levy(_rules, game, actor, city_state) {
            Ok(plan) => plan.apply(_rules, game),
            Err(e) => vec![format!("levy rejected: {e}")],
        },
        Command::RespondDefection { city, accept } => {
            match prepare_defection_response(_rules, game, actor, city, accept) {
                Ok(response) => response.apply(_rules, game),
                Err(error) => vec![format!("city defection response rejected: {error}")],
            }
        }
        Command::Denounce { target } => match DenouncementPlan::prepare(game, actor, target) {
            Ok(plan) => plan.apply(_rules, game),
            Err(e) => vec![format!("denouncement rejected: {e}")],
        },
        Command::DeclareWar {
            target,
            casus_belli,
        } => match WarDeclarationPlan::prepare(_rules, game, actor, target, casus_belli) {
            Ok(plan) => plan.apply(_rules, game),
            Err(e) => vec![format!("war declaration rejected: {e}")],
        },
        Command::MakePeace { city_state } => {
            match CityStatePeacePlan::prepare(game, actor, city_state) {
                Ok(plan) => plan.apply(_rules, game),
                Err(e) => vec![format!("peace rejected: {e}")],
            }
        }
        command @ (Command::AppointGovernor { .. }
        | Command::AssignGovernor { .. }
        | Command::PromoteGovernor { .. }) => match GovernorPlan::prepare(game, actor, &command) {
            Ok(plan) => plan.apply(_rules, game),
            Err(e) => vec![format!("governor command rejected: {e}")],
        },
        Command::SendEnvoy { city_state } => {
            match EnvoyDispatch::prepare(_rules, game, actor, city_state) {
                Ok(plan) => plan.apply(_rules, game),
                Err(e) => vec![format!("envoy dispatch rejected: {e}")],
            }
        }
        Command::IssueQuest { target, quest } => {
            match QuestIssuePlan::prepare(_rules, game, actor, target, &quest) {
                Ok(plan) => plan.apply(_rules, game, quest),
                Err(e) => vec![format!("quest issue rejected: {e}")],
            }
        }
    }
}

fn finish_action(
    rules: &Ruleset,
    game: &mut Game,
    events: &mut Vec<String>,
) -> BTreeSet<(PlayerId, PlayerId)> {
    let ended_wars = if rules.id == crate::content::STOCK_RULESET_ID {
        settle_stock_suzerainty_change(rules, game, &BTreeSet::new(), events)
    } else {
        let ended_wars = align_city_state_wars(game);
        advance_levies(rules, game);
        ended_wars
    };
    crate::resources::note_city_state_luxury_access(game);
    crate::resources::reconcile_luxury_amenities(rules, game);
    events.push("Diplomatic action completed".into());
    ended_wars
}

fn amani_host(game: &Game, actor: PlayerId) -> Option<PlayerId> {
    let governor = game
        .players
        .get(actor)?
        .governors
        .iter()
        .find(|g| g.kind == GovernorKind::Amani)?;
    Some(game.cities.get(governor.city?)?.owner)
}

fn peaceful_suzerains(
    game: &Game,
    hosts: impl IntoIterator<Item = PlayerId>,
    turn: u32,
) -> BTreeSet<(PlayerId, PlayerId)> {
    hosts
        .into_iter()
        .filter(|&cs| is_living_city_state(game, cs))
        .filter_map(|cs| {
            let major = suzerain_at(game, cs, turn)?;
            (!is_at_war(game, cs, major)).then_some((cs, major))
        })
        .collect()
}

fn is_living_city_state(game: &Game, id: PlayerId) -> bool {
    game.players
        .get(id)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::CityState)
}

fn lost_suzerainties(
    game: &Game,
    previous: impl IntoIterator<Item = (PlayerId, PlayerId)>,
) -> BTreeSet<(PlayerId, PlayerId)> {
    previous
        .into_iter()
        .filter(|&(city_state, former)| suzerain(game, city_state) != Some(former))
        .collect()
}

fn expel_former_suzerains(
    rules: &Ruleset,
    game: &mut Game,
    lost: &BTreeSet<(PlayerId, PlayerId)>,
    events: &mut Vec<String>,
) {
    border_expulsion::relocate(
        rules,
        game,
        border_expulsion::AccessLoss::LostSuzerainty(lost),
        events,
    );
}

fn settle_stock_suzerainty_change(
    rules: &Ruleset,
    game: &mut Game,
    lost: &BTreeSet<(PlayerId, PlayerId)>,
    events: &mut Vec<String>,
) -> BTreeSet<(PlayerId, PlayerId)> {
    let mut ended_wars = clear_stale_city_state_wars(game);
    expel_former_suzerains(rules, game, lost, events);
    events.extend(advance_levies(rules, game));
    inherit_city_state_wars(game, &mut ended_wars);
    ended_wars
}

fn settle_suzerainty_change(
    rules: &Ruleset,
    game: &mut Game,
    previous: BTreeSet<(PlayerId, PlayerId)>,
    events: &mut Vec<String>,
) {
    let lost = lost_suzerainties(game, previous);
    crate::resources::note_city_state_luxury_access(game);
    crate::resources::reconcile_luxury_amenities(rules, game);
    if lost.is_empty() {
        return;
    }
    if rules.id == crate::content::STOCK_RULESET_ID {
        settle_stock_suzerainty_change(rules, game, &lost, events);
    } else {
        align_city_state_wars(game);
        events.extend(advance_levies(rules, game));
        expel_former_suzerains(rules, game, &lost, events);
    }
}

/// Settle authored Amani assignments whose round deadline has arrived.
pub(crate) fn establish_city_state_governors(
    rules: &Ruleset,
    game: &mut Game,
    events: &mut Vec<String>,
) {
    let due = game.players.iter().filter_map(|(_, p)| {
        let governor = p.governors.iter().find(|g| {
            p.alive
                && p.kind == PlayerKind::Major
                && g.kind == GovernorKind::Amani
                && g.established_turn == game.turn
        })?;
        Some(game.cities.get(governor.city?)?.owner)
    });
    let due: BTreeSet<_> = due.collect();
    let previous = peaceful_suzerains(game, due.iter().copied(), game.turn.saturating_sub(1));
    settle_suzerainty_change(rules, game, previous, events);
    for host in due {
        crate::environment::refresh_cardiff_power(rules, game, host);
    }
}

/// Advance stock tenure before the owner's cities settle and report any new abilities.
pub(crate) fn advance_stock_governor_activation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) -> bool {
    let pending_amani_host = game.players.get(actor).and_then(|player| {
        let amani = player
            .governors
            .iter()
            .find(|g| g.kind == GovernorKind::Amani && g.stock_establishment.is_some())?;
        let city = amani.city?;
        if amani.return_establishment_delay(city, game.turn) != Some(1) {
            return None;
        }
        let host = game.cities.get(city)?.owner;
        is_living_city_state(game, host).then_some(host)
    });
    let previous = peaceful_suzerains(game, pending_amani_host, game.turn);
    let established = advance_stock_governors(game, actor);
    if let Some(host) = pending_amani_host {
        let newly_suzerain = previous.is_empty() && suzerain(game, host) == Some(actor);
        settle_suzerainty_change(rules, game, previous, events);
        if newly_suzerain {
            settle_stock_suzerainty_change(rules, game, &BTreeSet::new(), events);
        }
        crate::environment::refresh_cardiff_power(rules, game, host);
    }
    for &(kind, city) in &established {
        if kind == GovernorKind::Reyna && has_renewable_subsidizer(game, city) {
            crate::environment::refresh_city_free_power(rules, game, city);
        }
    }
    !established.is_empty()
}

pub(crate) fn neutralize_governors_of_kind(
    rules: &Ruleset,
    game: &mut Game,
    actors: Vec<PlayerId>,
    kind: GovernorKind,
    turns: u32,
    events: &mut Vec<String>,
) {
    let hosts = if kind == GovernorKind::Amani {
        actors
            .iter()
            .filter_map(|&actor| amani_host(game, actor))
            .collect()
    } else {
        BTreeSet::new()
    };
    let previous = peaceful_suzerains(game, hosts.iter().copied(), game.turn);
    for actor in actors {
        neutralize_assigned_governor(rules, game, actor, kind.into(), turns);
    }
    settle_suzerainty_change(rules, game, previous, events);
    if rules.id == crate::content::STOCK_RULESET_ID {
        for host in hosts {
            crate::environment::refresh_cardiff_power(rules, game, host);
        }
    }
}
fn owns_completed_district(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: DistrictKind,
) -> bool {
    game.districts.iter().any(|(_, d)| {
        crate::production::district_completed(d)
            && game.cities.get(d.city).is_some_and(|c| c.owner == actor)
            && civilization::infrastructure::same_family(
                rules,
                ContentKind::District,
                d.kind.as_str(),
                kind.as_str(),
            )
    })
}
fn has_active_route_to(game: &Game, actor: PlayerId, target: PlayerId) -> bool {
    game.trade_routes.iter().any(|(_, r)| {
        r.owner == actor
            && game
                .cities
                .get(r.destination)
                .is_some_and(|c| c.owner == target)
    })
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    advance_stock_levy_activation(rules, game, actor)
}
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = settle_round_quests(rules, game);
    events.extend(settle_round_relations(rules, game));
    events.extend(expire_agreements(rules, game));
    crate::resources::reconcile_luxury_amenities(rules, game);
    events
}

pub(crate) fn settle_round_relations(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let events = reconcile_luxury_leases(rules, game);
    advance_alliances(rules, game);
    expire_relations(rules, game);
    advance_negotiation(rules, game);
    advance_levies(rules, game);
    advance_envoy_influence(rules, game);
    align_city_state_wars(game);
    crate::resources::note_city_state_luxury_access(game);
    if rules.id != crate::content::STOCK_RULESET_ID {
        heal_moksha_units(game);
    }
    events
}

pub(crate) fn settle_round_quests(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    ensure_city_states(game);
    reconcile_great_person_quests(rules, game);
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let mut events = Vec::new();
    let quests: Vec<_> = game
        .systems
        .diplomacy
        .city_states
        .iter()
        .flat_map(|(&cs, s)| s.quests.iter().map(move |(&p, q)| (cs, p, q.clone())))
        .collect();
    for (cs, p, q) in quests {
        if crate::systems::is_at_war(game, p, cs)
            || (stock && matches!(q, Quest::BoostTechnology(_) | Quest::BoostCivic(_)))
        {
            continue;
        }
        let done = match &q {
            Quest::BoostTechnology(k) => game
                .players
                .get(p)
                .is_some_and(|p| p.boosted_techs.contains(k)),
            Quest::BoostCivic(k) => game
                .players
                .get(p)
                .is_some_and(|p| p.boosted_civics.contains(k)),
            Quest::RecruitGreatPerson(_)
            | Quest::TrainUnit(_)
            | Quest::ConvertReligion
            | Quest::ConstructDistrict(_)
            | Quest::TradeRoute
            | Quest::DestroyBarbarianOutpost(_)
            | Quest::ConvertCityStateReligion(_)
            | Quest::ClearBarbarianOutpost => false,
            Quest::Research(k) => game
                .players
                .get(p)
                .is_some_and(|p| p.technologies.contains(k)),
        };
        if done {
            if complete_quest(rules, game, cs, p, &q) {
                events.push(format!("Quest completed for city-state {}", cs.0));
            }
        } else if boost_quest_impossible(game, p, &q) {
            fail_quest(game, cs, p, &q);
        }
    }
    events
}
struct CityStateRegistration {
    state: CityState,
    roster_entry: Option<&'static CityStateDefinition>,
}

impl CityStateRegistration {
    fn new(player: &Player, index: usize) -> Self {
        let roster_entry = (player.civilization == "city_state")
            .then(|| &CITY_STATE_ROSTER[index % CITY_STATE_ROSTER.len()]);
        let key = if let Some(entry) = roster_entry {
            entry.key.to_owned()
        } else if player.civilization.is_empty() {
            player.name.to_lowercase().replace(' ', "_")
        } else {
            player.civilization.to_string()
        };
        let category = roster_entry
            .or_else(|| city_state_definition(&key))
            .map_or(CityStateCategory::Trade, |d| d.category);
        Self {
            state: CityState {
                identity: CityStateIdentity::from_key(key),
                category,
                quests: BTreeMap::new(),
            },
            roster_entry,
        }
    }

    fn insert(self, game: &mut Game, id: PlayerId) {
        if let Some(entry) = self.roster_entry {
            let p = game.players.get_mut(id).unwrap();
            p.civilization = entry.key.into();
            p.name = entry.name.into();
        }
        game.systems.diplomacy.city_states.insert(id, self.state);
    }
}

pub fn ensure_city_states(game: &mut Game) {
    let missing: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::CityState)
        .enumerate()
        .filter(|(_, (id, _))| !game.systems.diplomacy.city_states.contains_key(id))
        .map(|(index, (id, player))| (id, CityStateRegistration::new(player, index)))
        .collect();
    for (id, registration) in missing {
        registration.insert(game, id);
    }
}
/// Counts real envoys plus an established Amani; no policy is selected.
pub fn effective_envoys(game: &Game, actor: PlayerId, city_state: PlayerId) -> u32 {
    game.players.get(actor).map_or(0, |p| {
        effective_envoys_at(game, p, city_state, 0, game.turn)
    })
}

pub(crate) fn max_effective_envoys_received(game: &Game, city_state: PlayerId) -> u32 {
    game.players
        .iter()
        .filter(|(_, player)| player.alive)
        .map(|(_, player)| effective_envoys_at(game, player, city_state, 0, game.turn))
        .max()
        .unwrap_or_default()
}

fn effective_envoys_at(
    game: &Game,
    p: &Player,
    city_state: PlayerId,
    placed: u32,
    turn: u32,
) -> u32 {
    let bonus = p.governors.iter().any(|g| {
        g.kind == GovernorKind::Amani
            && g.is_established(turn)
            && g.city
                .and_then(|id| game.cities.get(id))
                .is_some_and(|c| c.owner == city_state)
    }) as u32
        * 2;
    let total = p
        .envoys
        .get(&city_state)
        .copied()
        .unwrap_or(0)
        .saturating_add(placed)
        .saturating_add(bonus);
    if bonus > 0
        && p.governors.iter().any(|g| {
            g.kind == GovernorKind::Amani
                && g.promotions.contains_id(Promotion::Puppeteer)
                && g.city
                    .and_then(|id| game.cities.get(id))
                    .is_some_and(|c| c.owner == city_state)
        })
    {
        total.saturating_mul(2)
    } else {
        total
    }
}
pub fn suzerain(game: &Game, city_state: PlayerId) -> Option<PlayerId> {
    suzerain_at(game, city_state, game.turn)
}

fn suzerain_at(game: &Game, city_state: PlayerId, turn: u32) -> Option<PlayerId> {
    // A major needs at least three effective envoys to become Suzerain.
    let mut highest = 2;
    let mut leader = None;
    for (id, p) in game
        .players
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
    {
        let envoys = effective_envoys_at(game, p, city_state, 0, turn);
        if envoys > highest {
            highest = envoys;
            leader = Some(id);
        } else if envoys == highest {
            leader = None;
        }
    }
    leader
}
pub fn validate_state(_rules: &Ruleset, game: &Game) -> Result<(), String> {
    first_impressions::validate(game)?;
    agendas::validate(game)?;
    opinion::validate(game)?;
    for (&cs, state) in &game.systems.diplomacy.city_states {
        for (&recipient, quest) in &state.quests {
            if let Quest::DestroyBarbarianOutpost(plot) = quest
                && (!game.world.camps.contains_key(plot)
                    || game
                        .players
                        .get(cs)
                        .is_none_or(|p| p.kind != PlayerKind::CityState)
                    || game
                        .players
                        .get(recipient)
                        .is_none_or(|p| p.kind != PlayerKind::Major))
            {
                return Err("invalid pending outpost quest".into());
            }
            if let Quest::ConvertCityStateReligion(faith) = quest
                && game
                    .world
                    .religions
                    .get(*faith)
                    .is_none_or(|religion| religion.founder != recipient)
            {
                return Err("invalid pending City-State conversion quest".into());
            }
        }
    }
    for (&cs, recipients) in &game.systems.diplomacy.last_completed_stock_quest {
        if game
            .players
            .get(cs)
            .is_none_or(|p| p.kind != PlayerKind::CityState)
            || recipients.keys().any(|&recipient| {
                game.players
                    .get(recipient)
                    .is_none_or(|p| p.kind != PlayerKind::Major)
            })
        {
            return Err("invalid completed City-State quest history".into());
        }
    }
    for &(cs, recipient) in &game.systems.diplomacy.quest_war_suspended {
        if game
            .players
            .get(cs)
            .is_none_or(|p| p.kind != PlayerKind::CityState)
            || game
                .players
                .get(recipient)
                .is_none_or(|p| p.kind != PlayerKind::Major)
            || game
                .systems
                .diplomacy
                .city_states
                .get(&cs)
                .is_some_and(|s| s.quests.contains_key(&recipient))
        {
            return Err("invalid quest war suspension".into());
        }
    }
    for &(cs, recipient, era) in &game.systems.diplomacy.quest_failed_era {
        if game
            .players
            .get(cs)
            .is_none_or(|p| p.kind != PlayerKind::CityState)
            || game
                .players
                .get(recipient)
                .is_none_or(|p| p.kind != PlayerKind::Major)
            || game
                .systems
                .diplomacy
                .quest_completed_era
                .contains(&(cs, recipient, era))
            || era > game.world.era
        {
            return Err("invalid failed quest history".into());
        }
    }
    for (actor, p) in game.players.iter() {
        let mut assigned = std::collections::BTreeSet::new();
        let mut seen = std::collections::BTreeSet::new();
        for g in &p.governors {
            validate_governor_promotions(g)?;
            let kind = g.kind.known().ok_or("unknown governor kind")?;
            if !seen.insert(kind) {
                return Err("duplicate governor".into());
            }
            if let Some(city) = g.city {
                valid_governor_city(game, actor, kind, city)?;
                if !assigned.insert(city) {
                    return Err("two governors assigned to one city".into());
                }
                if game.cities.get(city).unwrap().owner == actor
                    && game.cities.get(city).unwrap().governor.as_deref() != Some(kind.key())
                {
                    return Err("city governor marker disagrees with assignment".into());
                }
            }
            for (&city, &departure) in &g.established_departures {
                if departure.turn() > game.turn {
                    return Err("future governor departure".into());
                }
                if let GovernorDeparture::Partial { progress, .. } = departure
                    && (progress == 0 || progress >= kind.establishment() || g.city == Some(city))
                {
                    return Err("invalid partial governor establishment".into());
                }
                validate_governor_memory_city(game, actor, p, kind, city)?;
            }
            if let Some(establishment) = &g.stock_establishment {
                if game.ruleset_id != crate::content::STOCK_RULESET_ID
                    || !g.established_departures.is_empty()
                    || g.city.is_some() && establishment.recovery_remaining > 0
                {
                    return Err("invalid stock governor establishment".into());
                }
                for (&city, &progress) in &establishment.tenure {
                    if progress == 0 || progress > kind.establishment() {
                        return Err("invalid stock governor tenure".into());
                    }
                    validate_governor_memory_city(game, actor, p, kind, city)?;
                }
            }
        }
    }
    for d in &game.systems.diplomacy.offers {
        if d.proposer == d.target
            || d.alliance_renewal.is_some() && !d.has_valid_renewal_shape(game)
            || game.players.get(d.proposer).is_none()
            || game.players.get(d.target).is_none()
            || !d.has_valid_stored_duration(game)
        {
            return Err("invalid persisted diplomatic offer".into());
        }
        for terms in [&d.give, &d.receive] {
            validate_persisted_terms(_rules, terms)?;
        }
    }
    let state = &game.systems.diplomacy;
    for (&key, declaration) in &state.stock_alliance_declarations {
        let valid = game.ruleset_id == crate::content::STOCK_RULESET_ID
            && declaration.declared_turn() <= game.turn
            && state.alliances.get(&key).is_some_and(|alliance| {
                state
                    .offers
                    .get(declaration.agreement as usize)
                    .is_some_and(|offer| {
                        offer.resolved
                            && offer.outcome == Some(OfferOutcome::Accepted)
                            && Diplomacy::key(offer.proposer, offer.target) == key
                            && offer.give.alliance == Some(alliance.kind)
                            && offer.receive.alliance == Some(alliance.kind)
                            && declaration.declared_turn() <= alliance.until
                    })
                    && declaration.renewal.is_none_or(|renewal| {
                        renewal.turn >= declaration.turn
                            && renewal.initial_until >= declaration.turn
                            && state
                                .offers
                                .get(renewal.offer as usize)
                                .is_some_and(|offer| {
                                    offer.resolved
                                        && offer.outcome == Some(OfferOutcome::Accepted)
                                        && Diplomacy::key(offer.proposer, offer.target) == key
                                        && offer.alliance_renewal == Some(alliance.kind)
                                        && offer
                                            .expires
                                            .checked_sub(OFFER_RESPONSE_TURNS)
                                            .is_some_and(|requested| requested <= renewal.turn)
                                        && renewal.turn < offer.expires
                                })
                    })
            });
        if !valid {
            return Err("invalid stock alliance declaration".into());
        }
    }
    for t in &game.systems.diplomacy.treaties {
        if t.from == t.to || game.players.get(t.from).is_none() || game.players.get(t.to).is_none()
        {
            return Err("treaty references invalid player".into());
        }
        validate_persisted_terms(_rules, &t.terms)?;
    }
    for (&key, w) in &game.systems.diplomacy.wars {
        let a = PlayerId((key >> 32) as u32);
        let b = PlayerId(key as u32);
        if a == b
            || game.players.get(a).is_none()
            || game.players.get(b).is_none()
            || w.aggressor != a && w.aggressor != b
        {
            return Err("invalid war record".into());
        }
    }
    for (&key, &target) in &game.systems.diplomacy.joint_war_targets {
        let a = PlayerId((key >> 32) as u32);
        let b = PlayerId(key as u32);
        if a >= b
            || a == target
            || b == target
            || [a, b, target].iter().any(|&id| !game.players.contains(id))
        {
            return Err("invalid Joint War target".into());
        }
    }
    for (&city, intent) in &game.systems.diplomacy.defections {
        if !valid_defection(game, city, intent) {
            return Err("invalid pending Loyalty disposition".into());
        }
    }
    let mut agreement_directions = std::collections::BTreeSet::new();
    for treaty in &game.systems.diplomacy.treaties {
        if !agreement_directions.insert((treaty.agreement, treaty.from, treaty.to))
            || !game.systems.diplomacy.treaties.iter().any(|other| {
                other.agreement == treaty.agreement
                    && other.from == treaty.to
                    && other.to == treaty.from
                    && other.until == treaty.until
            })
        {
            return Err("invalid paired treaty agreement".into());
        }
        let offer = game
            .systems
            .diplomacy
            .offers
            .get(treaty.agreement as usize)
            .ok_or("treaty references unknown agreement")?;
        if offer.outcome != Some(OfferOutcome::Accepted)
            || !offer.resolved
            || Diplomacy::key(offer.proposer, offer.target)
                != Diplomacy::key(treaty.from, treaty.to)
            || treaty.terms
                != if treaty.from == offer.proposer {
                    offer.give.clone()
                } else {
                    offer.receive.clone()
                }
        {
            return Err("invalid treaty agreement identity".into());
        }
    }
    for (&agreement, terms) in &game.systems.diplomacy.gold_installments {
        let valid = game
            .systems
            .diplomacy
            .offers
            .get(agreement as usize)
            .is_some_and(|offer| {
                let gold = offer.give.gold_per_turn > 0 || offer.receive.gold_per_turn > 0;
                let luxuries =
                    !offer.give.luxuries.is_empty() || !offer.receive.luxuries.is_empty();
                let open_borders = offer.give.open_borders || offer.receive.open_borders;
                let until = terms.enacted.saturating_add(offer.duration);
                let until = terms
                    .non_trade_severed
                    .map_or(until, |turn| turn.min(until));
                (gold
                    || luxuries && terms.luxuries_registered.is_some()
                    || open_borders && terms.open_borders_registered.is_some())
                    && (!terms.registered || gold)
                    && (terms.luxuries_registered != Some(true) || luxuries)
                    && (terms.open_borders_registered != Some(true) || open_borders)
                    && terms
                        .non_trade_severed
                        .is_none_or(|turn| turn >= terms.enacted && turn <= game.turn)
                    && (!gold || terms.registered || terms.until() <= game.turn)
                    && agreement_directions.contains(&(agreement, offer.proposer, offer.target))
                    && game
                        .systems
                        .diplomacy
                        .treaties
                        .iter()
                        .any(|treaty| treaty.agreement == agreement && treaty.until == until)
            });
        if !valid || terms.enacted > game.turn {
            return Err("invalid ongoing deal registration".into());
        }
    }
    validate_negotiation_state(game)?;
    validate_citystate_state(_rules, game)?;
    Ok(())
}

fn validate_persisted_terms(rules: &Ruleset, terms: &Terms) -> Result<(), String> {
    if terms.gold < 0
        || terms.gold_per_turn < 0
        || terms.diplomatic_favor < 0
        || terms.luxuries.iter().any(|(key, n)| {
            *n <= 0
                || rules
                    .resources
                    .get(key)
                    .is_none_or(|r| r.class != crate::rules::ResourceClass::Luxury)
        })
        || terms.resources.iter().any(|(key, &n)| {
            n <= 0
                || rules
                    .resources
                    .get(key)
                    .is_none_or(|r| r.class != crate::rules::ResourceClass::Strategic)
        })
    {
        Err("invalid persisted diplomatic terms".into())
    } else {
        Ok(())
    }
}
fn apply_offer_command(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    command: Command,
) -> Result<Vec<String>, String> {
    match command {
        Command::Propose {
            target,
            give,
            receive,
            duration,
        } => {
            let plan =
                OfferProposal::prepare(rules, game, actor, target, (&give, &receive), duration)?;
            Ok(plan.apply(rules, game, give, receive))
        }
        Command::RenewAlliance { target } => {
            let plan = OfferProposal::prepare_renewal(game, actor, target)?;
            Ok(plan.apply_renewal(rules, game))
        }
        Command::SendMission { target, embassy } => {
            Ok(MissionProposal::prepare(game, actor, target, embassy)?.apply(rules, game))
        }
        Command::Withdraw { offer } => {
            Ok(OfferWithdrawal::prepare(game, actor, offer)?.apply(rules, game))
        }
        Command::Respond { offer, accept } => {
            Ok(prepare_offer_response(rules, game, actor, offer, accept)?.apply(rules, game))
        }
        _ => unreachable!("offer preparation requires an offer command"),
    }
}

/// Transaction entry point for integrations that do not use the engine command dispatcher.
/// Validation performs no mutation; all assets are rechecked at acceptance.
pub fn apply_checked(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    command: Command,
) -> Result<Vec<String>, String> {
    let mut events = match command {
        offer @ (Command::Propose { .. }
        | Command::RenewAlliance { .. }
        | Command::SendMission { .. }
        | Command::Withdraw { .. }
        | Command::Respond { .. }) => apply_offer_command(rules, game, actor, offer)?,
        Command::RespondDefection { city, accept } => {
            prepare_defection_response(rules, game, actor, city, accept)?.apply(rules, game)
        }
        Command::RequestPromise { target, kind } => {
            PromiseRequest::prepare(game, actor, target, kind)?.apply(rules, game)
        }
        Command::RespondPromise { promise, accept } => {
            PromiseResponse::prepare(game, actor, promise, accept)?.apply(rules, game)
        }
        Command::LevyArmy { city_state } => {
            prepare_levy_command(rules, game, actor, city_state)?.apply(rules, game)
        }
        Command::Denounce { target } => {
            DenouncementPlan::prepare(game, actor, target)?.apply(rules, game)
        }
        Command::DeclareWar {
            target,
            casus_belli,
        } => {
            WarDeclarationPlan::prepare(rules, game, actor, target, casus_belli)?.apply(rules, game)
        }
        Command::MakePeace { city_state } => {
            CityStatePeacePlan::prepare(game, actor, city_state)?.apply(rules, game)
        }
        command @ (Command::AppointGovernor { .. }
        | Command::AssignGovernor { .. }
        | Command::PromoteGovernor { .. }) => {
            GovernorPlan::prepare(game, actor, &command)?.apply(rules, game)
        }
        Command::SendEnvoy { city_state } => {
            EnvoyDispatch::prepare(rules, game, actor, city_state)?.apply(rules, game)
        }
        Command::IssueQuest { target, quest } => {
            QuestIssuePlan::prepare(rules, game, actor, target, &quest)?.apply(rules, game, quest)
        }
    };
    events.extend(reconcile_luxury_leases(rules, game));
    crate::culture::reconcile_archaeologists(rules, game);
    Ok(events)
}

fn can_dispatch_envoy(
    unassigned_envoys: u32,
    at_war: bool,
    has_wartime_alignment: impl FnOnce() -> bool,
) -> bool {
    unassigned_envoys > 0 && (!at_war || has_wartime_alignment())
}

pub(crate) struct EnvoyDispatch(EnvoyPlacement);

impl EnvoyDispatch {
    fn validate(game: &Game, actor: PlayerId, city_state: PlayerId) -> Result<&Player, String> {
        let p = diplomatic_actor(game, actor)?;
        require_diplomatic_actor_kind(p, false)?;
        if !p.met.contains(&city_state)
            || !is_living_city_state(game, city_state)
            || !can_dispatch_envoy(
                p.unassigned_envoys,
                is_at_war(game, actor, city_state),
                || aligned_enemy_suzerain(game, actor, city_state).is_some(),
            )
        {
            return Err("cannot send envoy".into());
        }
        Ok(p)
    }

    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        city_state: PlayerId,
    ) -> Result<Self, String> {
        let p = Self::validate(game, actor, city_state)?;
        Ok(Self(prepare_envoy_placement(
            rules,
            game,
            actor,
            p,
            city_state,
            EnvoyAward::Dispatch,
        )))
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self(placement) = self;
        game.players
            .get_mut(placement.actor)
            .unwrap()
            .unassigned_envoys -= 1;
        let mut events = apply_envoy_placement(rules, game, placement);
        finish_action(rules, game, &mut events);
        events
    }
}

#[derive(Clone, Copy)]
enum EnvoyAward {
    Dispatch,
    Quest,
    Automatic(u32),
    Liberation(u32),
}

/// Award automatic Envoys, such as first contact or a Great Person's ability.
pub fn grant_envoys(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city_state: PlayerId,
    count: u32,
) {
    place_envoys(rules, game, actor, city_state, EnvoyAward::Automatic(count));
}

pub(crate) fn has_received_city_state_envoy(
    game: &Game,
    actor: PlayerId,
    city_state: PlayerId,
) -> bool {
    game.players
        .get(actor)
        .is_some_and(|p| p.envoys.get(&city_state).copied().unwrap_or(0) > 0)
        || game
            .systems
            .diplomacy
            .envoy_history
            .get(&city_state)
            .is_some_and(|history| history.contains(&actor))
}

fn record_envoy_presence(state: &mut State, actor: PlayerId, city_state: PlayerId, count: u32) {
    if count > 0 {
        state
            .envoy_history
            .entry(city_state)
            .or_default()
            .insert(actor);
    }
}

fn clear_city_state_envoys(
    state: &mut State,
    actor: PlayerId,
    player: &mut Player,
    city_state: PlayerId,
) {
    if let Some(count) = player.envoys.remove(&city_state) {
        record_envoy_presence(state, actor, city_state, count);
    }
}

pub(crate) fn remove_city_state_envoys(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city_state: PlayerId,
    count: u32,
) {
    let previous = peaceful_suzerains(game, [city_state], game.turn);
    if let Some(envoys) = game
        .players
        .get_mut(actor)
        .and_then(|p| p.envoys.get_mut(&city_state))
    {
        record_envoy_presence(&mut game.systems.diplomacy, actor, city_state, *envoys);
        *envoys = envoys.saturating_sub(count);
        settle_suzerainty_change(rules, game, previous, &mut Vec::new());
        crate::environment::refresh_cardiff_power(rules, game, city_state);
    }
}

/// Replace the existing envoy assignments as part of Matthew Perry's activation.
pub(crate) fn replace_city_state_envoys(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city_state: PlayerId,
) {
    let previous = peaceful_suzerains(game, [city_state], game.turn);
    let rival_max = game
        .players
        .iter()
        .filter(|(id, _)| *id != actor)
        .filter_map(|(_, p)| p.envoys.get(&city_state).copied())
        .max()
        .unwrap_or(0);
    for (id, p) in game.players.iter_mut() {
        if id == actor {
            let envoys = p.envoys.entry(city_state).or_default();
            *envoys = (*envoys).max(rival_max.saturating_add(1)).max(3);
            record_envoy_presence(&mut game.systems.diplomacy, id, city_state, *envoys);
        } else {
            clear_city_state_envoys(&mut game.systems.diplomacy, id, p, city_state);
        }
    }
    settle_suzerainty_change(rules, game, previous, &mut Vec::new());
    crate::environment::refresh_cardiff_power(rules, game, city_state);
}

/// Add actual Envoy presence and dispatch the side effects through one boundary.
fn place_envoys(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city_state: PlayerId,
    award: EnvoyAward,
) -> Vec<String> {
    let Some(p) = game.players.get(actor) else {
        return Vec::new();
    };
    let placement = prepare_envoy_placement(rules, game, actor, p, city_state, award);
    apply_envoy_placement(rules, game, placement)
}

struct EnvoyPlacement {
    actor: PlayerId,
    city_state: PlayerId,
    previous_suzerain: Option<PlayerId>,
    previous_access: bool,
    direct: bool,
    actual: u32,
    border_tiles: u32,
}

fn prepare_envoy_placement(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    p: &Player,
    city_state: PlayerId,
    award: EnvoyAward,
) -> EnvoyPlacement {
    let previous_suzerain = suzerain(game, city_state);
    let previous_access = previous_suzerain.is_some_and(|major| {
        is_living_city_state(game, city_state) && !is_at_war(game, city_state, major)
    });
    let previous = p.envoys.get(&city_state).copied().unwrap_or(0);
    let count = match award {
        EnvoyAward::Dispatch | EnvoyAward::Quest => 1,
        EnvoyAward::Automatic(count) | EnvoyAward::Liberation(count) => count,
    };
    let border_tiles = match award {
        EnvoyAward::Dispatch | EnvoyAward::Quest => {
            // Evaluate the base Envoy before adding this award's bonus copies.
            let effective = effective_envoys_at(game, p, city_state, 1, game.turn);
            u32::from(
                p.alive
                    && p.kind == PlayerKind::Major
                    && effective >= 2
                    && game.players.iter().all(|(id, rival)| {
                        id == actor
                            || !rival.alive
                            || rival.kind != PlayerKind::Major
                            || effective
                                > effective_envoys_at(game, rival, city_state, 0, game.turn)
                    }),
            )
        }
        EnvoyAward::Automatic(_) => 0,
        EnvoyAward::Liberation(count) => count,
    };
    let direct =
        rules.id == crate::content::STOCK_RULESET_ID && matches!(award, EnvoyAward::Liberation(_));
    if direct {
        return EnvoyPlacement {
            actor,
            city_state,
            previous_suzerain,
            previous_access,
            direct,
            actual: count,
            border_tiles,
        };
    }
    use crate::ordinary_content::{PolicyEffect, active_policy_effects};
    let different_government = previous_suzerain
        .filter(|&s| s != actor)
        .and_then(|s| game.players.get(s))
        .is_some_and(|q| q.government != p.government);
    let doubles_envoys = active_policy_effects(rules, game, actor).any(|effect| match effect {
        PolicyEffect::FirstEnvoyDouble => previous == 0,
        PolicyEffect::DifferentGovernmentEnvoyDouble => different_government,
        _ => false,
    });
    let policy_multiplier = if doubles_envoys { 2 } else { 1 };
    let actual = count
        .saturating_mul(policy_multiplier)
        .saturating_mul(crate::civilization::complete::envoy_multiplier(
            rules, game, actor, city_state,
        ))
        .min(u32::MAX - previous);
    EnvoyPlacement {
        actor,
        city_state,
        previous_suzerain,
        previous_access,
        direct,
        actual,
        border_tiles: border_tiles.min(actual),
    }
}

fn apply_envoy_placement(
    rules: &Ruleset,
    game: &mut Game,
    placement: EnvoyPlacement,
) -> Vec<String> {
    let EnvoyPlacement {
        actor,
        city_state,
        previous_suzerain,
        previous_access,
        direct,
        actual,
        border_tiles,
    } = placement;
    let envoys = game
        .players
        .get_mut(actor)
        .unwrap()
        .envoys
        .entry(city_state)
        .or_default();
    let previous = *envoys;
    *envoys = if direct { actual } else { previous + actual };
    let added = envoys.saturating_sub(previous);
    record_envoy_presence(&mut game.systems.diplomacy, actor, city_state, actual);
    if !direct || added > 0 {
        crate::religion::on_envoys_added(game, actor, city_state, added);
    }
    // Religious Unity can grant another Envoy during the conversion hook.
    let displaced = previous_suzerain.filter(|&former| {
        (direct || added > 0 && former != actor) && suzerain(game, city_state) != Some(former)
    });
    let aligned_war = displaced.filter(|&former| {
        is_at_war(game, actor, city_state)
            && aligned_enemy_suzerain(game, actor, city_state) == Some(former)
    });
    let enemy_controller = displaced.filter(|&former| {
        crate::systems::is_at_war(game, actor, former)
            && !crate::systems::is_at_war(game, former, city_state)
    });
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let interrupted = interrupted_envoy_levy(game, city_state, enemy_controller, stock);
    let lost = displaced
        .filter(|_| previous_access)
        .map(|former| (city_state, former))
        .into_iter()
        .collect();
    let mut events = Vec::new();
    if stock {
        settle_stock_suzerainty_change(rules, game, &lost, &mut events);
    } else {
        align_city_state_wars(game);
    }
    if let Some(former_suzerain) = aligned_war
        && !crate::systems::is_at_war(game, actor, city_state)
    {
        historic_moment(
            game,
            actor,
            HistoricMoment::EnemyCityStatePacified {
                city_state,
                former_suzerain,
            },
        );
    }
    if !stock {
        advance_levies(rules, game);
    }
    if let Some((index, former_suzerain)) = interrupted
        && game.systems.diplomacy.levies[index].returned
    {
        historic_moment(
            game,
            actor,
            HistoricMoment::LeviedArmyStandsDown {
                city_state,
                former_suzerain,
            },
        );
    }
    if border_tiles > 0
        && let Some(capital) = game
            .players
            .get(city_state)
            .filter(|p| p.alive && p.kind == PlayerKind::CityState)
            .and_then(|p| p.capital)
        && game
            .cities
            .get(capital)
            .is_some_and(|c| c.owner == city_state)
    {
        crate::city_economy::grant_border_tiles(rules, game, capital, border_tiles);
    }
    if !stock {
        expel_former_suzerains(rules, game, &lost, &mut events);
    }
    crate::environment::refresh_cardiff_power(rules, game, city_state);
    crate::resources::note_city_state_luxury_change(game, city_state);
    crate::resources::reconcile_luxury_amenities(rules, game);
    events
}
