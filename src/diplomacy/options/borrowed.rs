//! Queries over participant-owned records and the actor's known contacts.

use super::*;
use std::sync::OnceLock;

/// One source of optional diplomatic decisions for the acting player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecisionScope {
    /// A pending offer the actor can withdraw or answer.
    Offer(u32),
    /// A pending promise addressed to the actor.
    Promise(u32),
    Governor(GovernorKind),
    /// Relationship and city-state choices for a known player.
    Relationship(PlayerId),
    /// Negotiation choices for a known player.
    Deal(PlayerId),
    /// A known player to whom the acting city-state can issue a quest.
    QuestRecipient(PlayerId),
}

pub(crate) struct BorrowedDiplomacy<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    published_sightings: bool,
    terms_budget: &'a OnceLock<TermsBudget>,
}

impl<'a> BorrowedDiplomacy<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        published_sightings: bool,
        terms_budget: &'a OnceLock<TermsBudget>,
    ) -> Option<Self> {
        (diplomatic_player(player) && game.phase != Phase::Finished).then_some(Self {
            rules,
            game,
            actor,
            player,
            published_sightings,
            terms_budget,
        })
    }

    pub(crate) fn availability(&self, command: &Command) -> Option<Availability> {
        self.admission(command).map(Admission::into_availability)
    }

    pub(crate) fn admits(&self, command: &Command) -> bool {
        self.admission(command).is_some()
    }

    fn admission(&self, command: &Command) -> Option<Admission> {
        match command {
            Command::Withdraw { offer } => self.withdrawable(*offer).then_some(Admission::Known),
            Command::Respond { offer, accept } => self.can_respond(*offer).then_some({
                if *accept {
                    Admission::Conditional(ACCEPTANCE_CONDITIONS)
                } else {
                    Admission::Known
                }
            }),
            Command::RespondPromise { promise, .. } => {
                self.pending_promise(*promise).then_some(Admission::Known)
            }
            Command::IssueQuest { target, quest } => {
                validate_quest_offer(self.rules, self.game, self.actor, target, quest)
                    .is_ok()
                    .then_some(Admission::Known)
            }
            _ if self.player.kind != PlayerKind::Major => None,
            Command::AppointGovernor { .. }
            | Command::AssignGovernor { .. }
            | Command::PromoteGovernor { .. } => {
                governor_admission(self.player, self.game.turn, command, |kind, city| {
                    self.governor_destination(kind, city)
                })
            }
            Command::SendEnvoy { city_state } => {
                self.can_send_envoy(*city_state).then_some(Admission::Known)
            }
            Command::LevyArmy { city_state } => self
                .levy_quote(*city_state)
                .is_some()
                .then_some(Admission::Known),
            Command::Denounce { target } => self
                .peer(*target)?
                .can_denounce()
                .then_some(Admission::Known),
            Command::DeclareWar {
                target,
                casus_belli,
            } => self.war(&self.peer(*target)?, *casus_belli),
            Command::MakePeace { city_state } => {
                CityStatePeacePlan::prepare(self.game, self.actor, *city_state)
                    .is_ok()
                    .then_some(Admission::Known)
            }
            Command::SendMission { target, embassy } => {
                let facts = self.peer(*target)?;
                (facts.can_negotiate_mission(self.pending_proposal(*target))
                    && mission_available(
                        self.player.gold.spendable_cents(),
                        self.player.civics.contains("diplomatic_service"),
                        self.mission(self.actor, *target),
                        *embassy,
                    ))
                .then_some(Admission::Known)
            }
            Command::RequestPromise { target, kind } => self
                .can_request_promise(&self.peer(*target)?, *kind)
                .then_some(Admission::Known),
            Command::RenewAlliance { target } => self.renewal_admission(*target),
            Command::Propose {
                target,
                give,
                receive,
                ..
            } => {
                let facts = self.peer(*target)?;
                if !facts.can_propose(self.pending_proposal(*target), self.stock())
                    || !covers_immediate_gold(
                        self.player.gold.spendable_cents(),
                        give.immediate_gold_cost(),
                        self.stock(),
                    )
                {
                    return None;
                }
                self.deal_options(&facts, Some((give, receive)))
                    .contains(command)
                    .then_some(Admission::Conditional(DEAL_CONDITIONS))
            }
            Command::RespondDefection { .. } => None,
        }
    }

    pub(crate) fn offer_options(&self, offer: u32) -> Vec<Family> {
        let mut out = Vec::new();
        offer_families(
            &mut out,
            offer,
            self.withdrawable(offer),
            self.can_respond(offer),
        );
        out
    }

    pub(crate) fn promise_options(&self, promise: u32) -> Vec<Family> {
        let mut out = Vec::new();
        if self.pending_promise(promise) {
            promise_families(&mut out, promise);
        }
        out
    }

    pub(crate) fn governor_options(&self, kind: GovernorKind) -> Vec<Family> {
        let mut out = Vec::new();
        if self.player.kind != PlayerKind::Major {
            return out;
        }
        let mut cities = self.player.cities.clone();
        if matches!(kind, GovernorKind::Amani | GovernorKind::Ibrahim) {
            if self.published_sightings {
                if let Some(knowledge) = self.game.systems.entity_knowledge.for_player(self.actor) {
                    cities.extend(knowledge.cities.current_entries().map(|(id, _)| id));
                }
            } else {
                cities.extend(
                    self.player
                        .visible
                        .iter()
                        .filter_map(|id| self.player.known_plots.get(id)?.city),
                );
            }
        }
        cities.sort_unstable();
        cities.dedup();
        governor_families(
            &mut out,
            self.player,
            self.game.turn,
            kind,
            cities.into_iter().map(|id| (id, ())),
            |id, ()| self.governor_destination(kind, id),
        );
        out
    }

    fn governor_destination(&self, kind: GovernorKind, city: CityId) -> Option<Admission> {
        let own = self
            .game
            .cities
            .get(city)
            .is_some_and(|city| city.owner == self.actor);
        if own {
            return Some(Admission::Known);
        }
        if !matches!(kind, GovernorKind::Amani | GovernorKind::Ibrahim) {
            return None;
        }
        // Sessions with published sightings can answer entirely from the named city record.
        // A fresh or externally edited session uses the same visible facts as a full export.
        let (owner, plot, capital) = if self.published_sightings {
            let knowledge = self.game.systems.entity_knowledge.for_player(self.actor)?;
            let city = knowledge.cities.current(city)?;
            (city.owner, city.plot, city.capital)
        } else {
            let state = self.game.cities.get(city)?;
            if !self.player.visible.contains(&state.plot) {
                return None;
            }
            (
                state.owner,
                state.plot,
                crate::capital::is_current(self.game, city),
            )
        };
        if self
            .player
            .known_plots
            .get(&plot)
            .is_none_or(|known| known.city != Some(city))
        {
            return None;
        }
        let host = self.peer(owner).filter(|p| !p.relation.at_war)?;
        governor_destination(kind, own, Some((host.kind, capital)))
    }

    pub(crate) fn quest_options(&self, target: PlayerId) -> Vec<Family> {
        let mut out = Vec::new();
        if validate_quest_recipient(self.game, self.actor, &target).is_ok() {
            quest_families(
                &mut out,
                target,
                quest_candidates(self.rules, self.game, self.actor).filter(|quest| {
                    eligible_quest_kind(self.rules, self.game, self.actor, &target, quest)
                }),
            );
        }
        out
    }

    fn can_send_envoy(&self, city_state: PlayerId) -> bool {
        EnvoyDispatch::validate(self.game, self.actor, city_state).is_ok()
    }

    pub(crate) fn levy_quote(&self, city_state: PlayerId) -> Option<i32> {
        if self.player.kind != PlayerKind::Major
            || !self.state().city_states.contains_key(&city_state)
        {
            return None;
        }
        levy_offer_gold(self.rules, self.game, self.actor, city_state)
    }

    pub(crate) fn peer_options(&self, target: PlayerId) -> Vec<Family> {
        let Some(facts) = self.major_peer(target) else {
            return Vec::new();
        };
        let pending = self.pending_proposal(target);
        let mut out = self.relationship_choices(&facts, pending);
        if facts.can_propose(pending, self.stock()) {
            out.push(deal_family(self.deal_options(&facts, None)));
        }
        out
    }

    fn relationship_options(&self, target: PlayerId) -> Vec<Family> {
        self.major_peer(target).map_or_else(Vec::new, |facts| {
            self.relationship_choices(&facts, self.pending_proposal(target))
        })
    }

    fn deal_option(&self, target: PlayerId) -> Option<Family> {
        let facts = self.major_peer(target)?;
        facts
            .can_propose(self.pending_proposal(target), self.stock())
            .then(|| deal_family(self.deal_options(&facts, None)))
    }

    fn major_peer(&self, target: PlayerId) -> Option<PeerFacts<'a>> {
        if self.player.kind != PlayerKind::Major {
            return None;
        }
        self.peer(target)
    }

    fn relationship_choices(&self, facts: &PeerFacts<'_>, pending: bool) -> Vec<Family> {
        let mut out = Vec::new();
        let target = facts.target;
        if facts.permanent_alliance && !pending && self.renewal_admission(target).is_some() {
            finite(
                &mut out,
                Command::RenewAlliance { target },
                Availability::Known,
            );
        }
        if facts.kind == PlayerKind::CityState {
            city_state_families(
                &mut out,
                target,
                self.can_send_envoy(target),
                self.levy_quote(target).is_some(),
            );
            if CityStatePeacePlan::prepare(self.game, self.actor, target).is_ok() {
                finite(
                    &mut out,
                    Command::MakePeace { city_state: target },
                    Availability::Known,
                );
            }
        }
        relationship_families(
            &mut out,
            facts,
            pending,
            self.mission(self.actor, target),
            |cause| self.war(facts, cause),
            |kind| self.can_request_promise(facts, kind),
        );
        out
    }

    pub(crate) fn optional_scopes(self) -> impl Iterator<Item = DecisionScope> + 'a {
        let major = self.player.kind == PlayerKind::Major;
        let offers = self
            .state()
            .offers
            .iter()
            .enumerate()
            .filter_map(move |(id, offer)| {
                (offer.withdrawable(self.actor, self.game.turn, self.player.kind)
                    || pending_offer_response(self.game, self.actor, offer))
                .then_some(DecisionScope::Offer(id as u32))
            });
        let promises = self
            .state()
            .promises
            .iter()
            .enumerate()
            .filter_map(move |(id, promise)| {
                (major && promise.pending_for(self.actor, self.game.turn))
                    .then_some(DecisionScope::Promise(id as u32))
            });
        let governors = GovernorKind::ALL.into_iter().filter_map(move |kind| {
            (major
                && check_governor_leader(&self.player.leader, kind).is_ok()
                && (self.player.governor_titles > 0
                    || self.player.governors.iter().any(|g| g.kind == kind)))
            .then_some(DecisionScope::Governor(kind))
        });
        let peers = self.player.met.iter().copied().flat_map(move |target| {
            if major && contact(self.game, self.actor, target) {
                [
                    Some(DecisionScope::Relationship(target)),
                    Some(DecisionScope::Deal(target)),
                ]
            } else if !major && validate_quest_recipient(self.game, self.actor, &target).is_ok() {
                [Some(DecisionScope::QuestRecipient(target)), None]
            } else {
                [None; 2]
            }
            .into_iter()
            .flatten()
        });
        offers.chain(promises).chain(governors).chain(peers)
    }

    pub(crate) fn scope_options(&self, scope: DecisionScope) -> Vec<Family> {
        match scope {
            DecisionScope::Offer(id) => self.offer_options(id),
            DecisionScope::Promise(id) => self.promise_options(id),
            DecisionScope::Governor(kind) => self.governor_options(kind),
            DecisionScope::QuestRecipient(target) => self.quest_options(target),
            DecisionScope::Relationship(target) => self.relationship_options(target),
            DecisionScope::Deal(target) => self.deal_option(target).into_iter().collect(),
        }
    }

    fn state(&self) -> &'a State {
        &self.game.systems.diplomacy
    }

    fn stock(&self) -> bool {
        self.rules.id == crate::content::STOCK_RULESET_ID
    }

    fn peer(&self, target: PlayerId) -> Option<PeerFacts<'a>> {
        if target == self.actor || !self.player.met.contains(&target) {
            return None;
        }
        let peer = self
            .game
            .players
            .get(target)
            .filter(|p| diplomatic_player(p))?;
        let relation = self
            .game
            .diplomacy
            .relation(self.actor, target)
            .unwrap_or(&PEACEFUL);
        let mut denouncements = pair_denouncements(self.state(), self.actor, target);
        Some(PeerFacts {
            actor: self.actor,
            target,
            player: self.player,
            kind: peer.kind,
            civilization: &peer.civilization,
            turn: self.game.turn,
            relation,
            permanent_alliance: treaties::has_permanent_alliance(self.game, self.actor, target),
            war_allows_peace_offer: !relation.at_war
                || treaties::pending_peace_deal_wait(self.game, self.actor, target).is_none(),
            denouncements: [denouncements.next(), denouncements.next()],
        })
    }

    fn withdrawable(&self, id: u32) -> bool {
        self.state()
            .offers
            .get(id as usize)
            .is_some_and(|offer| offer.withdrawable(self.actor, self.game.turn, self.player.kind))
    }

    fn can_respond(&self, id: u32) -> bool {
        self.state()
            .offers
            .get(id as usize)
            .is_some_and(|offer| pending_offer_response(self.game, self.actor, offer))
    }

    fn pending_promise(&self, id: u32) -> bool {
        self.player.kind == PlayerKind::Major
            && self
                .state()
                .promises
                .get(id as usize)
                .is_some_and(|p| p.pending_for(self.actor, self.game.turn))
    }

    fn renewal_admission(&self, target: PlayerId) -> Option<Admission> {
        OfferProposal::prepare_renewal(self.game, self.actor, target)
            .is_ok()
            .then_some(Admission::Known)
    }

    fn pending_proposal(&self, target: PlayerId) -> bool {
        self.state()
            .offers
            .iter()
            .any(|offer| proposal_pending(offer, self.actor, target, self.game.turn))
    }

    fn mission(&self, from: PlayerId, to: PlayerId) -> Option<&'a DiplomaticMission> {
        self.state().missions.get(&directed_key(from, to))
    }

    fn can_request_promise(&self, facts: &PeerFacts<'_>, kind: PromiseKind) -> bool {
        facts.kind == PlayerKind::Major
            && PromiseRequest::prepare(self.game, self.actor, facts.target, kind).is_ok()
    }

    fn war(&self, facts: &PeerFacts<'_>, cause: CasusBelli) -> Option<Admission> {
        let target = facts.target;
        let availability = facts.war_availability(
            self.rules,
            cause,
            || {
                treaties::stock_team_war_has_relationship(self.game, self.actor, target)
                    || self.game.systems.congress.competitions.iter().any(|e| {
                        e.announced
                            && e.started
                            && !e.resolved
                            && e.deadline > self.game.turn
                            && !e.kind.aid()
                            && e.responses.get(&self.actor) == Some(&true)
                            && e.responses.get(&target) == Some(&true)
                    })
                    || facts.kind == PlayerKind::CityState
                        && suzerain(self.game, target) == Some(self.actor)
            },
            civilization::complete::early_casus(self.game, self.actor, cause),
            || {
                recently_broken_promise(
                    self.game.turn,
                    self.actor,
                    target,
                    self.state().promises.iter(),
                )
            },
            || crate::environment::golden_war_available(self.game, self.actor),
        )?;
        if cause == CasusBelli::Reconquest && self.rules.id == crate::content::STOCK_RULESET_ID {
            has_stock_occupation(self.game, target, self.actor).then_some(Admission::Known)
        } else {
            Some(availability)
        }
    }

    fn deal_options(
        &self,
        facts: &PeerFacts<'_>,
        baskets: Option<(&Terms, &Terms)>,
    ) -> DealOptions {
        let budget = if baskets
            .is_none_or(|(give, _)| give.gold_per_turn != 0 && facts.kind != PlayerKind::CityState)
        {
            Knowledge::Known(
                self.terms_budget
                    .get_or_init(|| {
                        super::super::treaties::project_terms_budget(
                            self.rules, self.game, self.actor,
                        )
                        .expect("the active player exists")
                    })
                    .clone(),
            )
        } else {
            Knowledge::Unknown
        };
        let actor = self.actor;
        let target = facts.target;
        let mut options = basic_deal_options(
            facts,
            crate::environment::speed_percent(self.game),
            budget,
            self.rules.id == crate::content::STOCK_RULESET_ID,
        );
        if facts.kind == PlayerKind::CityState {
            return options;
        }
        self.resource_terms(&mut options, baskets);
        self.city_and_work_terms(&mut options, baskets);
        if options.stock_ongoing_terms {
            self.cede_city_terms(&mut options, baskets);
        }
        self.prisoner_terms(&mut options, baskets);
        let borders =
            if baskets.is_none_or(|(give, receive)| give.open_borders || receive.open_borders) {
                open_border_terms(self.game, actor, target)
            } else {
                [false; 2]
            };
        set_relationship_terms(
            &mut options,
            facts,
            [self.mission(actor, target), self.mission(target, actor)],
            borders,
            self.state()
                .alliances
                .values()
                .filter(|a| a.partner(actor).is_some()),
            || self.joint_war_terms(target, baskets.map(|(give, _)| give)),
        );
        options
    }

    fn resource_terms(&self, options: &mut DealOptions, baskets: Option<(&Terms, &Terms)>) {
        let resources = &self.rules.resources;
        let chosen: BTreeSet<_> = baskets
            .into_iter()
            .flat_map(|(give, receive)| {
                give.resources
                    .keys()
                    .chain(give.luxuries.keys())
                    .chain(receive.resources.keys())
                    .chain(receive.luxuries.keys())
            })
            .collect();
        let mut capacity = None;
        let mut exports = None;
        let mut include = |key: &String, class| {
            let capacity = (class == crate::rules::ResourceClass::Strategic).then(|| {
                *capacity.get_or_insert_with(|| {
                    crate::ordinary_content::resource_stockpile_capacity(
                        self.rules, self.game, self.actor,
                    )
                })
            });
            let no_exports = BTreeMap::new();
            let exports = if class == crate::rules::ResourceClass::Luxury
                && baskets.is_none_or(|(give, _)| give.luxuries.contains_key(key))
            {
                exports.get_or_insert_with(|| {
                    crate::resources::luxury_export_capacity(self.rules, self.game, self.actor)
                })
            } else {
                &no_exports
            };
            set_resource_option(
                key,
                class,
                self.player,
                capacity,
                exports,
                &mut options.give,
                &mut options.receive,
            );
        };
        if baskets.is_some() {
            for key in chosen {
                if let Some(resource) = resources.get(key) {
                    include(key, resource.class);
                }
            }
        } else {
            for (key, resource) in resources {
                include(key, resource.class);
            }
        }
    }

    fn city_and_work_terms(&self, options: &mut DealOptions, baskets: Option<(&Terms, &Terms)>) {
        let game = self.game;
        let own_city = |&id: &CityId| self.city_transferable(id);
        let own_work =
            |&id: &u32| self.owns_work(id) && crate::culture::work_move_allowed(game, id);
        let own_slot = |slot: &crate::culture::Slot| {
            game.cities
                .get(slot.city)
                .is_some_and(|c| c.owner == self.actor)
                && crate::culture::slots(game, slot.city).contains(slot)
        };
        let (cities, sources, slots) = if let Some((give, receive)) = baskets {
            (
                give.cities.iter().copied().filter(own_city).collect(),
                give.great_works
                    .iter()
                    .map(|w| w.work)
                    .filter(own_work)
                    .collect(),
                receive
                    .great_works
                    .iter()
                    .map(|w| &w.destination)
                    .filter(|s| own_slot(s))
                    .cloned()
                    .collect(),
            )
        } else {
            let mut cities = self.player.cities.clone();
            cities.sort_unstable();
            (
                cities.iter().copied().filter(own_city).collect(),
                (0..game.systems.culture.works.len() as u32)
                    .filter(own_work)
                    .collect(),
                cities
                    .into_iter()
                    .filter(|&id| game.cities.get(id).is_some_and(|c| c.owner == self.actor))
                    .flat_map(|id| crate::culture::slots(game, id))
                    .collect(),
            )
        };
        options.give.cities = Knowledge::Known(cities);
        options.give.great_works = Knowledge::Unknown;
        options.give.work_options = Some(crate::action_space::WorkOptions {
            sources: Knowledge::Known(sources),
            destinations: Knowledge::Unknown,
        });
        options.receive.great_works = Knowledge::Unknown;
        options.receive.work_options = Some(crate::action_space::WorkOptions {
            sources: Knowledge::Unknown,
            destinations: Knowledge::Known(slots),
        });
    }

    fn owns_work(&self, id: u32) -> bool {
        self.game
            .systems
            .culture
            .works
            .get(id as usize)
            .is_some_and(|work| work.location.owner(self.game) == Some(self.actor))
    }

    fn city_transferable(&self, id: CityId) -> bool {
        super::super::treaties::owned_city_transferable(self.rules, self.game, self.actor, id)
    }

    fn cede_city_terms(&self, options: &mut DealOptions, baskets: Option<(&Terms, &Terms)>) {
        let allowed = |from, to, selected: Option<&Terms>| {
            let game = self.game;
            let cedable = |&id: &CityId| super::super::treaties::city_cedable(game, from, to, id);
            let cities = if let Some(terms) = selected {
                terms.ceded_cities.iter().copied().filter(cedable).collect()
            } else {
                let mut cities: Vec<_> = game
                    .players
                    .get(to)
                    .unwrap()
                    .cities
                    .iter()
                    .copied()
                    .filter(|&id| game.cities.get(id).is_some_and(|city| city.occupied))
                    .filter(cedable)
                    .collect();
                cities.sort_unstable();
                cities
            };
            Knowledge::Known(cities)
        };
        options.give.ceded_cities =
            allowed(self.actor, options.target, baskets.map(|(give, _)| give));
        options.receive.ceded_cities = allowed(
            options.target,
            self.actor,
            baskets.map(|(_, receive)| receive),
        );
    }

    fn prisoner_terms(&self, options: &mut DealOptions, baskets: Option<(&Terms, &Terms)>) {
        let spies = &self.game.systems.espionage.spies;
        let actor = self.actor;
        let target = options.target;
        let held_by = |spy: &crate::espionage::Spy, from, to| {
            spy.owner == to
                && spy.status == (crate::espionage::MissionState::Captured { captor: from })
        };
        let (give, receive) = if let Some((give, receive)) = baskets {
            (
                give.prisoners
                    .iter()
                    .copied()
                    .filter(|id| spies.get(id).is_some_and(|s| held_by(s, actor, target)))
                    .collect(),
                receive
                    .prisoners
                    .iter()
                    .copied()
                    .filter(|id| spies.get(id).is_some_and(|s| held_by(s, target, actor)))
                    .collect(),
            )
        } else {
            (
                spies
                    .iter()
                    .filter(|(_, s)| held_by(s, actor, target))
                    .map(|(&id, _)| id)
                    .collect(),
                spies
                    .iter()
                    .filter(|(_, s)| held_by(s, target, actor))
                    .map(|(&id, _)| id)
                    .collect(),
            )
        };
        options.give.prisoners = Knowledge::Known(give);
        options.receive.prisoners = Knowledge::Known(receive);
    }

    fn joint_war_terms(&self, target: PlayerId, give: Option<&Terms>) -> Vec<JointWarOption> {
        let Some(give) = give else {
            return joint_war_options(self.game, self.actor)
                .filter(|option| option.target != target)
                .collect();
        };
        give.joint_wars
            .iter()
            .copied()
            .filter_map(|enemy| {
                let enemy_player = self.game.players.get(enemy)?;
                if enemy == target || !joint_war_target(self.game, self.actor, enemy, enemy_player)
                {
                    return None;
                }
                let casus = give
                    .joint_war_casus
                    .get(&enemy)
                    .copied()
                    .unwrap_or(CasusBelli::Formal);
                super::super::treaties::validate_joint_war_commitment(
                    self.game, self.actor, enemy, casus,
                )
                .ok()?;
                Some(JointWarOption {
                    target: enemy,
                    casus: vec![casus],
                })
            })
            .collect()
    }
}

static PEACEFUL: Relationship = Relationship {
    at_war: false,
    open_borders: false,
    grievances: 0,
    friendship: false,
    alliance: false,
    peace_until: 0,
};
