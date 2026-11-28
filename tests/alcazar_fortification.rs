use c6_sim::model::ImprovementKind;
use c6_sim::research::membership::TechnologyId;
use c6_sim::tactics::PromotionId;
use c6_sim::{
    content::stock_ruleset,
    diplomacy::{self, CityState, CityStateCategory, CityStateIdentity},
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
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
fn unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind,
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
fn improvement(game: &mut Game, plot: PlotId, kind: ImprovementKind) {
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind,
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
            identity: CityStateIdentity::Granada,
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
fn checked_stock_move_stores_destination_fortification_even_for_civilians() {
    let (rules, game) = fixture();
    let rules = Arc::new(rules);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    for (kind, pillaged, expected) in [
        (ImprovementKind::Fort, false, 2),
        (ImprovementKind::RomanFort, false, 2),
        (ImprovementKind::Pa, false, 2),
        (ImprovementKind::GreatWall, false, 2),
        (ImprovementKind::Alcazar, false, 2),
        (ImprovementKind::Fort, true, 0),
        (ImprovementKind::Farm, false, 0),
    ] {
        let mut sim = Simulator {
            rules: rules.clone(),
            game: game.clone(),
        };
        let id = unit(&mut sim.game, PlayerId(0), UnitKind::Builder, from);
        let state = sim.game.units.get_mut(id).unwrap();
        state.fortified_turns = 1;
        sim.game.board.get_mut(to).unwrap().improvement = Some(Improvement { kind, pillaged });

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
        let attacker = unit(&mut sim.game, actor, UnitKind::Warrior, from);
        let escort = unit(&mut sim.game, actor, UnitKind::Builder, from);
        let defender = unit(&mut sim.game, PlayerId(1), UnitKind::Warrior, to);
        improvement(&mut sim.game, from, ImprovementKind::Fort);
        sim.game.board.get_mut(to).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Fort,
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

    let mut sim = Simulator { rules, game };
    let rider = unit(&mut sim.game, actor, UnitKind::Horseman, from);
    improvement(&mut sim.game, to, ImprovementKind::Alcazar);
    sim.game.board.get_mut(to).unwrap().owner = Some(PlayerId(1));
    sim.execute(actor, Command::MoveUnit { unit: rider, to })
        .unwrap();
    assert_eq!(
        tactics::fortification_bonus(&sim.rules, &sim.game, rider),
        6
    );
    assert_eq!(diplomacy::special_improvement_defense(&sim.game, to), 4);
    sim.execute(
        actor,
        Command::System(SystemCommand::Tactics(tactics::Command::Pillage {
            unit: rider,
            target: tactics::PillageTarget::Improvement,
        })),
    )
    .unwrap();
    assert_eq!(sim.game.units.get(rider).unwrap().fortified_turns, 2);
    assert_eq!(
        tactics::fortification_bonus(&sim.rules, &sim.game, rider),
        6
    );
    assert_eq!(diplomacy::special_improvement_defense(&sim.game, to), 0);
}

#[test]
fn checked_stock_move_grants_fortification_on_the_wonder_tile() {
    let (rules, game) = fixture();
    let rules = Arc::new(rules);
    let actor = PlayerId(0);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    for (kind, pillaged_wonder, improvement, expected) in [
        (WonderKind::Alhambra, false, None, 2),
        (WonderKind::MontStMichel, false, None, 2),
        (WonderKind::Alhambra, true, None, 2),
        (
            WonderKind::MontStMichel,
            false,
            Some((ImprovementKind::Farm, false)),
            0,
        ),
        (
            WonderKind::Alhambra,
            false,
            Some((ImprovementKind::Fort, true)),
            0,
        ),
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
        tile.wonder = Some(kind);
        tile.improvement = improvement.map(|(kind, pillaged)| Improvement { kind, pillaged });
        sim.game.world.wonders.insert(kind, city);
        if pillaged_wonder {
            sim.game.world.pillaged_wonders.insert(kind);
        }
        let id = unit(&mut sim.game, actor, UnitKind::Warrior, from);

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
    for (kind, worker_kind) in [
        (ImprovementKind::Alcazar, UnitKind::Builder),
        (ImprovementKind::Fort, UnitKind::MilitaryEngineer),
    ] {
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
            .insert(TechnologyId::SiegeTactics);
        let worker = unit(&mut game, actor, worker_kind, plot);
        let warrior = unit(&mut game, actor, UnitKind::Warrior, plot);
        let visitor = unit(&mut game, PlayerId(1), UnitKind::Apostle, plot);
        let neighbor = unit(&mut game, actor, UnitKind::Scout, away);
        game.units.get_mut(warrior).unwrap().fortified_turns = 1;
        game.units.get_mut(neighbor).unwrap().fortified_turns = 1;
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let command = if kind == ImprovementKind::Alcazar {
            Command::ImproveTile {
                builder: worker,
                plot,
                improvement: kind,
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
fn legacy_stock_snapshots_restore_formerly_derived_fortification_once() {
    use c6_sim::ordinary_content::WonderEffect::GrantFortification;

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let intact = PlotId(0);
    let pillaged = PlotId(1);
    let partial = PlotId(2);
    for plot in [intact, pillaged, partial] {
        improvement(&mut game, plot, ImprovementKind::Fort);
    }
    game.board
        .get_mut(pillaged)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    let intact_unit = unit(&mut game, actor, UnitKind::Warrior, intact);
    let pillaged_unit = unit(&mut game, actor, UnitKind::Warrior, pillaged);
    let partial_unit = unit(&mut game, actor, UnitKind::Warrior, partial);
    game.units.get_mut(partial_unit).unwrap().fortified_turns = 1;
    let mut legacy = rules.clone();
    for wonder in [WonderKind::Alhambra, WonderKind::MontStMichel] {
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
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let attacker = unit(&mut game, PlayerId(0), UnitKind::HeavyChariot, from);
    let defender = unit(&mut game, PlayerId(1), UnitKind::Warrior, to);
    game.units
        .get_mut(attacker)
        .unwrap()
        .promotions
        .insert_id(PromotionId::Charge);
    let ctx = tactics::CombatContext {
        attacking: true,
        method: tactics::AttackMethod::Melee,
        opponent: Some(AttackTarget::Unit(defender)),
        from,
        to,
    };
    for (turns, flag, bonus) in [(0, true, 0), (1, false, 10)] {
        let unit = game.units.get_mut(defender).unwrap();
        unit.fortified_turns = turns;
        unit.fortified = flag;
        assert_eq!(
            tactics::combat_modifier(&rules, &game, attacker, &ctx),
            bonus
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
    let id = unit(&mut game, PlayerId(0), UnitKind::Warrior, plot);
    let builder = unit(&mut game, PlayerId(0), UnitKind::Builder, plot);
    improvement(&mut game, plot, ImprovementKind::Alcazar);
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
fn stock_fortifications_read_the_units_stored_fortification() {
    let (rules, mut game) = fixture();
    let id = unit(&mut game, PlayerId(0), UnitKind::Builder, PlotId(0));
    assert!(!rules.units[UnitKind::Builder].can_fortify);
    for kind in [
        ImprovementKind::Fort,
        ImprovementKind::RomanFort,
        ImprovementKind::Pa,
        ImprovementKind::GreatWall,
        ImprovementKind::Alcazar,
    ] {
        assert!(rules.improvements[kind].automatic_fortification, "{kind}");
        improvement(&mut game, PlotId(0), kind);
        game.units.get_mut(id).unwrap().fortified_turns = 0;
        assert_eq!(tactics::fortification_bonus(&rules, &game, id), 0, "{kind}");
        game.units.get_mut(id).unwrap().fortified_turns = 2;
        assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6, "{kind}");
    }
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
    let attacker = unit(&mut game, PlayerId(0), UnitKind::Apostle, PlotId(10));
    let defender = unit(&mut game, PlayerId(1), UnitKind::Apostle, PlotId(11));
    for (id, faith) in [(attacker, first), (defender, second)] {
        let u = game.units.get_mut(id).unwrap();
        u.religion = Some(faith);
        u.religious_strength = 110;
    }
    assert!(!rules.units[UnitKind::Apostle].can_fortify);
    let mut alcazar = game.clone();
    improvement(&mut alcazar, PlotId(11), ImprovementKind::Alcazar);
    alcazar.units.get_mut(defender).unwrap().fortified_turns = 2;
    let command = c6_sim::religion::Command::TheologicalCombat { attacker, defender };
    c6_sim::religion::validate(&rules, &alcazar, PlayerId(0), &command).unwrap();
    c6_sim::religion::apply(&rules, &mut game, PlayerId(0), command.clone());
    c6_sim::religion::apply(&rules, &mut alcazar, PlayerId(0), command);
    assert!(alcazar.units.get(defender).unwrap().hp > game.units.get(defender).unwrap().hp);
    assert!(alcazar.units.get(attacker).unwrap().hp < game.units.get(attacker).unwrap().hp);
    assert_eq!(game.rng, alcazar.rng);
}
