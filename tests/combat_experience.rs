//! Combat experience through the query and combat command paths.
use c6_sim::tactics::PromotionId;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::{
    air::{self, Command as AirCommand, Target},
    content::stock_ruleset,
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
    tactics::{self, Experience},
};
use std::sync::Arc;

fn fixture(caesar: bool, opponent: PlayerKind) -> (Ruleset, Game) {
    fixture_with_speed(caesar, opponent, GameSpeed::Standard)
}

fn fixture_with_speed(
    caesar: bool,
    opponent: PlayerKind,
    game_speed: GameSpeed,
) -> (Ruleset, Game) {
    let mut r = stock_ruleset();
    air::install_rules(&mut r);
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
    g.cities = Default::default();
    g.districts = Default::default();
    g.systems.air = Default::default();
    let len = g.board.plots.len();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.cities.clear();
        p.visible.extend((0..len).map(|i| PlotId(i as u32)));
        p.leader = Some(LeaderKind::Trajan);
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        p.government = Some(GovernmentKind::Oligarchy);
        p.government_history = c6_sim::government::initial_history(p.government);
        p.last_adopted_government_by_tier =
            c6_sim::government::initial_tier_history(&r, p.government);
    }
    if caesar {
        g.players.get_mut(PlayerId(0)).unwrap().leader = Some(LeaderKind::JuliusCaesar);
    }
    g.players.get_mut(PlayerId(1)).unwrap().kind = opponent;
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
        movement_start: Some(c6_sim::MovementPoints::from_whole(10)),
        attacks_remaining: 1,
        experience: 15,
        training_experience_percent: 50,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    g.systems.tactics.promotion_levels.insert(id, 1);
    g.systems
        .culture
        .people_effects
        .unit_experience_percent
        .insert(id, 50);
    id
}
fn city(g: &mut Game, owner: u32, plot: u32) -> CityId {
    let id = g.cities.insert(City {
        owner: PlayerId(owner),
        founder: PlayerId(owner),
        plot: PlotId(plot),
        hp: 200,
        population: 3,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().cities.push(id);
    g.board.get_mut(PlotId(plot)).unwrap().city = Some(id);
    g.board.get_mut(PlotId(plot)).unwrap().owner = Some(PlayerId(owner));
    id
}
fn encounter(opponent: PlayerKind, ranged: bool, initiated: bool, kill: bool) -> Experience {
    Experience::Unit {
        own_strength: 20,
        enemy_strength: 20,
        ranged,
        initiated,
        defeated_enemy: kill,
        opponent,
    }
}

#[test]
fn unit_experience_ceilings_use_fixed_point_strength_and_separate_effects() {
    let (r, mut g) = fixture(false, PlayerKind::Major);
    let id = unit(&mut g, 0, UnitKind::Warrior, PlotId(0), 100);
    let u = g.units.get_mut(id).unwrap();
    u.training_experience_percent = 1;
    g.systems
        .culture
        .people_effects
        .unit_experience_percent
        .insert(id, 46);
    let gain = |own_strength, enemy_strength| {
        tactics::experience_gain(
            &r,
            &g,
            id,
            Experience::Unit {
                own_strength,
                enemy_strength,
                ranged: true,
                initiated: false,
                defeated_enemy: false,
                opponent: PlayerKind::Major,
            },
        )
    };
    assert_eq!(gain(0, 1), 0);
    assert_eq!(gain(1, -2), 0);
    // A ratio smaller than one fixed-point step contributes zero.
    assert_eq!(gain(400, 1), 2);
    assert_eq!(gain(256, 1), 4);
    // Aggregating the percentages before quantizing would award six here.
    assert_eq!(gain(20, 21), 5);
    assert_eq!(gain(1, 30), 8);

    assert_eq!(
        tactics::experience_gain(
            &r,
            &g,
            id,
            Experience::Unit {
                own_strength: 20,
                enemy_strength: 0,
                ranged: true,
                initiated: false,
                defeated_enemy: false,
                opponent: PlayerKind::FreeCities,
            }
        ),
        1
    );
}

#[test]
fn ordinary_unit_combat_experience_uses_the_selected_uninjured_strengths() {
    for (kind, mode, defender_kind, attacker_hp, defender_formation, expected) in [
        (
            UnitKind::Warrior,
            AttackMode::Melee,
            UnitKind::Warrior,
            75,
            1,
            (4, 3),
        ),
        (
            UnitKind::Archer,
            AttackMode::Ranged,
            UnitKind::Swordsman,
            100,
            1,
            (4, 2),
        ),
        (
            UnitKind::Archer,
            AttackMode::Ranged,
            UnitKind::Warrior,
            100,
            2,
            (4, 2),
        ),
        (
            UnitKind::Catapult,
            AttackMode::Bombard,
            UnitKind::Swordsman,
            100,
            1,
            (3, 2),
        ),
    ] {
        let (r, mut g) = fixture(false, PlayerKind::Major);
        let from = PlotId(0);
        let to = g.board.neighbors(from)[0];
        g.board.get_mut(to).unwrap().hills = true;
        let attacker = unit(&mut g, 0, kind, from, attacker_hp);
        let defender = unit(&mut g, 1, defender_kind, to, 100);
        g.systems
            .tactics
            .units
            .entry(defender)
            .or_default()
            .formation = defender_formation;
        for (owner, id) in [(PlayerId(0), attacker), (PlayerId(1), defender)] {
            g.players.get_mut(owner).unwrap().government = Some(GovernmentKind::Chiefdom);
            g.units.get_mut(id).unwrap().training_experience_percent = 0;
            g.systems
                .culture
                .people_effects
                .unit_experience_percent
                .remove(&id);
        }
        let mut sim = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        sim.execute(
            PlayerId(0),
            Command::Attack {
                mode,
                attacker,
                target: AttackTarget::Unit(defender),
            },
        )
        .unwrap();
        assert_eq!(
            (
                sim.game.units.get(attacker).unwrap().experience - 15,
                sim.game.units.get(defender).unwrap().experience - 15
            ),
            expected,
            "{kind} against {defender_kind} in formation {defender_formation}"
        );
    }
}

#[test]
fn city_center_experience_distinguishes_ranged_depletion_from_melee_capture() {
    for (kind, mode) in [
        (UnitKind::Archer, AttackMode::Ranged),
        (UnitKind::Catapult, AttackMode::Bombard),
    ] {
        let (r, mut g) = fixture(false, PlayerKind::Major);
        let plot = PlotId(0);
        let city = city(&mut g, 1, plot.0);
        g.cities.get_mut(city).unwrap().hp = 1;
        g.cities.get_mut(city).unwrap().territory.insert(plot);
        let neighbors = g.board.neighbors(plot);
        let ranged = unit(&mut g, 0, kind, neighbors[0], 100);
        let melee = unit(&mut g, 0, UnitKind::Warrior, neighbors[1], 100);
        let mut sim = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        let attack = Command::Attack {
            mode,
            attacker: ranged,
            target: AttackTarget::City(city),
        };
        sim.execute(PlayerId(0), attack.clone()).unwrap();
        assert_eq!(sim.game.cities.get(city).unwrap().hp, 0);
        assert_eq!(sim.game.units.get(ranged).unwrap().experience, 22);
        let u = sim.game.units.get_mut(ranged).unwrap();
        u.attacks_remaining = 1;
        u.movement = u.movement_start.unwrap();
        sim.execute(PlayerId(0), attack).unwrap();
        assert_eq!(sim.game.units.get(ranged).unwrap().experience, 22);

        sim.execute(
            PlayerId(0),
            Command::Attack {
                mode: AttackMode::Melee,
                attacker: melee,
                target: AttackTarget::City(city),
            },
        )
        .unwrap();
        assert_eq!(sim.game.cities.get(city).unwrap().owner, PlayerId(0));
        assert_eq!(sim.game.units.get(melee).unwrap().experience, 37);
    }
}

#[test]
fn free_city_attacks_scale_reduced_base_experience_and_city_strikes_award_two() {
    let (r, mut g) = fixture(false, PlayerKind::FreeCities);
    let plot = PlotId(0);
    let city = city(&mut g, 1, plot.0);
    let center = g.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(center);
    g.board.get_mut(plot).unwrap().district = Some(center);
    g.districts
        .get_mut(center)
        .unwrap()
        .buildings
        .install(c6_sim::model::BuildingKind::AncientWalls);
    let from = g.board.neighbors(plot)[0];
    let attacker = unit(&mut g, 0, UnitKind::Archer, from, 100);
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    sim.execute(
        PlayerId(0),
        Command::Attack {
            mode: AttackMode::Ranged,
            attacker,
            target: AttackTarget::City(city),
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(attacker).unwrap().experience, 18);

    let strike = tactics::Command::CityRangedAttack {
        city,
        target: attacker,
    };
    tactics::validate(&sim.rules, &sim.game, PlayerId(1), &strike).unwrap();
    tactics::apply(&sim.rules, &mut sim.game, PlayerId(1), strike);
    assert_eq!(sim.game.units.get(attacker).unwrap().experience, 20);
}
#[test]
fn first_promotion_boundary_distinguishes_barbarians_free_cities_and_major_players() {
    for caesar in [false, true] {
        let (r, mut g) = fixture(caesar, PlayerKind::Major);
        let id = unit(&mut g, 0, UnitKind::Warrior, PlotId(0), 100);
        for (xp, level, room) in [(0, 0, 15), (14, 0, 1), (15, 0, 0), (0, 1, 45)] {
            g.units.get_mut(id).unwrap().experience = xp;
            g.systems.tactics.promotion_levels.insert(id, level);
            let before = serde_json::to_vec(&g).unwrap();
            for opponent in [
                PlayerKind::Barbarian,
                PlayerKind::FreeCities,
                PlayerKind::Major,
                PlayerKind::CityState,
            ] {
                let limited = level > 0
                    && (opponent == PlayerKind::FreeCities
                        || opponent == PlayerKind::Barbarian && !caesar);
                for ranged in [false, true] {
                    for initiated in [false, true] {
                        for kill in [false, true] {
                            let gain = tactics::experience_gain(
                                &r,
                                &g,
                                id,
                                encounter(opponent, ranged, initiated, kill),
                            );
                            assert_eq!(
                                gain,
                                if limited {
                                    1
                                } else {
                                    // 100% base + 50 training + 50 retired person + 20 oligarchy.
                                    let base: u32 = if kill { 2 } else { 1 }
                                        + if ranged { 1 } else { 2 }
                                        + u32::from(initiated);
                                    (base * (256 + 128 + 128 + 51)).div_ceil(256).min(8)
                                }
                                .min(room),
                                "{caesar} {opponent:?} {xp} {level} {ranged} {initiated} {kill}"
                            );
                        }
                    }
                }
            }
            assert_eq!(serde_json::to_vec(&g).unwrap(), before);
            let restored: Game = serde_json::from_slice(&before).unwrap();
            assert_eq!(
                tactics::experience_gain(
                    &r,
                    &g,
                    id,
                    encounter(PlayerKind::Barbarian, false, true, true)
                ),
                tactics::experience_gain(
                    &r,
                    &restored,
                    id,
                    encounter(PlayerKind::Barbarian, false, true, true)
                )
            );
        }
    }
}
#[test]
fn combat_xp_pauses_at_a_pending_promotion_and_resumes_after_selection() {
    use GameSpeed::{Marathon, Online, Standard};
    use PlayerKind::{Barbarian, FreeCities, Major};

    for (speed, opponent, starting_xp, free_credit, pending_xp) in [
        (Standard, Major, 14, false, 15),
        (Standard, Major, 24, false, 24),
        (Standard, Major, 0, true, 0),
        (Online, Barbarian, 13, false, 15),
        (Marathon, Barbarian, 13, false, 15),
        (Marathon, FreeCities, 13, false, 15),
    ] {
        let (mut r, mut g) = fixture_with_speed(false, opponent, speed);
        let actor = PlayerId(0);
        let to = g.board.neighbors(PlotId(0))[0];
        let attacker = unit(&mut g, 0, UnitKind::Archer, PlotId(0), 100);
        let defender = unit(&mut g, 1, UnitKind::Musketman, to, 100);
        g.units.get_mut(attacker).unwrap().experience = starting_xp;
        g.systems.tactics.promotion_levels.remove(&attacker);
        if free_credit {
            tactics::grant_free_promotion(&r, &mut g, attacker, 1).unwrap();
        }

        let mut sim = Simulator {
            rules: Arc::new(r),
            game: serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap(),
        };
        let attack = Command::Attack {
            mode: AttackMode::Ranged,
            attacker,
            target: AttackTarget::Unit(defender),
        };
        let promote = Command::System(SystemCommand::Tactics(tactics::Command::Promote {
            unit: attacker,
            promotion: PromotionId::Volley,
        }));

        for _ in 0..2 {
            sim.execute(actor, attack.clone()).unwrap();
            assert_eq!(
                sim.game.units.get(attacker).unwrap().experience,
                pending_xp,
                "{speed:?} against {opponent:?} starting at {starting_xp} XP"
            );
            let u = sim.game.units.get_mut(attacker).unwrap();
            u.attacks_remaining = 1;
            u.movement = c6_sim::MovementPoints::from_whole(2);
        }
        assert!(
            sim.decision_session()
                .player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&promote)
        );
        assert_eq!(tactics::promotion_level(&sim.game, attacker), 0);
        assert_eq!(
            tactics::free_promotion_count(&sim.game, attacker),
            u32::from(free_credit)
        );

        sim.execute(actor, promote).unwrap();
        assert_eq!(tactics::promotion_level(&sim.game, attacker), 1);
        assert_eq!(tactics::free_promotion_count(&sim.game, attacker), 0);
        let u = sim.game.units.get_mut(attacker).unwrap();
        assert_eq!(u.experience, pending_xp);
        u.attacks_remaining = 1;
        u.movement = c6_sim::MovementPoints::from_whole(2);
        sim.execute(actor, attack).unwrap();
        let xp = sim.game.units.get(attacker).unwrap().experience;
        if matches!(opponent, Barbarian | FreeCities) {
            assert_eq!(xp, pending_xp + 1, "{speed:?} against {opponent:?}");
        } else {
            assert!(xp > pending_xp);
        }
    }
}

#[test]
fn ordinary_kills_and_retaliation_keep_the_actual_opposing_kind() {
    for kind in [
        PlayerKind::Barbarian,
        PlayerKind::FreeCities,
        PlayerKind::Major,
    ] {
        for retaliation in [false, true] {
            let (r, mut g) = fixture(true, kind);
            let to = g.board.neighbors(PlotId(0))[0];
            let (owner, other_owner) = if retaliation { (1, 0) } else { (0, 1) };
            // Defender wins the retaliating encounter; Caesar survives either role.
            let a = unit(
                &mut g,
                owner,
                UnitKind::Warrior,
                PlotId(0),
                if retaliation { 1 } else { 100 },
            );
            let b = unit(
                &mut g,
                other_owner,
                UnitKind::Warrior,
                to,
                if retaliation { 100 } else { 1 },
            );
            let survivor = if retaliation { b } else { a };
            g.active_player = PlayerId(owner);
            let mut expected = g.rng.clone();
            expected.gameplay.below(12);
            expected.gameplay.below(12);
            let mut s = Simulator {
                rules: Arc::new(r),
                game: g,
            };
            s.execute(
                PlayerId(owner),
                Command::Attack {
                    mode: c6_sim::engine::AttackMode::Melee,
                    attacker: a,
                    target: AttackTarget::Unit(b),
                },
            )
            .unwrap();
            let xp = s.game.units.get(survivor).unwrap().experience - 15;
            let expected_xp = match (kind, retaliation) {
                (PlayerKind::FreeCities, _) => 1,
                (_, true) => 7,
                _ => 8,
            };
            assert_eq!(xp, expected_xp, "{kind:?}, retaliation={retaliation}");
            assert!(!s.game.units.contains(if retaliation { a } else { b }));
            assert_eq!(s.game.rng, expected);
            let snapshot = serde_json::to_vec(&s.game).unwrap();
            let restored: Game = serde_json::from_slice(&snapshot).unwrap();
            assert_eq!(restored.units.get(survivor).unwrap().experience, 15 + xp);
        }
    }
}
#[test]
fn air_kills_and_fighter_interception_preserve_opponent_kind() {
    for kind in [
        PlayerKind::Barbarian,
        PlayerKind::FreeCities,
        PlayerKind::Major,
    ] {
        let (r, mut g) = fixture(true, kind);
        city(&mut g, 0, 0);
        let plane = unit(&mut g, 0, UnitKind::Bomber, PlotId(0), 100);
        let target_plot = PlotId(3);
        let victim = unit(&mut g, 1, UnitKind::Warrior, target_plot, 1);
        air::reconcile(&r, &mut g);
        let c = AirCommand::Strike {
            unit: plane,
            target: Target::Plot(target_plot),
        };
        let mut sim = Simulator {
            rules: r.into(),
            game: g,
        };
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let before = serde_json::to_vec(&sim.game).unwrap();
        let order = Command::System(SystemCommand::Air(c.clone()));
        assert!(
            sim.player_view()
                .unwrap()
                .air_options(plane)
                .iter()
                .any(|family| family.choices.contains(&order))
        );
        air::validate(&sim.rules, &sim.game, PlayerId(0), &c).unwrap();
        assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
        air::apply(&sim.rules, &mut sim.game, PlayerId(0), c);
        assert!(!sim.game.units.contains(victim));
        let gain = sim.game.units.get(plane).unwrap().experience - 15;
        assert_eq!(gain, if kind == PlayerKind::FreeCities { 1 } else { 7 });

        // Caesar's defending fighter kills a hostile delivery bomber: identity
        // must survive both the interception branch and defeat cleanup.
        let (r, mut g) = fixture(true, kind);
        city(&mut g, 0, 0);
        city(&mut g, 1, 4);
        let fighter = unit(&mut g, 0, UnitKind::Fighter, PlotId(0), 100);
        let bomber = unit(&mut g, 1, UnitKind::Bomber, PlotId(4), 1);
        let target = unit(&mut g, 0, UnitKind::Warrior, PlotId(3), 100);
        air::reconcile(&r, &mut g);
        let patrol = AirCommand::Patrol {
            unit: fighter,
            plot: PlotId(3),
        };
        air::validate(&r, &g, PlayerId(0), &patrol).unwrap();
        air::apply(&r, &mut g, PlayerId(0), patrol);
        let strike = AirCommand::Strike {
            unit: bomber,
            target: Target::Unit(target),
        };
        air::validate(&r, &g, PlayerId(1), &strike).unwrap();
        let mut expected = g.rng.clone();
        for _ in 0..3 {
            expected.gameplay.below(12);
        }
        air::apply(&r, &mut g, PlayerId(1), strike);
        assert!(!g.units.contains(bomber));
        let gain = g.units.get(fighter).unwrap().experience - 15;
        assert_eq!(gain, if kind == PlayerKind::FreeCities { 1 } else { 7 });
        assert!(!g.units.contains(target));
        assert_eq!(g.rng, expected);
    }
}

#[test]
fn defensive_air_xp_and_anti_air_xp_keep_the_opposing_kind() {
    for kind in [
        PlayerKind::Barbarian,
        PlayerKind::FreeCities,
        PlayerKind::Major,
    ] {
        for anti_air in [false, true] {
            let (r, mut g) = fixture(true, kind);
            city(&mut g, 1, 0);
            let bomber = unit(
                &mut g,
                1,
                if anti_air {
                    UnitKind::Fighter
                } else {
                    UnitKind::Bomber
                },
                PlotId(0),
                if anti_air { 1 } else { 100 },
            );
            let target = unit(&mut g, 0, UnitKind::Tank, PlotId(3), 100);
            let recipient = if anti_air {
                unit(&mut g, 0, UnitKind::MissileCruiser, PlotId(4), 100)
            } else {
                target
            };
            air::reconcile(&r, &mut g);
            let strike = AirCommand::Strike {
                unit: bomber,
                target: Target::Unit(target),
            };
            air::validate(&r, &g, PlayerId(1), &strike).unwrap();
            air::apply(&r, &mut g, PlayerId(1), strike);
            let gain = g.units.get(recipient).unwrap().experience - 15;
            let expected = match (kind, anti_air) {
                (_, true) => 0,
                (PlayerKind::FreeCities, false) => 1,
                _ => 7,
            };
            assert_eq!(gain, expected, "{kind:?}, anti_air={anti_air}");
            assert_eq!(g.units.contains(bomber), !anti_air);
        }
    }
}
