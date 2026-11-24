//! Command-level checks for embarkation and combat.
#[path = "support/owner_activation.rs"]
mod owner_activation;
#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    MovementPoints, Simulator, air,
    diplomacy::{Alliance, AllianceKind},
    engine::{AttackMode, AttackTarget, Command},
    ids::{PlayerId, PlotId, UnitId},
    model::{Diplomacy, Era, PlayerKind, Production, Terrain, UnitActivity},
    query,
    rules::{FormationClass, Ruleset},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{self, combat_damage},
};
use std::sync::Arc;
use support::{activate, attack, fixture, unit, walls};

const ACTOR: PlayerId = PlayerId(0);
const DEFENDER: PlayerId = PlayerId(1);
const CITY: PlotId = PlotId(0);

fn coast(sim: &mut Simulator, plot: PlotId) {
    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
}

fn embarked(sim: &mut Simulator, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    coast(sim, plot);
    let id = unit(sim, owner.0, kind, plot);
    sim.game.units.get_mut(id).unwrap().embarked = true;
    id
}

fn advertised(sim: &Simulator, command: &Command) -> bool {
    sim.player_view().unwrap().allows(command).unwrap()
}

fn grant_technology(sim: &mut Simulator, owner: PlayerId, technology: &str) {
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert(technology.into());
}

#[test]
fn giant_death_robot_uses_standard_embarkation_and_retains_its_movement_allowance() {
    let (mut sim, _, _, _, _) = fixture();
    let [land, coast_tile, ocean, shore] = [43, 44, 45, 46].map(PlotId);
    coast(&mut sim, coast_tile);
    sim.game.board.get_mut(ocean).unwrap().terrain = Terrain::Ocean;
    let robot = unit(&mut sim, ACTOR.0, "giant_death_robot", land);
    let order = |to| Command::MoveUnit { unit: robot, to };
    activate(&mut sim, ACTOR);
    assert!(!advertised(&sim, &order(coast_tile)));
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(robot, coast_tile),
        None
    );
    assert!(sim.execute(ACTOR, order(coast_tile)).is_err());

    grant_technology(&mut sim, ACTOR, "shipbuilding");
    assert!(advertised(&sim, &order(coast_tile)));
    let remaining = sim
        .player_view()
        .unwrap()
        .move_unit_remaining(robot, coast_tile)
        .unwrap();
    sim.execute(ACTOR, order(coast_tile)).unwrap();
    assert!(sim.game.units.get(robot).unwrap().embarked);
    assert_eq!(sim.game.units.get(robot).unwrap().movement, remaining);
    assert_eq!(
        query::unit_stats(&sim.rules, &sim.game, robot)
            .unwrap()
            .movement,
        MovementPoints::from_whole(5)
    );
    assert!(!advertised(&sim, &order(ocean)));
    assert!(sim.execute(ACTOR, order(ocean)).is_err());

    grant_technology(&mut sim, ACTOR, "cartography");
    assert!(advertised(&sim, &order(ocean)));
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(robot, ocean),
        Some(vec![ocean])
    );
    sim.execute(ACTOR, order(ocean)).unwrap();
    assert!(sim.game.units.get(robot).unwrap().embarked);

    assert!(!advertised(&sim, &order(shore)));
    assert!(sim.validate(ACTOR, &order(shore)).is_err());
    owner_activation::next_activation(&mut sim, ACTOR);
    assert!(advertised(&sim, &order(shore)));
    sim.execute(ACTOR, order(shore)).unwrap();
    let robot = sim.game.units.get(robot).unwrap();
    assert_eq!(robot.plot, shore);
    assert!(!robot.embarked);
}

#[test]
fn compatible_snapshots_repair_legacy_robot_embarkation_and_current_sightings() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let other = sim
        .game
        .players
        .iter()
        .find(|(id, _)| *id != actor)
        .unwrap()
        .0;
    let spotter = sim.game.players.get(actor).unwrap().units[0];
    let origin = sim.game.units.get(spotter).unwrap().plot;
    let water = sim
        .game
        .board
        .neighbors(origin)
        .into_iter()
        .find(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.feature.is_none()
                && tile.wonder.is_none()
                && !sim
                    .game
                    .board
                    .cliff_edges
                    .iter()
                    .any(|&(a, b)| a == plot || b == plot)
                && !sim.game.units.iter().any(|(_, unit)| unit.plot == plot)
        })
        .unwrap();
    coast(&mut sim, water);
    let robot = unit(&mut sim, other.0, "giant_death_robot", water);
    activate(&mut sim, actor);
    let current = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .entity_knowledge()
            .unwrap()
            .units
            .current(robot)
            .unwrap()
            .embarked
    };
    assert!(!current(&sim));
    let restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert!(restored.game.units.get(robot).unwrap().embarked);
    assert!(current(&restored));
    assert_eq!(restored.game.rng, sim.game.rng);
}

#[test]
fn giant_death_robot_jump_updates_embarkation_on_landing() {
    let (mut sim, _, _, _, _) = fixture();
    let [land, mountain, water] = [43, 44, 45].map(PlotId);
    sim.game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
    coast(&mut sim, water);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .known_plots
        .get_mut(&water)
        .unwrap()
        .terrain = Terrain::Coast;
    let unit = unit(&mut sim, ACTOR.0, "giant_death_robot", land);
    let jump = |to| Command::System(SystemCommand::Tactics(tactics::Command::Jump { unit, to }));
    grant_technology(&mut sim, ACTOR, "cybernetics");
    activate(&mut sim, ACTOR);
    assert!(!advertised(&sim, &jump(water)));
    assert!(sim.execute(ACTOR, jump(water)).is_err());

    grant_technology(&mut sim, ACTOR, "shipbuilding");
    assert!(advertised(&sim, &jump(water)));
    sim.execute(ACTOR, jump(water)).unwrap();
    assert!(sim.game.units.get(unit).unwrap().embarked);

    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ONE;
    assert!(advertised(&sim, &jump(land)));
    sim.execute(ACTOR, jump(land)).unwrap();
    let unit = sim.game.units.get(unit).unwrap();
    assert_eq!(unit.plot, land);
    assert!(!unit.embarked);
}

#[test]
fn embarked_giant_death_robot_can_fire_at_water_targets_but_cannot_melee_them() {
    for kind in ["galley", "warrior"] {
        let (mut sim, _, _, _, _) = fixture();
        let [land, water, target] = [43, 44, 45].map(PlotId);
        coast(&mut sim, water);
        coast(&mut sim, target);
        let robot = unit(&mut sim, ACTOR.0, "giant_death_robot", land);
        grant_technology(&mut sim, ACTOR, "shipbuilding");
        activate(&mut sim, ACTOR);
        sim.execute(
            ACTOR,
            Command::MoveUnit {
                unit: robot,
                to: water,
            },
        )
        .unwrap();
        assert!(sim.game.units.get(robot).unwrap().embarked);

        let defender = unit(&mut sim, DEFENDER.0, kind, target);
        sim.game.units.get_mut(defender).unwrap().embarked = kind == "warrior";
        activate(&mut sim, ACTOR);
        let target = AttackTarget::Unit(defender);
        let melee = attack(robot, target, AttackMode::Melee);
        assert!(!advertised(&sim, &melee));
        assert!(sim.execute(ACTOR, melee).is_err());

        let shot = attack(robot, target, AttackMode::Ranged);
        assert!(advertised(&sim, &shot));
        sim.execute(ACTOR, shot).unwrap();
        assert!(!sim.game.units.contains(defender));
        let robot = sim.game.units.get(robot).unwrap();
        assert_eq!(robot.plot, water);
        assert!(robot.embarked);
    }
}

#[test]
fn embarked_giant_death_robot_melees_ashore_without_amphibious_penalty() {
    let (mut sim, _, _, _, _) = fixture();
    let [water, target] = [44, 45].map(PlotId);
    let robot = embarked(&mut sim, ACTOR, "giant_death_robot", water);
    let defender = unit(&mut sim, DEFENDER.0, "modern_armor", target);
    activate(&mut sim, ACTOR);
    let mut rng = sim.game.rng.clone();
    let attack_roll = 24 + rng.gameplay.below(12).unwrap();
    let retaliation_roll = 24 + rng.gameplay.below(12).unwrap();
    let order = attack(robot, AttackTarget::Unit(defender), AttackMode::Melee);
    assert!(advertised(&sim, &order));
    sim.execute(ACTOR, order).unwrap();
    let difference = 130 - sim.rules.units["modern_armor"].melee;
    let remaining = 100 - combat_damage(difference, attack_roll);
    assert_eq!(
        sim.game.units.get(defender).map(|unit| unit.hp),
        (remaining > 0).then_some(remaining)
    );
    assert_eq!(
        sim.game.units.get(robot).unwrap().hp,
        100 - combat_damage(-difference, retaliation_roll)
    );
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn embarked_giant_death_robot_can_melee_coastal_fortifications() {
    for city_center in [false, true] {
        let (mut sim, _, city, district, _) = fixture();
        let (plot, target) = if city_center {
            (
                sim.game.cities.get(city).unwrap().plot,
                AttackTarget::City(city),
            )
        } else {
            (
                sim.game.districts.get(district).unwrap().plot,
                AttackTarget::District(district),
            )
        };
        let water = sim
            .game
            .board
            .neighbors(plot)
            .into_iter()
            .find(|&neighbor| sim.game.board.get(neighbor).unwrap().district.is_none())
            .unwrap();
        let robot = embarked(&mut sim, ACTOR, "giant_death_robot", water);
        activate(&mut sim, ACTOR);
        let order = attack(robot, target, AttackMode::Melee);
        assert!(advertised(&sim, &order));
        sim.execute(ACTOR, order).unwrap();
    }
}

#[test]
fn naval_melee_uses_the_owners_research_era_and_embarked_defenders_do_not_retaliate() {
    let (mut sim, _, _, _, _) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    let mut transport = rules.units["warrior"].clone();
    transport.melee = 0;
    transport.attack_modes.clear();
    rules.units.insert("zero_melee_transport".into(), transport);
    let origin = PlotId(4);
    let target = sim.game.board.neighbors(origin)[0];
    coast(&mut sim, origin);
    let galley = unit(&mut sim, ACTOR.0, "galley", origin);
    let defender = embarked(&mut sim, DEFENDER, "warrior", target);
    let order = attack(galley, AttackTarget::Unit(defender), AttackMode::Melee);
    sim.game.world.era = Era::Future;
    activate(&mut sim, ACTOR);
    assert!(advertised(&sim, &order));

    let mut expected_rng = sim.game.rng.clone();
    let roll = 24 + expected_rng.gameplay.below(12).unwrap();
    for (era, base) in [
        (Era::Ancient, 10),
        (Era::Classical, 15),
        (Era::Medieval, 15),
        (Era::Renaissance, 30),
        (Era::Industrial, 35),
        (Era::Modern, 50),
        (Era::Atomic, 55),
        (Era::Information, 55),
        (Era::Future, 55),
    ] {
        for kind in ["warrior", "infantry", "zero_melee_transport"] {
            let mut trial = Simulator {
                rules: sim.rules.clone(),
                game: sim.game.clone(),
            };
            trial.game.players.get_mut(DEFENDER).unwrap().era = era;
            trial.game.units.get_mut(defender).unwrap().kind = kind.into();
            trial.execute(ACTOR, order.clone()).unwrap();
            assert_eq!(
                trial.game.units.get(defender).unwrap().hp,
                100 - combat_damage(30 - base, roll),
                "{kind} in {era:?}"
            );
            assert_eq!(trial.game.units.get(galley).unwrap().hp, 100);
            assert_eq!(trial.game.rng, expected_rng);
        }
    }
}

#[test]
fn naval_melee_uses_fixed_damage_when_the_embarked_defender_has_no_physical_base() {
    let (mut sim, _, _, _, _) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    let mut transport = rules.units["warrior"].clone();
    transport.melee = 0;
    transport.attack_modes.clear();
    transport.formation_class = Some(FormationClass::Civilian);
    rules.units.insert("zero_melee_transport".into(), transport);
    let origin = PlotId(4);
    let target = sim.game.board.neighbors(origin)[0];
    coast(&mut sim, origin);
    let galley = unit(&mut sim, ACTOR.0, "galley", origin);
    let defender = embarked(&mut sim, DEFENDER, "zero_melee_transport", target);
    activate(&mut sim, ACTOR);
    let rng = sim.game.rng.clone();
    let order = attack(galley, AttackTarget::Unit(defender), AttackMode::Melee);
    assert!(advertised(&sim, &order));

    sim.execute(ACTOR, order).unwrap();

    assert_eq!(sim.game.units.get(defender).unwrap().hp, 35);
    assert_eq!(sim.game.units.get(galley).unwrap().hp, 100);
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn embarked_giant_death_robot_keeps_its_base_and_retaliates_with_the_second_roll() {
    let (mut sim, _, _, _, _) = fixture();
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("galley")
        .unwrap()
        .melee = 120;
    let origin = PlotId(4);
    let target = sim.game.board.neighbors(origin)[0];
    coast(&mut sim, origin);
    let galley = unit(&mut sim, ACTOR.0, "galley", origin);
    coast(&mut sim, target);
    let shore = sim
        .game
        .board
        .neighbors(target)
        .into_iter()
        .find(|&plot| plot != origin && plot != CITY)
        .unwrap();
    let defender = unit(&mut sim, DEFENDER.0, "giant_death_robot", shore);
    grant_technology(&mut sim, DEFENDER, "shipbuilding");
    activate(&mut sim, DEFENDER);
    let move_to_water = Command::MoveUnit {
        unit: defender,
        to: target,
    };
    assert!(advertised(&sim, &move_to_water));
    sim.execute(DEFENDER, move_to_water).unwrap();
    assert!(sim.game.units.get(defender).unwrap().embarked);
    sim.game.players.get_mut(DEFENDER).unwrap().era = Era::Future;
    sim.game.units.get_mut(defender).unwrap().hp = 90;
    sim.game.rng.gameplay.state = 4640;
    activate(&mut sim, ACTOR);
    let mut rng = sim.game.rng.clone();
    let outgoing_roll = 24 + rng.gameplay.below(12).unwrap();
    let retaliation_roll = 24 + rng.gameplay.below(12).unwrap();
    assert_ne!(outgoing_roll, retaliation_roll);
    let order = attack(galley, AttackTarget::Unit(defender), AttackMode::Melee);

    sim.execute(ACTOR, order).unwrap();

    let defense = 130 - 1;
    assert_eq!(
        sim.game.units.get(defender).unwrap().hp,
        90 - combat_damage(120 - defense, outgoing_roll)
    );
    assert_eq!(
        sim.game.units.get(galley).unwrap().hp,
        100 - combat_damage(defense - 120, retaliation_roll)
    );
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn mana_adds_embarked_movement_and_ranged_defense_keeps_formation_wounds_and_tortoise() {
    let (mut sim, _, _, _, _) = fixture();
    let origin = PlotId(4);
    let target = sim.game.board.neighbors(origin)[0];
    let archer = unit(&mut sim, ACTOR.0, "archer", origin);
    let defender = embarked(&mut sim, DEFENDER, "warrior", target);
    let player = sim.game.players.get_mut(DEFENDER).unwrap();
    player.civilization = "maori".into();
    player.leader = "kupe".into();
    player.era = Era::Classical;
    let warrior = sim.game.units.get_mut(defender).unwrap();
    warrior.hp = 80;
    warrior.promotions.insert("tortoise".into());
    sim.game
        .systems
        .tactics
        .units
        .entry(defender)
        .or_default()
        .formation = 3;
    activate(&mut sim, ACTOR);
    assert_eq!(
        query::unit_stats(&sim.rules, &sim.game, defender)
            .unwrap()
            .movement,
        MovementPoints::from_whole(4)
    );
    let mut rng = sim.game.rng.clone();
    let roll = 24 + rng.gameplay.below(12).unwrap();

    sim.execute(
        ACTOR,
        attack(archer, AttackTarget::Unit(defender), AttackMode::Ranged),
    )
    .unwrap();
    let defense = 15 + 17 - 2 + 10;
    assert_eq!(
        sim.game.units.get(defender).unwrap().hp,
        80 - combat_damage(25 - defense, roll)
    );
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn city_and_encampment_fire_share_embarked_defense() {
    let (mut sim, _, city, district, _) = fixture();
    walls(&mut sim.game, city, 1);
    let origin = sim.game.cities.get(city).unwrap().plot;
    let encampment = sim.game.districts.get(district).unwrap().plot;
    let target = sim
        .game
        .board
        .neighbors(origin)
        .into_iter()
        .find(|&plot| plot != encampment && sim.game.board.distance(encampment, plot) == Some(1))
        .unwrap();
    let defender = embarked(&mut sim, ACTOR, "infantry", target);
    sim.game.players.get_mut(ACTOR).unwrap().era = Era::Renaissance;
    sim.game
        .systems
        .tactics
        .strongest_ranged
        .insert(DEFENDER, 35);
    activate(&mut sim, DEFENDER);
    for command in [
        tactics::Command::CityRangedAttack {
            city,
            target: defender,
        },
        tactics::Command::DistrictRangedAttack {
            district,
            target: defender,
        },
    ] {
        let mut rng = sim.game.rng.clone();
        let roll = 24 + rng.gameplay.below(12).unwrap();
        let mut trial = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        trial
            .execute(DEFENDER, Command::System(SystemCommand::Tactics(command)))
            .unwrap();
        assert_eq!(
            trial.game.units.get(defender).unwrap().hp,
            100 - combat_damage(35 - 30, roll)
        );
        assert_eq!(trial.game.rng, rng);
    }
}

#[test]
fn a_fighter_strike_uses_embarked_defense_before_the_ranged_promotion() {
    let (mut sim, _, _, _, _) = fixture();
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("fighter")
        .unwrap()
        .ranged = 35;
    let fighter = unit(&mut sim, ACTOR.0, "fighter", CITY);
    let target = sim.game.board.neighbors(CITY)[0];
    let defender = embarked(&mut sim, DEFENDER, "warrior", target);
    let warrior = sim.game.units.get_mut(defender).unwrap();
    warrior.hp = 90;
    warrior.promotions.insert("tortoise".into());
    air::reconcile(&sim.rules, &mut sim.game);
    activate(&mut sim, ACTOR);
    let mut rng = sim.game.rng.clone();
    let roll = 24 + rng.gameplay.below(12).unwrap();
    sim.execute(
        ACTOR,
        Command::System(SystemCommand::Air(air::Command::Strike {
            unit: fighter,
            target: air::Target::Unit(defender),
        })),
    )
    .unwrap();
    assert_eq!(
        sim.game.units.get(defender).unwrap().hp,
        90 - combat_damage(35 - (10 - 1 + 10), roll)
    );
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn observers_and_validation_reject_embarked_ranged_fire_and_land_melee_into_water() {
    let (mut sim, _, _, _, _) = fixture();
    let shore = PlotId(4);
    let water = sim.game.board.neighbors(shore)[0];
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    let warrior = unit(&mut sim, ACTOR.0, "warrior", shore);
    let archer = embarked(&mut sim, ACTOR, "archer", water);
    let other_water = sim.game.board.neighbors(shore)[1];
    let transport = embarked(&mut sim, DEFENDER, "warrior", other_water);
    let ship = unit(&mut sim, DEFENDER.0, "galley", other_water);
    let enemy_shore = sim.game.board.neighbors(water)[2];
    let enemy = unit(&mut sim, DEFENDER.0, "warrior", enemy_shore);
    activate(&mut sim, ACTOR);
    let before = sim.snapshot_json().unwrap();
    for order in [
        attack(archer, AttackTarget::Unit(enemy), AttackMode::Ranged),
        attack(warrior, AttackTarget::Unit(transport), AttackMode::Melee),
        attack(warrior, AttackTarget::Unit(ship), AttackMode::Melee),
    ] {
        assert!(!advertised(&sim, &order));
        assert!(sim.validate(ACTOR, &order).is_err());
        assert!(sim.execute(ACTOR, order).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }
}

#[test]
fn shore_assault_uses_land_strength_and_amphibious_removes_its_penalty() {
    let (mut sim, _, _, _, _) = fixture();
    let water = PlotId(4);
    let shore = sim.game.board.neighbors(water)[0];
    let warrior = embarked(&mut sim, ACTOR, "warrior", water);
    let target = unit(&mut sim, DEFENDER.0, "archer", shore);
    sim.game.players.get_mut(ACTOR).unwrap().era = Era::Future;
    activate(&mut sim, ACTOR);
    let order = attack(warrior, AttackTarget::Unit(target), AttackMode::Melee);
    assert!(advertised(&sim, &order));
    let mut rng = sim.game.rng.clone();
    let attack_roll = 24 + rng.gameplay.below(12).unwrap();
    let retaliation_roll = 24 + rng.gameplay.below(12).unwrap();
    for (amphibious, strength) in [(false, 10), (true, 20)] {
        let mut trial = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        if amphibious {
            trial
                .game
                .units
                .get_mut(warrior)
                .unwrap()
                .promotions
                .insert("amphibious".into());
        }
        trial.execute(ACTOR, order.clone()).unwrap();
        assert_eq!(
            trial.game.units.get(target).unwrap().hp,
            100 - combat_damage(strength - 15, attack_roll)
        );
        assert_eq!(
            trial.game.units.get(warrior).unwrap().hp,
            100 - combat_damage(15 - strength, retaliation_roll)
        );
        assert_eq!(trial.game.rng, rng);
    }
}

#[test]
fn resting_embarked_units_recover_only_in_friendly_waters() {
    let (mut sim, city, _, _, _) = fixture();
    sim.game.turn = 2;
    for (_, player) in sim.game.players.iter_mut() {
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    sim.execute(
        ACTOR,
        Command::SetProduction {
            city,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    for defender_city in sim.game.players.get(DEFENDER).unwrap().cities.clone() {
        c6_sim::production::select(
            &sim.rules,
            &mut sim.game,
            defender_city,
            Production::Unit("scout".into()),
        )
        .unwrap();
    }
    let water = PlotId(4);
    let defender = embarked(&mut sim, DEFENDER, "warrior", water);
    sim.game.units.get_mut(defender).unwrap().hp = 60;
    activate(&mut sim, ACTOR);
    let free_cities = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    for (owner, war, allied, activity, expected) in [
        (None, false, false, UnitActivity::Idle, 60),
        (Some(ACTOR), true, false, UnitActivity::Idle, 60),
        (Some(ACTOR), false, false, UnitActivity::Idle, 60),
        (Some(ACTOR), false, true, UnitActivity::Idle, 75),
        (Some(DEFENDER), true, false, UnitActivity::Idle, 75),
        (Some(DEFENDER), true, false, UnitActivity::Active, 60),
    ] {
        let mut trial = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        trial.game.board.get_mut(water).unwrap().owner = owner;
        trial.game.diplomacy.relation_mut(ACTOR, DEFENDER).at_war = war;
        if allied {
            trial.game.systems.diplomacy.alliances.insert(
                Diplomacy::key(ACTOR, DEFENDER),
                Alliance {
                    a: ACTOR,
                    b: DEFENDER,
                    kind: AllianceKind::Research,
                    until: trial.game.turn + 10,
                    boost_elapsed: 0,
                    experience: 0,
                },
            );
        }
        trial.execute(ACTOR, Command::EndTurn).unwrap();
        assert_eq!(trial.game.active_player, DEFENDER);
        assert_eq!(trial.game.units.get(defender).unwrap().hp, 60);
        let unit = trial.game.units.get_mut(defender).unwrap();
        unit.activity = activity;
        unit.recovery_eligible = Some(activity == UnitActivity::Idle);
        trial.execute(DEFENDER, Command::EndTurn).unwrap();
        trial.execute(free_cities, Command::EndTurn).unwrap();
        assert_eq!(
            trial.game.units.get(defender).unwrap().hp,
            expected,
            "{owner:?} war={war} allied={allied} activity={activity:?}"
        );
    }
}
