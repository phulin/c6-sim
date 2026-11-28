//! End-to-end command regressions for the simulator's shared military defeat policy.
use c6_sim::model::DistrictKind;
use c6_sim::research::membership::TechnologyId;
use c6_sim::tactics::PromotionId;
#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
use c6_sim::{
    air,
    civilization::Ability,
    content::stock_ruleset,
    engine::{AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics,
    yields::Yields,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game) {
    let mut r = stock_ruleset();
    air::install_rules(&mut r);
    for civ in r.civilizations.values_mut() {
        civ.abilities = vec![Ability::KillYields {
            per_strength: Yields {
                gold: 10000,
                ..Yields::ZERO
            },
        }];
    }
    for leader in r.leaders.values_mut() {
        leader.abilities.clear();
    }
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
    g.cities = Default::default();
    g.districts = Default::default();
    g.systems.air = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.cities.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut g.board.plots {
        *p = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (r, g)
}
fn unit(g: &mut Game, owner: u32, kind: UnitKind, plot: PlotId, hp: i32) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind,
        plot,
        hp,
        movement: c6_sim::MovementPoints::from_whole(10),
        attacks_remaining: 1,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn city(g: &mut Game, owner: u32, plot: PlotId) -> CityId {
    let id = g.cities.insert(City {
        owner: PlayerId(owner),
        founder: PlayerId(owner),
        plot,
        hp: 200,
        population: 4,
        territory: [plot].into(),
        ..Default::default()
    });
    legacy_fortifications::perimeter(g, id);
    g.players.get_mut(PlayerId(owner)).unwrap().cities.push(id);
    let tile = g.board.get_mut(plot).unwrap();
    tile.city = Some(id);
    tile.owner = Some(PlayerId(owner));
    id
}
fn sim(r: Ruleset, g: Game) -> Simulator {
    Simulator {
        rules: Arc::new(r),
        game: g,
    }
}
fn gold(g: &Game, owner: u32) -> i32 {
    treasury(g, owner).cents()
}
fn treasury(g: &Game, owner: u32) -> Treasury {
    g.players.get(PlayerId(owner)).unwrap().gold
}
fn attack(s: &Simulator, a: UnitId, b: UnitId) -> Command {
    Command::Attack {
        mode: s.rules.units[s.game.units.get(a).unwrap().kind]
            .attack_modes
            .first()
            .copied()
            .unwrap_or(c6_sim::engine::AttackMode::Melee),
        attacker: a,
        target: AttackTarget::Unit(b),
    }
}
fn kill_count(g: &Game, owner: u32, kind: UnitKind) -> u32 {
    g.systems
        .research_boosts
        .players
        .get(&PlayerId(owner))
        .and_then(|p| p.kills_by_unit.get(&kind))
        .copied()
        .unwrap_or(0)
}
fn execute(s: &mut Simulator, command: Command) {
    s.execute(PlayerId(0), command).unwrap();
}
fn assert_clean(g: &Game, dead: UnitId) {
    assert!(!g.units.contains(dead));
    assert!(g.players.iter().all(|(_, p)| !p.units.contains(&dead)));
    assert!(!g.systems.tactics.units.contains_key(&dead));
    assert!(!g.systems.air.aircraft.contains_key(&dead));
    assert!(
        !g.flow
            .pending_events
            .iter()
            .any(|e| matches!(e, c6_sim::engine::GameEvent::UnitKilled { .. }))
    );
}
#[test]
fn retaliation_and_double_lethal_combat_credit_the_surviving_killer() {
    for defender_hp in [1, 100] {
        let (r, mut g) = fixture();
        let to = g.board.neighbors(PlotId(0))[0];
        let a = unit(&mut g, 0, UnitKind::EagleWarrior, PlotId(0), 1);
        let b = unit(&mut g, 1, UnitKind::EagleWarrior, to, defender_hp);
        let before = [gold(&g, 0), gold(&g, 1)];
        let moment = g.systems.environment.next_moment_event;
        let rng = g.rng.clone();
        let mut s = sim(r, g);
        {
            let command = attack(&s, a, b);
            execute(&mut s, command);
        }
        let attacker_survived = s.game.units.contains(a);
        if defender_hp == 100 {
            assert!(!attacker_survived);
        }
        let (winner, loser, winner_actor, loser_actor) = if attacker_survived {
            (a, b, 0, 1)
        } else {
            (b, a, 1, 0)
        };
        assert_clean(&s.game, loser);
        assert_eq!(kill_count(&s.game, winner_actor, UnitKind::EagleWarrior), 1);
        assert_eq!(kill_count(&s.game, loser_actor, UnitKind::EagleWarrior), 0);
        assert_eq!(
            gold(&s.game, winner_actor),
            before[winner_actor as usize] + 2800
        );
        assert_eq!(gold(&s.game, loser_actor), before[loser_actor as usize]);
        assert!(s.game.units.get(winner).unwrap().experience > 0);
        assert_eq!(s.game.systems.environment.next_moment_event, moment + 1);
        assert_ne!(s.game.rng.gameplay, rng.gameplay);
        assert_eq!(s.game.rng.map, rng.map);
        assert_eq!(s.game.rng.policy, rng.policy);
    }
}

fn city_melee_fixture(
    seed: u64,
    attacker_hp: i32,
    inner_hp: i32,
    walls: bool,
) -> (Simulator, UnitId, CityId, PlotId) {
    let (rules, mut game) = fixture();
    game.board.clear_rivers();
    // A full first ring avoids random border picks when the City Center changes hands.
    let from = PlotId(game.board.width * 3 + 3);
    let to = game.board.neighbors(from)[0];
    let target = city(&mut game, 1, to);
    let far_city = PlotId(game.board.width * (game.board.height - 3) + 3);
    city(&mut game, 1, far_city);
    let center = game.cities.get_mut(target).unwrap();
    center.hp = inner_hp;
    if !walls {
        center.outer_defense.damage = 100;
    }
    game.systems.tactics.strongest_melee.insert(PlayerId(1), 31);
    let attacker = unit(&mut game, 0, UnitKind::Warrior, from, attacker_hp);
    game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(seed);
    (sim(rules, game), attacker, target, to)
}

#[test]
fn stock_city_melee_uses_overkill_and_awards_ties_to_the_attacker() {
    for (seed, retaliation, garrison_hit, attacker_survives) in
        [(0, 24, 33, true), (2, 30, 28, false), (34, 32, 32, true)]
    {
        let (mut sim, attacker, target, plot) = city_melee_fixture(seed, 20, 20, false);
        // Both have about 12 strength, so the rounded hits equal the base rolls.
        let mut expected_rng = sim.game.rng.clone();
        assert_eq!(24 + expected_rng.gameplay.below(12).unwrap(), retaliation);
        assert_eq!(24 + expected_rng.gameplay.below(12).unwrap(), garrison_hit);
        expected_rng.gameplay.below(12);
        let guard = unit(&mut sim.game, 1, UnitKind::Medic, plot, 100);
        let command = Command::Attack {
            attacker,
            mode: c6_sim::engine::AttackMode::Melee,
            target: AttackTarget::Plot(plot),
        };
        sim.validate(PlayerId(0), &command).unwrap();
        execute(&mut sim, command);

        let center = sim.game.cities.get(target).unwrap();
        if attacker_survives {
            let warrior = sim.game.units.get(attacker).unwrap();
            assert_eq!((warrior.hp, warrior.plot), (1, plot));
            assert!(warrior.experience > 0);
            assert_eq!(center.owner, PlayerId(0));
            assert!(sim.game.systems.pending_captures.contains_key(&target));
            assert_clean(&sim.game, guard);
        } else {
            assert_clean(&sim.game, attacker);
            assert_eq!((center.hp, center.owner), (1, PlayerId(1)));
            assert!(!sim.game.systems.pending_captures.contains_key(&target));
            assert!(sim.game.units.contains(guard));
        }
        assert_eq!(sim.game.rng, expected_rng);
    }
}

#[test]
fn stock_city_melee_uses_wall_attenuation_and_applies_outer_damage() {
    let (mut sim, attacker, target, _) = city_melee_fixture(0, 10, 1, true);
    // Half the Outer Defenses are intact. The attenuated Garrison hit is
    // still lethal, but its overkill is smaller than the retaliation's.
    sim.game
        .cities
        .get_mut(target)
        .unwrap()
        .outer_defense
        .damage = 50;
    let mut expected_rng = sim.game.rng.clone();
    for _ in 0..3 {
        expected_rng.gameplay.below(12);
    }
    execute(
        &mut sim,
        Command::Attack {
            attacker,
            mode: c6_sim::engine::AttackMode::Melee,
            target: AttackTarget::City(target),
        },
    );

    assert_clean(&sim.game, attacker);
    let center = sim.game.cities.get(target).unwrap();
    assert_eq!((center.hp, center.owner), (1, PlayerId(1)));
    assert_eq!(center.outer_defense.damage, 54);
    assert_eq!(center.outer_defense.last_damage_turn, Some(sim.game.turn));
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn stock_city_melee_can_leave_a_previously_exhausted_garrison_at_one_hp() {
    let (mut sim, attacker, target, _) = city_melee_fixture(2, 1, 0, false);
    let mut expected_rng = sim.game.rng.clone();
    for _ in 0..3 {
        expected_rng.gameplay.below(12);
    }
    execute(
        &mut sim,
        Command::Attack {
            attacker,
            mode: c6_sim::engine::AttackMode::Melee,
            target: AttackTarget::City(target),
        },
    );

    assert_clean(&sim.game, attacker);
    let center = sim.game.cities.get(target).unwrap();
    assert_eq!((center.hp, center.owner), (1, PlayerId(1)));
    assert!(!sim.game.systems.pending_captures.contains_key(&target));
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn city_bombardment_death_and_survivor_xp() {
    for hp in [1, 100] {
        let (r, mut g) = fixture();
        let to = g.board.neighbors(PlotId(0))[0];
        let c = city(&mut g, 0, PlotId(0));
        let b = unit(&mut g, 1, UnitKind::Warrior, to, hp);
        let before = gold(&g, 0);
        let moment = g.systems.environment.next_moment_event;
        let mut expected = g.rng.clone();
        expected.gameplay.below(12);
        let mut s = sim(r, g);
        execute(
            &mut s,
            Command::System(SystemCommand::Tactics(tactics::Command::CityRangedAttack {
                city: c,
                target: b,
            })),
        );
        if hp == 1 {
            assert_clean(&s.game, b);
            assert_eq!(gold(&s.game, 0), before + 2000);
            assert_eq!(s.game.systems.environment.next_moment_event, moment + 1);
        } else {
            assert_eq!(s.game.units.get(b).unwrap().experience, 2);
            assert_eq!(gold(&s.game, 0), before);
        }
        assert_eq!(s.game.rng, expected);
    }
}

#[test]
fn stock_plot_melee_resolves_an_exposed_standalone_great_person() {
    use c6_sim::culture::{Person, PersonLocation};
    use c6_sim::engine::AttackMode;

    for retreat in [true, false] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        let home = PlotId((game.board.plots.len() - 1) as u32);
        if retreat {
            let city = city(&mut game, 1, home);
            let center = game.districts.insert(District {
                city,
                kind: DistrictKind::CityCenter,
                plot: home,
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(center);
            game.board.get_mut(home).unwrap().district = Some(center);
        }
        let attacker = unit(&mut game, 0, UnitKind::Warrior, from, 53);
        game.systems.culture.people.push(Person {
            definition: c6_sim::culture::PersonDefId::Timur,
            owner: PlayerId(1),
            location: PersonLocation::OnMap {
                plot: to,
                movement: c6_sim::MovementPoints::ONE,
                embarked: false,
            },
            charges: 1,
            activations: 0,
            charge_grants: Default::default(),
        });
        c6_sim::visibility::refresh_visibility(&rules, &mut game);
        let rng = game.rng.clone();
        let mut sim = sim(rules, game);
        let order = Command::Attack {
            attacker,
            mode: AttackMode::Melee,
            target: AttackTarget::Plot(to),
        };
        let serialized = serde_json::to_vec(&order).unwrap();
        let order = serde_json::from_slice(&serialized).unwrap();
        let view = sim.player_view().unwrap();
        assert!(view.allows(&order).unwrap());
        assert!(view.action_space().unwrap().contains(&order));
        sim.execute(actor, order).unwrap();

        let fighting_unit = sim.game.units.get(attacker).unwrap();
        assert_eq!(fighting_unit.plot, to);
        assert_eq!(fighting_unit.hp, 53);
        assert_eq!(fighting_unit.attacks_remaining, 1);
        let person = &sim.game.systems.culture.people[0];
        if retreat {
            assert_eq!(person.on_map(), Some((home, c6_sim::MovementPoints::ZERO)));
            assert_eq!(person.charges, 1);
        } else {
            assert_eq!(person.location, PersonLocation::Retired);
        }
        assert_eq!(sim.game.rng, rng);
    }
}

#[test]
fn a_direct_land_melee_attack_resolves_civilian_retreat_before_advancing() {
    for retreat in [true, false] {
        let (rules, mut game) = fixture();
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        let home = PlotId((game.board.plots.len() - 1) as u32);
        if retreat {
            let city = city(&mut game, 1, home);
            let center = game.districts.insert(District {
                city,
                kind: DistrictKind::CityCenter,
                plot: home,
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(center);
            game.board.get_mut(home).unwrap().district = Some(center);
        }
        let attacker = unit(&mut game, 0, UnitKind::Warrior, from, 53);
        let naturalist = unit(&mut game, 1, UnitKind::Naturalist, to, 84);
        game.units.get_mut(naturalist).unwrap().charges = 1;
        c6_sim::visibility::refresh_visibility(&rules, &mut game);
        let rng = game.rng.clone();
        let mut simulator = sim(rules, game);
        let command = attack(&simulator, attacker, naturalist);
        assert!(simulator.player_view().unwrap().allows(&command).unwrap());
        execute(&mut simulator, command);

        let warrior = simulator.game.units.get(attacker).unwrap();
        assert_eq!(warrior.plot, to);
        assert_eq!(warrior.attacks_remaining, 1);
        assert_eq!(warrior.hp, 53);
        if retreat {
            let survivor = simulator.game.units.get(naturalist).unwrap();
            assert_eq!(survivor.owner, PlayerId(1));
            assert_eq!(survivor.plot, home);
            assert_eq!(survivor.movement, c6_sim::MovementPoints::ZERO);
            assert_eq!((survivor.hp, survivor.charges), (84, 1));
        } else {
            assert_clean(&simulator.game, naturalist);
        }
        assert_eq!(simulator.game.rng, rng);
    }
}

#[test]
fn embarkation_checks_placement_before_resolving_hostile_civilians() {
    for with_support in [false, true] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let enemy = PlayerId(1);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        game.board.get_mut(to).unwrap().terrain = Terrain::Coast;
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(TechnologyId::Shipbuilding);
        let attacker = unit(&mut game, actor.0, UnitKind::Warrior, from, 100);
        let builder = unit(&mut game, enemy.0, UnitKind::Builder, to, 100);
        game.units.get_mut(builder).unwrap().embarked = true;
        if with_support {
            let support = unit(&mut game, enemy.0, UnitKind::BatteringRam, to, 100);
            game.units.get_mut(support).unwrap().embarked = true;
        }
        c6_sim::visibility::refresh_visibility(&rules, &mut game);
        let mut sim = sim(rules, game);
        let result = sim.execute(actor, Command::MoveUnit { unit: attacker, to });
        let warrior = sim.game.units.get(attacker).unwrap();
        if with_support {
            assert!(result.is_err());
            assert_eq!(warrior.plot, from);
            assert!(!warrior.embarked);
            assert_eq!(sim.game.units.get(builder).unwrap().owner, enemy);
        } else {
            assert!(
                result
                    .unwrap()
                    .events
                    .iter()
                    .any(|event| event == "civilian captured")
            );
            assert_eq!(warrior.plot, to);
            assert!(warrior.embarked);
            assert!(!sim.game.units.contains(builder));
        }
    }
}

#[test]
fn stock_armed_melee_counts_all_combat_residents_before_damage() {
    for co_resident in [None, Some(UnitKind::Warrior), Some(UnitKind::Fighter)] {
        let (rules, mut game) = fixture();
        let (actor, enemy) = (PlayerId(0), PlayerId(1));
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        let attacker = unit(&mut game, actor.0, UnitKind::Swordsman, from, 100);
        let defender = unit(&mut game, enemy.0, UnitKind::Warrior, to, 1);
        let builder = unit(&mut game, enemy.0, UnitKind::Builder, to, 100);
        game.units.get_mut(builder).unwrap().charges = 2;
        let other = co_resident.map(|kind| {
            let owner = if kind == UnitKind::Fighter {
                actor
            } else {
                game.players.insert(Player {
                    name: "Neutral".into(),
                    team: Some(17),
                    alive: true,
                    ..game.players.get(actor).unwrap().clone()
                })
            };
            assert!(!c6_sim::query::at_war(&game, actor, owner));
            let resident = unit(&mut game, owner.0, kind, to, 1);
            if kind == UnitKind::Fighter {
                let home = city(&mut game, actor.0, from);
                game.systems.air.aircraft.insert(
                    resident,
                    air::Aircraft {
                        base: air::Base::City(home),
                        patrol: Some(to),
                    },
                );
            }
            resident
        });
        air::reconcile(&rules, &mut game);
        assert!(other.is_none_or(|id| game.units.get(id).is_some_and(|unit| unit.plot == to)));
        c6_sim::visibility::refresh_visibility(&rules, &mut game);
        let mut sim = sim(rules, game);
        let command = attack(&sim, attacker, defender);
        assert!(sim.player_view().unwrap().allows(&command).unwrap());
        sim.validate(actor, &command).unwrap();
        sim.execute(actor, command).unwrap();
        assert_clean(&sim.game, defender);
        if let Some(other) = other {
            assert_eq!(sim.game.units.get(attacker).unwrap().plot, from);
            assert_eq!(sim.game.units.get(builder).unwrap().owner, enemy);
            assert_eq!(sim.game.units.get(other).unwrap().hp, 1);
        } else {
            assert_eq!(sim.game.units.get(attacker).unwrap().plot, to);
            assert_clean(&sim.game, builder);
            let arrivals = sim.game.units.ids_at_plot_in_entry_order(to);
            let [captured, arrived] = arrivals.as_slice() else {
                panic!("expected the captured Builder and attacking Swordsman");
            };
            assert_eq!(*arrived, attacker);
            let captured = sim.game.units.get(*captured).unwrap();
            assert_eq!(
                (captured.owner, captured.kind, captured.charges),
                (actor, UnitKind::Builder, 2)
            );
        }
    }

    // Exercise the partial placement case with an escorted attacker: combat
    // occupants block the advance, but the linked civilian follows the move.
    let (rules, mut game) = fixture();
    let (actor, enemy) = (PlayerId(0), PlayerId(1));
    let neutral = game.players.insert(Player {
        name: "Neutral".into(),
        team: Some(17),
        ..game.players.get(actor).unwrap().clone()
    });
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let attacker = unit(&mut game, actor.0, UnitKind::Swordsman, from, 100);
    let attacking_unit = game.units.get_mut(attacker).unwrap();
    attacking_unit.promotions.insert_id(PromotionId::EliteGuard);
    attacking_unit.attacks_remaining = 2;
    let companion = unit(&mut game, actor.0, UnitKind::BatteringRam, from, 100);
    let defender = unit(&mut game, enemy.0, UnitKind::Warrior, to, 1);
    let support = unit(&mut game, enemy.0, UnitKind::BatteringRam, to, 100);
    unit(&mut game, enemy.0, UnitKind::Warrior, PlotId(100), 100);
    let builder = unit(&mut game, neutral.0, UnitKind::Builder, to, 100);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = sim(rules, game);
    sim.execute(
        actor,
        Command::System(SystemCommand::Tactics(tactics::Command::LinkEscort {
            military: attacker,
            civilian: companion,
        })),
    )
    .unwrap();
    let command = attack(&sim, attacker, defender);
    sim.validate(actor, &command).unwrap();
    let report = sim.execute(actor, command).unwrap();
    assert_clean(&sim.game, defender);
    assert_clean(&sim.game, support);
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "hostile noncapturable unit destroyed")
    );
    assert_eq!(sim.game.units.get(builder).unwrap().plot, to);
    assert_eq!(sim.game.units.get(attacker).unwrap().plot, from);
    assert_eq!(sim.game.units.get(companion).unwrap().plot, to);
    for member in [attacker, companion] {
        assert_eq!(
            sim.game.units.get(member).unwrap().movement,
            c6_sim::MovementPoints::from_whole(9)
        );
    }
    assert_eq!(
        tactics::escort_members(&sim.game, attacker),
        [attacker, companion]
    );
    assert_eq!(tactics::escort(&sim.game, attacker), Some(companion));
    assert_eq!(tactics::escort(&sim.game, companion), Some(attacker));
    let next = sim
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|&candidate| sim.game.board.distance(to, candidate) == Some(1))
        .unwrap();
    let next_defender = unit(&mut sim.game, enemy.0, UnitKind::Warrior, next, 1);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let command = attack(&sim, attacker, next_defender);
    sim.validate(actor, &command).unwrap();
    sim.execute(actor, command).unwrap();
    for member in [attacker, companion] {
        assert_eq!(sim.game.units.get(member).unwrap().plot, next);
    }
}

#[test]
fn double_lethal_cavalry_combat_pays_only_the_surviving_owner() {
    let (mut r, mut g) = fixture();
    for civ in r.civilizations.values_mut() {
        civ.abilities.push(Ability::Rule(
            c6_sim::civilization::traits::Trait::KillerCyrus,
        ));
    }
    let to = g.board.neighbors(PlotId(0))[0];
    let a = unit(&mut g, 0, UnitKind::MandekaluCavalry, PlotId(0), 1);
    let b = unit(&mut g, 1, UnitKind::MandekaluCavalry, to, 1);
    let before = [gold(&g, 0), gold(&g, 1)];
    let strength = r.units[UnitKind::MandekaluCavalry].melee;
    let mut s = sim(r, g);
    {
        let command = attack(&s, a, b);
        execute(&mut s, command);
    }
    let (winner, loser, actor, opponent) = if s.game.units.contains(a) {
        (a, b, 0, 1)
    } else {
        (b, a, 1, 0)
    };
    assert_eq!(s.game.units.get(winner).unwrap().hp, 31);
    assert_clean(&s.game, loser);
    assert_eq!(
        gold(&s.game, actor),
        before[actor as usize] + strength * 200
    );
    assert_eq!(gold(&s.game, opponent), before[opponent as usize]);
}
#[test]
fn boarding_rewards_use_saved_speed_and_require_a_naval_victim() {
    for (saved_speed, victim, terrain, boarding_percent) in [
        (0, UnitKind::Galley, Terrain::Coast, 100),
        (67, UnitKind::Galley, Terrain::Coast, 67),
        (300, UnitKind::Galley, Terrain::Coast, 300),
        (300, UnitKind::Warrior, Terrain::Grassland, 0),
    ] {
        let (r, mut g) = fixture();
        g.systems.environment.speed_percent = saved_speed;
        let to = g.board.neighbors(PlotId(0))[0];
        g.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Coast;
        g.board.get_mut(to).unwrap().terrain = terrain;
        let a = unit(&mut g, 0, UnitKind::Privateer, PlotId(0), 100);
        let b = unit(&mut g, 1, victim, to, 1);
        g.units
            .get_mut(a)
            .unwrap()
            .promotions
            .insert_id(PromotionId::Boarding);
        let opening_q8 = 10 * 256 + 1;
        g.players.get_mut(PlayerId(0)).unwrap().gold = Treasury::from_stock_q8(opening_q8);
        let rival_before = treasury(&g, 1);
        let strength = r.units[victim].melee;
        let mut s = sim(r, g);
        let command = attack(&s, a, b);
        execute(&mut s, command);
        assert_clean(&s.game, b);
        let ordinary_reward_q8 = strength * 256;
        let boarding_reward_q8 = strength * boarding_percent * 256 / 100;
        assert_eq!(
            treasury(&s.game, 0),
            Treasury::from_stock_q8(opening_q8 + ordinary_reward_q8 + boarding_reward_q8),
        );
        assert_eq!(treasury(&s.game, 1), rival_before);
    }
}

#[test]
fn double_lethal_naval_combat_pays_boarding_gold_only_if_the_raider_survives() {
    let (r, mut g) = fixture();
    g.systems.environment.speed_percent = 150;
    let to = g.board.neighbors(PlotId(0))[0];
    for p in [PlotId(0), to] {
        g.board.get_mut(p).unwrap().terrain = Terrain::Coast;
    }
    let a = unit(&mut g, 0, UnitKind::Galley, PlotId(0), 1);
    let b = unit(&mut g, 1, UnitKind::Privateer, to, 1);
    g.units
        .get_mut(b)
        .unwrap()
        .promotions
        .insert_id(PromotionId::Boarding);
    let before = [gold(&g, 0), gold(&g, 1)];
    let galley_strength = r.units[UnitKind::Galley].melee;
    let mut control = sim(r.clone(), g.clone());
    control
        .game
        .units
        .get_mut(b)
        .unwrap()
        .promotions
        .remove_id(PromotionId::Boarding);
    let command = attack(&control, a, b);
    execute(&mut control, command);
    let mut s = sim(r, g);
    let command = attack(&s, a, b);
    execute(&mut s, command);
    if let Some(survivor) = s.game.units.get(a) {
        assert_eq!(survivor.hp, 1);
        assert_clean(&s.game, b);
        assert_eq!(gold(&s.game, 0), gold(&control.game, 0));
        assert_eq!(gold(&s.game, 1), before[1]);
    } else {
        assert_eq!(s.game.units.get(b).unwrap().hp, 1);
        assert_clean(&s.game, a);
        assert_eq!(gold(&s.game, 0), before[0]);
        assert_eq!(
            gold(&s.game, 1),
            gold(&control.game, 1) + galley_strength * 150
        );
    }
}

#[test]
fn boarding_compatibility_callback_scales_and_bounds_treasury_credit() {
    let (_, mut g) = fixture();
    g.systems.environment.speed_percent = 67;
    let a = unit(&mut g, 0, UnitKind::Privateer, PlotId(0), 100);
    g.units
        .get_mut(a)
        .unwrap()
        .promotions
        .insert_id(PromotionId::Boarding);
    let opening_q8 = 10 * 256 + 1;
    g.players.get_mut(PlayerId(0)).unwrap().gold = Treasury::from_stock_q8(opening_q8);
    tactics::on_naval_kill(&mut g, a, -1);
    assert_eq!(treasury(&g, 0), Treasury::from_stock_q8(opening_q8));
    tactics::on_naval_kill(&mut g, a, 31);
    assert_eq!(
        treasury(&g, 0),
        Treasury::from_stock_q8(opening_q8 + 31 * 67 * 256 / 100),
    );
    tactics::on_naval_kill(&mut g, a, i32::MAX);
    assert_eq!(treasury(&g, 0), Treasury::from_stock_q8(i32::MAX));
}

#[test]
fn religious_promotion_yields_use_shared_defeat_callbacks() {
    let (r, mut g) = fixture();
    let to = g.board.neighbors(PlotId(0))[0];
    let a = unit(&mut g, 0, UnitKind::Nihang, PlotId(0), 100);
    let b = unit(&mut g, 1, UnitKind::Warrior, to, 1);
    g.units
        .get_mut(a)
        .unwrap()
        .promotions
        .insert_id(PromotionId::TrehsoolMukh);
    let faith = g.players.get(PlayerId(0)).unwrap().faith.hundredths();
    let mut s = sim(r, g);
    {
        let command = attack(&s, a, b);
        execute(&mut s, command);
    }
    assert_clean(&s.game, b);
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().faith.hundredths(),
        faith + 1000
    );
}

#[test]
fn forcing_a_protected_support_target_is_rejected_without_spending_rng() {
    let (mut r, mut g) = fixture();
    let to = g.board.neighbors(PlotId(0))[0];
    let a = unit(&mut g, 0, UnitKind::SpecOps, PlotId(0), 100);
    let b = unit(&mut g, 1, UnitKind::BatteringRam, to, 100);
    unit(&mut g, 1, UnitKind::Warrior, to, 100);
    r.units.get_mut(UnitKind::SpecOps).unwrap().ranged = 500;
    let rng = g.rng.clone();
    let mut s = sim(r, g);
    {
        let command = attack(&s, a, b);
        assert!(s.execute(PlayerId(0), command).is_err());
    }
    assert_eq!(s.game.units.get(b).unwrap().hp, 100);
    assert_eq!(s.game.rng, rng);
}

#[test]
fn stock_ordinary_spec_ops_fire_selects_the_escorting_combat_unit() {
    let (mut r, mut g) = fixture();
    let plot = g.board.neighbors(PlotId(0))[0];
    let attacker = unit(&mut g, 0, UnitKind::SpecOps, PlotId(0), 100);
    let support = unit(&mut g, 1, UnitKind::BatteringRam, plot, 100);
    let guard = unit(&mut g, 1, UnitKind::Warrior, plot, 100);
    r.units.get_mut(UnitKind::SpecOps).unwrap().ranged = 500;
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let mut sim = sim(r, g);
    let forced_support = attack(&sim, attacker, support);
    let order = Command::Attack {
        attacker,
        mode: c6_sim::engine::AttackMode::Ranged,
        target: AttackTarget::Plot(plot),
    };
    assert!(!sim.player_view().unwrap().allows(&forced_support).unwrap());
    assert!(sim.validate(PlayerId(0), &forced_support).is_err());
    assert!(
        sim.validate(PlayerId(0), &attack(&sim, attacker, guard))
            .is_ok()
    );
    execute(&mut sim, order);
    assert_clean(&sim.game, guard);
    assert_eq!(sim.game.units.get(support).unwrap().hp, 100);
}

#[test]
fn surviving_killer_heals_once_and_defeated_escort_detaches() {
    let (mut r, mut g) = fixture();
    let to = g.board.neighbors(PlotId(0))[0];
    let civ = g
        .players
        .get(PlayerId(0))
        .unwrap()
        .major_civilization()
        .unwrap();
    r.civilizations
        .get_mut(civ)
        .unwrap()
        .abilities
        .push(Ability::Rule(
            c6_sim::civilization::traits::Trait::KillerCyrus,
        ));
    let a = unit(&mut g, 0, UnitKind::Archer, PlotId(0), 50);
    let b = unit(&mut g, 1, UnitKind::Warrior, to, 1);
    let escort = unit(&mut g, 1, UnitKind::Builder, to, 100);
    let link = tactics::Command::LinkEscort {
        military: b,
        civilian: escort,
    };
    tactics::validate(&r, &g, PlayerId(1), &link).unwrap();
    tactics::apply(&r, &mut g, PlayerId(1), link);
    let mut s = sim(r, g);
    {
        let command = attack(&s, a, b);
        execute(&mut s, command);
    }
    assert_clean(&s.game, b);
    assert_eq!(s.game.units.get(a).unwrap().hp, 80);
    assert_eq!(tactics::escort(&s.game, escort), None);
}

#[test]
fn successful_eagle_capture_keeps_builder_and_has_one_capture_roll() {
    let (r, mut g) = fixture();
    let to = g.board.neighbors(PlotId(0))[0];
    let a = unit(&mut g, 0, UnitKind::EagleWarrior, PlotId(0), 100);
    let b = unit(&mut g, 1, UnitKind::Warrior, to, 1);
    g.rng.gameplay = c6_sim::rng::Rng::new(0);
    let mut expected = g.rng.clone();
    expected.gameplay.below(12);
    expected.gameplay.below(12);
    assert_eq!(expected.gameplay.below(200), Some(79)); // Below the 140/200 Eagle capture chance.
    let mut s = sim(r, g);
    {
        let command = attack(&s, a, b);
        execute(&mut s, command);
    }
    assert_clean(&s.game, b);
    let builders: Vec<_> = s
        .game
        .units
        .iter()
        .filter(|(_, u)| u.owner == PlayerId(0) && u.kind == UnitKind::Builder)
        .collect();
    assert_eq!(builders.len(), 1);
    assert_eq!(builders[0].1.plot, to);
    assert_eq!(s.game.units.get(a).unwrap().plot, to);
    assert_eq!(s.game.rng, expected);
}
#[test]
fn successful_mongol_capture_uses_freed_slot_before_attacker_advances() {
    let (mut r, mut g) = fixture();
    let to = g.board.neighbors(PlotId(0))[0];
    let civ = g
        .players
        .get(PlayerId(0))
        .unwrap()
        .major_civilization()
        .unwrap();
    r.civilizations
        .get_mut(civ)
        .unwrap()
        .abilities
        .push(Ability::Rule(
            c6_sim::civilization::traits::Trait::MongolHorde,
        ));
    let a = unit(&mut g, 0, UnitKind::Horseman, PlotId(0), 100);
    let b = unit(&mut g, 1, UnitKind::Horseman, to, 1);
    g.rng.gameplay = c6_sim::rng::Rng::new(4);
    let mut expected = g.rng.clone();
    expected.gameplay.below(12);
    expected.gameplay.below(12);
    assert_eq!(expected.gameplay.below(100), Some(47));
    let mut s = sim(r, g);
    {
        let command = attack(&s, a, b);
        execute(&mut s, command);
    }
    assert_clean(&s.game, b);
    let captured: Vec<_> = s
        .game
        .units
        .iter()
        .filter(|(id, u)| *id != a && u.owner == PlayerId(0) && u.kind == UnitKind::Horseman)
        .collect();
    assert_eq!(captured.len(), 1);
    let captured = captured[0].1;
    assert_eq!(captured.plot, to);
    assert_eq!(captured.hp, 50);
    assert!(captured.movement.is_empty());
    assert_eq!(s.game.units.get(a).unwrap().plot, to);
    assert_eq!(s.game.rng, expected);
    assert_eq!(
        s.game
            .units
            .iter()
            .filter(|(_, u)| u.owner == PlayerId(0) && u.plot == to)
            .count(),
        2
    );
}
