use c6_sim::{
    MovementPoints, Simulator,
    air::{self, Base},
    content::stock_ruleset,
    culture::{self, Class},
    hex::Board,
    ids::{PlayerId, PlotId, UnitId},
    model::{City, District, Game, Plot, Unit},
    setup::{GameConfig, new_game},
    tactics::{self, EngineerWork},
};

const ATTACKER: PlayerId = PlayerId(0);
const DEFENDER: PlayerId = PlayerId(1);
const ATTACKER_CITY: PlotId = PlotId(65);
const DEFENDER_CITY: PlotId = PlotId(68);
const AIRSTRIP: PlotId = PlotId(67);

struct Fixture {
    sim: Simulator,
    bomber: UnitId,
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
        territory: [plot].into(),
        ..City::default()
    });
    let center = game.districts.insert(District {
        city,
        kind: "city_center".into(),
        plot,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(city);
    player.capital = Some(city);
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

#[test]
fn stock_airstrip_can_hold_a_parked_fighter_and_great_person() {
    let Fixture {
        sim,
        bomber,
        parked,
        person,
    } = Fixture::new();
    assert_eq!(sim.game.units.get(bomber).unwrap().plot, ATTACKER_CITY);
    assert_eq!(sim.game.units.get(parked).unwrap().plot, AIRSTRIP);
    assert!(culture::person_active(
        &sim.game,
        &sim.game.systems.culture.people[person as usize]
    ));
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
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(12, 12, false, Plot::default());
        game.units = Default::default();
        game.cities = Default::default();
        game.districts = Default::default();
        game.systems.air = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.cities.clear();
            player.visible.clear();
            player.known_plots.clear();
            player.known_cliff_edges.clear();
            player.met.extend([ATTACKER, DEFENDER]);
        }
        found_city(&mut game, ATTACKER, ATTACKER_CITY);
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
            parked,
            person,
        }
    }
}
