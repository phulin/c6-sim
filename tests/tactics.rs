use c6_sim::model::ImprovementKind;
use c6_sim::research::membership::CivicId;
use c6_sim::tactics::PromotionId;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
use c6_sim::{
    content::stock_ruleset,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    tactics::{self, Command, PillageTarget},
};
fn fixture() -> (Ruleset, Game) {
    fixture_with_speed(GameSpeed::Standard)
}

fn fixture_with_speed(game_speed: GameSpeed) -> (Ruleset, Game) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            game_speed,
            ..Default::default()
        },
    )
    .unwrap();
    g.units = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut g.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        p.hills = false;
        p.owner = None;
        p.city = None;
        p.district = None;
        p.improvement = None;
    }
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (r, g)
}
fn unit(g: &mut Game, owner: u32, kind: UnitKind, plot: u32) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind,
        plot: PlotId(plot),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        charges: 3,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn act(r: &Ruleset, g: &mut Game, c: Command) {
    assert!(tactics::validate(r, g, PlayerId(0), &c).is_ok(), "{c:?}");
    tactics::apply(r, g, PlayerId(0), c);
}

fn repair(unit: UnitId, target: PillageTarget) -> c6_sim::Command {
    c6_sim::Command::System(c6_sim::systems::SystemCommand::Tactics(Command::Repair {
        unit,
        target,
    }))
}

#[test]
fn improvement_repair_checks_charges_territory_drought_and_coastal_flooding() {
    use c6_sim::{MovementPoints, engine::Simulator};

    let (mut rules, mut game) = fixture();
    rules
        .units
        .get_mut(UnitKind::Builder)
        .unwrap()
        .worker
        .repair = false;
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let city_state = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    let plot = PlotId(0);
    let worker = unit(&mut game, 0, UnitKind::Builder, plot.0);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let tactical = repair(worker, PillageTarget::Improvement);
    let alias = c6_sim::Command::RepairTile { builder: worker };
    let home = (Some(actor), 0);
    let neutral = (None, 0);
    let city_state_minor_envoys = (Some(city_state), 2);
    let city_state_suzerain = (Some(city_state), 3);
    let cases = [
        (
            UnitKind::Builder,
            1,
            1,
            home,
            ImprovementKind::Farm,
            false,
            false,
            true,
        ),
        (
            UnitKind::MilitaryEngineer,
            0,
            1,
            neutral,
            ImprovementKind::Farm,
            false,
            false,
            false,
        ),
        (
            UnitKind::Legion,
            1,
            0,
            neutral,
            ImprovementKind::Farm,
            false,
            false,
            false,
        ),
        (
            UnitKind::Legion,
            1,
            1,
            neutral,
            ImprovementKind::Farm,
            false,
            false,
            true,
        ),
        (
            UnitKind::Toa,
            1,
            1,
            (Some(rival), 0),
            ImprovementKind::Farm,
            false,
            false,
            false,
        ),
        (
            UnitKind::Toa,
            1,
            1,
            city_state_minor_envoys,
            ImprovementKind::Farm,
            false,
            false,
            false,
        ),
        (
            UnitKind::Toa,
            1,
            1,
            city_state_suzerain,
            ImprovementKind::Farm,
            true,
            false,
            true,
        ),
        (
            UnitKind::Builder,
            1,
            1,
            home,
            ImprovementKind::Farm,
            true,
            false,
            false,
        ),
        (
            UnitKind::Builder,
            1,
            1,
            neutral,
            ImprovementKind::Farm,
            true,
            false,
            false,
        ),
        (
            UnitKind::Builder,
            1,
            1,
            neutral,
            ImprovementKind::Mine,
            true,
            false,
            true,
        ),
        (
            UnitKind::Builder,
            1,
            1,
            city_state_suzerain,
            ImprovementKind::Farm,
            false,
            true,
            false,
        ),
        (
            UnitKind::Builder,
            1,
            1,
            home,
            ImprovementKind::Farm,
            false,
            true,
            false,
        ),
        (
            UnitKind::Nau,
            1,
            1,
            neutral,
            ImprovementKind::FishingBoats,
            false,
            false,
            true,
        ),
        (
            UnitKind::Builder,
            1,
            1,
            neutral,
            ImprovementKind::FishingBoats,
            false,
            false,
            true,
        ),
        (
            UnitKind::GreatProphet,
            1,
            1,
            neutral,
            ImprovementKind::Farm,
            false,
            false,
            false,
        ),
        (
            UnitKind::Missionary,
            1,
            1,
            neutral,
            ImprovementKind::Farm,
            false,
            false,
            false,
        ),
        (
            UnitKind::Archaeologist,
            1,
            1,
            neutral,
            ImprovementKind::Farm,
            false,
            false,
            false,
        ),
        (
            UnitKind::Naturalist,
            1,
            1,
            neutral,
            ImprovementKind::Farm,
            false,
            false,
            false,
        ),
        (
            UnitKind::Mountie,
            1,
            1,
            neutral,
            ImprovementKind::Farm,
            false,
            false,
            false,
        ),
    ];
    for case @ (kind, charges, quarters, (owner, envoys), improvement, drought, flooded, allowed) in
        cases
    {
        let game = &mut sim.game;
        game.players
            .get_mut(actor)
            .unwrap()
            .envoys
            .insert(city_state, envoys);
        let worker = game.units.get_mut(worker).unwrap();
        worker.kind = kind.into();
        worker.charges = charges;
        worker.movement = MovementPoints::from_quarters(quarters);
        worker.embarked = kind == UnitKind::Builder && improvement == ImprovementKind::FishingBoats;
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = if improvement == ImprovementKind::FishingBoats {
            Terrain::Coast
        } else {
            Terrain::Grassland
        };
        tile.owner = owner;
        tile.improvement = Some(Improvement {
            kind: improvement,
            pillaged: true,
        });
        let hazard = game.systems.environment.hazards.entry(plot).or_default();
        hazard.drought_until = if drought { game.turn + 1 } else { 0 };
        hazard.flooded = flooded;
        hazard.fallout_until = game.turn + 1;
        c6_sim::visibility::refresh_visibility(&sim.rules, game);

        let view = sim.player_view().unwrap();
        for command in [&tactical, &alias] {
            assert_eq!(sim.validate(actor, command).is_ok(), allowed, "{case:?}");
            assert_eq!(view.allows(command).unwrap(), allowed, "{case:?}");
        }
    }
}

#[test]
fn repair_road_and_improvement_are_independent_and_cost_no_charge() {
    use c6_sim::{MovementPoints, RouteTier, engine::Simulator};

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let plot = PlotId(0);
    let worker = unit(&mut game, 0, UnitKind::MilitaryEngineer, plot.0);
    game.units.get_mut(worker).unwrap().charges = 1;
    let tile = game.board.get_mut(plot).unwrap();
    tile.road = RouteTier::Railroad;
    tile.route_pillaged = true;
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: true,
    });
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let improvement = repair(worker, PillageTarget::Improvement);
    let road = repair(worker, PillageTarget::Route);
    let options = sim.player_view().unwrap().tactical_options(worker);
    for command in [&improvement, &road] {
        assert!(
            options
                .iter()
                .any(|family| family.choices.contains(command))
        );
    }

    sim.execute(actor, c6_sim::Command::RepairTile { builder: worker })
        .unwrap();
    let tile = sim.game.board.get_mut(plot).unwrap();
    assert!(!tile.improvement.as_ref().unwrap().pillaged);
    assert!(tile.route_is_pillaged());
    tile.improvement.as_mut().unwrap().pillaged = true;
    tile.owner = Some(PlayerId(1));
    sim.game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .flooded = true;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!sim.player_view().unwrap().allows(&road).unwrap());
    assert!(sim.validate(actor, &road).is_err());

    let unit = sim.game.units.get_mut(worker).unwrap();
    unit.movement = MovementPoints::from_quarters(1);
    unit.charges = 0;
    assert!(!sim.player_view().unwrap().allows(&road).unwrap());
    assert!(sim.validate(actor, &road).is_err());
    let unit = sim.game.units.get_mut(worker).unwrap();
    unit.charges = 1;
    unit.kind = UnitKind::GreatProphet;
    assert!(!sim.player_view().unwrap().allows(&road).unwrap());
    assert!(sim.validate(actor, &road).is_err());
    sim.game.units.get_mut(worker).unwrap().kind = UnitKind::MilitaryEngineer;

    assert!(sim.player_view().unwrap().allows(&road).unwrap());
    sim.execute(actor, road).unwrap();
    let tile = sim.game.board.get(plot).unwrap();
    assert_eq!(tile.operational_route(), RouteTier::Railroad);
    assert!(tile.improvement.as_ref().unwrap().pillaged);
    let unit = sim.game.units.get(worker).unwrap();
    assert_eq!(unit.movement, MovementPoints::ZERO);
    assert_eq!(unit.charges, 1);
}

#[test]
fn repair_finishes_linked_movement_even_when_the_improvement_setter_refuses() {
    use c6_sim::MovementPoints;

    let (rules, mut game) = fixture();
    let plot = PlotId(0);
    let worker = unit(&mut game, 0, UnitKind::MilitaryEngineer, plot.0);
    let escort = unit(&mut game, 0, UnitKind::Warrior, plot.0);
    act(
        &rules,
        &mut game,
        Command::LinkEscort {
            military: escort,
            civilian: worker,
        },
    );
    let tile = game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Mountain;
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::MountainTunnel,
        pillaged: true,
    });

    act(
        &rules,
        &mut game,
        Command::Repair {
            unit: worker,
            target: PillageTarget::Improvement,
        },
    );
    assert!(
        game.board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    for member in [worker, escort] {
        let unit = game.units.get(member).unwrap();
        assert_eq!(unit.movement, MovementPoints::ZERO);
        assert_eq!(unit.activity, UnitActivity::Idle);
        assert_eq!(unit.charges, 3);
    }
}

#[test]
fn pillage_rewards_cost_and_repair_preserve_rng() {
    let (r, mut g) = fixture();
    let u = unit(&mut g, 0, UnitKind::Warrior, 0);
    let tile = g.board.get_mut(PlotId(0)).unwrap();
    tile.owner = Some(PlayerId(1));
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
        pillaged: false,
    });
    let before = g.rng.clone();
    let gold = g.players.get(PlayerId(0)).unwrap().gold.cents();
    act(
        &r,
        &mut g,
        Command::Pillage {
            unit: u,
            target: PillageTarget::Improvement,
        },
    );
    assert!(
        g.board
            .get(PlotId(0))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(
        g.units.get(u).unwrap().movement,
        c6_sim::MovementPoints::from_whole(1)
    );
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().gold.cents(),
        gold + 5000
    );
    assert_eq!(g.rng, before);
    assert!(
        tactics::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Pillage {
                unit: u,
                target: PillageTarget::Improvement
            }
        )
        .is_err()
    );
    g.board.get_mut(PlotId(0)).unwrap().owner = Some(PlayerId(0));
    let b = unit(&mut g, 0, UnitKind::Builder, 0);
    act(
        &r,
        &mut g,
        Command::Repair {
            unit: b,
            target: PillageTarget::Improvement,
        },
    );
    assert!(
        !g.board
            .get(PlotId(0))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(g.units.get(b).unwrap().charges, 3);
    assert_eq!(g.rng, before);
}
#[test]
fn class_promotions_are_explicit_and_conditional() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, UnitKind::Warrior, 0);
    let b = unit(&mut g, 1, UnitKind::Warrior, 1);
    g.units.get_mut(a).unwrap().experience = 15;
    act(
        &r,
        &mut g,
        Command::Promote {
            unit: a,
            promotion: PromotionId::Tortoise,
        },
    );
    assert_eq!(
        tactics::combat_bonus(&r, &g, a, Some(b), false, tactics::AttackMethod::Ranged),
        10
    );
    assert_eq!(
        tactics::combat_bonus(&r, &g, a, Some(b), true, tactics::AttackMethod::Melee),
        0
    );
    g.units.get_mut(a).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    g.units.get_mut(a).unwrap().experience = 50;
    assert!(
        tactics::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Promote {
                unit: a,
                promotion: PromotionId::Volley
            }
        )
        .is_err()
    );
}

#[test]
fn stock_promotion_thresholds_are_fixed_and_authored_thresholds_scale() {
    use c6_sim::{Simulator, engine::Command as EngineCommand, systems::SystemCommand};

    let actor = PlayerId(0);
    for (speed, first, second) in [(GameSpeed::Quick, 15, 45), (GameSpeed::Marathon, 15, 45)] {
        let (mut rules, mut game) = fixture_with_speed(speed);
        let veteran = unit(&mut game, actor.0, UnitKind::Warrior, 0);
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };
        for (level, promotion, threshold) in [
            (1, PromotionId::Battlecry, first),
            (2, PromotionId::Commando, second),
        ] {
            let tactic = Command::Promote {
                unit: veteran,
                promotion,
            };
            let command = EngineCommand::System(SystemCommand::Tactics(tactic));
            for (xp, ready) in [(threshold - 1, false), (threshold, true)] {
                let unit = sim.game.units.get_mut(veteran).unwrap();
                unit.movement = c6_sim::MovementPoints::ONE;
                unit.experience = xp;

                let view = sim.player_view().unwrap();
                let offered = view
                    .promotion_options(veteran)
                    .any(|choice| choice == promotion);
                assert_eq!(offered, ready, "{speed:?} {promotion} at {xp} XP");
                assert_eq!(view.allows(&command).unwrap(), ready);
                assert_eq!(
                    tactics::experience_gain(
                        &sim.rules,
                        &sim.game,
                        veteran,
                        tactics::Experience::CityDefense,
                    ),
                    u32::from(!ready)
                );
                assert_eq!(sim.execute(actor, command.clone()).is_ok(), ready);
            }
            assert_eq!(tactics::promotion_level(&sim.game, veteran), level);
            assert_eq!(sim.game.units.get(veteran).unwrap().experience, threshold);
            if level == 1 {
                // A formation can inherit abilities without gaining an earned level.
                sim.game
                    .units
                    .get_mut(veteran)
                    .unwrap()
                    .promotions
                    .insert_id(PromotionId::Tortoise);
            }
        }
    }
}

#[test]
fn field_formation_admission_matches_checked_commands_and_action_masks() {
    use c6_sim::{Simulator, engine::Command as EngineCommand, systems::SystemCommand};

    let actor = PlayerId(0);
    for (kind, same_plot, allowed) in [
        (UnitKind::Warrior, true, false),
        (UnitKind::Warrior, false, true),
        (UnitKind::WarriorMonk, false, true),
        (UnitKind::Galley, false, true),
        (UnitKind::AircraftCarrier, false, false),
        (UnitKind::GiantDeathRobot, false, false),
        (UnitKind::AntiAirGun, false, false),
        (UnitKind::Fighter, false, false),
    ] {
        let (mut rules, mut game) = fixture();
        let first_plot = PlotId(0);
        let second_plot = if same_plot {
            first_plot
        } else {
            game.board.neighbors(first_plot)[0]
        };
        let first = unit(&mut game, actor.0, kind, first_plot.0);
        let second = unit(&mut game, actor.0, kind, second_plot.0);
        let naval = rules.units[kind].domain == c6_sim::rules::Domain::Sea;
        if naval {
            game.board.get_mut(first_plot).unwrap().terrain = Terrain::Coast;
        }
        if naval || kind == UnitKind::Warrior && !same_plot {
            game.board.get_mut(second_plot).unwrap().terrain = Terrain::Coast;
        }
        game.board.get_mut(second_plot).unwrap().owner = Some(PlayerId(1));
        game.diplomacy.relation_mut(actor, PlayerId(1)).at_war = false;
        game.units.get_mut(second).unwrap().embarked = kind == UnitKind::Warrior && !same_plot;
        game.units.get_mut(second).unwrap().movement = c6_sim::MovementPoints::ZERO;
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert(CivicId::Nationalism);
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };
        configuration_fixture::repair(&mut sim, actor);
        let tactic = Command::FormFormation {
            unit: first,
            other: second,
        };
        let command = EngineCommand::System(SystemCommand::Tactics(tactic.clone()));
        let case = format!("{kind}, same plot {same_plot}");
        assert_eq!(
            tactics::validate(&sim.rules, &sim.game, actor, &tactic).is_ok(),
            allowed,
            "{case}"
        );
        let view = sim.player_view().unwrap();
        assert_eq!(view.allows(&command).unwrap(), allowed, "{case}");
        assert_eq!(
            view.action_space()
                .unwrap()
                .availability(&command)
                .is_some(),
            allowed,
            "{case}"
        );
        assert_eq!(sim.execute(actor, command).is_ok(), allowed, "{case}");
        if allowed {
            assert!(!sim.game.units.contains(second));
            let survivor = sim.game.units.get(first).unwrap();
            assert_eq!(survivor.plot, first_plot);
            assert!(!survivor.embarked);
            assert_eq!(tactics::formation(&sim.game, first), 2);
        }
    }
}

#[test]
fn city_attack_visibility_rng_and_turn_reset() {
    let (r, mut g) = fixture();
    let c = g.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(0),
        hp: 200,
        ..Default::default()
    });
    legacy_fortifications::perimeter(&mut g, c);
    g.players.get_mut(PlayerId(0)).unwrap().cities.push(c);
    let to = g.board.neighbors(PlotId(0))[0];
    let enemy = unit(&mut g, 1, UnitKind::Warrior, to.0);
    let cmd = Command::CityRangedAttack {
        city: c,
        target: enemy,
    };
    g.players.get_mut(PlayerId(0)).unwrap().visible.remove(&to);
    let sim = c6_sim::Simulator {
        rules: r.clone().into(),
        game: g,
    };
    let rng = sim.game.rng.clone();
    assert!(
        !sim.player_view()
            .unwrap()
            .defensive_strike_options(c6_sim::fortifications::FortifiedSiteId::City(c))
            .iter()
            .any(|choice| choice.target == enemy)
    );
    assert_eq!(rng, sim.game.rng);
    let mut g = sim.game;
    g.players.get_mut(PlayerId(0)).unwrap().visible.insert(to);
    act(&r, &mut g, cmd.clone());
    assert_ne!(rng.gameplay, g.rng.gameplay);
    assert_eq!(rng.policy, g.rng.policy);
    assert_eq!(rng.map, g.rng.map);
    assert!(g.units.get(enemy).unwrap().hp < 100);
    assert!(tactics::validate(&r, &g, PlayerId(0), &cmd).is_err());
    tactics::on_player_turn(&r, &mut g, PlayerId(0));
    assert!(tactics::validate(&r, &g, PlayerId(0), &cmd).is_ok());
}
#[test]
fn city_center_injury_reduces_ranged_damage_and_rounds_displayed_strengths() {
    use c6_sim::{Simulator, engine, rng::Rng, systems::SystemCommand};
    use std::sync::Arc;

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let origin = PlotId(0);
    let target_plot = game.board.neighbors(origin)[0];
    let city = game.cities.insert(City {
        owner: actor,
        plot: origin,
        hp: 200,
        ..Default::default()
    });
    legacy_fortifications::perimeter(&mut game, city);
    game.players.get_mut(actor).unwrap().cities.push(city);
    let tile = game.board.get_mut(origin).unwrap();
    tile.city = Some(city);
    tile.owner = Some(actor);
    let archer = unit(&mut game, actor.0, UnitKind::Archer, origin.0);
    tactics::on_unit_created(&rules, &mut game, archer);
    let target = unit(&mut game, 1, UnitKind::Warrior, target_plot.0);
    // The first draw at seed 0 yields base damage of 31.
    game.rng.gameplay = Rng::new(0);
    let rules = Arc::new(rules);
    let full_defense = tactics::city_defense_strength(&rules, &game, city);

    for (inner_hp, outer_damage, defense_penalty, strike_penalty, damage) in [
        (200, 0, 0, 0, 38),
        (200, 25, 0, 0, 38),
        (191, 0, 0, 0, 38),
        (190, 0, 0, 1, 36),
        (171, 0, 1, 1, 36),
        (170, 0, 1, 2, 35),
        (42, 0, 8, 8, 28),
    ] {
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game: game.clone(),
        };
        let center = sim.game.cities.get_mut(city).unwrap();
        center.hp = inner_hp;
        center.outer_defense.damage = outer_damage;
        assert_eq!(
            tactics::city_defense_strength(&sim.rules, &sim.game, city),
            full_defense - defense_penalty,
            "City Center at {inner_hp} HP"
        );
        assert_eq!(
            tactics::city_ranged_strength(&sim.rules, &sim.game, city),
            25 - strike_penalty,
            "City Center at {inner_hp} HP"
        );
        sim.execute(
            actor,
            engine::Command::System(SystemCommand::Tactics(Command::CityRangedAttack {
                city,
                target,
            })),
        )
        .unwrap();
        assert_eq!(
            sim.game.units.get(target).unwrap().hp,
            100 - damage,
            "City Center at {inner_hp} HP with {outer_damage} damage to Outer Defenses"
        );
    }
}

#[test]
fn invalid_action_never_mutates() {
    let (r, mut g) = fixture();
    let before = serde_json::to_string(&g).unwrap();
    tactics::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::Pillage {
            unit: UnitId(999),
            target: PillageTarget::Improvement,
        },
    );
    assert_eq!(serde_json::to_string(&g).unwrap(), before);
}

#[test]
fn roads_stop_discount_and_repair_restores_it() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, UnitKind::Warrior, 0);
    let to = g.board.neighbors(PlotId(0))[0];
    for p in [PlotId(0), to] {
        let tile = g.board.get_mut(p).unwrap();
        tile.road = c6_sim::RouteTier::Ancient;
        tile.owner = Some(PlayerId(1));
        tile.hills = true;
    }
    assert_eq!(
        c6_sim::query::movement_cost(&r, &g, id, to).unwrap(),
        c6_sim::MovementPoints::from_whole(1)
    );
    act(
        &r,
        &mut g,
        Command::Pillage {
            unit: id,
            target: PillageTarget::Route,
        },
    );
    assert_eq!(
        c6_sim::query::movement_cost(&r, &g, id, to).unwrap(),
        c6_sim::MovementPoints::from_whole(2)
    );
    let builder = unit(&mut g, 0, UnitKind::Builder, 0);
    g.board.get_mut(PlotId(0)).unwrap().owner = Some(PlayerId(0));
    act(
        &r,
        &mut g,
        Command::Repair {
            unit: builder,
            target: PillageTarget::Route,
        },
    );
    assert_eq!(
        c6_sim::query::movement_cost(&r, &g, id, to).unwrap(),
        c6_sim::MovementPoints::from_whole(1)
    );
}
#[test]
fn army_merges_three_and_uses_seventeen_strength() {
    for single_acts in [false, true] {
        let (r, mut g) = fixture();
        let a = unit(&mut g, 0, UnitKind::Warrior, 0);
        let to = g.board.neighbors(PlotId(0))[0];
        let b = unit(&mut g, 0, UnitKind::Warrior, to.0);
        let next = g.board.neighbors(PlotId(0))[1];
        let c = unit(&mut g, 0, UnitKind::Warrior, next.0);
        g.players
            .get_mut(PlayerId(0))
            .unwrap()
            .civics
            .extend([CivicId::Nationalism, CivicId::Mobilization]);
        act(&r, &mut g, Command::FormFormation { unit: a, other: b });
        let (unit, other, plot) = if single_acts {
            (c, a, next)
        } else {
            (a, c, PlotId(0))
        };
        g.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::ONE;
        g.units.get_mut(other).unwrap().movement = c6_sim::MovementPoints::ZERO;
        act(&r, &mut g, Command::FormFormation { unit, other });
        assert_eq!(tactics::formation(&g, unit), 3);
        assert_eq!(g.units.get(unit).unwrap().plot, plot);
        assert_eq!(
            tactics::combat_bonus(&r, &g, unit, None, true, tactics::AttackMethod::Melee),
            17
        );
        assert_eq!(g.units.len(), 1);
    }
}
#[test]
fn barbarian_camp_occupant_does_not_clear_own_camp() {
    let (r, mut g) = fixture();
    g.players.get_mut(PlayerId(1)).unwrap().kind = PlayerKind::Barbarian;
    let u = unit(&mut g, 1, UnitKind::Warrior, 0);
    g.world
        .camps
        .insert(PlotId(0), c6_sim::npc::Camp::default());
    let before = g.rng.clone();
    tactics::on_unit_enter(&r, &mut g, u);
    assert!(g.world.camps.contains_key(&PlotId(0)));
    assert_eq!(before, g.rng);
}

#[path = "support/government.rs"]
mod government_fixture;
#[test]
fn anarchy_pillage_credits_gold_and_preserves_damage_and_action_cost() {
    let (r, mut g) = fixture();
    let actor = PlayerId(0);
    let u = unit(&mut g, 0, UnitKind::Warrior, 0);
    let tile = g.board.get_mut(PlotId(0)).unwrap();
    tile.owner = Some(PlayerId(1));
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
        pillaged: false,
    });
    government_fixture::enter(&r, &mut g, actor);
    let gold = g.players.get(actor).unwrap().gold.cents();
    let movement = g.units.get(u).unwrap().movement;
    let rng = g.rng.clone();
    act(
        &r,
        &mut g,
        Command::Pillage {
            unit: u,
            target: PillageTarget::Improvement,
        },
    );
    let reward = tactics::scaled_pillage_amount(&r, &g, actor, 50);
    assert_eq!(g.players.get(actor).unwrap().gold.cents(), gold + reward);
    assert!(
        g.board
            .get(PlotId(0))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert!(g.units.get(u).unwrap().movement < movement);
    assert_eq!(g.rng, rng);
}
