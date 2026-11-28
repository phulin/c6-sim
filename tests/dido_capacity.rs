//! Public-description simulator behavior, not native Civ VI parity.
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::LeaderKind;
use c6_sim::research::membership::CivicId;
use c6_sim::{
    civilization::{self, UniqueDistrict},
    engine,
    hex::Board,
    ids::*,
    model::*,
    production::{self},
    query,
    rules::Ruleset,
    setup::{self, GameConfig},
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
                civilization: CivilizationKind::Phoenicia,
                leader: LeaderKind::Dido,
            },
            civilization::CivilizationSelection {
                civilization: CivilizationKind::Rome,
                leader: LeaderKind::Trajan,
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
        p.civics.insert(CivicId::ForeignTrade);
    }
    game.players.get_mut(ACTOR).unwrap().civics.extend([
        CivicId::StateWorkforce,
        CivicId::PoliticalPhilosophy,
        CivicId::Democracy,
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
    player.government = Some(GovernmentKind::Democracy);
    player.government_history = c6_sim::government::initial_history(player.government);
    player.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&rules, player.government);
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
fn lifecycle_profile_uses_current_owner_installed_definitions_and_no_rng() {
    let (mut rules, mut game, cities, plaza) = fixture();
    finish(&rules, &mut game, cities[0]);
    let custom = UniqueDistrict {
        constructible: true,
        civilization: None,
        leader: None,
        replaces: Some(DistrictKind::GovernmentPlaza),
    };
    rules
        .unique_districts
        .insert(DistrictKind::Aerodrome, custom);
    rules.districts.insert(
        DistrictKind::Aerodrome,
        rules.districts[DistrictKind::GovernmentPlaza].clone(),
    );
    let mut building = rules.buildings[BuildingKind::AncestralHall].clone();
    building.district = DistrictKind::Aerodrome;
    rules.buildings.insert(BuildingKind::Granary, building);
    let d = game.districts.get_mut(plaza).unwrap();
    d.kind = DistrictKind::Aerodrome;
    d.buildings.extend([
        BuildingKind::AncestralHall,
        BuildingKind::Granary,
        BuildingKind::Library,
        BuildingKind::Palace,
    ]);
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 4);
    // Installed buildings retain completion capacity through either pillage flag.
    let d = game.districts.get_mut(plaza).unwrap();
    d.buildings.set_pillaged(BuildingKind::Granary, true);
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
    d.buildings.set_pillaged(BuildingKind::Granary, false);
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 4);
    // A city ownership change destroys the physical Plaza and all its buildings.
    engine::transfer_city(&rules, &mut game, cities[0], PlayerId(1)).unwrap();
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 1);
    assert_eq!(query::trade_capacity(&rules, &game, PlayerId(1)), 1);
    game.players.get_mut(PlayerId(1)).unwrap().leader = Some(LeaderKind::Dido);
    assert_eq!(query::trade_capacity(&rules, &game, PlayerId(1)), 1);
    assert!(!game.districts.contains(plaza));
    engine::transfer_city(&rules, &mut game, cities[0], ACTOR).unwrap();
    assert_eq!(query::trade_capacity(&rules, &game, ACTOR), 1);
}
