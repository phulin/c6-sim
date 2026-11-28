use super::*;
use crate::{
    Simulator,
    hex::Board,
    model::{City, Plot, UnitStore},
    npc::city_state_assault_attack_assignment::{AttackForecast, AttackOrigin},
    setup::{GameConfig, new_game},
};
use std::{num::NonZeroU32, sync::Arc};

const CITY: PlotId = PlotId(22);
const MOVES: MovementPoints = MovementPoints::from_quarters(8);

struct Fixture {
    rules: Arc<Ruleset>,
    game: Game,
    owner: PlayerId,
    enemy: PlayerId,
    target: AssaultSite,
}

impl Fixture {
    fn new(city_hp: i32) -> Self {
        let rules = Arc::new(Ruleset::stock());
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 1,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        let owner = game
            .players
            .iter()
            .find_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
            .unwrap();
        let enemy = game.active_player;
        game.turn = 20;
        game.active_player = owner;
        game.board = Board::new(15, 3, true, Plot::default());
        game.units = UnitStore::new_stock();
        game.cities = Default::default();
        game.districts = Default::default();
        game.systems = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.cities.clear();
            player.capital = None;
            player.known_plots.clear();
            player.discovered.clear();
            player.visible.clear();
        }
        for (actor, plot, hp) in [
            (owner, PlotId(0), 200),
            (enemy, CITY, city_hp),
            (enemy, PlotId(13), 200),
        ] {
            let city = game.cities.insert(City {
                owner: actor,
                founder: actor,
                plot,
                hp,
                population: 1,
                territory: [plot].into(),
                ..City::default()
            });
            game.players.get_mut(actor).unwrap().cities.push(city);
            let tile = game.board.get_mut(plot).unwrap();
            tile.city = Some(city);
            tile.owner = Some(actor);
        }
        let player = game.players.get_mut(owner).unwrap();
        for plot in game.board.ids() {
            player
                .known_plots
                .insert(plot, game.board.get(plot).unwrap().clone());
            player.discovered.insert(plot);
            player.visible.insert(plot);
        }
        game.diplomacy.relation_mut(owner, enemy).at_war = true;
        let target = AssaultSite {
            city: game.board.get(CITY).unwrap().city.unwrap(),
            plot: CITY,
        };
        Self {
            rules,
            game,
            owner,
            enemy,
            target,
        }
    }

    fn add(&mut self, kind: &str, plot: u32, hp: i32) -> UnitId {
        crate::lifecycle::insert_unit(
            &mut self.game,
            Unit {
                owner: self.owner,
                kind: kind.into(),
                plot: PlotId(plot),
                hp,
                movement: MOVES,
                movement_start: Some(MOVES),
                attacks_remaining: 1,
                ..Unit::default()
            },
        )
    }

    fn assignment(&self, unit: UnitId, plot: u32) -> AttackAssignment {
        AttackAssignment {
            team: AssaultTeam::Land,
            target: self.target,
            unit,
            origin: AttackOrigin {
                plot: PlotId(plot),
                turns: NonZeroU32::MIN,
            },
            forecast: AttackForecast {
                mode: AttackMode::Melee,
                garrison_damage: 1,
                outer_defense_damage: 0,
                self_damage: 0,
                reverse_attack_damage: 0,
            },
        }
    }

    fn run(
        &mut self,
        assignments: &[AttackAssignment],
        order: impl FnMut(&mut Game, AttackOrder) -> bool,
    ) -> Vec<AttackOrderBlocker> {
        self.run_with_reachability(assignments, |_, _| None, order)
    }

    fn run_with_reachability(
        &mut self,
        assignments: &[AttackAssignment],
        melee_reachability: impl Fn(UnitId, PlotId) -> Option<MeleeReachability>,
        order: impl FnMut(&mut Game, AttackOrder) -> bool,
    ) -> Vec<AttackOrderBlocker> {
        execute(
            &self.rules,
            &mut self.game,
            self.owner,
            self.enemy,
            assignments,
            melee_reachability,
            order,
        )
    }
}

fn execute_checked(rules: &Arc<Ruleset>, game: &mut Game, owner: PlayerId, order: AttackOrder) {
    let mut simulator = Simulator {
        rules: rules.clone(),
        game: game.clone(),
    };
    simulator.execute(owner, order.command()).unwrap();
    *game = simulator.game;
}

fn final_move(unit: UnitId) -> AttackOrder {
    AttackOrder::FinalMoveTo { unit, target: CITY }
}

fn stage(unit: UnitId, plot: u32) -> AttackOrder {
    AttackOrder::Stage {
        unit,
        destination: PlotId(plot),
    }
}

#[test]
fn pairwise_vacating_priority_uses_the_live_open_destination() {
    let mut fixture = Fixture::new(200);
    let blocked = fixture.add("warrior", 19, 100);
    let vacates = fixture.add("warrior", 20, 80);
    let assignments = [
        fixture.assignment(blocked, 20),
        fixture.assignment(vacates, 21),
    ];
    let mut attempts = Vec::new();
    let rules = fixture.rules.clone();
    let owner = fixture.owner;
    let blockers = fixture.run(&assignments, |game, order| {
        attempts.push(order);
        if matches!(order, AttackOrder::Stage { .. }) {
            execute_checked(&rules, game, owner, order);
            return true;
        }
        false
    });
    assert!(blockers.is_empty());
    assert_eq!(
        attempts,
        [
            stage(vacates, 21),
            stage(blocked, 20),
            final_move(vacates),
            final_move(blocked)
        ]
    );
    assert_eq!(fixture.game.units.get(vacates).unwrap().plot, PlotId(21));
    assert_eq!(fixture.game.units.get(blocked).unwrap().plot, PlotId(20));
    for id in [vacates, blocked] {
        assert_eq!(
            fixture.game.units.get(id).unwrap().movement,
            MovementPoints::ZERO
        );
    }
}

#[test]
fn distance_wraps_then_damage_sorts_then_full_unsigned_id_breaks_ties() {
    let mut fixture = Fixture::new(200);
    let assignments = [
        fixture.assignment(UnitId(1), 30),
        fixture.assignment(UnitId(2), 4),
        fixture.assignment(UnitId(3), 6),
        fixture.assignment(UnitId(4), 8),
    ];
    let mut positions = [
        Position {
            assignment: &assignments[0],
            start: PlotId(44),
            distance: fixture.game.board.distance(PlotId(44), PlotId(30)).unwrap(),
            damage: 0,
            stock_id: Some(0x8000_0000),
        },
        Position {
            assignment: &assignments[1],
            start: PlotId(3),
            distance: 1,
            damage: 0,
            stock_id: Some(0x7fff_ffff),
        },
        Position {
            assignment: &assignments[2],
            start: PlotId(5),
            distance: 1,
            damage: 1,
            stock_id: Some(0),
        },
        Position {
            assignment: &assignments[3],
            start: PlotId(10),
            distance: 2,
            damage: 0,
            stock_id: Some(0),
        },
    ];
    assert_eq!(positions[0].distance, 1);
    assert_eq!(
        ordered_positions(AssaultTeam::Land, &positions).unwrap(),
        [1, 0, 2, 3]
    );
    positions[0].stock_id = positions[1].stock_id;
    assert_eq!(
        ordered_positions(AssaultTeam::Land, &positions).unwrap(),
        [0, 1, 2, 3]
    );

    let first = fixture.add("warrior", 19, 100);
    let earlier = fixture.add("warrior", 24, 100);
    crate::lifecycle::remove_unit(&fixture.rules, &mut fixture.game, first);
    let recycled_slot = fixture.add("warrior", 19, 100);
    let earlier_native = fixture
        .game
        .units
        .stock_owner_unit_id(earlier)
        .unwrap()
        .raw();
    let recycled_native = fixture
        .game
        .units
        .stock_owner_unit_id(recycled_slot)
        .unwrap()
        .raw();
    assert!(earlier_native < recycled_native);
    assert!((earlier_native as u16) > (recycled_native as u16));
    let assignments = [
        fixture.assignment(recycled_slot, 20),
        fixture.assignment(earlier, 25),
    ];
    let mut attempts = Vec::new();
    assert!(
        fixture
            .run(&assignments, |_, order| {
                attempts.push(order);
                false
            })
            .is_empty()
    );
    assert_eq!(
        &attempts[..2],
        [stage(earlier, 25), stage(recycled_slot, 20)]
    );
}

#[test]
fn stages_then_bombards_and_shoots_from_the_live_positions_before_final_moves() {
    let mut fixture = Fixture::new(200);
    fixture
        .game
        .systems
        .tactics
        .strongest_melee
        .insert(fixture.enemy, 35);
    let warrior = fixture.add("warrior", 20, 100);
    let archer = fixture.add("archer", 6, 100);
    let catapult = fixture.add("catapult", 24, 100);
    let assignments = [
        fixture.assignment(warrior, 21),
        fixture.assignment(archer, 7),
        fixture.assignment(catapult, 24),
    ];
    let mut attempts = Vec::new();
    let mut city_hp = Vec::new();
    let rules = fixture.rules.clone();
    let owner = fixture.owner;
    let city = fixture.target.city;
    assert!(
        fixture
            .run(&assignments, |game, order| {
                attempts.push(order);
                if order == stage(archer, 7) {
                    return false;
                }
                if order == final_move(catapult) || order == final_move(archer) {
                    let AttackOrder::FinalMoveTo { unit, .. } = order else {
                        unreachable!()
                    };
                    assert!(game.units.get(unit).unwrap().movement.is_empty());
                }
                execute_checked(&rules, game, owner, order);
                city_hp.push(game.cities.get(city).unwrap().hp);
                true
            })
            .is_empty()
    );
    assert_eq!(
        attempts,
        [
            stage(warrior, 21),
            stage(archer, 7),
            AttackOrder::Strike {
                unit: catapult,
                target: CITY,
                mode: AttackMode::Bombard
            },
            AttackOrder::Strike {
                unit: archer,
                target: CITY,
                mode: AttackMode::Ranged
            },
            final_move(catapult),
            final_move(warrior),
            final_move(archer),
        ]
    );
    assert_eq!(city_hp[0], 200);
    assert!(city_hp[1] < city_hp[0]);
    assert!(city_hp[2] < city_hp[1]);
    assert!(city_hp[4] < city_hp[3]);
    assert_eq!(fixture.game.units.get(archer).unwrap().plot, PlotId(6));
    assert_eq!(
        fixture.game.units.get(warrior).unwrap().attacks_remaining,
        0
    );
}

#[test]
fn checked_city_destruction_invalidates_the_rest_of_the_plan() {
    let mut fixture = Fixture::new(1);
    let first = fixture.add("swordsman", 21, 100);
    let second = fixture.add("swordsman", 23, 100);
    let assignments = [
        fixture.assignment(second, 23),
        fixture.assignment(first, 21),
    ];
    let mut attempts = Vec::new();
    let rules = fixture.rules.clone();
    let owner = fixture.owner;
    let city = fixture.target.city;
    assert!(
        fixture
            .run(&assignments, |game, order| {
                attempts.push(order);
                execute_checked(&rules, game, owner, order);
                true
            })
            .is_empty()
    );
    assert_eq!(attempts, [final_move(first)]);
    assert!(!fixture.game.cities.contains(city));
    assert_eq!(fixture.game.board.get(CITY).unwrap().city, None);
    assert_eq!(fixture.game.units.get(second).unwrap().movement, MOVES);
}

#[test]
fn exhausted_units_only_receive_the_final_order_for_a_valid_enemy() {
    let mut fixture = Fixture::new(200);
    let archer = fixture.add("archer", 6, 100);
    fixture.game.units.get_mut(archer).unwrap().movement = MovementPoints::ZERO;
    let assignments = [fixture.assignment(archer, 7)];
    let mut attempts = Vec::new();
    assert!(
        fixture
            .run(&assignments, |_, order| {
                attempts.push(order);
                false
            })
            .is_empty()
    );
    assert_eq!(attempts, [final_move(archer)]);
    fixture
        .game
        .diplomacy
        .relation_mut(fixture.owner, fixture.enemy)
        .at_war = false;
    assert!(
        fixture
            .run(&assignments, |_, _| panic!("stale target"))
            .is_empty()
    );
}

#[test]
fn mixed_unit_skips_ranged_when_exact_city_arrival_has_no_movement_left() {
    let mut fixture = Fixture::new(200);
    let immortal = fixture.add("immortal", 21, 100);
    let facts = Facts {
        game: &fixture.game,
        actor: fixture.owner,
        player: fixture.game.players.get(fixture.owner).unwrap(),
    };
    let arrival = stock_operation_reachable_arrivals(&fixture.rules, facts, immortal)
        .find(|arrival| arrival.plot == CITY)
        .unwrap();
    assert_eq!(arrival.turn, 1);
    assert!(arrival.remaining.is_empty());
    let reachability = cache_melee_reachability(&fixture.rules, facts, immortal, CITY);
    assert_eq!(reachability, Some(MeleeReachability::WithinOneTurn));

    let assignment = fixture.assignment(immortal, 21);
    let mut attempts = Vec::new();
    let owner = fixture.owner;
    let rules = fixture.rules.clone();
    let blockers = fixture.run_with_reachability(
        &[assignment],
        |unit, target| {
            assert_eq!((unit, target), (immortal, CITY));
            reachability
        },
        |game, order| {
            attempts.push(order);
            execute_checked(&rules, game, owner, order);
            true
        },
    );
    assert!(blockers.is_empty());
    assert_eq!(attempts, [final_move(immortal)]);
    assert!(
        fixture
            .game
            .cities
            .get(fixture.target.city)
            .is_none_or(|city| city.hp < 200)
    );
    assert_eq!(
        fixture.game.units.get(immortal).unwrap().attacks_remaining,
        0
    );
}

#[test]
fn mixed_unit_with_known_false_reachability_attempts_checked_ranged_and_finishes_moves() {
    let mut fixture = Fixture::new(200);
    let immortal = fixture.add("immortal", 20, 100);
    let assignment = fixture.assignment(immortal, 20);
    let ranged = AttackOrder::Strike {
        unit: immortal,
        target: CITY,
        mode: AttackMode::Ranged,
    };
    let mut attempts = Vec::new();
    let owner = fixture.owner;
    let rules = fixture.rules.clone();
    let blockers = fixture.run_with_reachability(
        &[assignment],
        |_, _| Some(MeleeReachability::NotWithinOneTurn),
        |game, order| {
            attempts.push(order);
            if order == final_move(immortal) {
                assert!(game.units.get(immortal).unwrap().movement.is_empty());
            }
            execute_checked(&rules, game, owner, order);
            true
        },
    );
    assert!(blockers.is_empty());
    assert_eq!(attempts, [ranged, final_move(immortal)]);
    assert!(fixture.game.cities.get(fixture.target.city).unwrap().hp < 200);
    assert_eq!(fixture.game.units.get(immortal).unwrap().hp, 100);
}

#[test]
fn mixed_unit_with_missing_reachability_reports_the_blocker_and_attempts_final_move() {
    let mut fixture = Fixture::new(200);
    let immortal = fixture.add("immortal", 20, 100);
    let assignment = fixture.assignment(immortal, 20);
    let mut attempts = Vec::new();
    let blockers = fixture.run(&[assignment], |game, order| {
        attempts.push(order);
        assert_eq!(game.units.get(immortal).unwrap().movement, MOVES);
        false
    });
    assert_eq!(
        blockers,
        [AttackOrderBlocker::MissingMeleeReachability(immortal)]
    );
    assert_eq!(attempts, [final_move(immortal)]);
    assert!(
        fixture
            .game
            .units
            .get(immortal)
            .unwrap()
            .movement
            .is_empty()
    );
}

#[test]
fn rejected_bombard_finishes_escort_movement_before_final_move() {
    let mut fixture = Fixture::new(200);
    let catapult = fixture.add("catapult", 24, 100);
    let builder = fixture.add("builder", 24, 100);
    let assignment = fixture.assignment(catapult, 24);
    let rules = fixture.rules.clone();
    let owner = fixture.owner;
    let mut simulator = Simulator {
        rules: rules.clone(),
        game: fixture.game.clone(),
    };
    simulator
        .execute(
            owner,
            Command::System(crate::systems::SystemCommand::Tactics(
                crate::tactics::Command::LinkEscort {
                    military: catapult,
                    civilian: builder,
                },
            )),
        )
        .unwrap();
    fixture.game = simulator.game;

    let mut attempts = Vec::new();
    let blockers = fixture.run(&[assignment], |game, order| {
        attempts.push(order);
        if order == final_move(catapult) {
            for id in [catapult, builder] {
                assert_eq!(game.units.get(id).unwrap().movement, MovementPoints::ZERO);
            }
            return false;
        }
        false
    });
    assert!(blockers.is_empty());
    assert_eq!(
        attempts,
        [
            AttackOrder::Strike {
                unit: catapult,
                target: CITY,
                mode: AttackMode::Bombard,
            },
            final_move(catapult),
        ]
    );
}

#[test]
fn unresolved_swaps_and_cyclic_or_missing_order_keys_are_reported() {
    let mut fixture = Fixture::new(200);
    let first = fixture.add("warrior", 19, 100);
    let second = fixture.add("warrior", 20, 100);
    let cycle = [
        fixture.assignment(first, 20),
        fixture.assignment(second, 19),
    ];
    assert_eq!(
        fixture.run(&cycle, |_, _| panic!("cyclic order")),
        [AttackOrderBlocker::CyclicStagingOrder(AssaultTeam::Land)]
    );

    let invalid = fixture.assignment(second, 999);
    let mut attempts = Vec::new();
    assert_eq!(
        fixture.run(&[cycle[0], invalid], |_, order| {
            attempts.push(order);
            false
        }),
        [
            AttackOrderBlocker::InvalidOrigin(second, PlotId(999)),
            AttackOrderBlocker::RequiresCheckedSwap {
                mover: first,
                occupant: second
            },
        ],
    );
    assert_eq!(attempts, [final_move(first)]);

    let positions = cycle.each_ref().map(|assignment| Position {
        assignment,
        start: assignment.origin.plot,
        distance: 0,
        damage: 0,
        stock_id: None,
    });
    assert_eq!(
        ordered_positions(AssaultTeam::Land, &positions),
        Err(AttackOrderBlocker::MissingStockUnitId(first))
    );
}
