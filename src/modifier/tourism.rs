//! Policy Tourism terms evaluated at the scope selected by the caller.
use super::Operation;
use crate::{
    ids::PlayerId,
    model::Game,
    ordinary_content::{PolicyEffect, TourismSource, active_policy_effects},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TourismPolicyScope {
    /// The policy owner's recurring Tourism from a specified source.
    SourceOutput,
    /// Recurring Tourism sent to the destination of a qualifying outbound Trade Route.
    OutboundTradeRoute,
    /// A direct concert bonus for each civilization at peace with the policy owner.
    PeacefulConcerts,
    /// Recurring Tourism sent to the policy owner by a rival civilization.
    IncomingFromRival,
}

impl TourismPolicyScope {
    pub(crate) fn for_source(source: TourismSource) -> Self {
        match source {
            TourismSource::TradePartners => Self::OutboundTradeRoute,
            TourismSource::ConcertsAtPeace => Self::PeacefulConcerts,
            TourismSource::Incoming => Self::IncomingFromRival,
            _ => Self::SourceOutput,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TourismPolicyModifier {
    pub scope: TourismPolicyScope,
    pub operation: Operation,
}

impl TourismPolicyModifier {
    pub(crate) fn is_valid(self) -> bool {
        self.percent().is_some()
    }

    fn percent(self) -> Option<(TourismSource, i32)> {
        let (source, percent) = self.operation.tourism_percent()?;
        use TourismPolicyScope::*;
        use TourismSource::*;
        match (self.scope, source) {
            (SourceOutput, ArtAndArtifacts | Music)
            | (OutboundTradeRoute, TradePartners)
            | (PeacefulConcerts, ConcertsAtPeace)
            | (IncomingFromRival, Incoming) => Some((source, percent)),
            _ => None,
        }
    }
}

pub(crate) fn policy_tourism_percents<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    scope: TourismPolicyScope,
) -> impl Iterator<Item = (TourismSource, i32)> + 'a {
    active_policy_effects(rules, game, owner).filter_map(move |effect| match *effect {
        PolicyEffect::TourismModifier(modifier) if modifier.scope == scope => modifier.percent(),
        PolicyEffect::Tourism(source, percent)
            if TourismPolicyScope::for_source(source) == scope =>
        {
            Some((source, percent))
        }
        _ => None,
    })
}
