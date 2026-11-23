//! On-demand decisions owned by the active player or exposed by World Congress.
use super::PlayerView;
use crate::{
    action_space::Family,
    congress, diplomacy,
    engine::{Command, Obligation, capture},
    environment,
    ids::{CityId, PlotId},
    model::PlayerKind,
    systems::{CaptureDisposition, SystemCommand},
};

impl PlayerView<'_> {
    /// Selectable dispositions for one pending captured city.
    pub fn captured_city_dispositions(
        &self,
        city: CityId,
    ) -> impl Iterator<Item = CaptureDisposition> + '_ {
        capture::DISPOSITIONS
            .into_iter()
            .filter(move |&disposition| self.allows_capture(city, disposition))
    }

    pub(super) fn allows_capture(&self, city: CityId, disposition: CaptureDisposition) -> bool {
        capture::prepare(self.rules, self.game, self.actor, city, disposition).is_ok()
    }

    pub(crate) fn captured_city_options(&self) -> Option<Vec<Command>> {
        let mut captured_cities = self
            .obligations()
            .iter()
            .filter_map(|need| match need {
                Obligation::CapturedCity(city) => Some(*city),
                _ => None,
            })
            .peekable();
        captured_cities.peek()?;
        Some(
            captured_cities
                .flat_map(|city| {
                    self.captured_city_dispositions(city)
                        .map(move |disposition| {
                            Command::System(SystemCommand::ResolveCapturedCity {
                                city,
                                disposition,
                            })
                        })
                })
                .collect(),
        )
    }

    /// Announced emergencies in announcement order. Membership and scores are
    /// published when the emergency starts.
    pub fn congress_emergencies(&self) -> impl Iterator<Item = congress::EmergencyView> + '_ {
        congress::emergency_views(self.game)
    }

    /// Leaderboards and deadlines for current and completed scored competitions.
    pub fn congress_competitions(
        &self,
    ) -> impl Iterator<Item = congress::ScoredCompetitionProgress<'_>> + '_ {
        self.game.systems.congress.scored.iter().map(|competition| {
            congress::ScoredCompetitionProgress {
                kind: competition.kind,
                opened: competition.opened,
                deadline: competition.deadline,
                members: &competition.members,
                scores: &competition.scores,
                resolved: competition.resolved,
            }
        })
    }

    /// World Congress resolutions currently in force, in enactment order.
    pub fn active_congress_resolutions(&self) -> impl Iterator<Item = &congress::Enactment> {
        self.game
            .systems
            .congress
            .active
            .iter()
            .filter(|enactment| enactment.expires > self.turn())
    }

    /// Permanent competition bonuses earned by the active player.
    pub fn congress_competition_bonuses(&self) -> congress::CompetitionBonuses {
        self.game
            .systems
            .congress
            .bonuses
            .get(&self.actor)
            .cloned()
            .unwrap_or_default()
    }

    /// Resolution on an unanswered Regular Session ballot offered to this player.
    pub fn congress_resolution(&self, agenda: usize) -> Option<congress::Resolution> {
        if self.game.phase != crate::model::Phase::WorldCongress(congress::VotingSession::Regular)
            || !self.can_offer_congress_decisions()
        {
            return None;
        }
        self.game
            .systems
            .congress
            .session
            .as_ref()
            .filter(|session| session.participants.contains(&self.actor))
            .and_then(|session| session.agenda.get(agenda))
            .filter(|item| !item.ballots.contains_key(&self.actor))
            .map(|item| item.resolution)
    }

    /// Selectable World Congress ballots, emergency decisions and aid contributions.
    pub fn congress_options(&self) -> Vec<Family> {
        self.congress_families(false)
    }

    pub(crate) fn required_congress_options(&self) -> Vec<Family> {
        self.congress_families(true)
    }

    /// Selectable emergency proposals and aid contributions.
    pub fn optional_congress_options(&self) -> Vec<Family> {
        if !self.can_offer_major_decisions() {
            return Vec::new();
        }
        congress::optional_decision_families(self.game, self.actor)
    }

    pub(crate) fn has_optional_congress_options(&self) -> bool {
        congress::has_optional_decision(self.game, self.actor) && self.can_offer_major_decisions()
    }

    fn congress_families(&self, required_only: bool) -> Vec<Family> {
        if !self.can_offer_congress_decisions() {
            return Vec::new();
        }
        congress::borrowed_decision_families(self.rules, self.game, self.actor, required_only)
    }

    pub(super) fn allows_congress(&self, order: &congress::Command) -> bool {
        self.can_offer_congress_decisions()
            && congress::allows_order(self.rules, self.game, self.actor, order)
    }

    fn can_offer_congress_decisions(&self) -> bool {
        self.is_alive()
            && self.kind() == PlayerKind::Major
            && (matches!(self.game.phase, crate::model::Phase::WorldCongress(_))
                || self.can_offer_unit_orders())
    }

    /// Selectable Dedications for the active player's pending era decision.
    pub fn dedication_options(&self) -> Option<Family> {
        if !self.can_offer_major_decisions() {
            return None;
        }
        environment::player_dedication_family(self.game, self.actor)
    }

    pub(super) fn allows_dedication(&self, dedication: environment::Dedication) -> bool {
        self.can_offer_major_decisions()
            && environment::validate_dedication(self.game, self.actor, dedication).is_ok()
    }

    /// Selectable placements for an Automaton Warfare Giant Death Robot reward.
    pub fn unit_reward_options(&self) -> Option<Family> {
        self.unit_reward_choices()?.family()
    }

    pub(crate) fn has_unit_reward(&self) -> bool {
        self.unit_reward_choices().is_some()
    }

    pub(super) fn allows_unit_reward(&self, kind: &str, plot: PlotId) -> bool {
        self.unit_reward_choices()
            .is_some_and(|choices| choices.allows(kind, plot))
    }

    fn unit_reward_choices(&self) -> Option<environment::UnitRewardOptions<'_>> {
        let choices = environment::UnitRewardOptions::new(
            self.rules,
            self.game,
            self.actor,
            self.player,
            self.has_published_sightings(),
        )?;
        self.can_offer_major_decisions().then_some(choices)
    }

    /// Selectable responses to one pending Loyalty accession.
    pub fn defection_options(&self, city: CityId) -> Option<Family> {
        self.allows_defection(city, true)
            .then(|| diplomacy::defection_family(city, self.allows_defection(city, false)))
    }

    pub(super) fn allows_defection(&self, city: CityId, accept: bool) -> bool {
        self.can_offer_major_decisions()
            && diplomacy::prepare_defection_response(
                self.rules, self.game, self.actor, city, accept,
            )
            .is_ok()
    }

    fn can_offer_major_decisions(&self) -> bool {
        self.is_alive() && self.kind() == PlayerKind::Major && self.can_offer_unit_orders()
    }
}
