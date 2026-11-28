//! Military power in a City-State's Targets unit memory.

#[cfg(test)]
use crate::model::UnitKind;
use crate::{
    ids::{PlayerId, PlotId},
    model::Game,
    rules::{Domain, Ruleset, UnitClass},
    tactics::formation_strength_bonus,
};

pub(crate) fn local_unit_power(
    rules: &Ruleset,
    game: &Game,
    observer: PlayerId,
    owner: PlayerId,
    center: PlotId,
    radius: u32,
    minimum_base_combat: i32,
) -> i64 {
    super::opening_combat::assault_sightings(game, observer)
        .filter(|seen| {
            seen.owner == owner
                && seen.age <= 2
                && game
                    .board
                    .distance(center, seen.plot)
                    .is_some_and(|distance| distance <= radius)
        })
        .filter_map(|seen| {
            let definition = rules.units.get(*seen.kind)?;
            let melee = if definition.class == UnitClass::Religious {
                0
            } else {
                definition.melee
            };
            let base = melee.max(definition.ranged);
            if base < minimum_base_combat {
                return None;
            }
            let formation = formation_strength_bonus(seen.formation);
            let owner_bonus = if formation > 0 && definition.domain != Domain::Sea {
                game.players.get(owner).map_or(0, |player| {
                    crate::civilization::complete::formation_strength_bonus(
                        rules,
                        player,
                        seen.formation,
                    )
                })
            } else {
                0
            };
            let damage = (100 - seen.hp.clamp(0, 100)) as f32;
            let wounded = (damage * 10.0 * 0.01) as i64;
            Some(i64::from(base) - wounded + i64::from(formation) + i64::from(owner_bonus))
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Simulator,
        model::{PlayerKind, Unit},
        npc::opening_combat,
        setup::{GameConfig, GameDifficulty, StartEra, new_game},
    };
    use std::sync::Arc;

    #[test]
    fn classical_save_initializes_on_real_owner_activation_and_creation_is_immediate() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                start_era: StartEra::Classical,
                difficulty: Some(GameDifficulty::King),
                city_states: 1,
                major_players: 2,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let mut value = serde_json::to_value(&game).unwrap();
        value["systems"]["npc"]
            .as_object_mut()
            .unwrap()
            .remove("opening_combat");
        let mut sim = Simulator::new(rules, serde_json::from_value(value).unwrap()).unwrap();
        let (observer, city_state) = sim
            .game
            .players
            .iter()
            .find(|(_, player)| player.kind == PlayerKind::CityState)
            .unwrap();
        let warrior = city_state
            .units
            .iter()
            .copied()
            .find(|&id| {
                sim.game
                    .units
                    .get(id)
                    .is_some_and(|unit| unit.kind == UnitKind::Warrior)
            })
            .unwrap();
        let plot = sim.game.units.get(warrior).unwrap().plot;
        let power = |sim: &Simulator| {
            local_unit_power(&sim.rules, &sim.game, observer, observer, plot, 0, 0)
        };
        assert_eq!(power(&sim), 0);
        assert!(sim.game.systems.npc.opening_combat.is_none());

        sim.game.active_player = observer;
        crate::engine::initialize_first_activation(&sim.rules, &mut sim.game);
        assert_eq!(power(&sim), 20);
        assert_eq!(
            opening_combat::opening_warrior_count(&sim.game, observer),
            None
        );
        assert_eq!(
            opening_combat::city_state_build_combat(&sim.game, observer),
            None
        );

        let add = |sim: &mut Simulator, plot| {
            crate::lifecycle::create_unit(
                &sim.rules,
                &mut sim.game,
                Unit {
                    owner: observer,
                    kind: UnitKind::BatteringRam,
                    plot,
                    hp: 50,
                    ..Unit::default()
                },
            )
        };
        let nowhere = PlotId(u32::MAX);
        let invalid = add(&mut sim, nowhere);
        assert!(
            opening_combat::assault_sightings(&sim.game, observer).all(|seen| seen.plot != nowhere)
        );
        crate::lifecycle::remove_unit(&sim.rules, &mut sim.game, invalid);
        add(&mut sim, plot);
        assert_eq!(power(&sim), 15);
        let saved = serde_json::to_string(&sim.game).unwrap();
        sim.game = serde_json::from_str(&saved).unwrap();
        assert_eq!(power(&sim), 15);
    }
}
