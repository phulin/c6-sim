use super::PlayerView;
use crate::{
    action_space::{Availability, Family},
    diplomacy::{BorrowedDiplomacy, Command},
    ids::PlayerId,
};

impl PlayerView<'_> {
    fn diplomacy(&self) -> Option<BorrowedDiplomacy<'_>> {
        if !self.can_offer_unit_orders() {
            return None;
        }
        BorrowedDiplomacy::new(self.rules, self.game, self.actor, self.player)
    }

    /// Relationship choices and the factored negotiated deal domain for one known player.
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

    /// Admission and disclosure level for one ordinary diplomatic command.
    pub fn diplomatic_availability(&self, order: &Command) -> Option<Availability> {
        self.diplomacy()?.availability(order)
    }

    pub(super) fn allows_ordinary_diplomacy(&self, order: &Command) -> Option<bool> {
        match order {
            Command::Withdraw { .. }
            | Command::Respond { .. }
            | Command::Propose { .. }
            | Command::RequestPromise { .. }
            | Command::RespondPromise { .. }
            | Command::SendMission { .. }
            | Command::Denounce { .. }
            | Command::DeclareWar { .. } => Some(self.diplomatic_availability(order).is_some()),
            _ => None,
        }
    }
}
