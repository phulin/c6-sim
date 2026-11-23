use super::PlayerView;
use crate::{
    action_space::{Availability, Family},
    diplomacy::{BorrowedDiplomacy, Command, DecisionScope, GovernorKind},
    ids::PlayerId,
};

impl PlayerView<'_> {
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
