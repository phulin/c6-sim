//! Command-level coverage for ordinary and Sultan Saladin combat adjacency.
use c6_sim::model::DistrictKind;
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
        .remove("military_tradition");
    let id = if owner == 0 { a } else { b };
    let kind = control.units.get(id).unwrap().kind.clone();
    control_rules.units.get_mut(kind.as_str()).unwrap().melee += expected;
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
fn military_tradition_is_required_for_each_side() {
    for support in [false, true] {
        let (r, mut g, a, b, helper) = arena(false, "horseman", "archer", support);
        g.players
            .get_mut(PlayerId(u32::from(support)))
            .unwrap()
            .civics
            .remove("military_tradition");
        let mut control = g.clone();
        remove_helper(&mut control, helper);
        same_combat(
            &attack(r.clone(), g, a, b, false),
            &attack(r, control, a, b, false),
            a,
            b,
        );
    }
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
            let (r, mut g, a, b, helper) = arena(false, "horseman", "archer", support);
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
                kind => g.units.get_mut(helper).unwrap().kind = kind.into(),
            }
            check_strength(r, g, a, b, owner.0, 0);
        }
    }
}

#[test]
fn ranged_bombard_and_recon_units_contribute_to_melee() {
    for support in [false, true] {
        for kind in ["archer", "catapult", "scout"] {
            let (mut r, mut g, a, b, helper) = arena(false, "horseman", "slinger", support);
            let helper = g.units.get_mut(helper).unwrap();
            helper.kind = kind.into();
            helper.hp = 1;
            let definition = r.units.get_mut(kind).unwrap();
            definition.melee = i32::from(kind == "scout");
            definition.ranged = i32::from(kind == "archer");
            definition.bombard = i32::from(kind == "catapult");
            check_strength(r, g, a, b, u32::from(support), 2);
        }
    }
}

#[test]
fn river_does_not_block_flanking_or_support_for_a_fortified_defender() {
    for support in [false, true] {
        let (r, mut g, a, b, helper) = arena(false, "horseman", "archer", support);
        let target = g.units.get(b).unwrap().plot;
        // The penalty on the attacker is independent of the contributor's edge.
        assert!(
            g.board
                .set_river(g.units.get(a).unwrap().plot, target, true)
        );
        assert!(
            g.board
                .set_river(g.units.get(helper).unwrap().plot, target, true)
        );
        let defender = g.units.get_mut(b).unwrap();
        defender.fortified = true;
        defender.fortified_turns = 2;
        assert_eq!(c6_sim::tactics::fortification_bonus(&r, &g, b), 6);
        check_strength(r, g, a, b, u32::from(support), 2);
    }
}

#[test]
fn same_owner_land_and_naval_units_contribute_across_coast() {
    for support in [false, true] {
        let owner = u32::from(support);
        let (mut r, mut g, a, b, helper) = arena(false, "horseman", "archer", support);
        let ship = g.units.get_mut(helper).unwrap();
        ship.kind = "quadrireme".into();
        let coast = ship.plot;
        g.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
        let embarked = unit(&mut g, owner, "scout", coast);
        r.units.get_mut("scout").unwrap().melee = 0;
        g.units.get_mut(embarked).unwrap().embarked = true;
        g.systems
            .tactics
            .units
            .entry(embarked)
            .or_default()
            .formation = 3;
        let civilian = unit(&mut g, owner, "builder", coast);
        g.units.get_mut(civilian).unwrap().embarked = true;
        let support_equipment = unit(&mut g, owner, "battering_ram", coast);
        g.units.get_mut(support_equipment).unwrap().embarked = true;
        check_strength(r, g, a, b, owner, if support { 4 } else { 2 });

        let (r, mut g, a, b, helper) = arena(true, "galley", "caravel", support);
        let land = g.units.get_mut(helper).unwrap();
        land.kind = "archer".into();
        g.board.get_mut(land.plot).unwrap().terrain = Terrain::Grassland;
        check_strength(r, g, a, b, owner, 2);
    }
}

#[test]
fn amphibious_melee_receives_flanking_even_from_a_ship_sharing_its_tile() {
    let (r, mut g, a, b, helper) = arena(false, "horseman", "warrior", false);
    let attacker = g.units.get_mut(a).unwrap();
    attacker.embarked = true;
    let coast = attacker.plot;
    g.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    unit(&mut g, 0, "galley", coast);
    // The ship and the other land unit each contribute.
    assert_ne!(g.units.get(helper).unwrap().plot, coast);
    check_strength(r, g, a, b, 0, 4);
}

#[test]
fn embarked_defender_gets_support_against_naval_melee() {
    let (r, mut g, a, b, helper) = arena(true, "galley", "scout", true);
    g.units.get_mut(b).unwrap().embarked = true;
    let mut without_support = g.clone();
    remove_helper(&mut without_support, helper);

    let mut rng = g.rng.clone();
    let roll = 24 + rng.gameplay.below(12).unwrap();
    for (game, defense) in [(g, 12), (without_support, 10)] {
        let result = attack(r.clone(), game, a, b, false);
        assert_eq!(
            result.units.get(b).unwrap().hp,
            100 - c6_sim::tactics::combat_damage(30 - defense, roll)
        );
        assert_eq!(result.units.get(a).unwrap().hp, 100);
        assert_eq!(result.rng, rng);
    }
}

#[test]
fn aircraft_contribute_support_alongside_surface_units() {
    for support in [false, true] {
        let (r, mut g, a, b, helper) = arena(false, "horseman", "archer", support);
        let owner = u32::from(support);
        let plot = g.units.get(helper).unwrap().plot;
        let base = fortified_sites::city(&mut g, owner, plot);
        let fighter = unit(&mut g, owner, "fighter", plot);
        g.systems.air.aircraft.insert(
            fighter,
            c6_sim::air::Aircraft {
                base: c6_sim::air::Base::City(base),
                patrol: None,
            },
        );
        check_strength(r, g, a, b, owner, if support { 4 } else { 2 });
    }
}

#[test]
fn civilian_formation_defender_skips_both_adjacency_modifiers() {
    for support in [false, true] {
        let (mut r, g, a, b, _) = arena(false, "horseman", "archer", support);
        r.units.get_mut("archer").unwrap().formation_class =
            Some(c6_sim::rules::FormationClass::Civilian);
        check_strength(r, g, a, b, u32::from(support), 0);
    }
}

#[test]
fn melee_and_anti_air_strength_gate_support_for_support_formations() {
    use c6_sim::rules::{FormationClass, UnitClass};

    for (kind, melee, support) in [("archer", 0, 0), ("archer", 20, 2), ("anti_air_gun", 0, 2)] {
        let (mut r, g, a, b, _) = arena(false, "horseman", kind, true);
        let defender = r.units.get_mut(kind).unwrap();
        // Give the synthetic Support defender a physical attack so its ordinary
        // melee defense can expose the independent melee and Anti-Air support gates.
        defender.class = UnitClass::Ranged;
        defender.formation_class = Some(FormationClass::Support);
        defender.melee = melee;
        defender.ranged = defender.ranged.max(1);

        let attack_strength = 15;
        r.units.get_mut("horseman").unwrap().melee = attack_strength;
        let defense_strength = melee + support;
        let mut rng = g.rng.clone();
        let mut roll = || 24 + rng.gameplay.below(12).unwrap();
        let damage = if melee > 0 {
            c6_sim::tactics::combat_damage(attack_strength - defense_strength, roll())
        } else {
            65
        };
        let retaliation_roll = roll();
        let retaliation = if defense_strength == 0 {
            1
        } else {
            c6_sim::tactics::combat_damage(defense_strength - attack_strength, retaliation_roll)
        };
        let result = attack(r, g, a, b, false);
        assert_eq!(result.units.get(b).unwrap().hp, 100 - damage);
        assert_eq!(result.units.get(a).unwrap().hp, 100 - retaliation);
        assert_eq!(result.rng, rng);
    }
}

#[test]
fn ranged_and_bombard_attacks_ignore_support() {
    for (attacker, mode) in [
        ("archer", AttackMode::Ranged),
        ("catapult", AttackMode::Bombard),
    ] {
        let (r, mut g, a, b, helper) = arena(false, attacker, "warrior", true);
        let allowance = c6_sim::query::unit_stats(&r, &g, a).unwrap().movement;
        let attacker = g.units.get_mut(a).unwrap();
        attacker.movement = allowance;
        attacker.movement_start = Some(allowance);
        let mut control = g.clone();
        remove_helper(&mut control, helper);
        let target = AttackTarget::Unit(b);
        same_combat(
            &attack_target(r.clone(), g, a, target, mode),
            &attack_target(r, control, a, target, mode),
            a,
            b,
        );
    }
}

#[test]
fn support_ignores_bridge_and_canal_connections() {
    for connects in [false, true] {
        let (mut r, mut g, a, b, helper) = arena(false, "horseman", "archer", true);
        let plot = g.units.get(helper).unwrap().plot;
        let target = g.units.get(b).unwrap().plot;
        let city = fortified_sites::city(&mut g, 1, PlotId(0));
        let kind = "directional_bridge".to_owned();
        let definition = r.wonders["golden_gate_bridge"].clone();
        r.wonders.insert((&kind).into(), definition);
        g.world.wonders.insert((&kind).into(), city);
        g.world.wonder_sites.insert(
            plot,
            WonderSite {
                city,
                kind: (&kind).into(),
                layout: WonderLayout::Bridge {
                    axis: u8::from(!connects),
                },
                status: c6_sim::production::ConstructionStatus::Complete,
                admitted_feature: None,
            },
        );
        let tile = g.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Coast;
        tile.wonder = Some(kind.into());
        assert_eq!(c6_sim::bridges::land_edge(&r, &g, plot, target), connects);
        check_strength(r, g, a, b, 1, 2);

        let (r, mut g, a, b, helper) = arena(true, "galley", "caravel", true);
        let plot = g.units.get(helper).unwrap().plot;
        let target = g.units.get(b).unwrap().plot;
        let city = fortified_sites::city(&mut g, 1, PlotId(0));
        g.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        g.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Grassland;
        let canal =
            fortified_sites::district(&r, &mut g, city, DistrictKind::Canal.as_str(), plot, true);
        let ports =
            c6_sim::bridges::endpoints(g.board.geometry(), plot, u8::from(!connects)).unwrap();
        g.districts.get_mut(canal).unwrap().layout = DistrictLayout::NavalPassage { ports };
        assert_eq!(c6_sim::canals::naval_edge(&r, &g, plot, target), connects);
        check_strength(r, g, a, b, 1, 2);
    }
}

#[test]
fn defensible_sites_ignore_flanking_and_adjacent_garrisons_contribute() {
    for city_center in [false, true] {
        let (r, mut g, a, b, _) = arena(false, "horseman", "warrior", false);
        let plot = g.units.get(b).unwrap().plot;
        let target = if city_center {
            AttackTarget::City(fortified_sites::city(&mut g, 1, plot))
        } else {
            let city = fortified_sites::city(&mut g, 1, PlotId(0));
            AttackTarget::District(fortified_sites::district(
                &r,
                &mut g,
                city,
                DistrictKind::Encampment.as_str(),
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
            .remove("military_tradition");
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
        let (r, mut g, a, b, helper) = arena(false, "horseman", "archer", support);
        let site = g.units.get(helper).unwrap();
        let (owner, plot) = (site.owner.0, site.plot);
        fortified_sites::city(&mut g, owner, plot);
        check_strength(r, g, a, b, owner, 2);
    }
}

#[test]
fn units_on_third_party_districts_allow_support_and_flanking() {
    for (kind, complete, pillaged) in [
        (DistrictKind::Encampment, true, false),
        (DistrictKind::Oppidum, true, false),
        (DistrictKind::Encampment, false, false),
        (DistrictKind::Encampment, true, true),
        (DistrictKind::Campus, true, false),
    ] {
        for support in [false, true] {
            let (r, mut g, a, b, _) = arena(false, "horseman", "archer", support);
            let plot = g.units.get(b).unwrap().plot;
            // Keep the neutral district undefended so the attack reaches the adjacency modifiers.
            g.systems.tactics.strongest_melee.remove(&PlayerId(2));
            let city = fortified_sites::city(&mut g, 2, PlotId(0));
            let district =
                fortified_sites::district(&r, &mut g, city, kind.as_str(), plot, complete);
            g.districts.get_mut(district).unwrap().pillaged = pillaged;
            check_strength(r, g, a, b, u32::from(support), 2);
        }
    }
}

#[test]
fn barbarians_use_the_military_tradition_persisted_by_activation() {
    let (r, mut g, a, b, helper) = arena(false, "horseman", "archer", true);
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
        control_rules.units.get_mut("archer").unwrap().melee += expected;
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
            .contains("military_tradition")
    };

    for actor in [PlayerId(0), PlayerId(2)] {
        g.players
            .get_mut(actor)
            .unwrap()
            .civics
            .remove("military_tradition");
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
    let (r, mut g, a, b, _) = arena(false, "horseman", "warrior", false);
    // Test trait ownership rather than setup's normal leader/civilization pairing.
    sultan(&mut g, 0);
    g.players.get_mut(PlayerId(0)).unwrap().civilization = "egypt".into();
    check_strength(r.clone(), g.clone(), a, b, 0, 4);
    let mut private = g.clone();
    private.players.get_mut(PlayerId(2)).unwrap().leader = "sultan_saladin".into();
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
