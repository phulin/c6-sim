use super::{ActionSpace, PlayerView};

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    out.families.extend(view.congress_options());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        action_space::{ActionFamily, Availability},
        congress::{
            Agenda, Command as CongressCommand, Competition, EmergencyCommand, EmergencyKind,
            Opportunity, Resolution, Session, Side, Target,
        },
        engine::{Command, Obligation},
        ids::PlayerId,
        model::City,
        rules::Ruleset,
        setup::{GameConfig, new_game},
        systems::{PendingCapture, SystemCommand},
    };

    #[test]
    fn full_congress_mask_keeps_compound_choices_and_obeys_capture_priority() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let rival = PlayerId(1);
        let player = game.players.get_mut(actor).unwrap();
        player.diplomatic_favor = 60;
        player.gold = 500;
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
        });
        for started in [false, true] {
            state.competitions.push(Competition {
                kind: EmergencyKind::Aid { victim: rival },
                invited: vec![actor],
                responses: started.then_some((actor, true)).into_iter().collect(),
                scores: Default::default(),
                deadline: game.turn + 10,
                started,
                resolved: false,
                ballots: Default::default(),
                opens: game.turn,
                announced: started,
                last_scored_turn: game.turn,
                away_turns: 0,
                previous_open_borders: Default::default(),
            });
        }

        let view = PlayerView::new(&rules, &game).unwrap();
        let mut space = ActionSpace {
            obligations: view.obligations().to_vec(),
            ..Default::default()
        };
        add(&view, &mut space);

        let order = |command| Command::System(SystemCommand::Congress(command));
        let vote = |votes| {
            order(CongressCommand::Vote {
                agenda: 0,
                side: Side::B,
                target: Target::UnitClass("melee".into()),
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
        assert_eq!(space.families.len(), 6);
        assert_eq!(space.families[0].resolves, [Obligation::Congress]);
        assert_eq!(space.families[1].resolves, [Obligation::Congress]);
        assert!(space.families[0].choices.contains(&vote(3)));
        assert!(space.families[1].choices.contains(&invitation));
        assert!(space.families[2].choices.contains(&aid(237)));
        assert!(space.families[3].choices.contains(&proposal));
        assert!(matches!(
            space.families[4].choices,
            ActionFamily::Congress(_)
        ));
        assert!(!space.contains(&vote(5)));
        assert!(matches!(
            space.availability(&aid(500)),
            Some(Availability::Conditional { .. })
        ));
        assert!(!space.contains(&aid(501)));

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
        let view = PlayerView::new(&rules, &game).unwrap();
        let mut space = ActionSpace {
            obligations: view.obligations().to_vec(),
            ..Default::default()
        };
        add(&view, &mut space);
        assert!(space.obligations.contains(&Obligation::Congress));
        assert!(space.families.is_empty());
        assert!(!view.allows(&vote(3)).unwrap());
    }
}
