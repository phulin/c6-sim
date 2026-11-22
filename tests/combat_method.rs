//! Public-rule profile: ranged-defense promotions exclude bombard damage.
//! Fighter strikes use ranged strength; bomber strikes use bombard strength.
//! See docs/tactics.md for public references; these are simulator regressions.
#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
use c6_sim::{
    air,
    content::stock_ruleset,
    engine::{AttackMode, AttackTarget, Command, Simulator},
    fortifications::{self, FortifiedSiteId},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics::{self, AttackMethod, CombatContext},
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game) {
    let mut rules = stock_ruleset();
    air::install_rules(&mut rules);
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..game.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
    for p in &mut game.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.hills = false;
        p.owner = None;
    }
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (rules, game)
}
fn unit(rules: &Ruleset, game: &mut Game, owner: u32, kind: &str, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(rules.units[kind].movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players
        .get_mut(PlayerId(owner))
        .unwrap()
        .units
        .push(id);
    id
}
fn city(game: &mut Game, owner: u32, plot: PlotId) -> CityId {
    let id = game.cities.insert(City {
        owner: PlayerId(owner),
        founder: PlayerId(owner),
        plot,
        hp: 200,
        population: 3,
        ..Default::default()
    });
    legacy_fortifications::perimeter(game, id);
    game.players
        .get_mut(PlayerId(owner))
        .unwrap()
        .cities
        .push(id);
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(id);
    tile.owner = Some(PlayerId(owner));
    id
}
#[test]
fn ranged_defense_depends_on_method_not_attacker_class() {
    let (rules, mut game) = fixture();
    let to = game.board.neighbors(PlotId(0))[0];
    // Deliberately retain a siege-class opponent throughout: the encounter
    // method, rather than that class, controls ranged-defense promotions.
    let enemy = unit(&rules, &mut game, 0, "catapult", PlotId(0));
    for (kind, promotion, bonus) in [
        ("warrior", "tortoise", 10),
        ("heavy_chariot", "barding", 7),
        ("galley", "reinforced_hull", 10),
    ] {
        let defender = unit(&rules, &mut game, 1, kind, to);
        game.units
            .get_mut(defender)
            .unwrap()
            .promotions
            .insert(promotion.into());
        for method in [
            AttackMethod::Melee,
            AttackMethod::Ranged,
            AttackMethod::Bombard,
            AttackMethod::CityRanged,
            AttackMethod::AirRanged,
            AttackMethod::AirBombard,
            AttackMethod::AirInterception,
            AttackMethod::AntiAir,
        ] {
            let context = CombatContext {
                opponent: Some(c6_sim::engine::AttackTarget::Unit(enemy)),
                attacking: false,
                method,
                from: PlotId(0),
                to,
            };
            let expected = if matches!(
                method,
                AttackMethod::Ranged | AttackMethod::CityRanged | AttackMethod::AirRanged
            ) {
                bonus
            } else {
                0
            };
            assert_eq!(
                tactics::combat_modifier(&rules, &game, defender, &context),
                expected,
                "{promotion}: {method:?}"
            );
            assert_eq!(
                tactics::combat_modifier(
                    &rules,
                    &game,
                    defender,
                    &CombatContext {
                        opponent: None,
                        attacking: true,
                        ..context
                    }
                ),
                0
            );
        }
    }
}
#[test]
fn city_attack_method_and_target_city_are_distinct() {
    let (rules, mut game) = fixture();
    let id = unit(&rules, &mut game, 0, "archer", PlotId(0));
    game.units
        .get_mut(id)
        .unwrap()
        .promotions
        .insert("emplacement".into());
    let context = CombatContext {
        opponent: Some(c6_sim::engine::AttackTarget::City(CityId(999))),
        attacking: false,
        method: AttackMethod::Ranged,
        from: PlotId(1),
        to: PlotId(0),
    };
    assert_eq!(tactics::combat_modifier(&rules, &game, id, &context), 0);
    assert_eq!(
        tactics::combat_modifier(
            &rules,
            &game,
            id,
            &CombatContext {
                opponent: None,
                method: AttackMethod::CityRanged,
                ..context
            }
        ),
        10
    );
    let enemy = unit(&rules, &mut game, 1, "archer", PlotId(1));
    game.units.get_mut(id).unwrap().promotions.clear();
    game.units
        .get_mut(id)
        .unwrap()
        .promotions
        .insert("battlecry".into());
    assert_eq!(
        tactics::combat_modifier(
            &rules,
            &game,
            id,
            &CombatContext {
                opponent: Some(c6_sim::engine::AttackTarget::Unit(enemy)),
                method: AttackMethod::Bombard,
                ..context
            }
        ),
        7,
        "Battlecry targets promotion class, not attack method"
    );
}
#[test]
fn normal_unit_orders_distinguish_ranged_bombard_and_naval_ranged() {
    for (attacker_kind, defender_kind, promotion, protects, naval) in [
        ("archer", "warrior", "tortoise", true, false),
        ("catapult", "warrior", "tortoise", false, false),
        ("warrior", "warrior", "tortoise", false, false),
        ("quadrireme", "galley", "reinforced_hull", true, true),
    ] {
        let (mut rules, mut game) = fixture();
        let to = game.board.neighbors(PlotId(0))[0];
        if naval {
            for plot in [PlotId(0), to] {
                game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
            }
        }
        let def = rules.units.get_mut(attacker_kind).unwrap();
        def.melee = 40;
        if def.ranged > 0 {
            def.ranged = 40;
        }
        if def.bombard > 0 {
            def.bombard = 40;
        }
        rules.units.get_mut(defender_kind).unwrap().melee = 40;
        let attacker = unit(&rules, &mut game, 0, attacker_kind, PlotId(0));
        let defender = unit(&rules, &mut game, 1, defender_kind, to);
        let mut plain = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let mut promoted = Simulator {
            rules: plain.rules.clone(),
            game: plain.game.clone(),
        };
        promoted
            .game
            .units
            .get_mut(defender)
            .unwrap()
            .promotions
            .insert(promotion.into());
        let before = plain.game.rng.clone();
        plain.decision();
        assert_eq!(before, plain.game.rng);
        let command = Command::Attack {
            mode: plain.rules.units[attacker_kind].attack_modes[0],
            attacker,
            target: AttackTarget::Unit(defender),
        };
        plain.execute(PlayerId(0), command.clone()).unwrap();
        promoted.execute(PlayerId(0), command).unwrap();
        let hp = |s: &Simulator| s.game.units.get(defender).unwrap().hp;
        if protects {
            assert!(hp(&promoted) > hp(&plain), "{attacker_kind}");
        } else {
            assert_eq!(hp(&promoted), hp(&plain), "{attacker_kind}");
        }
        assert_eq!(plain.game.rng, promoted.game.rng);
    }
}
#[test]
fn land_ranged_attacks_apply_the_naval_strength_penalty() {
    for (attacker_kind, defender_kind, target_terrain, embarked, damage) in [
        ("archer", "galley", Terrain::Coast, false, 13),
        ("archer", "warrior", Terrain::Grassland, false, 25),
        ("archer", "warrior", Terrain::Coast, true, 81),
        ("quadrireme", "galley", Terrain::Coast, false, 25),
    ] {
        let (mut rules, mut game) = fixture();
        let actor = PlayerId(0);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        game.board.get_mut(to).unwrap().terrain = target_terrain;
        if attacker_kind == "quadrireme" {
            game.board.get_mut(from).unwrap().terrain = Terrain::Coast;
        }
        game.rng.gameplay.state = 42;
        rules.units.get_mut(attacker_kind).unwrap().ranged = 40;
        rules.units.get_mut(defender_kind).unwrap().melee = 40;
        let attacker = unit(&rules, &mut game, 0, attacker_kind, from);
        let defender = unit(&rules, &mut game, 1, defender_kind, to);
        game.units.get_mut(defender).unwrap().embarked = embarked;
        let mut expected_rng = game.rng.clone();
        assert_eq!(expected_rng.gameplay.below(12), Some(1));
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let command = Command::Attack {
            mode: AttackMode::Ranged,
            attacker,
            target: AttackTarget::Unit(defender),
        };
        let observation =
            c6_sim::visibility::observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
        assert!(
            c6_sim::action_space::from_observation(&sim.rules, &observation).contains(&command)
        );
        sim.execute(actor, command.clone()).unwrap();
        assert_eq!(sim.game.units.get(defender).unwrap().hp, 100 - damage);
        assert_eq!(sim.game.rng, expected_rng);

        let after = sim.snapshot_json().unwrap();
        assert!(sim.execute(actor, command).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), after);
    }
}

#[test]
fn siege_bombard_strength_penalty_applies_to_land_units() {
    for (kind, terrain, damage) in [
        ("warrior", Terrain::Grassland, 23),
        ("galley", Terrain::Coast, 45),
    ] {
        let (mut rules, mut game) = fixture();
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        game.board.get_mut(to).unwrap().terrain = terrain;
        game.rng.gameplay.state = 42;
        rules.units.get_mut("catapult").unwrap().bombard = 55;
        rules.units.get_mut(kind).unwrap().melee = 40;
        let attacker = unit(&rules, &mut game, 0, "catapult", from);
        let defender = unit(&rules, &mut game, 1, kind, to);
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        sim.execute(
            PlayerId(0),
            Command::Attack {
                mode: AttackMode::Bombard,
                attacker,
                target: AttackTarget::Unit(defender),
            },
        )
        .unwrap();
        // Seed 42 rolls 25 with a strength difference of -2 on land and +15 at sea.
        assert_eq!(
            sim.game.units.get(defender).unwrap().hp,
            100 - damage,
            "{kind}"
        );
    }
}

#[test]
fn siege_bombard_uses_full_strength_against_city_and_encampment() {
    for encampment in [false, true] {
        let (mut rules, mut game) = fixture();
        let from = PlotId(0);
        let neighbors = game.board.neighbors(from);
        let to = neighbors[0];
        let city = city(&mut game, 1, if encampment { neighbors[1] } else { to });
        let center = game.cities.get(city).unwrap().districts[0];
        game.districts
            .get_mut(center)
            .unwrap()
            .buildings
            .remove("ancient_walls");
        game.systems.tactics.strongest_melee.insert(PlayerId(1), 50);
        let (target, site) = if encampment {
            let district = game.districts.insert(District {
                city,
                kind: "encampment".into(),
                plot: to,
                fortification: Some(Default::default()),
                ..Default::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(district);
            let tile = game.board.get_mut(to).unwrap();
            tile.owner = Some(PlayerId(1));
            tile.district = Some(district);
            (
                AttackTarget::District(district),
                FortifiedSiteId::District(district),
            )
        } else {
            (AttackTarget::City(city), FortifiedSiteId::City(city))
        };
        // The empire's melee baseline gives both sites 40 Combat Strength on defense.
        rules.units.get_mut("catapult").unwrap().bombard = 40;
        game.rng.gameplay.state = 42;
        let attacker = unit(&rules, &mut game, 0, "catapult", from);
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let before = fortifications::site(&sim.rules, &sim.game, site).unwrap();
        sim.execute(
            PlayerId(0),
            Command::Attack {
                mode: AttackMode::Bombard,
                attacker,
                target,
            },
        )
        .unwrap();
        let after = fortifications::site(&sim.rules, &sim.game, site).unwrap();
        assert_eq!(before.inner_hp - after.inner_hp, 25, "{site:?}");
    }
}

#[test]
fn siege_unit_defends_against_melee_at_full_strength() {
    let (mut rules, mut game) = fixture();
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    game.board.set_river(from, to, false);
    game.rng.gameplay.state = 42;
    rules.units.get_mut("catapult").unwrap().melee = 40;
    rules.units.get_mut("warrior").unwrap().melee = 40;
    let attacker = unit(&rules, &mut game, 0, "warrior", from);
    let defender = unit(&rules, &mut game, 1, "catapult", to);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(
        PlayerId(0),
        Command::Attack {
            mode: AttackMode::Melee,
            attacker,
            target: AttackTarget::Unit(defender),
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(defender).unwrap().hp, 100 - 25);
    assert_eq!(sim.game.units.get(attacker).unwrap().hp, 100 - 31);
}

#[test]
fn city_fire_applies_ranged_and_city_specific_defenses() {
    for (kind, promotion) in [("warrior", "tortoise"), ("archer", "emplacement")] {
        let (rules, mut game) = fixture();
        let to = game.board.neighbors(PlotId(0))[0];
        let city = city(&mut game, 0, PlotId(0));
        game.systems
            .tactics
            .strongest_ranged
            .insert(PlayerId(0), 40);
        let defender = unit(&rules, &mut game, 1, kind, to);
        let mut promoted = game.clone();
        promoted
            .units
            .get_mut(defender)
            .unwrap()
            .promotions
            .insert(promotion.into());
        let command = tactics::Command::CityRangedAttack {
            city,
            target: defender,
        };
        tactics::validate(&rules, &game, PlayerId(0), &command).unwrap();
        tactics::apply(&rules, &mut game, PlayerId(0), command.clone());
        tactics::apply(&rules, &mut promoted, PlayerId(0), command);
        assert!(promoted.units.get(defender).unwrap().hp > game.units.get(defender).unwrap().hp);
        assert_eq!(game.rng, promoted.rng);
    }
}
#[test]
fn air_orders_use_fighter_ranged_and_bomber_bombard_methods() {
    for (kind, protects) in [("fighter", true), ("bomber", false)] {
        let (mut rules, mut game) = fixture();
        let to = game.board.neighbors(PlotId(0))[0];
        city(&mut game, 0, PlotId(0));
        let def = rules.units.get_mut(kind).unwrap();
        if def.ranged > 0 {
            def.ranged = 40;
        }
        if def.bombard > 0 {
            def.bombard = 40;
        }
        rules.units.get_mut("warrior").unwrap().melee = 40;
        let aircraft = unit(&rules, &mut game, 0, kind, PlotId(0));
        let defender = unit(&rules, &mut game, 1, "warrior", to);
        air::reconcile(&rules, &mut game);
        let mut promoted = game.clone();
        promoted
            .units
            .get_mut(defender)
            .unwrap()
            .promotions
            .insert("tortoise".into());
        let command = air::Command::Strike {
            unit: aircraft,
            target: air::Target::Unit(defender),
        };
        air::validate(&rules, &game, PlayerId(0), &command).unwrap();
        air::apply(&rules, &mut game, PlayerId(0), command.clone());
        air::apply(&rules, &mut promoted, PlayerId(0), command);
        let hp = |g: &Game| g.units.get(defender).unwrap().hp;
        if protects {
            assert!(hp(&promoted) > hp(&game), "{kind}");
        } else {
            assert_eq!(hp(&promoted), hp(&game), "{kind}");
        }
        assert_eq!(game.rng, promoted.rng);
    }
}

#[test]
fn emergency_unit_strength_does_not_apply_to_city_encounters() {
    use c6_sim::congress::{ArmedKind, ArmedResult, Competition, EmergencyKind};
    let (rules, mut game) = fixture();
    let to = game.board.neighbors(PlotId(0))[0];
    let attacker = unit(&rules, &mut game, 0, "warrior", PlotId(0));
    let defender = unit(&rules, &mut game, 1, "warrior", to);
    let target_city = city(&mut game, 1, to);
    game.systems.congress.competitions.push(Competition {
        kind: EmergencyKind::Military {
            victim: PlayerId(0),
            aggressor: PlayerId(1),
            city: target_city,
        },
        invited: vec![PlayerId(0)],
        responses: [(PlayerId(0), true)].into(),
        scores: Default::default(),
        deadline: 30,
        started: true,
        resolved: false,
        ballots: Default::default(),
        opens: 0,
        announced: true,
        last_scored_turn: 0,
        away_turns: 0,
        previous_open_borders: Default::default(),
    });
    let context = CombatContext {
        opponent: Some(c6_sim::engine::AttackTarget::Unit(defender)),
        attacking: true,
        method: AttackMethod::Melee,
        from: PlotId(0),
        to,
    };
    assert_eq!(
        tactics::combat_modifier(&rules, &game, attacker, &context),
        2
    );
    let against_city = CombatContext {
        opponent: Some(c6_sim::engine::AttackTarget::City(target_city)),
        ..context
    };
    assert_eq!(
        tactics::combat_modifier(&rules, &game, attacker, &against_city),
        0
    );
    game.systems.congress.competitions.clear();
    game.systems.congress.emergency_results.push(ArmedResult {
        kind: ArmedKind::Nuclear,
        target: PlayerId(0),
        city: target_city,
        restored_owner: PlayerId(1),
        members: [PlayerId(1)].into(),
        contributors: [PlayerId(1)].into(),
        members_won: true,
    });
    assert_eq!(
        tactics::combat_modifier(&rules, &game, attacker, &context),
        -3
    );
    assert_eq!(
        tactics::combat_modifier(&rules, &game, attacker, &against_city),
        0
    );
    game.systems.congress.emergency_results[0].kind = ArmedKind::Military;
    game.systems.congress.emergency_results[0].members_won = false;
    assert_eq!(
        c6_sim::congress::emergency_city_strike_bonus(&game, PlayerId(0), PlayerId(1)),
        2
    );
}
