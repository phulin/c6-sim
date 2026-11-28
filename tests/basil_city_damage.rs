//! Independent public-rule regressions, not native Civ VI parity.
use c6_sim::model::DistrictKind;
#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
use c6_sim::{
    civilization::complete as civ,
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass},
    setup::{GameConfig, new_game},
    tactics::{self, AttackMethod},
};
use std::sync::Arc;

fn fixture(kind: &str) -> (Simulator, UnitId, CityId, ReligionId) {
    let rules = Ruleset::stock();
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
    game.systems.geography.unit_gifts.clear();
    game.systems.geography.fjord_visits.clear();
    game.board.cliff_edges.clear();
    game.board.clear_rivers();
    game.systems.geography.river_names.clear();
    for tile in &mut game.board.plots {
        *tile = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    let all: std::collections::BTreeSet<_> = (0..game.board.plots.len())
        .map(|n| PlotId(n as u32))
        .collect();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.known_cliff_edges.clear();
        p.visible = all.clone().into();
        p.discovered = all.clone();
    }
    let p = game.players.get_mut(PlayerId(0)).unwrap();
    p.civilization = "byzantium".into();
    p.leader = "basil_ii".into();
    game.systems.tactics.strongest_melee.insert(PlayerId(1), 40);
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let religion = game.world.religions.insert(Religion {
        founder: PlayerId(0),
        name: "Basil's religion".into(),
        ..Default::default()
    });
    game.players.get_mut(PlayerId(0)).unwrap().religion = Some(religion);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let city = game.cities.insert(City {
        owner: PlayerId(1),
        founder: PlayerId(1),
        plot: to,
        population: 4,
        hp: 200,
        loyalty: 100,
        territory: [to].into(),
        religion_followers: [(religion, 4)].into(),
        religious_pressure: [(religion, 2000)].into(),
        ..Default::default()
    });
    let center = game.districts.insert(District {
        city,
        plot: to,
        kind: DistrictKind::CityCenter,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    legacy_fortifications::perimeter(&mut game, city);
    game.players.get_mut(PlayerId(1)).unwrap().cities.push(city);
    let tile = game.board.get_mut(to).unwrap();
    tile.city = Some(city);
    tile.district = Some(center);
    tile.owner = Some(PlayerId(1));
    let attacker = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: kind.into(),
        plot: from,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(rules.units[kind].movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .push(attacker);
    for (_, p) in game.players.iter_mut() {
        p.known_plots = game
            .board
            .plots
            .iter()
            .enumerate()
            .map(|(n, t)| (PlotId(n as u32), t.clone()))
            .collect();
    }
    (
        Simulator {
            rules: Arc::new(rules),
            game,
        },
        attacker,
        city,
        religion,
    )
}
fn order(attacker: UnitId, city: CityId) -> Command {
    Command::Attack {
        attacker,
        target: AttackTarget::City(city),
        mode: AttackMode::Melee,
    }
}
fn copy(s: &Simulator) -> Simulator {
    Simulator {
        rules: s.rules.clone(),
        game: s.game.clone(),
    }
}

#[test]
fn matching_land_cavalry_rolls_full_damage_separately_against_city_and_walls() {
    for kind in ["horseman", "heavy_chariot", "tagma"] {
        let (mut full, a, c, _) = fixture(kind);
        c6_sim::visibility::refresh_visibility(&full.rules, &mut full.game);
        full.game.rng.gameplay = c6_sim::rng::Rng::new(20);
        // Match the +3 from surviving Ancient Walls so only damage protection changes.
        let mut unwalled = copy(&full);
        unwalled
            .game
            .cities
            .get_mut(c)
            .unwrap()
            .outer_defense
            .damage = 100;
        *unwalled
            .game
            .systems
            .tactics
            .strongest_melee
            .get_mut(&PlayerId(1))
            .unwrap() += 3;
        assert_eq!(
            tactics::city_defense_strength(&full.rules, &full.game, c),
            tactics::city_defense_strength(&unwalled.rules, &unwalled.game, c),
        );
        let mut ordinary = copy(&full);
        ordinary.game.players.get_mut(PlayerId(0)).unwrap().leader = "theodora".into();
        let mut wall_roll = copy(&unwalled);
        wall_roll.game.rng.gameplay.below(12).unwrap();
        let before = full.snapshot_json().unwrap();
        let command = order(a, c);
        full.validate(PlayerId(0), &command).unwrap();
        assert!(full.player_view().unwrap().allows(&command).unwrap());
        assert_eq!(before, full.snapshot_json().unwrap());
        for s in [&mut full, &mut unwalled, &mut ordinary, &mut wall_roll] {
            s.execute(PlayerId(0), command.clone()).unwrap();
        }
        let damage = 200 - unwalled.game.cities.get(c).unwrap().hp;
        assert!(
            damage > 10 && damage < 100,
            "fixture damage {kind}: {damage}"
        );
        assert_eq!(full.game.cities.get(c).unwrap().hp, 200 - damage);
        let wall_damage = 200 - wall_roll.game.cities.get(c).unwrap().hp;
        assert_ne!(wall_damage, damage, "{kind}");
        assert_eq!(
            c6_sim::fortifications::city_remaining(&full.rules, &full.game, c),
            100 - wall_damage
        );
        let reduced = (wall_damage * 15 / 100).max(1);
        assert_eq!(ordinary.game.cities.get(c).unwrap().hp, 199);
        assert_eq!(
            c6_sim::fortifications::city_remaining(&ordinary.rules, &ordinary.game, c),
            100 - reduced
        );
        assert_eq!(full.game.rng, ordinary.game.rng);
        assert_eq!(full.game.rng, unwalled.game.rng);
        assert_eq!(
            full.game.units.get(a).unwrap().hp,
            ordinary.game.units.get(a).unwrap().hp
        );
        assert_eq!(full.game.units.get(a).unwrap().attacks_remaining, 0);
    }
}

#[test]
fn majority_and_founded_religion_are_current_and_not_owner_or_unit_religion() {
    let (mut s, a, c, religion) = fixture("horseman");
    let foreign = s.game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Other".into(),
        ..Default::default()
    });
    s.game.players.get_mut(PlayerId(1)).unwrap().religion = Some(foreign);
    s.game.units.get_mut(a).unwrap().religion = Some(foreign);
    assert!(civ::full_city_damage(&s.rules, &s.game, a, c));
    for followers in [vec![], vec![(religion, 2)], vec![(foreign, 4)]] {
        s.game.cities.get_mut(c).unwrap().religion_followers = followers.into_iter().collect();
        assert!(!civ::full_city_damage(&s.rules, &s.game, a, c));
        let mut baseline = copy(&s);
        baseline.game.players.get_mut(PlayerId(0)).unwrap().leader = "theodora".into();
        let mut changed = copy(&s);
        changed.execute(PlayerId(0), order(a, c)).unwrap();
        baseline.execute(PlayerId(0), order(a, c)).unwrap();
        assert_eq!(
            changed.game.cities.get(c).unwrap().hp,
            baseline.game.cities.get(c).unwrap().hp
        );
        assert_eq!(
            c6_sim::fortifications::city_remaining(&changed.rules, &changed.game, c),
            c6_sim::fortifications::city_remaining(&baseline.rules, &baseline.game, c)
        );
    }
    s.game.cities.get_mut(c).unwrap().religion_followers = [(religion, 3)].into();
    assert!(civ::full_city_damage(&s.rules, &s.game, a, c));
    s.game.players.get_mut(PlayerId(0)).unwrap().religion = None;
    assert!(!civ::full_city_damage(&s.rules, &s.game, a, c));
    let mut ordinary = copy(&s);
    ordinary.game.players.get_mut(PlayerId(0)).unwrap().leader = "theodora".into();
    s.execute(PlayerId(0), order(a, c)).unwrap();
    ordinary.execute(PlayerId(0), order(a, c)).unwrap();
    assert_eq!(
        s.game.cities.get(c).unwrap().hp,
        ordinary.game.cities.get(c).unwrap().hp
    );
    assert_eq!(
        c6_sim::fortifications::city_remaining(&s.rules, &s.game, c),
        c6_sim::fortifications::city_remaining(&ordinary.rules, &ordinary.game, c)
    );
}

#[test]
fn leader_class_and_domain_control_eligibility_and_methods_remain_separate() {
    for kind in [
        "horseman",
        "heavy_chariot",
        "tagma",
        "warrior",
        "spearman",
        "archer",
        "missionary",
        "warrior_monk",
        "galley",
    ] {
        let (mut s, a, c, _) = fixture(kind);
        let qualifies = matches!(
            s.rules.units[kind].class,
            UnitClass::LightCavalry | UnitClass::HeavyCavalry
        );
        assert_eq!(
            civ::full_city_damage(&s.rules, &s.game, a, c),
            qualifies,
            "{kind}"
        );
        assert_eq!(
            tactics::siege_wall_multiplier(&s.rules, &s.game, a, c, AttackMethod::Melee),
            if qualifies { 100 } else { 15 }
        );
        assert_eq!(
            tactics::siege_wall_multiplier(&s.rules, &s.game, a, c, AttackMethod::Ranged),
            50
        );
        // Ability follows leader identity even in a synthetic unrestricted pairing.
        s.game.players.get_mut(PlayerId(0)).unwrap().civilization = "rome".into();
        assert_eq!(civ::full_city_damage(&s.rules, &s.game, a, c), qualifies);
        s.game.players.get_mut(PlayerId(0)).unwrap().leader = "trajan".into();
        assert!(!civ::full_city_damage(&s.rules, &s.game, a, c));
    }
    let (mut s, a, c, _) = fixture("horseman");
    Arc::make_mut(&mut s.rules)
        .units
        .get_mut("horseman")
        .unwrap()
        .domain = Domain::Sea;
    assert!(!civ::full_city_damage(&s.rules, &s.game, a, c));
}

#[test]
fn all_wall_eras_and_pillaged_buildings_keep_full_damage_without_bypass() {
    for building in ["ancient_walls", "medieval_walls", "renaissance_walls"] {
        let (mut s, a, c, _) = fixture("horseman");
        let d = s.game.cities.get(c).unwrap().districts[0];
        s.game
            .districts
            .get_mut(d)
            .unwrap()
            .buildings
            .install(building.into());
        for pillaged in [false, true] {
            s.game
                .districts
                .get_mut(d)
                .unwrap()
                .buildings
                .set_pillaged(building, pillaged);
            assert_eq!(
                tactics::siege_wall_multiplier(&s.rules, &s.game, a, c, AttackMethod::Melee),
                100
            );
            assert!(!tactics::bypasses_walls(
                &s.rules,
                &s.game,
                a,
                c,
                AttackMethod::Melee
            ));
            let old_outer = c6_sim::fortifications::city_remaining(&s.rules, &s.game, c);
            let mut attack = copy(&s);
            attack.execute(PlayerId(0), order(a, c)).unwrap();
            assert!(
                c6_sim::fortifications::city_remaining(&attack.rules, &attack.game, c) < old_outer
            );
            assert!(attack.game.cities.get(c).unwrap().hp < 190);
        }
    }
    let (mut s, a, c, _) = fixture("horseman");
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .technologies
        .insert("steel".into());
    assert_eq!(
        tactics::siege_wall_multiplier(&s.rules, &s.game, a, c, AttackMethod::Melee),
        100
    );
}

#[test]
fn player_view_redacts_hidden_majority_and_queries_are_pure() {
    let (mut s, a, c, religion) = fixture("horseman");
    let before = s.snapshot_json().unwrap();
    let view = s.player_view().unwrap();
    assert_eq!(view.known_city_majority(c), Some(Some(religion)));
    assert!(civ::full_city_damage(&s.rules, &s.game, a, c));
    assert_eq!(before, s.snapshot_json().unwrap());
    let city = s.game.cities.get_mut(c).unwrap();
    let plot = city.plot;
    let followers = std::mem::take(&mut city.religion_followers);
    assert_eq!(s.player_view().unwrap().known_city_majority(c), Some(None));
    s.game.cities.get_mut(c).unwrap().religion_followers = followers;
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&plot);
    assert_eq!(s.player_view().unwrap().known_city_majority(c), None);
}

#[test]
fn admitted_snapshot_replays_damage_and_capture_uses_existing_pending_decision() {
    let (s, a, c, _) = fixture("heavy_chariot");
    let mut admitted = Simulator::new(s.rules.clone(), s.game).unwrap();
    let mut replay =
        Simulator::from_snapshot_json(admitted.rules.clone(), &admitted.snapshot_json().unwrap())
            .unwrap();
    admitted.execute(PlayerId(0), order(a, c)).unwrap();
    replay.execute(PlayerId(0), order(a, c)).unwrap();
    assert_eq!(
        admitted.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    let (mut capture, a, c, religion) = fixture("heavy_chariot");
    capture.game.cities.get_mut(c).unwrap().hp = 1;
    capture.execute(PlayerId(0), order(a, c)).unwrap();
    assert_eq!(capture.game.cities.get(c).unwrap().owner, PlayerId(0));
    assert_eq!(
        capture.game.units.get(a).unwrap().plot,
        capture.game.cities.get(c).unwrap().plot
    );
    assert!(capture.game.systems.pending_captures.contains_key(&c));
    assert_eq!(
        c6_sim::religion::majority(capture.game.cities.get(c).unwrap()),
        Some(religion)
    );
}

#[test]
fn other_classes_keep_existing_damage_and_religious_units_cannot_city_attack() {
    for kind in ["warrior", "spearman", "archer", "catapult", "missionary"] {
        let (mut basil, a, c, _) = fixture(kind);
        let mut ordinary = copy(&basil);
        ordinary.game.players.get_mut(PlayerId(0)).unwrap().leader = "theodora".into();
        let mode = basil.rules.units[kind]
            .attack_modes
            .first()
            .copied()
            .unwrap_or(AttackMode::Melee);
        let command = Command::Attack {
            attacker: a,
            target: AttackTarget::City(c),
            mode,
        };
        if kind == "missionary" {
            let before = basil.snapshot_json().unwrap();
            assert!(basil.execute(PlayerId(0), command).is_err());
            assert_eq!(before, basil.snapshot_json().unwrap());
            continue;
        }
        basil.execute(PlayerId(0), command.clone()).unwrap();
        ordinary.execute(PlayerId(0), command).unwrap();
        assert_eq!(
            basil.game.cities.get(c).unwrap().hp,
            ordinary.game.cities.get(c).unwrap().hp,
            "{kind}"
        );
        assert_eq!(
            c6_sim::fortifications::city_remaining(&basil.rules, &basil.game, c),
            c6_sim::fortifications::city_remaining(&ordinary.rules, &ordinary.game, c),
            "{kind}"
        );
        assert_eq!(basil.game.rng, ordinary.game.rng);
    }
}
