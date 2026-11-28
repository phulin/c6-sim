//! Military power in a City-State's Targets unit memory.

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
    if rules.id != crate::content::STOCK_RULESET_ID {
        return 0;
    }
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
            let definition = rules.units.get(seen.kind.as_str())?;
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
        Command, Simulator,
        hex::Board,
        ids::UnitId,
        model::{Player, PlayerKind, Plot, Unit, UnitStore},
        npc::opening_combat,
        setup::{GameConfig, GameDifficulty, StartEra, new_game},
    };
    use std::sync::Arc;

    const CENTER: PlotId = PlotId(0);
    const ENEMY: PlayerId = PlayerId(0);
    const OTHER: PlayerId = PlayerId(1);

    struct Fixture {
        rules: Ruleset,
        game: Game,
        observer: PlayerId,
    }

    impl Fixture {
        fn new() -> Self {
            let rules = Ruleset::stock();
            let mut game = new_game(
                &rules,
                GameConfig {
                    city_states: 0,
                    barbarians: false,
                    major_players: 2,
                    difficulty: Some(GameDifficulty::Prince),
                    ..GameConfig::default()
                },
            )
            .unwrap();
            game.board = Board::new(12, 1, false, Plot::default());
            game.units = UnitStore::new_stock();
            for (_, player) in game.players.iter_mut() {
                player.units.clear();
            }
            let observer = game.players.insert(Player {
                alive: true,
                kind: PlayerKind::CityState,
                ..Player::default()
            });
            game.active_player = observer;
            Self {
                rules,
                game,
                observer,
            }
        }

        fn unit(&mut self, owner: PlayerId, kind: &str, plot: u32, hp: i32) -> UnitId {
            crate::lifecycle::insert_unit(
                &mut self.game,
                Unit {
                    owner,
                    kind: kind.into(),
                    plot: PlotId(plot),
                    hp,
                    attacks_remaining: 1,
                    ..Unit::default()
                },
            )
        }

        fn visible(&mut self, plots: &[u32]) {
            self.game.players.get_mut(self.observer).unwrap().visible =
                plots.iter().copied().map(PlotId).collect();
        }

        fn scan(&mut self) {
            opening_combat::begin_activation(&self.rules, &mut self.game, self.observer);
            opening_combat::scan(&self.rules, &mut self.game);
        }

        fn power(&self, owner: PlayerId, plot: PlotId, radius: u32, minimum: i32) -> i64 {
            local_unit_power(
                &self.rules,
                &self.game,
                self.observer,
                owner,
                plot,
                radius,
                minimum,
            )
        }
    }

    #[test]
    fn fog_keeps_the_last_plot_and_hp_through_death_and_ages_once_per_activation() {
        let mut f = Fixture::new();
        let target = f.unit(ENEMY, "warrior", 3, 50);
        f.visible(&[3]);
        f.scan();
        assert_eq!(f.power(ENEMY, CENTER, 2, 0), 0);
        assert_eq!(f.power(ENEMY, CENTER, 3, 0), 15);
        f.game.units.relocate(target, PlotId(8)).unwrap().hp = 100;
        // The older opening pipeline learns about an attack even outside
        // ordinary sight. It gives Targets no update to the remembered plot.
        opening_combat::observe_attacker(&f.rules, &mut f.game, f.observer, target);
        assert_eq!(f.power(ENEMY, CENTER, 3, 0), 15);
        assert_eq!(f.power(ENEMY, PlotId(8), 0, 0), 0);
        f.game.units.remove(target).unwrap();
        for expected in [15, 15, 0] {
            f.game.turn += 1;
            f.scan();
            f.scan();
            opening_combat::end_activation(&f.rules, &mut f.game, f.observer);
            assert_eq!(f.power(ENEMY, CENTER, 3, 0), expected);
        }
    }

    #[test]
    fn each_observer_uses_own_detection_and_the_main_plot_layer() {
        let mut f = Fixture::new();
        let enemy = f.unit(ENEMY, "warrior", 1, 100);
        let other = f.unit(OTHER, "warrior", 1, 100);
        assert_eq!(
            f.game.units.stock_owner_unit_id(enemy),
            f.game.units.stock_owner_unit_id(other)
        );
        f.unit(ENEMY, "apostle", 1, 100);
        let hidden = f.unit(ENEMY, "privateer", 3, 100);
        let own = f.unit(f.observer, "warrior", 0, 100);
        f.visible(&[0, 1, 3]);
        f.scan();
        assert_eq!(f.power(ENEMY, CENTER, 3, 0), 20);
        assert_eq!(f.power(OTHER, CENTER, 3, 0), 20);
        assert_eq!(f.power(f.observer, CENTER, 3, 0), 20);
        assert_eq!(
            local_unit_power(&f.rules, &f.game, OTHER, ENEMY, CENTER, 3, 0),
            0
        );
        assert!(
            opening_combat::assault_sightings(&f.game, f.observer)
                .all(|seen| seen.kind.as_str() != "apostle")
        );

        f.game.units.relocate(own, PlotId(2)).unwrap();
        opening_combat::end_activation(&f.rules, &mut f.game, f.observer);
        assert!(f.power(ENEMY, PlotId(3), 0, 0) > 0);
        f.game.units.relocate(hidden, PlotId(1)).unwrap();
        opening_combat::end_activation(&f.rules, &mut f.game, f.observer);
        assert_eq!(f.power(ENEMY, PlotId(3), 0, 0), 0);
    }

    #[test]
    fn base_cutoff_precedes_wounds_and_land_and_naval_formations() {
        let mut f = Fixture::new();
        let owner = f.game.players.get_mut(ENEMY).unwrap();
        owner.civilization = "zulu".into();
        owner.leader = "shaka".into();
        let archer = f.unit(ENEMY, "archer", 1, 30);
        let galley = f.unit(ENEMY, "galley", 2, 100);
        f.unit(ENEMY, "battering_ram", 3, 50);
        for (id, formation) in [(archer, 2), (galley, 3)] {
            f.game
                .systems
                .tactics
                .units
                .entry(id)
                .or_default()
                .formation = formation;
        }
        f.visible(&[1, 2, 3]);
        f.scan();
        assert_eq!(f.power(ENEMY, PlotId(1), 0, 25), 25 - 7 + 10 + 5);
        assert_eq!(f.power(ENEMY, PlotId(1), 0, 26), 0);
        assert_eq!(f.power(ENEMY, PlotId(2), 0, 30), 30 + 17);
        assert_eq!(f.power(ENEMY, PlotId(3), 0, 0), -5);
        assert_eq!(f.power(ENEMY, PlotId(3), 0, 1), 0);
    }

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
                    .is_some_and(|unit| unit.kind == "warrior")
            })
            .unwrap();
        let plot = sim.game.units.get(warrior).unwrap().plot;
        let power = |sim: &Simulator| {
            local_unit_power(&sim.rules, &sim.game, observer, observer, plot, 0, 0)
        };
        assert_eq!(power(&sim), 0);
        assert!(sim.game.systems.npc.opening_combat.is_none());

        while sim.game.active_player != observer {
            sim.execute(sim.game.active_player, Command::EndTurn)
                .unwrap();
        }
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
                    kind: "battering_ram".into(),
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
