use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    action_space::Availability,
    content::stock_ruleset,
    engine::{Command as EngineCommand, Error, Simulator},
    ids::*,
    model::*,
    modifier::{Operation, Value},
    query::unit_stats,
    rules::{Ruleset, UnitClass},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{self, AttackMethod, CombatContext, Command, EngineerWork, PillageTarget},
    visibility::refresh_visibility,
};
use std::sync::Arc;
fn fixture() -> (Ruleset, Game) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.units = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|i| PlotId(i as u32)));
    }
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for t in &mut g.board.plots {
        t.terrain = Terrain::Grassland;
        t.feature = None;
        t.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        t.hills = false;
        t.owner = None;
        t.improvement = None;
    }
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (r, g)
}
fn unit(g: &mut Game, owner: u32, kind: &str, plot: PlotId) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        experience: 999,
        charges: 2,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn execute(s: &mut Simulator, c: Command) {
    s.execute(
        PlayerId(0),
        EngineCommand::System(SystemCommand::Tactics(c)),
    )
    .unwrap();
}
#[test]
fn all_ordinary_promotion_trees_reachable_and_class_specific() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, "warrior", PlotId(0));
    for class in [
        UnitClass::Melee,
        UnitClass::Ranged,
        UnitClass::AntiCavalry,
        UnitClass::LightCavalry,
        UnitClass::HeavyCavalry,
        UnitClass::Siege,
        UnitClass::Recon,
        UnitClass::NavalMelee,
        UnitClass::NavalRanged,
        UnitClass::NavalRaider,
        UnitClass::NavalCarrier,
        UnitClass::AirFighter,
        UnitClass::AirBomber,
    ] {
        let kind = r
            .units
            .iter()
            .find(|(_, d)| d.class == class)
            .unwrap()
            .0
            .clone();
        let u = g.units.get_mut(id).unwrap();
        u.kind = kind.into();
        u.promotions.clear();
        assert_eq!(tactics::promotion_choices(&r, u).len(), 2);
        for _ in 0..7 {
            let choices = tactics::promotion_choices(&r, g.units.get(id).unwrap());
            if choices.is_empty() {
                break;
            }
            g.units
                .get_mut(id)
                .unwrap()
                .promotions
                .extend(choices.into_iter().map(str::to_owned));
        }
        assert_eq!(g.units.get(id).unwrap().promotions.len(), 7, "{class:?}");
        assert!(tactics::promotion_choices(&r, g.units.get(id).unwrap()).is_empty());
    }
}
#[test]
fn engine_promotion_prerequisites_and_explicit_selection() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, "warrior", PlotId(0));
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = s.game.rng.clone();
    assert!(
        s.execute(PlayerId(0), EngineCommand::PromoteUnit { unit: id })
            .is_err()
    );
    assert!(
        s.execute(
            PlayerId(0),
            EngineCommand::System(SystemCommand::Tactics(Command::Promote {
                unit: id,
                promotion: "elite_guard".into()
            }))
        )
        .is_err()
    );
    for key in ["battlecry", "commando", "zweihander", "elite_guard"] {
        s.game.units.get_mut(id).unwrap().movement = c6_sim::MovementPoints::from_whole(4);
        execute(
            &mut s,
            Command::Promote {
                unit: id,
                promotion: key.into(),
            },
        );
    }
    assert_eq!(tactics::attacks_per_turn(&s.game, id), 2);
    assert!(tactics::moves_after_attacking(&s.game, id));
    assert_eq!(before, s.game.rng);
}
#[test]
fn conditional_promotions_do_not_leak_to_other_targets() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, "archer", PlotId(0));
    let to = g.board.neighbors(PlotId(0))[0];
    let enemy = unit(&mut g, 1, "warrior", to);
    g.units.get_mut(id).unwrap().promotions.extend([
        "volley".into(),
        "arrow_storm".into(),
        "incendiaries".into(),
    ]);
    let ctx = CombatContext {
        opponent: Some(c6_sim::engine::AttackTarget::Unit(enemy)),
        attacking: true,
        method: AttackMethod::Ranged,
        from: PlotId(0),
        to,
    };
    assert_eq!(tactics::combat_modifier(&r, &g, id, &ctx), 12);
    g.units.get_mut(enemy).unwrap().kind = "galley".into();
    assert_eq!(tactics::combat_modifier(&r, &g, id, &ctx), 7);
    let city = CombatContext {
        opponent: Some(c6_sim::engine::AttackTarget::City(CityId(999))),
        ..ctx
    };
    assert_eq!(tactics::combat_modifier(&r, &g, id, &city), 7);
    let defensive = CombatContext {
        opponent: None,
        attacking: false,
        ..ctx
    };
    assert_eq!(tactics::combat_modifier(&r, &g, id, &defensive), 0);
}
#[test]
fn support_auras_are_local_and_do_not_stack() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, "catapult", PlotId(0));
    let to = g.board.neighbors(PlotId(0))[0];
    unit(&mut g, 0, "medic", to);
    unit(&mut g, 0, "supply_convoy", to);
    assert_eq!(tactics::heal_bonus(&r, &g, id), 20);
    assert!(tactics::can_attack_after_moving(&r, &g, id));
    unit(&mut g, 1, "drone", to);
    assert_eq!(tactics::siege_range_bonus(&g, id), 0);
    unit(&mut g, 0, "drone", to);
    assert_eq!(tactics::siege_range_bonus(&g, id), 1);
    assert_eq!(tactics::siege_strength_bonus(&g, id), 5);
}

#[test]
fn siege_stats_use_the_strongest_installed_support_for_each_bonus() {
    let (mut r, mut g) = fixture();
    let from = PlotId(0);
    let near = g.board.neighbors(from)[0];
    let far = g
        .board
        .ids()
        .find(|&p| g.board.distance(from, p) == Some(2))
        .unwrap();
    let siege = unit(&mut g, 0, "catapult", from);
    let archer = unit(&mut g, 0, "archer", near);
    let baseline = unit_stats(&r, &g, siege).unwrap();
    let archer_baseline = unit_stats(&r, &g, archer).unwrap();
    let stats = |r: &Ruleset, g: &Game| unit_stats(r, g, siege).unwrap();

    unit(&mut g, 1, "drone", near);
    unit(&mut g, 0, "drone", far);
    assert_eq!(stats(&r, &g).range, baseline.range);
    assert_eq!(stats(&r, &g).bombard, baseline.bombard);

    unit(&mut g, 0, "observation_balloon", near);
    assert_eq!(stats(&r, &g).range, baseline.range + 1);
    assert_eq!(stats(&r, &g).bombard, baseline.bombard);

    unit(&mut g, 0, "drone", from);
    unit(&mut g, 0, "drone", near);
    let supported = stats(&r, &g);
    assert_eq!(supported.range, baseline.range + 1);
    assert_eq!(supported.melee, baseline.melee + 5);
    assert_eq!(supported.bombard, baseline.bombard + 5);
    let archer_stats = unit_stats(&r, &g, archer).unwrap();
    assert_eq!(archer_stats.range, archer_baseline.range);
    assert_eq!(archer_stats.ranged, archer_baseline.ranged);

    let balloon = r.units.get_mut("observation_balloon").unwrap();
    let mut custom_rule = balloon.support_modifier.take().unwrap();
    custom_rule.operations = vec![Operation::Add(Value::SiegeRange(2))];
    r.units
        .get_mut("military_engineer")
        .unwrap()
        .support_modifier = Some(custom_rule);
    unit(&mut g, 0, "military_engineer", from);
    assert_eq!(stats(&r, &g).range, baseline.range + 2);
    assert_eq!(stats(&r, &g).bombard, baseline.bombard + 5);
    r.units.get_mut("drone").unwrap().support_modifier = None;
    assert_eq!(stats(&r, &g).bombard, baseline.bombard);
}

#[test]
fn drone_and_tagma_both_add_to_bombard_strength_once() {
    let (r, mut g) = fixture();
    let from = PlotId(0);
    let to = g.board.neighbors(from)[0];
    let support = g.board.neighbors(from)[1];
    let attacker = unit(&mut g, 0, "catapult", from);
    let defender = unit(&mut g, 1, "warrior", to);
    let base_difference =
        unit_stats(&r, &g, attacker).unwrap().bombard - unit_stats(&r, &g, defender).unwrap().melee;
    let catapult = g.units.get_mut(attacker).unwrap();
    catapult.movement = c6_sim::MovementPoints::from_whole(r.units["catapult"].movement);
    catapult.movement_start = Some(catapult.movement);
    unit(&mut g, 0, "drone", from);
    unit(&mut g, 0, "tagma", support);
    let mut rng = g.rng.clone();
    let roll = 24 + rng.gameplay.below(12).unwrap();
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    sim.execute(
        PlayerId(0),
        EngineCommand::Attack {
            mode: c6_sim::engine::AttackMode::Bombard,
            attacker,
            target: c6_sim::engine::AttackTarget::Unit(defender),
        },
    )
    .unwrap();
    assert_eq!(
        sim.game.units.get(defender).unwrap().hp,
        // Drone and Tagma each add strength before the penalty against land units.
        100 - tactics::combat_damage(base_difference + 5 + 4 - 17, roll),
    );
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn engineer_commands_charge_resources_and_preserve_rng() {
    let (r, mut g) = fixture();
    let plot = PlotId(0);
    let id = unit(&mut g, 0, "military_engineer", plot);
    g.board.get_mut(plot).unwrap().owner = Some(PlayerId(0));
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.technologies
        .extend(["siege_tactics".into(), "steam_power".into()]);
    p.resources.insert("iron".into(), 1);
    p.resources.insert("coal".into(), 1);
    p.reserved_resources.insert("coal".into(), 1);
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = s.game.rng.clone();
    execute(
        &mut s,
        Command::Engineer {
            unit: id,
            work: EngineerWork::Fort,
        },
    );
    assert_eq!(s.game.units.get(id).unwrap().charges, 1);
    assert_eq!(
        s.game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .kind,
        "fort"
    );
    s.game.units.get_mut(id).unwrap().movement = c6_sim::MovementPoints::from_whole(4);
    let rail = Command::Engineer {
        unit: id,
        work: EngineerWork::Railroad,
    };
    let command = EngineCommand::System(SystemCommand::Tactics(rail.clone()));
    assert!(s.validate(PlayerId(0), &command).is_err());
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .resources
        .insert("coal".into(), 2);
    execute(&mut s, rail);
    assert_eq!(s.game.units.get(id).unwrap().charges, 1);
    let player = s.game.players.get(PlayerId(0)).unwrap();
    assert_eq!(player.resources["coal"], 1);
    assert_eq!(player.reserved_resources["coal"], 1);
    assert_eq!(
        s.game.board.get(plot).unwrap().road,
        c6_sim::RouteTier::Railroad
    );
    assert_eq!(s.game.rng, before);
    s.snapshot_json().unwrap();
}
#[test]
fn coastal_raids_preserve_ship_position_and_reject_guarded_targets() {
    let (r, mut g) = fixture();
    let plot = PlotId(0);
    g.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    let to = g.board.neighbors(plot)[0];
    g.board.get_mut(to).unwrap().owner = Some(PlayerId(1));
    g.board.get_mut(to).unwrap().improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    let id = unit(&mut g, 0, "privateer", plot);
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = s.game.rng.clone();
    let raid = Command::CoastalRaid {
        unit: id,
        plot: to,
        target: PillageTarget::Improvement,
    };
    let command = EngineCommand::System(SystemCommand::Tactics(raid.clone()));
    let report = s.execute(PlayerId(0), command.clone()).unwrap();
    assert!(report.movement.is_none());
    assert_eq!(
        report.events.first().map(String::as_str),
        Some("tactical action completed")
    );
    assert_eq!(s.game.units.get(id).unwrap().plot, plot);
    assert!(s.game.units.get(id).unwrap().movement.is_empty());
    assert_eq!(s.game.units.get(id).unwrap().attacks_remaining, 1);
    assert!(
        s.game
            .board
            .get(to)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(s.game.rng, before);
    s.game.units.get_mut(id).unwrap().movement = c6_sim::MovementPoints::from_whole(4);
    s.game
        .board
        .get_mut(to)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = false;
    unit(&mut s.game, 1, "warrior", to);
    let state = s.snapshot_json().unwrap();
    let error = "tactical prerequisites unmet";
    assert_eq!(
        tactics::validate(&s.rules, &s.game, PlayerId(0), &raid).unwrap_err(),
        error
    );
    assert_eq!(
        s.validate(PlayerId(0), &command).unwrap_err(),
        Error::Invalid(error.into())
    );
    assert_eq!(
        s.execute(PlayerId(0), command).unwrap_err(),
        Error::Invalid(error.into())
    );
    assert_eq!(s.snapshot_json().unwrap(), state);
}

#[test]
fn direct_coastal_raid_captures_the_selected_civilian() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let sea = PlotId(0);
    game.board.get_mut(sea).unwrap().terrain = Terrain::Coast;
    let shore = game.board.neighbors(sea);
    let ship = unit(&mut game, actor.0, "privateer", sea);
    let other = unit(&mut game, rival.0, "builder", shore[1]);
    let target = unit(&mut game, rival.0, "builder", shore[0]);
    game.units
        .get_mut(ship)
        .unwrap()
        .promotions
        .insert("loot".into());
    game.systems.environment.speed_percent = 67;
    let gold = game.players.get(actor).unwrap().gold.cents();
    let before = game.rng.clone();

    let events = tactics::apply(
        &rules,
        &mut game,
        actor,
        Command::CoastalRaid {
            unit: ship,
            plot: shore[0],
            target: PillageTarget::Civilian(target),
        },
    );
    assert_eq!(events, ["civilian captured", "tactical action completed"]);
    assert!(!game.units.contains(target));
    assert!(game.units.iter().any(|(_, unit)| {
        unit.owner == actor && unit.kind == "builder" && unit.plot == shore[0]
    }));
    assert_eq!(game.units.get(other).unwrap().owner, rival);
    assert_eq!(game.units.get(ship).unwrap().plot, sea);
    assert!(game.units.get(ship).unwrap().movement.is_empty());
    assert_eq!(game.players.get(actor).unwrap().gold.cents(), gold);
    assert_eq!(game.rng, before);
}

#[test]
fn coastal_village_reward_is_drawn_during_application() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let sea = PlotId(0);
    game.board.get_mut(sea).unwrap().terrain = Terrain::Coast;
    let village = game.board.neighbors(sea)[0];
    game.systems.npc.villages.insert(village);
    let ship = unit(&mut game, actor.0, "privateer", sea);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let command = EngineCommand::System(SystemCommand::Tactics(Command::CoastalRaid {
        unit: ship,
        plot: village,
        target: PillageTarget::TribalVillage,
    }));
    let before = sim.snapshot_json().unwrap();
    let rng = sim.game.rng.clone();
    sim.validate(actor, &command).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), before);

    let report = sim.execute(actor, command).unwrap();
    assert!(report.movement.is_none());
    assert!(report.events[0].starts_with("Tribal village reward: "));
    assert_eq!(report.events[1], "tactical action completed");
    assert!(!sim.game.systems.npc.villages.contains(&village));
    assert_eq!(sim.game.units.get(ship).unwrap().plot, sea);
    assert!(sim.game.units.get(ship).unwrap().movement.is_empty());
    assert_ne!(sim.game.rng.gameplay, rng.gameplay);
    assert_eq!(sim.game.rng.map, rng.map);
    assert_eq!(sim.game.rng.policy, rng.policy);
}

#[test]
fn district_pillage_and_coastal_raid_require_disclosed_hostile_ownership() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let sea = PlotId(0);
    game.board.get_mut(sea).unwrap().terrain = Terrain::Coast;
    let raider = unit(&mut game, actor.0, "privateer", sea);
    let neighbors = game.board.neighbors(sea);
    let (own, empty, developed) = (neighbors[0], neighbors[1], neighbors[2]);
    let own_pillager = unit(&mut game, actor.0, "warrior", own);
    let district_pillager = unit(&mut game, actor.0, "warrior", empty);
    let building_pillager = unit(&mut game, actor.0, "warrior", developed);
    let mut add_city = |owner: PlayerId| {
        let city = game.cities.insert(City {
            owner,
            plot: PlotId(game.board.width * 10 + owner.0),
            ..Default::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(city);
        city
    };
    let own_city = add_city(actor);
    let rival_city = add_city(rival);
    for (plot, city, owner, buildings) in [
        (own, own_city, actor, &[][..]),
        (empty, rival_city, rival, &[][..]),
        (developed, rival_city, rival, &["library"][..]),
    ] {
        let id = game.districts.insert(District {
            plot,
            city,
            kind: DistrictKind::Campus,
            buildings: buildings.iter().map(|key| (*key).to_owned()).collect(),
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(id);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.district = Some(id);
    }
    game.diplomacy.relation_mut(actor, rival).at_war = false;
    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let raid = |plot, target| {
        EngineCommand::System(SystemCommand::Tactics(Command::CoastalRaid {
            unit: raider,
            plot,
            target,
        }))
    };
    let pillage = |unit, target| {
        EngineCommand::System(SystemCommand::Tactics(Command::Pillage { unit, target }))
    };
    let own_district = [
        raid(own, PillageTarget::District),
        pillage(own_pillager, PillageTarget::District),
    ];
    let rival_targets = [
        raid(empty, PillageTarget::District),
        pillage(district_pillager, PillageTarget::District),
        raid(developed, PillageTarget::Building("library".into())),
        pillage(building_pillager, PillageTarget::Building("library".into())),
    ];

    let availability = |sim: &Simulator, command: &EngineCommand| {
        let unit = match command {
            EngineCommand::System(SystemCommand::Tactics(
                Command::CoastalRaid { unit, .. } | Command::Pillage { unit, .. },
            )) => *unit,
            _ => unreachable!(),
        };
        sim.player_view()
            .unwrap()
            .tactical_options(unit)
            .into_iter()
            .find(|family| family.choices.contains(command))
            .map(|family| family.availability)
    };
    for command in own_district.iter().chain(&rival_targets) {
        assert_eq!(availability(&sim, command), None);
        assert!(sim.validate(actor, command).is_err());
    }

    sim.game.diplomacy.relation_mut(actor, rival).at_war = true;
    for command in &own_district {
        assert_eq!(availability(&sim, command), None);
        assert!(sim.validate(actor, command).is_err());
    }
    let mut coastal = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    let warriors = [own_pillager, district_pillager, building_pillager];
    for id in warriors {
        coastal.game.units.remove(id);
    }
    coastal
        .game
        .players
        .get_mut(actor)
        .unwrap()
        .units
        .retain(|id| !warriors.contains(id));
    refresh_visibility(&coastal.rules, &mut coastal.game);
    let is_raid = |command: &EngineCommand| {
        matches!(
            command,
            EngineCommand::System(SystemCommand::Tactics(Command::CoastalRaid { .. }))
        )
    };
    for command in &rival_targets {
        let fixture = if is_raid(command) {
            assert_eq!(availability(&sim, command), None);
            assert!(sim.validate(actor, command).is_err());
            &coastal
        } else {
            &sim
        };
        assert_eq!(availability(fixture, command), Some(Availability::Known));
        fixture.validate(actor, command).unwrap();
    }

    // Inventory disclosure can coexist with stale tile ownership in the view.
    for (fixture, raiding) in [(&mut sim, false), (&mut coastal, true)] {
        let remembered = &mut fixture.game.players.get_mut(actor).unwrap().known_plots;
        remembered.get_mut(&empty).unwrap().owner = Some(actor);
        remembered.get_mut(&developed).unwrap().owner = None;
        let view = fixture.player_view().unwrap();
        assert!(view.is_visible(empty));
        assert!(view.is_visible(developed));
        assert_eq!(view.known_plot(empty).unwrap().owner, Some(actor));
        assert_eq!(view.known_plot(developed).unwrap().owner, None);
        for command in rival_targets
            .iter()
            .filter(|command| is_raid(command) == raiding)
        {
            assert_eq!(availability(fixture, command), None);
            fixture.validate(actor, command).unwrap();
        }
    }
}
#[test]
fn carrier_promotions_increase_capacity() {
    let (r, mut g) = fixture();
    g.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Coast;
    let id = unit(&mut g, 0, "aircraft_carrier", PlotId(0));
    assert_eq!(
        c6_sim::air::base_info(&r, &g, c6_sim::air::Base::Carrier(id))
            .unwrap()
            .2,
        2
    );
    g.units.get_mut(id).unwrap().promotions.extend([
        "flight_deck".into(),
        "hangar_deck".into(),
        "folding_wings".into(),
    ]);
    assert_eq!(
        c6_sim::air::base_info(&r, &g, c6_sim::air::Base::Carrier(id))
            .unwrap()
            .2,
        5
    );
}
#[test]
fn combat_damage_uses_the_fixed_point_exponent_and_rounds_to_nearest() {
    for (difference, base, damage) in [(0, 24, 24), (-2, 33, 31), (3, 28, 31), (-4, 31, 27)] {
        assert_eq!(tactics::combat_damage(difference, base), damage);
    }
}

#[test]
fn exposed_stock_civilian_capture_uses_the_ordinary_move_step() {
    use c6_sim::{MovementPoints, engine::MovementResult};

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    game.board.clear_rivers();
    game.systems.geography.river_names.clear();
    game.board.get_mut(to).unwrap().hills = true;
    let mover = unit(&mut game, actor.0, "warrior", from);
    let target = unit(&mut game, 1, "builder", to);
    let warrior = game.units.get_mut(mover).unwrap();
    warrior.hp = 55;
    warrior.recovery_eligible = Some(true);
    warrior.movement = MovementPoints::from_whole(3);
    refresh_visibility(&rules, &mut game);
    let before_rng = game.rng.clone();
    let rules = Arc::new(rules);
    let capture = EngineCommand::System(SystemCommand::Tactics(Command::CaptureCivilian {
        unit: mover,
        target,
    }));
    let mut explicit = Simulator {
        rules: rules.clone(),
        game: game.clone(),
    };
    assert!(explicit.player_view().unwrap().allows(&capture).unwrap());
    let report = explicit.execute(actor, capture).unwrap();
    let mut direct = Simulator {
        rules: rules.clone(),
        game: game.clone(),
    };
    let direct_report = direct
        .execute(actor, EngineCommand::MoveUnit { unit: mover, to })
        .unwrap();
    assert_eq!(report.movement, direct_report.movement);
    assert_eq!(report.events, direct_report.events);
    assert_eq!(
        explicit.snapshot_json().unwrap(),
        direct.snapshot_json().unwrap()
    );

    let mut routed = Simulator { rules, game };
    routed
        .execute(
            actor,
            EngineCommand::MoveTo {
                unit: mover,
                destination: to,
            },
        )
        .unwrap();
    for sim in [&explicit, &routed] {
        let warrior = sim.game.units.get(mover).unwrap();
        assert_eq!(warrior.plot, to);
        assert_eq!(warrior.movement, MovementPoints::ONE);
        assert_eq!(warrior.attacks_remaining, 1);
        assert_eq!(warrior.recovery_eligible, Some(false));
        assert_eq!(sim.game.rng, before_rng);
        assert!(!sim.game.units.contains(target));
        assert!(sim.game.units.iter().any(|(_, u)| {
            u.owner == actor && u.kind == "builder" && u.plot == to && u.movement.is_empty()
        }));
    }
    assert_eq!(
        report.movement.unwrap().result,
        MovementResult::Moved { to }
    );
}

#[test]
fn stock_civilian_capture_uses_the_movers_shore_transition() {
    for (kind, from_water, to_water, shipbuilding, allowed) in [
        ("warrior", false, true, true, true),
        ("warrior", false, true, false, false),
        ("warrior", true, true, true, false),
        ("warrior", true, false, true, true),
        ("galley", true, true, true, true),
        ("quadrireme", true, true, true, true),
    ] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        game.board.clear_rivers();
        game.systems.geography.river_names.clear();
        for (plot, water) in [(from, from_water), (to, to_water)] {
            if water {
                game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
            }
        }
        if shipbuilding {
            game.players
                .get_mut(actor)
                .unwrap()
                .technologies
                .insert("shipbuilding".into());
        }
        let mover = unit(&mut game, actor.0, kind, from);
        game.units.get_mut(mover).unwrap().embarked = from_water && kind == "warrior";
        let target = unit(&mut game, 1, "builder", to);
        game.units.get_mut(target).unwrap().embarked = to_water;
        refresh_visibility(&rules, &mut game);
        let rules = Arc::new(rules);
        let capture = EngineCommand::System(SystemCommand::Tactics(Command::CaptureCivilian {
            unit: mover,
            target,
        }));
        let direct = EngineCommand::MoveUnit { unit: mover, to };
        let routed = EngineCommand::MoveTo {
            unit: mover,
            destination: to,
        };
        let sim = Simulator {
            rules: rules.clone(),
            game: game.clone(),
        };
        let view = sim.player_view().unwrap();
        for command in [&capture, &direct] {
            assert_eq!(
                view.allows(command).unwrap(),
                allowed,
                "{kind} {from_water} {to_water}"
            );
            assert_eq!(
                sim.validate(actor, command).is_ok(),
                allowed,
                "{kind} {from_water} {to_water}"
            );
        }
        let attack = EngineCommand::Attack {
            attacker: mover,
            target: c6_sim::engine::AttackTarget::Unit(target),
            mode: c6_sim::engine::AttackMode::Melee,
        };
        let melee_allowed = kind == "galley" || (kind == "warrior" && !to_water);
        assert_eq!(view.allows(&attack).unwrap(), melee_allowed);
        assert_eq!(sim.validate(actor, &attack).is_ok(), melee_allowed);
        if !allowed {
            continue;
        }
        let before_rng = game.rng.clone();
        for command in [direct, capture, routed]
            .into_iter()
            .chain(melee_allowed.then_some(attack))
        {
            let mut result = Simulator {
                rules: rules.clone(),
                game: game.clone(),
            };
            result.execute(actor, command).unwrap();
            assert_eq!(result.game.rng, before_rng);
            assert!(!result.game.units.contains(target));
            let unit = result.game.units.get(mover).unwrap();
            assert_eq!(unit.plot, to);
            assert_eq!(unit.embarked, to_water && kind == "warrior");
            assert_eq!(unit.attacks_remaining, 1);
            assert!(result.game.units.iter().any(|(id, u)| {
                u.owner == actor
                    && u.kind == "builder"
                    && u.plot == to
                    && u.embarked == to_water
                    && result.game.systems.tactics.civilian_origins.get(&id) == Some(&PlayerId(1))
            }));
        }
    }
}

#[test]
fn routed_civilian_capture_uses_the_last_transit_waypoint_as_the_shore() {
    use c6_sim::MovementPoints;

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let [from, shore, to] = [PlotId(0), PlotId(1), PlotId(2)];
    game.board.clear_rivers();
    game.systems.geography.river_names.clear();
    for plot in game.board.neighbors(from) {
        if plot != shore {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
        }
    }
    for plot in [from, to] {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    // The coastal City Center lets the Warrior afford both shore transitions.
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: shore,
        hp: 200,
        population: 1,
        loyalty: 100,
        territory: [shore].into(),
        production: Some(Production::Unit("scout".into())),
        ..Default::default()
    });
    let center = game.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot: shore,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    game.players.get_mut(actor).unwrap().cities.push(city);
    let tile = game.board.get_mut(shore).unwrap();
    tile.city = Some(city);
    tile.district = Some(center);
    tile.owner = Some(actor);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    let mover = unit(&mut game, actor.0, "warrior", from);
    game.units.get_mut(mover).unwrap().embarked = true;
    let allowance = unit_stats(&rules, &game, mover).unwrap().movement;
    let warrior = game.units.get_mut(mover).unwrap();
    warrior.movement = allowance;
    warrior.movement_start = Some(allowance);
    unit(&mut game, actor.0, "warrior", shore);
    let target = unit(&mut game, 1, "builder", to);
    game.units.get_mut(target).unwrap().embarked = true;
    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(mover, to),
        Some(vec![shore, to])
    );
    sim.execute(
        actor,
        EngineCommand::MoveTo {
            unit: mover,
            destination: to,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(mover).unwrap().plot, to);
    assert!(sim.game.units.get(mover).unwrap().embarked);
    assert_eq!(
        sim.game.units.get(mover).unwrap().movement,
        MovementPoints::ZERO
    );
    assert!(!sim.game.units.contains(target));
    assert!(
        sim.game
            .units
            .iter()
            .any(|(_, u)| u.owner == actor && u.kind == "builder" && u.plot == to && u.embarked)
    );
}

#[test]
fn galley_melee_captures_an_embarked_civilian_before_attempting_advance() {
    use c6_sim::{
        MovementPoints,
        engine::{AttackMode, AttackTarget},
    };

    for (blocker, advance, captured) in [
        (None, true, true),
        (Some((0, "galley")), false, true),
        (Some((1, "medic")), false, false),
    ] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        for plot in [from, to] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        game.players
            .get_mut(PlayerId(1))
            .unwrap()
            .technologies
            .insert("sailing".into());
        let attacker = unit(&mut game, actor.0, "galley", from);
        game.units.get_mut(attacker).unwrap().fortified = true;
        game.units.get_mut(attacker).unwrap().fortified_turns = 2;
        let target = unit(&mut game, 1, "builder", to);
        game.units.get_mut(target).unwrap().embarked = true;
        let occupant = blocker.map(|(owner, kind)| {
            let id = unit(&mut game, owner, kind, to);
            game.units.get_mut(id).unwrap().embarked = kind == "medic";
            id
        });
        refresh_visibility(&rules, &mut game);
        let rng = game.rng.clone();
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let attack = EngineCommand::Attack {
            attacker,
            target: AttackTarget::Unit(target),
            mode: AttackMode::Melee,
        };
        assert!(sim.player_view().unwrap().allows(&attack).unwrap());
        let report = sim.execute(actor, attack).unwrap();
        assert_eq!(sim.game.rng, rng);
        assert_eq!(
            report.events.first().map(String::as_str),
            Some(if captured {
                "civilian captured"
            } else {
                "hostile civilian removed because the replacement could not be placed"
            })
        );
        let galley = sim.game.units.get(attacker).unwrap();
        assert!(!galley.fortified);
        assert_eq!(galley.fortified_turns, 0);
        assert_eq!(galley.attacks_remaining, 1);
        assert_eq!(galley.plot, if advance { to } else { from });
        assert_eq!(
            galley.movement,
            MovementPoints::from_whole(if advance { 3 } else { 4 })
        );
        assert!(!sim.game.units.contains(target));
        assert_eq!(
            sim.game.units.iter().any(|(_, u)| u.owner == actor
                && u.kind == "builder"
                && u.plot == to
                && u.embarked),
            captured
        );
        if let Some(occupant) = occupant {
            let unit = sim.game.units.get(occupant).unwrap();
            assert_eq!(unit.plot, to);
            assert_eq!(unit.hp, 100);
        }
    }
}

#[test]
fn direct_melee_uses_current_plot_entry_order_for_equal_strength_defenders() {
    use c6_sim::{
        action_space::ActionFamily,
        engine::{AttackMode, AttackTarget},
    };

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let spare = game
        .board
        .neighbors(to)
        .into_iter()
        .find(|&p| game.board.distance(from, p) == Some(2))
        .unwrap();
    for plot in [from, to, spare] {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    game.players
        .get_mut(defender)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    let attacker = unit(&mut game, actor.0, "galley", from);
    let support = unit(&mut game, defender.0, "medic", to);
    let civilian = unit(&mut game, defender.0, "builder", to);
    for id in [support, civilian] {
        game.units.get_mut(id).unwrap().embarked = true;
    }
    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let attack = |id| EngineCommand::Attack {
        attacker,
        target: AttackTarget::Unit(id),
        mode: AttackMode::Melee,
    };
    let verify = |sim: &Simulator, selected, other| {
        let view = sim.player_view().unwrap();
        let targets: Vec<_> = view
            .attack_options(attacker)
            .into_iter()
            .flat_map(|family| match family.choices {
                ActionFamily::Attack(options) => options.targets,
                _ => vec![],
            })
            .collect();
        assert_eq!(targets, [AttackTarget::Plot(to)]);
        assert!(view.allows(&attack(selected)).unwrap());
        assert!(sim.validate(actor, &attack(selected)).is_ok());
        assert!(!view.allows(&attack(other)).unwrap());
        assert!(sim.validate(actor, &attack(other)).is_err());
    };
    verify(&sim, support, civilian);

    sim.game.active_player = defender;
    for to in [spare, to] {
        sim.execute(defender, EngineCommand::MoveUnit { unit: support, to })
            .unwrap();
    }
    sim.game.active_player = actor;
    sim.game = serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap();
    verify(&sim, civilian, support);

    let rng = sim.game.rng.clone();
    sim.execute(actor, attack(civilian)).unwrap();
    assert!(!sim.game.units.contains(civilian));
    assert_eq!(sim.game.units.get(support).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(attacker).unwrap().plot, from);
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn a_visible_naval_escort_takes_precedence_over_an_embarked_civilian() {
    use c6_sim::engine::{AttackMode, AttackTarget};

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    for plot in [from, to] {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    let attacker = unit(&mut game, actor.0, "galley", from);
    let escort = unit(&mut game, 1, "galley", to);
    let civilian = unit(&mut game, 1, "builder", to);
    game.units.get_mut(escort).unwrap().hp = 1;
    game.units.get_mut(civilian).unwrap().embarked = true;
    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let attack = |unit| EngineCommand::Attack {
        attacker,
        target: AttackTarget::Unit(unit),
        mode: AttackMode::Melee,
    };
    let view = sim.player_view().unwrap();
    assert!(view.civilian_capture_options(attacker).is_empty());
    assert!(!view.allows(&attack(civilian)).unwrap());
    assert!(sim.validate(actor, &attack(civilian)).is_err());
    assert!(
        sim.validate(actor, &EngineCommand::MoveUnit { unit: attacker, to })
            .is_err()
    );
    assert!(view.allows(&attack(escort)).unwrap());
    sim.execute(actor, attack(escort)).unwrap();
    assert_eq!(sim.game.units.get(attacker).unwrap().plot, to);
    assert!(!sim.game.units.contains(escort));
    assert!(!sim.game.units.contains(civilian));
    assert!(
        sim.game
            .units
            .iter()
            .any(|(_, u)| u.owner == actor && u.kind == "builder" && u.plot == to && u.embarked)
    );
}

#[test]
fn stock_escort_capture_respects_the_formation_civilian_slot() {
    for (escort_kind, captures) in [("battering_ram", true), ("builder", false)] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        game.board.clear_rivers();
        let mover = unit(&mut game, actor.0, "warrior", from);
        let escort = unit(&mut game, actor.0, escort_kind, from);
        let target = unit(&mut game, 1, "settler", to);
        refresh_visibility(&rules, &mut game);
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        execute(
            &mut sim,
            Command::LinkEscort {
                military: mover,
                civilian: escort,
            },
        );
        let capture = EngineCommand::System(SystemCommand::Tactics(Command::CaptureCivilian {
            unit: mover,
            target,
        }));
        assert!(sim.player_view().unwrap().allows(&capture).unwrap());
        let route = |unit| EngineCommand::MoveTo {
            unit,
            destination: to,
        };
        // The Warrior initiates direct melee. Issuing the route to its companion
        // instead lets the formation capture through ordinary movement.
        for (command, creates_replacement) in [
            (capture, captures),
            (route(mover), false),
            (route(escort), captures),
        ] {
            let mut result = Simulator {
                rules: sim.rules.clone(),
                game: sim.game.clone(),
            };
            result.execute(actor, command).unwrap();
            assert_eq!(result.game.units.get(mover).unwrap().plot, to);
            assert_eq!(result.game.units.get(escort).unwrap().plot, to);
            assert_eq!(tactics::escort(&result.game, escort), Some(mover));
            assert!(!result.game.units.contains(target));
            let replacement = result
                .game
                .units
                .iter()
                .find(|(_, u)| u.owner == actor && u.plot == to && u.kind == "settler");
            assert_eq!(replacement.is_some(), creates_replacement);
            if let Some((replacement, _)) = replacement {
                assert_eq!(tactics::escort(&result.game, replacement), None);
            }
        }
    }
}

#[test]
fn blocked_stock_capture_replacement_keeps_the_captors_move() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    game.board.clear_rivers();
    game.systems.geography.river_names.clear();
    let mover = unit(&mut game, actor.0, "warrior", from);
    let occupant = unit(&mut game, actor.0, "builder", to);
    let target = unit(&mut game, 1, "settler", to);
    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let report = sim
        .execute(
            actor,
            EngineCommand::System(SystemCommand::Tactics(Command::CaptureCivilian {
                unit: mover,
                target,
            })),
        )
        .unwrap();
    assert_eq!(sim.game.units.get(mover).unwrap().plot, to);
    assert_eq!(
        sim.game.units.get(mover).unwrap().movement,
        c6_sim::MovementPoints::from_whole(3)
    );
    assert!(!sim.game.units.contains(target));
    assert!(sim.game.units.contains(occupant));
    assert!(!sim.game.units.iter().any(|(_, u)| u.kind == "settler"));
    assert!(
        !report
            .events
            .iter()
            .any(|event| event == "civilian captured")
    );
    let snapshot = sim.snapshot_json().unwrap();
    Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
}

#[test]
fn builder_capture_and_recapture_create_fresh_units_for_each_captor() {
    for (initial_charges, original_recaptures) in [(0, true), (1, false)] {
        let (rules, mut game) = fixture();
        let captor = PlayerId(0);
        let original = PlayerId(1);
        let recapturing_player = if original_recaptures {
            original
        } else {
            let third = game.players.get(original).unwrap().clone();
            game.players.insert(third)
        };
        let player = game.players.get_mut(captor).unwrap();
        player.civilization = "china".into();
        player.leader = "qin_shi_huang".into();
        player.technologies.insert("sailing".into());
        game.diplomacy
            .relation_mut(captor, recapturing_player)
            .at_war = true;

        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        let captor_ship = unit(&mut game, captor.0, "galley", from);
        let victim = unit(&mut game, original.0, "builder", to);
        unit(&mut game, original.0, "warrior", PlotId(100));
        for plot in [from, to] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        let religion = game.world.religions.insert(Religion {
            founder: original,
            name: "Test religion".into(),
            ..Religion::default()
        });
        let builder = game.units.get_mut(victim).unwrap();
        builder.hp = 47;
        builder.embarked = true;
        builder.religion = Some(religion);
        builder.religious_strength = 35;
        builder.charges = initial_charges;
        builder.promotion_ready = true;
        builder.promotions.insert("battlecry".into());
        builder.training_movement_bonus = 3;
        builder.standing_order = StandingOrder::MoveTo {
            destination: from,
            allow_attack: false,
        };
        game.systems.tactics.promotion_levels.insert(victim, 2);
        game.systems.tactics.free_promotions.insert(victim, 1);
        refresh_visibility(&rules, &mut game);

        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let expected_charges = if initial_charges > 0 {
            initial_charges
        } else {
            sim.rules.units["builder"].charges + 1
        };
        let assert_replacement = |sim: &Simulator, old: UnitId, owner, previous_owner| {
            assert!(!sim.game.units.contains(old));
            assert!(!sim.game.systems.tactics.civilian_origins.contains_key(&old));
            assert!(!sim.game.systems.tactics.promotion_levels.contains_key(&old));
            assert!(!sim.game.systems.tactics.free_promotions.contains_key(&old));
            assert!(
                !sim.game
                    .players
                    .get(previous_owner)
                    .unwrap()
                    .units
                    .contains(&old)
            );
            let (id, builder) = sim
                .game
                .units
                .iter()
                .find(|(_, unit)| unit.owner == owner && unit.kind == "builder" && unit.plot == to)
                .unwrap();
            assert!(sim.game.players.get(owner).unwrap().units.contains(&id));
            assert_eq!(
                sim.game.systems.tactics.civilian_origins[&id],
                previous_owner
            );
            assert_eq!(builder.hp, 47);
            assert!(builder.embarked);
            assert_eq!(builder.religion, Some(religion));
            assert_eq!(builder.religious_strength, 35);
            assert_eq!(builder.charges, expected_charges);
            assert!(builder.movement.is_empty());
            assert_eq!(builder.attacks_remaining, 0);
            assert_eq!(builder.activity, UnitActivity::Active);
            assert_eq!(builder.recovery_eligible, Some(false));
            assert_eq!(builder.standing_order, StandingOrder::None);
            assert_eq!(builder.experience, 0);
            assert_eq!(builder.training_movement_bonus, 0);
            assert!(!builder.promotion_ready);
            assert!(builder.promotions.is_empty());
            assert_eq!(tactics::promotion_level(&sim.game, id), 0);
            let move_back = EngineCommand::MoveUnit { unit: id, to: from };
            assert!(sim.validate(owner, &move_back).is_err());
            sim.validate(
                owner,
                &EngineCommand::ChooseResearch {
                    technology: "pottery".into(),
                },
            )
            .unwrap();
            id
        };
        let capture = EngineCommand::System(SystemCommand::Tactics(Command::CaptureCivilian {
            unit: captor_ship,
            target: victim,
        }));
        let report = sim.execute(captor, capture).unwrap();
        assert!(
            report
                .events
                .iter()
                .any(|event| event == "civilian captured")
        );
        let first = assert_replacement(&sim, victim, captor, original);

        sim.game.units.get_mut(captor_ship).unwrap().plot = PlotId(150);
        sim.game.board.get_mut(PlotId(150)).unwrap().terrain = Terrain::Coast;
        let recapturing_ship = unit(&mut sim.game, recapturing_player.0, "galley", from);
        sim.game.active_player = recapturing_player;
        refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(
            recapturing_player,
            EngineCommand::MoveUnit {
                unit: recapturing_ship,
                to,
            },
        )
        .unwrap();
        assert_replacement(&sim, first, recapturing_player, captor);
    }
}

#[test]
fn embarked_capture_uses_the_previous_owners_live_unit_type_unlock() {
    for (kind, technology, allowed) in [
        ("builder", "sailing", true),
        ("settler", "sailing", false),
        ("settler", "shipbuilding", true),
    ] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let previous = PlayerId(1);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        for plot in [from, to] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        let rival = game.players.get_mut(previous).unwrap();
        rival.technologies.insert(technology.into());
        rival.technologies.insert("cartography".into());
        let mover = unit(&mut game, actor.0, "galley", from);
        let victim = unit(&mut game, previous.0, kind, to);
        game.units.get_mut(victim).unwrap().embarked = true;
        if kind == "settler" {
            unit(&mut game, previous.0, "settler", PlotId(150));
        }
        refresh_visibility(&rules, &mut game);
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        sim.execute(actor, EngineCommand::MoveUnit { unit: mover, to })
            .unwrap();
        let replacement = sim
            .game
            .units
            .iter()
            .find_map(|(id, u)| (u.owner == actor && u.kind == kind).then_some(id));
        assert_eq!(replacement.is_some(), allowed);
        assert!(!sim.game.units.contains(victim));
        assert_eq!(sim.game.units.get(mover).unwrap().plot, to);
        if let Some(replacement) = replacement {
            assert_eq!(
                sim.game.systems.tactics.civilian_origins[&replacement],
                previous
            );
            let capabilities = |sim: &Simulator| {
                c6_sim::query::movement_capabilities(&sim.rules, &sim.game, replacement).unwrap()
            };
            assert!(capabilities(&sim).can_embark);
            assert!(!capabilities(&sim).can_enter_ocean);
            let shore = sim
                .game
                .board
                .neighbors(to)
                .into_iter()
                .find(|&plot| plot != from)
                .unwrap();
            sim.game.units.get_mut(replacement).unwrap().movement =
                c6_sim::MovementPoints::from_whole(4);
            sim.execute(
                actor,
                EngineCommand::MoveUnit {
                    unit: replacement,
                    to: shore,
                },
            )
            .unwrap();
            assert!(!sim.game.units.get(replacement).unwrap().embarked);
            sim.game.units.get_mut(replacement).unwrap().movement =
                c6_sim::MovementPoints::from_whole(4);
            let reembark = EngineCommand::MoveUnit {
                unit: replacement,
                to,
            };
            assert!(sim.player_view().unwrap().allows(&reembark).unwrap());
            assert!(sim.validate(actor, &reembark).is_ok());
            sim.game
                .players
                .get_mut(previous)
                .unwrap()
                .technologies
                .remove(technology);
            assert!(!capabilities(&sim).can_embark);
            assert!(!sim.player_view().unwrap().allows(&reembark).unwrap());
            assert!(sim.validate(actor, &reembark).is_err());
        }
    }
}

#[test]
fn naval_capture_fails_to_place_a_replacement_without_its_own_ocean_access() {
    use c6_sim::culture::EmpireBonusKind;

    for cartography in [false, true] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let rival = PlayerId(1);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        game.board.get_mut(from).unwrap().terrain = Terrain::Coast;
        game.board.get_mut(to).unwrap().terrain = Terrain::Ocean;
        game.systems
            .culture
            .people_effects
            .empire
            .entry(actor)
            .or_default()
            .insert(EmpireBonusKind::NavalOcean, 1);
        let previous_owner = game.players.get_mut(rival).unwrap();
        previous_owner.technologies.insert("sailing".into());
        previous_owner.technologies.insert("cartography".into());
        if cartography {
            game.players
                .get_mut(actor)
                .unwrap()
                .technologies
                .insert("cartography".into());
        }
        let mover = unit(&mut game, actor.0, "galley", from);
        let victim = unit(&mut game, rival.0, "builder", to);
        game.units.get_mut(victim).unwrap().embarked = true;
        refresh_visibility(&rules, &mut game);
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        sim.execute(actor, EngineCommand::MoveUnit { unit: mover, to })
            .unwrap();
        assert_eq!(sim.game.units.get(mover).unwrap().plot, to);
        assert!(!sim.game.units.contains(victim));
        assert_eq!(
            sim.game.units.iter().any(|(_, u)| u.kind == "builder"),
            cartography
        );
    }
}

#[test]
fn engine_attack_replay_and_queries_preserve_independent_rng() {
    let (r, mut g) = fixture();
    let to = g.board.neighbors(PlotId(0))[0];
    let attacker = unit(&mut g, 0, "archer", PlotId(0));
    let defender = unit(&mut g, 1, "warrior", to);
    g.units
        .get_mut(attacker)
        .unwrap()
        .promotions
        .insert("volley".into());
    refresh_visibility(&r, &mut g);
    let mut a = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let mut b = Simulator {
        rules: a.rules.clone(),
        game: a.game.clone(),
    };
    let before = a.game.rng.clone();
    let view = a.player_view().unwrap();
    assert!(!view.attack_options(attacker).is_empty());
    assert_eq!(before, a.game.rng);
    let command = EngineCommand::Attack {
        mode: c6_sim::engine::AttackMode::Ranged,
        attacker,
        target: c6_sim::engine::AttackTarget::Unit(defender),
    };
    a.execute(PlayerId(0), command.clone()).unwrap();
    b.execute(PlayerId(0), command).unwrap();
    assert_eq!(a.snapshot_json().unwrap(), b.snapshot_json().unwrap());
    assert_eq!(a.game.units.get(attacker).unwrap().experience, 999);
    assert_eq!(a.game.units.get(defender).unwrap().experience, 999);
    assert_eq!(a.game.rng.policy, before.policy);
    assert_eq!(a.game.rng.map, before.map);
    assert_ne!(a.game.rng.gameplay, before.gameplay);
}

#[test]
fn air_promotions_change_only_applicable_strikes_and_replay() {
    use c6_sim::air::{Aircraft, Base, Command as AirCommand, Target};
    let (r, mut g) = fixture();
    let city = g.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(0),
        hp: 200,
        population: 1,
        territory: [PlotId(0)].into(),
        ..Default::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().cities.push(city);
    g.board.get_mut(PlotId(0)).unwrap().city = Some(city);
    g.board.get_mut(PlotId(0)).unwrap().owner = Some(PlayerId(0));
    let id = unit(&mut g, 0, "fighter", PlotId(0));
    g.systems.air.aircraft.insert(
        id,
        Aircraft {
            base: Base::City(city),
            patrol: None,
        },
    );
    let to = g.board.neighbors(PlotId(0))[0];
    let enemy = unit(&mut g, 1, "mechanized_infantry", to);
    let mut base = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let mut promoted = Simulator {
        rules: base.rules.clone(),
        game: base.game.clone(),
    };
    promoted
        .game
        .units
        .get_mut(id)
        .unwrap()
        .promotions
        .insert("strafe".into());
    let action = EngineCommand::System(SystemCommand::Air(AirCommand::Strike {
        unit: id,
        target: Target::Unit(enemy),
    }));
    base.execute(PlayerId(0), action.clone()).unwrap();
    promoted.execute(PlayerId(0), action).unwrap();
    let hp = |s: &Simulator| s.game.units.get(enemy).map_or(0, |u| u.hp);
    assert!(hp(&promoted) < hp(&base));
    assert_eq!(base.game.rng, promoted.game.rng);
}
#[test]
fn gdr_automatic_tech_effects_require_the_owner_technology() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, "giant_death_robot", PlotId(0));
    let to = g.board.neighbors(PlotId(0))[0];
    let enemy = unit(&mut g, 1, "warrior", to);
    let ctx = CombatContext {
        opponent: Some(c6_sim::engine::AttackTarget::City(CityId(999))),
        attacking: true,
        method: AttackMethod::Ranged,
        from: PlotId(0),
        to,
    };
    assert_eq!(tactics::combat_modifier(&r, &g, id, &ctx), 0);
    g.players
        .get_mut(PlayerId(1))
        .unwrap()
        .technologies
        .insert("advanced_power_cells".into());
    assert_eq!(tactics::combat_modifier(&r, &g, id, &ctx), 0);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .extend([
            "advanced_power_cells".into(),
            "smart_materials".into(),
            "cybernetics".into(),
        ]);
    assert_eq!(tactics::combat_modifier(&r, &g, id, &ctx), 30);
    assert_eq!(tactics::movement_bonus(&r, &g, id), 3);
    assert_eq!(
        tactics::combat_modifier(
            &r,
            &g,
            id,
            &CombatContext {
                opponent: Some(c6_sim::engine::AttackTarget::Unit(enemy)),
                attacking: false,
                ..ctx
            }
        ),
        10
    );
    assert!(tactics::promotion_choices(&r, g.units.get(id).unwrap()).is_empty());
}

#[test]
fn captured_city_raze_removes_entities_and_roundtrips_snapshot() {
    let (r, mut g) = fixture();
    g.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Domination),
    );
    let plot = g.board.neighbors(PlotId(0))[0];
    let city = g.cities.insert(City {
        owner: PlayerId(1),
        founder: PlayerId(1),
        plot,
        hp: 1,
        population: 2,
        territory: [plot].into(),
        ..Default::default()
    });
    let district = g.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    let buildings = &mut g.districts.get_mut(district).unwrap().buildings;
    buildings.install("monument".into());
    buildings.set_pillaged("monument", true);
    g.cities.get_mut(city).unwrap().districts.push(district);
    g.players.get_mut(PlayerId(1)).unwrap().cities.push(city);
    let tile = g.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.owner = Some(PlayerId(1));
    tile.district = Some(district);
    let id = unit(&mut g, 0, "warrior", PlotId(0));
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    s.execute(
        PlayerId(0),
        EngineCommand::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker: id,
            target: c6_sim::engine::AttackTarget::City(city),
        },
    )
    .unwrap();
    assert_eq!(s.game.cities.get(city).unwrap().owner, PlayerId(0));
    assert!(
        s.game
            .districts
            .get(district)
            .unwrap()
            .buildings
            .is_pillaged("monument")
    );
    assert!(s.game.systems.pending_captures.contains_key(&city));
    s.execute(
        PlayerId(0),
        EngineCommand::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: c6_sim::systems::CaptureDisposition::Raze,
        }),
    )
    .unwrap();
    assert!(!s.game.cities.contains(city));
    assert!(!s.game.districts.contains(district));
    assert!(s.game.board.get(plot).unwrap().city.is_none());
    assert!(s.game.board.get(plot).unwrap().district.is_none());
    assert!(
        !s.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .cities
            .contains(&city)
    );
    assert!(!s.game.systems.pending_captures.contains_key(&city));
    let json = s.snapshot_json().unwrap();
    Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
}
#[test]
fn siege_without_expert_crew_can_fire_before_moving() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, "catapult", PlotId(0));
    let movement = c6_sim::MovementPoints::from_whole(r.units["catapult"].movement);
    g.units.get_mut(id).unwrap().movement = movement;
    assert!(tactics::can_attack_after_moving(&r, &g, id));
    g.units.get_mut(id).unwrap().movement = movement.spend(c6_sim::MovementPoints::ONE);
    assert!(!tactics::can_attack_after_moving(&r, &g, id));
    g.units
        .get_mut(id)
        .unwrap()
        .promotions
        .insert("expert_crew".into());
    assert!(tactics::can_attack_after_moving(&r, &g, id));
}

#[test]
fn tactical_queries_preserve_conditional_targets_and_gate_owned_choices() {
    use c6_sim::player_view::{TacticalAvailability, TacticalTarget};
    let (r, mut g) = fixture();
    let actor = PlayerId(0);
    g.players.get_mut(actor).unwrap().met.insert(PlayerId(1));
    let military = unit(&mut g, 0, "warrior", PlotId(0));
    let repairer = unit(&mut g, 0, "builder", PlotId(0));
    let enemy = unit(&mut g, 1, "settler", PlotId(1));
    g.units.get_mut(military).unwrap().experience = 0;
    g.board.get_mut(PlotId(0)).unwrap().owner = Some(actor);
    g.board.get_mut(PlotId(0)).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: true,
    });
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let before = sim.game.rng.clone();
    let view = sim.player_view().unwrap();
    assert!(!view.promotion_options(military).any(|p| p == "battlecry"));
    let repair = EngineCommand::System(SystemCommand::Tactics(Command::Repair {
        unit: repairer,
        target: PillageTarget::Improvement,
    }));
    assert!(view.tactical_options(repairer).iter().any(|family| {
        family.availability == Availability::Known && family.choices.contains(&repair)
    }));
    assert_eq!(
        view.civilian_capture_options(military),
        [TacticalTarget {
            target: enemy,
            availability: TacticalAvailability::Conditional,
        }]
    );
    assert_eq!(before, sim.game.rng);
    tactics::grant_free_promotion(&sim.rules, &mut sim.game, military, 1).unwrap();
    assert!(
        sim.player_view()
            .unwrap()
            .promotion_options(military)
            .any(|p| p == "battlecry")
    );
}

#[test]
fn formation_combines_raw_experience_and_level_and_retains_actor_state() {
    let (mut r, mut g) = fixture();
    let survivor = unit(&mut g, 0, "warrior", PlotId(0));
    let consumed = unit(&mut g, 0, "warrior", PlotId(1));
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .insert("nationalism".into());
    configuration_fixture::repair_state(&mut r, &mut g, PlayerId(0));
    {
        let a = g.units.get_mut(survivor).unwrap();
        a.hp = 20;
        a.experience = 120;
        a.promotion_ready = true;
        a.training_experience_percent = 50;
        a.training_movement_bonus = 1;
        a.attacks_remaining = 2;
        a.movement_start = Some(c6_sim::MovementPoints::from_whole(3));
        a.standing_order = StandingOrder::Alert;
        a.recovery_eligible = Some(true);
        a.fortified = true;
        a.fortified_turns = 2;
        a.promotions.insert("battlecry".into());
        a.permanent_abilities
            .insert(PermanentUnitAbility::HimeriosExperience, 25);
        a.permanent_abilities
            .insert(PermanentUnitAbility::StableExperience, 25);
    }
    {
        let b = g.units.get_mut(consumed).unwrap();
        b.hp = 81;
        b.experience = 30;
        b.training_experience_percent = 75;
        b.training_movement_bonus = 2;
        b.attacks_remaining = 0;
        b.activity = UnitActivity::Attacked;
        b.promotions
            .extend(["tortoise".into(), "amphibious".into()]);
        b.permanent_abilities.extend([
            (PermanentUnitAbility::HimeriosExperience, 50),
            (PermanentUnitAbility::TimurExperience, 75),
            (PermanentUnitAbility::OrduExperience, 50),
        ]);
    }
    g.systems
        .culture
        .people_effects
        .unit_experience_percent
        .insert(consumed, 75);
    g.systems
        .culture
        .people_effects
        .unit_movement
        .insert(survivor, 1);
    g.systems
        .culture
        .people_effects
        .unit_movement
        .insert(consumed, 2);
    g.systems
        .civilization
        .units
        .entry(consumed)
        .or_default()
        .permanent_strength = 7;
    tactics::grant_free_promotion(&r, &mut g, survivor, 1).unwrap();
    tactics::grant_free_promotion(&r, &mut g, consumed, 2).unwrap();
    let rng = g.rng.clone();
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let actor = PlayerId(0);
    let command = EngineCommand::System(SystemCommand::Tactics(Command::FormFormation {
        unit: survivor,
        other: consumed,
    }));
    let round = s.game.turn;
    s.validate(actor, &command).unwrap();
    let report = s.execute(actor, command).unwrap();
    assert_eq!(report.events, ["tactical action completed"]);
    assert!(report.movement.is_none());
    assert_eq!(report.next_player, Some(actor));
    assert_eq!(report.round, round);
    assert!(!s.game.units.contains(consumed));
    assert_eq!(s.game.players.get(actor).unwrap().units, [survivor]);
    assert_eq!(tactics::free_promotion_count(&s.game, survivor), 1);
    assert_eq!(tactics::free_promotion_count(&s.game, consumed), 0);
    let merged = s.game.units.get(survivor).unwrap();
    assert_eq!(
        (
            merged.hp,
            merged.experience,
            merged.training_experience_percent
        ),
        (51, 90, 50)
    );
    assert_eq!(merged.training_movement_bonus, 1);
    assert_eq!(merged.training_experience_bonus(), 100);
    assert!(!merged.promotion_ready);
    assert_eq!(
        merged.permanent_abilities[&PermanentUnitAbility::TimurExperience],
        25
    );
    assert_eq!(merged.activity, UnitActivity::Idle);
    assert_eq!(merged.attacks_remaining, 2);
    assert_eq!(merged.movement, c6_sim::MovementPoints::ZERO);
    assert_eq!(
        merged.movement_start,
        Some(c6_sim::MovementPoints::from_whole(3))
    );
    assert_eq!(merged.standing_order, StandingOrder::Alert);
    assert_eq!(merged.recovery_eligible, Some(true));
    assert!(merged.fortified);
    assert_eq!(merged.fortified_turns, 2);
    assert_eq!(
        merged.promotions,
        ["amphibious", "battlecry", "tortoise"]
            .map(String::from)
            .into()
    );
    assert_eq!(tactics::promotion_level(&s.game, survivor), 2);
    assert_eq!(
        c6_sim::culture::unit_retirement_bonuses(&s.rules, &s.game, survivor).2,
        50
    );
    assert_eq!(
        s.game.systems.culture.people_effects.unit_movement[&survivor],
        1
    );
    assert!(
        !s.game
            .systems
            .culture
            .people_effects
            .unit_experience_percent
            .contains_key(&consumed)
    );
    assert_eq!(
        s.game.systems.civilization.units[&survivor].permanent_strength,
        7
    );
    assert!(!s.game.systems.civilization.units.contains_key(&consumed));
    let merged = s.game.units.get_mut(survivor).unwrap();
    merged.movement = c6_sim::MovementPoints::from_whole(2);
    merged.experience -= 1;
    s.execute(actor, EngineCommand::WakeUnit { unit: survivor })
        .unwrap();
    execute(
        &mut s,
        Command::Promote {
            unit: survivor,
            promotion: "commando".into(),
        },
    );
    assert_eq!(tactics::promotion_level(&s.game, survivor), 3);
    assert_eq!(tactics::free_promotion_count(&s.game, survivor), 0);
    assert_eq!(s.game.units.get(survivor).unwrap().promotions.len(), 4);
    assert_eq!(
        serde_json::to_string(&rng).unwrap(),
        serde_json::to_string(&s.game.rng).unwrap()
    );
    tactics::validate_state(&s.rules, &s.game).unwrap();
}

#[test]
fn formation_inherits_timurs_experience_ability_without_his_promotion_credit() {
    use c6_sim::culture::{self, Person, PersonLocation, Target};

    let (r, mut g) = fixture();
    let actor = PlayerId(0);
    let survivor = unit(&mut g, actor.0, "warrior", PlotId(0));
    let plot = g.board.neighbors(PlotId(0))[0];
    let consumed = unit(&mut g, actor.0, "warrior", plot);
    g.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("nationalism".into());
    g.systems.culture.people.push(Person {
        definition: "timur".into(),
        owner: actor,
        charges: 1,
        location: PersonLocation::OnMap {
            embarked: false,
            plot,
            movement: c6_sim::MovementPoints::ONE,
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    let activate = culture::Command::Activate {
        person: 0,
        target: Target::Unit(consumed),
    };
    culture::validate(&r, &g, actor, &activate).unwrap();
    culture::apply(&r, &mut g, actor, activate);
    assert_eq!(tactics::free_promotion_count(&g, consumed), 1);
    assert_eq!(culture::unit_retirement_bonuses(&r, &g, consumed).2, 25);

    let form = Command::FormFormation {
        unit: survivor,
        other: consumed,
    };
    tactics::validate(&r, &g, actor, &form).unwrap();
    tactics::apply(&r, &mut g, actor, form);
    assert_eq!(tactics::free_promotion_count(&g, survivor), 0);
    assert_eq!(culture::unit_retirement_bonuses(&r, &g, survivor).2, 25);
}

#[test]
fn experience_uses_strength_ratio_training_and_city_and_barbarian_boundaries() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, "warrior", PlotId(0));
    g.units.get_mut(id).unwrap().experience = 0;
    let encounter = |enemy_strength, defeated_enemy, opponent| tactics::Experience::Unit {
        own_strength: 20,
        enemy_strength,
        ranged: false,
        initiated: true,
        defeated_enemy,
        opponent,
    };
    let before = g.rng.clone();
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(20, false, PlayerKind::Major)),
        4
    );
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(40, true, PlayerKind::Major)),
        7
    );
    g.units.get_mut(id).unwrap().training_experience_percent = 50;
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(20, false, PlayerKind::Major)),
        6
    );
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(100, true, PlayerKind::Major)),
        8
    );
    assert_eq!(
        tactics::experience_gain(
            &r,
            &g,
            id,
            tactics::Experience::CityAttack {
                reduced_to_zero: true,
                already_zero: false,
                opponent: PlayerKind::Major,
            }
        ),
        15
    );
    assert_eq!(
        tactics::experience_gain(
            &r,
            &g,
            id,
            tactics::Experience::CityAttack {
                reduced_to_zero: false,
                already_zero: true,
                opponent: PlayerKind::Major,
            }
        ),
        0
    );
    g.units.get_mut(id).unwrap().experience = 15;
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(100, true, PlayerKind::Barbarian)),
        0
    );
    g.systems.tactics.promotion_levels.insert(id, 1);
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(100, true, PlayerKind::Barbarian)),
        1
    );
    assert_eq!(
        serde_json::to_string(&before).unwrap(),
        serde_json::to_string(&g.rng).unwrap()
    );
}

#[test]
fn archaeologist_with_authored_builder_capability_cannot_be_captured() {
    let (mut rules, mut game) = fixture();
    rules.units.get_mut("archaeologist").unwrap().can_improve = true;
    let actor = PlayerId(0);
    let attacker = unit(&mut game, actor.0, "warrior", PlotId(0));
    let victim = unit(&mut game, 1, "archaeologist", PlotId(1));
    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let capture = EngineCommand::System(SystemCommand::Tactics(Command::CaptureCivilian {
        unit: attacker,
        target: victim,
    }));
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&capture).unwrap());
    assert!(view.civilian_capture_options(attacker).is_empty());
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, capture).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn hostile_movement_destroys_support_and_nontransferable_civilians_without_capture_bypass() {
    for kind in [
        "battering_ram",
        "naturalist",
        "archaeologist",
        "rock_band",
        "great_prophet",
    ] {
        let (r, mut g) = fixture();
        let attacker = unit(&mut g, 0, "warrior", PlotId(0));
        let target = unit(&mut g, 1, kind, PlotId(1));
        c6_sim::visibility::refresh_visibility(&r, &mut g);
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        let before = serde_json::to_string(&s.game).unwrap();
        assert!(
            s.execute(
                PlayerId(0),
                EngineCommand::System(SystemCommand::Tactics(Command::CaptureCivilian {
                    unit: attacker,
                    target
                }))
            )
            .is_err(),
            "{kind} must not transfer through CaptureCivilian"
        );
        assert_eq!(before, serde_json::to_string(&s.game).unwrap());
        s.execute(
            PlayerId(0),
            EngineCommand::MoveUnit {
                unit: attacker,
                to: PlotId(1),
            },
        )
        .unwrap();
        assert_eq!(s.game.units.get(attacker).unwrap().plot, PlotId(1));
        assert!(
            !s.game.units.contains(target),
            "{kind} remains after hostile entry"
        );
        assert!(
            !s.game
                .players
                .get(PlayerId(1))
                .unwrap()
                .units
                .contains(&target)
        );
        tactics::validate_state(&s.rules, &s.game).unwrap();
    }
}

#[test]
fn protected_support_cannot_bypass_the_defending_military_unit() {
    let (r, mut g) = fixture();
    let attacker = unit(&mut g, 0, "warrior", PlotId(0));
    let support = unit(&mut g, 1, "battering_ram", PlotId(1));
    unit(&mut g, 1, "warrior", PlotId(1));
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = serde_json::to_string(&s.game).unwrap();
    assert!(
        s.execute(
            PlayerId(0),
            EngineCommand::Attack {
                mode: c6_sim::engine::AttackMode::Melee,
                attacker,
                target: c6_sim::engine::AttackTarget::Unit(support)
            }
        )
        .is_err()
    );
    assert_eq!(before, serde_json::to_string(&s.game).unwrap());
}
