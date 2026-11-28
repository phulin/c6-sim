use c6_sim::model::DistrictKind;
use c6_sim::{
    MovementPoints,
    air::{self, Base},
    culture::{SiteHistorySource, SiteKind},
    engine::{Command, Simulator},
    hex::Hex,
    ids::{PlayerId, PlotId, UnitId},
    model::{
        City, District, Feature, Game, Improvement, Plot, StandingOrder, Terrain, Unit,
        UnitActivity, WaitingActivity, WaitingOperation,
    },
    production::ConstructionStatus,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics,
    visibility::refresh_visibility,
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);
const ENEMY: PlayerId = PlayerId(1);

fn add_unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn fixture() -> (Simulator, UnitId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let game = &mut sim.game;
    game.units = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.known_cliff_edges.clear();
    }
    game.board.cliff_edges.clear();
    for tile in &mut game.board.plots {
        *tile = Plot {
            terrain: Terrain::Grassland,
            ..Plot::default()
        };
    }
    let origin = game.board.id_at(Hex { q: 3, r: 3 }).unwrap();
    let target = game.board.id_at(Hex { q: 4, r: 3 }).unwrap();
    let attacker = add_unit(game, ACTOR, "spec_ops", origin);
    game.diplomacy.relation_mut(ACTOR, ENEMY).at_war = true;
    (sim, attacker, target)
}

fn reenter(sim: &mut Simulator, unit: UnitId, via: PlotId, plot: PlotId) {
    let movement = sim.game.units.get(unit).unwrap().movement;
    tactics::move_escort(&sim.rules, &mut sim.game, unit, via, movement);
    tactics::move_escort(&sim.rules, &mut sim.game, unit, plot, movement);
}

fn assert_advertised(sim: &Simulator, command: &Command, expected: bool) {
    let view = sim.player_view().unwrap();
    assert_eq!(view.allows(command).unwrap(), expected);
    assert_eq!(view.action_space().unwrap().contains(command), expected);
}

fn make_airstrip(game: &mut Game, plot: PlotId, owner: PlayerId) -> Base {
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    Base::Airstrip(plot)
}

#[test]
fn priority_target_bypasses_the_guard_and_hits_first_support_in_entry_order() {
    let (mut sim, unit, plot) = fixture();
    let guard = add_unit(&mut sim.game, ENEMY, "infantry", plot);
    let later = add_unit(&mut sim.game, ENEMY, "battering_ram", plot);
    let first = add_unit(&mut sim.game, ENEMY, "supply_convoy", plot);
    let origin = sim.game.units.get(unit).unwrap().plot;
    sim.game.units.get_mut(first).unwrap().standing_order = StandingOrder::MoveTo {
        destination: origin,
        allow_attack: false,
    };
    reenter(&mut sim, later, origin, plot);
    let attacker = sim.game.units.get_mut(unit).unwrap();
    attacker.attacks_remaining = 2;
    attacker.fortified = true;
    attacker.fortified_turns = 2;
    attacker.standing_order = StandingOrder::Fortify;
    refresh_visibility(&sim.rules, &mut sim.game);
    let command = Command::PriorityTarget { unit, plot };
    assert_eq!(
        serde_json::from_str::<Command>(&serde_json::to_string(&command).unwrap()).unwrap(),
        command
    );
    assert_advertised(&sim, &command, true);
    let rng = sim.game.rng.clone();

    sim.execute(ACTOR, command.clone()).unwrap();
    assert_eq!(sim.game.units.get(guard).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(later).unwrap().hp, 100);
    let defender = sim.game.units.get(first).unwrap();
    assert_eq!(defender.hp, 35);
    assert_eq!(defender.experience, 0);
    assert_eq!(defender.standing_order, StandingOrder::None);
    let attacker = sim.game.units.get(unit).unwrap();
    assert_eq!(attacker.hp, 100);
    assert_eq!(attacker.experience, 0);
    assert_eq!(attacker.plot, origin);
    assert_eq!(attacker.movement, MovementPoints::ZERO);
    assert_eq!(attacker.attacks_remaining, 1);
    assert_eq!(attacker.activity, UnitActivity::Attacked);
    assert_eq!(attacker.standing_order, StandingOrder::None);
    assert!(!attacker.fortified);
    assert_eq!(attacker.fortified_turns, 0);
    assert_eq!(sim.game.rng, rng);
    assert_advertised(&sim, &command, false);
    assert!(sim.validate(ACTOR, &command).is_err());
}

#[test]
fn priority_target_rejects_ineligible_attackers_and_defenders() {
    let (mut sim, unit, plot) = fixture();
    let command = Command::PriorityTarget { unit, plot };

    for kind in ["infantry", "builder", "biplane", "missionary"] {
        let target = add_unit(&mut sim.game, ENEMY, kind, plot);
        refresh_visibility(&sim.rules, &mut sim.game);
        assert_advertised(&sim, &command, false);
        assert!(sim.validate(ACTOR, &command).is_err(), "{kind}");
        sim.game.units.remove(target).unwrap();
        sim.game
            .players
            .get_mut(ENEMY)
            .unwrap()
            .units
            .retain(|&id| id != target);
    }
    add_unit(&mut sim.game, ENEMY, "medic", plot);
    let archer = add_unit(&mut sim.game, ACTOR, "archer", plot);
    let wrong_unit = Command::PriorityTarget { unit: archer, plot };
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_advertised(&sim, &wrong_unit, false);
    assert!(sim.validate(ACTOR, &wrong_unit).is_err());

    sim.game.units.get_mut(unit).unwrap().attacks_remaining = 0;
    assert_advertised(&sim, &command, false);
    assert!(sim.validate(ACTOR, &command).is_err());
}

#[test]
fn priority_target_does_not_retry_after_selecting_an_embarked_combat_unit() {
    let (mut sim, unit, plot) = fixture();
    let guard = add_unit(&mut sim.game, ENEMY, "infantry", plot);
    let support = add_unit(&mut sim.game, ENEMY, "battering_ram", plot);
    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    for id in [guard, support] {
        sim.game.units.get_mut(id).unwrap().embarked = true;
    }
    refresh_visibility(&sim.rules, &mut sim.game);
    let command = Command::PriorityTarget { unit, plot };
    assert_advertised(&sim, &command, false);
    assert!(sim.validate(ACTOR, &command).is_err());

    let origin = sim.game.units.get(unit).unwrap().plot;
    reenter(&mut sim, guard, origin, plot);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_advertised(&sim, &command, true);
    sim.execute(ACTOR, command).unwrap();
    assert_eq!(sim.game.units.get(guard).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(support).unwrap().hp, 35);
}

#[test]
fn priority_target_checks_current_district_defensibility() {
    let (mut sim, unit, plot) = fixture();
    let support = add_unit(&mut sim.game, ENEMY, "medic", plot);
    sim.game.units.get_mut(support).unwrap().hp = 65;
    let city_plot = sim.game.board.id_at(Hex { q: 5, r: 3 }).unwrap();
    let city = sim.game.cities.insert(City {
        owner: ENEMY,
        founder: ENEMY,
        plot: city_plot,
        hp: 200,
        population: 1,
        ..City::default()
    });
    let district = sim.game.districts.insert(District {
        city,
        kind: DistrictKind::Encampment,
        plot,
        construction: ConstructionStatus::Complete,
        ..District::default()
    });
    sim.game.players.get_mut(ENEMY).unwrap().cities.push(city);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(city_plot).unwrap().city = Some(city);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.owner = Some(ENEMY);
    tile.district = Some(district);
    let command = Command::PriorityTarget { unit, plot };

    refresh_visibility(&sim.rules, &mut sim.game);
    assert_advertised(&sim, &command, false);
    assert!(sim.validate(ACTOR, &command).is_err());
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_advertised(&sim, &command, true);
    assert!(sim.validate(ACTOR, &command).is_ok());
    let site = sim.game.districts.get_mut(district).unwrap();
    site.construction = ConstructionStatus::Complete;
    site.pillaged = true;
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_advertised(&sim, &command, true);
    sim.execute(ACTOR, command).unwrap();
    assert!(sim.game.units.get(support).is_none());
    assert_eq!(sim.game.units.get(unit).unwrap().experience, 0);
}

#[test]
fn priority_target_requires_line_of_sight_and_an_unstacked_attacker() {
    let (mut sim, unit, near) = fixture();
    let far = sim.game.board.id_at(Hex { q: 5, r: 3 }).unwrap();
    add_unit(&mut sim.game, ENEMY, "medic", far);
    let observer = sim.game.board.id_at(Hex { q: 4, r: 4 }).unwrap();
    add_unit(&mut sim.game, ACTOR, "scout", observer);
    let command = Command::PriorityTarget { unit, plot: far };

    refresh_visibility(&sim.rules, &mut sim.game);
    assert_advertised(&sim, &command, true);
    let blocker = sim.game.board.get_mut(near).unwrap();
    blocker.feature = Some(Feature::Woods);
    blocker.hills = true;
    refresh_visibility(&sim.rules, &mut sim.game);
    assert!(sim.game.players.get(ACTOR).unwrap().visible.contains(&far));
    assert_advertised(&sim, &command, false);
    assert!(sim.validate(ACTOR, &command).is_err());

    let blocker = sim.game.board.get_mut(near).unwrap();
    blocker.feature = None;
    blocker.hills = false;
    let origin = sim.game.units.get(unit).unwrap().plot;
    add_unit(&mut sim.game, ACTOR, "ranger", origin);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_advertised(&sim, &command, false);
    assert!(sim.validate(ACTOR, &command).is_err());
}

#[test]
fn priority_target_finishes_the_attacker_independently_of_the_escort() {
    for attacks in [1, 2] {
        let (mut sim, unit, plot) = fixture();
        let origin = sim.game.units.get(unit).unwrap().plot;
        let escort = add_unit(&mut sim.game, ACTOR, "builder", origin);
        add_unit(&mut sim.game, ENEMY, "medic", plot);
        refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(
            ACTOR,
            Command::System(SystemCommand::Tactics(tactics::Command::LinkEscort {
                military: unit,
                civilian: escort,
            })),
        )
        .unwrap();
        sim.game.units.get_mut(unit).unwrap().attacks_remaining = attacks;
        let before = sim.game.units.get(escort).unwrap().movement;
        assert_ne!(before, MovementPoints::ZERO);

        sim.execute(ACTOR, Command::PriorityTarget { unit, plot })
            .unwrap();
        assert_eq!(
            sim.game.units.get(unit).unwrap().movement,
            MovementPoints::ZERO
        );
        assert_eq!(
            sim.game.units.get(escort).unwrap().movement,
            if attacks == 1 {
                MovementPoints::ZERO
            } else {
                before
            },
        );
    }
}

#[test]
fn aircraft_priority_target_bypasses_surface_guard_and_air_reactions() {
    for kind in ["fighter", "bomber"] {
        let (mut sim, spec_ops, plot) = fixture();
        let origin = sim.game.units.get(spec_ops).unwrap().plot;
        let base = make_airstrip(&mut sim.game, origin, ACTOR);
        let aircraft = add_unit(&mut sim.game, ACTOR, kind, origin);
        add_unit(&mut sim.game, ACTOR, "biplane", origin);
        let guard = add_unit(&mut sim.game, ENEMY, "infantry", plot);
        let target = add_unit(&mut sim.game, ENEMY, "anti_air_gun", plot);
        let later = add_unit(&mut sim.game, ENEMY, "medic", plot);
        let aa_plot = sim.game.board.id_at(Hex { q: 4, r: 4 }).unwrap();
        let aa = add_unit(&mut sim.game, ENEMY, "mobile_sam", aa_plot);
        let enemy_home = sim.game.board.id_at(Hex { q: 7, r: 3 }).unwrap();
        make_airstrip(&mut sim.game, enemy_home, ENEMY);
        let interceptor = add_unit(&mut sim.game, ENEMY, "fighter", enemy_home);
        air::reconcile(&sim.rules, &mut sim.game);
        reenter(&mut sim, interceptor, aa_plot, plot);
        sim.game
            .systems
            .air
            .aircraft
            .get_mut(&interceptor)
            .unwrap()
            .patrol = Some(plot);
        refresh_visibility(&sim.rules, &mut sim.game);
        let command = Command::PriorityTarget {
            unit: aircraft,
            plot,
        };
        assert_advertised(&sim, &command, true);
        assert!(sim.validate(ACTOR, &command).is_ok());
        let rng = sim.game.rng.clone();
        let interceptor_activity = sim.game.units.get(interceptor).unwrap().activity;
        let history_len = sim.game.systems.culture.stock_site_history.len();

        sim.execute(ACTOR, command.clone()).unwrap();
        assert_eq!(sim.game.units.get(target).unwrap().hp, 35);
        for id in [guard, later, aa, interceptor] {
            let unaffected = sim.game.units.get(id).unwrap();
            assert_eq!(unaffected.hp, 100);
            assert_eq!(
                unaffected.activity,
                if id == interceptor {
                    interceptor_activity
                } else {
                    UnitActivity::Idle
                }
            );
            assert_eq!(unaffected.attacks_remaining, 1);
        }
        let attacker = sim.game.units.get(aircraft).unwrap();
        assert_eq!(attacker.hp, 100);
        assert_eq!(attacker.experience, 0);
        assert_eq!(attacker.plot, origin);
        assert_eq!(attacker.activity, UnitActivity::Attacked);
        assert_eq!(attacker.attacks_remaining, 0);
        assert_eq!(attacker.movement, MovementPoints::ZERO);
        let based = &sim.game.systems.air.aircraft[&aircraft];
        assert_eq!(based.base, base);
        assert_eq!(based.patrol, None);
        assert_eq!(sim.game.rng, rng);
        let [(battle_plot, history)] = &sim.game.systems.culture.stock_site_history[history_len..]
        else {
            panic!("expected one primary combat history entry");
        };
        assert_eq!(*battle_plot, plot);
        assert_eq!(
            history.source,
            SiteHistorySource::Battle {
                kind: SiteKind::Antiquity,
                participants: [ACTOR, ENEMY],
            }
        );
        assert_advertised(&sim, &command, false);
        assert!(sim.validate(ACTOR, &command).is_err());
    }
}

#[test]
fn aircraft_priority_target_uses_current_deployment_and_readiness() {
    let (mut sim, spec_ops, _) = fixture();
    let origin = sim.game.units.get(spec_ops).unwrap().plot;
    let base = make_airstrip(&mut sim.game, origin, ACTOR);
    let fighter = add_unit(&mut sim.game, ACTOR, "fighter", origin);
    let station = sim.game.board.id_at(Hex { q: 7, r: 3 }).unwrap();
    let within_base_range = sim.game.board.id_at(Hex { q: 1, r: 3 }).unwrap();
    let within_patrol_range = sim.game.board.id_at(Hex { q: 11, r: 3 }).unwrap();
    add_unit(&mut sim.game, ACTOR, "scout", station);
    add_unit(&mut sim.game, ACTOR, "scout", within_patrol_range);
    let near = add_unit(&mut sim.game, ENEMY, "medic", within_base_range);
    let far = add_unit(&mut sim.game, ENEMY, "medic", within_patrol_range);
    air::reconcile(&sim.rules, &mut sim.game);
    refresh_visibility(&sim.rules, &mut sim.game);
    let command = |plot| Command::PriorityTarget {
        unit: fighter,
        plot,
    };
    assert_advertised(&sim, &command(within_base_range), true);
    assert_advertised(&sim, &command(within_patrol_range), false);

    sim.execute(
        ACTOR,
        Command::System(SystemCommand::Air(air::Command::Patrol {
            unit: fighter,
            plot: station,
        })),
    )
    .unwrap();
    let attack = command(within_patrol_range);
    assert_advertised(&sim, &attack, false);
    assert!(sim.validate(ACTOR, &attack).is_err());
    let unit = sim.game.units.get_mut(fighter).unwrap();
    // Restore the next activation's Movement separately from the attack budget.
    unit.movement = MovementPoints::ONE;
    unit.attacks_remaining = 0;
    assert_advertised(&sim, &attack, false);
    assert!(sim.validate(ACTOR, &attack).is_err());
    sim.game.units.get_mut(fighter).unwrap().attacks_remaining = 1;
    assert_advertised(&sim, &command(within_base_range), false);
    assert!(sim.validate(ACTOR, &command(within_base_range)).is_err());
    assert_advertised(&sim, &attack, true);

    sim.execute(ACTOR, attack).unwrap();
    assert_eq!(sim.game.units.get(near).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(far).unwrap().hp, 35);
    let unit = sim.game.units.get(fighter).unwrap();
    assert_eq!(unit.plot, station);
    assert_eq!(unit.activity, UnitActivity::Attacked);
    assert_eq!(unit.movement, MovementPoints::ZERO);
    assert_eq!(unit.attacks_remaining, 0);
    let deployed = &sim.game.systems.air.aircraft[&fighter];
    assert_eq!(deployed.base, base);
    assert_eq!(deployed.patrol, Some(station));
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn aircraft_priority_target_checks_line_of_sight_at_short_range() {
    let (mut sim, spec_ops, between) = fixture();
    let origin = sim.game.units.get(spec_ops).unwrap().plot;
    make_airstrip(&mut sim.game, origin, ACTOR);
    let fighter = add_unit(&mut sim.game, ACTOR, "fighter", origin);
    let plot = sim.game.board.id_at(Hex { q: 5, r: 3 }).unwrap();
    let observer = sim.game.board.id_at(Hex { q: 4, r: 4 }).unwrap();
    add_unit(&mut sim.game, ACTOR, "scout", observer);
    add_unit(&mut sim.game, ENEMY, "medic", plot);
    let blocker = sim.game.board.get_mut(between).unwrap();
    blocker.feature = Some(Feature::Woods);
    blocker.hills = true;
    air::reconcile(&sim.rules, &mut sim.game);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert!(sim.game.players.get(ACTOR).unwrap().visible.contains(&plot));
    let command = Command::PriorityTarget {
        unit: fighter,
        plot,
    };

    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("fighter")
        .unwrap()
        .range = 2;
    assert_advertised(&sim, &command, false);
    assert!(sim.validate(ACTOR, &command).is_err());

    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("fighter")
        .unwrap()
        .range = 3;
    assert_advertised(&sim, &command, true);
    assert!(sim.validate(ACTOR, &command).is_ok());
}

#[test]
fn priority_target_clears_queued_orders_and_preserves_passive_waiting() {
    let repair = StandingOrder::Waiting {
        activity: WaitingActivity::Operation,
        operation: Some(WaitingOperation::RestAndRepair),
    };
    for (order, expected) in [
        (repair, StandingOrder::None),
        (StandingOrder::Sleep, StandingOrder::Sleep),
        (StandingOrder::Hold, StandingOrder::Hold),
    ] {
        let (mut sim, unit, plot) = fixture();
        let support = add_unit(&mut sim.game, ENEMY, "medic", plot);
        let defender = sim.game.units.get_mut(support).unwrap();
        defender.hp = 90;
        defender.standing_order = order;
        refresh_visibility(&sim.rules, &mut sim.game);

        sim.execute(ACTOR, Command::PriorityTarget { unit, plot })
            .unwrap();
        assert_eq!(
            sim.game.units.get(support).unwrap().standing_order,
            expected,
        );
    }
}
