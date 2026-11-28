//! Public-description simulator behavior, not native Civ VI parity.
use c6_sim::model::DistrictKind;
use c6_sim::{
    MovementPoints, Simulator,
    civilization::{self, ContentKind, UniqueContent},
    engine,
    hex::Board,
    ids::*,
    model::*,
    production::{self, ConstructionStatus},
    query,
    rules::Ruleset,
    setup::{self, GameConfig},
    systems::SystemCommand,
    trade,
};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

const ACTOR: PlayerId = PlayerId(0);

fn fixture() -> (Ruleset, Game, Vec<CityId>, DistrictId) {
    let mut rules = Ruleset::stock();
    let mut game = setup::new_game_with_roster(
        &rules,
        GameConfig {
            width: 12,
            height: 8,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
        &[
            civilization::CivilizationSelection {
                civilization: "phoenicia".into(),
                leader: "dido".into(),
            },
            civilization::CivilizationSelection {
                civilization: "rome".into(),
                leader: "trajan".into(),
            },
        ],
    )
    .unwrap();
    game.board = Board::new(12, 8, false, Plot::default());
    for id in game.units.ids().collect::<Vec<_>>() {
        game.units.remove(id);
    }
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.civics.insert("foreign_trade".into());
    }
    game.players.get_mut(ACTOR).unwrap().civics.extend([
        "state_workforce".into(),
        "political_philosophy".into(),
        "democracy".into(),
    ]);
    let mut cities = Vec::new();
    for plot in [
        PlotId(13),
        PlotId(17),
        PlotId(21),
        PlotId(49),
        PlotId(53),
        PlotId(57),
        PlotId(85),
    ] {
        let city = game.cities.insert(City {
            owner: ACTOR,
            founder: ACTOR,
            plot,
            population: 6,
            hp: 200,
            loyalty: 100,
            territory: [plot].into(),
            ..Default::default()
        });
        let center = game.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(center);
        let tile = game.board.get_mut(plot).unwrap();
        tile.city = Some(city);
        tile.owner = Some(ACTOR);
        tile.district = Some(center);
        game.players.get_mut(ACTOR).unwrap().cities.push(city);
        cities.push(city);
    }
    let player = game.players.get_mut(ACTOR).unwrap();
    player.capital = Some(cities[0]);
    player.government = "democracy".into();
    player.government_history = c6_sim::government::initial_history(&player.government);
    player.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&rules, &player.government);
    configuration_fixture::repair_state(&mut rules, &mut game, ACTOR);
    let plaza_plot = PlotId(14);
    game.cities
        .get_mut(cities[0])
        .unwrap()
        .territory
        .insert(plaza_plot);
    game.board.get_mut(plaza_plot).unwrap().owner = Some(ACTOR);
    production::select(
        &rules,
        &mut game,
        cities[0],
        Production::District {
            kind: DistrictKind::GovernmentPlaza,
            plot: plaza_plot,
            layout: Default::default(),
        },
    )
    .unwrap();
    let plaza = game.board.get(plaza_plot).unwrap().district.unwrap();
    let known: Vec<_> = game
        .board
        .ids()
        .map(|id| (id, game.board.get(id).unwrap().clone()))
        .collect();
    let p = game.players.get_mut(ACTOR).unwrap();
    p.discovered.extend(known.iter().map(|(id, _)| *id));
    p.visible.extend(known.iter().map(|(id, _)| *id));
    p.known_plots.extend(known);
    (rules, game, cities, plaza)
}

fn trader(game: &mut Game, city: CityId) -> UnitId {
    let id = game.units.insert(Unit {
        owner: ACTOR,
        kind: "trader".into(),
        plot: game.cities.get(city).unwrap().plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.players.get_mut(ACTOR).unwrap().units.push(id);
    id
}

fn command(trader: UnitId, destination: CityId) -> trade::Command {
    trade::Command::Establish {
        trader,
        destination,
    }
}

fn admission(rules: &Ruleset, game: &Game, cmd: &trade::Command, allowed: bool) {
    assert_eq!(trade::validate(rules, game, ACTOR, cmd).is_ok(), allowed);
    let trade::Command::Establish { trader, .. } = *cmd else {
        panic!("expected a Trade Route establishment order");
    };
    let sim = Simulator {
        rules: rules.clone().into(),
        game: game.clone(),
    };
    let view = sim.player_view().unwrap();
    assert_eq!(view.trade_options(trader).contains(cmd), allowed);
    assert_eq!(
        view.allows(&engine::Command::System(SystemCommand::Trade(cmd.clone())))
            .unwrap(),
        allowed
    );
}

fn finish(rules: &Ruleset, game: &mut Game, city: CityId) {
    let item = game.cities.get(city).unwrap().production.clone().unwrap();
    let cost = query::production_cost_in_city(rules, game, city, &item).unwrap();
    production::add(rules, game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        rules,
        game,
        city,
        &mut Vec::new()
    ));
}

#[test]
fn actual_routes_unlock_only_after_plaza_and_each_building_completion() {
    let (rules, mut game, cities, plaza) = fixture();
    let first = trader(&mut game, cities[0]);
    let first_cmd = command(first, cities[1]);
    admission(&rules, &game, &first_cmd, true);
    trade::apply(&rules, &mut game, ACTOR, first_cmd);
    let second = trader(&mut game, cities[0]);
    let second_cmd = command(second, cities[2]);
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 1);
    admission(&rules, &game, &second_cmd, false);
    assert!(!engine::complete_city_production(
        &rules,
        &mut game,
        cities[0],
        &mut Vec::new()
    ));
    admission(&rules, &game, &second_cmd, false);
    finish(&rules, &mut game, cities[0]);
    assert_eq!(
        game.districts.get(plaza).unwrap().construction,
        ConstructionStatus::Complete
    );
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 2);
    admission(&rules, &game, &second_cmd, true);
    trade::apply(&rules, &mut game, ACTOR, second_cmd);
    for (index, building) in ["ancestral_hall", "foreign_ministry", "royal_society"]
        .into_iter()
        .enumerate()
    {
        let unit = trader(&mut game, cities[0]);
        let cmd = command(unit, cities[index + 3]);
        admission(&rules, &game, &cmd, false);
        production::select(
            &rules,
            &mut game,
            cities[0],
            Production::Building(building.into()),
        )
        .unwrap();
        admission(&rules, &game, &cmd, false);
        finish(&rules, &mut game, cities[0]);
        assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 3 + index);
        admission(&rules, &game, &cmd, true);
        let mut replay: Game =
            serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        let rng = serde_json::to_value(&game.rng).unwrap();
        admission(&rules, &replay, &cmd, true);
        trade::apply(&rules, &mut replay, ACTOR, cmd.clone());
        trade::apply(&rules, &mut game, ACTOR, cmd);
        assert_eq!(
            serde_json::to_value(&replay).unwrap(),
            serde_json::to_value(&game).unwrap()
        );
        assert_eq!(serde_json::to_value(&game.rng).unwrap(), rng);
    }
    let ongoing = serde_json::to_value(&game.trade_routes).unwrap();
    game.players.get_mut(ACTOR).unwrap().leader = "trajan".into();
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 1);
    assert_eq!(serde_json::to_value(&game.trade_routes).unwrap(), ongoing);
    let idle = trader(&mut game, cities[0]);
    admission(&rules, &game, &command(idle, cities[6]), false);
    // Existing cancellation returns the same Trader and never changes capacity.
    let route = game.trade_routes.ids().next().unwrap();
    let unit = game.trade_routes.get(route).unwrap().trader;
    trade::cancel(&mut game, route);
    assert!(!trade::is_active_trader(&game, unit));
    assert_eq!(
        game.units.get(unit).unwrap().plot,
        game.cities.get(cities[0]).unwrap().plot
    );
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 1);
}

#[test]
fn lifecycle_profile_uses_current_owner_installed_definitions_and_no_rng() {
    let (mut rules, mut game, cities, plaza) = fixture();
    finish(&rules, &mut game, cities[0]);
    let custom = UniqueContent {
        constructible: true,
        kind: ContentKind::District,
        civilization: None,
        leader: None,
        replaces: Some(DistrictKind::GovernmentPlaza.as_str().into()),
    };
    rules
        .unique_content
        .insert(DistrictKind::Aerodrome.as_str().into(), custom);
    rules.districts.insert(
        DistrictKind::Aerodrome,
        rules.districts[DistrictKind::GovernmentPlaza].clone(),
    );
    let mut building = rules.buildings["ancestral_hall"].clone();
    building.district = DistrictKind::Aerodrome;
    rules.buildings.insert("custom_hall".into(), building);
    let d = game.districts.get_mut(plaza).unwrap();
    d.kind = DistrictKind::Aerodrome;
    d.buildings.extend([
        "ancestral_hall".into(),
        "custom_hall".into(),
        "library".into(),
        "unknown".into(),
    ]);
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 4);
    // Installed buildings retain completion capacity through either pillage flag.
    let d = game.districts.get_mut(plaza).unwrap();
    d.buildings.set_pillaged("custom_hall", true);
    d.pillaged = true;
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 4);
    let encoded = serde_json::to_string(&game).unwrap();
    let replay: Game = serde_json::from_str(&encoded).unwrap();
    let rng = serde_json::to_value(&game.rng).unwrap();
    assert_eq!(query::trade_capacity(&rules, &replay, ACTOR), 4);
    assert_eq!(serde_json::to_value(&replay.rng).unwrap(), rng);
    for _ in 0..3 {
        assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 4);
    }
    assert_eq!(serde_json::to_value(&game.rng).unwrap(), rng);
    let d = game.districts.get_mut(plaza).unwrap();
    d.pillaged = false;
    d.buildings.set_pillaged("custom_hall", false);
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 4);
    // A city ownership change destroys the physical Plaza and all its buildings.
    engine::transfer_city(&rules, &mut game, cities[0], PlayerId(1)).unwrap();
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 1);
    assert_eq!(query::trade_capacity(&rules, &game, PlayerId(1)), 1);
    game.players.get_mut(PlayerId(1)).unwrap().leader = "dido".into();
    assert_eq!(query::trade_capacity(&rules, &game, PlayerId(1)), 1);
    assert!(!game.districts.contains(plaza));
    engine::transfer_city(&rules, &mut game, cities[0], ACTOR).unwrap();
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 1);
}

#[test]
fn extra_capacity_preserves_duplicate_destination_origin_and_trader_constraints() {
    let (rules, mut game, cities, _) = fixture();
    finish(&rules, &mut game, cities[0]);
    let unit = trader(&mut game, cities[0]);
    let cmd = command(unit, cities[1]);
    trade::apply(&rules, &mut game, ACTOR, cmd.clone());
    admission(&rules, &game, &cmd, false); // active Trader
    let idle = trader(&mut game, cities[0]);
    admission(&rules, &game, &command(idle, cities[1]), false); // duplicate pair
    admission(&rules, &game, &command(idle, cities[0]), false); // same endpoint
    let fresh = command(idle, cities[2]);
    admission(&rules, &game, &fresh, true);
    game.units.get_mut(idle).unwrap().movement = MovementPoints::ZERO;
    admission(&rules, &game, &fresh, false);
    game.units.get_mut(idle).unwrap().movement = MovementPoints::from_whole(2);
    game.units.get_mut(idle).unwrap().owner = PlayerId(1);
    admission(&rules, &game, &fresh, false);
}
