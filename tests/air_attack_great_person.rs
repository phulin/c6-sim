use c6_sim::model::DistrictKind;
#[path = "support/owner_activation.rs"]
mod owner_activation;

use c6_sim::{
    MovementPoints, Simulator,
    air::{self, Base, Command as AirCommand, Target},
    content::stock_ruleset,
    culture::{self, Class, PersonLocation, SiteHistorySource, SiteKind},
    hex::Board,
    ids::{PlayerId, PlotId, UnitId},
    model::{City, District, Game, Plot, Unit, VictoryConditions},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{self, EngineerWork},
};

const ATTACKER: PlayerId = PlayerId(0);
const DEFENDER: PlayerId = PlayerId(1);
const ATTACKER_CITY: PlotId = PlotId(65);
const SECOND_CITY: PlotId = PlotId(64);
const DEFENDER_CITY: PlotId = PlotId(68);
const AIRSTRIP: PlotId = PlotId(67);

struct Fixture {
    sim: Simulator,
    bomber: UnitId,
    second_bomber: UnitId,
    parked: UnitId,
    person: u32,
}

fn found_city(game: &mut Game, owner: PlayerId, plot: PlotId) {
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 4,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..City::default()
    });
    let center = game.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(city);
    player.capital.get_or_insert(city);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.city = Some(city);
    tile.district = Some(center);
}

fn insert_unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId, charges: u32) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        charges,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn strike(unit: UnitId, target: Target) -> c6_sim::Command {
    c6_sim::Command::System(SystemCommand::Air(AirCommand::Strike { unit, target }))
}

#[test]
fn stock_air_attack_reselects_and_damages_a_great_person_under_parked_aircraft() {
    let Fixture {
        mut sim,
        bomber,
        second_bomber,
        parked,
        person,
    } = Fixture::new();
    let selected = strike(bomber, Target::Plot(AIRSTRIP));
    let alias = strike(bomber, Target::Unit(parked));
    let view = sim.player_view().unwrap();
    assert!(view.allows(&selected).unwrap());
    assert!(!view.allows(&alias).unwrap());
    assert!(view.air_options(bomber).iter().any(|family| {
        matches!(&family.choices, c6_sim::action_space::ActionFamily::Air(commands)
            if commands.contains(&AirCommand::Strike { unit: bomber, target: Target::Plot(AIRSTRIP) }))
    }));

    let original_person = sim.game.systems.culture.people[person as usize].clone();
    let original_rng = sim.game.rng.clone();
    sim.execute(ATTACKER, selected).unwrap();
    assert_eq!(sim.game.rng, original_rng);
    let actor = sim.game.units.get(bomber).unwrap();
    assert_eq!(actor.hp, 100);
    assert!(actor.movement.is_empty());
    assert_eq!(actor.attacks_remaining, 0);
    assert_eq!(actor.experience, 0);
    assert_eq!(sim.game.units.get(parked).unwrap().hp, 100);
    assert_eq!(
        sim.game.systems.culture.people_effects.person_damage[&person],
        65
    );
    let survivor = &sim.game.systems.culture.people[person as usize];
    assert_eq!(survivor.definition, original_person.definition);
    assert_eq!(survivor.location, original_person.location);
    assert_eq!(survivor.charges, original_person.charges);
    assert!(
        sim.game
            .systems
            .culture
            .stock_site_history
            .iter()
            .any(|(plot, history)| {
                *plot == AIRSTRIP
                    && history.source
                        == SiteHistorySource::Battle {
                            kind: SiteKind::Antiquity,
                            participants: [ATTACKER, DEFENDER],
                        }
            })
    );
    assert!(
        !sim.game
            .board
            .get(AIRSTRIP)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );

    let saved = serde_json::to_vec(&sim.game).unwrap();
    sim.game = serde_json::from_slice(&saved).unwrap();
    sim.execute(ATTACKER, strike(second_bomber, Target::Plot(AIRSTRIP)))
        .unwrap();
    assert_eq!(sim.game.rng, original_rng);
    let lost = &sim.game.systems.culture.people[person as usize];
    assert_eq!(lost.definition, original_person.definition);
    assert_eq!(lost.owner, DEFENDER);
    assert_eq!(lost.location, PersonLocation::Retired);
    assert_eq!(lost.charges, 0);
    assert_eq!(lost.activations, original_person.activations);
    assert!(
        sim.game
            .systems
            .culture
            .claimed
            .contains(lost.definition.as_str())
    );
    assert!(
        !sim.game
            .systems
            .culture
            .people_effects
            .person_damage
            .contains_key(&person)
    );
    assert_eq!(sim.game.units.get(parked).unwrap().hp, 100);
}

#[test]
fn stock_air_attack_still_rejects_a_great_person_as_the_checked_defender() {
    let Fixture {
        mut sim,
        bomber,
        parked,
        person,
        ..
    } = Fixture::new();
    let city = sim.game.players.get(DEFENDER).unwrap().capital.unwrap();
    let rebase = AirCommand::Rebase {
        unit: parked,
        base: Base::City(city),
    };
    air::validate(&sim.rules, &sim.game, DEFENDER, &rebase).unwrap();
    air::apply(&sim.rules, &mut sim.game, DEFENDER, rebase);
    assert_eq!(sim.game.units.get(parked).unwrap().plot, DEFENDER_CITY);
    assert_eq!(
        culture::person_position(&sim.game, person).unwrap().0,
        AIRSTRIP
    );
    let command = strike(bomber, Target::Plot(AIRSTRIP));
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ATTACKER, command).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn stock_air_attack_great_person_damage_heals_on_round_close() {
    let Fixture {
        mut sim,
        bomber,
        person,
        ..
    } = Fixture::new();
    sim.execute(ATTACKER, strike(bomber, Target::Plot(AIRSTRIP)))
        .unwrap();
    assert_eq!(
        sim.game.systems.culture.people_effects.person_damage[&person],
        65
    );
    owner_activation::next_activation(&mut sim, ATTACKER);
    assert_eq!(
        culture::person_position(&sim.game, person).map(|(plot, _)| plot),
        Some(AIRSTRIP)
    );
    assert_eq!(
        sim.game
            .systems
            .culture
            .people_effects
            .person_damage
            .get(&person),
        Some(&55)
    );
}

impl Fixture {
    fn new() -> Self {
        let rules = stock_ruleset();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                victory_conditions: VictoryConditions::from_enabled([]),
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(12, 12, false, Plot::default());
        game.units = Default::default();
        game.cities = Default::default();
        game.districts = Default::default();
        game.systems.air = Default::default();
        game.systems.geography = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.cities.clear();
            player.visible.clear();
            player.known_plots.clear();
            player.known_cliff_edges.clear();
            player.met.extend([ATTACKER, DEFENDER]);
        }
        found_city(&mut game, ATTACKER, ATTACKER_CITY);
        found_city(&mut game, ATTACKER, SECOND_CITY);
        found_city(&mut game, DEFENDER, DEFENDER_CITY);

        let engineer = insert_unit(&mut game, DEFENDER, "military_engineer", AIRSTRIP, 1);
        game.players
            .get_mut(DEFENDER)
            .unwrap()
            .technologies
            .extend(["siege_tactics".into(), "flight".into()]);
        let build_airstrip = tactics::Command::Engineer {
            unit: engineer,
            work: EngineerWork::Airstrip,
        };
        tactics::validate(&rules, &game, DEFENDER, &build_airstrip).unwrap();
        tactics::apply(&rules, &mut game, DEFENDER, build_airstrip);
        assert!(!game.units.contains(engineer));

        let bomber = insert_unit(&mut game, ATTACKER, "bomber", ATTACKER_CITY, 0);
        let second_bomber = insert_unit(&mut game, ATTACKER, "bomber", SECOND_CITY, 0);
        let parked = insert_unit(&mut game, DEFENDER, "fighter", AIRSTRIP, 0);
        air::reconcile(&rules, &mut game);
        let base = &game.systems.air.aircraft[&parked];
        assert_eq!(base.base, Base::Airstrip(AIRSTRIP));
        assert_eq!(base.patrol, None);

        c6_sim::visibility::refresh_visibility(&rules, &mut game);
        let person = game.systems.culture.people.len() as u32;
        culture::grant_person(&rules, &mut game, DEFENDER, Class::Scientist).unwrap();
        let move_person = culture::Command::MovePerson {
            person,
            to: AIRSTRIP,
        };
        culture::validate(&rules, &game, DEFENDER, &move_person).unwrap();
        culture::apply(&rules, &mut game, DEFENDER, move_person);
        assert_eq!(culture::person_position(&game, person).unwrap().0, AIRSTRIP);

        game.diplomacy.relation_mut(ATTACKER, DEFENDER).at_war = true;
        c6_sim::visibility::refresh_visibility(&rules, &mut game);
        assert!(
            game.players
                .get(ATTACKER)
                .unwrap()
                .visible
                .contains(&AIRSTRIP)
        );
        Self {
            sim: Simulator {
                rules: rules.into(),
                game,
            },
            bomber,
            second_bomber,
            parked,
            person,
        }
    }
}
