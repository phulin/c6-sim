//! Complete scalar decision domains copied into an actor's observation.
//! No sampler or hidden Game reference belongs in this transport.
use super::{Command, EmergencyCommand, VotePrice};
use crate::{
    action_space::{ActionFamily, ActionSpace, Availability, Family},
    engine::Obligation,
    ids::PlayerId,
    model::Game,
    rules::Ruleset,
};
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

    #[test]
    fn optional_congress_choices_match_export_and_keep_aid_treasury_private() {
        use crate::{
            congress::{Competition, EmergencyKind},
            engine::Command as EngineCommand,
            setup::{GameConfig, new_game},
            systems::SystemCommand,
        };

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let (recipient, _) = game
            .players
            .iter()
            .find(|(id, player)| *id != actor && player.kind == crate::model::PlayerKind::Major)
            .unwrap();
        game.players.get_mut(actor).unwrap().gold = 12345;
        game.players.get_mut(actor).unwrap().diplomatic_favor = 1000;
        game.players.get_mut(recipient).unwrap().gold = i32::MAX;
        super::super::disaster(&mut game, actor);
        game.systems.congress.last_session = 1;
        game.systems.congress.competitions.push(Competition {
            kind: EmergencyKind::Aid { victim: recipient },
            invited: vec![actor],
            responses: [(actor, true)].into(),
            scores: Default::default(),
            deadline: game.turn + 10,
            started: true,
            resolved: false,
            ballots: Default::default(),
            opens: 0,
            announced: true,
            last_scored_turn: game.turn,
            away_turns: 0,
            previous_open_borders: Default::default(),
        });
        let optional = optional_decision_families(&game, actor);
        assert!(!optional.is_empty());
        assert!(optional.iter().all(|family| family.resolves.is_empty()));
        let exported = observe(&rules, &game, actor);
        let favor = game.players.get(actor).unwrap().diplomatic_favor;
        let exported = action_options_from_view(&exported, favor);
        let orders = [
            EmergencyCommand::Propose { opportunity: 0 },
            EmergencyCommand::SendAid {
                competition: 0,
                gold: 1234,
            },
        ];
        for order in orders {
            let order = Command::Emergency(order);
            assert!(allows_order(&rules, &game, actor, &order));
            let command = EngineCommand::System(SystemCommand::Congress(order));
            for families in [&optional, &exported] {
                assert!(
                    families
                        .iter()
                        .any(|family| family.choices.contains(&command))
                );
            }
        }
        assert!(
            super::super::validate(
                &rules,
                &game,
                actor,
                &Command::Emergency(EmergencyCommand::SendAid {
                    competition: 0,
                    gold: 1234,
                }),
            )
            .is_err()
        );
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
    view.invitations = invitation_options(game, actor);
    view.aid = aid_options(game, actor).collect();
    view.commands = proposal_options(game, actor)
        .chain(invitation_responses(&view.invitations))
        .collect();
    view
}

fn invitation_options(game: &Game, actor: PlayerId) -> Vec<InvitationOptions> {
    let price = VotePrice::for_game(game);
    let mut max_votes = None;
    (0..game.systems.congress.competitions.len())
        .filter(|&competition| {
            super::validate_emergency(
                game,
                actor,
                &EmergencyCommand::Respond {
                    competition,
                    join: false,
                },
            )
            .is_ok()
        })
        .map(|competition| InvitationOptions {
            competition,
            max_votes: *max_votes.get_or_insert_with(|| price.max_votes(favor(game, actor))),
            price,
        })
        .collect()
}

fn favor(game: &Game, actor: PlayerId) -> i32 {
    game.players.get(actor).map_or(0, |p| p.diplomatic_favor)
}

fn aid_option(game: &Game, actor: PlayerId, competition: usize) -> Option<AidOptions> {
    let max_gold = game.players.get(actor)?.gold;
    let contest = game.systems.congress.competitions.get(competition)?;
    // Recipient treasury capacity is private and is rechecked on execution.
    (max_gold > 0 && contest.aid_contribution_open(game, actor)).then_some(AidOptions {
        competition,
        min_gold: 1,
        max_gold,
    })
}

fn aid_options(game: &Game, actor: PlayerId) -> impl Iterator<Item = AidOptions> {
    (0..game.systems.congress.competitions.len())
        .filter_map(move |competition| aid_option(game, actor, competition))
}

fn proposal_options(game: &Game, actor: PlayerId) -> impl Iterator<Item = Command> {
    (0..game.systems.congress.opportunities.len())
        .map(|opportunity| EmergencyCommand::Propose { opportunity })
        .filter(move |command| super::validate_emergency(game, actor, command).is_ok())
        .map(Command::Emergency)
}

fn invitation_responses(invitations: &[InvitationOptions]) -> impl Iterator<Item = Command> {
    invitations.iter().flat_map(|options| {
        [false, true].map(|join| {
            Command::Emergency(EmergencyCommand::Respond {
                competition: options.competition,
                join,
            })
        })
    })
}

fn decision_families(
    ballots: &[super::BallotOptions],
    invitations: &[InvitationOptions],
    aid: impl IntoIterator<Item = AidOptions>,
    commands: impl IntoIterator<Item = Command>,
    favor: i32,
) -> Vec<Family> {
    let mut space = ActionSpace::default();
    space.extend_ballots(ballots, favor);
    for options in invitations {
        space.push(
            ActionFamily::CongressInvitation(options.clone()),
            Availability::Known,
            vec![Obligation::Congress],
        );
    }
    for options in aid {
        space.push(
            ActionFamily::CongressAid(options),
            Availability::Conditional {
                reason: "Recipient treasury capacity is private".into(),
            },
            vec![],
        );
    }
    for command in commands {
        let resolves = if super::is_required(&command) {
            vec![Obligation::Congress]
        } else {
            vec![]
        };
        space.push(
            ActionFamily::Congress(vec![command]),
            Availability::Known,
            resolves,
        );
    }
    space.families
}

pub(crate) fn borrowed_decision_families(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    required_only: bool,
) -> Vec<Family> {
    let ballots = super::ballot_options(rules, game, actor);
    let invitations = invitation_options(game, actor);
    let responses = invitation_responses(&invitations);
    let favor = favor(game, actor);
    if required_only {
        return decision_families(&ballots, &invitations, [], responses, favor);
    }
    decision_families(
        &ballots,
        &invitations,
        aid_options(game, actor),
        proposal_options(game, actor).chain(responses),
        favor,
    )
}

pub(crate) fn has_optional_decision(game: &Game, actor: PlayerId) -> bool {
    aid_options(game, actor).next().is_some() || proposal_options(game, actor).next().is_some()
}

pub(crate) fn optional_decision_families(game: &Game, actor: PlayerId) -> Vec<Family> {
    decision_families(
        &[],
        &[],
        aid_options(game, actor),
        proposal_options(game, actor),
        favor(game, actor),
    )
}

pub(crate) fn allows_order(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    command: &Command,
) -> bool {
    if let Command::Emergency(EmergencyCommand::SendAid { competition, gold }) = *command {
        return aid_option(game, actor, competition).is_some_and(|options| options.contains(gold));
    }
    super::validate(rules, game, actor, command).is_ok()
}

pub fn action_options_from_view(view: &PublicView, favor: i32) -> Vec<Family> {
    decision_families(
        &view.ballots,
        &view.invitations,
        view.aid.iter().cloned(),
        view.commands.iter().cloned(),
        favor,
    )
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
