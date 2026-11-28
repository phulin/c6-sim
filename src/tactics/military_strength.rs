//! Cached stock Land Military Strength.

use super::{combat::stock_raw_combat_strengths_with_melee, formation};
use crate::{
    ids::PlayerId,
    model::{Era, Game, OwnerRosterUnit, PlayerKind, UnitFormation},
    query::unit_base_melee_defense_for_state,
    rules::{Domain, Ruleset},
};

/// The cached strength from the owner's last activation, or zero before the first sample.
pub fn stock_land_military_strength(game: &Game, owner: PlayerId) -> Option<i32> {
    game.players.get(owner)?;
    Some(
        game.systems
            .tactics
            .land_military_strength
            .get(&owner)
            .copied()
            .unwrap_or(0),
    )
}

pub(crate) fn sample_stock_land_military_strength(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    pre_check_era: Era,
) {
    if !game
        .players
        .get(owner)
        .is_some_and(|player| player.alive && player.kind != PlayerKind::Barbarian)
    {
        return;
    }

    let total_q8: i64 = game
        .units
        .owner_roster(owner)
        .filter_map(|(id, unit)| {
            let definition = rules.units.get_kind(unit.kind())?;
            if definition.domain != Domain::Land {
                return None;
            }
            let (hp, size, embarked_era) = match unit {
                OwnerRosterUnit::Placed(unit, held) => (
                    unit.hp,
                    held.and_then(|facts| facts.formation)
                        .map_or_else(|| formation(game, id), UnitFormation::size),
                    unit.embarked.then_some(pre_check_era),
                ),
                OwnerRosterUnit::Unplaced(unit, _) => (unit.hp(), unit.formation.size(), None),
            };
            let melee = unit_base_melee_defense_for_state(
                game,
                unit.kind(),
                owner,
                definition,
                embarked_era,
            );
            let strength =
                stock_raw_combat_strengths_with_melee(rules, game, owner, size, definition, melee);
            Some(i64::from(strength.melee.max(strength.ranged)) * i64::from(hp) * 256 / 100)
        })
        .sum();

    // Each unit contributes truncated Q8. Round down only after summing the roster.
    let strength = (total_q8 >> 8).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let history = &mut game.systems.tactics.land_military_strength;
    if strength == 0 {
        history.remove(&owner);
    } else {
        history.insert(owner, strength);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::{Command, Simulator, transfer_unit},
        ids::{PlotId, UnitId},
        lifecycle,
        model::{Production, Terrain, Unit, UnitUpgradeProgress, UnplacedUnit, VictoryConditions},
        setup::{GameConfig, new_game},
        tactics::{set_formation, stock_raw_combat_strengths},
    };
    use std::sync::Arc;

    const FIRST: PlayerId = PlayerId(0);
    const SECOND: PlayerId = PlayerId(1);

    fn fixture(rules: &Ruleset) -> Game {
        let mut game = new_game(
            rules,
            GameConfig {
                width: 24,
                height: 16,
                seed: 42,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                victory_conditions: VictoryConditions::from_enabled([]),
                ..Default::default()
            },
        )
        .unwrap();
        for (_, player) in game.players.iter_mut() {
            if player.kind == PlayerKind::Major {
                player.research.selected = Some("pottery".into());
                player.civic_research.selected = Some("code_of_laws".into());
            }
        }
        game
    }

    fn warrior(game: &Game, owner: PlayerId) -> UnitId {
        game.units
            .owner_roster(owner)
            .find_map(|(id, entry)| (entry.kind().as_str() == "warrior").then_some(id))
            .unwrap()
    }

    fn end_turn(sim: &mut Simulator) {
        sim.execute(sim.game.active_player, Command::EndTurn)
            .unwrap();
    }

    fn advance_to(sim: &mut Simulator, owner: PlayerId) {
        for _ in 0..sim.game.players.len() {
            end_turn(sim);
            if sim.game.active_player == owner {
                return;
            }
        }
        panic!("player {owner:?} did not activate");
    }

    #[test]
    fn real_activation_samples_before_production_and_keeps_its_value_until_reactivation() {
        let rules = Arc::new(Ruleset::stock());
        let mut sim = Simulator::new(Arc::clone(&rules), fixture(&rules)).unwrap();
        assert_eq!(sim.game.active_player, FIRST);
        assert_eq!(stock_land_military_strength(&sim.game, FIRST), Some(20));
        assert_eq!(stock_land_military_strength(&sim.game, SECOND), Some(0));
        assert_eq!(stock_land_military_strength(&sim.game, PlayerId(99)), None);
        end_turn(&mut sim);
        assert_eq!(sim.game.active_player, SECOND);
        assert_eq!(stock_land_military_strength(&sim.game, SECOND), Some(20));

        let settler = sim
            .game
            .units
            .owner_roster(SECOND)
            .find_map(|(id, unit)| (unit.kind().as_str() == "settler").then_some(id))
            .unwrap();
        sim.execute(
            SECOND,
            Command::FoundCity {
                settler,
                name: "Test City".into(),
            },
        )
        .unwrap();
        let city = sim.game.players.get(SECOND).unwrap().capital.unwrap();
        let production = Production::Unit("warrior".into());
        sim.execute(
            SECOND,
            Command::SetProduction {
                city,
                production: production.clone(),
            },
        )
        .unwrap();
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .production_bank
            .credit(Some(&production), 4_000)
            .unwrap();

        let original = warrior(&sim.game, SECOND);
        let unit = sim.game.units.get_mut(original).unwrap();
        unit.hp = 55;
        unit.recovery_eligible = Some(false);
        assert_eq!(stock_land_military_strength(&sim.game, SECOND), Some(20));
        advance_to(&mut sim, SECOND);
        assert_eq!(
            sim.game
                .units
                .owner_roster(SECOND)
                .filter(|(_, unit)| unit.kind().as_str() == "warrior")
                .count(),
            2
        );
        assert_eq!(stock_land_military_strength(&sim.game, SECOND), Some(11));

        let unit = sim.game.units.get_mut(original).unwrap();
        unit.hp = 75;
        unit.recovery_eligible = Some(false);
        transfer_unit(&rules, &mut sim.game, original, FIRST).unwrap();
        assert_eq!(stock_land_military_strength(&sim.game, SECOND), Some(11));
        assert_eq!(stock_land_military_strength(&sim.game, FIRST), Some(20));
        sim.execute(
            SECOND,
            Command::SetProduction {
                city,
                production: Production::Building("monument".into()),
            },
        )
        .unwrap();
        advance_to(&mut sim, FIRST);
        assert_eq!(stock_land_military_strength(&sim.game, FIRST), Some(35));
        assert_eq!(stock_land_military_strength(&sim.game, SECOND), Some(11));
    }

    #[test]
    fn roster_uses_raw_channels_formation_and_hp_with_per_unit_q8_truncation() {
        let mut rules = Ruleset::stock();
        let siege = rules.units.get_mut("catapult").unwrap();
        siege.melee = 0;
        assert!(siege.bombard > 0);

        let mut game = fixture(&rules);
        game.units = Default::default();
        for (_, owner) in game.players.iter_mut() {
            owner.units.clear();
        }
        let actor = FIRST;
        let mut insert = |key: &str, hp| {
            lifecycle::insert_unit(
                &mut game,
                Unit {
                    owner: actor,
                    kind: key.into(),
                    plot: PlotId(0),
                    hp,
                    ..Default::default()
                },
            )
        };
        insert("archer", 10);
        insert("archer", 10);
        for _ in 0..10 {
            insert("scout", 1);
        }
        insert("catapult", 100);
        insert("galley", 100);
        insert("fighter", 100);
        let held = insert("warrior", 100);
        set_formation(&rules, &mut game, held, 3);
        lifecycle::remove_unit_with_delayed_owner_slot(&rules, &mut game, held);
        assert!(!game.systems.tactics.units.contains_key(&held));

        let archer = &rules.units["archer"];
        let unplaced = game.units.insert_unplaced(UnplacedUnit {
            owner: actor,
            kind: "archer".into(),
            formation: UnitFormation::CorpsOrFleet,
            upgrade: Some(UnitUpgradeProgress::from_unit(
                &Unit {
                    hp: 60,
                    ..Unit::default()
                },
                0,
                "archer",
                archer,
            )),
            ..UnplacedUnit::default()
        });
        game.units.remove_unplaced(unplaced, true).unwrap();
        game.units.insert_unplaced(UnplacedUnit {
            owner: actor,
            kind: "warrior".into(),
            ..UnplacedUnit::default()
        });
        game.units.insert(Unit {
            owner: actor,
            kind: "warrior".into(),
            plot: PlotId(u32::MAX),
            hp: 100,
            ..Unit::default()
        });

        sample_stock_land_military_strength(&rules, &mut game, actor, Era::Ancient);
        // Archers supply 5 points together; Scouts supply 250/256 in total.
        // The held Warrior Army provides 37, the held Archer Corps 21,
        // and the live unplaced and off-map Warriors 20 each.
        assert_eq!(stock_land_military_strength(&game, actor), Some(103));
    }

    #[test]
    fn embarkation_samples_era_before_the_owner_check() {
        let rules = Arc::new(Ruleset::stock());
        let mut sim = Simulator::new(Arc::clone(&rules), fixture(&rules)).unwrap();
        let id = warrior(&sim.game, SECOND);
        let unit = sim.game.units.get_mut(id).unwrap();
        unit.embarked = true;
        sim.game.board.get_mut(unit.plot).unwrap().terrain = Terrain::Coast;
        sim.game
            .players
            .get_mut(SECOND)
            .unwrap()
            .technologies
            .insert("shipbuilding".into());

        end_turn(&mut sim);
        assert_eq!(sim.game.active_player, SECOND);
        assert_eq!(sim.game.players.get(SECOND).unwrap().era, Era::Classical);
        let unit = sim.game.units.get(id).unwrap();
        let definition = rules.units.get_kind(&unit.kind).unwrap();
        assert_eq!(
            stock_raw_combat_strengths(&rules, &sim.game, id, unit, definition).melee,
            15
        );
        assert_eq!(stock_land_military_strength(&sim.game, SECOND), Some(10));
    }

    #[test]
    fn snapshot_round_trips_cached_strength_and_legacy_defaults_to_zero_until_activation() {
        let rules = Arc::new(Ruleset::stock());
        let sim = Simulator::new(Arc::clone(&rules), fixture(&rules)).unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
        assert_eq!(
            stock_land_military_strength(&restored.game, FIRST),
            Some(20)
        );

        let mut legacy: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        let field = legacy["game"]["systems"]["tactics"]
            .as_object_mut()
            .unwrap()
            .remove("land_military_strength");
        assert!(field.is_some());
        let mut restored =
            Simulator::from_snapshot_json(rules, &serde_json::to_string(&legacy).unwrap()).unwrap();
        assert_eq!(stock_land_military_strength(&restored.game, FIRST), Some(0));
        end_turn(&mut restored);
        assert_eq!(stock_land_military_strength(&restored.game, FIRST), Some(0));
        assert_eq!(
            stock_land_military_strength(&restored.game, SECOND),
            Some(20)
        );
    }

    #[test]
    fn modified_unit_definitions_still_sample_land_military_strength() {
        let mut rules = Ruleset::stock();
        rules.units.get_mut("warrior").unwrap().melee = 30;
        let rules = Arc::new(rules);
        let mut sim = Simulator::new(Arc::clone(&rules), fixture(&rules)).unwrap();
        end_turn(&mut sim);
        assert_eq!(stock_land_military_strength(&sim.game, SECOND), Some(30));
    }
}
