use c6_sim::{
    Command, MovementPoints, Simulator,
    action_space::Availability,
    congress::VotingSession,
    content::stock_ruleset,
    culture::{self, Class, DecisionScope, Person, PersonLocation, PersonWaiting},
    ids::{PlayerId, PlotId},
    model::{City, Phase, Terrain, Unit},
    player_view::VisibleGreatPerson,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility::refresh_visibility,
};

const OWNER: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const PLOT: PlotId = PlotId(0);

fn fixture() -> Simulator {
    let rules = stock_ruleset();
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    Simulator {
        rules: rules.into(),
        game,
    }
}

fn add_person(sim: &mut Simulator, class: Class, location: PersonLocation) -> u32 {
    let definition = culture::roster()
        .iter()
        .find(|definition| definition.class == class)
        .unwrap();
    let people = &mut sim.game.systems.culture.people;
    let id = people.len() as u32;
    people.push(Person {
        definition: definition.id.as_str().into(),
        owner: OWNER,
        charges: u32::from(matches!(location, PersonLocation::OnMap { .. })),
        location,
        activations: 0,
        charge_grants: Default::default(),
    });
    id
}

fn standalone_person(
    sim: &mut Simulator,
    class: Class,
    plot: PlotId,
    movement: MovementPoints,
) -> u32 {
    add_person(
        sim,
        class,
        PersonLocation::OnMap {
            plot,
            movement,
            embarked: false,
        },
    )
}

fn culture_command(command: culture::Command) -> Command {
    Command::System(SystemCommand::Culture(command))
}

#[test]
fn disbanding_a_standalone_great_person_preserves_recruitment_without_activation() {
    let mut sim = fixture();
    let class = Class::Writer;
    let recruited = culture::candidate(&sim.game, class).unwrap().id.clone();
    culture::grant_person(&sim.rules, &mut sim.game, OWNER, class).unwrap();
    let person = 0;
    let (plot, _) = culture::person_position(&sim.game, person).unwrap();
    culture::move_person_to(&mut sim.game, person, plot, MovementPoints::ZERO);
    sim.execute(
        OWNER,
        culture_command(culture::Command::SleepPerson { person }),
    )
    .unwrap();
    let effects = &mut sim.game.systems.culture.people_effects;
    effects
        .person_movement_start
        .insert(person, MovementPoints::from_whole(5));
    effects.person_recovery_blocked.insert(person);

    let order = culture::Command::DisbandPerson { person };
    let command = culture_command(order.clone());
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let gold = sim.game.players.get(OWNER).unwrap().gold;
    let view = sim.player_view().unwrap();
    assert_eq!(view.culture_availability(&order), Some(Availability::Known));
    assert!(
        view.culture_options(DecisionScope::Person(person))
            .iter()
            .any(|choice| choice.command == order)
    );
    assert!(view.action_space().unwrap().contains(&command));
    assert!(view.allows(&command).unwrap());
    sim.execute(OWNER, command.clone()).unwrap();

    let culture = &sim.game.systems.culture;
    let record = &culture.people[person as usize];
    assert!(culture.claimed.contains(&recruited));
    assert_eq!(record.definition.as_str(), recruited);
    assert_eq!(record.owner, OWNER);
    assert_eq!(record.location, PersonLocation::Retired);
    assert_eq!(record.charges, 0);
    assert_eq!(record.activations, 0);
    assert!(culture.works.is_empty());
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold, gold);
    let effects = &culture.people_effects;
    assert!(!effects.person_waiting.contains_key(&person));
    assert!(!effects.person_damage.contains_key(&person));
    assert!(!effects.person_recovery_blocked.contains(&person));
    assert!(!effects.person_movement_start.contains_key(&person));
    assert!(culture::person_position(&sim.game, person).is_none());

    let snapshot = sim.snapshot_json().unwrap();
    let sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let view = sim.player_view().unwrap();
    assert!(view.culture_person_ids().any(|id| id == person));
    assert_eq!(view.culture_person_hp(person), None);
    assert!(
        !view
            .culture_scopes()
            .contains(&DecisionScope::Person(person))
    );
    assert!(!view.allows(&command).unwrap());
    assert!(sim.validate(OWNER, &command).is_err());
}

#[test]
fn disband_rejects_wounded_and_unowned_people_and_linked_prophets() {
    let mut sim = fixture();
    let wounded = standalone_person(&mut sim, Class::Scientist, PLOT, MovementPoints::ONE);
    let foreign = standalone_person(&mut sim, Class::Admiral, PLOT, MovementPoints::ONE);
    let off_map = standalone_person(
        &mut sim,
        Class::Scientist,
        PlotId(u32::MAX),
        MovementPoints::ONE,
    );
    sim.game.systems.culture.people[foreign as usize].owner = RIVAL;
    sim.game
        .systems
        .culture
        .people_effects
        .person_damage
        .insert(wounded, 1);
    let linked = sim.game.units.insert(Unit {
        owner: OWNER,
        kind: "great_prophet".into(),
        plot: PLOT,
        hp: 100,
        charges: 1,
        ..Unit::default()
    });
    sim.game.players.get_mut(OWNER).unwrap().units.push(linked);
    let prophet = add_person(&mut sim, Class::Prophet, PersonLocation::Unit(linked));
    let orders = [wounded, foreign, off_map, prophet, u32::MAX]
        .map(|person| culture_command(culture::Command::DisbandPerson { person }));
    let before = serde_json::to_value(&sim.game).unwrap();
    for command in orders
        .into_iter()
        .chain([Command::DisbandUnit { unit: linked }])
    {
        let view = sim.player_view().unwrap();
        assert!(!view.allows(&command).unwrap(), "{command:?}");
        assert!(
            !view.action_space().unwrap().contains(&command),
            "{command:?}"
        );
        assert!(sim.execute(OWNER, command.clone()).is_err(), "{command:?}");
    }
    assert_eq!(serde_json::to_value(&sim.game).unwrap(), before);
}

#[test]
fn great_person_disband_is_unavailable_in_authored_rules() {
    let mut sim = fixture();
    let person = standalone_person(&mut sim, Class::Engineer, PLOT, MovementPoints::ONE);
    std::sync::Arc::make_mut(&mut sim.rules).id = "authored".into();
    sim.game.ruleset_id = "authored".into();
    let command = culture_command(culture::Command::DisbandPerson { person });
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
    assert!(sim.validate(OWNER, &command).is_err());
}

#[test]
fn standalone_great_person_waiting_preserves_movement_and_round_recovery() {
    let mut sim = fixture();
    let other_plot = PlotId(1);
    for plot in [PLOT, other_plot] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.owner = None;
    }
    let held = standalone_person(&mut sim, Class::Scientist, PLOT, MovementPoints::ZERO);
    let sleeping = standalone_person(&mut sim, Class::Writer, other_plot, MovementPoints::ONE);
    for person in [held, sleeping] {
        sim.game
            .systems
            .culture
            .people_effects
            .person_damage
            .insert(person, 5);
    }
    let skip = culture::Command::SkipPerson { person: held };
    let sleep = culture::Command::SleepPerson { person: sleeping };
    let wake = culture::Command::WakePerson { person: held };
    let view = sim.player_view().unwrap();
    assert!(view.culture_scopes().contains(&DecisionScope::Person(held)));
    assert!(
        view.culture_options(DecisionScope::Person(held))
            .iter()
            .any(|choice| choice.command == skip)
    );
    assert!(
        view.action_space()
            .unwrap()
            .contains(&culture_command(skip.clone()))
    );
    assert!(!view.allows(&culture_command(wake.clone())).unwrap());

    sim.execute(OWNER, culture_command(skip.clone())).unwrap();
    sim.execute(OWNER, culture_command(sleep)).unwrap();
    assert_eq!(
        culture::person_position(&sim.game, held).unwrap().1,
        MovementPoints::ZERO
    );
    assert_eq!(
        culture::person_position(&sim.game, sleeping).unwrap().1,
        MovementPoints::ONE
    );
    let effects = &sim.game.systems.culture.people_effects;
    assert_eq!(effects.person_waiting[&held], PersonWaiting::Hold);
    assert_eq!(effects.person_waiting[&sleeping], PersonWaiting::Sleep);
    assert!(effects.person_recovery_blocked.is_empty());
    assert!(sim.validate(OWNER, &culture_command(skip)).is_err());

    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let wake = culture_command(wake);
    assert!(replay.player_view().unwrap().allows(&wake).unwrap());
    replay.execute(OWNER, wake).unwrap();
    assert_eq!(
        culture::person_position(&replay.game, held).unwrap().1,
        MovementPoints::ZERO
    );
    assert_eq!(
        replay.player_view().unwrap().culture_person_hp(held),
        Some(95)
    );
    assert!(
        !replay
            .game
            .systems
            .culture
            .people_effects
            .person_waiting
            .contains_key(&held)
    );
    replay
        .execute(
            OWNER,
            culture_command(culture::Command::SleepPerson { person: held }),
        )
        .unwrap();
    assert_eq!(
        culture::person_position(&replay.game, held).unwrap().1,
        MovementPoints::ZERO
    );

    super::owner_activation::next_activation(&mut sim, OWNER);
    let view = sim.player_view().unwrap();
    assert_eq!(view.culture_person_hp(held), Some(100));
    assert_eq!(view.culture_person_hp(sleeping), Some(100));
    let effects = &sim.game.systems.culture.people_effects;
    assert_eq!(effects.person_waiting.len(), 1);
    assert_eq!(effects.person_waiting[&sleeping], PersonWaiting::Sleep);
    assert!(
        !culture::person_position(&sim.game, sleeping)
            .unwrap()
            .1
            .is_empty()
    );
}

#[test]
fn standalone_waiting_and_linked_prophet_sleep_share_native_stacking() {
    let mut sim = fixture();
    let scientist = standalone_person(&mut sim, Class::Scientist, PLOT, MovementPoints::ONE);
    let admiral = standalone_person(&mut sim, Class::Admiral, PLOT, MovementPoints::ONE);
    let linked = sim.game.units.insert(Unit {
        owner: OWNER,
        kind: "great_prophet".into(),
        plot: PLOT,
        hp: 100,
        charges: 1,
        ..Unit::default()
    });
    sim.game.players.get_mut(OWNER).unwrap().units.push(linked);
    let prophet = add_person(&mut sim, Class::Prophet, PersonLocation::Unit(linked));

    for (command, allowed) in [
        (
            culture_command(culture::Command::SkipPerson { person: admiral }),
            true,
        ),
        (
            culture_command(culture::Command::SleepPerson { person: admiral }),
            true,
        ),
        (
            culture_command(culture::Command::SkipPerson { person: scientist }),
            false,
        ),
        (
            culture_command(culture::Command::SleepPerson { person: scientist }),
            false,
        ),
        (
            culture_command(culture::Command::SleepPerson { person: prophet }),
            false,
        ),
        (Command::SleepUnit { unit: linked }, false),
    ] {
        assert_eq!(
            sim.player_view().unwrap().allows(&command).unwrap(),
            allowed,
            "{command:?}"
        );
        assert_eq!(
            sim.validate(OWNER, &command).is_ok(),
            allowed,
            "{command:?}"
        );
    }
}

#[test]
fn manually_moving_a_sleeping_great_person_wakes_them() {
    let mut sim = fixture();
    let destination = sim.game.board.neighbors(PLOT)[0];
    for plot in [PLOT, destination] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.owner = None;
    }
    let scientist = standalone_person(
        &mut sim,
        Class::Scientist,
        PLOT,
        MovementPoints::from_whole(4),
    );
    for plot in [PLOT, destination] {
        let tile = sim.game.board.get(plot).unwrap().clone();
        let owner = sim.game.players.get_mut(OWNER).unwrap();
        owner.discovered.insert(plot);
        owner.visible.insert(plot);
        owner.known_plots.insert(plot, tile);
    }
    sim.execute(
        OWNER,
        culture_command(culture::Command::SleepPerson { person: scientist }),
    )
    .unwrap();
    let movement = culture_command(culture::Command::MovePerson {
        person: scientist,
        to: destination,
    });
    assert!(sim.player_view().unwrap().allows(&movement).unwrap());
    sim.execute(OWNER, movement).unwrap();
    assert_eq!(
        culture::person_position(&sim.game, scientist).unwrap().0,
        destination
    );
    assert!(
        !sim.game
            .systems
            .culture
            .people_effects
            .person_waiting
            .contains_key(&scientist)
    );
}

#[test]
fn transferring_a_waiting_great_person_wakes_them() {
    let mut sim = fixture();
    let destination = PlotId(1);
    let mut add_city = |plot| {
        let city = sim.game.cities.insert(City {
            owner: OWNER,
            founder: OWNER,
            plot,
            territory: [plot].into(),
            ..City::default()
        });
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.city = Some(city);
        tile.owner = Some(OWNER);
        tile.terrain = Terrain::Grassland;
        sim.game.players.get_mut(OWNER).unwrap().cities.push(city);
        city
    };
    add_city(PLOT);
    let city = add_city(destination);
    let scientist = standalone_person(&mut sim, Class::Scientist, PLOT, MovementPoints::ONE);
    sim.execute(
        OWNER,
        culture_command(culture::Command::SkipPerson { person: scientist }),
    )
    .unwrap();
    sim.execute(
        OWNER,
        culture_command(culture::Command::TransferPerson {
            person: scientist,
            city,
        }),
    )
    .unwrap();
    assert_eq!(
        culture::person_position(&sim.game, scientist),
        Some((destination, MovementPoints::ZERO))
    );
    assert!(
        !sim.game
            .systems
            .culture
            .people_effects
            .person_waiting
            .contains_key(&scientist)
    );
}

#[test]
fn owner_reads_live_standalone_great_person_hp() {
    let mut sim = fixture();
    let person = add_person(
        &mut sim,
        Class::Scientist,
        PersonLocation::OnMap {
            plot: PLOT,
            movement: MovementPoints::ONE,
            embarked: false,
        },
    );
    assert_eq!(
        sim.player_view().unwrap().culture_person_hp(person),
        Some(100)
    );

    sim.game
        .systems
        .culture
        .people_effects
        .person_damage
        .insert(person, 65);
    sim.game.phase = Phase::WorldCongress(VotingSession::Regular);
    assert_eq!(
        sim.player_view().unwrap().culture_person_hp(person),
        Some(35)
    );

    sim.game.active_player = RIVAL;
    sim.game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .visible
        .insert(PLOT);
    let rival_view = sim.player_view().unwrap();
    assert!(rival_view.is_visible(PLOT));
    assert_eq!(rival_view.culture_person_hp(person), None);

    sim.game.active_player = OWNER;
    sim.game.systems.culture.people[person as usize].location = PersonLocation::Retired;
    let unplaced = add_person(&mut sim, Class::Prophet, PersonLocation::Unplaced);
    let owner_view = sim.player_view().unwrap();
    assert_eq!(owner_view.culture_person_hp(person), None);
    assert_eq!(owner_view.culture_person_hp(unplaced), None);
    assert_eq!(owner_view.culture_person_hp(u32::MAX), None);
}

#[test]
fn owner_reads_great_prophet_hp_from_the_linked_unit() {
    let mut sim = fixture();
    let unit = sim.game.units.insert(Unit {
        owner: OWNER,
        kind: "great_prophet".into(),
        plot: PLOT,
        hp: 63,
        charges: 1,
        ..Unit::default()
    });
    let prophet = add_person(&mut sim, Class::Prophet, PersonLocation::Unit(unit));
    let view = sim.player_view().unwrap();
    assert_eq!(view.owned_unit(unit).unwrap().hp, 63);
    assert_eq!(view.culture_person_hp(prophet), Some(63));

    let observer = sim.game.units.insert(Unit {
        owner: RIVAL,
        kind: "warrior".into(),
        plot: PLOT,
        hp: 100,
        ..Unit::default()
    });
    sim.game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .units
        .push(observer);
    sim.game.active_player = RIVAL;
    refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(PLOT));
    assert_eq!(
        view.entity_knowledge()
            .unwrap()
            .units
            .current(unit)
            .unwrap()
            .hp,
        63
    );
    assert!(view.visible_foreign_great_people_at(PLOT).next().is_none());

    sim.game.active_player = OWNER;
    sim.game.units.get_mut(unit).unwrap().owner = RIVAL;
    assert_eq!(sim.player_view().unwrap().culture_person_hp(prophet), None);

    sim.game.units.remove(unit).unwrap();
    assert_eq!(sim.player_view().unwrap().culture_person_hp(prophet), None);
}

#[test]
fn rival_reads_foreign_great_person_identity_and_hp_only_in_current_sight() {
    let mut sim = fixture();
    let person = add_person(
        &mut sim,
        Class::Scientist,
        PersonLocation::OnMap {
            plot: PLOT,
            movement: MovementPoints::ONE,
            embarked: false,
        },
    );
    let definition = sim.game.systems.culture.people[person as usize]
        .definition
        .clone();
    let tile = sim.game.board.get(PLOT).unwrap().clone();
    let rival = sim.game.players.get_mut(RIVAL).unwrap();
    rival.visible.insert(PLOT);
    rival.discovered.insert(PLOT);
    rival.known_plots.insert(PLOT, tile);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .visible
        .insert(PLOT);
    assert!(
        sim.player_view()
            .unwrap()
            .visible_foreign_great_people_at(PLOT)
            .next()
            .is_none()
    );

    sim.game.active_player = RIVAL;
    sim.game
        .systems
        .culture
        .people_effects
        .person_damage
        .insert(person, 65);
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.visible_foreign_great_people_at(PLOT)
            .collect::<Vec<_>>(),
        [VisibleGreatPerson {
            id: person,
            owner: OWNER,
            definition: &definition,
            hp: 35,
        }]
    );

    sim.game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .visible
        .remove(&PLOT);
    let view = sim.player_view().unwrap();
    assert!(view.known_plot(PLOT).is_some());
    assert!(view.visible_foreign_great_people_at(PLOT).next().is_none());
}

#[test]
fn foreign_great_person_sightings_follow_movement_and_removal() {
    const DESTINATION: PlotId = PlotId(1);
    let mut sim = fixture();
    let person = add_person(
        &mut sim,
        Class::Admiral,
        PersonLocation::OnMap {
            plot: PLOT,
            movement: MovementPoints::ONE,
            embarked: false,
        },
    );
    sim.game.active_player = RIVAL;
    let rival = sim.game.players.get_mut(RIVAL).unwrap();
    rival.visible.insert(PLOT);
    rival.visible.remove(&DESTINATION);
    assert_eq!(
        sim.player_view()
            .unwrap()
            .visible_foreign_great_people_at(PLOT)
            .next()
            .map(|sighting| (sighting.id, sighting.hp)),
        Some((person, 100))
    );

    culture::move_person_to(&mut sim.game, person, DESTINATION, MovementPoints::ZERO);
    let view = sim.player_view().unwrap();
    assert!(view.visible_foreign_great_people_at(PLOT).next().is_none());
    assert!(
        view.visible_foreign_great_people_at(DESTINATION)
            .next()
            .is_none()
    );

    sim.game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .visible
        .insert(DESTINATION);
    assert_eq!(
        sim.player_view()
            .unwrap()
            .visible_foreign_great_people_at(DESTINATION)
            .next()
            .map(|sighting| sighting.id),
        Some(person)
    );

    sim.game.diplomacy.relation_mut(OWNER, RIVAL).at_war = true;
    culture::on_hostile_person_entry(&sim.rules, &mut sim.game, RIVAL, DESTINATION);
    assert_eq!(
        sim.game.systems.culture.people[person as usize].location,
        PersonLocation::Retired
    );
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(DESTINATION));
    assert!(
        view.visible_foreign_great_people_at(DESTINATION)
            .next()
            .is_none()
    );
}
