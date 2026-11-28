use c6_sim::model::DistrictKind;
use c6_sim::{
    Command, MovementPoints, Simulator,
    action_space::{ActionFamily, Availability},
    air::{Aircraft, Base},
    content::stock_ruleset,
    culture::{Person, PersonLocation},
    engine::MovementResult,
    hex::Board,
    ids::*,
    model::{City, Diplomacy, District, Improvement, Plot, StandingOrder, Terrain, Unit},
    production::ConstructionStatus,
    rules::UnitDef,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{self, Command as Tactical},
};

const ACTOR: PlayerId = PlayerId(0);
const OTHER: PlayerId = PlayerId(1);
const FROM: PlotId = PlotId(32);
const ADJACENT: PlotId = PlotId(33);
const SEVEN_WRAPPED: PlotId = PlotId(56);
const EIGHT_WRAPPED: PlotId = PlotId(55);
const TWELVE: PlotId = PlotId(44);
const THIRTEEN: PlotId = PlotId(45);

fn fixture(wrap: bool) -> (Simulator, UnitId) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.cities = Default::default();
    game.systems.geography = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.known_cliff_edges.clear();
    }
    game.board = Board::new(31, 3, wrap, Plot::default());
    game.active_player = ACTOR;
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let unit = add_unit(&mut sim, ACTOR, "spec_ops", FROM);
    (sim, unit)
}

fn add_unit(sim: &mut Simulator, owner: PlayerId, key: &str, plot: PlotId) -> UnitId {
    let unit = sim.game.units.insert(Unit {
        owner,
        kind: key.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(3),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}

fn show_all(sim: &mut Simulator) {
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.visible = sim.game.board.ids().collect();
    player.discovered = (*player.visible).clone();
    player.known_plots = sim
        .game
        .board
        .ids()
        .map(|id| (id, sim.game.board.get(id).unwrap().clone()))
        .collect();
}

fn paradrop(unit: UnitId, to: PlotId) -> Command {
    Command::System(SystemCommand::Tactics(Tactical::Paradrop { unit, to }))
}

fn offers(sim: &Simulator, unit: UnitId) -> Vec<PlotId> {
    sim.player_view()
        .unwrap()
        .tactical_options(unit)
        .into_iter()
        .filter_map(|family| match family.choices {
            ActionFamily::Tactics(choices) => Some(choices),
            _ => None,
        })
        .flatten()
        .filter_map(|choice| match choice {
            Tactical::Paradrop { unit: id, to } if id == unit => Some(to),
            _ => None,
        })
        .collect()
}

fn allowed(sim: &Simulator, unit: UnitId, to: PlotId, expected: bool) {
    assert_eq!(offers(sim, unit).contains(&to), expected, "{to:?}");
    assert_eq!(
        sim.validate(ACTOR, &paradrop(unit, to)).is_ok(),
        expected,
        "{to:?}"
    );
}

fn airstrip(sim: &mut Simulator, plot: PlotId, owner: Option<PlayerId>, pillaged: bool) {
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.owner = owner;
    tile.improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged,
    });
}

#[test]
fn friendly_launch_uses_wrapped_hex_range_and_the_engine_movement_result() {
    let (mut sim, unit) = fixture(true);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    sim.game.board.get_mut(PlotId(31)).unwrap().terrain = Terrain::Mountain;
    sim.game.board.get_mut(PlotId(61)).unwrap().terrain = Terrain::Ocean;
    sim.game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
    add_unit(&mut sim, OTHER, "anti_air_gun", PlotId(57));
    let builder = add_unit(&mut sim, ACTOR, "builder", SEVEN_WRAPPED);
    let mover = sim.game.units.get_mut(unit).unwrap();
    mover.standing_order = StandingOrder::Fortify;
    mover.fortified = true;
    mover.fortified_turns = 2;
    mover.movement = MovementPoints::from_quarters(1);
    show_all(&mut sim);
    allowed(&sim, unit, SEVEN_WRAPPED, false);
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(3);
    assert_eq!(sim.game.board.distance(FROM, SEVEN_WRAPPED), Some(7));
    assert_eq!(sim.game.board.distance(FROM, EIGHT_WRAPPED), Some(8));
    allowed(&sim, unit, EIGHT_WRAPPED, false);
    allowed(&sim, unit, FROM, false);
    allowed(&sim, unit, PlotId(u32::MAX), false);
    allowed(&sim, unit, SEVEN_WRAPPED, true);

    let cmd = paradrop(unit, SEVEN_WRAPPED);
    assert!(matches!(
        sim.player_view()
            .unwrap()
            .tactical_options(unit)
            .into_iter()
            .find(|family| family.choices.contains(&cmd))
            .map(|family| family.availability),
        Some(Availability::Conditional { .. })
    ));
    let cmd = serde_json::from_str(&serde_json::to_string(&cmd).unwrap()).unwrap();
    let rng = sim.game.rng.clone();
    let report = sim.execute(ACTOR, cmd).unwrap();
    let outcome = report.movement.unwrap();
    assert_eq!(outcome.from, FROM);
    assert_eq!(outcome.attempted, SEVEN_WRAPPED);
    assert_eq!(outcome.result, MovementResult::Moved { to: SEVEN_WRAPPED });
    assert_eq!(outcome.remaining, Some(MovementPoints::ZERO));
    assert_eq!(sim.game.rng, rng);
    let mover = sim.game.units.get(unit).unwrap();
    assert_eq!(mover.plot, SEVEN_WRAPPED);
    assert_eq!(mover.hp, 100);
    assert_eq!(mover.standing_order, StandingOrder::None);
    assert!(!mover.fortified);
    assert!(!mover.embarked);
    assert_eq!(mover.fortified_turns, 0);
    assert_eq!(mover.attacks_remaining, 1);
    assert_eq!(sim.game.units.get(builder).unwrap().plot, SEVEN_WRAPPED);
    assert!(sim.validate(ACTOR, &paradrop(unit, FROM)).is_err());
}

#[test]
fn paradrop_applies_entry_fortification_only_for_an_intact_fort() {
    for (pillaged, fortified_turns) in [(false, 2), (true, 0)] {
        let (mut sim, unit) = fixture(false);
        sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
        let landing = sim.game.board.get_mut(ADJACENT).unwrap();
        landing.owner = Some(ACTOR);
        landing.improvement = Some(Improvement {
            kind: "fort".into(),
            pillaged,
        });
        let mover = sim.game.units.get_mut(unit).unwrap();
        mover.standing_order = StandingOrder::Fortify;
        mover.fortified = true;
        mover.fortified_turns = 1;
        show_all(&mut sim);
        allowed(&sim, unit, ADJACENT, true);

        let report = sim.execute(ACTOR, paradrop(unit, ADJACENT)).unwrap();
        assert_eq!(
            report.movement.unwrap().result,
            MovementResult::Moved { to: ADJACENT }
        );
        let mover = sim.game.units.get(unit).unwrap();
        assert_eq!(mover.standing_order, StandingOrder::None);
        assert!(!mover.fortified);
        assert_eq!(
            mover.fortified_turns, fortified_turns,
            "pillaged={pillaged}"
        );
    }
}

#[test]
fn owned_airfields_enable_adjacent_and_direct_launches_up_to_twelve() {
    let (mut sim, unit) = fixture(false);
    show_all(&mut sim);
    allowed(&sim, unit, ADJACENT, false);

    for (owner, builder, pillaged, available) in [
        (None, None, false, false),
        (None, Some(ACTOR), true, false),
        (Some(OTHER), Some(ACTOR), false, true),
        (Some(ACTOR), Some(OTHER), false, false),
        (None, Some(ACTOR), false, true),
    ] {
        airstrip(&mut sim, ADJACENT, owner, pillaged);
        let owners = &mut sim.game.systems.air.airstrip_owners;
        if let Some(builder) = builder {
            owners.insert(ADJACENT, builder);
        } else {
            owners.remove(&ADJACENT);
        }
        show_all(&mut sim);
        allowed(&sim, unit, TWELVE, available);
        allowed(&sim, unit, THIRTEEN, false);
    }

    // Own territory still supplies its ordinary range beside a pillaged strip.
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    airstrip(&mut sim, ADJACENT, Some(ACTOR), true);
    show_all(&mut sim);
    allowed(&sim, unit, PlotId(39), true);
    allowed(&sim, unit, TWELVE, false);

    sim.game.board.get_mut(ADJACENT).unwrap().improvement = None;
    let city = sim.game.cities.insert(City {
        owner: ACTOR,
        plot: PlotId(34),
        ..Default::default()
    });
    sim.game.players.get_mut(ACTOR).unwrap().cities.push(city);
    let district = sim.game.districts.insert(District {
        city,
        plot: ADJACENT,
        kind: DistrictKind::Aerodrome,
        construction: ConstructionStatus::Placed,
        ..Default::default()
    });
    sim.game.board.get_mut(FROM).unwrap().owner = None;
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(ADJACENT).unwrap().district = Some(district);
    for (construction, pillaged, available) in [
        (ConstructionStatus::Placed, false, true),
        (ConstructionStatus::Complete, true, true),
        (ConstructionStatus::Complete, false, true),
    ] {
        let aerodrome = sim.game.districts.get_mut(district).unwrap();
        aerodrome.construction = construction;
        aerodrome.pillaged = pillaged;
        show_all(&mut sim);
        allowed(&sim, unit, TWELVE, available);
    }

    sim.game.units.get_mut(unit).unwrap().plot = ADJACENT;
    show_all(&mut sim);
    allowed(&sim, unit, THIRTEEN, true);
}

#[test]
fn visible_terrain_borders_and_launch_zone_of_control_have_distinct_rules() {
    let (mut sim, unit) = fixture(true);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    sim.game.board.get_mut(SEVEN_WRAPPED).unwrap().owner = Some(OTHER);
    sim.game
        .players
        .get_mut(OTHER)
        .unwrap()
        .civics
        .insert("early_empire".into());
    show_all(&mut sim);
    allowed(&sim, unit, SEVEN_WRAPPED, false);

    sim.game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
    let enemy = add_unit(&mut sim, OTHER, "warrior", PlotId(57));
    allowed(&sim, unit, SEVEN_WRAPPED, true); // Enemy ZOC at landing is allowed.
    sim.game.units.get_mut(enemy).unwrap().plot = ADJACENT;
    allowed(&sim, unit, SEVEN_WRAPPED, false);
    assert!(sim.game.board.set_river(FROM, ADJACENT, true));
    allowed(&sim, unit, SEVEN_WRAPPED, true); // Common land ZOC stops at the river.

    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .remove(&SEVEN_WRAPPED);
    allowed(&sim, unit, SEVEN_WRAPPED, false);
    for terrain in [Terrain::Coast, Terrain::Ocean, Terrain::Mountain] {
        sim.game.board.get_mut(SEVEN_WRAPPED).unwrap().terrain = terrain;
        show_all(&mut sim);
        allowed(&sim, unit, SEVEN_WRAPPED, false);
    }
}

#[test]
fn alliance_and_installed_capability_are_required_in_their_respective_cases() {
    let (mut sim, unit) = fixture(true);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(OTHER);
    show_all(&mut sim);
    allowed(&sim, unit, SEVEN_WRAPPED, false); // Basic border access does not grant launch.
    sim.game.players.get_mut(ACTOR).unwrap().met.insert(OTHER);
    sim.game.players.get_mut(OTHER).unwrap().met.insert(ACTOR);
    sim.game.diplomacy.relation_mut(ACTOR, OTHER).alliance = true;
    sim.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(ACTOR, OTHER),
        c6_sim::diplomacy::Alliance {
            a: ACTOR,
            b: OTHER,
            kind: c6_sim::diplomacy::AllianceKind::Economic,
            experience: 0,
            until: sim.game.turn + 30,
            boost_elapsed: 0,
        },
    );
    allowed(&sim, unit, SEVEN_WRAPPED, true);

    let rules = std::sync::Arc::make_mut(&mut sim.rules);
    let definition = rules.units["spec_ops"].clone();
    let mut legacy = serde_json::to_value(&definition).unwrap();
    legacy.as_object_mut().unwrap().remove("can_paradrop");
    let old_definition: UnitDef = serde_json::from_value(legacy).unwrap();
    assert!(!old_definition.can_paradrop);
    rules.units.insert("spec_ops".into(), old_definition);
    rules.units.insert("test_recon".into(), definition);
    allowed(&sim, unit, SEVEN_WRAPPED, false);
    sim.game.units.get_mut(unit).unwrap().kind = "test_recon".into();
    allowed(&sim, unit, SEVEN_WRAPPED, true);
}

#[test]
fn occupation_of_the_launch_airfield_does_not_use_aircraft_rules() {
    for aerodrome in [false, true] {
        let (mut sim, unit) = fixture(false);
        sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
        sim.game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
        airstrip(&mut sim, ADJACENT, Some(ACTOR), false);
        if aerodrome {
            let city = sim.game.cities.insert(City {
                owner: ACTOR,
                plot: PlotId(34),
                ..Default::default()
            });
            sim.game.players.get_mut(ACTOR).unwrap().cities.push(city);
            let district = sim.game.districts.insert(District {
                city,
                plot: ADJACENT,
                kind: DistrictKind::Aerodrome,
                ..Default::default()
            });
            sim.game
                .cities
                .get_mut(city)
                .unwrap()
                .districts
                .push(district);
            let tile = sim.game.board.get_mut(ADJACENT).unwrap();
            tile.improvement = None;
            tile.district = Some(district);
        }
        show_all(&mut sim);
        allowed(&sim, unit, TWELVE, true);

        // The Archer does not independently block launch via Zone of Control.
        add_unit(&mut sim, OTHER, "archer", ADJACENT);
        allowed(&sim, unit, TWELVE, true);
        allowed(&sim, unit, PlotId(39), true);
    }
}

#[test]
fn stock_airstrip_checks_enemy_occupation_at_the_airstrip_definition_index() {
    let (mut sim, unit) = fixture(false);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    sim.game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
    airstrip(&mut sim, ADJACENT, Some(ACTOR), false);
    let index_plot = PlotId(13);
    add_unit(&mut sim, OTHER, "archer", index_plot);
    show_all(&mut sim);
    allowed(&sim, unit, TWELVE, true);

    let tile = sim.game.board.get_mut(index_plot).unwrap();
    tile.owner = Some(ACTOR);
    tile.improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    show_all(&mut sim);
    allowed(&sim, unit, TWELVE, false);
    allowed(&sim, unit, PlotId(39), true);
}

#[test]
fn paradrop_shares_friendly_great_person_slots_and_rejects_foreign_great_people() {
    let (mut sim, unit) = fixture(true);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    sim.game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
    let foreign_landing = PlotId(57);
    let prophet_landing = PlotId(58);
    show_all(&mut sim);
    allowed(&sim, unit, foreign_landing, true);

    let prophet = add_unit(&mut sim, ACTOR, "great_prophet", prophet_landing);
    sim.game.systems.culture.people.push(Person {
        definition: "confucius".into(),
        owner: ACTOR,
        charges: 0,
        location: PersonLocation::Unit(prophet),
        activations: 0,
        charge_grants: Default::default(),
    });
    assert!(matches!(
        sim.game.systems.culture.people.last().unwrap().location,
        PersonLocation::Unit(id) if id == prophet
    ));
    allowed(&sim, unit, prophet_landing, true);

    for (definition, owner, plot) in [
        ("euclid", ACTOR, SEVEN_WRAPPED),
        ("homer", OTHER, foreign_landing),
    ] {
        sim.game.systems.culture.people.push(Person {
            definition: definition.into(),
            owner,
            charges: 1,
            location: PersonLocation::OnMap {
                plot,
                embarked: false,
                movement: MovementPoints::from_whole(4),
            },
            activations: 0,
            charge_grants: Default::default(),
        });
    }
    allowed(&sim, unit, foreign_landing, false);
    allowed(&sim, unit, SEVEN_WRAPPED, true);

    let report = sim.execute(ACTOR, paradrop(unit, SEVEN_WRAPPED)).unwrap();
    assert_eq!(
        report.movement.unwrap().result,
        MovementResult::Moved { to: SEVEN_WRAPPED }
    );
    assert_eq!(sim.game.units.get(prophet).unwrap().plot, prophet_landing);
    assert_eq!(
        sim.game.systems.culture.people
            .iter()
            .filter(|person| {
                person.owner == ACTOR
                    && matches!(person.location, PersonLocation::OnMap { plot, .. } if plot == SEVEN_WRAPPED)
            })
            .count(),
        1
    );
}

#[test]
fn concealed_blockers_do_not_change_choices_or_validation_before_a_commit() {
    let (mut sim, unit) = fixture(true);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    sim.game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
    show_all(&mut sim);
    let clear_choices = offers(&sim, unit);
    let defender = add_unit(&mut sim, OTHER, "spec_ops", SEVEN_WRAPPED);
    allowed(&sim, unit, SEVEN_WRAPPED, false);
    sim.game
        .units
        .get_mut(defender)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    assert_eq!(offers(&sim, unit), clear_choices);
    allowed(&sim, unit, SEVEN_WRAPPED, true);

    let mover = sim.game.units.get_mut(unit).unwrap();
    mover.standing_order = StandingOrder::Fortify;
    mover.fortified = true;
    mover.fortified_turns = 2;
    let rng = sim.game.rng.clone();
    let result = sim.execute(ACTOR, paradrop(unit, SEVEN_WRAPPED)).unwrap();
    assert_eq!(result.movement.unwrap().result, MovementResult::Stopped);
    assert!(
        result
            .events
            .iter()
            .any(|e| e == "Paradrop aborted: route unavailable")
    );
    let mover = sim.game.units.get(unit).unwrap();
    assert_eq!(mover.plot, FROM);
    assert_eq!(mover.movement, MovementPoints::from_whole(3));
    assert_eq!(mover.standing_order, StandingOrder::Fortify);
    assert_eq!(mover.fortified_turns, 2);
    assert_eq!(sim.game.units.get(defender).unwrap().hp, 100);
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn escorted_units_detach_and_leave_their_companion_behind() {
    let (mut sim, unit) = fixture(true);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    let builder = add_unit(&mut sim, ACTOR, "builder", FROM);
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        Tactical::LinkEscort {
            military: unit,
            civilian: builder,
        },
    );
    assert_eq!(tactics::escort(&sim.game, unit), Some(builder));
    show_all(&mut sim);
    allowed(&sim, unit, SEVEN_WRAPPED, true);
    sim.execute(ACTOR, paradrop(unit, SEVEN_WRAPPED)).unwrap();
    assert_eq!(tactics::escort(&sim.game, unit), None);
    assert_eq!(tactics::escort(&sim.game, builder), None);
    assert_eq!(sim.game.units.get(unit).unwrap().plot, SEVEN_WRAPPED);
    assert_eq!(sim.game.units.get(builder).unwrap().plot, FROM);
    assert_eq!(
        sim.game.units.get(builder).unwrap().movement,
        MovementPoints::from_whole(3)
    );
}

#[test]
fn parked_and_patrolling_aircraft_are_both_landing_residents() {
    let (mut sim, unit) = fixture(true);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    sim.game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
    let fighter = add_unit(&mut sim, OTHER, "fighter", SEVEN_WRAPPED);
    airstrip(&mut sim, SEVEN_WRAPPED, None, false);
    sim.game.systems.air.aircraft.insert(
        fighter,
        Aircraft {
            base: Base::Airstrip(SEVEN_WRAPPED),
            patrol: None,
        },
    );
    show_all(&mut sim);
    allowed(&sim, unit, SEVEN_WRAPPED, false);
    sim.game
        .systems
        .air
        .aircraft
        .get_mut(&fighter)
        .unwrap()
        .patrol = Some(SEVEN_WRAPPED);
    allowed(&sim, unit, SEVEN_WRAPPED, false);
    allowed(&sim, unit, PlotId(57), true);
}

#[test]
fn first_friendly_resident_opens_the_order_but_another_foreign_unit_blocks_placement() {
    let (mut sim, unit) = fixture(true);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    sim.game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
    let companion = add_unit(&mut sim, ACTOR, "builder", FROM);
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        Tactical::LinkEscort {
            military: unit,
            civilian: companion,
        },
    );
    assert_eq!(tactics::escort(&sim.game, unit), Some(companion));
    sim.game.units.get_mut(unit).unwrap().standing_order = StandingOrder::Fortify;
    add_unit(&mut sim, ACTOR, "builder", SEVEN_WRAPPED);
    let enemy = add_unit(&mut sim, OTHER, "supply_convoy", SEVEN_WRAPPED);
    show_all(&mut sim);
    allowed(&sim, unit, SEVEN_WRAPPED, true);

    let report = sim.execute(ACTOR, paradrop(unit, SEVEN_WRAPPED)).unwrap();
    assert_eq!(report.movement.unwrap().result, MovementResult::Stopped);
    let mover = sim.game.units.get(unit).unwrap();
    assert_eq!(mover.movement, MovementPoints::ZERO);
    assert_eq!(mover.attacks_remaining, 1);
    assert_eq!(mover.standing_order, StandingOrder::None);
    assert_eq!(tactics::escort(&sim.game, unit), None);
    assert_eq!(sim.game.units.get(companion).unwrap().plot, FROM);
    assert_eq!(sim.game.units.get(enemy).unwrap().plot, SEVEN_WRAPPED);
}

#[test]
fn first_ground_resident_controls_stacking_permission() {
    let (mut sim, unit) = fixture(true);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    let other_landing = PlotId(57);
    add_unit(&mut sim, ACTOR, "builder", SEVEN_WRAPPED);
    let other_combat = add_unit(&mut sim, ACTOR, "warrior", SEVEN_WRAPPED);
    add_unit(&mut sim, ACTOR, "warrior", other_landing);
    add_unit(&mut sim, ACTOR, "builder", other_landing);
    show_all(&mut sim);
    allowed(&sim, unit, other_landing, false);
    allowed(&sim, unit, SEVEN_WRAPPED, true);

    let report = sim.execute(ACTOR, paradrop(unit, SEVEN_WRAPPED)).unwrap();
    assert_eq!(
        report.movement.unwrap().result,
        MovementResult::Moved { to: SEVEN_WRAPPED }
    );
    assert_eq!(
        sim.game.units.get(other_combat).unwrap().plot,
        SEVEN_WRAPPED
    );
}

#[test]
fn stock_landing_checks_defensible_district_admission_separately_from_health() {
    let (mut sim, unit) = fixture(true);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    sim.game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
    let city = sim.game.cities.insert(City {
        owner: OTHER,
        plot: PlotId(53),
        ..Default::default()
    });
    let district = sim.game.districts.insert(District {
        city,
        plot: SEVEN_WRAPPED,
        kind: DistrictKind::Encampment,
        fortification: Some(c6_sim::fortifications::DistrictFortification {
            inner_hp: 0,
            ..Default::default()
        }),
        ..Default::default()
    });
    let tile = sim.game.board.get_mut(SEVEN_WRAPPED).unwrap();
    tile.district = Some(district);
    tile.owner = Some(OTHER);
    show_all(&mut sim);
    allowed(&sim, unit, SEVEN_WRAPPED, false);
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    allowed(&sim, unit, SEVEN_WRAPPED, true);
}

#[test]
fn embarked_spec_ops_can_drop_from_friendly_water_to_dry_land() {
    let (mut sim, unit) = fixture(true);
    let tile = sim.game.board.get_mut(FROM).unwrap();
    tile.owner = Some(ACTOR);
    tile.terrain = Terrain::Coast;
    sim.game.units.get_mut(unit).unwrap().embarked = true;
    sim.game.board.get_mut(ADJACENT).unwrap().terrain = Terrain::Coast;
    sim.game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
    let ship = add_unit(&mut sim, OTHER, "galley", ADJACENT);
    show_all(&mut sim);
    allowed(&sim, unit, SEVEN_WRAPPED, false);
    sim.game.units.get_mut(ship).unwrap().plot = PlotId(42);
    allowed(&sim, unit, SEVEN_WRAPPED, true);
    sim.execute(ACTOR, paradrop(unit, SEVEN_WRAPPED)).unwrap();
    let mover = sim.game.units.get(unit).unwrap();
    assert_eq!(mover.plot, SEVEN_WRAPPED);
    assert!(!mover.embarked);
}

#[test]
fn successful_paradrop_collects_a_tribal_village_on_arrival() {
    let (mut sim, unit) = fixture(true);
    sim.game.board.get_mut(FROM).unwrap().owner = Some(ACTOR);
    sim.game.systems.npc.villages.insert(SEVEN_WRAPPED);
    show_all(&mut sim);
    let report = sim.execute(ACTOR, paradrop(unit, SEVEN_WRAPPED)).unwrap();
    assert!(!sim.game.systems.npc.villages.contains(&SEVEN_WRAPPED));
    assert!(
        report
            .events
            .iter()
            .any(|event| event.starts_with("Tribal village reward"))
    );
}

#[test]
fn paradrop_requires_full_movement_and_an_owned_airstrip_for_extended_range() {
    let (mut sim, unit) = fixture(false);
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_quarters(1);
    airstrip(&mut sim, ADJACENT, None, false);
    show_all(&mut sim);
    allowed(&sim, unit, TWELVE, false);
    sim.game.systems.air.airstrip_owners.insert(ADJACENT, ACTOR);
    show_all(&mut sim);
    allowed(&sim, unit, TWELVE, false);
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(3);
    show_all(&mut sim);
    allowed(&sim, unit, TWELVE, true);
    let report = sim.execute(ACTOR, paradrop(unit, TWELVE)).unwrap();
    assert_eq!(
        report.movement.unwrap().result,
        MovementResult::Moved { to: TWELVE }
    );
}
