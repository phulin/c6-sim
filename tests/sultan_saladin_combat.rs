//! Public-description coverage for an independent approximate combat model.
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    culture::EmpireBonusKind,
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

fn fixture(sea: bool) -> (Ruleset, Game) {
    let mut rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.civilization = "arabia".into();
        player.leader = "saladin".into();
        player.civics.insert("military_tradition".into());
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
        player.known_cliff_edges.clear();
        player
            .visible
            .extend((0..game.board.plots.len()).map(|i| PlotId(i as u32)));
    }
    for plot in &mut game.board.plots {
        plot.terrain = if sea {
            Terrain::Coast
        } else {
            Terrain::Grassland
        };
        plot.feature = None;
        plot.original_vegetation = OriginalVegetation::Absent;
        plot.hills = false;
        plot.owner = None;
        plot.improvement = None;
    }
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    for actor in [PlayerId(0), PlayerId(1), PlayerId(2)] {
        configuration_fixture::repair_state(&mut rules, &mut game, actor);
    }
    for (_, player) in game.players.iter_mut() {
        player.visible = game.board.ids().collect();
    }
    (rules, game)
}
fn unit(g: &mut Game, owner: u32, kind: &str, plot: PlotId) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(8),
        attacks_remaining: 1,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn sultan(g: &mut Game, owner: u32) {
    g.players.get_mut(PlayerId(owner)).unwrap().leader = "sultan_saladin".into();
}
fn arena(
    sea: bool,
    attacking: &str,
    defending: &str,
    support: bool,
) -> (Ruleset, Game, UnitId, UnitId, UnitId) {
    let (rules, mut g) = fixture(sea);
    let target = g
        .board
        .ids()
        .find(|p| g.board.neighbors(*p).len() == 6)
        .unwrap();
    let neighbors = g.board.neighbors(target);
    let a = unit(&mut g, 0, attacking, neighbors[0]);
    let b = unit(&mut g, 1, defending, target);
    let helper = unit(
        &mut g,
        if support { 1 } else { 0 },
        if sea { "galley" } else { "warrior" },
        neighbors[3],
    );
    (rules, g, a, b, helper)
}
fn attack(r: Ruleset, g: Game, a: UnitId, b: UnitId, ranged: bool) -> Game {
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    sim.execute(
        PlayerId(0),
        Command::Attack {
            mode: if ranged {
                AttackMode::Ranged
            } else {
                AttackMode::Melee
            },
            attacker: a,
            target: AttackTarget::Unit(b),
        },
    )
    .unwrap();
    sim.game
}
fn same_combat(left: &Game, right: &Game, a: UnitId, b: UnitId) {
    for id in [a, b] {
        assert_eq!(
            left.units.get(id).map(|u| u.hp),
            right.units.get(id).map(|u| u.hp)
        );
    }
    assert_eq!(left.rng, right.rng);
}
/// Disable the tested side's ordinary adjacency contribution and replace the
/// expected combat strength with a base-strength adjustment. Both damage rolls
/// must match, proving the bonus reaches attack and retaliation unchanged.
fn check_strength(rules: Ruleset, game: Game, a: UnitId, b: UnitId, owner: u32, expected: i32) {
    let mut control_rules = rules.clone();
    let mut control = game.clone();
    control
        .players
        .get_mut(PlayerId(owner))
        .unwrap()
        .civics
        .remove("military_tradition");
    let id = if owner == 0 { a } else { b };
    let kind = control.units.get(id).unwrap().kind.clone();
    control_rules.units.get_mut(&kind).unwrap().melee += expected;
    let actual = attack(rules, game, a, b, false);
    let expected = attack(control_rules, control, a, b, false);
    same_combat(&actual, &expected, a, b);
}

#[test]
fn military_flanking_doubles_land_and_naval_attack_and_retaliation() {
    for (sea, kind) in [(false, "horseman"), (true, "galley")] {
        let (r, mut g, a, b, _) = arena(sea, kind, if sea { "caravel" } else { "warrior" }, false);
        sultan(&mut g, 0);
        check_strength(r, g, a, b, 0, 4);
    }
}
#[test]
fn flanking_promotions_and_great_people_preserve_multiplicative_model() {
    for (kind, promotion) in [
        ("horseman", "double_envelopment"),
        ("warrior_monk", "shadow_strike"),
    ] {
        let (r, mut g, a, b, _) = arena(false, kind, "warrior", false);
        sultan(&mut g, 0);
        g.units
            .get_mut(a)
            .unwrap()
            .promotions
            .insert(promotion.into());
        g.systems
            .culture
            .people_effects
            .empire
            .entry(PlayerId(0))
            .or_default()
            .insert(EmpireBonusKind::LandFlanking, 50);
        check_strength(r, g, a, b, 0, 12);
    }
    let (r, mut g, a, b, _) = arena(true, "galley", "caravel", false);
    sultan(&mut g, 0);
    g.systems
        .culture
        .people_effects
        .empire
        .entry(PlayerId(0))
        .or_default()
        .insert(EmpireBonusKind::NavalFlanking, 50);
    // The irrelevant land bonus must not enter naval combat.
    g.systems
        .culture
        .people_effects
        .empire
        .entry(PlayerId(0))
        .or_default()
        .insert(EmpireBonusKind::LandFlanking, 100);
    check_strength(r, g, a, b, 0, 6);
}
#[test]
fn existing_support_doubles_for_land_sea_and_square() {
    for (sea, defender, promotion, total) in [
        (false, "spearman", None, 4),
        (false, "spearman", Some("square"), 8),
        (true, "caravel", None, 4),
    ] {
        let (r, mut g, a, b, _) =
            arena(sea, if sea { "galley" } else { "warrior" }, defender, true);
        sultan(&mut g, 1);
        if let Some(p) = promotion {
            g.units.get_mut(b).unwrap().promotions.insert(p.into());
        }
        check_strength(r, g, a, b, 1, total);
    }
}
#[test]
fn military_tradition_and_eligible_helpers_are_required() {
    for case in [
        "no_civic",
        "no_helper",
        "foreign",
        "ally",
        "builder",
        "archer",
        "embarked",
        "wrong_domain",
        "dead",
    ] {
        let (r, mut g, a, b, helper) = arena(false, "horseman", "warrior", false);
        sultan(&mut g, 0);
        match case {
            "no_civic" => {
                g.players
                    .get_mut(PlayerId(0))
                    .unwrap()
                    .civics
                    .remove("military_tradition");
            }
            "no_helper" => {
                g.units.get_mut(helper).unwrap().plot = g
                    .board
                    .ids()
                    .find(|p| {
                        g.board
                            .distance(*p, g.units.get(b).unwrap().plot)
                            .is_some_and(|d| d > 3)
                    })
                    .unwrap();
            }
            "foreign" => {
                g.units.get_mut(helper).unwrap().owner = PlayerId(2);
            }
            "ally" => {
                g.units.get_mut(helper).unwrap().owner = PlayerId(2);
                g.systems.diplomacy.alliances.insert(
                    Diplomacy::key(PlayerId(0), PlayerId(2)),
                    c6_sim::diplomacy::Alliance {
                        a: PlayerId(0),
                        b: PlayerId(2),
                        kind: c6_sim::diplomacy::AllianceKind::Cultural,
                        experience: 0,
                        until: 100,
                        boost_elapsed: 0,
                    },
                );
                assert!(c6_sim::diplomacy::alliance(&g, PlayerId(0), PlayerId(2)).is_some());
            }
            "builder" => {
                g.units.get_mut(helper).unwrap().kind = "builder".into();
            }
            "archer" => {
                g.units.get_mut(helper).unwrap().kind = "archer".into();
            }
            "embarked" => {
                g.units.get_mut(helper).unwrap().embarked = true;
            }
            "wrong_domain" => {
                g.units.get_mut(helper).unwrap().kind = "galley".into();
            }
            "dead" => {
                g.units.get_mut(helper).unwrap().hp = 0;
            }
            _ => unreachable!(),
        }
        let mut control = g.clone();
        control.players.get_mut(PlayerId(0)).unwrap().leader = "saladin".into();
        same_combat(
            &attack(r.clone(), g, a, b, false),
            &attack(r, control, a, b, false),
            a,
            b,
        );
    }
}
#[test]
fn leader_identity_is_separate_from_civilization_and_enemy_private_state() {
    let (r, mut g, a, b, _) = arena(false, "horseman", "warrior", false);
    // Test trait ownership rather than setup's normal leader/civilization pairing.
    sultan(&mut g, 0);
    g.players.get_mut(PlayerId(0)).unwrap().civilization = "egypt".into();
    check_strength(r.clone(), g.clone(), a, b, 0, 4);
    let mut private = g.clone();
    private.players.get_mut(PlayerId(2)).unwrap().leader = "sultan_saladin".into();
    private.players.get_mut(PlayerId(1)).unwrap().gold += 12345;
    private
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .visible
        .clear();
    same_combat(
        &attack(r.clone(), g, a, b, false),
        &attack(r, private, a, b, false),
        a,
        b,
    );
    let (r, g, a, b, _) = arena(false, "horseman", "warrior", false);
    // Arabia with Vizier Saladin retains the ordinary +2, not the Sultan's +4.
    check_strength(r, g, a, b, 0, 2);
}
#[test]
fn ranged_attack_does_not_gain_flanking() {
    let (r, mut g, a, b, _) = arena(false, "archer", "warrior", false);
    sultan(&mut g, 0);
    let mut control = g.clone();
    control.players.get_mut(PlayerId(0)).unwrap().leader = "saladin".into();
    same_combat(
        &attack(r.clone(), g, a, b, true),
        &attack(r, control, a, b, true),
        a,
        b,
    );
}
#[test]
fn religious_flanking_and_support_already_reach_both_damage_rolls_without_civic() {
    for defending in [false, true] {
        let (r, mut g, a, b, helper) = arena(false, "apostle", "apostle", defending);
        let first = g.world.religions.insert(Religion {
            founder: PlayerId(0),
            name: "First".into(),
            ..Default::default()
        });
        let second = g.world.religions.insert(Religion {
            founder: PlayerId(1),
            name: "Second".into(),
            ..Default::default()
        });
        for (id, faith) in [
            (a, first),
            (b, second),
            (helper, if defending { second } else { first }),
        ] {
            let u = g.units.get_mut(id).unwrap();
            u.kind = "apostle".into();
            u.religion = Some(faith);
            u.religious_strength = 110;
        }
        for (_, player) in g.players.iter_mut() {
            player.civics.remove("military_tradition");
        }
        let owner = u32::from(defending);
        sultan(&mut g, owner);
        let mut control = g.clone();
        control.players.get_mut(PlayerId(owner)).unwrap().leader = "saladin".into();
        // Both sides retain the ordinary +2 adjacency. Replace only the extra +2.
        control
            .units
            .get_mut(if defending { b } else { a })
            .unwrap()
            .religious_strength += 2;
        let cmd = c6_sim::religion::Command::TheologicalCombat {
            attacker: a,
            defender: b,
        };
        c6_sim::religion::validate(&r, &g, PlayerId(0), &cmd).unwrap();
        c6_sim::religion::apply(&r, &mut g, PlayerId(0), cmd.clone());
        c6_sim::religion::apply(&r, &mut control, PlayerId(0), cmd);
        same_combat(&g, &control, a, b);
    }
}

#[test]
fn combat_context_stays_derived_and_snapshot_replay_is_deterministic() {
    let (r, mut g, a, b, _) = arena(false, "horseman", "warrior", false);
    let before = c6_sim::query::unit_stats(&r, &g, a).unwrap();
    sultan(&mut g, 0);
    let after = c6_sim::query::unit_stats(&r, &g, a).unwrap();
    assert_eq!(before.melee, after.melee);
    let sim = Simulator {
        rules: Arc::new(r.clone()),
        game: g.clone(),
    };
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    same_combat(
        &attack(r.clone(), g, a, b, false),
        &attack(r, restored.game, a, b, false),
        a,
        b,
    );
}
