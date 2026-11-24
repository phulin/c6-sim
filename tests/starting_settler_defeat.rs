use std::sync::Arc;

use c6_sim::action_space::resolves;
use c6_sim::{
    Command, MovementPoints, Simulator,
    culture::{self, Class, Person, PersonLocation},
    engine::{AttackMode, AttackTarget, Report, transfer_city},
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, OriginalVegetation, Phase, PlayerKind, StandingOrder, Terrain, Unit},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{Command as TacticalCommand, PillageTarget},
    visibility::refresh_visibility,
};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const THIRD: PlayerId = PlayerId(2);
const APPROACH: PlotId = PlotId(99);
const CAPTURE: PlotId = PlotId(100);

fn starting_unit(sim: &Simulator, owner: PlayerId, kind: &str) -> UnitId {
    sim.game
        .players
        .get(owner)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&id| sim.game.units.get(id).unwrap().kind == kind)
        .unwrap()
}

fn simulator(rules: Ruleset, major_players: u32, barbarians: bool) -> Simulator {
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players,
            city_states: 0,
            barbarians,
            tribal_villages: false,
            natural_wonder_pool: Some(vec![]),
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    sim.game.board.cliff_edges.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    sim.game.world.camps.clear();
    sim
}

fn player_of_kind(game: &Game, kind: PlayerKind) -> PlayerId {
    game.players
        .iter()
        .find_map(|(id, player)| (player.kind == kind).then_some(id))
        .unwrap()
}

fn set_terrain(game: &mut Game, plot: PlotId, terrain: Terrain) {
    let tile = game.board.get_mut(plot).unwrap();
    tile.terrain = terrain;
    tile.feature = None;
    tile.original_vegetation = OriginalVegetation::Absent;
    tile.hills = false;
}

fn fixture(rules: Ruleset) -> Simulator {
    let mut sim = simulator(rules, 3, false);
    for (owner, kind, plot) in [
        (ACTOR, "warrior", APPROACH),
        (ACTOR, "settler", PlotId(110)),
        (RIVAL, "settler", CAPTURE),
        (RIVAL, "warrior", PlotId(132)),
        (THIRD, "settler", PlotId(300)),
        (THIRD, "warrior", PlotId(308)),
    ] {
        let id = starting_unit(&sim, owner, kind);
        sim.game.units.get_mut(id).unwrap().plot = plot;
        set_terrain(&mut sim.game, plot, Terrain::Grassland);
    }
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim
}

fn tactical(command: TacticalCommand) -> Command {
    Command::System(SystemCommand::Tactics(command))
}

fn capture(sim: &mut Simulator, target: UnitId) {
    let unit = starting_unit(sim, ACTOR, "warrior");
    sim.execute(
        ACTOR,
        tactical(TacticalCommand::CaptureCivilian { unit, target }),
    )
    .unwrap();
}

fn add_settler(sim: &mut Simulator, owner: PlayerId, plot: PlotId, kind: &str) -> UnitId {
    let mut unit = sim
        .game
        .units
        .get(starting_unit(sim, owner, "settler"))
        .unwrap()
        .clone();
    unit.kind = kind.into();
    unit.plot = plot;
    let id = sim.game.units.insert(unit);
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn captured_settler(sim: &Simulator, owner: PlayerId, previous_id: UnitId) -> UnitId {
    assert!(!sim.game.units.contains(previous_id));
    let (id, unit) = sim
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == owner && unit.kind == "settler" && unit.plot == CAPTURE)
        .unwrap();
    assert!(unit.opening_settler_for.is_none());
    assert!(sim.game.players.get(owner).unwrap().units.contains(&id));
    id
}

fn found(sim: &mut Simulator, actor: PlayerId, settler: UnitId) {
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "First City".into(),
        },
    )
    .unwrap();
}

fn end_turn(sim: &mut Simulator, actor: PlayerId) -> Report {
    for _ in 0..16 {
        let view = sim.player_view().unwrap();
        assert_eq!(view.player(), actor);
        if view.obligations().is_empty() {
            return sim.execute(actor, Command::EndTurn).unwrap();
        }
        let choice = view
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|command| {
                view.obligations()
                    .iter()
                    .any(|need| resolves(need, command))
            })
            .unwrap();
        sim.execute(actor, choice).unwrap();
    }
    panic!("mandatory choices failed to make progress");
}

#[test]
fn hostile_entry_loses_the_settler_and_leaves_the_surviving_warrior() {
    for occupied in [false, true] {
        let mut sim = fixture(Ruleset::stock());
        let target = starting_unit(&sim, RIVAL, "settler");
        let attacker = starting_unit(&sim, ACTOR, "warrior");
        let civilian = starting_unit(&sim, ACTOR, "settler");
        let enemy_warrior = starting_unit(&sim, RIVAL, "warrior");
        sim.game.units.get_mut(target).unwrap().standing_order = StandingOrder::MoveTo {
            destination: PlotId(132),
            allow_attack: false,
        };
        sim.game
            .units
            .get_mut(enemy_warrior)
            .unwrap()
            .standing_order = StandingOrder::AutomateExploration;
        if occupied {
            sim.game.units.get_mut(civilian).unwrap().plot = CAPTURE;
        }
        let before_rng = sim.game.rng.clone();
        let report = sim
            .execute(
                ACTOR,
                Command::MoveTo {
                    unit: attacker,
                    destination: CAPTURE,
                },
            )
            .unwrap();

        let loser = sim.game.players.get(RIVAL).unwrap();
        assert!(loser.alive);
        assert_eq!(loser.units, vec![enemy_warrior]);
        assert!(loser.capital_identity.is_none());
        assert_eq!(
            sim.game.units.get(enemy_warrior).unwrap().standing_order,
            StandingOrder::AutomateExploration
        );
        assert_eq!(sim.game.units.get(attacker).unwrap().plot, CAPTURE);
        assert_eq!(report.next_player, Some(ACTOR));
        assert_eq!(report.round, 1);
        assert_eq!(sim.game.rng, before_rng);
        if occupied {
            assert!(!sim.game.units.contains(target));
            assert_eq!(sim.game.units.get(civilian).unwrap().owner, ACTOR);
        } else {
            let replacement = captured_settler(&sim, ACTOR, target);
            let captured = sim.game.units.get(replacement).unwrap();
            assert_eq!(captured.owner, ACTOR);
            assert_eq!(captured.plot, CAPTURE);
            assert_eq!(captured.standing_order, StandingOrder::None);
            assert!(captured.movement.is_empty());
        }
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    }
}

fn disband_opening_warrior(sim: &mut Simulator, owner: PlayerId) {
    let unit = starting_unit(sim, owner, "warrior");
    let active = sim.game.active_player;
    sim.game.active_player = owner;
    sim.execute(owner, Command::DisbandUnit { unit }).unwrap();
    assert!(sim.game.players.get(owner).unwrap().alive);
    sim.game.active_player = active;
}

fn delete_person(sim: &mut Simulator, actor: PlayerId, person: u32) -> Report {
    sim.execute(
        actor,
        Command::System(SystemCommand::Culture(culture::Command::DisbandPerson {
            person,
        })),
    )
    .unwrap()
}

fn record_prophet(sim: &mut Simulator, owner: PlayerId, location: PersonLocation) -> usize {
    let definition = "confucius";
    let state = &mut sim.game.systems.culture;
    state.claimed.insert(definition.into());
    let index = state.people.len();
    state.people.push(Person {
        definition: definition.into(),
        owner,
        location,
        charges: 0,
        activations: 0,
        charge_grants: Default::default(),
    });
    index
}

#[test]
fn a_great_person_is_a_living_reserve_until_their_last_unit_is_deleted() {
    let mut sim = fixture(Ruleset::stock());
    culture::grant_person(&sim.rules, &mut sim.game, ACTOR, Class::Writer).unwrap();
    disband_opening_warrior(&mut sim, ACTOR);
    let settler = starting_unit(&sim, ACTOR, "settler");
    let report = sim
        .execute(ACTOR, Command::DisbandUnit { unit: settler })
        .unwrap();
    assert!(sim.game.players.get(ACTOR).unwrap().alive);
    assert_eq!(report.next_player, Some(ACTOR));

    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let report = delete_person(&mut sim, ACTOR, 0);
    assert!(!sim.game.players.get(ACTOR).unwrap().alive);
    assert_eq!((report.round, report.next_player), (1, Some(RIVAL)));
    let record = &sim.game.systems.culture.people[0];
    assert_eq!(record.location, PersonLocation::Retired);
    assert_eq!(record.activations, 0);
    assert!(
        sim.game
            .systems
            .culture
            .claimed
            .contains(record.definition.as_str())
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn an_unplaced_great_prophet_keeps_its_unfounded_owner_alive() {
    let mut sim = fixture(Ruleset::stock());
    let prophet = record_prophet(&mut sim, ACTOR, PersonLocation::Unplaced);
    disband_opening_warrior(&mut sim, ACTOR);
    let settler = starting_unit(&sim, ACTOR, "settler");
    let report = sim
        .execute(ACTOR, Command::DisbandUnit { unit: settler })
        .unwrap();
    assert!(sim.game.players.get(ACTOR).unwrap().alive);
    assert_eq!(report.next_player, Some(ACTOR));

    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        restored.game.systems.culture.people[prophet].location,
        PersonLocation::Unplaced
    );
}

#[test]
fn spending_the_last_great_person_charge_defeats_the_unfounded_owner() {
    let mut sim = fixture(Ruleset::stock());
    let definition = "trung_trac";
    let state = &mut sim.game.systems.culture;
    state.claimed.insert(definition.into());
    state.people.push(Person {
        definition: definition.into(),
        owner: ACTOR,
        charges: 1,
        location: PersonLocation::OnMap {
            plot: APPROACH,
            movement: MovementPoints::ONE,
            embarked: false,
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    disband_opening_warrior(&mut sim, ACTOR);
    let settler = starting_unit(&sim, ACTOR, "settler");
    sim.execute(ACTOR, Command::DisbandUnit { unit: settler })
        .unwrap();

    let report = sim
        .execute(
            ACTOR,
            Command::System(SystemCommand::Culture(culture::Command::Activate {
                person: 0,
                target: culture::Target::Plot(APPROACH),
            })),
        )
        .unwrap();

    assert!(!sim.game.players.get(ACTOR).unwrap().alive);
    assert_eq!(report.next_player, Some(RIVAL));
    let record = &sim.game.systems.culture.people[0];
    assert_eq!(record.location, PersonLocation::Retired);
    assert_eq!(record.activations, 1);
}

#[test]
fn retired_dead_and_stale_great_person_records_do_not_prevent_defeat() {
    let mut sim = fixture(Ruleset::stock());
    let stale = starting_unit(&sim, ACTOR, "warrior");
    disband_opening_warrior(&mut sim, ACTOR);
    let retired = record_prophet(&mut sim, ACTOR, PersonLocation::Retired);
    let linked = record_prophet(&mut sim, ACTOR, PersonLocation::Unit(stale));
    culture::grant_person(&sim.rules, &mut sim.game, ACTOR, Class::Writer).unwrap();
    let dead = sim.game.systems.culture.people.len() - 1;
    sim.game
        .systems
        .culture
        .people_effects
        .person_damage
        .insert(dead as u32, 100);

    let settler = starting_unit(&sim, ACTOR, "settler");
    sim.execute(ACTOR, Command::DisbandUnit { unit: settler })
        .unwrap();
    assert!(!sim.game.players.get(ACTOR).unwrap().alive);
    for index in [retired, linked, dead] {
        let person = &sim.game.systems.culture.people[index];
        assert_eq!(person.location, PersonLocation::Retired);
        assert!(
            sim.game
                .systems
                .culture
                .claimed
                .contains(person.definition.as_str())
        );
    }
}

#[test]
fn losing_a_last_great_person_leaves_a_founded_owner_with_a_city_alive() {
    let mut sim = fixture(Ruleset::stock());
    disband_opening_warrior(&mut sim, ACTOR);
    let settler = starting_unit(&sim, ACTOR, "settler");
    found(&mut sim, ACTOR, settler);
    culture::grant_person(&sim.rules, &mut sim.game, ACTOR, Class::Writer).unwrap();

    let report = delete_person(&mut sim, ACTOR, 0);

    let owner = sim.game.players.get(ACTOR).unwrap();
    assert!(owner.alive);
    assert!(owner.units.is_empty());
    assert_eq!(owner.cities.len(), 1);
    assert_eq!(report.next_player, Some(ACTOR));
}

#[test]
fn a_defeated_former_city_owner_loses_its_unplaced_great_person_registration() {
    let mut sim = fixture(Ruleset::stock());
    let settler = starting_unit(&sim, ACTOR, "settler");
    found(&mut sim, ACTOR, settler);
    let city = sim.game.players.get(ACTOR).unwrap().cities[0];
    let prophet = record_prophet(&mut sim, ACTOR, PersonLocation::Unplaced);
    transfer_city(&sim.rules, &mut sim.game, city, RIVAL).unwrap();
    let warrior = starting_unit(&sim, ACTOR, "warrior");

    sim.execute(ACTOR, Command::DisbandUnit { unit: warrior })
        .unwrap();

    assert!(!sim.game.players.get(ACTOR).unwrap().alive);
    let culture = &sim.game.systems.culture;
    assert_eq!(culture.people[prophet].location, PersonLocation::Retired);
    assert!(culture.claimed.contains("confucius"));
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn failed_great_prophet_retreat_checks_the_losing_owners_roster() {
    let mut sim = fixture(Ruleset::stock());
    disband_opening_warrior(&mut sim, RIVAL);
    let prophet = starting_unit(&sim, RIVAL, "settler");
    let unit = sim.game.units.get_mut(prophet).unwrap();
    unit.kind = "great_prophet".into();
    unit.opening_settler_for = None;
    unit.charges = 1;
    let record = record_prophet(&mut sim, RIVAL, PersonLocation::Unit(prophet));
    let attacker = starting_unit(&sim, ACTOR, "warrior");
    refresh_visibility(&sim.rules, &mut sim.game);

    sim.execute(
        ACTOR,
        Command::MoveTo {
            unit: attacker,
            destination: CAPTURE,
        },
    )
    .unwrap();

    assert!(!sim.game.units.contains(prophet));
    assert!(!sim.game.players.get(RIVAL).unwrap().alive);
    assert_eq!(
        sim.game.systems.culture.people[record].location,
        PersonLocation::Retired
    );
}

#[test]
fn capturing_the_last_builder_defeats_its_unfounded_owner() {
    let mut sim = fixture(Ruleset::stock());
    disband_opening_warrior(&mut sim, RIVAL);
    let target = starting_unit(&sim, RIVAL, "settler");
    let builder = sim.game.units.get_mut(target).unwrap();
    builder.kind = "builder".into();
    builder.charges = 3;
    builder.opening_settler_for = None;

    capture(&mut sim, target);

    assert!(!sim.game.players.get(RIVAL).unwrap().alive);
    assert!(!sim.game.units.contains(target));
    assert!(sim.game.units.iter().any(|(_, unit)| {
        unit.owner == ACTOR && unit.kind == "builder" && unit.plot == CAPTURE && unit.charges == 3
    }));
}

#[test]
fn losing_the_last_warrior_while_attacking_advances_to_the_next_player() {
    let mut sim = fixture(Ruleset::stock());
    let settler = starting_unit(&sim, ACTOR, "settler");
    sim.execute(ACTOR, Command::DisbandUnit { unit: settler })
        .unwrap();
    let last_unit = starting_unit(&sim, ACTOR, "warrior");
    sim.game.units.get_mut(last_unit).unwrap().hp = 1;
    let defender = starting_unit(&sim, RIVAL, "warrior");
    let defending_unit = sim.game.units.get_mut(defender).unwrap();
    defending_unit.plot = CAPTURE;
    defending_unit.movement = MovementPoints::ZERO;
    refresh_visibility(&sim.rules, &mut sim.game);

    let report = sim
        .execute(
            ACTOR,
            Command::Attack {
                mode: AttackMode::Melee,
                attacker: last_unit,
                target: AttackTarget::Unit(defender),
            },
        )
        .unwrap();

    assert!(!sim.game.players.get(ACTOR).unwrap().alive);
    assert!(!sim.game.units.contains(last_unit));
    assert_eq!((report.round, report.next_player), (1, Some(RIVAL)));
    assert_eq!(sim.game.active_player, RIVAL);
    assert!(sim.game.units.get(defender).unwrap().movement > MovementPoints::ZERO);
    let battle = report
        .events
        .iter()
        .position(|e| e.starts_with("Attack dealt"));
    let next_turn = report.events.iter().position(|e| e == "Turn 1 player 1");
    assert!(
        battle
            .zip(next_turn)
            .is_some_and(|(battle, next)| battle < next)
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn coastal_capture_preserves_the_settlers_founding_rights() {
    let mut sim = fixture(Ruleset::stock());
    disband_opening_warrior(&mut sim, RIVAL);
    let target = starting_unit(&sim, RIVAL, "settler");
    let ship = starting_unit(&sim, ACTOR, "warrior");
    let raider = sim.game.units.get_mut(ship).unwrap();
    raider.kind = "privateer".into();
    raider.movement = MovementPoints::from_whole(3);
    sim.game.board.get_mut(APPROACH).unwrap().terrain = Terrain::Coast;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        ACTOR,
        tactical(TacticalCommand::CoastalRaid {
            unit: ship,
            plot: CAPTURE,
            target: PillageTarget::Civilian(target),
        }),
    )
    .unwrap();
    assert_eq!(sim.game.units.get(ship).unwrap().plot, APPROACH);
    assert!(!sim.game.players.get(RIVAL).unwrap().alive);
    let replacement = captured_settler(&sim, ACTOR, target);

    end_turn(&mut sim, ACTOR);
    end_turn(&mut sim, THIRD);
    let free_cities = player_of_kind(&sim.game, PlayerKind::FreeCities);
    end_turn(&mut sim, free_cities);
    found(&mut sim, ACTOR, replacement);
    let claim = sim
        .game
        .players
        .get(ACTOR)
        .unwrap()
        .capital_identity
        .unwrap();
    assert_eq!(claim.first_founded_plot, CAPTURE);
    assert_eq!(
        sim.game.cities.get(claim.domination_city).unwrap().founder,
        ACTOR
    );
}

#[test]
fn authored_capture_checks_settling_ability_while_stock_checks_all_units() {
    for (stock, reserve_kind, survived) in [
        (true, "pioneer", true),
        (true, "builder", true),
        (false, "pioneer", true),
        (false, "builder", false),
    ] {
        let mut rules = Ruleset::stock();
        if !stock {
            rules.id = "authored-settler-defeat-test".into();
        }
        let mut custom = rules.units["settler"].clone();
        custom.name = "Pioneer".into();
        rules.units.insert("pioneer".into(), custom);
        let mut sim = fixture(rules);
        let target = starting_unit(&sim, RIVAL, "settler");
        let reserve = add_settler(&mut sim, RIVAL, PlotId(132), reserve_kind);

        capture(&mut sim, target);
        assert_eq!(sim.game.players.get(RIVAL).unwrap().alive, survived);
        assert_eq!(sim.game.units.contains(reserve), survived);
        if survived && reserve_kind == "pioneer" {
            sim.game.active_player = RIVAL;
            found(&mut sim, RIVAL, reserve);
            let claim = sim
                .game
                .players
                .get(RIVAL)
                .unwrap()
                .capital_identity
                .unwrap();
            assert_eq!(claim.first_founded_plot, PlotId(132));
        }
    }
}

#[test]
fn an_acquired_city_protects_its_owner_after_settler_capture() {
    for founder in [RIVAL, THIRD] {
        let mut sim = fixture(Ruleset::stock());
        let target = starting_unit(&sim, RIVAL, "settler");
        let settler = if founder == RIVAL {
            add_settler(&mut sim, RIVAL, PlotId(132), "settler")
        } else {
            starting_unit(&sim, THIRD, "settler")
        };
        sim.game.active_player = founder;
        found(&mut sim, founder, settler);
        let city = sim.game.players.get(founder).unwrap().cities[0];
        let new_owner = if founder == RIVAL { THIRD } else { RIVAL };
        transfer_city(&sim.rules, &mut sim.game, city, new_owner).unwrap();
        sim.game.active_player = ACTOR;
        refresh_visibility(&sim.rules, &mut sim.game);
        capture(&mut sim, target);
        assert_eq!(sim.game.players.get(RIVAL).unwrap().alive, founder == THIRD);
        captured_settler(&sim, ACTOR, target);
    }
}

#[test]
fn npc_route_stops_when_capture_eliminates_the_only_major() {
    for resumed in [false, true] {
        let mut sim = simulator(Ruleset::stock(), 1, true);
        let barbarian = player_of_kind(&sim.game, PlayerKind::Barbarian);
        let settler = starting_unit(&sim, ACTOR, "settler");
        sim.game.units.get_mut(settler).unwrap().plot = CAPTURE;
        let destination = PlotId(101);
        disband_opening_warrior(&mut sim, ACTOR);
        let corridor = [APPROACH, CAPTURE, destination];
        for plot in corridor {
            for border in sim.game.board.neighbors(plot) {
                if !corridor.contains(&border) {
                    set_terrain(&mut sim.game, border, Terrain::Mountain);
                }
            }
            set_terrain(&mut sim.game, plot, Terrain::Grassland);
        }
        sim.game.board.set_river(APPROACH, CAPTURE, false);
        sim.game.board.set_river(CAPTURE, destination, false);
        let attacker = sim.game.units.insert(Unit {
            owner: barbarian,
            kind: "warrior".into(),
            plot: APPROACH,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            attacks_remaining: 1,
            ..Default::default()
        });
        sim.game
            .players
            .get_mut(barbarian)
            .unwrap()
            .units
            .push(attacker);
        refresh_visibility(&sim.rules, &mut sim.game);

        if resumed {
            sim.game.units.get_mut(attacker).unwrap().standing_order = StandingOrder::MoveTo {
                destination,
                allow_attack: false,
            };
        }
        end_turn(&mut sim, ACTOR);
        let free_cities = player_of_kind(&sim.game, PlayerKind::FreeCities);
        let activation = end_turn(&mut sim, free_cities);
        let report = if resumed {
            activation
        } else {
            assert_eq!(activation.next_player, Some(barbarian));
            sim.execute(
                barbarian,
                Command::MoveTo {
                    unit: attacker,
                    destination,
                },
            )
            .unwrap()
        };
        assert_eq!(sim.game.units.get(attacker).unwrap().plot, CAPTURE);
        captured_settler(&sim, barbarian, settler);
        assert_eq!(sim.game.phase, Phase::Finished);
        assert!(sim.game.world.winner.is_none());
        assert_eq!(report.next_player, None);
        assert_eq!(
            report
                .events
                .iter()
                .filter(|event| event.contains("no surviving major civilizations"))
                .count(),
            1
        );
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    }
}
