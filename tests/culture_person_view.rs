use c6_sim::{
    MovementPoints, Simulator,
    congress::VotingSession,
    content::stock_ruleset,
    culture::{self, Class, Person, PersonLocation},
    ids::{PlayerId, PlotId},
    model::{Phase, Unit},
    player_view::VisibleGreatPerson,
    setup::{GameConfig, new_game},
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
