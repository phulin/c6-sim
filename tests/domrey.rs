use c6_sim::tactics::PromotionId;

use c6_sim::model::UnitKind;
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

fn unit(sim: &mut Simulator, kind: UnitKind, plot: u32, owner: PlayerId) -> UnitId {
    let budget = Mp::from_whole(sim.rules.units[kind].movement);
    let id = sim.game.units.insert(Unit {
        owner,
        kind,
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

fn battle(kind: UnitKind) -> (Simulator, UnitId, Command) {
    let mut sim = fixture();
    let attacker = unit(&mut sim, kind, 0, ACTOR);
    let target = PlotId(3);
    unit(&mut sim, UnitKind::Warrior, target.0, RIVAL);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let attack = Command::Attack {
        mode: c6_sim::engine::AttackMode::Bombard,
        attacker,
        target: AttackTarget::Plot(target),
    };
    (sim, attacker, attack)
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
            definition: c6_sim::culture::PersonDefId::Boudica,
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
        let id = unit(&mut sim, UnitKind::Catapult, start.0, ACTOR);
        unit(&mut sim, UnitKind::Warrior, target.0, RIVAL);
        let base = Mp::from_whole(sim.rules.units[UnitKind::Catapult].movement);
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
    let (mut sim, id, attack) = battle(UnitKind::Domrey);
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
    let (mut sim, id, attack) = battle(UnitKind::Trebuchet);
    let start = PlotId(1);
    let convoy = unit(&mut sim, UnitKind::SupplyConvoy, 0, ACTOR);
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
fn embarked_siege_cannot_bombard_even_with_move_and_fire_or_exceptions() {
    for kind in [UnitKind::Domrey, UnitKind::Trebuchet] {
        let (mut sim, id, attack) = battle(kind);
        let u = sim.game.units.get_mut(id).unwrap();
        u.plot = PlotId(1);
        u.embarked = true;
        u.promotions.insert_id(PromotionId::ExpertCrew);
        unit(&mut sim, UnitKind::SupplyConvoy, 1, ACTOR);
        assert!(!offers_order(&sim, &attack));
        assert!(sim.validate(ACTOR, &attack).is_err());
    }
}



#[test]
fn domrey_does_not_stop_a_ship_on_water() {
    let mut sim = fixture();
    sim.game.board.get_mut(PlotId(0)).unwrap().terrain = c6_sim::model::Terrain::Coast;
    sim.game.board.get_mut(PlotId(1)).unwrap().terrain = c6_sim::model::Terrain::Coast;
    let mover = unit(&mut sim, UnitKind::Galley, 0, ACTOR);
    unit(&mut sim, UnitKind::Domrey, 2, RIVAL);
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
