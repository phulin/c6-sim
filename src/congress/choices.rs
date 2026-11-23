//! World Congress action families and their scalar decision domains.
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
    /// Each allowed side accepts every integer vote count in 1..=max_votes.
    pub max_votes: u32,
    /// A designated target may vote only on this side. Invitees have both sides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_approval: Option<bool>,
    #[serde(default, skip_serializing_if = "VotePrice::is_standard")]
    pub price: VotePrice,
}
impl InvitationOptions {
    pub fn allows_side(&self, approve: bool) -> bool {
        self.required_approval
            .is_none_or(|required| approve == required)
    }

    pub fn contains_votes(&self, votes: u32) -> bool {
        votes > 0 && votes <= self.max_votes
    }
}

fn invitation_options(game: &Game, actor: PlayerId) -> Vec<InvitationOptions> {
    let price = VotePrice::for_game(game);
    let mut max_votes = None;
    (0..game.systems.congress.competitions.len())
        .filter_map(|competition| {
            let voter = super::emergency_ballot_options(game, actor, competition)?;
            Some(InvitationOptions {
                competition,
                max_votes: *max_votes.get_or_insert_with(|| price.max_votes(favor(game, actor))),
                required_approval: voter.required_approval(),
                price,
            })
        })
        .collect()
}

fn favor(game: &Game, actor: PlayerId) -> i32 {
    game.players.get(actor).map_or(0, |p| p.diplomatic_favor)
}

fn aid_option(game: &Game, actor: PlayerId, competition: usize) -> Option<AidOptions> {
    if game.phase != crate::model::Phase::Decisions {
        return None;
    }
    let max_gold = game.players.get(actor)?.gold.cents();
    let contest = game.systems.congress.competitions.get(competition)?;
    // Recipient treasury capacity is private and is rechecked on execution.
    (max_gold > 0 && contest.aid_contribution_open(game, competition, actor)).then_some(
        AidOptions {
            competition,
            min_gold: 1,
            max_gold,
        },
    )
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
        [false, true]
            .into_iter()
            .filter(|&join| options.allows_side(join))
            .map(|join| {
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
            required_approval: None,
            price: VotePrice::default(),
        };
        assert!(invitation.contains_votes(13));
        assert!(!invitation.contains_votes(0));
        assert!(!invitation.contains_votes(19));
    }

    #[test]
    fn optional_congress_choices_keep_aid_treasury_private() {
        use crate::{
            congress::{Competition, EmergencyKind},
            engine::{Command as EngineCommand, Simulator},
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
        game.players.get_mut(actor).unwrap().gold.set_cents(12345);
        game.players.get_mut(actor).unwrap().diplomatic_favor = 1000;
        game.players
            .get_mut(recipient)
            .unwrap()
            .gold
            .set_cents(i32::MAX);
        game.turn = 32;
        game.world.era = crate::model::Era::Medieval;
        super::super::disaster(&mut game, actor);
        game.systems.congress.competitions.push(Competition {
            kind: EmergencyKind::Aid { victim: recipient },
            invited: vec![actor],
            prepared_electorate: false,
            responses: [(actor, true)].into(),
            scores: Default::default(),
            deadline: game.turn + 10,
            started: true,
            resolved: false,
            ballots: Default::default(),
            opens: 15,
            announced: true,
            last_scored_turn: game.turn,
            away_turns: 0,
            previous_open_borders: Default::default(),
        });
        let sim = Simulator {
            rules: std::sync::Arc::new(rules),
            game,
        };
        let view = sim.player_view().unwrap();
        let optional = view.optional_congress_options();
        assert_eq!(optional.len(), 2);
        assert!(matches!(optional[0].choices, ActionFamily::CongressAid(_)));
        assert!(matches!(optional[1].choices, ActionFamily::Congress(_)));
        assert!(optional.iter().all(|family| family.resolves.is_empty()));
        let all = view.congress_options();
        let orders = [
            EmergencyCommand::Propose { opportunity: 0 },
            EmergencyCommand::SendAid {
                competition: 0,
                gold: 1234,
            },
        ];
        for order in orders {
            let order = Command::Emergency(order);
            let command = EngineCommand::System(SystemCommand::Congress(order));
            assert!(view.allows(&command).unwrap());
            for families in [&optional, &all] {
                assert!(
                    families
                        .iter()
                        .any(|family| family.choices.contains(&command))
                );
            }
        }
        assert!(
            super::super::validate(
                &sim.rules,
                &sim.game,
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
