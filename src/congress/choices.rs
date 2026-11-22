//! Complete scalar decision domains copied into an actor's observation.
//! No sampler or hidden Game reference belongs in this transport.
use super::VotePrice;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AidOptions {
    pub competition: usize,
    /// Fixed-point Gold (100 = one displayed Gold), inclusive.
    pub min_gold: i32,
    pub max_gold: i32,
}
impl AidOptions {
    pub fn contains(&self, gold: i32) -> bool {
        self.min_gold > 0 && gold >= self.min_gold && gold <= self.max_gold
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvitationOptions {
    pub competition: usize,
    /// Both approval outcomes are available, with each integer vote count in
    /// 1..=max_votes.
    pub max_votes: u32,
    #[serde(default, skip_serializing_if = "VotePrice::is_standard")]
    pub price: VotePrice,
}
impl InvitationOptions {
    pub fn contains_votes(&self, votes: u32) -> bool {
        votes > 0 && votes <= self.max_votes
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aid_domain_includes_intermediate_fixed_point_amounts() {
        let options = AidOptions {
            competition: 0,
            min_gold: 1,
            max_gold: 12345,
        };
        assert!(options.contains(1234));
        assert!(options.contains(12345));
        assert!(!options.contains(0));
        assert!(!options.contains(12346));
        let invitation = InvitationOptions {
            competition: 0,
            max_votes: 18,
            price: VotePrice::default(),
        };
        assert!(invitation.contains_votes(13));
        assert!(!invitation.contains_votes(0));
        assert!(!invitation.contains_votes(19));
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PublicView {
    pub actor: crate::ids::PlayerId,
    #[serde(default)]
    pub emergencies: Vec<super::EmergencyView>,
    pub active: Vec<super::Enactment>,
    /// Public leaderboards and clocks for the current and completed competitions.
    #[serde(default)]
    pub scored: Vec<super::ScoredCompetition>,
    /// Only this actor's permanent prizes and unclaimed external-choice credits.
    #[serde(default)]
    pub bonuses: super::CompetitionBonuses,
    #[serde(default)]
    pub prize_credits: super::PrizeCredits,
    pub ballots: Vec<super::BallotOptions>,
    pub invitations: Vec<InvitationOptions>,
    pub aid: Vec<AidOptions>,
    /// Complete finite choices only; scalar contribution/vote domains live above.
    pub commands: Vec<super::Command>,
}
pub(crate) fn observe_movement(
    game: &crate::model::Game,
    actor: crate::ids::PlayerId,
) -> PublicView {
    PublicView {
        actor,
        emergencies: super::emergency_views(game),
        ..Default::default()
    }
}

pub fn observe(
    rules: &crate::rules::Ruleset,
    game: &crate::model::Game,
    actor: crate::ids::PlayerId,
) -> PublicView {
    let mut view = PublicView {
        active: game
            .systems
            .congress
            .active
            .iter()
            .filter(|e| e.expires > game.turn)
            .cloned()
            .collect(),
        scored: game.systems.congress.scored.clone(),
        bonuses: game
            .systems
            .congress
            .bonuses
            .get(&actor)
            .cloned()
            .unwrap_or_default(),
        prize_credits: game
            .systems
            .congress
            .prize_credits
            .get(&actor)
            .cloned()
            .unwrap_or_default(),
        ballots: super::ballot_options(rules, game, actor),
        ..observe_movement(game, actor)
    };
    let price = VotePrice::for_game(game);
    let mut max_votes = None;
    for (competition, c) in game.systems.congress.competitions.iter().enumerate() {
        if super::validate_emergency(
            game,
            actor,
            &super::EmergencyCommand::Respond {
                competition,
                join: false,
            },
        )
        .is_ok()
        {
            let max_votes = *max_votes.get_or_insert_with(|| {
                let favor = game.players.get(actor).map_or(0, |p| p.diplomatic_favor);
                price.max_votes(favor)
            });
            view.invitations.push(InvitationOptions {
                competition,
                max_votes,
                price,
            });
        }
        if !c.kind.aid() {
            continue;
        }
        // Recipient treasury is private. Advertise the actor's entire affordable
        // domain and let a conditional execution check reject integer overflow.
        let max_gold = game.players.get(actor).map_or(0, |p| p.gold);
        if max_gold > 0
            && c.started
            && !c.resolved
            && c.deadline > game.turn
            && c.responses.get(&actor) == Some(&true)
        {
            view.aid.push(AidOptions {
                competition,
                min_gold: 1,
                max_gold,
            });
        }
    }
    view.commands = super::legal_emergency(game, actor)
        .into_iter()
        .filter(|c| !matches!(c, super::EmergencyCommand::SendAid { .. }))
        .map(super::Command::Emergency)
        .collect();
    view
}

pub fn action_options_from_view(view: &PublicView, favor: i32) -> Vec<crate::action_space::Family> {
    use crate::action_space::{ActionFamily, ActionSpace, Availability};
    use crate::engine::Obligation;
    let mut space = ActionSpace::default();
    space.extend_ballots(&view.ballots, favor);
    for options in &view.invitations {
        space.push(
            ActionFamily::CongressInvitation(options.clone()),
            Availability::Known,
            vec![Obligation::Congress],
        );
    }
    for options in &view.aid {
        space.push(
            ActionFamily::CongressAid(options.clone()),
            Availability::Conditional {
                reason: "Recipient treasury capacity is private".into(),
            },
            vec![],
        );
    }
    for command in &view.commands {
        space.push(
            ActionFamily::Congress(vec![command.clone()]),
            Availability::Known,
            if super::is_required(command) {
                vec![Obligation::Congress]
            } else {
                vec![]
            },
        );
    }
    space.families
}

pub fn action_options(
    _rules: &crate::rules::Ruleset,
    observation: &crate::visibility::Observation,
) -> Vec<crate::action_space::Family> {
    observation
        .domains
        .congress
        .as_ref()
        .filter(|view| view.actor == observation.player_id)
        .map_or_else(Vec::new, |view| {
            action_options_from_view(view, observation.player.diplomatic_favor)
        })
}
