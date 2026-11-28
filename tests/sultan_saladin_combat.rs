//! Command-level coverage for ordinary and Sultan Saladin combat adjacency.
use c6_sim::tactics::PromotionId;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/fortified_sites.rs"]
mod fortified_sites;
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
    game.board.clear_rivers();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Arabia));
        player.leader = Some(LeaderKind::Saladin);
        player.civics.insert(CivicId::MilitaryTradition);
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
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
        plot.river = false;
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
fn unit(g: &mut Game, owner: u32, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(8),
        attacks_remaining: 1,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn remove_helper(game: &mut Game, id: UnitId) {
    let owner = game.units.remove(id).unwrap().owner;
    game.players
        .get_mut(owner)
        .unwrap()
        .units
        .retain(|&unit| unit != id);
}

fn change_owner(game: &mut Game, id: UnitId, owner: PlayerId) {
    let unit = game.units.get_mut(id).unwrap();
    game.players
        .get_mut(unit.owner)
        .unwrap()
        .units
        .retain(|&unit| unit != id);
    unit.owner = owner;
    game.players.get_mut(owner).unwrap().units.push(id);
}

fn sultan(g: &mut Game, owner: u32) {
    g.players.get_mut(PlayerId(owner)).unwrap().leader = Some(LeaderKind::SultanSaladin);
}
fn arena(
    sea: bool,
    attacking: UnitKind,
    defending: UnitKind,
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
        if sea {
            UnitKind::Galley
        } else {
            UnitKind::Warrior
        },
        neighbors[3],
    );
    (rules, g, a, b, helper)
}
fn attack(r: Ruleset, g: Game, a: UnitId, b: UnitId, ranged: bool) -> Game {
    attack_target(
        r,
        g,
        a,
        AttackTarget::Unit(b),
        if ranged {
            AttackMode::Ranged
        } else {
            AttackMode::Melee
        },
    )
}
fn attack_target(r: Ruleset, g: Game, a: UnitId, target: AttackTarget, mode: AttackMode) -> Game {
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    sim.execute(
        PlayerId(0),
        Command::Attack {
            mode,
            attacker: a,
            target,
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
        .remove(&CivicId::MilitaryTradition);
    let id = if owner == 0 { a } else { b };
    let kind = control.units.get(id).unwrap().kind.clone();
    control_rules.units.get_mut(kind).unwrap().melee += expected;
    let actual = attack(rules, game, a, b, false);
    let expected = attack(control_rules, control, a, b, false);
    same_combat(&actual, &expected, a, b);
}

#[test]
fn military_flanking_doubles_land_and_naval_attack_and_retaliation() {
    for (sea, kind) in [(false, UnitKind::Horseman), (true, UnitKind::Galley)] {
        let (r, mut g, a, b, _) = arena(
            sea,
            kind,
            if sea {
                UnitKind::Caravel
            } else {
                UnitKind::Warrior
            },
            false,
        );
        sultan(&mut g, 0);
        check_strength(r, g, a, b, 0, 4);
    }
}
#[test]
fn flanking_promotions_and_great_people_preserve_multiplicative_model() {
    for (kind, promotion) in [
        (UnitKind::Horseman, PromotionId::DoubleEnvelopment),
        (UnitKind::WarriorMonk, PromotionId::ShadowStrike),
    ] {
        let (r, mut g, a, b, _) = arena(false, kind, UnitKind::Warrior, false);
        sultan(&mut g, 0);
        g.units.get_mut(a).unwrap().promotions.insert_id(promotion);
        g.systems
            .culture
            .people_effects
            .empire
            .entry(PlayerId(0))
            .or_default()
            .insert(EmpireBonusKind::LandFlanking, 50);
        check_strength(r, g, a, b, 0, 12);
    }
    let (r, mut g, a, b, _) = arena(true, UnitKind::Galley, UnitKind::Caravel, false);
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
fn contributors_must_be_adjacent_combat_units_of_the_same_owner() {
    for support in [false, true] {
        let owner = PlayerId(u32::from(support));
        for case in [
            "distant",
            "foreign",
            "ally",
            "builder",
            "battering_ram",
            "anti_air_gun",
            "apostle",
        ] {
            let (r, mut g, a, b, helper) =
                arena(false, UnitKind::Horseman, UnitKind::Archer, support);
            match case {
                "distant" => {
                    g.units.get_mut(helper).unwrap().plot = g
                        .board
                        .ids()
                        .find(|p| {
                            g.board
                                .distance(*p, g.units.get(b).unwrap().plot)
                                .is_some_and(|distance| distance > 3)
                        })
                        .unwrap();
                }
                "foreign" | "ally" => {
                    let other = PlayerId(2);
                    change_owner(&mut g, helper, other);
                    if case == "ally" {
                        g.systems.diplomacy.alliances.insert(
                            Diplomacy::key(owner, other),
                            c6_sim::diplomacy::Alliance {
                                a: owner,
                                b: other,
                                kind: c6_sim::diplomacy::AllianceKind::Cultural,
                                experience: 0,
                                until: 100,
                                boost_elapsed: 0,
                            },
                        );
                        assert!(c6_sim::diplomacy::alliance(&g, owner, other).is_some());
                    }
                }
                kind => g.units.get_mut(helper).unwrap().kind = kind.parse().unwrap(),
            }
            check_strength(r, g, a, b, owner.0, 0);
        }
    }
}

#[test]
fn ranged_bombard_and_recon_units_contribute_to_melee() {
    for support in [false, true] {
        for kind in [UnitKind::Archer, UnitKind::Catapult, UnitKind::Scout] {
            let (mut r, mut g, a, b, helper) =
                arena(false, UnitKind::Horseman, UnitKind::Slinger, support);
            let helper = g.units.get_mut(helper).unwrap();
            helper.kind = kind.into();
            helper.hp = 1;
            let definition = r.units.get_mut(kind).unwrap();
            definition.melee = i32::from(kind == UnitKind::Scout);
            definition.ranged = i32::from(kind == UnitKind::Archer);
            definition.bombard = i32::from(kind == UnitKind::Catapult);
            check_strength(r, g, a, b, u32::from(support), 2);
        }
    }
}

#[test]
fn amphibious_melee_receives_flanking_even_from_a_ship_sharing_its_tile() {
    let (r, mut g, a, b, helper) = arena(false, UnitKind::Horseman, UnitKind::Warrior, false);
    let attacker = g.units.get_mut(a).unwrap();
    attacker.embarked = true;
    let coast = attacker.plot;
    g.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    unit(&mut g, 0, UnitKind::Galley, coast);
    // The ship and the other land unit each contribute.
    assert_ne!(g.units.get(helper).unwrap().plot, coast);
    check_strength(r, g, a, b, 0, 4);
}

#[test]
fn defensible_sites_ignore_flanking_and_adjacent_garrisons_contribute() {
    for city_center in [false, true] {
        let (r, mut g, a, b, _) = arena(false, UnitKind::Horseman, UnitKind::Warrior, false);
        let plot = g.units.get(b).unwrap().plot;
        let target = if city_center {
            AttackTarget::City(fortified_sites::city(&mut g, 1, plot))
        } else {
            let city = fortified_sites::city(&mut g, 1, PlotId(0));
            AttackTarget::District(fortified_sites::district(
                &r,
                &mut g,
                city,
                DistrictKind::Encampment,
                plot,
                true,
            ))
        };
        let mut control = g.clone();
        control
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .civics
            .remove(&CivicId::MilitaryTradition);
        let actual = attack_target(r.clone(), g, a, target, AttackMode::Melee);
        let control = attack_target(r, control, a, target, AttackMode::Melee);
        same_combat(&actual, &control, a, b);
        match target {
            AttackTarget::City(id) => assert_eq!(
                actual.cities.get(id).unwrap().hp,
                control.cities.get(id).unwrap().hp
            ),
            AttackTarget::District(id) => assert_eq!(
                actual.districts.get(id).unwrap().fortification,
                control.districts.get(id).unwrap().fortification
            ),
            _ => unreachable!(),
        }
    }
    for support in [false, true] {
        let (r, mut g, a, b, helper) = arena(false, UnitKind::Horseman, UnitKind::Archer, support);
        let site = g.units.get(helper).unwrap();
        let (owner, plot) = (site.owner.0, site.plot);
        fortified_sites::city(&mut g, owner, plot);
        check_strength(r, g, a, b, owner, 2);
    }
}

#[test]
fn barbarians_use_the_military_tradition_persisted_by_activation() {
    let (r, mut g, a, b, helper) = arena(false, UnitKind::Horseman, UnitKind::Archer, true);
    let barbarian = g.players.insert(Player {
        alive: true,
        kind: PlayerKind::Barbarian,
        ..Default::default()
    });
    for id in [b, helper] {
        change_owner(&mut g, id, barbarian);
    }
    let check_support = |game: &Game, expected| {
        let mut control = game.clone();
        remove_helper(&mut control, helper);
        let mut control_rules = r.clone();
        control_rules.units.get_mut(UnitKind::Archer).unwrap().melee += expected;
        same_combat(
            &attack(r.clone(), game.clone(), a, b, false),
            &attack(control_rules, control, a, b, false),
            a,
            b,
        );
    };
    let unlocked = |game: &Game| {
        game.players
            .get(barbarian)
            .unwrap()
            .civics
            .contains(&CivicId::MilitaryTradition)
    };

    for actor in [PlayerId(0), PlayerId(2)] {
        g.players
            .get_mut(actor)
            .unwrap()
            .civics
            .remove(&CivicId::MilitaryTradition);
    }
    c6_sim::npc::on_round(&r, &mut g);
    assert!(!unlocked(&g));
    check_support(&g, 0);

    // A major's death changes the threshold for the next Barbarian activation.
    g.players.get_mut(PlayerId(2)).unwrap().alive = false;
    assert!(!unlocked(&g));
    check_support(&g, 0);
    c6_sim::npc::on_round(&r, &mut g);
    assert!(unlocked(&g));
    check_support(&g, 2);

    g.players.get_mut(PlayerId(1)).unwrap().alive = false;
    c6_sim::npc::on_round(&r, &mut g);
    assert!(unlocked(&g));
    check_support(&g, 2);
}

#[test]
fn leader_identity_is_separate_from_civilization_and_enemy_private_state() {
    let (r, mut g, a, b, _) = arena(false, UnitKind::Horseman, UnitKind::Warrior, false);
    // Test trait ownership rather than setup's normal leader/civilization pairing.
    sultan(&mut g, 0);
    g.players.get_mut(PlayerId(0)).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Egypt));
    check_strength(r.clone(), g.clone(), a, b, 0, 4);
    let mut private = g.clone();
    private.players.get_mut(PlayerId(2)).unwrap().leader = Some(LeaderKind::SultanSaladin);
    private
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .gold
        .add_cents(i64::from(12345));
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
    let (r, g, a, b, _) = arena(false, UnitKind::Horseman, UnitKind::Warrior, false);
    // Arabia with Vizier Saladin retains the ordinary +2, not the Sultan's +4.
    check_strength(r, g, a, b, 0, 2);
}
#[test]
fn ranged_attack_does_not_gain_flanking() {
    let (r, mut g, a, b, _) = arena(false, UnitKind::Archer, UnitKind::Warrior, false);
    sultan(&mut g, 0);
    let mut control = g.clone();
    control.players.get_mut(PlayerId(0)).unwrap().leader = Some(LeaderKind::Saladin);
    same_combat(
        &attack(r.clone(), g, a, b, true),
        &attack(r, control, a, b, true),
        a,
        b,
    );
}

#[test]
fn combat_context_stays_derived_and_snapshot_replay_is_deterministic() {
    let (r, mut g, a, b, _) = arena(false, UnitKind::Horseman, UnitKind::Warrior, false);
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
