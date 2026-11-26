#[path = "support/owner_activation.rs"]
mod owner_activation;

use c6_sim::{
    Command, MovementPoints as Mp, RouteTier, Simulator,
    content::stock_ruleset,
    culture::{Person, PersonLocation},
    engine::AttackTarget,
    ids::{PlayerId, PlotId, UnitId},
    model::Unit,
    query,
    setup::{GameConfig, new_game},
    tactics, visibility,
};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);

fn fixture() -> Simulator {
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
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.extend(game.board.ids());
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
    for plot in &mut game.board.plots {
        *plot = Default::default();
    }
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    Simulator::new(rules.into(), game).unwrap()
}

fn unit(sim: &mut Simulator, kind: &str, plot: u32, owner: PlayerId) -> UnitId {
    let budget = Mp::from_whole(sim.rules.units[kind].movement);
    let id = sim.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot: PlotId(plot),
        hp: 100,
        movement: budget,
        movement_start: Some(budget),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn offers_order(sim: &Simulator, command: &Command) -> bool {
    let view = sim.player_view().unwrap();
    match *command {
        Command::Attack { attacker, .. } => view
            .attack_options(attacker)
            .iter()
            .any(|family| family.choices.contains(command)),
        Command::MoveUnit { unit, to } => view.move_unit_destinations(unit).contains(&to),
        _ => panic!("unexpected order {command:?}"),
    }
}

fn battle(kind: &str) -> (Simulator, UnitId, Command) {
    let mut sim = fixture();
    let attacker = unit(&mut sim, kind, 0, ACTOR);
    let target = PlotId(3);
    unit(&mut sim, "warrior", target.0, RIVAL);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let attack = Command::Attack {
        mode: c6_sim::engine::AttackMode::Bombard,
        attacker,
        target: AttackTarget::Plot(target),
    };
    (sim, attacker, attack)
}

#[test]
fn domrey_moves_then_bombards_with_player_choices_and_snapshot_continuation() {
    let (mut sim, id, attack) = battle("domrey");
    assert_eq!(sim.rules.units["domrey"].melee, 40);
    assert_eq!(sim.rules.units["domrey"].bombard, 50);
    let rng = sim.game.rng.clone();
    sim.execute(
        ACTOR,
        Command::MoveUnit {
            unit: id,
            to: PlotId(1),
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(id).unwrap().movement, Mp::ONE);
    let before = sim.snapshot_json().unwrap();
    assert!(offers_order(&sim, &attack));
    assert!(sim.validate(ACTOR, &attack).is_ok());
    assert_eq!(before, sim.snapshot_json().unwrap());
    assert_eq!(sim.game.rng, rng);
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    sim.execute(ACTOR, attack.clone()).unwrap();
    restored.execute(ACTOR, attack).unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(sim.game.units.get(id).unwrap().attacks_remaining, 0);
}

#[test]
fn ordinary_trebuchet_retains_rest_promotion_and_convoy_rules() {
    for exception in ["none", "expert_crew", "supply_convoy"] {
        let (mut sim, id, attack) = battle("trebuchet");
        assert!(tactics::can_attack_after_moving(&sim.rules, &sim.game, id));
        if exception == "expert_crew" {
            sim.game
                .units
                .get_mut(id)
                .unwrap()
                .promotions
                .insert(exception.into());
        } else if exception == "supply_convoy" {
            unit(&mut sim, exception, 1, ACTOR);
        }
        sim.execute(
            ACTOR,
            Command::MoveUnit {
                unit: id,
                to: PlotId(1),
            },
        )
        .unwrap();
        let allowed = exception != "none";
        assert_eq!(offers_order(&sim, &attack), allowed, "{exception}");
        assert_eq!(sim.validate(ACTOR, &attack).is_ok(), allowed, "{exception}");
        if allowed {
            sim.execute(ACTOR, attack).unwrap();
        } else {
            let before = sim.snapshot_json().unwrap();
            assert!(sim.execute(ACTOR, attack).is_err());
            assert_eq!(before, sim.snapshot_json().unwrap());
        }
    }
}

#[test]
fn catapult_move_and_fire_follows_the_live_great_general_aura() {
    let staging = PlotId(0);
    let before = PlotId(1);
    let firing = PlotId(2);
    let target = PlotId(4);
    for enters_aura in [true, false] {
        let mut sim = fixture();
        let general = sim
            .game
            .board
            .ids()
            .find(|&plot| {
                let distance = |from| sim.game.board.distance(from, plot);
                plot != target
                    && if enters_aura {
                        distance(staging).is_some_and(|n| n > 2)
                            && distance(before) == Some(3)
                            && distance(firing) == Some(2)
                    } else {
                        distance(before) == Some(2) && distance(firing) == Some(3)
                    }
            })
            .unwrap();
        sim.game.systems.culture.people.push(Person {
            definition: "boudica".into(),
            owner: ACTOR,
            charges: 1,
            location: PersonLocation::OnMap {
                embarked: false,
                plot: general,
                movement: Mp::from_whole(4),
            },
            activations: 0,
            charge_grants: Default::default(),
        });
        let start = if enters_aura { staging } else { before };
        let id = unit(&mut sim, "catapult", start.0, ACTOR);
        unit(&mut sim, "warrior", target.0, RIVAL);
        let base = Mp::from_whole(sim.rules.units["catapult"].movement);
        let boosted = base.with_whole_bonus(1);
        let allowance = query::unit_stats(&sim.rules, &sim.game, id)
            .unwrap()
            .movement;
        assert_eq!(allowance, if enters_aura { base } else { boosted });
        let catapult = sim.game.units.get_mut(id).unwrap();
        catapult.movement = allowance;
        catapult.movement_start = Some(allowance);
        if enters_aura {
            for plot in [staging, before] {
                sim.game.board.get_mut(plot).unwrap().road = RouteTier::Industrial;
            }
        } else {
            sim.game.board.get_mut(firing).unwrap().hills = true;
        }
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let step = |sim: &mut Simulator, to| {
            sim.execute(ACTOR, Command::MoveUnit { unit: id, to })
                .unwrap();
        };
        if enters_aura {
            step(&mut sim, before);
        }
        step(&mut sim, firing);
        assert_eq!(
            sim.game.units.get(id).unwrap().movement,
            if enters_aura {
                Mp::from_quarters(1)
            } else {
                boosted.spend(Mp::from_whole(2))
            }
        );
        assert_eq!(
            query::unit_stats(&sim.rules, &sim.game, id)
                .unwrap()
                .movement,
            if enters_aura { boosted } else { base }
        );
        let attack = Command::Attack {
            mode: c6_sim::engine::AttackMode::Bombard,
            attacker: id,
            target: AttackTarget::Plot(target),
        };
        assert_eq!(
            tactics::can_attack_after_moving(&sim.rules, &sim.game, id),
            enters_aura
        );
        assert_eq!(offers_order(&sim, &attack), enters_aura);
        assert_eq!(sim.validate(ACTOR, &attack).is_ok(), enters_aura);
        if enters_aura {
            sim.execute(ACTOR, attack).unwrap();
        }
    }
}

#[test]
fn domrey_can_bombard_without_movement_if_an_attack_remains() {
    let (mut sim, id, attack) = battle("domrey");
    sim.game.units.get_mut(id).unwrap().plot = PlotId(1);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    for (movement, attacks) in [(Mp::ZERO, 1), (Mp::ONE, 0)] {
        let u = sim.game.units.get_mut(id).unwrap();
        u.movement = movement;
        u.attacks_remaining = attacks;
        assert_eq!(offers_order(&sim, &attack), attacks > 0);
        assert_eq!(sim.validate(ACTOR, &attack).is_ok(), attacks > 0);
    }
}

#[test]
fn stock_siege_readiness_uses_the_live_convoy_maximum() {
    let (mut sim, id, attack) = battle("trebuchet");
    let start = PlotId(1);
    let convoy = unit(&mut sim, "supply_convoy", 0, ACTOR);
    let far = PlotId(5);
    let siege = sim.game.units.get_mut(id).unwrap();
    siege.plot = start;
    siege.movement = Mp::ZERO;
    siege.movement_start = Some(Mp::from_whole(3));
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(offers_order(&sim, &attack));
    assert!(sim.validate(ACTOR, &attack).is_ok());

    sim.game.units.get_mut(convoy).unwrap().plot = far;
    assert!(!offers_order(&sim, &attack));
    assert!(sim.validate(ACTOR, &attack).is_err());

    sim.game.units.get_mut(id).unwrap().movement = Mp::from_whole(2);
    assert!(offers_order(&sim, &attack));
    assert!(sim.validate(ACTOR, &attack).is_ok());

    // Leaving the aura can reduce the live maximum below a retained allowance.
    sim.game.units.get_mut(id).unwrap().movement = Mp::from_whole(3);
    assert!(offers_order(&sim, &attack));
    assert!(sim.validate(ACTOR, &attack).is_ok());
}

#[test]
fn domrey_zone_stops_ordinary_land_movement_while_ashore() {
    for (kind, embarked, river, stopped) in [
        ("domrey", false, false, true),
        ("trebuchet", false, false, false),
        ("domrey", true, false, false),
        ("domrey", false, true, false),
    ] {
        let mut sim = fixture();
        let mover = unit(&mut sim, "warrior", 0, ACTOR);
        let enemy_plot = sim
            .game
            .board
            .neighbors(PlotId(1))
            .into_iter()
            .find(|p| p.0 != 0 && p.0 != 2)
            .unwrap();
        let enemy = unit(&mut sim, kind, enemy_plot.0, RIVAL);
        sim.game.units.get_mut(enemy).unwrap().embarked = embarked;
        if embarked {
            sim.game.board.get_mut(enemy_plot).unwrap().terrain = c6_sim::model::Terrain::Coast;
        }
        sim.game.board.set_river(enemy_plot, PlotId(1), river);
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let step = Command::MoveUnit {
            unit: mover,
            to: PlotId(1),
        };
        assert!(offers_order(&sim, &step));
        sim.execute(ACTOR, step).unwrap();
        assert_eq!(
            sim.game.units.get(mover).unwrap().movement,
            Mp::ONE,
            "{kind}, embarked={embarked}, river={river}"
        );
        let next = Command::MoveUnit {
            unit: mover,
            to: PlotId(0),
        };
        assert_eq!(offers_order(&sim, &next), !stopped);
        assert_eq!(sim.validate(ACTOR, &next).is_ok(), !stopped);
    }
}

#[test]
fn installed_capabilities_work_for_custom_definitions_and_can_be_disabled() {
    let (mut sim, id, attack) = battle("trebuchet");
    let rules = std::sync::Arc::make_mut(&mut sim.rules);
    let mut custom = rules.units["trebuchet"].clone();
    custom.move_and_fire = true;
    custom.exerts_zone_of_control = true;
    rules.units.insert("custom_siege".into(), custom);
    sim.game.units.get_mut(id).unwrap().kind = "custom_siege".into();
    sim.execute(
        ACTOR,
        Command::MoveUnit {
            unit: id,
            to: PlotId(1),
        },
    )
    .unwrap();
    assert!(offers_order(&sim, &attack));
    assert!(sim.validate(ACTOR, &attack).is_ok());
    assert!(query::zone_of_control(
        &sim.rules,
        &sim.game,
        RIVAL,
        PlotId(0)
    ));
    let rules = std::sync::Arc::make_mut(&mut sim.rules);
    rules.units.get_mut("custom_siege").unwrap().move_and_fire = false;
    rules
        .units
        .get_mut("custom_siege")
        .unwrap()
        .exerts_zone_of_control = false;
    assert!(!offers_order(&sim, &attack));
    assert!(sim.validate(ACTOR, &attack).is_err());
    assert!(!query::zone_of_control(
        &sim.rules,
        &sim.game,
        RIVAL,
        PlotId(0)
    ));
}

#[test]
fn embarked_siege_cannot_bombard_even_with_move_and_fire_or_exceptions() {
    for kind in ["domrey", "trebuchet"] {
        let (mut sim, id, attack) = battle(kind);
        let u = sim.game.units.get_mut(id).unwrap();
        u.plot = PlotId(1);
        u.embarked = true;
        u.promotions.insert("expert_crew".into());
        unit(&mut sim, "supply_convoy", 1, ACTOR);
        assert!(!offers_order(&sim, &attack));
        assert!(sim.validate(ACTOR, &attack).is_err());
    }
}

#[test]
fn old_serialized_unit_definitions_default_to_ordinary_capabilities() {
    let rules = stock_ruleset();
    let mut json = serde_json::to_value(&rules.units["trebuchet"]).unwrap();
    json.as_object_mut().unwrap().remove("move_and_fire");
    json.as_object_mut()
        .unwrap()
        .remove("exerts_zone_of_control");
    let def: c6_sim::rules::UnitDef = serde_json::from_value(json).unwrap();
    assert!(!def.move_and_fire);
    assert!(!def.exerts_zone_of_control);
}

#[test]
fn actual_embarkation_survives_snapshot_and_disembarkation_spends_movement() {
    let (mut sim, id, attack) = battle("domrey");
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    sim.game.board.get_mut(PlotId(1)).unwrap().terrain = c6_sim::model::Terrain::Coast;
    sim.execute(
        ACTOR,
        Command::MoveUnit {
            unit: id,
            to: PlotId(1),
        },
    )
    .unwrap();
    assert!(sim.game.units.get(id).unwrap().embarked);
    assert_eq!(sim.game.units.get(id).unwrap().movement, Mp::ZERO);
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let disembark = Command::MoveUnit {
        unit: id,
        to: PlotId(0),
    };
    for replay in [&mut sim, &mut restored] {
        assert!(replay.game.units.get(id).unwrap().embarked);
        assert!(!offers_order(replay, &disembark));
        assert!(replay.validate(ACTOR, &disembark).is_err());
        owner_activation::next_activation(replay, ACTOR);
        let unit = replay.game.units.get(id).unwrap();
        assert!(unit.embarked);
        assert_eq!(unit.movement, Mp::from_whole(2));
        assert!(!offers_order(replay, &attack));
        assert!(replay.validate(ACTOR, &attack).is_err());
        assert!(offers_order(replay, &disembark));
    }
    sim.execute(ACTOR, disembark.clone()).unwrap();
    restored.execute(ACTOR, disembark).unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    let u = sim.game.units.get(id).unwrap();
    assert_eq!(u.plot, PlotId(0));
    assert!(!u.embarked);
    assert_eq!(u.movement, Mp::ZERO);
}

#[test]
fn domrey_does_not_stop_a_ship_on_water() {
    let mut sim = fixture();
    sim.game.board.get_mut(PlotId(0)).unwrap().terrain = c6_sim::model::Terrain::Coast;
    sim.game.board.get_mut(PlotId(1)).unwrap().terrain = c6_sim::model::Terrain::Coast;
    let mover = unit(&mut sim, "galley", 0, ACTOR);
    unit(&mut sim, "domrey", 2, RIVAL);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!query::zone_of_control(
        &sim.rules,
        &sim.game,
        ACTOR,
        PlotId(1)
    ));
    let before = sim.game.units.get(mover).unwrap().movement;
    let step = Command::MoveUnit {
        unit: mover,
        to: PlotId(1),
    };
    assert!(offers_order(&sim, &step));
    sim.execute(ACTOR, step).unwrap();
    assert_eq!(
        sim.game.units.get(mover).unwrap().movement,
        before.spend(Mp::ONE)
    );
}
