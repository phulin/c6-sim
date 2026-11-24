use super::{ActionSpace, PlayerView};
use crate::{diplomacy::DecisionScope, engine::Obligation};

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    let mut scopes = view.diplomatic_scopes().peekable();
    while let Some(scope) =
        scopes.next_if(|scope| matches!(scope, DecisionScope::Offer(_) | DecisionScope::Promise(_)))
    {
        out.families.extend(view.diplomatic_scope_options(scope));
    }
    for need in &out.obligations {
        if let Obligation::Defection(city) = *need {
            out.families.extend(view.defection_options(city));
        }
    }
    out.families
        .extend(scopes.flat_map(|scope| view.diplomatic_scope_options(scope)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        action_space::{ActionFamily, Availability},
        diplomacy::{Command as DiplomaticCommand, DefectionIntent, DefectionKind, Offer, Terms},
        engine::Command,
        ids::PlayerId,
        model::City,
        rules::Ruleset,
        setup::{GameConfig, new_game},
        systems::SystemCommand,
    };

    #[test]
    fn full_diplomacy_mask_keeps_offers_and_loyalty_before_peer_deals() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let rival = PlayerId(1);
        let actor_state = game.players.get_mut(actor).unwrap();
        actor_state.met.clear();
        actor_state.met.insert(rival);
        actor_state.gold.set_cents(800);
        let city = game.cities.insert(City {
            owner: actor,
            founder: rival,
            ..Default::default()
        });
        let state = &mut game.systems.diplomacy;
        state.defections.insert(
            city,
            DefectionIntent {
                recipient: actor,
                previous_owner: rival,
                kind: DefectionKind::CourtOfLove,
            },
        );
        state.offers.push(Offer {
            proposer: rival,
            target: actor,
            give: Terms {
                gold: 100,
                ..Terms::default()
            },
            receive: Terms::default(),
            alliance_renewal: None,
            duration: 10,
            expires: game.turn + 10,
            resolved: false,
            outcome: None,
        });

        let view = PlayerView::new(&rules, &game).unwrap();
        let mut space = ActionSpace {
            obligations: view.obligations().to_vec(),
            ..Default::default()
        };
        add(&view, &mut space);

        let order = |command| Command::System(SystemCommand::Diplomacy(command));
        let respond = |accept| order(DiplomaticCommand::Respond { offer: 0, accept });
        assert!(space.families[0].choices.contains(&respond(false)));
        assert!(space.families[1].choices.contains(&respond(true)));
        assert_eq!(
            space.availability(&respond(false)),
            Some(&Availability::Known)
        );
        assert!(matches!(
            space.availability(&respond(true)),
            Some(Availability::Conditional { .. })
        ));
        assert_eq!(space.families[2].resolves, [Obligation::Defection(city)]);
        assert!(
            space.families[2]
                .choices
                .contains(&order(DiplomaticCommand::RespondDefection {
                    city,
                    accept: true
                }))
        );
        assert!(matches!(
            space.families.last().unwrap().choices,
            ActionFamily::NegotiatedDeal(_)
        ));

        let proposal = |gold| {
            order(DiplomaticCommand::Propose {
                target: rival,
                give: Terms {
                    gold,
                    ..Terms::default()
                },
                receive: Terms {
                    gold: 400,
                    ..Terms::default()
                },
                duration: 10,
            })
        };
        let valid = proposal(800);
        assert!(matches!(
            space.availability(&valid),
            Some(Availability::Conditional { .. })
        ));
        assert!(view.allows(&valid).unwrap());
        assert!(!space.contains(&proposal(900)));
    }
}
