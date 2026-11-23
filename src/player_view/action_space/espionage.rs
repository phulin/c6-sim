use super::{ActionSpace, PlayerView};
use crate::{
    action_space::{ActionFamily, Availability},
    espionage::Command,
};

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    let mut releases = Vec::new();
    for spy in view.espionage_spies() {
        for family in view.espionage_options(spy) {
            if let ActionFamily::Espionage(commands) = &family.choices
                && matches!(commands.as_slice(), [Command::Release { .. }])
            {
                releases.extend_from_slice(commands);
            } else {
                out.families.push(family);
            }
        }
    }
    if !releases.is_empty() {
        out.push(
            ActionFamily::Espionage(releases),
            Availability::Known,
            vec![],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command as EngineCommand,
        engine::Obligation,
        espionage::{EscapeRoute, MissionState, Spy},
        ids::{CityId, PlayerId, UnitId},
        rules::Ruleset,
        setup::{GameConfig, new_game},
        systems::SystemCommand,
    };

    #[test]
    fn complete_espionage_tags_escape_and_groups_later_prisoner_releases() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let foreign = PlayerId(1);
        let spy = UnitId(100);
        let held = [UnitId(99), UnitId(101)];
        let mut register = |id, owner, status| {
            game.systems.espionage.spies.insert(
                id,
                Spy {
                    owner,
                    level: 1,
                    promotions: Default::default(),
                    promotion_pending: false,
                    sources_until: 0,
                    promotion_offers: Default::default(),
                    status,
                    intel: Vec::new(),
                },
            );
        };
        register(
            spy,
            actor,
            MissionState::EscapeChoice {
                city: CityId(0),
                captor: foreign,
            },
        );
        for prisoner in held {
            register(prisoner, foreign, MissionState::Captured { captor: actor });
        }
        let view = PlayerView::new(&rules, &game).unwrap();
        let mut space = ActionSpace {
            obligations: view.obligations().to_vec(),
            ..ActionSpace::default()
        };
        add(&view, &mut space);
        let families: Vec<_> = space
            .families
            .iter()
            .filter(|family| matches!(family.choices, ActionFamily::Espionage(_)))
            .collect();
        let [escape, release] = families.as_slice() else {
            panic!("expected an escape family and a pooled release family");
        };
        let escape_order = |route| Command::Escape { spy, route };
        let releases = held.map(|spy| Command::Release { spy });
        assert_eq!(escape.resolves, [Obligation::SpyEscape(spy)]);
        assert!(matches!(&escape.choices, ActionFamily::Espionage(commands)
            if *commands == [escape_order(EscapeRoute::Foot)]));
        assert!(
            matches!(&release.choices, ActionFamily::Espionage(commands) if *commands == releases)
        );
        let wrap = |command| EngineCommand::System(SystemCommand::Espionage(command));
        assert!(space.contains(&wrap(escape_order(EscapeRoute::Foot))));
        for route in [EscapeRoute::Vehicle, EscapeRoute::Boat, EscapeRoute::Air] {
            assert!(!space.contains(&wrap(escape_order(route))));
        }
    }
}
