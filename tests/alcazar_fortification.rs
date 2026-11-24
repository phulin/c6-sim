use c6_sim::{
    content::stock_ruleset,
    diplomacy::{self, CityState, CityStateCategory, CityStateIdentity, SuzerainAbility},
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::{ImprovementDef, Ruleset},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game) {
    let rules = stock_ruleset();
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
    game.systems.geography = Default::default();
    game.board.cliff_edges.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.known_cliff_edges.clear();
        p.visible
            .extend((0..game.board.plots.len()).map(|i| PlotId(i as u32)));
    }
    for p in &mut game.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.original_vegetation = OriginalVegetation::Absent;
        p.hills = false;
        p.owner = None;
        p.improvement = None;
    }
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (rules, game)
}
fn unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        charges: 3,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn improvement(game: &mut Game, plot: PlotId, kind: &str) {
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: kind.into(),
        pillaged: false,
    });
}

fn grant_granada_suzerainty(game: &mut Game, actor: PlayerId) -> PlayerId {
    let city_state = game.players.insert(Player {
        alive: true,
        kind: PlayerKind::CityState,
        ..Default::default()
    });
    game.systems.diplomacy.city_states.insert(
        city_state,
        CityState {
            identity: CityStateIdentity::Other("granada".into()),
            category: CityStateCategory::Cultural,
            quests: Default::default(),
        },
    );
    game.players
        .get_mut(actor)
        .unwrap()
        .envoys
        .insert(city_state, 3);
    city_state
}

#[test]
fn entry_fortification_stores_turns_without_starting_a_waiting_order() {
    let (rules, mut game) = fixture();
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let id = unit(&mut game, PlayerId(0), "warrior", from);
    improvement(&mut game, to, "alcazar");
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    assert_eq!(tactics::fortification_bonus(&sim.rules, &sim.game, id), 0);
    let rng = sim.game.rng.clone();
    sim.execute(PlayerId(0), Command::MoveUnit { unit: id, to })
        .unwrap();
    assert_eq!(tactics::fortification_bonus(&sim.rules, &sim.game, id), 6);
    assert_eq!(diplomacy::special_improvement_defense(&sim.game, to), 4);
    assert_eq!(tactics::fort_defense_bonus(&sim.game, to), 0);
    let u = sim.game.units.get(id).unwrap();
    assert_eq!(u.activity, UnitActivity::Active);
    assert!(!u.fortified);
    assert_eq!(u.fortified_turns, 2);
    assert_eq!(u.standing_order, StandingOrder::None);
    assert_eq!(sim.game.rng, rng);
    sim.game.units.get_mut(id).unwrap().activity = UnitActivity::Attacked;
    assert_eq!(tactics::fortification_bonus(&sim.rules, &sim.game, id), 6);
    sim.execute(PlayerId(0), Command::MoveUnit { unit: id, to: from })
        .unwrap();
    assert_eq!(tactics::fortification_bonus(&sim.rules, &sim.game, id), 0);
}

#[test]
fn checked_stock_move_stores_destination_fortification_even_for_civilians() {
    let (rules, game) = fixture();
    let rules = Arc::new(rules);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    for (kind, pillaged, expected) in [
        ("fort", false, 2),
        ("roman_fort", false, 2),
        ("pa", false, 2),
        ("great_wall", false, 2),
        ("alcazar", false, 2),
        ("fort", true, 0),
        ("farm", false, 0),
    ] {
        let mut sim = Simulator {
            rules: rules.clone(),
            game: game.clone(),
        };
        let id = unit(&mut sim.game, PlayerId(0), "builder", from);
        let state = sim.game.units.get_mut(id).unwrap();
        state.fortified_turns = 1;
        sim.game.board.get_mut(to).unwrap().improvement = Some(Improvement {
            kind: kind.into(),
            pillaged,
        });

        sim.execute(PlayerId(0), Command::MoveUnit { unit: id, to })
            .unwrap();

        let state = sim.game.units.get(id).unwrap();
        assert_eq!(state.plot, to, "{kind}");
        assert_eq!(state.fortified_turns, expected, "{kind}");
    }
}

#[test]
fn checked_stock_melee_grants_fortification_only_on_entry_to_an_intact_fort() {
    let (rules, game) = fixture();
    let rules = Arc::new(rules);
    let actor = PlayerId(0);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    for (defender_hp, pillaged, expected_plot, expected_turns) in
        [(100, false, from, 0), (1, true, to, 0), (1, false, to, 2)]
    {
        let mut sim = Simulator {
            rules: rules.clone(),
            game: game.clone(),
        };
        let attacker = unit(&mut sim.game, actor, "warrior", from);
        let escort = unit(&mut sim.game, actor, "builder", from);
        let defender = unit(&mut sim.game, PlayerId(1), "warrior", to);
        improvement(&mut sim.game, from, "fort");
        sim.game.board.get_mut(to).unwrap().improvement = Some(Improvement {
            kind: "fort".into(),
            pillaged,
        });
        sim.game.units.get_mut(defender).unwrap().hp = defender_hp;

        sim.execute(
            actor,
            Command::System(SystemCommand::Tactics(tactics::Command::LinkEscort {
                military: attacker,
                civilian: escort,
            })),
        )
        .unwrap();
        sim.game.units.get_mut(attacker).unwrap().fortified_turns = 2;
        sim.execute(
            actor,
            Command::Attack {
                mode: AttackMode::Melee,
                attacker,
                target: AttackTarget::Unit(defender),
            },
        )
        .unwrap();

        for id in [attacker, escort] {
            let state = sim.game.units.get(id).unwrap();
            assert_eq!(state.plot, expected_plot, "{id:?}");
            assert_eq!(state.fortified_turns, expected_turns, "{id:?}");
            assert!(!state.fortified, "{id:?}");
            assert_eq!(state.standing_order, StandingOrder::None, "{id:?}");
        }
        let state = sim.game.units.get(attacker).unwrap();
        assert_eq!(state.activity, UnitActivity::Attacked);
        assert_eq!(tactics::escort(&sim.game, attacker), Some(escort));
    }
}

#[test]
fn checked_stock_knockback_grants_fortification_to_both_units_that_move() {
    let (mut rules, mut game) = fixture();
    rules.units.get_mut("winged_hussar").unwrap().melee = 55;
    rules.units.get_mut("warrior").unwrap().melee = 40;
    game.board.clear_rivers();
    let actor = PlayerId(0);
    let from = PlotId(50);
    let to = game.board.neighbors(from)[0];
    let attacker = unit(&mut game, actor, "winged_hussar", from);
    let defender = unit(&mut game, PlayerId(1), "warrior", to);
    let retreats: Vec<_> = game
        .board
        .neighbors(to)
        .into_iter()
        .filter(|&plot| game.board.distance(from, plot).unwrap() > 1)
        .collect();
    for plot in std::iter::once(to).chain(retreats.iter().copied()) {
        improvement(&mut game, plot, "fort");
    }
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };

    sim.execute(
        actor,
        Command::Attack {
            mode: AttackMode::Melee,
            attacker,
            target: AttackTarget::Unit(defender),
        },
    )
    .unwrap();

    assert_eq!(sim.game.units.get(attacker).unwrap().plot, to);
    let defender_state = sim.game.units.get(defender).unwrap();
    assert!(retreats.contains(&defender_state.plot));
    for id in [attacker, defender] {
        let state = sim.game.units.get(id).unwrap();
        assert_eq!(state.fortified_turns, 2, "{id:?}");
        assert!(!state.fortified, "{id:?}");
        assert_eq!(state.standing_order, StandingOrder::None, "{id:?}");
    }
}

#[test]
fn checked_stock_move_grants_fortification_on_the_wonder_tile() {
    let (rules, game) = fixture();
    let rules = Arc::new(rules);
    let actor = PlayerId(0);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    for (kind, pillaged_wonder, improvement, expected) in [
        ("alhambra", false, None, 2),
        ("mont_st_michel", false, None, 2),
        ("alhambra", true, None, 2),
        ("mont_st_michel", false, Some(("farm", false)), 0),
        ("alhambra", false, Some(("fort", true)), 0),
    ] {
        let mut sim = Simulator {
            rules: rules.clone(),
            game: game.clone(),
        };
        let city = sim.game.cities.insert(City {
            owner: actor,
            founder: actor,
            plot: from,
            population: 1,
            territory: [from, to].into_iter().collect(),
            ..Default::default()
        });
        sim.game.players.get_mut(actor).unwrap().cities.push(city);
        let center = sim.game.board.get_mut(from).unwrap();
        center.city = Some(city);
        center.owner = Some(actor);
        let tile = sim.game.board.get_mut(to).unwrap();
        tile.owner = Some(actor);
        tile.wonder = Some(kind.into());
        tile.improvement = improvement.map(|(kind, pillaged)| Improvement {
            kind: kind.into(),
            pillaged,
        });
        sim.game.world.wonders.insert(kind.into(), city);
        if pillaged_wonder {
            sim.game.world.pillaged_wonders.insert(kind.into());
        }
        let id = unit(&mut sim.game, actor, "warrior", from);

        sim.execute(actor, Command::MoveUnit { unit: id, to })
            .unwrap();

        let state = sim.game.units.get(id).unwrap();
        assert_eq!(state.plot, to, "{kind}");
        assert_eq!(state.fortified_turns, expected, "{kind}");
        assert!(!state.fortified);
        assert_eq!(state.standing_order, StandingOrder::None);
        sim.execute(actor, Command::MoveUnit { unit: id, to: from })
            .unwrap();
        assert_eq!(sim.game.units.get(id).unwrap().fortified_turns, 0);
    }
}

#[test]
fn checked_stock_build_grants_fortification_to_all_units_on_the_plot() {
    for (kind, worker_kind) in [("alcazar", "builder"), ("fort", "military_engineer")] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let plot = PlotId(0);
        let away = game.board.neighbors(plot)[0];
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.resource = None;
        grant_granada_suzerainty(&mut game, actor);
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert("siege_tactics".into());
        let worker = unit(&mut game, actor, worker_kind, plot);
        let warrior = unit(&mut game, actor, "warrior", plot);
        let visitor = unit(&mut game, PlayerId(1), "apostle", plot);
        let neighbor = unit(&mut game, actor, "scout", away);
        game.units.get_mut(warrior).unwrap().fortified_turns = 1;
        game.units.get_mut(neighbor).unwrap().fortified_turns = 1;
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let command = if kind == "alcazar" {
            Command::ImproveTile {
                builder: worker,
                plot,
                improvement: kind.into(),
            }
        } else {
            Command::System(SystemCommand::Tactics(tactics::Command::Engineer {
                unit: worker,
                work: tactics::EngineerWork::Fort,
            }))
        };

        sim.execute(actor, command).unwrap();

        for occupant in [worker, warrior, visitor] {
            assert_eq!(sim.game.units.get(occupant).unwrap().fortified_turns, 2);
        }
        assert_eq!(sim.game.units.get(neighbor).unwrap().fortified_turns, 1);
    }
}

#[test]
fn checked_stock_pillage_preserves_entry_fortification() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let id = unit(&mut game, actor, "horseman", from);
    improvement(&mut game, to, "alcazar");
    game.board.get_mut(to).unwrap().owner = Some(PlayerId(1));
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(actor, Command::MoveUnit { unit: id, to })
        .unwrap();
    assert_eq!(tactics::fortification_bonus(&sim.rules, &sim.game, id), 6);
    assert_eq!(diplomacy::special_improvement_defense(&sim.game, to), 4);
    sim.execute(
        actor,
        Command::System(SystemCommand::Tactics(tactics::Command::Pillage {
            unit: id,
            target: tactics::PillageTarget::Improvement,
        })),
    )
    .unwrap();
    assert_eq!(sim.game.units.get(id).unwrap().fortified_turns, 2);
    assert_eq!(tactics::fortification_bonus(&sim.rules, &sim.game, id), 6);
    assert_eq!(diplomacy::special_improvement_defense(&sim.game, to), 0);
}

#[test]
fn legacy_stock_snapshots_restore_formerly_derived_fortification_once() {
    use c6_sim::ordinary_content::WonderEffect::GrantFortification;

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let intact = PlotId(0);
    let pillaged = PlotId(1);
    let partial = PlotId(2);
    for plot in [intact, pillaged, partial] {
        improvement(&mut game, plot, "fort");
    }
    game.board
        .get_mut(pillaged)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    let intact_unit = unit(&mut game, actor, "warrior", intact);
    let pillaged_unit = unit(&mut game, actor, "warrior", pillaged);
    let partial_unit = unit(&mut game, actor, "warrior", partial);
    game.units.get_mut(partial_unit).unwrap().fortified_turns = 1;
    let mut legacy = rules.clone();
    for wonder in ["alhambra", "mont_st_michel"] {
        let effect = legacy.wonders.get_mut(wonder).unwrap().effects.pop();
        assert!(matches!(effect, Some(GrantFortification(2))));
    }
    let old_sim = Simulator {
        rules: Arc::new(legacy),
        game,
    };
    let old_snapshot = old_sim.snapshot_json().unwrap();
    let rules = Arc::new(rules);
    let mut loaded = Simulator::from_snapshot_json(rules.clone(), &old_snapshot).unwrap();
    assert_eq!(
        loaded.game.units.get(intact_unit).unwrap().fortified_turns,
        2
    );
    assert_eq!(
        loaded
            .game
            .units
            .get(pillaged_unit)
            .unwrap()
            .fortified_turns,
        0
    );
    assert_eq!(
        loaded.game.units.get(partial_unit).unwrap().fortified_turns,
        2
    );

    loaded
        .game
        .units
        .get_mut(intact_unit)
        .unwrap()
        .fortified_turns = 0;
    let current_snapshot = loaded.snapshot_json().unwrap();
    assert_ne!(current_snapshot, old_snapshot);
    let reloaded = Simulator::from_snapshot_json(rules, &current_snapshot).unwrap();
    assert_eq!(
        reloaded
            .game
            .units
            .get(intact_unit)
            .unwrap()
            .fortified_turns,
        0
    );
    assert_eq!(reloaded.snapshot_json().unwrap(), current_snapshot);
}

#[test]
fn charge_uses_stored_stock_fortification_in_attacking_context() {
    let (rules, mut game) = fixture();
    let mut authored = rules.clone();
    authored.id = "authored-charge".into();
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let attacker = unit(&mut game, PlayerId(0), "heavy_chariot", from);
    let defender = unit(&mut game, PlayerId(1), "warrior", to);
    game.units
        .get_mut(attacker)
        .unwrap()
        .promotions
        .insert("charge".into());
    let ctx = tactics::CombatContext {
        attacking: true,
        method: tactics::AttackMethod::Melee,
        opponent: Some(AttackTarget::Unit(defender)),
        from,
        to,
    };
    for (turns, flag, stock_bonus, authored_bonus) in [(0, true, 0, 10), (1, false, 10, 0)] {
        let unit = game.units.get_mut(defender).unwrap();
        unit.fortified_turns = turns;
        unit.fortified = flag;
        assert_eq!(
            tactics::combat_modifier(&rules, &game, attacker, &ctx),
            stock_bonus
        );
        assert_eq!(
            tactics::combat_modifier(&authored, &game, attacker, &ctx),
            authored_bonus
        );
    }
    for ctx in [
        tactics::CombatContext {
            attacking: false,
            ..ctx
        },
        tactics::CombatContext {
            opponent: None,
            ..ctx
        },
    ] {
        assert_eq!(tactics::combat_modifier(&rules, &game, attacker, &ctx), 0);
    }
}

#[test]
fn stored_fortification_and_improvement_terrain_defense_are_independent() {
    let (rules, mut game) = fixture();
    let plot = PlotId(0);
    game.board.get_mut(plot).unwrap().owner = Some(PlayerId(0));
    let id = unit(&mut game, PlayerId(0), "warrior", plot);
    let builder = unit(&mut game, PlayerId(0), "builder", plot);
    improvement(&mut game, plot, "alcazar");
    for turns in [0, 1, 2] {
        let u = game.units.get_mut(id).unwrap();
        u.fortified = true;
        u.fortified_turns = turns;
        u.standing_order = StandingOrder::Fortify;
        assert_eq!(
            tactics::fortification_bonus(&rules, &game, id),
            3 * i32::from(turns)
        );
    }
    game.units.get_mut(id).unwrap().fortified = false;
    game.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6);
    game.units.get_mut(id).unwrap().fortified_turns = 0;
    assert_eq!(tactics::fortification_bonus(&rules, &game, id), 0);
    assert_eq!(diplomacy::special_improvement_defense(&game, plot), 0);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(PlayerId(0), Command::RepairTile { builder })
        .unwrap();
    assert_eq!(diplomacy::special_improvement_defense(&sim.game, plot), 4);
}

#[test]
fn losing_suzerainty_and_changing_tile_owner_preserve_occupant_benefit() {
    let (rules, mut game) = fixture();
    let cs = grant_granada_suzerainty(&mut game, PlayerId(0));
    assert!(diplomacy::has_suzerain_ability(
        &game,
        PlayerId(0),
        SuzerainAbility::Granada
    ));
    let id = unit(&mut game, PlayerId(0), "warrior", PlotId(0));
    improvement(&mut game, PlotId(0), "alcazar");
    game.units.get_mut(id).unwrap().fortified_turns = 2;
    assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6);
    game.players.get_mut(PlayerId(0)).unwrap().envoys.clear();
    assert!(!diplomacy::has_suzerain_ability(
        &game,
        PlayerId(0),
        SuzerainAbility::Granada
    ));
    for owner in [None, Some(PlayerId(0)), Some(PlayerId(1)), Some(cs)] {
        game.board.get_mut(PlotId(0)).unwrap().owner = owner;
        assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6);
        assert_eq!(diplomacy::special_improvement_defense(&game, PlotId(0)), 4);
    }
}

#[test]
fn authored_definitions_control_automatic_fortification_for_all_occupants() {
    let (mut rules, mut game) = fixture();
    rules.id = "authored-automatic-fortification".into();
    game.ruleset_id = rules.id.clone();
    let id = unit(&mut game, PlayerId(0), "builder", PlotId(0));
    assert!(!rules.units["builder"].can_fortify);
    for kind in ["fort", "roman_fort", "pa", "great_wall", "alcazar"] {
        assert!(rules.improvements[kind].automatic_fortification, "{kind}");
        improvement(&mut game, PlotId(0), kind);
        assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6, "{kind}");
        rules
            .improvements
            .get_mut(kind)
            .unwrap()
            .automatic_fortification = false;
        assert_eq!(tactics::fortification_bonus(&rules, &game, id), 0, "{kind}");
        rules.improvements.remove(kind);
        assert_eq!(tactics::fortification_bonus(&rules, &game, id), 0, "{kind}");
    }
    rules.improvements.insert(
        "custom".into(),
        ImprovementDef {
            automatic_fortification: true,
            ..Default::default()
        },
    );
    improvement(&mut game, PlotId(0), "custom");
    assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6);
    assert_eq!(tactics::fort_defense_bonus(&game, PlotId(0)), 0);
    let mut definition = serde_json::to_value(ImprovementDef::default()).unwrap();
    definition
        .as_object_mut()
        .unwrap()
        .remove("automatic_fortification");
    assert!(
        !serde_json::from_value::<ImprovementDef>(definition)
            .unwrap()
            .automatic_fortification
    );
}

#[test]
fn seeded_military_defense_is_ten_total_and_snapshot_replays_rng() {
    let (rules, mut game) = fixture();
    let target = game.board.neighbors(PlotId(0))[0];
    let attacker = unit(&mut game, PlayerId(0), "archer", PlotId(0));
    let defender = unit(&mut game, PlayerId(1), "warrior", target);
    improvement(&mut game, target, "alcazar");
    let mut flat_only = Simulator {
        rules: Arc::new(rules),
        game: game.clone(),
    };
    game.units.get_mut(defender).unwrap().fortified_turns = 2;
    let mut automatic = Simulator {
        rules: flat_only.rules.clone(),
        game: game.clone(),
    };
    let snapshot = automatic.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(automatic.rules.clone(), &snapshot).unwrap();
    let u = game.units.get_mut(defender).unwrap();
    u.fortified = true;
    u.fortified_turns = 2;
    u.standing_order = StandingOrder::Fortify;
    let mut manually_fortified = Simulator {
        rules: automatic.rules.clone(),
        game,
    };
    let command = Command::Attack {
        mode: AttackMode::Ranged,
        attacker,
        target: AttackTarget::Unit(defender),
    };
    for sim in [
        &mut automatic,
        &mut restored,
        &mut flat_only,
        &mut manually_fortified,
    ] {
        sim.execute(PlayerId(0), command.clone()).unwrap();
    }
    assert!(
        automatic.game.units.get(defender).unwrap().hp
            > flat_only.game.units.get(defender).unwrap().hp
    );
    assert_eq!(
        automatic.game.units.get(defender).unwrap().hp,
        manually_fortified.game.units.get(defender).unwrap().hp
    );
    assert_eq!(
        automatic.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(automatic.game.rng, flat_only.game.rng);
    assert_eq!(automatic.game.rng, manually_fortified.game.rng);
    assert_eq!(
        automatic.game.units.get(defender).unwrap().fortified_turns,
        2
    );
}

#[test]
fn religious_combat_uses_stored_fortification() {
    let (rules, mut game) = fixture();
    let first = game.world.religions.insert(Religion {
        founder: PlayerId(0),
        name: "First".into(),
        ..Default::default()
    });
    let second = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Second".into(),
        ..Default::default()
    });
    let attacker = unit(&mut game, PlayerId(0), "apostle", PlotId(10));
    let defender = unit(&mut game, PlayerId(1), "apostle", PlotId(11));
    for (id, faith) in [(attacker, first), (defender, second)] {
        let u = game.units.get_mut(id).unwrap();
        u.religion = Some(faith);
        u.religious_strength = 110;
    }
    assert!(!rules.units["apostle"].can_fortify);
    let mut alcazar = game.clone();
    improvement(&mut alcazar, PlotId(11), "alcazar");
    alcazar.units.get_mut(defender).unwrap().fortified_turns = 2;
    let command = c6_sim::religion::Command::TheologicalCombat { attacker, defender };
    c6_sim::religion::validate(&rules, &alcazar, PlayerId(0), &command).unwrap();
    c6_sim::religion::apply(&rules, &mut game, PlayerId(0), command.clone());
    c6_sim::religion::apply(&rules, &mut alcazar, PlayerId(0), command);
    assert!(alcazar.units.get(defender).unwrap().hp > game.units.get(defender).unwrap().hp);
    assert!(alcazar.units.get(attacker).unwrap().hp < game.units.get(attacker).unwrap().hp);
    assert_eq!(game.rng, alcazar.rng);
}
