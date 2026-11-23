//! Policy Tourism terms evaluated at the scope selected by the caller.
use super::Operation;
use crate::{
    content::STOCK_RULESET_ID,
    ids::PlayerId,
    model::Game,
    ordinary_content::{PolicyEffect, TourismSource, active_policy_definitions},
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

    pub(crate) fn trade_route_percents<'a>(
        rules: &'a Ruleset,
        game: &'a Game,
        owner: PlayerId,
        outgoing: bool,
    ) -> impl Iterator<Item = (TourismSource, i32)> + 'a {
        let stock = rules.id == STOCK_RULESET_ID;
        Self::OutboundTradeRoute.percents_for_policies(rules, game, owner, move |key| {
            outgoing || (stock && key == "online_communities")
        })
    }

    fn percents_for_policies<'a>(
        self,
        rules: &'a Ruleset,
        game: &'a Game,
        owner: PlayerId,
        includes: impl Fn(&str) -> bool + 'a,
    ) -> impl Iterator<Item = (TourismSource, i32)> + 'a {
        active_policy_definitions(rules, game, owner)
            .filter(move |(key, _)| includes(key))
            .flat_map(|(_, policy)| &policy.effects)
            .filter_map(move |effect| match *effect {
                PolicyEffect::TourismModifier(modifier) if modifier.scope == self => {
                    modifier.percent()
                }
                PolicyEffect::Tourism(source, percent) if Self::for_source(source) == self => {
                    Some((source, percent))
                }
                _ => None,
            })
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
    scope.percents_for_policies(rules, game, owner, |_| true)
}
