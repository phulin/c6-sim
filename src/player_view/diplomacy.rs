use super::PlayerView;
use crate::{
    action_space::{Availability, Family, TermsBudget},
    diplomacy::{
        self, Alliance, AllianceProgress, ArmyLevy, BorrowedDiplomacy, CityStatePublicView,
        Command, ConquestReport, DecisionScope, Denouncement, DiplomaticIncident,
        DiplomaticMission, EnvoyInfluenceProgress, GoldInstallments, GossipKind, GossipReport,
        GovernorKind, Grievance, LeaderAgendas, LoyaltyBreakdown, Offer, OpinionContribution,
        Promise, Quest, Treaty,
        agendas::{disclosed_hidden_agendas, historical_agenda},
    },
    ids::{CityId, PlayerId},
    model::{Diplomacy, Governor, PlayerKind},
};

impl<'g> PlayerView<'g> {
    /// Historical and Hidden Agendas currently disclosed for one major leader.
    pub fn diplomatic_agendas(&self, subject: PlayerId) -> Option<LeaderAgendas> {
        let owner = self.actor == subject;
        if !owner && !self.player.met.contains(&subject) {
            return None;
        }
        let leader = self.game.players.get(subject)?;
        if leader.kind != PlayerKind::Major {
            return None;
        }
        Some(LeaderAgendas {
            historical: historical_agenda(&leader.leader),
            hidden: disclosed_hidden_agendas(self.game, self.actor, subject),
        })
    }

    /// This player's current Diplomatic First Impression of a met major.
    pub fn diplomatic_first_impression(&self, peer: PlayerId) -> Option<i8> {
        if !self.player.met.contains(&peer) {
            return None;
        }
        diplomacy::first_impressions::first_impression(self.game, self.actor, peer)
    }

    /// Implemented modifiers to a met major's opinion of the active player.
    pub fn diplomatic_opinion(&self, peer: PlayerId) -> Option<Vec<OpinionContribution>> {
        diplomacy::opinion::observed_contributions(self.game, self.actor, peer)
    }

    /// Historical or pending offer involving the active player.
    pub fn diplomatic_offer(&self, id: u32) -> Option<&'g Offer> {
        self.game
            .systems
            .diplomacy
            .offers
            .get(id as usize)
            .filter(|offer| offer.proposer == self.actor || offer.target == self.actor)
    }

    /// Historical or pending promise involving the active player.
    pub fn diplomatic_promise(&self, id: u32) -> Option<&'g Promise> {
        self.game
            .systems
            .diplomacy
            .promises
            .get(id as usize)
            .filter(|promise| promise.by == self.actor || promise.to == self.actor)
    }

    /// This player's outgoing and incoming diplomatic missions with the other party.
    pub fn diplomatic_missions(
        &self,
        peer: PlayerId,
    ) -> impl Iterator<Item = &'g DiplomaticMission> + use<'g> {
        let state = &self.game.systems.diplomacy;
        let mut pairs = [(self.actor, peer), (peer, self.actor)];
        pairs.sort_unstable();
        pairs.into_iter().filter_map(move |(from, to)| {
            if from == to {
                return None;
            }
            state
                .missions
                .get(&diplomacy::directed_key(from, to))
                .filter(|mission| mission.from == from && mission.to == to)
        })
    }

    /// Denouncements between this player and one met peer.
    pub fn diplomatic_denouncements(
        &self,
        peer: PlayerId,
    ) -> impl Iterator<Item = &'g Denouncement> + use<'g> {
        let (actor, state) = (self.actor, &self.game.systems.diplomacy);
        (peer != actor && self.player.met.contains(&peer) && self.game.players.get(peer).is_some())
            .then_some(())
            .into_iter()
            .flat_map(move |()| diplomacy::pair_denouncements(state, actor, peer))
    }

    /// Historical or active Alliance with one partner.
    pub fn diplomatic_alliance(&self, partner: PlayerId) -> Option<&'g Alliance> {
        self.game
            .systems
            .diplomacy
            .alliances
            .get(&Diplomacy::key(self.actor, partner))
            .filter(|alliance| alliance.partner(self.actor) == Some(partner))
    }

    /// Level and rewards of the active player's Alliance with one partner.
    pub fn alliance_progress(&self, partner: PlayerId) -> Option<AllianceProgress> {
        Some(self.diplomatic_alliance(partner)?.progress(self.game))
    }

    /// Directional terms of one accepted deal involving this player.
    pub fn diplomatic_treaties(
        &self,
        agreement: u32,
    ) -> impl Iterator<Item = &'g Treaty> + use<'g> {
        let actor = self.actor;
        self.game
            .systems
            .diplomacy
            .treaties
            .iter()
            .filter(move |treaty| {
                treaty.agreement == agreement && (treaty.from == actor || treaty.to == actor)
            })
    }

    /// Gold per Turn schedule disclosed to the parties to an accepted deal.
    pub fn diplomatic_gold_installments(&self, agreement: u32) -> Option<GoldInstallments> {
        if !self
            .diplomatic_treaties(agreement)
            .any(|treaty| treaty.terms.gold_per_turn > 0)
        {
            return None;
        }
        self.game
            .systems
            .diplomacy
            .gold_installments
            .get(&agreement)
            .map(|terms| terms.gold_schedule())
    }

    /// The active player's projected treasury, recurring income, and installments.
    pub fn diplomatic_terms_budget(&self) -> TermsBudget {
        diplomacy::project_terms_budget(self.rules, self.game, self.actor)
            .expect("the active player exists")
    }

    /// One appointed Governor's assignment, promotions, and known establishment history.
    pub fn owned_governor(&self, kind: GovernorKind) -> Option<Governor> {
        diplomacy::observed_governor(self.player, kind)
    }

    /// The active player's historical and current Army Levies.
    pub fn owned_levies(&self) -> impl Iterator<Item = &'g ArmyLevy> + use<'g> {
        let actor = self.actor;
        self.game
            .systems
            .diplomacy
            .levies
            .iter()
            .filter(move |levy| levy.controller == actor)
    }

    /// The active player's banked Envoy Influence in hundredths.
    pub fn banked_envoy_influence(&self) -> i32 {
        diplomacy::banked_envoy_influence(self.game, self.actor)
    }

    /// Passive Envoy Influence progress for the active player.
    pub fn envoy_influence_progress(&self) -> Option<EnvoyInfluenceProgress> {
        diplomacy::envoy_influence_progress(self.rules, self.game, self.actor, self.player)
    }

    /// Public identity and visible Envoy standings for one met City-State.
    pub fn city_state(&self, peer: PlayerId) -> Option<CityStatePublicView> {
        if !self.player.met.contains(&peer) {
            return None;
        }
        let state = self.game.systems.diplomacy.city_states.get(&peer)?;
        Some(diplomacy::observe_city_state(
            self.game,
            self.actor,
            self.player,
            peer,
            state,
        ))
    }

    /// Payable Gold in hundredths for a selectable Levy Army order.
    pub fn levy_quote(&self, city_state: PlayerId) -> Option<i32> {
        self.diplomacy()?.levy_quote(city_state)
    }

    /// A quest issued by a met city-state to the active player.
    pub fn city_state_quest(&self, issuer: PlayerId) -> Option<&'g Quest> {
        if !self.player.met.contains(&issuer) {
            return None;
        }
        self.game
            .systems
            .diplomacy
            .city_states
            .get(&issuer)?
            .quests
            .get(&self.actor)
    }

    /// The active city-state's current quest for the named recipient.
    pub fn issued_city_state_quest(&self, recipient: PlayerId) -> Option<&'g Quest> {
        self.game
            .systems
            .diplomacy
            .city_states
            .get(&self.actor)?
            .quests
            .get(&recipient)
    }

    /// Current Loyalty breakdown of one owned city.
    pub fn city_loyalty(&self, city: CityId) -> Option<LoyaltyBreakdown> {
        self.owned_city(city)?;
        Some(diplomacy::loyalty_breakdown(self.rules, self.game, city))
    }

    /// Incidents recorded against the active player.
    pub fn diplomatic_incidents(&self) -> impl Iterator<Item = &'g DiplomaticIncident> + use<'g> {
        let actor = self.actor;
        self.game
            .systems
            .diplomacy
            .incidents
            .iter()
            .filter(move |incident| incident.victim == actor)
    }

    /// Grievance events involving the active player. Stock records retain their posted amount.
    pub fn diplomatic_grievances(&self) -> impl Iterator<Item = &'g Grievance> + use<'g> {
        let actor = self.actor;
        self.game
            .systems
            .diplomacy
            .grievances
            .iter()
            .filter(move |grievance| grievance.victim == actor || grievance.offender == actor)
    }

    /// Active player's current Grievance balance with a met player.
    /// Positive points are held by the active player and negative points are owed.
    pub fn diplomatic_grievance_balance(&self, peer: PlayerId) -> Option<i32> {
        if peer == self.actor
            || !self.player.met.contains(&peer)
            || !matches!(
                self.game.players.get(peer)?.kind,
                PlayerKind::Major | PlayerKind::CityState
            )
        {
            return None;
        }
        let limit = i64::from(i32::MAX);
        Some(
            diplomacy::signed_grievance_balance(self.game, self.actor, peer).clamp(-limit, limit)
                as i32,
        )
    }

    /// Conquests in which this player took part or for which they received Gossip.
    pub fn conquest_reports(&self) -> impl Iterator<Item = ConquestReport> + use<'g> {
        let (actor, state) = (self.actor, &self.game.systems.diplomacy);
        state.conquests.iter().filter_map(move |conquest| {
            let disclosed = conquest.conqueror == actor
                || conquest.victim == actor
                || state.gossip.iter().any(|gossip| {
                    gossip.subject == conquest.conqueror
                        && gossip.turn == conquest.turn
                        && gossip.recipients.contains(&actor)
                        && matches!(
                            gossip.kind,
                            GossipKind::CityCaptured { city, previous_owner }
                                if city == conquest.city && previous_owner == conquest.victim
                        )
                });
            disclosed.then_some(ConquestReport {
                city: conquest.city,
                conqueror: conquest.conqueror,
                victim: conquest.victim,
                founder: conquest.founder,
                turn: conquest.turn,
            })
        })
    }

    /// Gossip disclosed to the active player when the reported event occurred.
    pub fn diplomatic_gossip(&self) -> impl Iterator<Item = GossipReport<'g>> + use<'g> {
        let actor = self.actor;
        self.game
            .systems
            .diplomacy
            .gossip
            .iter()
            .filter(move |gossip| gossip.recipients.contains(&actor))
            .map(|gossip| GossipReport {
                turn: gossip.turn,
                subject: gossip.subject,
                kind: &gossip.kind,
            })
    }

    fn diplomacy(&self) -> Option<BorrowedDiplomacy<'_>> {
        if !self.can_offer_unit_orders() {
            return None;
        }
        BorrowedDiplomacy::new(
            self.rules,
            self.game,
            self.actor,
            self.player,
            self.has_published_sightings(),
        )
    }

    /// Relationship, city-state, and negotiated deal choices for one known player.
    pub fn diplomatic_peer_options(&self, target: PlayerId) -> Vec<Family> {
        self.diplomacy()
            .map_or_else(Vec::new, |view| view.peer_options(target))
    }

    /// Withdrawal or response choices for one participant-owned offer.
    pub fn diplomatic_offer_options(&self, offer: u32) -> Vec<Family> {
        self.diplomacy()
            .map_or_else(Vec::new, |view| view.offer_options(offer))
    }

    /// Response choices for a promise addressed to this player.
    pub fn diplomatic_promise_options(&self, promise: u32) -> Vec<Family> {
        self.diplomacy()
            .map_or_else(Vec::new, |view| view.promise_options(promise))
    }

    /// Appointment, assignment, and promotion choices for one governor.
    pub fn diplomatic_governor_options(&self, kind: GovernorKind) -> Vec<Family> {
        self.diplomacy()
            .map_or_else(Vec::new, |view| view.governor_options(kind))
    }

    /// Quests this city-state can issue to one known recipient.
    pub fn diplomatic_quest_options(&self, recipient: PlayerId) -> Vec<Family> {
        self.diplomacy()
            .map_or_else(Vec::new, |view| view.quest_options(recipient))
    }

    /// Participant-owned offers, incoming promises, governors and known peers
    /// that may have optional diplomatic decisions.
    /// Use [`Self::diplomatic_scope_options`] to generate choices for one scope,
    /// which may return an empty list.
    pub fn diplomatic_scopes(&self) -> impl Iterator<Item = DecisionScope> + '_ {
        self.diplomacy()
            .into_iter()
            .flat_map(BorrowedDiplomacy::optional_scopes)
    }

    /// Selectable diplomatic choices for one scope from [`Self::diplomatic_scopes`].
    pub fn diplomatic_scope_options(&self, scope: DecisionScope) -> Vec<Family> {
        self.diplomacy()
            .map_or_else(Vec::new, |view| view.scope_options(scope))
    }

    /// Admission and disclosure level for one diplomatic command.
    pub fn diplomatic_availability(&self, order: &Command) -> Option<Availability> {
        if let Command::RespondDefection { city, accept } = *order {
            return self
                .allows_defection(city, accept)
                .then_some(Availability::Known);
        }
        self.diplomacy()?.availability(order)
    }

    pub(super) fn allows_diplomacy(&self, order: &Command) -> bool {
        self.diplomacy().is_some_and(|view| view.admits(order))
    }
}
