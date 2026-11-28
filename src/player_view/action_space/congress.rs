use super::{ActionSpace, PlayerView};

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    out.families.extend(view.congress_options());
}

#[cfg(test)]
mod tests {
    use super::PlayerView;
    use crate::{
        action_space::Availability,
        congress::{
            Agenda, Command as CongressCommand, Competition, EmergencyCommand, EmergencyKind,
            Opportunity, Resolution, Session, Side, Target, VotingSession,
        },
        engine::{Command, Obligation},
        ids::PlayerId,
        model::{City, Era, Phase},
        rules::{Ruleset, UnitClass},
        setup::{GameConfig, new_game},
        systems::{PendingCapture, SystemCommand},
    };

    #[test]
    fn congress_mask_advertises_only_the_choices_for_the_current_phase() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.turn = 15;
        game.world.era = Era::Medieval;
        let actor = game.active_player;
        let rival = PlayerId(1);
        let player = game.players.get_mut(actor).unwrap();
        player.diplomatic_favor = 60;
        player.gold.set_cents(500);
        let state = &mut game.systems.congress;
        state.last_session = 1;
        state.session = Some(Session {
            opened: game.turn,
            participants: vec![actor, rival],
            agenda: vec![Agenda {
                resolution: Resolution::MilitaryAdvisory,
                ballots: Default::default(),
            }],
        });
        state.opportunities.push(Opportunity {
            kind: EmergencyKind::Aid { victim: actor },
            expires: game.turn + 10,
            proposed: false,
            eligible_proposers: vec![actor],
            trigger_plot: None,
        });
        for started in [false, true] {
            state.competitions.push(Competition {
                kind: EmergencyKind::Aid { victim: rival },
                invited: vec![actor],
                prepared_electorate: false,
                responses: started.then_some((actor, true)).into_iter().collect(),
                scores: Default::default(),
                deadline: game.turn + 10,
                started,
                resolved: false,
                ballots: Default::default(),
                opens: game.turn,
                announced: true,
                last_scored_turn: game.turn,
                away_turns: 0,
                previous_open_borders: Default::default(),
            });
        }

        let order = |command| Command::System(SystemCommand::Congress(command));
        let vote = |votes| {
            order(CongressCommand::Vote {
                agenda: 0,
                side: Side::B,
                target: Target::UnitClass(UnitClass::Melee),
                votes,
            })
        };
        let emergency = |command| order(CongressCommand::Emergency(command));
        let invitation = emergency(EmergencyCommand::Vote {
            competition: 0,
            approve: true,
            votes: 3,
        });
        let aid = |gold| {
            emergency(EmergencyCommand::SendAid {
                competition: 1,
                gold,
            })
        };
        let proposal = emergency(EmergencyCommand::Propose { opportunity: 0 });
        let mask = |game: &crate::model::Game| {
            PlayerView::new(&rules, game)
                .unwrap()
                .action_space()
                .unwrap()
        };
        let space = mask(&game);
        assert!(!space.contains(&vote(3)));
        assert!(!space.contains(&invitation));
        assert!(space.contains(&aid(237)));
        assert!(space.contains(&proposal));
        assert!(matches!(
            space.availability(&aid(500)),
            Some(Availability::Conditional { .. })
        ));
        assert!(!space.contains(&aid(501)));

        game.phase = Phase::WorldCongress(VotingSession::Regular);
        let space = mask(&game);
        assert_eq!(space.obligations, [Obligation::Congress]);
        assert_eq!(space.families.len(), 1);
        assert!(space.contains(&vote(3)));
        assert!(!space.contains(&vote(5)));
        assert!(!space.contains(&invitation));
        assert!(!space.contains(&proposal));

        game.systems.congress.session = None;
        game.phase = Phase::WorldCongress(VotingSession::Special { agenda: vec![0] });
        let space = mask(&game);
        assert_eq!(space.obligations, [Obligation::Congress]);
        assert!(space.contains(&invitation));
        assert!(!space.contains(&vote(3)));
        assert!(!space.contains(&aid(237)));
        assert!(!space.contains(&proposal));

        game.phase = Phase::Decisions;
        let captured = game.cities.insert(City {
            owner: actor,
            founder: rival,
            occupied: true,
            ..Default::default()
        });
        game.systems.pending_captures.insert(
            captured,
            PendingCapture {
                captor: actor,
                previous_owner: rival,
            },
        );
        let space = mask(&game);
        assert!(
            space
                .obligations
                .contains(&Obligation::CapturedCity(captured))
        );
        assert!(space.contains(&proposal));
        assert!(space.contains(&aid(237)));
    }
}
