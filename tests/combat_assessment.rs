//! Admission/discovery regressions for this independent approximate simulator.
use c6_sim::{
    action_space::{ActionFamily, Availability},
    air,
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::{Ruleset, UnitClass},
    setup::{GameConfig, new_game},
    tactics, visibility,
};
use std::sync::Arc;
fn fixture() -> (Ruleset, Game) {
    let mut rules = Ruleset::stock();
    air::install_rules(&mut rules);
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
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..game.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut game.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        p.hills = false;
        p.owner = None;
    }
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (rules, game)
}
fn unit(rules: &Ruleset, game: &mut Game, owner: u32, kind: &str, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(rules.units[kind].movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players
        .get_mut(PlayerId(owner))
        .unwrap()
        .units
        .push(id);
    id
}

fn arena(kind: &str, distance: u32) -> (Simulator, UnitId, UnitId) {
    let (rules, mut game) = fixture();
    for (_, p) in game.players.iter_mut() {
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
    }
    let from = PlotId(0);
    let to = game
        .board
        .ids()
        .find(|&p| game.board.distance(from, p) == Some(distance))
        .unwrap();
    let a = unit(&rules, &mut game, 0, kind, from);
    let b = unit(&rules, &mut game, 1, "warrior", to);
    // Siege starts at its full budget, including the serialized activation baseline.
    let movement = game.units.get(a).unwrap().movement;
    game.units.get_mut(a).unwrap().movement_start = Some(movement);
    for (_, p) in game.players.iter_mut() {
        p.discovered = (*p.visible).clone();
        p.known_plots = game
            .board
            .plots
            .iter()
            .enumerate()
            .map(|(i, t)| (PlotId(i as u32), t.clone()))
            .collect();
    }
    (
        Simulator {
            rules: Arc::new(rules),
            game,
        },
        a,
        b,
    )
}
fn attacks(s: &Simulator) -> Vec<(Availability, Command)> {
    let o = visibility::observe_with_rules(&s.rules, &s.game, PlayerId(0)).unwrap();
    observed_attacks(&s.rules, &o)
}
fn observed_attacks(rules: &Ruleset, o: &visibility::Observation) -> Vec<(Availability, Command)> {
    tactics::action_options(rules, o)
        .into_iter()
        .flat_map(|f| {
            if let ActionFamily::Attack(a) = f.choices {
                a.targets
                    .into_iter()
                    .map(|target| {
                        (
                            f.availability.clone(),
                            Command::Attack {
                                attacker: a.attacker,
                                target,
                                mode: a.mode,
                            },
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            }
        })
        .collect()
}
fn command(a: UnitId, b: UnitId, mode: AttackMode) -> Command {
    Command::Attack {
        attacker: a,
        target: AttackTarget::Unit(b),
        mode,
    }
}

fn assert_borrowed_attacks_match_export(s: &Simulator, attacker: UnitId) {
    let view = s.player_view().unwrap();
    let borrowed = view.attack_options(attacker);
    let actions = view.action_space().unwrap();
    let exported = actions.families.iter().filter(|family| {
        matches!(&family.choices, ActionFamily::Attack(options) if options.attacker == attacker)
    }).collect::<Vec<_>>();
    assert_eq!(
        serde_json::to_value(&borrowed).unwrap(),
        serde_json::to_value(exported).unwrap(),
    );
    for family in borrowed {
        let ActionFamily::Attack(options) = family.choices else {
            panic!("attack query returned another action family");
        };
        for target in options.targets {
            let command = Command::Attack {
                attacker,
                mode: options.mode,
                target,
            };
            assert_eq!(
                view.attack_availability(attacker, options.mode, target)
                    .as_ref(),
                actions.availability(&command),
            );
            assert_eq!(view.allows(&command).unwrap(), actions.contains(&command));
        }
    }
}

#[test]
fn confirmed_sight_candidates_validate_and_execute_on_equivalent_states() {
    for (kind, distance, mode) in [
        ("warrior", 1, AttackMode::Melee),
        ("archer", 2, AttackMode::Ranged),
        ("catapult", 2, AttackMode::Bombard),
        ("immortal", 1, AttackMode::Melee),
        ("immortal", 1, AttackMode::Ranged),
    ] {
        let (mut s, a, b) = arena(kind, distance);
        visibility::refresh_visibility(&s.rules, &mut s.game);
        assert_borrowed_attacks_match_export(&s, a);
        let expected = command(a, b, mode);
        let offered = attacks(&s);
        assert!(
            offered.iter().any(|(availability, c)| !matches!(
                availability,
                Availability::Unconfirmed { .. }
            ) && c == &expected),
            "{kind}: {offered:?}"
        );
        let before = serde_json::to_vec(&s.game).unwrap();
        for (availability, c) in offered {
            if matches!(availability, Availability::Unconfirmed { .. }) {
                continue;
            }
            let mut equivalent = Simulator {
                rules: s.rules.clone(),
                game: serde_json::from_slice(&before).unwrap(),
            };
            equivalent.validate(PlayerId(0), &c).unwrap();
            assert_eq!(before, serde_json::to_vec(&equivalent.game).unwrap());
            equivalent.execute(PlayerId(0), c).unwrap();
        }
    }
}
#[test]
fn category_and_initiator_gates_are_shared() {
    for kind in ["builder", "missionary", "battering_ram"] {
        let (mut s, a, b) = arena("warrior", 1);
        s.game.units.get_mut(b).unwrap().kind = kind.into();
        // A same-plot defender protects the support target.
        if kind == "battering_ram" {
            let at = s.game.units.get(b).unwrap().plot;
            unit(&s.rules, &mut s.game, 1, "warrior", at);
        }
        let c = command(a, b, AttackMode::Melee);
        assert!(
            !attacks(&s).iter().any(|(_, offered)| offered == &c),
            "{kind}"
        );
        assert!(s.validate(PlayerId(0), &c).is_err());
    }
    // Custom definitions with a military strength/mode still cannot initiate
    // ordinary combat from Support, Civilian or Religious classes.
    for class in [
        UnitClass::Support,
        UnitClass::Civilian,
        UnitClass::Religious,
    ] {
        let (mut s, a, b) = arena("warrior", 1);
        Arc::make_mut(&mut s.rules)
            .units
            .get_mut("warrior")
            .unwrap()
            .class = class;
        let c = command(a, b, AttackMode::Melee);
        assert!(!attacks(&s).iter().any(|(_, offered)| offered == &c));
        assert!(s.validate(PlayerId(0), &c).is_err());
    }
}
#[test]
fn hidden_changes_do_not_change_actor_attack_facts_or_consume_rng() {
    let (mut s, _, b) = arena("archer", 2);
    let hidden = s
        .game
        .board
        .ids()
        .find(|&p| s.game.board.distance(PlotId(0), p).is_some_and(|n| n > 5))
        .unwrap();
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&hidden);
    let before_rng = s.game.rng.clone();
    let before = attacks(&s);
    s.game.board.get_mut(hidden).unwrap().terrain = Terrain::Mountain;
    s.game
        .units
        .get_mut(b)
        .unwrap()
        .promotions
        .insert("tortoise".into());
    s.game.units.get_mut(b).unwrap().movement = c6_sim::MovementPoints::ZERO;
    let after = attacks(&s);
    assert_eq!(before, after);
    assert_eq!(before_rng, s.game.rng);
}

#[test]
fn stale_ranged_sight_stays_unconfirmed_and_hidden_obstructions_do_not_filter_it() {
    let (mut s, a, b) = arena("archer", 2);
    visibility::refresh_visibility(&s.rules, &mut s.game);
    let from = s.game.units.get(a).unwrap().plot;
    let to = s.game.units.get(b).unwrap().plot;
    s.game.players.get_mut(PlayerId(0)).unwrap().visible = [from, to].into();
    let c = command(a, b, AttackMode::Ranged);
    let before = attacks(&s);
    assert!(before.iter().any(|(availability, offered)| {
        offered == &c && matches!(availability, Availability::Unconfirmed { .. })
    }));
    assert!(s.validate(PlayerId(0), &c).is_err());
    assert_borrowed_attacks_match_export(&s, a);
    for mid in s.game.board.neighbors(from) {
        if s.game.board.distance(mid, to) == Some(1) {
            s.game.board.get_mut(mid).unwrap().terrain = Terrain::Mountain;
        }
    }
    assert_eq!(before, attacks(&s));
    assert_borrowed_attacks_match_export(&s, a);
}

#[test]
fn a_concealed_guard_or_its_last_sighting_cannot_filter_the_borrowed_choices() {
    let (mut concealed, attacker, support) = arena("archer", 2);
    let plot = concealed.game.units.get(support).unwrap().plot;
    concealed.game.units.get_mut(support).unwrap().kind = "battering_ram".into();
    let guard = unit(&concealed.rules, &mut concealed.game, 1, "scout", plot);
    let support_shot = command(attacker, support, AttackMode::Ranged);
    let guard_shot = command(attacker, guard, AttackMode::Ranged);
    visibility::refresh_visibility(&concealed.rules, &mut concealed.game);
    {
        let view = concealed.player_view().unwrap();
        assert!(view.allows(&guard_shot).unwrap());
        assert!(!view.allows(&support_shot).unwrap());
    }
    concealed
        .game
        .units
        .get_mut(guard)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    let mut departed = Simulator {
        rules: concealed.rules.clone(),
        game: concealed.game.clone(),
    };
    let distant = departed
        .game
        .board
        .ids()
        .find(|&candidate| {
            departed
                .game
                .board
                .distance(PlotId(0), candidate)
                .is_some_and(|distance| distance > 4)
        })
        .unwrap();
    departed.game.units.get_mut(guard).unwrap().plot = distant;

    for world in [&mut concealed, &mut departed] {
        visibility::refresh_visibility(&world.rules, &mut world.game);
        assert_borrowed_attacks_match_export(world, attacker);
        let known = world
            .game
            .systems
            .entity_knowledge
            .for_player(PlayerId(0))
            .unwrap();
        assert!(known.units.current(guard).is_none());
        assert_eq!(known.units.last_seen(guard).unwrap().plot, plot);
        let view = world.player_view().unwrap();
        assert!(!view.allows(&guard_shot).unwrap());
        assert!(
            !view
                .allows(&command(attacker, UnitId(u32::MAX), AttackMode::Ranged))
                .unwrap()
        );
        assert!(view.allows(&support_shot).unwrap());
    }
    let families = |s: &Simulator| {
        serde_json::to_value(s.player_view().unwrap().attack_options(attacker)).unwrap()
    };
    assert_eq!(families(&concealed), families(&departed));
    assert!(concealed.validate(PlayerId(0), &support_shot).is_err());
    assert!(departed.validate(PlayerId(0), &support_shot).is_ok());
}

#[test]
fn borrowed_attacks_distinguish_a_city_and_its_fortified_district() {
    let (mut s, attacker, guard) = arena("immortal", 1);
    let from = s.game.units.get(attacker).unwrap().plot;
    let site_plot = s.game.units.get(guard).unwrap().plot;
    let city_plot = s
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|&plot| plot != site_plot)
        .unwrap();
    let enemy = PlayerId(1);
    let city = s.game.cities.insert(City {
        owner: enemy,
        founder: enemy,
        plot: city_plot,
        population: 1,
        hp: 1,
        ..Default::default()
    });
    s.game.players.get_mut(enemy).unwrap().cities.push(city);
    let site = s.game.districts.insert(District {
        city,
        plot: site_plot,
        kind: "encampment".into(),
        construction: c6_sim::production::ConstructionStatus::Complete,
        fortification: Some(Default::default()),
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(site);
    let tile = s.game.board.get_mut(city_plot).unwrap();
    tile.city = Some(city);
    tile.owner = Some(enemy);
    let tile = s.game.board.get_mut(site_plot).unwrap();
    tile.district = Some(site);
    tile.owner = Some(enemy);
    visibility::refresh_visibility(&s.rules, &mut s.game);
    assert_borrowed_attacks_match_export(&s, attacker);
    {
        let view = s.player_view().unwrap();
        assert!(
            view.attack_availability(attacker, AttackMode::Melee, AttackTarget::City(city))
                .is_some()
        );
        assert!(
            view.attack_availability(attacker, AttackMode::Ranged, AttackTarget::City(city))
                .is_none()
        );
        assert!(
            view.attack_availability(attacker, AttackMode::Ranged, AttackTarget::District(site))
                .is_some()
        );
        assert!(
            !view
                .allows(&command(attacker, guard, AttackMode::Ranged))
                .unwrap()
        );
    }
    s.game
        .districts
        .get_mut(site)
        .unwrap()
        .fortification
        .as_mut()
        .unwrap()
        .inner_hp = 0;
    visibility::refresh_visibility(&s.rules, &mut s.game);
    assert_borrowed_attacks_match_export(&s, attacker);
    let view = s.player_view().unwrap();
    assert!(
        view.attack_availability(attacker, AttackMode::Melee, AttackTarget::District(site))
            .is_none()
    );
    assert!(
        view.allows(&command(attacker, guard, AttackMode::Ranged))
            .unwrap()
    );
}

#[test]
fn walls_and_urban_defenses_elevate_ranged_units_at_the_city_center() {
    let (mut base, a, b) = arena("archer", 2);
    visibility::refresh_visibility(&base.rules, &mut base.game);
    let owner = PlayerId(0);
    let from = base.game.units.get(a).unwrap().plot;
    let to = base.game.units.get(b).unwrap().plot;
    for mid in base.game.board.neighbors(from) {
        if base.game.board.distance(mid, to) == Some(1) {
            base.game.board.get_mut(mid).unwrap().hills = true;
        }
    }
    let city = base.game.cities.insert(City {
        owner,
        founder: owner,
        plot: from,
        population: 1,
        hp: 200,
        ..Default::default()
    });
    let center = base.game.districts.insert(District {
        city,
        plot: from,
        kind: "city_center".into(),
        ..Default::default()
    });
    base.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(center);
    base.game.players.get_mut(owner).unwrap().cities.push(city);
    let tile = base.game.board.get_mut(from).unwrap();
    tile.city = Some(city);
    tile.district = Some(center);
    tile.owner = Some(owner);
    let known_plots = base
        .game
        .board
        .ids()
        .map(|p| (p, base.game.board.get(p).unwrap().clone()))
        .collect();
    base.game.players.get_mut(owner).unwrap().known_plots = known_plots;

    let shot = command(a, b, AttackMode::Ranged);
    assert!(!attacks(&base).iter().any(|(_, offered)| offered == &shot));
    assert_borrowed_attacks_match_export(&base, a);
    assert!(
        base.validate(owner, &shot)
            .unwrap_err()
            .to_string()
            .contains("obscured")
    );

    for (wall, steel, depleted) in [
        (Some("ancient_walls"), false, false),
        (Some("medieval_walls"), false, false),
        (Some("renaissance_walls"), false, true),
        (None, true, false),
    ] {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        if let Some(wall) = wall {
            sim.game
                .districts
                .get_mut(center)
                .unwrap()
                .buildings
                .install(wall.into());
        }
        if steel {
            sim.game
                .players
                .get_mut(owner)
                .unwrap()
                .technologies
                .insert("steel".into());
        }
        if depleted {
            sim.game.cities.get_mut(city).unwrap().outer_defense.damage =
                c6_sim::fortifications::capacity(&sim.rules, &sim.game, city);
        }
        if !depleted {
            let city_shot = Command::System(c6_sim::systems::SystemCommand::Tactics(
                tactics::Command::CityRangedAttack { city, target: b },
            ));
            assert!(sim.validate(owner, &city_shot).is_err());
            let view = visibility::observe_with_rules(&sim.rules, &sim.game, owner).unwrap();
            assert!(
                !c6_sim::action_space::from_observation(&sim.rules, &view).contains(&city_shot)
            );
        }
        assert!(attacks(&sim).iter().any(|(availability, offered)| {
            offered == &shot && !matches!(availability, Availability::Unconfirmed { .. })
        }));
        assert_borrowed_attacks_match_export(&sim, a);
        sim.execute(owner, shot.clone()).unwrap();
    }
}

#[test]
fn wolfpack_retains_its_second_attack_without_granting_silent_running_movement() {
    let owner = PlayerId(0);
    for silent_running in [false, true] {
        let (mut sim, a, b) = arena("privateer", 1);
        let target = sim.game.units.get_mut(b).unwrap();
        target.kind = "destroyer".into();
        for tile in &mut sim.game.board.plots {
            tile.terrain = Terrain::Coast;
        }
        for (_, player) in sim.game.players.iter_mut() {
            for tile in player.known_plots.values_mut() {
                tile.terrain = Terrain::Coast;
            }
        }
        let unit = sim.game.units.get_mut(a).unwrap();
        unit.promotions.insert("wolfpack".into());
        if silent_running {
            unit.promotions.insert("silent_running".into());
        }
        let attack_allowance = tactics::attacks_per_turn(&sim.game, a);
        sim.game.units.get_mut(a).unwrap().attacks_remaining = attack_allowance;
        let shot = command(a, b, AttackMode::Ranged);
        let from = sim.game.units.get(a).unwrap().plot;
        let to = sim.game.units.get(b).unwrap().plot;
        let destination = sim
            .game
            .board
            .neighbors(from)
            .into_iter()
            .find(|p| *p != to)
            .unwrap();
        let movement = Command::MoveUnit {
            unit: a,
            to: destination,
        };
        let mut spent_at_start = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        spent_at_start.game.units.get_mut(a).unwrap().movement = c6_sim::MovementPoints::ZERO;
        assert!(spent_at_start.validate(owner, &shot).is_err());

        sim.execute(owner, shot.clone()).unwrap();
        let unit = sim.game.units.get(a).unwrap();
        assert_eq!(unit.attacks_remaining, 1);
        assert_eq!(unit.movement.is_empty(), !silent_running);
        assert_eq!(sim.validate(owner, &movement).is_ok(), silent_running);
        let view = visibility::observe_with_rules(&sim.rules, &sim.game, owner).unwrap();
        let options = c6_sim::action_space::from_observation(&sim.rules, &view);
        assert!(options.contains(&shot));
        assert_borrowed_attacks_match_export(&sim, a);
        assert_eq!(options.contains(&movement), silent_running);
        if silent_running {
            let mut skipped = Simulator {
                rules: sim.rules.clone(),
                game: sim.game.clone(),
            };
            skipped
                .execute(owner, Command::SkipUnit { unit: a })
                .unwrap();
            assert!(skipped.decision().action_space.contains(&shot));
            skipped.execute(owner, shot.clone()).unwrap();
            let attacker = skipped.game.units.get(a).unwrap();
            assert!(attacker.needs_orders());
            assert_eq!(attacker.attacks_remaining, 0);
        }

        // Readiness alone produces no attack choice when there is no target.
        let mut no_target = view;
        no_target.units.retain(|(id, _)| *id != b);
        assert!(observed_attacks(&sim.rules, &no_target).is_empty());

        // A saved activation preserves the second shot and its spent movement.
        let saved = serde_json::to_vec(&sim.game).unwrap();
        sim.game = serde_json::from_slice(&saved).unwrap();
        sim.execute(owner, shot.clone()).unwrap();
        assert_eq!(sim.game.units.get(a).unwrap().attacks_remaining, 0);
        assert!(!attacks(&sim).iter().any(|(_, offered)| offered == &shot));
        assert!(sim.validate(owner, &shot).is_err());
    }
}

#[test]
fn robot_bridge_arrival_matches_authoritative_nonembarking_surface() {
    let (mut s, a, b) = arena("giant_death_robot", 1);
    let center = PlotId(s.game.board.width * 3 + 3);
    let from = s
        .game
        .board
        .id_at(s.game.board.hex(center).unwrap().neighbor(1))
        .unwrap();
    s.game.units.get_mut(a).unwrap().plot = from;
    s.game.units.get_mut(b).unwrap().plot = center;
    let city = s.game.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(5),
        ..Default::default()
    });
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .cities
        .push(city);
    let kind = "golden_gate_bridge".to_string();
    s.game.world.wonders.insert(kind.clone(), city);
    s.game.world.wonder_sites.insert(
        center,
        WonderSite {
            city,
            kind: kind.clone(),
            layout: WonderLayout::Bridge { axis: 0 },
            status: c6_sim::production::ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
    s.game.board.get_mut(center).unwrap().terrain = Terrain::Coast;
    s.game.board.get_mut(center).unwrap().wonder = Some(kind);
    for (_, player) in s.game.players.iter_mut() {
        player
            .known_plots
            .insert(center, s.game.board.get(center).unwrap().clone());
    }
    assert!(c6_sim::bridges::deck(&s.rules, &s.game, center));
    assert!(!c6_sim::bridges::land_edge(&s.rules, &s.game, from, center));
    let c = command(a, b, AttackMode::Melee);
    assert!(attacks(&s).iter().any(|(availability, offered)| {
        offered == &c && !matches!(availability, Availability::Unconfirmed { .. })
    }));
    s.validate(PlayerId(0), &c).unwrap();
    s.execute(PlayerId(0), c).unwrap();
}

#[test]
fn exhausted_friendly_and_distant_targets_are_rejected_without_state_changes() {
    for case in ["exhausted", "friendly", "distant", "zero_strength"] {
        let (mut s, a, b) = arena("archer", 2);
        match case {
            "exhausted" => s.game.units.get_mut(a).unwrap().attacks_remaining = 0,
            "friendly" => {
                s.game
                    .diplomacy
                    .relation_mut(PlayerId(0), PlayerId(1))
                    .at_war = false
            }
            "distant" => {
                let from = s.game.units.get(a).unwrap().plot;
                let far = s
                    .game
                    .board
                    .ids()
                    .find(|&p| s.game.board.distance(from, p) == Some(4))
                    .unwrap();
                s.game.units.get_mut(b).unwrap().plot = far;
            }
            "zero_strength" => {
                Arc::make_mut(&mut s.rules)
                    .units
                    .get_mut("archer")
                    .unwrap()
                    .ranged = 0
            }
            _ => unreachable!(),
        }
        let before = serde_json::to_vec(&s.game).unwrap();
        let c = command(a, b, AttackMode::Ranged);
        assert!(
            !attacks(&s).iter().any(|(_, offered)| offered == &c),
            "{case}"
        );
        assert!(s.validate(PlayerId(0), &c).is_err(), "{case}");
        assert_eq!(before, serde_json::to_vec(&s.game).unwrap(), "{case}");
    }
}

#[test]
fn sparse_melee_observations_keep_unknown_entry_conditional() {
    let (mut s, a, b) = arena("warrior", 1);
    let target = s.game.units.get(b).unwrap().plot;
    let c = command(a, b, AttackMode::Melee);
    let complete = visibility::observe_with_rules(&s.rules, &s.game, PlayerId(0)).unwrap();
    let offered = |o: &visibility::Observation| {
        tactics::action_options(&s.rules, o)
            .into_iter()
            .find_map(|f| {
                if let ActionFamily::Attack(options) = f.choices
                    && options.attacker == a
                    && options.mode == AttackMode::Melee
                    && options.targets.contains(&AttackTarget::Unit(b))
                {
                    Some(f.availability)
                } else {
                    None
                }
            })
    };
    for missing in ["tile", "capabilities", "both"] {
        let mut sparse = complete.clone();
        if missing != "capabilities" {
            sparse.known_tiles.remove(&target);
        }
        if missing != "tile" {
            sparse.unit_movement.remove(&a);
        }
        assert!(
            matches!(offered(&sparse), Some(Availability::Conditional { .. })),
            "{missing}"
        );
    }
    let mut known_blocked = complete.clone();
    known_blocked.known_tiles.get_mut(&target).unwrap().terrain = Terrain::Mountain;
    assert_eq!(offered(&known_blocked), None);
    // A conditional proposal does not bypass authoritative terrain admission.
    s.validate(PlayerId(0), &c).unwrap();
    s.game.board.get_mut(target).unwrap().terrain = Terrain::Mountain;
    let before = serde_json::to_vec(&s.game).unwrap();
    assert!(s.execute(PlayerId(0), c).is_err());
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
}

#[test]
fn dense_import_preserves_wrapped_targets_input_order_and_custom_range() {
    let (s, a, _) = arena("immortal", 1);
    let mut sparse = visibility::observe_with_rules(&s.rules, &s.game, PlayerId(0)).unwrap();
    sparse.width = 2;
    sparse.height = 8;
    sparse.wrap_x = true;
    sparse.visible = (0..15).map(PlotId).collect();
    sparse.known_tiles = (0..16)
        .map(|i| (PlotId(i), s.game.board.get(PlotId(i)).unwrap().clone()))
        .collect();
    sparse.owned_unit_stats.get_mut(&a).unwrap().range = 2;
    let enemy = |plot| visibility::UnitView {
        owner: PlayerId(1),
        kind: "warrior".into(),
        plot: PlotId(plot),
        hp: 100,
        embarked: false,
        patrolling: false,
        grounded_at_airfield: false,
        owned: None,
    };
    sparse.units.retain(|(id, _)| *id == a);
    sparse.units.extend([
        (UnitId(8), enemy(2)),
        (UnitId(3), enemy(1)),
        (UnitId(8), enemy(2)),
    ]);
    sparse.cities = [(CityId(7), PlotId(3)), (CityId(2), PlotId(0))]
        .into_iter()
        .map(|(id, plot)| {
            (
                id,
                visibility::CityView {
                    owner: PlayerId(1),
                    founder: PlayerId(1),
                    name: String::new(),
                    plot,
                    population: 1,
                    hp: 100,
                    walls: 0,
                    capital: false,
                    protected_capital: false,
                    owned: None,
                },
            )
        })
        .collect();
    sparse.domains.tactics.as_mut().unwrap().fortified_sites =
        [(DistrictId(9), PlotId(0)), (DistrictId(4), PlotId(3))]
            .into_iter()
            .map(|(id, plot)| {
                (
                    id,
                    c6_sim::fortifications::FortifiedSiteView {
                        city: CityId(7),
                        owner: PlayerId(1),
                        plot,
                        inner_hp: 100,
                        capacity: 0,
                        remaining: 0,
                        completed: true,
                        owned: None,
                    },
                )
            })
            .collect();

    let mut dense = sparse.clone();
    let distant = (20..80).rev().map(UnitId).collect::<Vec<_>>();
    dense
        .units
        .extend(distant.iter().map(|&id| (id, enemy(14))));
    dense
        .units
        .extend([(UnitId(80), enemy(15)), (UnitId(81), enemy(16))]);

    let expected = observed_attacks(&s.rules, &sparse);
    assert_eq!(observed_attacks(&s.rules, &dense), expected);
    let melee = expected
        .iter()
        .filter_map(|(_, command)| match command {
            Command::Attack {
                mode: AttackMode::Melee,
                target,
                ..
            } => Some(*target),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        melee,
        [
            AttackTarget::Unit(UnitId(8)),
            AttackTarget::Unit(UnitId(3)),
            AttackTarget::Unit(UnitId(8)),
            AttackTarget::City(CityId(7)),
            AttackTarget::City(CityId(2)),
            AttackTarget::District(DistrictId(4)),
            AttackTarget::District(DistrictId(9)),
        ]
    );

    let mut unclear = dense.clone();
    unclear.visible.remove(&PlotId(2));
    unclear.visible.remove(&PlotId(3));
    unclear.units.push((UnitId(82), enemy(4)));
    assert!(
        observed_attacks(&s.rules, &unclear)
            .iter()
            .any(|(availability, offered)| {
                matches!(availability, Availability::Unconfirmed { .. })
                    && offered == &command(a, UnitId(82), AttackMode::Ranged)
            })
    );

    dense.owned_unit_stats.get_mut(&a).unwrap().range = u32::MAX;
    let ranged = observed_attacks(&s.rules, &dense)
        .into_iter()
        .filter_map(|(_, command)| match command {
            Command::Attack {
                mode: AttackMode::Ranged,
                target: AttackTarget::Unit(id),
                ..
            } => Some(id),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        ranged,
        [vec![UnitId(8), UnitId(3), UnitId(8)], distant].concat()
    );
}
