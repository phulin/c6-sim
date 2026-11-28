use c6_sim::tactics::PromotionId;
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    action_space::Availability,
    content::stock_ruleset,
    engine::{Command as EngineCommand, Error, Simulator},
    ids::*,
    model::*,
    query::unit_stats,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{self, AttackMethod, CombatContext, Command, PillageTarget},
    visibility::refresh_visibility,
};
use std::sync::Arc;
fn fixture() -> (Ruleset, Game) {
    let r = stock_ruleset();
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
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|i| PlotId(i as u32)));
    }
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for t in &mut g.board.plots {
        t.terrain = Terrain::Grassland;
        t.feature = None;
        t.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        t.hills = false;
        t.owner = None;
        t.improvement = None;
    }
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (r, g)
}
fn unit(g: &mut Game, owner: u32, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        experience: 999,
        charges: 2,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn execute(s: &mut Simulator, c: Command) {
    s.execute(
        PlayerId(0),
        EngineCommand::System(SystemCommand::Tactics(c)),
    )
    .unwrap();
}
#[test]
fn engine_promotion_prerequisites_and_explicit_selection() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, UnitKind::Warrior, PlotId(0));
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = s.game.rng.clone();
    assert!(
        s.execute(PlayerId(0), EngineCommand::PromoteUnit { unit: id })
            .is_err()
    );
    assert!(
        s.execute(
            PlayerId(0),
            EngineCommand::System(SystemCommand::Tactics(Command::Promote {
                unit: id,
                promotion: PromotionId::EliteGuard
            }))
        )
        .is_err()
    );
    for promotion in [
        PromotionId::Battlecry,
        PromotionId::Commando,
        PromotionId::Zweihander,
        PromotionId::EliteGuard,
    ] {
        s.game.units.get_mut(id).unwrap().movement = c6_sim::MovementPoints::from_whole(4);
        execute(
            &mut s,
            Command::Promote {
                unit: id,
                promotion,
            },
        );
    }
    assert_eq!(tactics::attacks_per_turn(&s.game, id), 2);
    assert!(tactics::moves_after_attacking(&s.game, id));
    assert_eq!(before, s.game.rng);
}
#[test]
fn conditional_promotions_do_not_leak_to_other_targets() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, UnitKind::Archer, PlotId(0));
    let to = g.board.neighbors(PlotId(0))[0];
    let enemy = unit(&mut g, 1, UnitKind::Warrior, to);
    g.units.get_mut(id).unwrap().promotions.extend([
        PromotionId::Volley,
        PromotionId::ArrowStorm,
        PromotionId::Incendiaries,
    ]);
    let ctx = CombatContext {
        opponent: Some(c6_sim::engine::AttackTarget::Unit(enemy)),
        attacking: true,
        method: AttackMethod::Ranged,
        from: PlotId(0),
        to,
    };
    assert_eq!(tactics::combat_modifier(&r, &g, id, &ctx), 12);
    g.units.get_mut(enemy).unwrap().kind = UnitKind::Galley;
    assert_eq!(tactics::combat_modifier(&r, &g, id, &ctx), 7);
    let city = CombatContext {
        opponent: Some(c6_sim::engine::AttackTarget::City(CityId(999))),
        ..ctx
    };
    assert_eq!(tactics::combat_modifier(&r, &g, id, &city), 7);
    let defensive = CombatContext {
        opponent: None,
        attacking: false,
        ..ctx
    };
    assert_eq!(tactics::combat_modifier(&r, &g, id, &defensive), 0);
}

#[test]
fn coastal_raids_preserve_ship_position_and_reject_guarded_targets() {
    let (r, mut g) = fixture();
    let plot = PlotId(0);
    g.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    let to = g.board.neighbors(plot)[0];
    g.board.get_mut(to).unwrap().owner = Some(PlayerId(1));
    g.board.get_mut(to).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
        pillaged: false,
    });
    let id = unit(&mut g, 0, UnitKind::Privateer, plot);
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = s.game.rng.clone();
    let raid = Command::CoastalRaid {
        unit: id,
        plot: to,
        target: PillageTarget::Improvement,
    };
    let command = EngineCommand::System(SystemCommand::Tactics(raid.clone()));
    let report = s.execute(PlayerId(0), command.clone()).unwrap();
    assert!(report.movement.is_none());
    assert_eq!(
        report.events.first().map(String::as_str),
        Some("tactical action completed")
    );
    assert_eq!(s.game.units.get(id).unwrap().plot, plot);
    assert!(s.game.units.get(id).unwrap().movement.is_empty());
    assert_eq!(s.game.units.get(id).unwrap().attacks_remaining, 1);
    assert!(
        s.game
            .board
            .get(to)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(s.game.rng, before);
    s.game.units.get_mut(id).unwrap().movement = c6_sim::MovementPoints::from_whole(4);
    s.game
        .board
        .get_mut(to)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = false;
    unit(&mut s.game, 1, UnitKind::Warrior, to);
    let state = s.snapshot_json().unwrap();
    let error = "tactical prerequisites unmet";
    assert_eq!(
        tactics::validate(&s.rules, &s.game, PlayerId(0), &raid).unwrap_err(),
        error
    );
    assert_eq!(
        s.validate(PlayerId(0), &command).unwrap_err(),
        Error::Invalid(error.into())
    );
    assert_eq!(
        s.execute(PlayerId(0), command).unwrap_err(),
        Error::Invalid(error.into())
    );
    assert_eq!(s.snapshot_json().unwrap(), state);
}

#[test]
fn coastal_village_reward_is_drawn_during_application() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let sea = PlotId(0);
    game.board.get_mut(sea).unwrap().terrain = Terrain::Coast;
    let village = game.board.neighbors(sea)[0];
    game.systems.npc.villages.insert(village);
    let ship = unit(&mut game, actor.0, UnitKind::Privateer, sea);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let command = EngineCommand::System(SystemCommand::Tactics(Command::CoastalRaid {
        unit: ship,
        plot: village,
        target: PillageTarget::TribalVillage,
    }));
    let before = sim.snapshot_json().unwrap();
    let rng = sim.game.rng.clone();
    sim.validate(actor, &command).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), before);

    let report = sim.execute(actor, command).unwrap();
    assert!(report.movement.is_none());
    assert!(report.events[0].starts_with("Tribal village reward: "));
    assert_eq!(report.events[1], "tactical action completed");
    assert!(!sim.game.systems.npc.villages.contains(&village));
    assert_eq!(sim.game.units.get(ship).unwrap().plot, sea);
    assert!(sim.game.units.get(ship).unwrap().movement.is_empty());
    assert_ne!(sim.game.rng.gameplay, rng.gameplay);
    assert_eq!(sim.game.rng.map, rng.map);
    assert_eq!(sim.game.rng.policy, rng.policy);
}

#[test]
fn district_pillage_and_coastal_raid_require_disclosed_hostile_ownership() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let sea = PlotId(0);
    game.board.get_mut(sea).unwrap().terrain = Terrain::Coast;
    let raider = unit(&mut game, actor.0, UnitKind::Privateer, sea);
    let neighbors = game.board.neighbors(sea);
    let (own, empty, developed) = (neighbors[0], neighbors[1], neighbors[2]);
    let own_pillager = unit(&mut game, actor.0, UnitKind::Warrior, own);
    let district_pillager = unit(&mut game, actor.0, UnitKind::Warrior, empty);
    let building_pillager = unit(&mut game, actor.0, UnitKind::Warrior, developed);
    let mut add_city = |owner: PlayerId| {
        let city = game.cities.insert(City {
            owner,
            plot: PlotId(game.board.width * 10 + owner.0),
            ..Default::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(city);
        city
    };
    let own_city = add_city(actor);
    let rival_city = add_city(rival);
    for (plot, city, owner, buildings) in [
        (own, own_city, actor, &[][..]),
        (empty, rival_city, rival, &[][..]),
        (developed, rival_city, rival, &[BuildingKind::Library][..]),
    ] {
        let id = game.districts.insert(District {
            plot,
            city,
            kind: DistrictKind::Campus,
            buildings: buildings.iter().copied().collect(),
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(id);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.district = Some(id);
    }
    game.diplomacy.relation_mut(actor, rival).at_war = false;
    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let raid = |plot, target| {
        EngineCommand::System(SystemCommand::Tactics(Command::CoastalRaid {
            unit: raider,
            plot,
            target,
        }))
    };
    let pillage = |unit, target| {
        EngineCommand::System(SystemCommand::Tactics(Command::Pillage { unit, target }))
    };
    let own_district = [
        raid(own, PillageTarget::District),
        pillage(own_pillager, PillageTarget::District),
    ];
    let rival_targets = [
        raid(empty, PillageTarget::District),
        pillage(district_pillager, PillageTarget::District),
        raid(developed, PillageTarget::Building(BuildingKind::Library)),
        pillage(
            building_pillager,
            PillageTarget::Building(BuildingKind::Library),
        ),
    ];

    let availability = |sim: &Simulator, command: &EngineCommand| {
        let unit = match command {
            EngineCommand::System(SystemCommand::Tactics(
                Command::CoastalRaid { unit, .. } | Command::Pillage { unit, .. },
            )) => *unit,
            _ => unreachable!(),
        };
        sim.player_view()
            .unwrap()
            .tactical_options(unit)
            .into_iter()
            .find(|family| family.choices.contains(command))
            .map(|family| family.availability)
    };
    for command in own_district.iter().chain(&rival_targets) {
        assert_eq!(availability(&sim, command), None);
        assert!(sim.validate(actor, command).is_err());
    }

    sim.game.diplomacy.relation_mut(actor, rival).at_war = true;
    for command in &own_district {
        assert_eq!(availability(&sim, command), None);
        assert!(sim.validate(actor, command).is_err());
    }
    let mut coastal = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    let warriors = [own_pillager, district_pillager, building_pillager];
    for id in warriors {
        coastal.game.units.remove(id);
    }
    coastal
        .game
        .players
        .get_mut(actor)
        .unwrap()
        .units
        .retain(|id| !warriors.contains(id));
    refresh_visibility(&coastal.rules, &mut coastal.game);
    let is_raid = |command: &EngineCommand| {
        matches!(
            command,
            EngineCommand::System(SystemCommand::Tactics(Command::CoastalRaid { .. }))
        )
    };
    for command in &rival_targets {
        let fixture = if is_raid(command) {
            assert_eq!(availability(&sim, command), None);
            assert!(sim.validate(actor, command).is_err());
            &coastal
        } else {
            &sim
        };
        assert_eq!(availability(fixture, command), Some(Availability::Known));
        fixture.validate(actor, command).unwrap();
    }

    // Inventory disclosure can coexist with stale tile ownership in the view.
    for (fixture, raiding) in [(&mut sim, false), (&mut coastal, true)] {
        let remembered = &mut fixture.game.players.get_mut(actor).unwrap().known_plots;
        remembered.get_mut(&empty).unwrap().owner = Some(actor);
        remembered.get_mut(&developed).unwrap().owner = None;
        let view = fixture.player_view().unwrap();
        assert!(view.is_visible(empty));
        assert!(view.is_visible(developed));
        assert_eq!(view.known_plot(empty).unwrap().owner, Some(actor));
        assert_eq!(view.known_plot(developed).unwrap().owner, None);
        for command in rival_targets
            .iter()
            .filter(|command| is_raid(command) == raiding)
        {
            assert_eq!(availability(fixture, command), None);
            fixture.validate(actor, command).unwrap();
        }
    }
}
#[test]
fn combat_damage_uses_the_fixed_point_exponent_and_rounds_to_nearest() {
    for (difference, base, damage) in [(0, 24, 24), (-2, 33, 31), (3, 28, 31), (-4, 31, 27)] {
        assert_eq!(tactics::combat_damage(difference, base), damage);
    }
}

#[test]
fn routed_civilian_capture_uses_the_last_transit_waypoint_as_the_shore() {
    use c6_sim::MovementPoints;

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let [from, shore, to] = [PlotId(0), PlotId(1), PlotId(2)];
    game.board.clear_rivers();
    game.systems.geography.river_names.clear();
    for plot in game.board.neighbors(from) {
        if plot != shore {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
        }
    }
    for plot in [from, to] {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    // The coastal City Center lets the Warrior afford both shore transitions.
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: shore,
        hp: 200,
        population: 1,
        loyalty: 100,
        territory: [shore].into(),
        production: Some(Production::Unit(UnitKind::Scout.into())),
        ..Default::default()
    });
    let center = game.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot: shore,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    game.players.get_mut(actor).unwrap().cities.push(city);
    let tile = game.board.get_mut(shore).unwrap();
    tile.city = Some(city);
    tile.district = Some(center);
    tile.owner = Some(actor);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Shipbuilding);
    let mover = unit(&mut game, actor.0, UnitKind::Warrior, from);
    game.units.get_mut(mover).unwrap().embarked = true;
    let allowance = unit_stats(&rules, &game, mover).unwrap().movement;
    let warrior = game.units.get_mut(mover).unwrap();
    warrior.movement = allowance;
    warrior.movement_start = Some(allowance);
    unit(&mut game, actor.0, UnitKind::Warrior, shore);
    let target = unit(&mut game, 1, UnitKind::Builder, to);
    game.units.get_mut(target).unwrap().embarked = true;
    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(mover, to),
        Some(vec![shore, to])
    );
    sim.execute(
        actor,
        EngineCommand::MoveTo {
            unit: mover,
            destination: to,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(mover).unwrap().plot, to);
    assert!(sim.game.units.get(mover).unwrap().embarked);
    assert_eq!(
        sim.game.units.get(mover).unwrap().movement,
        MovementPoints::ZERO
    );
    assert!(!sim.game.units.contains(target));
    assert!(sim.game.units.iter().any(|(_, u)| u.owner == actor
        && u.kind == UnitKind::Builder
        && u.plot == to
        && u.embarked));
}

#[test]
fn galley_melee_captures_an_embarked_civilian_before_attempting_advance() {
    use c6_sim::{
        MovementPoints,
        engine::{AttackMode, AttackTarget},
    };

    for (blocker, advance, captured) in [
        (None, true, true),
        (Some((0, UnitKind::Galley)), false, true),
        (Some((1, UnitKind::Medic)), false, false),
    ] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        for plot in [from, to] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        game.players
            .get_mut(PlayerId(1))
            .unwrap()
            .technologies
            .insert(TechnologyId::Sailing);
        let attacker = unit(&mut game, actor.0, UnitKind::Galley, from);
        game.units.get_mut(attacker).unwrap().fortified = true;
        game.units.get_mut(attacker).unwrap().fortified_turns = 2;
        let target = unit(&mut game, 1, UnitKind::Builder, to);
        game.units.get_mut(target).unwrap().embarked = true;
        let occupant = blocker.map(|(owner, kind)| {
            let id = unit(&mut game, owner, kind, to);
            game.units.get_mut(id).unwrap().embarked = kind == UnitKind::Medic;
            id
        });
        refresh_visibility(&rules, &mut game);
        let rng = game.rng.clone();
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let attack = EngineCommand::Attack {
            attacker,
            target: AttackTarget::Unit(target),
            mode: AttackMode::Melee,
        };
        assert!(sim.player_view().unwrap().allows(&attack).unwrap());
        let report = sim.execute(actor, attack).unwrap();
        assert_eq!(sim.game.rng, rng);
        assert_eq!(
            report.events.first().map(String::as_str),
            Some(if captured {
                "civilian captured"
            } else {
                "hostile civilian removed because the replacement could not be placed"
            })
        );
        let galley = sim.game.units.get(attacker).unwrap();
        assert!(!galley.fortified);
        assert_eq!(galley.fortified_turns, 0);
        assert_eq!(galley.attacks_remaining, 1);
        assert_eq!(galley.plot, if advance { to } else { from });
        assert_eq!(
            galley.movement,
            MovementPoints::from_whole(if advance { 3 } else { 4 })
        );
        assert!(!sim.game.units.contains(target));
        assert_eq!(
            sim.game.units.iter().any(|(_, u)| u.owner == actor
                && u.kind == UnitKind::Builder
                && u.plot == to
                && u.embarked),
            captured
        );
        if let Some(occupant) = occupant {
            let unit = sim.game.units.get(occupant).unwrap();
            assert_eq!(unit.plot, to);
            assert_eq!(unit.hp, 100);
        }
    }
}

#[test]
fn a_visible_naval_escort_takes_precedence_over_an_embarked_civilian() {
    use c6_sim::engine::{AttackMode, AttackTarget};

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    for plot in [from, to] {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Shipbuilding);
    let attacker = unit(&mut game, actor.0, UnitKind::Galley, from);
    let escort = unit(&mut game, 1, UnitKind::Galley, to);
    let civilian = unit(&mut game, 1, UnitKind::Builder, to);
    game.units.get_mut(escort).unwrap().hp = 1;
    game.units.get_mut(civilian).unwrap().embarked = true;
    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let attack = |unit| EngineCommand::Attack {
        attacker,
        target: AttackTarget::Unit(unit),
        mode: AttackMode::Melee,
    };
    let view = sim.player_view().unwrap();
    assert!(view.civilian_capture_options(attacker).is_empty());
    assert!(!view.allows(&attack(civilian)).unwrap());
    assert!(sim.validate(actor, &attack(civilian)).is_err());
    assert!(
        sim.validate(actor, &EngineCommand::MoveUnit { unit: attacker, to })
            .is_err()
    );
    assert!(view.allows(&attack(escort)).unwrap());
    sim.execute(actor, attack(escort)).unwrap();
    assert_eq!(sim.game.units.get(attacker).unwrap().plot, to);
    assert!(!sim.game.units.contains(escort));
    assert!(!sim.game.units.contains(civilian));
    assert!(sim.game.units.iter().any(|(_, u)| u.owner == actor
        && u.kind == UnitKind::Builder
        && u.plot == to
        && u.embarked));
}

#[test]
fn blocked_stock_capture_replacement_keeps_the_captors_move() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    game.board.clear_rivers();
    game.systems.geography.river_names.clear();
    let mover = unit(&mut game, actor.0, UnitKind::Warrior, from);
    let occupant = unit(&mut game, actor.0, UnitKind::Builder, to);
    let target = unit(&mut game, 1, UnitKind::Settler, to);
    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let report = sim
        .execute(
            actor,
            EngineCommand::System(SystemCommand::Tactics(Command::CaptureCivilian {
                unit: mover,
                target,
            })),
        )
        .unwrap();
    assert_eq!(sim.game.units.get(mover).unwrap().plot, to);
    assert_eq!(
        sim.game.units.get(mover).unwrap().movement,
        c6_sim::MovementPoints::from_whole(3)
    );
    assert!(!sim.game.units.contains(target));
    assert!(sim.game.units.contains(occupant));
    assert!(
        !sim.game
            .units
            .iter()
            .any(|(_, u)| u.kind == UnitKind::Settler)
    );
    assert!(
        !report
            .events
            .iter()
            .any(|event| event == "civilian captured")
    );
    let snapshot = sim.snapshot_json().unwrap();
    Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
}

#[test]
fn embarked_capture_uses_the_previous_owners_live_unit_type_unlock() {
    for (kind, technology, allowed) in [
        (UnitKind::Builder, TechnologyId::Sailing, true),
        (UnitKind::Settler, TechnologyId::Sailing, false),
        (UnitKind::Settler, TechnologyId::Shipbuilding, true),
    ] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let previous = PlayerId(1);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        for plot in [from, to] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        let rival = game.players.get_mut(previous).unwrap();
        rival.technologies.insert(technology);
        rival.technologies.insert(TechnologyId::Cartography);
        let mover = unit(&mut game, actor.0, UnitKind::Galley, from);
        let victim = unit(&mut game, previous.0, kind, to);
        game.units.get_mut(victim).unwrap().embarked = true;
        if kind == UnitKind::Settler {
            unit(&mut game, previous.0, UnitKind::Settler, PlotId(150));
        }
        refresh_visibility(&rules, &mut game);
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        sim.execute(actor, EngineCommand::MoveUnit { unit: mover, to })
            .unwrap();
        let replacement = sim
            .game
            .units
            .iter()
            .find_map(|(id, u)| (u.owner == actor && u.kind == kind).then_some(id));
        assert_eq!(replacement.is_some(), allowed);
        assert!(!sim.game.units.contains(victim));
        assert_eq!(sim.game.units.get(mover).unwrap().plot, to);
        if let Some(replacement) = replacement {
            assert_eq!(
                sim.game.systems.tactics.civilian_origins[&replacement],
                previous
            );
            let capabilities = |sim: &Simulator| {
                c6_sim::query::movement_capabilities(&sim.rules, &sim.game, replacement).unwrap()
            };
            assert!(capabilities(&sim).can_embark);
            assert!(!capabilities(&sim).can_enter_ocean);
            let shore = sim
                .game
                .board
                .neighbors(to)
                .into_iter()
                .find(|&plot| plot != from)
                .unwrap();
            sim.game.units.get_mut(replacement).unwrap().movement =
                c6_sim::MovementPoints::from_whole(4);
            sim.execute(
                actor,
                EngineCommand::MoveUnit {
                    unit: replacement,
                    to: shore,
                },
            )
            .unwrap();
            assert!(!sim.game.units.get(replacement).unwrap().embarked);
            sim.game.units.get_mut(replacement).unwrap().movement =
                c6_sim::MovementPoints::from_whole(4);
            let reembark = EngineCommand::MoveUnit {
                unit: replacement,
                to,
            };
            assert!(sim.player_view().unwrap().allows(&reembark).unwrap());
            assert!(sim.validate(actor, &reembark).is_ok());
            sim.game
                .players
                .get_mut(previous)
                .unwrap()
                .technologies
                .remove(&technology);
            assert!(!capabilities(&sim).can_embark);
            assert!(!sim.player_view().unwrap().allows(&reembark).unwrap());
            assert!(sim.validate(actor, &reembark).is_err());
        }
    }
}

#[test]
fn naval_capture_fails_to_place_a_replacement_without_its_own_ocean_access() {
    use c6_sim::culture::EmpireBonusKind;

    for cartography in [false, true] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let rival = PlayerId(1);
        let from = PlotId(0);
        let to = game.board.neighbors(from)[0];
        game.board.get_mut(from).unwrap().terrain = Terrain::Coast;
        game.board.get_mut(to).unwrap().terrain = Terrain::Ocean;
        game.systems
            .culture
            .people_effects
            .empire
            .entry(actor)
            .or_default()
            .insert(EmpireBonusKind::NavalOcean, 1);
        let previous_owner = game.players.get_mut(rival).unwrap();
        previous_owner.technologies.insert(TechnologyId::Sailing);
        previous_owner
            .technologies
            .insert(TechnologyId::Cartography);
        if cartography {
            game.players
                .get_mut(actor)
                .unwrap()
                .technologies
                .insert(TechnologyId::Cartography);
        }
        let mover = unit(&mut game, actor.0, UnitKind::Galley, from);
        let victim = unit(&mut game, rival.0, UnitKind::Builder, to);
        game.units.get_mut(victim).unwrap().embarked = true;
        refresh_visibility(&rules, &mut game);
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        sim.execute(actor, EngineCommand::MoveUnit { unit: mover, to })
            .unwrap();
        assert_eq!(sim.game.units.get(mover).unwrap().plot, to);
        assert!(!sim.game.units.contains(victim));
        assert_eq!(
            sim.game
                .units
                .iter()
                .any(|(_, u)| u.kind == UnitKind::Builder),
            cartography
        );
    }
}

#[test]
fn gdr_automatic_tech_effects_require_the_owner_technology() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, UnitKind::GiantDeathRobot, PlotId(0));
    let to = g.board.neighbors(PlotId(0))[0];
    let enemy = unit(&mut g, 1, UnitKind::Warrior, to);
    let ctx = CombatContext {
        opponent: Some(c6_sim::engine::AttackTarget::City(CityId(999))),
        attacking: true,
        method: AttackMethod::Ranged,
        from: PlotId(0),
        to,
    };
    assert_eq!(tactics::combat_modifier(&r, &g, id, &ctx), 0);
    g.players
        .get_mut(PlayerId(1))
        .unwrap()
        .technologies
        .insert(TechnologyId::AdvancedPowerCells);
    assert_eq!(tactics::combat_modifier(&r, &g, id, &ctx), 0);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .extend([
            TechnologyId::AdvancedPowerCells,
            TechnologyId::SmartMaterials,
            TechnologyId::Cybernetics,
        ]);
    assert_eq!(tactics::combat_modifier(&r, &g, id, &ctx), 30);
    assert_eq!(tactics::movement_bonus(&r, &g, id), 3);
    assert_eq!(
        tactics::combat_modifier(
            &r,
            &g,
            id,
            &CombatContext {
                opponent: Some(c6_sim::engine::AttackTarget::Unit(enemy)),
                attacking: false,
                ..ctx
            }
        ),
        10
    );
    assert!(tactics::promotion_choices(&r, g.units.get(id).unwrap()).is_empty());
}

#[test]
fn siege_without_expert_crew_can_fire_before_moving() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, UnitKind::Catapult, PlotId(0));
    let movement = c6_sim::MovementPoints::from_whole(r.units[UnitKind::Catapult].movement);
    g.units.get_mut(id).unwrap().movement = movement;
    assert!(tactics::can_attack_after_moving(&r, &g, id));
    g.units.get_mut(id).unwrap().movement = movement.spend(c6_sim::MovementPoints::ONE);
    assert!(!tactics::can_attack_after_moving(&r, &g, id));
    g.units
        .get_mut(id)
        .unwrap()
        .promotions
        .insert_id(PromotionId::ExpertCrew);
    assert!(tactics::can_attack_after_moving(&r, &g, id));
}

#[test]
fn tactical_queries_preserve_conditional_targets_and_gate_owned_choices() {
    use c6_sim::player_view::{TacticalAvailability, TacticalTarget};
    let (r, mut g) = fixture();
    let actor = PlayerId(0);
    g.players.get_mut(actor).unwrap().met.insert(PlayerId(1));
    let military = unit(&mut g, 0, UnitKind::Warrior, PlotId(0));
    let repairer = unit(&mut g, 0, UnitKind::Builder, PlotId(0));
    let enemy = unit(&mut g, 1, UnitKind::Settler, PlotId(1));
    g.units.get_mut(military).unwrap().experience = 0;
    g.board.get_mut(PlotId(0)).unwrap().owner = Some(actor);
    g.board.get_mut(PlotId(0)).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: true,
    });
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let before = sim.game.rng.clone();
    let view = sim.player_view().unwrap();
    assert!(
        !view
            .promotion_options(military)
            .any(|p| p == PromotionId::Battlecry)
    );
    let repair = EngineCommand::System(SystemCommand::Tactics(Command::Repair {
        unit: repairer,
        target: PillageTarget::Improvement,
    }));
    assert!(view.tactical_options(repairer).iter().any(|family| {
        family.availability == Availability::Known && family.choices.contains(&repair)
    }));
    assert_eq!(
        view.civilian_capture_options(military),
        [TacticalTarget {
            target: enemy,
            availability: TacticalAvailability::Conditional,
        }]
    );
    assert_eq!(before, sim.game.rng);
    tactics::grant_free_promotion(&sim.rules, &mut sim.game, military, 1).unwrap();
    assert!(
        sim.player_view()
            .unwrap()
            .promotion_options(military)
            .any(|p| p == PromotionId::Battlecry)
    );
}

#[test]
fn formation_combines_raw_experience_and_level_and_retains_actor_state() {
    let (mut r, mut g) = fixture();
    let survivor = unit(&mut g, 0, UnitKind::Warrior, PlotId(0));
    let consumed = unit(&mut g, 0, UnitKind::Warrior, PlotId(1));
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .insert(CivicId::Nationalism);
    configuration_fixture::repair_state(&mut r, &mut g, PlayerId(0));
    {
        let a = g.units.get_mut(survivor).unwrap();
        a.hp = 20;
        a.experience = 120;
        a.promotion_ready = true;
        a.training_experience_percent = 50;
        a.training_movement_bonus = 1;
        a.attacks_remaining = 2;
        a.movement_start = Some(c6_sim::MovementPoints::from_whole(3));
        a.standing_order = StandingOrder::Alert;
        a.recovery_eligible = Some(true);
        a.fortified = true;
        a.fortified_turns = 2;
        a.promotions.insert_id(PromotionId::Battlecry);
        a.permanent_abilities
            .insert(PermanentUnitAbility::HimeriosExperience, 25);
        a.permanent_abilities
            .insert(PermanentUnitAbility::StableExperience, 25);
    }
    {
        let b = g.units.get_mut(consumed).unwrap();
        b.hp = 81;
        b.experience = 30;
        b.training_experience_percent = 75;
        b.training_movement_bonus = 2;
        b.attacks_remaining = 0;
        b.activity = UnitActivity::Attacked;
        b.promotions
            .extend([PromotionId::Tortoise, PromotionId::Amphibious]);
        b.permanent_abilities.extend([
            (PermanentUnitAbility::HimeriosExperience, 50),
            (PermanentUnitAbility::TimurExperience, 75),
            (PermanentUnitAbility::OrduExperience, 50),
        ]);
    }
    g.systems
        .culture
        .people_effects
        .unit_experience_percent
        .insert(consumed, 75);
    g.systems
        .culture
        .people_effects
        .unit_movement
        .insert(survivor, 1);
    g.systems
        .culture
        .people_effects
        .unit_movement
        .insert(consumed, 2);
    g.systems
        .civilization
        .units
        .entry(consumed)
        .or_default()
        .permanent_strength = 7;
    tactics::grant_free_promotion(&r, &mut g, survivor, 1).unwrap();
    tactics::grant_free_promotion(&r, &mut g, consumed, 2).unwrap();
    let rng = g.rng.clone();
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let actor = PlayerId(0);
    let command = EngineCommand::System(SystemCommand::Tactics(Command::FormFormation {
        unit: survivor,
        other: consumed,
    }));
    let round = s.game.turn;
    s.validate(actor, &command).unwrap();
    let report = s.execute(actor, command).unwrap();
    assert_eq!(report.events, ["tactical action completed"]);
    assert!(report.movement.is_none());
    assert_eq!(report.next_player, Some(actor));
    assert_eq!(report.round, round);
    assert!(!s.game.units.contains(consumed));
    assert_eq!(s.game.players.get(actor).unwrap().units, [survivor]);
    assert_eq!(tactics::free_promotion_count(&s.game, survivor), 1);
    assert_eq!(tactics::free_promotion_count(&s.game, consumed), 0);
    let merged = s.game.units.get(survivor).unwrap();
    assert_eq!(
        (
            merged.hp,
            merged.experience,
            merged.training_experience_percent
        ),
        (51, 90, 50)
    );
    assert_eq!(merged.training_movement_bonus, 1);
    assert_eq!(merged.training_experience_bonus(), 100);
    assert!(!merged.promotion_ready);
    assert_eq!(
        merged.permanent_abilities[&PermanentUnitAbility::TimurExperience],
        25
    );
    assert_eq!(merged.activity, UnitActivity::Idle);
    assert_eq!(merged.attacks_remaining, 2);
    assert_eq!(merged.movement, c6_sim::MovementPoints::ZERO);
    assert_eq!(
        merged.movement_start,
        Some(c6_sim::MovementPoints::from_whole(3))
    );
    assert_eq!(merged.standing_order, StandingOrder::Alert);
    assert_eq!(merged.recovery_eligible, Some(true));
    assert!(merged.fortified);
    assert_eq!(merged.fortified_turns, 2);
    assert_eq!(
        merged.promotions,
        [
            PromotionId::Amphibious,
            PromotionId::Battlecry,
            PromotionId::Tortoise
        ]
        .into()
    );
    assert_eq!(tactics::promotion_level(&s.game, survivor), 2);
    assert_eq!(
        c6_sim::culture::unit_retirement_bonuses(&s.rules, &s.game, survivor).2,
        50
    );
    assert_eq!(
        s.game.systems.culture.people_effects.unit_movement[&survivor],
        1
    );
    assert!(
        !s.game
            .systems
            .culture
            .people_effects
            .unit_experience_percent
            .contains_key(&consumed)
    );
    assert_eq!(
        s.game.systems.civilization.units[&survivor].permanent_strength,
        7
    );
    assert!(!s.game.systems.civilization.units.contains_key(&consumed));
    let merged = s.game.units.get_mut(survivor).unwrap();
    merged.movement = c6_sim::MovementPoints::from_whole(2);
    merged.experience -= 1;
    s.execute(actor, EngineCommand::WakeUnit { unit: survivor })
        .unwrap();
    execute(
        &mut s,
        Command::Promote {
            unit: survivor,
            promotion: PromotionId::Commando,
        },
    );
    assert_eq!(tactics::promotion_level(&s.game, survivor), 3);
    assert_eq!(tactics::free_promotion_count(&s.game, survivor), 0);
    assert_eq!(s.game.units.get(survivor).unwrap().promotions.len(), 4);
    assert_eq!(
        serde_json::to_string(&rng).unwrap(),
        serde_json::to_string(&s.game.rng).unwrap()
    );
    tactics::validate_state(&s.rules, &s.game).unwrap();
}

#[test]
fn formation_inherits_timurs_experience_ability_without_his_promotion_credit() {
    use c6_sim::culture::{self, Person, PersonLocation, Target};

    let (r, mut g) = fixture();
    let actor = PlayerId(0);
    let survivor = unit(&mut g, actor.0, UnitKind::Warrior, PlotId(0));
    let plot = g.board.neighbors(PlotId(0))[0];
    let consumed = unit(&mut g, actor.0, UnitKind::Warrior, plot);
    g.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::Nationalism);
    g.systems.culture.people.push(Person {
        definition: c6_sim::culture::PersonDefId::Timur,
        owner: actor,
        charges: 1,
        location: PersonLocation::OnMap {
            embarked: false,
            plot,
            movement: c6_sim::MovementPoints::ONE,
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    let activate = culture::Command::Activate {
        person: 0,
        target: Target::Unit(consumed),
    };
    culture::validate(&r, &g, actor, &activate).unwrap();
    culture::apply(&r, &mut g, actor, activate);
    assert_eq!(tactics::free_promotion_count(&g, consumed), 1);
    assert_eq!(culture::unit_retirement_bonuses(&r, &g, consumed).2, 25);

    let form = Command::FormFormation {
        unit: survivor,
        other: consumed,
    };
    tactics::validate(&r, &g, actor, &form).unwrap();
    tactics::apply(&r, &mut g, actor, form);
    assert_eq!(tactics::free_promotion_count(&g, survivor), 0);
    assert_eq!(culture::unit_retirement_bonuses(&r, &g, survivor).2, 25);
}

#[test]
fn experience_uses_strength_ratio_training_and_city_and_barbarian_boundaries() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, UnitKind::Warrior, PlotId(0));
    g.units.get_mut(id).unwrap().experience = 0;
    let encounter = |enemy_strength, defeated_enemy, opponent| tactics::Experience::Unit {
        own_strength: 20,
        enemy_strength,
        ranged: false,
        initiated: true,
        defeated_enemy,
        opponent,
    };
    let before = g.rng.clone();
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(20, false, PlayerKind::Major)),
        4
    );
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(40, true, PlayerKind::Major)),
        7
    );
    g.units.get_mut(id).unwrap().training_experience_percent = 50;
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(20, false, PlayerKind::Major)),
        6
    );
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(100, true, PlayerKind::Major)),
        8
    );
    assert_eq!(
        tactics::experience_gain(
            &r,
            &g,
            id,
            tactics::Experience::CityAttack {
                reduced_to_zero: true,
                already_zero: false,
                opponent: PlayerKind::Major,
            }
        ),
        15
    );
    assert_eq!(
        tactics::experience_gain(
            &r,
            &g,
            id,
            tactics::Experience::CityAttack {
                reduced_to_zero: false,
                already_zero: true,
                opponent: PlayerKind::Major,
            }
        ),
        0
    );
    g.units.get_mut(id).unwrap().experience = 15;
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(100, true, PlayerKind::Barbarian)),
        0
    );
    g.systems.tactics.promotion_levels.insert(id, 1);
    assert_eq!(
        tactics::experience_gain(&r, &g, id, encounter(100, true, PlayerKind::Barbarian)),
        1
    );
    assert_eq!(
        serde_json::to_string(&before).unwrap(),
        serde_json::to_string(&g.rng).unwrap()
    );
}

#[test]
fn archaeologist_with_authored_builder_capability_cannot_be_captured() {
    let (mut rules, mut game) = fixture();
    rules
        .units
        .get_mut(UnitKind::Archaeologist)
        .unwrap()
        .can_improve = true;
    let actor = PlayerId(0);
    let attacker = unit(&mut game, actor.0, UnitKind::Warrior, PlotId(0));
    let victim = unit(&mut game, 1, UnitKind::Archaeologist, PlotId(1));
    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let capture = EngineCommand::System(SystemCommand::Tactics(Command::CaptureCivilian {
        unit: attacker,
        target: victim,
    }));
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&capture).unwrap());
    assert!(view.civilian_capture_options(attacker).is_empty());
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, capture).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn protected_support_cannot_bypass_the_defending_military_unit() {
    let (r, mut g) = fixture();
    let attacker = unit(&mut g, 0, UnitKind::Warrior, PlotId(0));
    let support = unit(&mut g, 1, UnitKind::BatteringRam, PlotId(1));
    unit(&mut g, 1, UnitKind::Warrior, PlotId(1));
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = serde_json::to_string(&s.game).unwrap();
    assert!(
        s.execute(
            PlayerId(0),
            EngineCommand::Attack {
                mode: c6_sim::engine::AttackMode::Melee,
                attacker,
                target: c6_sim::engine::AttackTarget::Unit(support)
            }
        )
        .is_err()
    );
    assert_eq!(before, serde_json::to_string(&s.game).unwrap());
}
