use c6_sim::{
    MovementPoints, Simulator,
    congress::VotingSession,
    content::stock_ruleset,
    culture::{self, Class, Person, PersonLocation},
    ids::{PlayerId, PlotId},
    model::{Phase, Unit},
    setup::{GameConfig, new_game},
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

    sim.game.units.get_mut(unit).unwrap().owner = RIVAL;
    assert_eq!(sim.player_view().unwrap().culture_person_hp(prophet), None);

    sim.game.units.remove(unit).unwrap();
    assert_eq!(sim.player_view().unwrap().culture_person_hp(prophet), None);
}
