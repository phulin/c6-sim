use super::{ActionSpace, PlayerView};
#[cfg(test)]
use crate::model::UnitKind;
use crate::religion::DecisionScope;

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    let mut founding = Vec::new();
    for scope in view.religion_scopes() {
        if let DecisionScope::Founding(prophet) = scope {
            founding.extend(view.religion_founding_options(prophet));
        } else {
            out.families.extend(view.religion_scope_options(scope));
        }
    }
    out.families.extend(founding);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DistrictKind;
    use crate::{
        MovementPoints,
        action_space::Availability,
        engine::{Command, Simulator},
        ids::PlayerId,
        model::{District, Religion, Unit},
        religion::{BeliefId, Command as ReligionCommand},
        rules::Ruleset,
        setup::{GameConfig, new_game},
        systems::SystemCommand,
    };
    use std::sync::Arc;

    #[test]
    fn full_religion_mask_keeps_unit_orders_before_compound_founding() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
        let view = sim.player_view().unwrap();
        let actor = view.player();
        let settler = view.eligible_founders()[0];
        let name = view.founding_option(settler).suggested_name;
        sim.execute(actor, Command::FoundCity { settler, name })
            .unwrap();
        let player = sim.game.players.get_mut(actor).unwrap();
        let city = player.cities[0];
        player.pantheon = Some(BeliefId::GodOfTheSea);
        let state = sim.game.cities.get_mut(city).unwrap();
        let plot = state.plot;
        state.districts.push(sim.game.districts.insert(District {
            city,
            kind: DistrictKind::HolySite,
            plot,
            ..Default::default()
        }));
        let foreign_religion = sim.game.world.religions.insert(Religion {
            founder: PlayerId(1),
            name: "Religion".into(),
            ..Default::default()
        });
        let prophet = sim.game.units.insert(Unit {
            owner: actor,
            kind: UnitKind::GreatProphet,
            plot,
            hp: 100,
            ..Default::default()
        });
        let missionary = sim.game.units.insert(Unit {
            owner: actor,
            kind: UnitKind::Missionary,
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(1),
            charges: 2,
            religion: Some(foreign_religion),
            ..Default::default()
        });
        player.units.extend([prophet, missionary]);
        let view = sim.player_view().unwrap();
        let mut space = ActionSpace::default();
        add(&view, &mut space);

        let spread = Command::System(SystemCommand::Religion(ReligionCommand::Spread {
            unit: missionary,
            city,
        }));
        let found = |name: &str, additional_belief: BeliefId| {
            Command::System(SystemCommand::Religion(ReligionCommand::Found {
                prophet,
                city,
                name: name.into(),
                additional_belief,
                follower: BeliefId::ChoralMusic,
            }))
        };
        assert_eq!(space.families.len(), 2);
        assert!(space.families[0].choices.contains(&spread));
        let valid = found("A Chosen Name", BeliefId::Mosque);
        assert!(space.families[1].choices.contains(&valid));
        assert_eq!(space.availability(&valid), Some(&Availability::Known));
        assert!(view.allows(&valid).unwrap());
        assert!(!space.contains(&found("Religion", BeliefId::Mosque)));
        assert!(!space.contains(&found("A Chosen Name", BeliefId::GodOfTheSea)));
    }
}
