use super::{ActionSpace, PlayerView};
use crate::action_space::{ActionFamily, Availability};
#[cfg(test)]
use crate::model::UnitKind;

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    let Some(choices) = view.civilization_choices() else {
        return;
    };
    let mut known = Vec::new();
    let mut conditional = Vec::new();
    let mut conditional_availability = None;
    for unit in choices.optional_unit_ids() {
        for family in choices.unit_options(unit) {
            if let ActionFamily::Civilization(commands) = family.choices {
                if family.availability == Availability::Known {
                    known.extend(commands);
                } else {
                    conditional.extend(commands);
                    conditional_availability = Some(family.availability);
                }
            }
        }
    }
    if !known.is_empty() {
        out.push(
            ActionFamily::Civilization(known),
            Availability::Known,
            vec![],
        );
    }
    if let Some(availability) = conditional_availability {
        out.push(
            ActionFamily::Civilization(conditional),
            availability,
            vec![],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CivilizationKind, LeaderKind};
    use crate::{
        MovementPoints,
        civilization::{
            CivilizationSelection,
            complete::{Comandante, Command, General},
        },
        model::{Era, Unit},
        rules::Ruleset,
        setup::{GameConfig, new_game_with_roster},
    };

    #[test]
    fn complete_civilization_pools_unit_orders_by_stable_id() {
        let rules = Ruleset::stock();
        let mut game = new_game_with_roster(
            &rules,
            GameConfig {
                major_players: 2,
                ..Default::default()
            },
            &[
                CivilizationSelection {
                    civilization: CivilizationKind::GranColombia,
                    leader: LeaderKind::SimonBolivar,
                },
                CivilizationSelection {
                    civilization: CivilizationKind::Rome,
                    leader: LeaderKind::Trajan,
                },
            ],
        )
        .unwrap();
        let actor = game.active_player;
        let plot = game
            .units
            .get(game.players.get(actor).unwrap().units[0])
            .unwrap()
            .plot;
        let units = [Comandante::RafaelUrdaneta, Comandante::MarianoMontilla].map(|identity| {
            let id = crate::lifecycle::insert_unit(
                &mut game,
                Unit {
                    owner: actor,
                    kind: UnitKind::ComandanteGeneral,
                    plot,
                    hp: 100,
                    movement: MovementPoints::ONE,
                    ..Default::default()
                },
            );
            game.systems.civilization.generals.insert(
                id,
                General {
                    identity,
                    era: Era::Classical,
                },
            );
            id
        });
        game.players.get_mut(actor).unwrap().units.reverse();
        let view = PlayerView::new(&rules, &game).unwrap();
        let mut space = ActionSpace {
            obligations: view.obligations().to_vec(),
            ..ActionSpace::default()
        };
        add(&view, &mut space);
        let families: Vec<_> = space
            .families
            .iter()
            .filter(|family| matches!(family.choices, ActionFamily::Civilization(_)))
            .collect();
        let [family] = families.as_slice() else {
            panic!("expected one pooled Civilization family");
        };
        assert_eq!(family.availability, Availability::Known);
        assert!(
            matches!(&family.choices, ActionFamily::Civilization(commands)
            if *commands == units.map(|unit| Command::RetireGeneral { unit, target: None }))
        );
    }
}
