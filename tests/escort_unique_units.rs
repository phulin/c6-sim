use c6_sim::{
    MovementPoints as Mp, Simulator,
    content::stock_ruleset,
    engine::Command,
    ids::*,
    model::*,
    query,
    rules::*,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{self, Command as Tactical},
};
use std::sync::Arc;
fn fixture(water: bool) -> Simulator {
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
    game.systems.npc.villages.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..game.board.plots.len()).map(|i| PlotId(i as u32)));
        p.discovered = p.visible.clone();
        p.technologies
            .extend(["shipbuilding".into(), "cartography".into()]);
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
    for p in &mut game.board.plots {
        p.terrain = if water {
            Terrain::Coast
        } else {
            Terrain::Grassland
        };
        p.feature = None;
        p.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        p.hills = false;
        p.owner = None;
        p.city = None;
        p.district = None;
        p.improvement = None;
        p.road = Default::default();
    }
    Simulator {
        rules: Arc::new(rules),
        game,
    }
}
fn add(s: &mut Simulator, kind: &str, remaining: Mp) -> UnitId {
    let d = &s.rules.units[kind];
    let id = s.game.units.insert(Unit {
        owner: PlayerId(0),
        kind: kind.into(),
        plot: PlotId(0),
        hp: 100,
        movement: remaining,
        movement_start: Some(Mp::from_whole(d.movement)),
        attacks_remaining: 1,
        embarked: d.domain == Domain::Land
            && s.game.board.get(PlotId(0)).unwrap().terrain == Terrain::Coast,
        ..Default::default()
    });
    s.game.players.get_mut(PlayerId(0)).unwrap().units.push(id);
    id
}
fn order(s: &mut Simulator, c: Tactical) {
    s.execute(PlayerId(0), Command::System(SystemCommand::Tactics(c)))
        .unwrap();
}
fn linked(s: &mut Simulator, a: UnitId, b: UnitId) {
    order(
        s,
        Tactical::LinkEscort {
            military: a,
            civilian: b,
        },
    );
}
#[test]
fn keshig_lends_remaining_budget_to_support_and_relinks_without_free_distance() {
    let mut s = fixture(false);
    let k = add(&mut s, "keshig", Mp::from_quarters(13));
    let c = add(&mut s, "battering_ram", Mp::ZERO);
    let rng = s.game.rng.clone();
    linked(&mut s, k, c);
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, c).unwrap().movement,
        Mp::from_whole(4)
    );
    assert_eq!(s.game.units.get(c).unwrap().movement, Mp::from_quarters(13));
    let next = s.game.board.neighbors(PlotId(0))[0];
    s.game.board.get_mut(next).unwrap().hills = true;
    s.execute(PlayerId(0), Command::MoveUnit { unit: c, to: next })
        .unwrap();
    assert_eq!(s.game.units.get(k).unwrap().movement, Mp::from_quarters(5));
    assert_eq!(s.game.units.get(c).unwrap().movement, Mp::from_quarters(5));
    for _ in 0..3 {
        order(&mut s, Tactical::UnlinkEscort { unit: c });
        linked(&mut s, k, c);
        assert_eq!(s.game.units.get(c).unwrap().movement, Mp::from_quarters(5));
    }
    let third = s
        .game
        .board
        .neighbors(next)
        .into_iter()
        .find(|p| *p != PlotId(0))
        .unwrap();
    s.game.board.get_mut(next).unwrap().road = c6_sim::movement::RouteTier::Railroad;
    s.game.board.get_mut(third).unwrap().road = c6_sim::movement::RouteTier::Railroad;
    s.execute(PlayerId(0), Command::MoveUnit { unit: k, to: third })
        .unwrap();
    assert_eq!(s.game.units.get(k).unwrap().movement, Mp::from_quarters(4));
    assert_eq!(s.game.units.get(c).unwrap().movement, Mp::from_quarters(4));
    assert_eq!(s.game.rng, rng);
}
#[test]
fn jong_escorts_embarked_military_and_snapshot_keeps_action_contract() {
    let mut s = fixture(true);
    let j = add(&mut s, "jong", Mp::from_whole(5));
    let c = add(&mut s, "warrior", Mp::ZERO);
    let cmd = Command::System(SystemCommand::Tactics(Tactical::LinkEscort {
        military: j,
        civilian: c,
    }));
    assert!(s.decision().legal_commands.contains(&cmd));
    s.execute(PlayerId(0), cmd).unwrap();
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, c).unwrap().movement,
        Mp::from_whole(5)
    );
    assert_eq!(
        c6_sim::civilization::complete::strength(&s.rules, &s.game, j, None, true, PlotId(0)),
        5
    );
    let blocked = s.game.board.neighbors(PlotId(0))[1];
    s.game.board.get_mut(blocked).unwrap().terrain = Terrain::Grassland;
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let cannot_disembark = Command::MoveUnit {
        unit: c,
        to: blocked,
    };
    assert!(s.validate(PlayerId(0), &cannot_disembark).is_err());
    assert!(!s.decision().legal_commands.contains(&cannot_disembark));
    let json = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    let next = s.game.board.neighbors(PlotId(0))[0];
    let cmd = Command::MoveUnit { unit: c, to: next };
    assert!(s.decision().legal_commands.contains(&cmd));
    s.execute(PlayerId(0), cmd.clone()).unwrap();
    restored.execute(PlayerId(0), cmd).unwrap();
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    order(&mut s, Tactical::UnlinkEscort { unit: j });
    assert_eq!(
        c6_sim::civilization::complete::strength(&s.rules, &s.game, j, None, false, next),
        0
    );
    s.game.systems.tactics.units.entry(j).or_default().formation = 2;
    assert_eq!(
        c6_sim::civilization::complete::strength(&s.rules, &s.game, j, None, false, next),
        0
    );
}
#[test]
fn installed_capabilities_not_unit_names_control_formation() {
    let mut s = fixture(false);
    let r = Arc::make_mut(&mut s.rules);
    let mut custom = r.units["warrior"].clone();
    custom.movement = 6;
    custom.escort_mobility = true;
    custom.escort_strength = 9;
    r.units.insert("custom_escort".into(), custom);
    let k = add(&mut s, "custom_escort", Mp::from_whole(6));
    let c = add(&mut s, "builder", Mp::from_whole(2));
    linked(&mut s, k, c);
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, c).unwrap().movement,
        Mp::from_whole(6)
    );
    assert_eq!(
        c6_sim::civilization::complete::strength(&s.rules, &s.game, k, None, true, PlotId(0)),
        9
    );
    c6_sim::engine::transfer_unit(&s.rules, &mut s.game, k, PlayerId(1)).unwrap();
    assert_eq!(tactics::escort(&s.game, c), None);
    assert!(s.game.units.get(c).unwrap().movement <= Mp::from_whole(2));
}
#[test]
fn invalid_domain_and_religious_links_are_rejected() {
    let mut s = fixture(false);
    let k = add(&mut s, "keshig", Mp::from_whole(4));
    let c = add(&mut s, "warrior", Mp::from_whole(2));
    assert!(
        tactics::validate(
            &s.rules,
            &s.game,
            PlayerId(0),
            &Tactical::LinkEscort {
                military: k,
                civilian: c
            }
        )
        .is_err()
    );
    let c = add(&mut s, "missionary", Mp::from_whole(2));
    assert!(
        tactics::validate(
            &s.rules,
            &s.game,
            PlayerId(0),
            &Tactical::LinkEscort {
                military: k,
                civilian: c
            }
        )
        .is_err()
    );
}
#[test]
fn upgrade_removes_unique_budget_and_bonus_and_preserves_companion() {
    let mut s = fixture(true);
    let j = add(&mut s, "jong", Mp::from_whole(5));
    let c = add(&mut s, "builder", Mp::from_whole(2));
    linked(&mut s, j, c);
    s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(PlayerId(0));
    let p = s.game.players.get_mut(PlayerId(0)).unwrap();
    p.gold = 1_000_000;
    p.technologies.insert("refining".into());
    p.resources.insert("coal".into(), 100);
    s.execute(PlayerId(0), Command::UpgradeUnit { unit: j })
        .unwrap();
    assert_eq!(s.game.units.get(j).unwrap().kind, "battleship");
    assert!(s.game.units.get(c).unwrap().movement <= Mp::from_whole(2));
    assert_eq!(
        c6_sim::civilization::complete::strength(&s.rules, &s.game, j, None, true, PlotId(0)),
        0
    );
}
#[test]
fn civilian_founder_removal_detaches_without_replenishing_provider() {
    let mut s = fixture(false);
    let k = add(&mut s, "keshig", Mp::from_quarters(11));
    let c = add(&mut s, "settler", Mp::from_whole(2));
    linked(&mut s, k, c);
    s.execute(
        PlayerId(0),
        Command::FoundCity {
            settler: c,
            name: "Escort home".into(),
        },
    )
    .unwrap();
    assert!(!s.game.units.contains(c));
    assert_eq!(tactics::escort(&s.game, k), None);
    assert_eq!(s.game.units.get(k).unwrap().movement, Mp::from_quarters(11));
}
#[test]
fn promotion_can_lend_movement_to_an_exhausted_companion() {
    let mut s = fixture(false);
    let h = add(&mut s, "horseman", Mp::from_whole(4));
    let c = add(&mut s, "builder", Mp::ZERO);
    s.game.players.get_mut(PlayerId(0)).unwrap().civilization = "gran_colombia".into();
    s.game.players.get_mut(PlayerId(0)).unwrap().leader = "simon_bolivar".into();
    s.game
        .units
        .get_mut(h)
        .unwrap()
        .promotions
        .insert("pursuit".into());
    tactics::grant_free_promotion(&s.rules, &mut s.game, h, 1).unwrap();
    linked(&mut s, h, c);
    order(
        &mut s,
        Tactical::Promote {
            unit: h,
            promotion: "escort_mobility".into(),
        },
    );
    assert_eq!(
        s.game.units.get(h).unwrap().movement,
        s.game.units.get(c).unwrap().movement
    );
    assert!(!s.game.units.get(c).unwrap().movement.is_empty());
}
#[test]
fn jong_bonus_changes_public_ranged_combat_damage() {
    let mut linked_sim = fixture(true);
    let j = add(&mut linked_sim, "jong", Mp::from_whole(5));
    let c = add(&mut linked_sim, "builder", Mp::from_whole(2));
    linked(&mut linked_sim, j, c);
    let e = add(&mut linked_sim, "battleship", Mp::from_whole(3));
    let target = linked_sim.game.board.neighbors(PlotId(0))[0];
    linked_sim.game.units.get_mut(e).unwrap().plot = target;
    linked_sim.game.units.get_mut(e).unwrap().owner = PlayerId(1);
    linked_sim
        .game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .retain(|id| *id != e);
    linked_sim
        .game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .units
        .push(e);
    linked_sim
        .game
        .diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .at_war = true;
    let mut unlinked_sim = Simulator {
        rules: linked_sim.rules.clone(),
        game: linked_sim.game.clone(),
    };
    order(&mut unlinked_sim, Tactical::UnlinkEscort { unit: j });
    let command = Command::Attack {
        mode: c6_sim::engine::AttackMode::Ranged,
        attacker: j,
        target: c6_sim::engine::AttackTarget::Unit(e),
    };
    linked_sim.execute(PlayerId(0), command.clone()).unwrap();
    unlinked_sim.execute(PlayerId(0), command).unwrap();
    assert!(linked_sim.game.units.get(e).unwrap().hp < unlinked_sim.game.units.get(e).unwrap().hp);
    assert_eq!(linked_sim.game.rng, unlinked_sim.game.rng);
}

#[test]
fn third_escort_slot_moves_only_when_all_members_can_enter() {
    let mut s = fixture(false);
    let actor = PlayerId(0);
    let origin = PlotId(0);
    let next = s.game.board.neighbors(origin)[0];
    let military = add(&mut s, "warrior", Mp::from_whole(2));
    let builder = add(&mut s, "builder", Mp::from_whole(2));
    let ram = add(&mut s, "battering_ram", Mp::from_whole(2));
    linked(&mut s, military, builder);

    let add_ram = Command::System(SystemCommand::Tactics(Tactical::LinkEscort {
        military,
        civilian: ram,
    }));
    let observation = c6_sim::visibility::observe_with_rules(&s.rules, &s.game, actor).unwrap();
    assert!(matches!(
        c6_sim::action_space::from_observation(&s.rules, &observation).availability(&add_ram),
        Some(c6_sim::action_space::Availability::Known)
    ));
    s.execute(actor, add_ram).unwrap();
    let formation = vec![military, builder, ram];
    for &member in &formation {
        assert_eq!(tactics::escort_members(&s.game, member), formation);
        assert_eq!(tactics::escort(&s.game, member), None);
    }

    let blocker = add(&mut s, "battering_ram", Mp::from_whole(2));
    s.game.units.get_mut(blocker).unwrap().plot = next;
    let step = Command::MoveUnit {
        unit: builder,
        to: next,
    };
    let before = s.snapshot_json().unwrap();
    assert!(s.validate(actor, &step).is_err());
    assert!(s.execute(actor, step.clone()).is_err());
    assert_eq!(s.snapshot_json().unwrap(), before);
    let observation = c6_sim::visibility::observe_with_rules(&s.rules, &s.game, actor).unwrap();
    assert!(
        c6_sim::action_space::from_observation(&s.rules, &observation)
            .availability(&step)
            .is_none()
    );

    s.execute(actor, Command::DisbandUnit { unit: blocker })
        .unwrap();
    let before = s.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(s.rules.clone(), &before).unwrap();
    s.execute(actor, step.clone()).unwrap();
    replay.execute(actor, step).unwrap();
    assert_eq!(s.snapshot_json().unwrap(), replay.snapshot_json().unwrap());
    for &member in &formation {
        let moved = s.game.units.get(member).unwrap();
        assert_eq!(moved.plot, next);
        assert_eq!(moved.movement, Mp::ONE);
    }

    s.execute(actor, Command::DisbandUnit { unit: ram })
        .unwrap();
    assert_eq!(
        tactics::escort_members(&s.game, builder),
        vec![military, builder]
    );
    s.execute(actor, Command::DisbandUnit { unit: military })
        .unwrap();
    assert!(tactics::escort_members(&s.game, builder).is_empty());
}

#[test]
fn queued_escort_moves_all_three_across_an_embarkation_edge() {
    let mut s = fixture(false);
    let actor = PlayerId(0);
    let coast = s.game.board.neighbors(PlotId(0))[0];
    s.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    let military = add(&mut s, "warrior", Mp::from_whole(2));
    let builder = add(&mut s, "builder", Mp::from_whole(2));
    let ram = add(&mut s, "battering_ram", Mp::from_whole(2));
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("sailing".into());
    linked(&mut s, military, builder);
    linked(&mut s, military, ram);

    s.execute(
        actor,
        Command::MoveTo {
            unit: ram,
            destination: coast,
        },
    )
    .unwrap();
    for member in [military, builder, ram] {
        let unit = s.game.units.get(member).unwrap();
        assert_eq!(unit.plot, coast);
        assert!(unit.embarked);
        assert!(unit.needs_orders());
        assert_eq!(unit.movement, Mp::ZERO);
    }
    tactics::validate_state(&s.rules, &s.game).unwrap();
}

#[test]
fn naval_escort_can_carry_embarked_combat_and_support_together() {
    let mut s = fixture(true);
    let actor = PlayerId(0);
    let ship = add(&mut s, "jong", Mp::from_whole(4));
    let warrior = add(&mut s, "warrior", Mp::from_whole(2));
    let ram = add(&mut s, "battering_ram", Mp::from_whole(2));
    linked(&mut s, ship, warrior);
    linked(&mut s, ship, ram);
    let next = s.game.board.neighbors(PlotId(0))[0];
    let move_group = Command::MoveUnit {
        unit: warrior,
        to: next,
    };
    let outsider = add(&mut s, "galley", Mp::ONE);
    s.game.units.get_mut(outsider).unwrap().plot = next;
    assert!(s.validate(actor, &move_group).is_err());
    s.execute(actor, Command::DisbandUnit { unit: outsider })
        .unwrap();
    s.execute(actor, move_group).unwrap();
    for member in [ship, warrior, ram] {
        let moved = s.game.units.get(member).unwrap();
        assert_eq!(moved.plot, next);
        assert_eq!(moved.movement, Mp::from_whole(3));
    }
}

#[test]
fn snapshot_rejects_an_escort_roster_with_a_duplicate_companion() {
    let mut s = fixture(false);
    let military = add(&mut s, "warrior", Mp::from_whole(2));
    let builder = add(&mut s, "builder", Mp::from_whole(2));
    let ram = add(&mut s, "battering_ram", Mp::from_whole(2));
    linked(&mut s, military, builder);
    linked(&mut s, military, ram);

    let state = s.game.systems.tactics.units.get_mut(&military).unwrap();
    let Some(tactics::EscortMembership::Anchor { companions }) = state.escort.as_mut() else {
        panic!("military unit should be the formation anchor");
    };
    companions[1] = builder;
    let invalid = s.snapshot_json().unwrap();
    let error = Simulator::from_snapshot_json(s.rules, &invalid)
        .err()
        .unwrap();
    assert!(matches!(error, c6_sim::engine::Error::Snapshot(message)
        if message.contains("invalid reciprocal escort roster")));
}
