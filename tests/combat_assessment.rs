//! Admission/discovery regressions for this independent approximate simulator.
use c6_sim::tactics::PromotionId;
use c6_sim::model::BuildingKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    MovementPoints as Mp,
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
fn unit(rules: &Ruleset, game: &mut Game, owner: u32, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner: PlayerId(owner),
        kind,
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

fn arena(kind: UnitKind, distance: u32) -> (Simulator, UnitId, UnitId) {
    let (rules, mut game) = fixture();
    for (_, p) in game.players.iter_mut() {
        p.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        p.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    let from = PlotId(0);
    let to = game
        .board
        .ids()
        .find(|&p| game.board.distance(from, p) == Some(distance))
        .unwrap();
    let a = unit(&rules, &mut game, 0, kind, from);
    let b = unit(&rules, &mut game, 1, UnitKind::Warrior, to);
    // Siege starts at its full budget, including the serialized activation baseline.
    let movement = game.units.get(a).unwrap().movement;
    game.units.get_mut(a).unwrap().movement_start = Some(movement);
    visibility::refresh_visibility(&rules, &mut game);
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
    let view = s.player_view().unwrap();
    view.owned_units()
        .flat_map(|(id, _)| view.attack_options(id))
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

fn melee_plot(attacker: UnitId, plot: PlotId) -> Command {
    plot_attack(attacker, AttackMode::Melee, plot)
}

fn plot_attack(attacker: UnitId, mode: AttackMode, plot: PlotId) -> Command {
    Command::Attack {
        attacker,
        mode,
        target: AttackTarget::Plot(plot),
    }
}

fn assert_scoped_attacks_match_action_space(s: &Simulator, attacker: UnitId) {
    let view = s.player_view().unwrap();
    let borrowed = view.attack_options(attacker);
    let actions = view.action_space().unwrap();
    let materialized = actions.families.iter().filter(|family| {
        matches!(&family.choices, ActionFamily::Attack(options) if options.attacker == attacker)
    }).collect::<Vec<_>>();
    assert_eq!(
        serde_json::to_value(&borrowed).unwrap(),
        serde_json::to_value(materialized).unwrap(),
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
        (UnitKind::Warrior, 1, AttackMode::Melee),
        (UnitKind::Archer, 2, AttackMode::Ranged),
        (UnitKind::Catapult, 2, AttackMode::Bombard),
        (UnitKind::Immortal, 1, AttackMode::Melee),
        (UnitKind::Immortal, 1, AttackMode::Ranged),
    ] {
        let (mut s, a, b) = arena(kind, distance);
        visibility::refresh_visibility(&s.rules, &mut s.game);
        assert_scoped_attacks_match_action_space(&s, a);
        let expected = plot_attack(a, mode, s.game.units.get(b).unwrap().plot);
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
    for (kind, allowed) in [
        (UnitKind::Builder, true),
        (UnitKind::Missionary, false),
        (UnitKind::BatteringRam, false),
    ] {
        let (mut s, a, b) = arena(UnitKind::Warrior, 1);
        s.game.units.get_mut(b).unwrap().kind = kind.into();
        // A same-plot defender protects the support target.
        if kind == UnitKind::BatteringRam {
            let at = s.game.units.get(b).unwrap().plot;
            unit(&s.rules, &mut s.game, 1, UnitKind::Warrior, at);
        }
        visibility::refresh_visibility(&s.rules, &mut s.game);
        let c = command(a, b, AttackMode::Melee);
        assert_eq!(
            s.player_view().unwrap().allows(&c).unwrap(),
            allowed,
            "{kind}"
        );
        assert_eq!(s.validate(PlayerId(0), &c).is_ok(), allowed, "{kind}");
    }
    // Custom definitions with a military strength/mode still cannot initiate
    // ordinary combat from Support, Civilian or Religious classes.
    for class in [
        UnitClass::Support,
        UnitClass::Civilian,
        UnitClass::Religious,
    ] {
        let (mut s, a, b) = arena(UnitKind::Warrior, 1);
        Arc::make_mut(&mut s.rules)
            .units
            .get_mut(UnitKind::Warrior)
            .unwrap()
            .class = class;
        let c = command(a, b, AttackMode::Melee);
        assert!(attacks(&s).is_empty());
        assert!(s.validate(PlayerId(0), &c).is_err());
    }
}

#[test]
fn plot_attacks_reject_invalid_locations_and_allow_valid_occupied_plots() {
    let (sim, attacker, target) = arena(UnitKind::Immortal, 1);
    let actor = PlayerId(0);
    let plot = sim.game.units.get(target).unwrap().plot;
    let ranged = plot_attack(attacker, AttackMode::Ranged, plot);
    assert!(sim.player_view().unwrap().allows(&ranged).unwrap());
    assert!(sim.validate(actor, &ranged).is_ok());
    let origin = sim.game.units.get(attacker).unwrap().plot;
    for invalid in [
        melee_plot(attacker, origin),
        melee_plot(attacker, PlotId(u32::MAX)),
        plot_attack(attacker, AttackMode::Ranged, PlotId(u32::MAX)),
    ] {
        assert!(!sim.player_view().unwrap().allows(&invalid).unwrap());
        assert!(sim.validate(actor, &invalid).is_err());
    }
    for mode in [AttackMode::Melee, AttackMode::Ranged] {
        let valid = plot_attack(attacker, mode, plot);
        assert!(sim.player_view().unwrap().allows(&valid).unwrap());
        assert!(sim.validate(actor, &valid).is_ok());
        assert!(
            sim.validate(actor, &command(attacker, target, mode))
                .is_ok()
        );
    }
}

#[test]
fn hidden_changes_do_not_change_actor_attack_facts_or_consume_rng() {
    let (mut s, _, b) = arena(UnitKind::Archer, 2);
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
        .insert_id(PromotionId::Tortoise);
    s.game.units.get_mut(b).unwrap().movement = c6_sim::MovementPoints::ZERO;
    let after = attacks(&s);
    assert_eq!(before, after);
    assert_eq!(before_rng, s.game.rng);
}

#[test]
fn stale_ranged_sight_stays_unconfirmed_and_hidden_obstructions_do_not_filter_it() {
    let (mut s, a, b) = arena(UnitKind::Archer, 2);
    visibility::refresh_visibility(&s.rules, &mut s.game);
    let from = s.game.units.get(a).unwrap().plot;
    let to = s.game.units.get(b).unwrap().plot;
    s.game.players.get_mut(PlayerId(0)).unwrap().visible = [from, to].into();
    let c = plot_attack(a, AttackMode::Ranged, to);
    let before = attacks(&s);
    assert!(before.iter().any(|(availability, offered)| {
        offered == &c && matches!(availability, Availability::Unconfirmed { .. })
    }));
    assert!(s.validate(PlayerId(0), &c).is_err());
    assert_scoped_attacks_match_action_space(&s, a);
    for mid in s.game.board.neighbors(from) {
        if s.game.board.distance(mid, to) == Some(1) {
            s.game.board.get_mut(mid).unwrap().terrain = Terrain::Mountain;
        }
    }
    assert_eq!(before, attacks(&s));
    assert_scoped_attacks_match_action_space(&s, a);
}

#[test]
fn a_concealed_guard_or_its_last_sighting_cannot_filter_the_borrowed_choices() {
    let (mut concealed, attacker, support) = arena(UnitKind::Archer, 2);
    let plot = concealed.game.units.get(support).unwrap().plot;
    concealed.game.units.get_mut(support).unwrap().kind = UnitKind::BatteringRam;
    let guard = unit(
        &concealed.rules,
        &mut concealed.game,
        1,
        UnitKind::Scout,
        plot,
    );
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
        .insert_id(PromotionId::Camouflage);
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
        assert_scoped_attacks_match_action_space(world, attacker);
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
        assert!(!view.allows(&support_shot).unwrap());
    }
    let families = |s: &Simulator| {
        serde_json::to_value(s.player_view().unwrap().attack_options(attacker)).unwrap()
    };
    assert_eq!(families(&concealed), families(&departed));
    assert!(concealed.validate(PlayerId(0), &support_shot).is_err());
    assert!(departed.validate(PlayerId(0), &support_shot).is_err());
}

#[test]
fn borrowed_attacks_distinguish_a_city_and_its_fortified_district() {
    let (mut s, attacker, guard) = arena(UnitKind::Immortal, 1);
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
        kind: DistrictKind::Encampment,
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
    assert_scoped_attacks_match_action_space(&s, attacker);
    {
        let view = s.player_view().unwrap();
        assert!(
            view.attack_availability(attacker, AttackMode::Melee, AttackTarget::City(city))
                .is_some()
        );
        assert!(
            view.attack_availability(attacker, AttackMode::Ranged, AttackTarget::City(city))
                .is_some()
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
    let garrison = unit(&s.rules, &mut s.game, 1, UnitKind::Warrior, city_plot);
    visibility::refresh_visibility(&s.rules, &mut s.game);
    for (plot, defender) in [(city_plot, garrison), (site_plot, guard)] {
        let plot_order = melee_plot(attacker, plot);
        let forced_unit = command(attacker, defender, AttackMode::Melee);
        let view = s.player_view().unwrap();
        assert!(view.allows(&plot_order).unwrap());
        assert!(!view.allows(&forced_unit).unwrap());
        assert!(s.validate(PlayerId(0), &plot_order).is_ok());
        assert!(s.validate(PlayerId(0), &forced_unit).is_err());
    }
    let mut ranged_attack = Simulator {
        rules: s.rules.clone(),
        game: s.game.clone(),
    };
    ranged_attack
        .execute(
            PlayerId(0),
            plot_attack(attacker, AttackMode::Ranged, city_plot),
        )
        .unwrap();
    let city_after_attack = ranged_attack.game.cities.get(city).unwrap();
    assert_eq!(city_after_attack.hp, 0);
    assert_eq!(city_after_attack.owner, enemy);
    assert_eq!(ranged_attack.game.units.get(garrison).unwrap().hp, 100);

    let site_order = plot_attack(attacker, AttackMode::Ranged, site_plot);
    let guard_shot = command(attacker, guard, AttackMode::Ranged);
    let mut hit = Simulator {
        rules: s.rules.clone(),
        game: s.game.clone(),
    };
    c6_sim::fortifications::set_inner(
        &mut hit.game,
        c6_sim::fortifications::FortifiedSiteId::District(site),
        1,
    );
    let open = hit
        .game
        .board
        .neighbors(site_plot)
        .into_iter()
        .filter(|&plot| plot != from && plot != city_plot)
        .collect::<Vec<_>>();
    let second_archer = unit(&hit.rules, &mut hit.game, 0, UnitKind::Archer, open[0]);
    let warrior = unit(&hit.rules, &mut hit.game, 0, UnitKind::Warrior, open[1]);
    visibility::refresh_visibility(&hit.rules, &mut hit.game);
    for archer in [attacker, second_archer] {
        let shot = plot_attack(archer, AttackMode::Ranged, site_plot);
        let redirected = command(archer, guard, AttackMode::Ranged);
        assert!(hit.player_view().unwrap().allows(&shot).unwrap());
        assert!(!hit.player_view().unwrap().allows(&redirected).unwrap());
        assert!(hit.validate(PlayerId(0), &redirected).is_err());
        hit.execute(PlayerId(0), shot).unwrap();
        let district = hit.game.districts.get(site).unwrap();
        assert_eq!(district.fortification.as_ref().unwrap().inner_hp, 0);
        assert!(!district.pillaged);
        assert_eq!(hit.game.units.get(guard).unwrap().hp, 100);
    }
    let assault = melee_plot(warrior, site_plot);
    assert!(hit.player_view().unwrap().allows(&assault).unwrap());
    hit.execute(PlayerId(0), assault).unwrap();
    assert!(hit.game.districts.get(site).unwrap().pillaged);
    assert!(!hit.game.units.contains(guard));

    let district = s.game.districts.get_mut(site).unwrap();
    district.pillaged = true;
    district.fortification.as_mut().unwrap().inner_hp = 1;
    visibility::refresh_visibility(&s.rules, &mut s.game);
    assert_scoped_attacks_match_action_space(&s, attacker);
    let view = s.player_view().unwrap();
    assert!(
        view.attack_availability(attacker, AttackMode::Melee, AttackTarget::District(site))
            .is_none()
    );
    assert!(
        view.allows(&command(attacker, guard, AttackMode::Ranged))
            .unwrap()
    );
    assert!(s.validate(PlayerId(0), &guard_shot).is_ok());

    let district = s.game.districts.get_mut(site).unwrap();
    district.pillaged = false;
    district.construction = c6_sim::production::ConstructionStatus::Placed;
    s.game.units.remove(guard).unwrap();
    s.game
        .players
        .get_mut(enemy)
        .unwrap()
        .units
        .retain(|&id| id != guard);
    visibility::refresh_visibility(&s.rules, &mut s.game);
    assert!(!s.player_view().unwrap().allows(&site_order).unwrap());
    assert!(s.validate(PlayerId(0), &site_order).is_err());
}

#[test]
fn walls_and_urban_defenses_elevate_ranged_units_at_the_city_center() {
    let (mut base, a, b) = arena(UnitKind::Archer, 2);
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
        kind: DistrictKind::CityCenter,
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

    let shot = plot_attack(a, AttackMode::Ranged, to);
    assert!(!attacks(&base).iter().any(|(_, offered)| offered == &shot));
    assert_scoped_attacks_match_action_space(&base, a);
    assert!(
        base.validate(owner, &shot)
            .unwrap_err()
            .to_string()
            .contains("obscured")
    );

    for (wall, steel, depleted) in [
        (Some(BuildingKind::AncientWalls), false, false),
        (Some(BuildingKind::MedievalWalls), false, false),
        (Some(BuildingKind::RenaissanceWalls), false, true),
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
                .insert(TechnologyId::Steel);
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
            let view = sim.player_view().unwrap();
            assert!(
                view.defensive_strike_options(c6_sim::fortifications::FortifiedSiteId::City(city))
                    .is_empty()
            );
            assert!(!view.allows(&city_shot).unwrap());
        }
        assert!(attacks(&sim).iter().any(|(availability, offered)| {
            offered == &shot && !matches!(availability, Availability::Unconfirmed { .. })
        }));
        assert_scoped_attacks_match_action_space(&sim, a);
        sim.execute(owner, shot.clone()).unwrap();
    }
}

#[test]
fn wolfpack_retains_its_second_attack_without_granting_silent_running_movement() {
    let owner = PlayerId(0);
    for silent_running in [false, true] {
        let (mut sim, a, b) = arena(UnitKind::Privateer, 1);
        let target = sim.game.units.get_mut(b).unwrap();
        target.kind = UnitKind::Destroyer;
        for tile in &mut sim.game.board.plots {
            tile.terrain = Terrain::Coast;
        }
        for (_, player) in sim.game.players.iter_mut() {
            for tile in player.known_plots.values_mut() {
                tile.terrain = Terrain::Coast;
            }
        }
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let unit = sim.game.units.get_mut(a).unwrap();
        let full = unit.movement;
        unit.promotions.insert_id(PromotionId::Wolfpack);
        if silent_running {
            unit.promotions.insert_id(PromotionId::SilentRunning);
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
        spent_at_start.game.units.get_mut(a).unwrap().movement = Mp::ZERO;
        assert!(spent_at_start.player_view().unwrap().allows(&shot).unwrap());
        spent_at_start.execute(owner, shot.clone()).unwrap();
        spent_at_start.execute(owner, shot.clone()).unwrap();

        sim.execute(owner, shot.clone()).unwrap();
        let unit = sim.game.units.get(a).unwrap();
        assert_eq!(unit.attacks_remaining, 1);
        assert_eq!(unit.movement, full);
        assert_eq!(sim.validate(owner, &movement).is_ok(), silent_running);
        let view = sim.player_view().unwrap();
        assert!(view.allows(&shot).unwrap());
        assert_scoped_attacks_match_action_space(&sim, a);
        assert_eq!(
            view.move_unit_destinations(a).contains(&destination),
            silent_running
        );
        if silent_running {
            let mut skipped = Simulator {
                rules: sim.rules.clone(),
                game: sim.game.clone(),
            };
            skipped
                .execute(owner, Command::SkipUnit { unit: a })
                .unwrap();
            assert!(skipped.player_view().unwrap().allows(&shot).unwrap());
            skipped.execute(owner, shot.clone()).unwrap();
            let attacker = skipped.game.units.get(a).unwrap();
            assert!(attacker.needs_orders());
            assert_eq!(attacker.attacks_remaining, 0);
        }

        // Readiness alone produces no attack choice when there is no target.
        let mut no_target = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        no_target.game.units.remove(b);
        no_target
            .game
            .players
            .get_mut(PlayerId(1))
            .unwrap()
            .units
            .retain(|id| *id != b);
        visibility::refresh_visibility(&no_target.rules, &mut no_target.game);
        assert!(attacks(&no_target).is_empty());

        // The remaining attack and raw movement survive a saved activation.
        let saved = serde_json::to_vec(&sim.game).unwrap();
        sim.game = serde_json::from_slice(&saved).unwrap();
        sim.execute(owner, shot.clone()).unwrap();
        let attacker = sim.game.units.get(a).unwrap();
        assert_eq!(attacker.attacks_remaining, 0);
        assert_eq!(
            attacker.movement,
            if silent_running { full } else { Mp::ZERO }
        );
        assert!(!attacks(&sim).iter().any(|(_, offered)| offered == &shot));
        assert!(sim.validate(owner, &shot).is_err());
    }
}

#[test]
fn stock_attack_mode_uses_its_own_movement_requirement() {
    let (mut sim, attacker, target) = arena(UnitKind::Immortal, 1);
    sim.game.units.get_mut(attacker).unwrap().movement = Mp::ZERO;
    let melee = command(attacker, target, AttackMode::Melee);
    let ranged = command(attacker, target, AttackMode::Ranged);
    let before = sim.snapshot_json().unwrap();
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&melee).unwrap());
    assert!(view.allows(&ranged).unwrap());
    assert_scoped_attacks_match_action_space(&sim, attacker);
    assert!(sim.execute(PlayerId(0), melee).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.execute(PlayerId(0), ranged.clone()).unwrap();
    assert!(!sim.player_view().unwrap().allows(&ranged).unwrap());
    assert!(sim.validate(PlayerId(0), &ranged).is_err());
}

#[test]
fn expert_marksman_retains_both_attacks_after_spending_movement() {
    let (mut sim, attacker, target) = arena(UnitKind::Archer, 1);
    let owner = PlayerId(0);
    let unit_state = sim.game.units.get_mut(attacker).unwrap();
    unit_state.promotions.insert_id(PromotionId::ExpertMarksman);
    unit_state.attacks_remaining = 2;
    unit_state.movement = Mp::from_quarters(3);
    let plot = unit_state.plot;
    let escort = unit(&sim.rules, &mut sim.game, 0, UnitKind::Builder, plot);
    sim.execute(
        owner,
        Command::System(c6_sim::systems::SystemCommand::Tactics(
            tactics::Command::LinkEscort {
                military: attacker,
                civilian: escort,
            },
        )),
    )
    .unwrap();
    let attack = command(attacker, target, AttackMode::Ranged);
    let rng = sim.game.rng.clone();

    assert!(sim.player_view().unwrap().allows(&attack).unwrap());
    assert!(sim.validate(owner, &attack).is_ok());
    assert_eq!(sim.game.rng, rng);
    sim.execute(owner, attack.clone()).unwrap();
    let unit = sim.game.units.get(attacker).unwrap();
    assert_eq!(unit.movement, Mp::from_quarters(3));
    assert_eq!(unit.attacks_remaining, 1);
    assert_eq!(
        sim.game.units.get(escort).unwrap().movement,
        Mp::from_whole(2)
    );
    assert!(
        sim.player_view()
            .unwrap()
            .move_unit_destinations(attacker)
            .is_empty()
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    sim.execute(owner, attack.clone()).unwrap();
    restored.execute(owner, attack).unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    let unit = sim.game.units.get(attacker).unwrap();
    assert_eq!(unit.movement, Mp::ZERO);
    assert_eq!(unit.attacks_remaining, 0);
    assert_eq!(sim.game.units.get(escort).unwrap().movement, Mp::ZERO);
}

#[test]
fn civilian_capture_respects_movement_permission_after_an_extra_attack() {
    let owner = PlayerId(0);
    let (mut sim, attacker, defender) = arena(UnitKind::Archer, 1);
    let from = sim.game.units.get(attacker).unwrap().plot;
    let defender_plot = sim.game.units.get(defender).unwrap().plot;
    let civilian_plot = sim
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|&plot| plot != defender_plot)
        .unwrap();
    let civilian = unit(
        &sim.rules,
        &mut sim.game,
        1,
        UnitKind::Builder,
        civilian_plot,
    );
    let unit_state = sim.game.units.get_mut(attacker).unwrap();
    let full = unit_state.movement;
    unit_state.promotions.insert_id(PromotionId::ExpertMarksman);
    unit_state.attacks_remaining = 2;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let capture = Command::System(c6_sim::systems::SystemCommand::Tactics(
        tactics::Command::CaptureCivilian {
            unit: attacker,
            target: civilian,
        },
    ));
    assert!(sim.player_view().unwrap().allows(&capture).unwrap());
    assert!(sim.validate(owner, &capture).is_ok());

    sim.execute(owner, command(attacker, defender, AttackMode::Ranged))
        .unwrap();
    let unit_state = sim.game.units.get(attacker).unwrap();
    assert_eq!(
        (unit_state.movement, unit_state.attacks_remaining),
        (full, 1)
    );
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&capture).unwrap());
    assert!(view.civilian_capture_options(attacker).is_empty());
    assert!(sim.validate(owner, &capture).is_err());
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(owner, capture).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn attack_allowance_combines_expert_marksman_and_elite_guard() {
    let (mut sim, attacker, _) = arena(UnitKind::Archer, 1);
    sim.game
        .units
        .get_mut(attacker)
        .unwrap()
        .promotions
        .extend([PromotionId::ExpertMarksman, PromotionId::EliteGuard]);
    assert_eq!(tactics::attacks_per_turn(&sim.game, attacker), 3);
}

#[test]
fn stock_melee_charges_terrain_cost_whether_or_not_the_attacker_advances() {
    let owner = PlayerId(0);
    for defeated in [false, true] {
        let (mut sim, attacker, target) = arena(UnitKind::Horseman, 1);
        let from = sim.game.units.get(attacker).unwrap().plot;
        let to = sim.game.units.get(target).unwrap().plot;
        sim.game.board.clear_rivers();
        sim.game.board.get_mut(to).unwrap().hills = true;
        let unit_state = sim.game.units.get_mut(attacker).unwrap();
        let full = unit_state.movement;
        unit_state.promotions.insert_id(PromotionId::Breakthrough);
        unit_state.attacks_remaining = 2;
        if defeated {
            sim.game.units.get_mut(target).unwrap().hp = 1;
        }
        let escort = unit(&sim.rules, &mut sim.game, 0, UnitKind::Builder, from);
        sim.game.units.get_mut(escort).unwrap().movement = full;
        sim.execute(
            owner,
            Command::System(c6_sim::systems::SystemCommand::Tactics(
                tactics::Command::LinkEscort {
                    military: attacker,
                    civilian: escort,
                },
            )),
        )
        .unwrap();
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let attack = command(attacker, target, AttackMode::Melee);
        assert!(sim.player_view().unwrap().allows(&attack).unwrap());
        sim.execute(owner, attack).unwrap();
        let expected_plot = if defeated { to } else { from };
        let after_price = full.spend(Mp::from_whole(2));
        let unit = sim.game.units.get(attacker).unwrap();
        assert_eq!(
            (unit.plot, unit.movement, unit.attacks_remaining),
            (expected_plot, after_price, 1)
        );
        let peer = sim.game.units.get(escort).unwrap();
        assert_eq!(
            (peer.plot, peer.movement),
            (expected_plot, if defeated { after_price } else { full })
        );
    }
}

#[test]
fn stock_melee_charges_escorts_when_a_fortified_site_holds() {
    let owner = PlayerId(0);
    let enemy = PlayerId(1);
    for district in [false, true] {
        let (mut sim, attacker, defender) = arena(UnitKind::Horseman, 1);
        let from = sim.game.units.get(attacker).unwrap().plot;
        let to = sim.game.units.get(defender).unwrap().plot;
        let city_plot = if district {
            sim.game
                .board
                .neighbors(to)
                .into_iter()
                .find(|&p| p != from)
                .unwrap()
        } else {
            to
        };
        let city = sim.game.cities.insert(City {
            owner: enemy,
            founder: enemy,
            plot: city_plot,
            population: 4,
            hp: 200,
            territory: [city_plot, to].into(),
            ..Default::default()
        });
        sim.game.players.get_mut(enemy).unwrap().cities.push(city);
        let tile = sim.game.board.get_mut(city_plot).unwrap();
        tile.owner = Some(enemy);
        tile.city = Some(city);
        let target = if district {
            let id = sim.game.districts.insert(District {
                city,
                plot: to,
                kind: DistrictKind::Encampment,
                construction: c6_sim::production::ConstructionStatus::Complete,
                fortification: Some(Default::default()),
                ..Default::default()
            });
            sim.game.cities.get_mut(city).unwrap().districts.push(id);
            let tile = sim.game.board.get_mut(to).unwrap();
            tile.owner = Some(enemy);
            tile.district = Some(id);
            AttackTarget::District(id)
        } else {
            AttackTarget::City(city)
        };
        sim.game.board.clear_rivers();
        let unit_state = sim.game.units.get_mut(attacker).unwrap();
        let full = unit_state.movement;
        unit_state.promotions.insert_id(PromotionId::Breakthrough);
        unit_state.attacks_remaining = 2;
        let escort = unit(&sim.rules, &mut sim.game, 0, UnitKind::Builder, from);
        sim.game.units.get_mut(escort).unwrap().movement = full;
        sim.execute(
            owner,
            Command::System(c6_sim::systems::SystemCommand::Tactics(
                tactics::Command::LinkEscort {
                    military: attacker,
                    civilian: escort,
                },
            )),
        )
        .unwrap();
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let attack = Command::Attack {
            attacker,
            mode: AttackMode::Melee,
            target,
        };
        assert!(sim.player_view().unwrap().allows(&attack).unwrap());
        sim.execute(owner, attack).unwrap();
        for id in [attacker, escort] {
            let unit = sim.game.units.get(id).unwrap();
            assert_eq!((unit.plot, unit.movement), (from, full.spend(Mp::ONE)));
        }
    }
}

fn bridge_assault_arena(
    kind: UnitKind,
    approach: usize,
) -> (Simulator, UnitId, UnitId, PlotId, PlotId) {
    let (mut s, a, b) = arena(kind, 1);
    let center = PlotId(s.game.board.width * 3 + 3);
    let hex = s.game.board.hex(center).unwrap();
    let from = s.game.board.id_at(hex.neighbor(approach)).unwrap();
    for direction in [2, 5] {
        let water = s.game.board.id_at(hex.neighbor(direction)).unwrap();
        s.game.board.get_mut(water).unwrap().terrain = Terrain::Coast;
    }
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
    let kind = WonderKind::GoldenGateBridge;
    s.game.world.wonders.insert(kind, city);
    s.game.world.wonder_sites.insert(
        center,
        WonderSite {
            city,
            kind,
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
    visibility::refresh_visibility(&s.rules, &mut s.game);
    (s, a, b, from, center)
}

#[test]
fn robot_bridge_assault_uses_any_passable_land_bank() {
    let (mut s, a, b, from, center) = bridge_assault_arena(UnitKind::GiantDeathRobot, 1);
    assert!(c6_sim::bridges::deck(&s.rules, &s.game, center));
    assert!(c6_sim::bridges::land_edge(&s.rules, &s.game, from, center));
    let c = command(a, b, AttackMode::Melee);
    let plot_attack = melee_plot(a, center);
    assert!(
        !attacks(&s)
            .iter()
            .any(|(_, offered)| offered == &plot_attack)
    );
    assert!(s.validate(PlayerId(0), &c).is_err());
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert(TechnologyId::Shipbuilding);

    assert!(attacks(&s).iter().any(|(availability, offered)| {
        offered == &plot_attack && !matches!(availability, Availability::Unconfirmed { .. })
    }));
    s.validate(PlayerId(0), &c).unwrap();
    s.execute(PlayerId(0), c).unwrap();
}

#[test]
fn exhausted_friendly_and_distant_targets_are_rejected_without_state_changes() {
    for case in ["exhausted", "friendly", "distant", "zero_strength"] {
        let (mut s, a, b) = arena(UnitKind::Archer, 2);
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
                    .get_mut(UnitKind::Archer)
                    .unwrap()
                    .ranged = 0
            }
            _ => unreachable!(),
        }
        visibility::refresh_visibility(&s.rules, &mut s.game);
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
fn missing_melee_terrain_keeps_entry_conditional() {
    let (mut s, a, b) = arena(UnitKind::Warrior, 1);
    let actor = PlayerId(0);
    let target = s.game.units.get(b).unwrap().plot;
    let c = command(a, b, AttackMode::Melee);
    let offered = |s: &Simulator| {
        s.player_view()
            .unwrap()
            .attack_availability(a, AttackMode::Melee, AttackTarget::Unit(b))
    };
    let mut tile = s
        .game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .remove(&target)
        .unwrap();
    assert!(matches!(
        offered(&s),
        Some(Availability::Conditional { .. })
    ));
    s.validate(actor, &c).unwrap();
    s.game.board.get_mut(target).unwrap().terrain = Terrain::Mountain;
    assert!(matches!(
        offered(&s),
        Some(Availability::Conditional { .. })
    ));
    let before = serde_json::to_vec(&s.game).unwrap();
    assert!(s.execute(actor, c).is_err());
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
    tile.terrain = Terrain::Mountain;
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(target, tile);
    assert_eq!(offered(&s), None);
}

#[test]
fn dense_wrapped_battlefield_preserves_local_targets_and_custom_range() {
    let (mut s, a, wrapped) = arena(UnitKind::Immortal, 1);
    s.game.board = c6_sim::hex::Board::new(16, 12, true, Plot::default());
    s.game.units.get_mut(wrapped).unwrap().plot = PlotId(15);
    let adjacent = unit(&s.rules, &mut s.game, 1, UnitKind::Warrior, PlotId(1));
    Arc::make_mut(&mut s.rules)
        .units
        .get_mut(UnitKind::Scout)
        .unwrap()
        .sight = 4;
    let observers = [PlotId(132), PlotId(140)];
    for plot in observers {
        unit(&s.rules, &mut s.game, 0, UnitKind::Scout, plot);
    }
    visibility::refresh_visibility(&s.rules, &mut s.game);
    let view = s.player_view().unwrap();
    let expected = serde_json::to_value(view.attack_options(a)).unwrap();
    assert!(
        view.attack_availability(a, AttackMode::Melee, AttackTarget::Unit(wrapped))
            .is_some()
    );
    assert!(
        view.attack_availability(a, AttackMode::Ranged, AttackTarget::Unit(adjacent))
            .is_some()
    );

    let distant_plots = (0..s.game.board.plots.len() as u32)
        .rev()
        .map(PlotId)
        .filter(|&plot| {
            !observers.contains(&plot)
                && view.is_visible(plot)
                && s.game.board.distance(PlotId(0), plot).unwrap() > 4
        })
        .take(60)
        .collect::<Vec<_>>();
    assert_eq!(distant_plots.len(), 60);
    let unseen_plot = s
        .game
        .board
        .ids()
        .find(|&plot| !view.is_visible(plot))
        .unwrap();
    let distant = distant_plots
        .into_iter()
        .map(|plot| unit(&s.rules, &mut s.game, 1, UnitKind::Warrior, plot))
        .collect::<Vec<_>>();
    let unseen = unit(&s.rules, &mut s.game, 1, UnitKind::Warrior, unseen_plot);
    visibility::refresh_visibility(&s.rules, &mut s.game);
    assert_eq!(
        serde_json::to_value(s.player_view().unwrap().attack_options(a)).unwrap(),
        expected
    );

    // An extended range includes all currently known distant plots in plot order.
    Arc::make_mut(&mut s.rules)
        .units
        .get_mut(UnitKind::Immortal)
        .unwrap()
        .range = u32::MAX;
    let view = s.player_view().unwrap();
    assert!(!view.is_visible(unseen_plot));
    assert!(
        view.attack_availability(a, AttackMode::Ranged, AttackTarget::Unit(unseen))
            .is_none()
    );
    let mut distant_plots = distant
        .into_iter()
        .map(|id| s.game.units.get(id).unwrap().plot)
        .collect::<Vec<_>>();
    distant_plots.sort_unstable();
    let mut offered = Vec::new();
    for family in view.attack_options(a) {
        let ActionFamily::Attack(options) = family.choices else {
            panic!("attack query returned another action family");
        };
        if options.mode != AttackMode::Ranged {
            continue;
        }
        let ids = options
            .targets
            .into_iter()
            .filter_map(|target| match target {
                AttackTarget::Plot(plot) if distant_plots.contains(&plot) => Some(plot),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
        offered.extend(ids);
    }
    offered.sort_unstable();
    assert_eq!(offered, distant_plots);
}
