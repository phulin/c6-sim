//! End-to-end command regressions for the simulator's shared military defeat policy.
use c6_sim::model::DistrictKind;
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
fn unit(g: &mut Game, owner: u32, kind: &str, plot: PlotId, hp: i32) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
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
        mode: s.rules.units[s.game.units.get(a).unwrap().kind.as_str()]
            .attack_modes
            .first()
            .copied()
            .unwrap_or(c6_sim::engine::AttackMode::Melee),
        attacker: a,
        target: AttackTarget::Unit(b),
    }
}
fn kill_count(g: &Game, owner: u32, kind: &str) -> u32 {
    g.systems
        .research_boosts
        .players
        .get(&PlayerId(owner))
        .and_then(|p| p.kills_by_unit.get(kind))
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
fn ordinary_melee_and_ranged_rewards_once_and_cleanup() {
    for kind in ["warrior", "archer"] {
        let (r, mut g) = fixture();
        let to = g.board.neighbors(PlotId(0))[0];
        let a = unit(&mut g, 0, kind, PlotId(0), 100);
        let b = unit(&mut g, 1, "warrior", to, 1);
        g.systems.tactics.promotion_levels.insert(b, 2);
        let before = gold(&g, 0);
        let moment = g.systems.environment.next_moment_event;
        let mut s = sim(r, g);
        {
            let command = attack(&s, a, b);
            execute(&mut s, command);
        }
        assert_clean(&s.game, b);
        let wire = serde_json::to_value(&s.game.units).unwrap();
        let held = &wire["owner_rosters"]["1"]["slots"][0];
        assert_eq!(held["id"], serde_json::json!(b));
        assert_eq!(held["unit"]["kind"], "warrior");
        assert_eq!(held["unit"]["owner"], 1);
        assert_eq!(kill_count(&s.game, 0, kind), 1);
        assert_eq!(gold(&s.game, 0), before + 2000);
        assert_eq!(s.game.systems.environment.next_moment_event, moment + 1);
        assert!(s.game.units.get(a).unwrap().experience > 0);
        let state = serde_json::to_string(&s.game).unwrap();
        assert!(s.execute(PlayerId(0), attack(&s, a, b)).is_err());
        assert_eq!(serde_json::to_string(&s.game).unwrap(), state);
    }
}
#[test]
fn retaliation_and_double_lethal_combat_credit_the_surviving_killer() {
    for defender_hp in [1, 100] {
        let (r, mut g) = fixture();
        let to = g.board.neighbors(PlotId(0))[0];
        let a = unit(&mut g, 0, "eagle_warrior", PlotId(0), 1);
        let b = unit(&mut g, 1, "eagle_warrior", to, defender_hp);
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
        assert_eq!(kill_count(&s.game, winner_actor, "eagle_warrior"), 1);
        assert_eq!(kill_count(&s.game, loser_actor, "eagle_warrior"), 0);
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

#[test]
fn stock_double_lethal_melee_keeps_the_lower_excess_at_one_hp() {
    for (seed, attacker_hp, defender_hp, attacker_survives) in [
        (0, 10, 10, false),
        (2, 10, 10, true),
        (34, 10, 10, true),
        (11, 5, 15, false),
    ] {
        let (rules, mut game) = fixture();
        game.board.clear_rivers();
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        let attacker = unit(&mut game, 0, "warrior", from, attacker_hp);
        let defender = unit(&mut game, 1, "warrior", to, defender_hp);
        game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(seed);
        let mut rng = game.rng.clone();
        rng.gameplay.below(12);
        rng.gameplay.below(12);
        let mut sim = sim(rules, game);
        let command = attack(&sim, attacker, defender);
        execute(&mut sim, command);

        let (survivor, defeated, owner) = if attacker_survives {
            (attacker, defender, 0)
        } else {
            (defender, attacker, 1)
        };
        assert_eq!(sim.game.units.get(survivor).unwrap().hp, 1, "seed {seed}");
        assert_eq!(sim.game.units.get(survivor).unwrap().plot, to);
        assert_clean(&sim.game, defeated);
        assert_eq!(kill_count(&sim.game, owner, "warrior"), 1);
        assert_eq!(kill_count(&sim.game, 1 - owner, "warrior"), 0);
        assert_eq!(sim.game.rng, rng);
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
    let attacker = unit(&mut game, 0, "warrior", from, attacker_hp);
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
        let guard = unit(&mut sim.game, 1, "medic", plot, 100);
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
fn stock_city_melee_checks_protection_after_choosing_the_survivor() {
    let (mut sim, attacker, target, plot) = city_melee_fixture(34, 20, 20, false);
    let from = sim.game.units.get(attacker).unwrap().plot;
    sim.game.players.get_mut(PlayerId(0)).unwrap().kind = PlayerKind::CityState;
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .capital_identity = Some(c6_sim::capital::CapitalIdentity {
        first_founded_plot: plot,
        domination_city: target,
    });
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

    let center = sim.game.cities.get(target).unwrap();
    assert_eq!((center.hp, center.owner), (1, PlayerId(1)));
    assert!(!sim.game.systems.pending_captures.contains_key(&target));
    let warrior = sim.game.units.get(attacker).unwrap();
    assert_eq!((warrior.hp, warrior.plot), (1, from));
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn stock_district_melee_winner_pillages_the_encampment_and_keeps_its_city() {
    let (rules, mut game) = fixture();
    game.board.clear_rivers();
    let from = PlotId(0);
    let plot = game.board.neighbors(from)[0];
    let parent_city = city(&mut game, 1, PlotId(100));
    let district = game.districts.insert(District {
        city: parent_city,
        kind: DistrictKind::Encampment,
        plot,
        fortification: Some(c6_sim::fortifications::DistrictFortification {
            inner_hp: 10,
            outer: c6_sim::fortifications::OuterDefense {
                damage: 100,
                ..Default::default()
            },
            ..Default::default()
        }),
        ..Default::default()
    });
    let parent = game.cities.get_mut(parent_city).unwrap();
    parent.districts.push(district);
    parent.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(PlayerId(1));
    tile.district = Some(district);
    game.systems.tactics.strongest_melee.insert(PlayerId(1), 30);
    let attacker = unit(&mut game, 0, "warrior", from, 10);
    let guard = unit(&mut game, 1, "warrior", plot, 100);
    game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(34);
    let mut expected_rng = game.rng.clone();
    assert_eq!(expected_rng.gameplay.below(12), Some(8));
    assert_eq!(expected_rng.gameplay.below(12), Some(8));
    let mut sim = sim(rules, game);
    execute(
        &mut sim,
        Command::Attack {
            attacker,
            mode: c6_sim::engine::AttackMode::Melee,
            target: AttackTarget::District(district),
        },
    );

    let warrior = sim.game.units.get(attacker).unwrap();
    assert_eq!((warrior.hp, warrior.plot), (1, plot));
    let encampment = sim.game.districts.get(district).unwrap();
    assert!(encampment.pillaged);
    assert_eq!(encampment.fortification.as_ref().unwrap().inner_hp, 0);
    assert_clean(&sim.game, guard);
    assert_eq!(sim.game.cities.get(parent_city).unwrap().owner, PlayerId(1));
    assert!(sim.game.systems.pending_captures.is_empty());
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn city_bombardment_death_and_survivor_xp() {
    for hp in [1, 100] {
        let (r, mut g) = fixture();
        let to = g.board.neighbors(PlotId(0))[0];
        let c = city(&mut g, 0, PlotId(0));
        let b = unit(&mut g, 1, "warrior", to, hp);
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
fn ranged_target_selection_distinguishes_a_weakened_defender_from_an_unarmed_unit() {
    for (base_melee, feature, surviving_hp) in [
        (27, None, Some(69)),
        (2, Some(Feature::Marsh), None),
        (0, None, Some(100)),
    ] {
        let (mut rules, mut game) = fixture();
        let to = game.board.neighbors(PlotId(0))[0];
        game.board.get_mut(to).unwrap().feature = feature;
        rules.units.get_mut("warrior").unwrap().melee = base_melee;
        let a = unit(&mut game, 0, "archer", PlotId(0), 100);
        let b = unit(&mut game, 1, "warrior", to, 100);
        game.rng.gameplay.state = 3;
        let mut expected_rng = game.rng.clone();
        if base_melee > 0 {
            assert_eq!(24 + expected_rng.gameplay.below(12).unwrap(), 33);
        }
        let mut sim = sim(rules, game);
        let command = attack(&sim, a, b);
        if base_melee == 0 {
            assert!(sim.execute(PlayerId(0), command).is_err());
        } else {
            execute(&mut sim, command);
        }

        assert_eq!(sim.game.units.get(b).map(|unit| unit.hp), surviving_hp);
        assert_eq!(sim.game.rng, expected_rng);
    }
}

#[test]
fn city_retaliation_uses_city_owner_and_no_unit_capture_policy() {
    let (r, mut g) = fixture();
    let to = g.board.neighbors(PlotId(0))[0];
    let c = city(&mut g, 1, to);
    let a = unit(&mut g, 0, "eagle_warrior", PlotId(0), 1);
    let before = gold(&g, 1);
    let mut expected = g.rng.clone();
    expected.gameplay.below(12);
    expected.gameplay.below(12);
    expected.gameplay.below(12);
    let mut s = sim(r, g);
    execute(
        &mut s,
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker: a,
            target: AttackTarget::City(c),
        },
    );
    assert_clean(&s.game, a);
    assert_eq!(gold(&s.game, 1), before + 2800);
    assert_eq!(s.game.rng, expected);
}
#[test]
fn exposed_support_melee_rolls_once_and_advances_at_ordinary_movement_cost() {
    for (kind, authored) in [
        ("battering_ram", false),
        ("anti_air_gun", false),
        ("medic", true),
    ] {
        let (mut r, mut g) = fixture();
        if authored {
            let definition = r.units.get_mut(kind).unwrap();
            definition.class = c6_sim::rules::UnitClass::Ranged;
            definition.formation_class = Some(c6_sim::rules::FormationClass::Support);
        }
        let from = PlotId(0);
        let to = g.board.neighbors(from)[0];
        g.board.get_mut(to).unwrap().hills = true;
        let a = unit(&mut g, 0, "warrior", from, 53);
        let b = unit(&mut g, 1, kind, to, 100);
        let moment = g.systems.environment.next_moment_event;
        let weariness = g.systems.diplomacy.weariness_by_war.clone();
        let mut rng = g.rng.clone();
        rng.gameplay.below(12);
        let mut s = sim(r, g);
        let command = attack(&s, a, b);
        execute(&mut s, command);

        assert_clean(&s.game, b);
        let attacker = s.game.units.get(a).unwrap();
        assert_eq!(attacker.hp, 53);
        assert_eq!(attacker.plot, to);
        assert_eq!(attacker.movement, c6_sim::MovementPoints::from_whole(8));
        assert_eq!(attacker.attacks_remaining, 1);
        assert_eq!(attacker.experience, 0);
        assert_eq!(attacker.activity, UnitActivity::Active);
        assert_eq!(s.game.systems.diplomacy.weariness_by_war, weariness);
        assert_eq!(s.game.systems.environment.next_moment_event, moment + 1);
        assert_eq!(kill_count(&s.game, 0, "warrior"), 1);
        assert_eq!(s.game.rng, rng);
    }
}
#[test]
fn exposed_support_melee_resolves_defeat_even_when_advance_is_blocked() {
    for (blocker_owner, blocker_kind) in [(1, "builder"), (0, "warrior")] {
        let (r, mut g) = fixture();
        let from = PlotId(0);
        let to = g.board.neighbors(from)[0];
        let a = unit(&mut g, 0, "warrior", from, 53);
        let b = unit(&mut g, 1, "medic", to, 100);
        let blocker = unit(&mut g, blocker_owner, blocker_kind, to, 100);
        let attacker = g.units.get_mut(a).unwrap();
        attacker.fortified = true;
        attacker.fortified_turns = 2;
        if blocker_owner == 0 {
            attacker.standing_order = StandingOrder::AutomateExploration;
        }
        let mut rng = g.rng.clone();
        rng.gameplay.below(12);
        let mut s = sim(r, g);
        let command = attack(&s, a, b);
        let report = s.execute(PlayerId(0), command).unwrap();

        assert!(
            report
                .events
                .contains(&format!("Unit {} defeated Support unit {}", a.0, b.0))
        );
        assert_clean(&s.game, b);
        let attacker = s.game.units.get(a).unwrap();
        assert_eq!(attacker.hp, 53);
        assert_eq!(attacker.plot, from);
        assert_eq!(attacker.movement, c6_sim::MovementPoints::from_whole(10));
        assert_eq!(attacker.attacks_remaining, 1);
        assert_eq!(attacker.experience, 0);
        assert_eq!(attacker.activity, UnitActivity::Idle);
        assert_eq!(attacker.standing_order, StandingOrder::None);
        assert!(!attacker.fortified);
        assert_eq!(attacker.fortified_turns, 0);
        assert_eq!(
            s.game.units.get(blocker).unwrap().owner,
            PlayerId(blocker_owner)
        );
        assert_eq!(s.game.units.get(blocker).unwrap().hp, 100);
        assert_eq!(s.game.rng, rng);
    }
}
#[test]
fn galley_melee_defeats_embarked_support_without_spending_an_attack() {
    let (r, mut g) = fixture();
    let from = PlotId(0);
    let to = g.board.neighbors(from)[0];
    for plot in [from, to] {
        g.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    let attacker = unit(&mut g, 0, "galley", from, 53);
    let target = unit(&mut g, 1, "medic", to, 100);
    g.units.get_mut(target).unwrap().embarked = true;
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let rng = g.rng.clone();
    let weariness = g.systems.diplomacy.weariness_by_war.clone();
    let mut s = sim(r, g);
    let command = attack(&s, attacker, target);
    assert!(s.player_view().unwrap().allows(&command).unwrap());
    execute(&mut s, command);

    assert_clean(&s.game, target);
    let galley = s.game.units.get(attacker).unwrap();
    assert_eq!(galley.hp, 53);
    assert_eq!(galley.plot, to);
    assert_eq!(galley.movement, c6_sim::MovementPoints::from_whole(9));
    assert_eq!(galley.attacks_remaining, 1);
    assert_eq!(galley.experience, 0);
    assert_eq!(s.game.systems.diplomacy.weariness_by_war, weariness);
    assert_eq!(s.game.rng, rng);
}

#[test]
fn exposed_support_melee_advances_past_units_on_other_map_layers() {
    let (r, mut g) = fixture();
    let from = PlotId(0);
    let to = g.board.neighbors(from)[0];
    let a = unit(&mut g, 0, "warrior", from, 100);
    let b = unit(&mut g, 1, "medic", to, 100);
    let missionary = unit(&mut g, 1, "missionary", to, 100);
    let trader = unit(&mut g, 1, "trader", to, 100);
    let mut s = sim(r, g);
    let command = attack(&s, a, b);
    execute(&mut s, command);

    assert_clean(&s.game, b);
    assert_eq!(s.game.units.get(a).unwrap().plot, to);
    for occupant in [missionary, trader] {
        assert_eq!(s.game.units.get(occupant).unwrap().plot, to);
        assert_eq!(s.game.units.get(occupant).unwrap().hp, 100);
    }
}

#[test]
fn a_visible_great_person_participates_in_direct_melee_defender_priority() {
    use c6_sim::culture::{Person, PersonLocation, move_person_to};

    let (rules, mut game) = fixture();
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let other = game
        .board
        .neighbors(to)
        .into_iter()
        .find(|&p| p != from)
        .unwrap();
    let attacker = unit(&mut game, 0, "warrior", from, 100);
    game.systems.culture.people.push(Person {
        definition: "timur".into(),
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
    let target = unit(&mut game, 1, "medic", to, 100);
    unit(&mut game, 1, "warrior", PlotId(100), 100);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut simulator = sim(rules, game);
    let command = attack(&simulator, attacker, target);
    assert!(!simulator.player_view().unwrap().allows(&command).unwrap());
    assert!(simulator.validate(PlayerId(0), &command).is_err());
    for plot in [other, to] {
        move_person_to(&mut simulator.game, 0, plot, c6_sim::MovementPoints::ZERO);
    }
    assert!(simulator.player_view().unwrap().allows(&command).unwrap());
    execute(&mut simulator, command);

    assert_clean(&simulator.game, target);
    assert_eq!(simulator.game.units.get(attacker).unwrap().plot, from);
    assert_eq!(
        simulator.game.systems.culture.people[0].on_map().unwrap().0,
        to
    );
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
        let attacker = unit(&mut game, 0, "warrior", from, 53);
        game.systems.culture.people.push(Person {
            definition: "timur".into(),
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
fn a_direct_land_melee_attack_captures_an_exposed_builder() {
    let (rules, mut game) = fixture();
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let attacker = unit(&mut game, 0, "warrior", from, 53);
    let builder = unit(&mut game, 1, "builder", to, 84);
    game.units.get_mut(builder).unwrap().charges = 2;
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let rng = game.rng.clone();
    let mut simulator = sim(rules, game);
    let command = attack(&simulator, attacker, builder);
    assert!(simulator.player_view().unwrap().allows(&command).unwrap());
    execute(&mut simulator, command);

    assert_clean(&simulator.game, builder);
    let warrior = simulator.game.units.get(attacker).unwrap();
    assert_eq!(warrior.plot, to);
    assert_eq!(warrior.attacks_remaining, 1);
    assert_eq!(warrior.hp, 53);
    let (_, captive) = simulator
        .game
        .units
        .iter()
        .find(|(_, u)| u.kind == "builder")
        .unwrap();
    assert_eq!(
        (captive.owner, captive.plot, captive.hp, captive.charges),
        (PlayerId(0), to, 84, 2)
    );
    assert_eq!(simulator.game.rng, rng);
}

#[test]
fn a_naval_defender_in_a_canal_preempts_a_land_melee_attack_on_support() {
    let (rules, mut game) = fixture();
    let to = PlotId(game.board.width * 2 + 2);
    let hex = game.board.hex(to).unwrap();
    let neighbor = |direction| game.board.id_at(hex.neighbor(direction)).unwrap();
    let from = neighbor(1);
    let mut ports = [neighbor(0), neighbor(3)];
    ports.sort();
    for port in ports {
        game.board.get_mut(port).unwrap().terrain = Terrain::Coast;
    }
    let city = city(&mut game, 1, PlotId(0));
    let canal = game.districts.insert(District {
        city,
        kind: DistrictKind::Canal,
        plot: to,
        layout: DistrictLayout::NavalPassage { ports },
        ..District::default()
    });
    let host = game.cities.get_mut(city).unwrap();
    host.districts.push(canal);
    host.territory.insert(to);
    let tile = game.board.get_mut(to).unwrap();
    tile.owner = Some(PlayerId(1));
    tile.district = Some(canal);
    assert!(c6_sim::canals::naval_passage(&rules, &game, to));
    let attacker = unit(&mut game, 0, "warrior", from, 100);
    let support = unit(&mut game, 1, "medic", to, 100);
    let galley = unit(&mut game, 1, "galley", to, 1);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let simulator = sim(rules, game);
    for target in [support, galley] {
        let command = attack(&simulator, attacker, target);
        assert!(!simulator.player_view().unwrap().allows(&command).unwrap());
        assert!(simulator.validate(PlayerId(0), &command).is_err());
    }
    let order = Command::Attack {
        attacker,
        mode: c6_sim::engine::AttackMode::Melee,
        target: AttackTarget::Plot(to),
    };
    assert!(!simulator.player_view().unwrap().allows(&order).unwrap());
    assert!(simulator.validate(PlayerId(0), &order).is_err());
}

#[test]
fn direct_melee_defeats_a_builder_before_the_linked_formation_advances() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let attacker = unit(&mut game, actor.0, "warrior", from, 100);
    let support = unit(&mut game, actor.0, "medic", from, 100);
    let builder = unit(&mut game, 1, "builder", to, 100);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let rng = game.rng.clone();
    let mut simulator = sim(rules, game);
    execute(
        &mut simulator,
        Command::System(SystemCommand::Tactics(tactics::Command::LinkEscort {
            military: attacker,
            civilian: support,
        })),
    );
    let command = attack(&simulator, attacker, builder);
    assert!(simulator.player_view().unwrap().allows(&command).unwrap());
    execute(&mut simulator, command);

    assert_clean(&simulator.game, builder);
    assert!(
        !simulator
            .game
            .units
            .iter()
            .any(|(_, unit)| unit.kind == "builder")
    );
    for id in [attacker, support] {
        assert_eq!(simulator.game.units.get(id).unwrap().plot, to);
    }
    assert_eq!(simulator.game.rng, rng);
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
        let attacker = unit(&mut game, 0, "warrior", from, 53);
        let naturalist = unit(&mut game, 1, "naturalist", to, 84);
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
fn exposed_support_melee_does_not_change_barbarian_outpost_boldness() {
    use c6_sim::npc::{Camp, CampKind, CampTribeName, CampTribeNameVariant, CampUnit, Role};

    let (r, mut g) = fixture();
    let barbarian = g.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        ..Player::default()
    });
    let from = PlotId(0);
    let to = g.board.neighbors(from)[0];
    let camp = PlotId((g.board.plots.len() - 1) as u32);
    g.world.camps.insert(camp, Camp::default());
    let npc = &mut g.systems.npc;
    npc.camp_history.push(camp);
    npc.camp_tribe_names.insert(
        0,
        CampTribeName {
            kind: CampKind::Land,
            variant: CampTribeNameVariant::One,
        },
    );
    let scouting = g.world.camps[&camp].scouting.clone();
    let a = unit(&mut g, 0, "warrior", from, 100);
    let b = unit(&mut g, barbarian.0, "medic", to, 100);
    g.systems.npc.units.insert(
        b,
        CampUnit {
            home: camp,
            role: Role::Guardian,
        },
    );
    let mut s = sim(r, g);
    let command = attack(&s, a, b);
    execute(&mut s, command);

    assert_clean(&s.game, b);
    assert_eq!(s.game.world.camps[&camp].scouting, scouting);
    assert_eq!(s.game.units.get(a).unwrap().experience, 0);
}
#[test]
fn incidental_support_removal_uses_no_additional_damage_roll() {
    for ordinary_combat in [false, true] {
        let (r, mut g) = fixture();
        let to = g.board.neighbors(PlotId(0))[0];
        let a = unit(&mut g, 0, "warrior", PlotId(0), 100);
        let b = unit(&mut g, 1, "battering_ram", to, 100);
        let mut rng = g.rng.clone();
        let command = if ordinary_combat {
            let defender = unit(&mut g, 1, "warrior", to, 1);
            rng.gameplay.below(12);
            rng.gameplay.below(12);
            Command::Attack {
                attacker: a,
                target: AttackTarget::Unit(defender),
                mode: c6_sim::engine::AttackMode::Melee,
            }
        } else {
            Command::MoveUnit { unit: a, to }
        };
        let mut s = sim(r, g);
        execute(&mut s, command);

        assert_clean(&s.game, b);
        assert_eq!(s.game.units.get(a).unwrap().plot, to);
        assert_eq!(
            kill_count(&s.game, 0, "warrior"),
            if ordinary_combat { 2 } else { 1 }
        );
        assert_eq!(s.game.rng, rng);
    }
}

#[test]
fn move_and_melee_advance_resolve_mixed_noncombat_residents_in_reverse_entry_order() {
    use c6_sim::{
        MovementPoints,
        culture::{Person, PersonLocation, move_person_to},
        engine::AttackMode,
    };

    for melee in [false, true] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let enemy = PlayerId(1);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        let retreat = PlotId(36);
        city(&mut game, enemy.0, retreat);
        let attacker = unit(&mut game, actor.0, "warrior", from, 100);
        let first_builder = unit(&mut game, enemy.0, "builder", to, 68);
        game.units.get_mut(first_builder).unwrap().charges = 2;
        game.systems.culture.people.push(Person {
            definition: "boudica".into(),
            owner: enemy,
            charges: 1,
            activations: 0,
            location: PersonLocation::OnMap {
                plot: from,
                movement: MovementPoints::ZERO,
                embarked: false,
            },
            charge_grants: Default::default(),
        });
        move_person_to(&mut game, 0, to, MovementPoints::from_whole(3));
        let prophet = unit(&mut game, enemy.0, "great_prophet", to, 100);
        game.units.get_mut(prophet).unwrap().charges = 1;
        game.systems.culture.people.push(Person {
            definition: "confucius".into(),
            owner: enemy,
            charges: 0,
            activations: 0,
            location: PersonLocation::Unit(prophet),
            charge_grants: Default::default(),
        });
        let support = unit(&mut game, enemy.0, "battering_ram", to, 100);
        let last_builder = unit(&mut game, enemy.0, "builder", to, 82);
        let missionary = unit(&mut game, enemy.0, "missionary", to, 100);
        let trader = unit(&mut game, enemy.0, "trader", to, 100);
        let spy = unit(&mut game, enemy.0, "spy", to, 100);
        let mut rng = game.rng.clone();
        let command = if melee {
            let guard = unit(&mut game, enemy.0, "warrior", to, 1);
            rng.gameplay.below(12);
            rng.gameplay.below(12);
            Command::Attack {
                attacker,
                target: AttackTarget::Unit(guard),
                mode: AttackMode::Melee,
            }
        } else {
            Command::MoveUnit { unit: attacker, to }
        };
        let reloaded = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        let rules = Arc::new(rules);
        for game in [game, reloaded] {
            let mut sim = Simulator {
                rules: rules.clone(),
                game,
            };
            let report = sim.execute(actor, command.clone()).unwrap();
            let noncombat_outcomes: Vec<_> = report
                .events
                .iter()
                .map(String::as_str)
                .filter(|event| {
                    matches!(
                        *event,
                        "hostile civilian removed because the replacement could not be placed"
                            | "hostile noncapturable unit destroyed"
                            | "great person confucius retreated"
                            | "great person boudica retreated"
                            | "civilian captured"
                    )
                })
                .collect();
            assert_eq!(
                noncombat_outcomes,
                [
                    "hostile civilian removed because the replacement could not be placed",
                    "hostile noncapturable unit destroyed",
                    "great person confucius retreated",
                    "great person boudica retreated",
                    "civilian captured",
                ]
            );
            for lost in [support, first_builder, last_builder] {
                assert_clean(&sim.game, lost);
            }
            for occupant in [missionary, trader, spy] {
                assert_eq!(sim.game.units.get(occupant).unwrap().plot, to);
            }
            assert_eq!(
                sim.game.systems.culture.people[0].on_map(),
                Some((retreat, MovementPoints::ZERO))
            );
            assert_eq!(
                sim.game.systems.culture.people[1].location,
                PersonLocation::Unit(prophet)
            );
            let prophet = sim.game.units.get(prophet).unwrap();
            assert_eq!(
                (prophet.plot, prophet.movement),
                (retreat, MovementPoints::ZERO)
            );
            let (replacement, builder) = sim
                .game
                .units
                .iter()
                .find(|(_, unit)| unit.owner == actor && unit.kind == "builder")
                .unwrap();
            assert_eq!((builder.plot, builder.hp, builder.charges), (to, 68, 2));
            assert_eq!(builder.movement, MovementPoints::ZERO);
            let arrival_order: Vec<_> = sim
                .game
                .units
                .ids_at_plot_in_entry_order(to)
                .into_iter()
                .filter(|id| *id == attacker || *id == replacement)
                .collect();
            assert_eq!(
                arrival_order,
                if melee {
                    [replacement, attacker]
                } else {
                    [attacker, replacement]
                }
            );
            assert!(sim.game.flow.pending_events.is_empty());
            assert_eq!(sim.game.rng, rng);
        }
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
            .insert("shipbuilding".into());
        let attacker = unit(&mut game, actor.0, "warrior", from, 100);
        let builder = unit(&mut game, enemy.0, "builder", to, 100);
        game.units.get_mut(builder).unwrap().embarked = true;
        if with_support {
            let support = unit(&mut game, enemy.0, "battering_ram", to, 100);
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
fn melee_advance_keeps_the_escort_and_removes_the_builder_before_placement() {
    for companion_kind in ["builder", "battering_ram"] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        let attacker = unit(&mut game, actor.0, "warrior", from, 100);
        let companion = unit(&mut game, actor.0, companion_kind, from, 100);
        let builder = unit(&mut game, 1, "builder", to, 100);
        let defender = unit(&mut game, 1, "warrior", to, 1);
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
        let report = sim.execute(actor, command).unwrap();

        for unit in [attacker, companion] {
            assert_eq!(sim.game.units.get(unit).unwrap().plot, to);
        }
        assert_eq!(
            tactics::reciprocal_escort(&sim.rules, &sim.game, attacker),
            Some(companion)
        );
        assert_clean(&sim.game, defender);
        assert_clean(&sim.game, builder);
        assert!(sim.game.systems.tactics.civilian_origins.is_empty());
        assert!(report.events.iter().any(|event| {
            event == "hostile civilian removed because the replacement could not be placed"
        }));
    }
}

#[test]
fn stock_armed_melee_counts_all_combat_residents_before_damage() {
    for co_resident in [None, Some("warrior"), Some("fighter")] {
        let (rules, mut game) = fixture();
        let (actor, enemy) = (PlayerId(0), PlayerId(1));
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        let attacker = unit(&mut game, actor.0, "swordsman", from, 100);
        let defender = unit(&mut game, enemy.0, "warrior", to, 1);
        let builder = unit(&mut game, enemy.0, "builder", to, 100);
        game.units.get_mut(builder).unwrap().charges = 2;
        let other = co_resident.map(|kind| {
            let owner = if kind == "fighter" {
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
            if kind == "fighter" {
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
                (captured.owner, captured.kind.as_str(), captured.charges),
                (actor, "builder", 2)
            );
        }
    }
}

#[test]
fn stock_armed_melee_keeps_civilian_outcomes_and_partial_placement() {
    let (rules, mut game) = fixture();
    let (actor, enemy) = (PlayerId(0), PlayerId(1));
    let neutral = game.players.insert(Player {
        name: "Neutral".into(),
        team: Some(17),
        ..game.players.get(actor).unwrap().clone()
    });
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let attacker = unit(&mut game, actor.0, "swordsman", from, 100);
    let attacking_unit = game.units.get_mut(attacker).unwrap();
    attacking_unit.promotions.insert("elite_guard".into());
    attacking_unit.attacks_remaining = 2;
    let companion = unit(&mut game, actor.0, "battering_ram", from, 100);
    let defender = unit(&mut game, enemy.0, "warrior", to, 1);
    let support = unit(&mut game, enemy.0, "battering_ram", to, 100);
    unit(&mut game, enemy.0, "warrior", PlotId(100), 100);
    let builder = unit(&mut game, neutral.0, "builder", to, 100);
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

    let next = sim
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|&candidate| sim.game.board.distance(to, candidate) == Some(1))
        .unwrap();
    let next_defender = unit(&mut sim.game, enemy.0, "warrior", next, 1);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let command = attack(&sim, attacker, next_defender);
    sim.validate(actor, &command).unwrap();
    sim.execute(actor, command).unwrap();
    for member in [attacker, companion] {
        assert_eq!(sim.game.units.get(member).unwrap().plot, next);
    }
}

#[test]
fn physically_armed_authored_support_uses_the_existing_melee_result() {
    let (mut r, mut g) = fixture();
    r.units.get_mut("battering_ram").unwrap().ranged = 15;
    let to = g.board.neighbors(PlotId(0))[0];
    let a = unit(&mut g, 0, "warrior", PlotId(0), 100);
    let b = unit(&mut g, 1, "battering_ram", to, 100);
    let mut s = sim(r, g);
    let command = attack(&s, a, b);
    execute(&mut s, command);

    assert_clean(&s.game, b);
    let attacker = s.game.units.get(a).unwrap();
    assert_eq!(attacker.attacks_remaining, 0);
    assert_eq!(attacker.activity, UnitActivity::Attacked);
}
#[test]
fn air_support_damage_is_fixed_when_no_guard_is_present() {
    for kind in ["fighter", "bomber"] {
        let (mut r, mut g) = fixture();
        city(&mut g, 0, PlotId(0));
        r.units.get_mut(kind).unwrap().ranged = 500;
        r.units.get_mut(kind).unwrap().bombard = 500;
        let a = unit(&mut g, 0, kind, PlotId(0), 100);
        let b = unit(&mut g, 1, "battering_ram", PlotId(3), 100);
        air::reconcile(&r, &mut g);
        let moment = g.systems.environment.next_moment_event;
        let rng = g.rng.clone();
        let mut s = sim(r, g);
        let command = Command::System(SystemCommand::Air(air::Command::Strike {
            unit: a,
            target: air::Target::Unit(b),
        }));
        execute(&mut s, command.clone());
        assert_eq!(s.game.units.get(b).unwrap().hp, 35);
        assert_eq!(s.game.systems.environment.next_moment_event, moment);
        let a = s.game.units.get_mut(a).unwrap();
        a.attacks_remaining = 1;
        a.movement = c6_sim::MovementPoints::from_whole(10);
        execute(&mut s, command);
        assert_clean(&s.game, b);
        assert_eq!(s.game.systems.environment.next_moment_event, moment + 1);
        assert_eq!(kill_count(&s.game, 0, kind), 1);
        assert_eq!(s.game.rng, rng);
    }
}
#[test]
fn air_strike_and_interception_rewards_belong_to_actual_killer() {
    for intercepted in [false, true] {
        let (r, mut g) = fixture();
        city(&mut g, 0, PlotId(0));
        city(&mut g, 1, PlotId(4));
        let a = unit(
            &mut g,
            0,
            "bomber",
            PlotId(0),
            if intercepted { 1 } else { 100 },
        );
        let target = unit(&mut g, 1, "warrior", PlotId(3), 1);
        let interceptor = if intercepted {
            Some(unit(&mut g, 1, "fighter", PlotId(4), 100))
        } else {
            None
        };
        air::reconcile(&r, &mut g);
        if let Some(id) = interceptor {
            air::apply(
                &r,
                &mut g,
                PlayerId(1),
                air::Command::Patrol {
                    unit: id,
                    plot: PlotId(3),
                },
            );
        }
        let before = [gold(&g, 0), gold(&g, 1)];
        let moment = g.systems.environment.next_moment_event;
        let mut expected = g.rng.clone();
        expected.gameplay.below(12);
        if intercepted {
            // Both patrol reaction rolls occur before the principal attack.
            expected.gameplay.below(12);
            expected.gameplay.below(12);
        }
        let mut s = sim(r, g);
        execute(
            &mut s,
            Command::System(SystemCommand::Air(air::Command::Strike {
                unit: a,
                target: air::Target::Unit(target),
            })),
        );
        if intercepted {
            assert_clean(&s.game, a);
            assert_eq!(kill_count(&s.game, 1, "fighter"), 1);
            assert_eq!(
                gold(&s.game, 1),
                before[1] + s.rules.units["bomber"].melee * 100
            );
            assert!(s.game.units.get(interceptor.unwrap()).unwrap().experience > 0);
        } else {
            assert!(s.game.units.get(a).unwrap().experience > 0);
        }
        assert_clean(&s.game, target);
        assert_eq!(kill_count(&s.game, 0, "bomber"), 1);
        assert_eq!(gold(&s.game, 0), before[0] + 2000);
        assert_eq!(
            s.game.systems.environment.next_moment_event,
            moment + 1 + u64::from(intercepted)
        );
        assert_eq!(s.game.rng, expected);
    }
}

#[test]
fn city_actor_loyalty_callback_has_no_live_attacker_dependency() {
    let (mut r, mut g) = fixture();
    let civ = g.players.get(PlayerId(0)).unwrap().civilization.as_str();
    r.civilizations
        .get_mut(civ)
        .unwrap()
        .abilities
        .push(Ability::Rule(
            c6_sim::civilization::traits::Trait::SwiftHawk,
        ));
    let to = g.board.neighbors(PlotId(0))[0];
    let c = city(&mut g, 0, PlotId(0));
    let enemy_city = city(&mut g, 1, PlotId(4));
    let target = unit(&mut g, 1, "warrior", to, 1);
    g.cities.get_mut(enemy_city).unwrap().territory.insert(to);
    g.cities.get_mut(enemy_city).unwrap().loyalty = 100;
    let mut s = sim(r, g);
    execute(
        &mut s,
        Command::System(SystemCommand::Tactics(tactics::Command::CityRangedAttack {
            city: c,
            target,
        })),
    );
    assert_eq!(s.game.cities.get(enemy_city).unwrap().loyalty, 80);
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
    let a = unit(&mut g, 0, "mandekalu_cavalry", PlotId(0), 1);
    let b = unit(&mut g, 1, "mandekalu_cavalry", to, 1);
    let before = [gold(&g, 0), gold(&g, 1)];
    let strength = r.units["mandekalu_cavalry"].melee;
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
        (0, "galley", Terrain::Coast, 100),
        (67, "galley", Terrain::Coast, 67),
        (300, "galley", Terrain::Coast, 300),
        (300, "warrior", Terrain::Grassland, 0),
    ] {
        let (r, mut g) = fixture();
        g.systems.environment.speed_percent = saved_speed;
        let to = g.board.neighbors(PlotId(0))[0];
        g.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Coast;
        g.board.get_mut(to).unwrap().terrain = terrain;
        let a = unit(&mut g, 0, "privateer", PlotId(0), 100);
        let b = unit(&mut g, 1, victim, to, 1);
        g.units
            .get_mut(a)
            .unwrap()
            .promotions
            .insert("boarding".into());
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
    let a = unit(&mut g, 0, "galley", PlotId(0), 1);
    let b = unit(&mut g, 1, "privateer", to, 1);
    g.units
        .get_mut(b)
        .unwrap()
        .promotions
        .insert("boarding".into());
    let before = [gold(&g, 0), gold(&g, 1)];
    let galley_strength = r.units["galley"].melee;
    let mut control = sim(r.clone(), g.clone());
    control
        .game
        .units
        .get_mut(b)
        .unwrap()
        .promotions
        .remove("boarding");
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
    let a = unit(&mut g, 0, "privateer", PlotId(0), 100);
    g.units
        .get_mut(a)
        .unwrap()
        .promotions
        .insert("boarding".into());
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
    let a = unit(&mut g, 0, "nihang", PlotId(0), 100);
    let b = unit(&mut g, 1, "warrior", to, 1);
    g.units
        .get_mut(a)
        .unwrap()
        .promotions
        .insert("trehsool_mukh".into());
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
fn anti_air_support_killer_gets_semantic_reward_without_promotion_xp() {
    let (r, mut g) = fixture();
    city(&mut g, 0, PlotId(0));
    let a = unit(&mut g, 0, "bomber", PlotId(0), 1);
    let target = unit(&mut g, 1, "warrior", PlotId(3), 100);
    let aa = unit(&mut g, 1, "anti_air_gun", PlotId(4), 100);
    air::reconcile(&r, &mut g);
    let before = gold(&g, 1);
    let mut s = sim(r, g);
    execute(
        &mut s,
        Command::System(SystemCommand::Air(air::Command::Strike {
            unit: a,
            target: air::Target::Unit(target),
        })),
    );
    assert_clean(&s.game, a);
    assert_eq!(kill_count(&s.game, 1, "anti_air_gun"), 1);
    assert_eq!(
        gold(&s.game, 1),
        before + s.rules.units["bomber"].melee * 100
    );
    assert_eq!(s.game.units.get(aa).unwrap().experience, 0);
}
#[test]
fn forcing_a_protected_support_target_is_rejected_without_spending_rng() {
    let (mut r, mut g) = fixture();
    let to = g.board.neighbors(PlotId(0))[0];
    let a = unit(&mut g, 0, "spec_ops", PlotId(0), 100);
    let b = unit(&mut g, 1, "battering_ram", to, 100);
    unit(&mut g, 1, "warrior", to, 100);
    r.units.get_mut("spec_ops").unwrap().ranged = 500;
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
    let attacker = unit(&mut g, 0, "spec_ops", PlotId(0), 100);
    let support = unit(&mut g, 1, "battering_ram", plot, 100);
    let guard = unit(&mut g, 1, "warrior", plot, 100);
    r.units.get_mut("spec_ops").unwrap().ranged = 500;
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
fn stock_support_cannot_initiate_combat() {
    let (r, mut g) = fixture();
    let to = g.board.neighbors(PlotId(0))[0];
    let a = unit(&mut g, 0, "anti_air_gun", PlotId(0), 100);
    let b = unit(&mut g, 1, "warrior", to, 100);
    let mut s = sim(r, g);
    let before = serde_json::to_string(&s.game).unwrap();
    assert!(s.execute(PlayerId(0), attack(&s, a, b)).is_err());
    assert_eq!(serde_json::to_string(&s.game).unwrap(), before);
}
#[test]
fn surviving_killer_heals_once_and_defeated_escort_detaches() {
    let (mut r, mut g) = fixture();
    let to = g.board.neighbors(PlotId(0))[0];
    let civ = g.players.get(PlayerId(0)).unwrap().civilization.as_str();
    r.civilizations
        .get_mut(civ)
        .unwrap()
        .abilities
        .push(Ability::Rule(
            c6_sim::civilization::traits::Trait::KillerCyrus,
        ));
    let a = unit(&mut g, 0, "archer", PlotId(0), 50);
    let b = unit(&mut g, 1, "warrior", to, 1);
    let escort = unit(&mut g, 1, "builder", to, 100);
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
    let a = unit(&mut g, 0, "eagle_warrior", PlotId(0), 100);
    let b = unit(&mut g, 1, "warrior", to, 1);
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
        .filter(|(_, u)| u.owner == PlayerId(0) && u.kind == "builder")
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
    let civ = g.players.get(PlayerId(0)).unwrap().civilization.as_str();
    r.civilizations
        .get_mut(civ)
        .unwrap()
        .abilities
        .push(Ability::Rule(
            c6_sim::civilization::traits::Trait::MongolHorde,
        ));
    let a = unit(&mut g, 0, "horseman", PlotId(0), 100);
    let b = unit(&mut g, 1, "horseman", to, 1);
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
        .filter(|(id, u)| *id != a && u.owner == PlayerId(0) && u.kind == "horseman")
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
