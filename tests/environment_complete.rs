use c6_sim::city_economy::FoodBank;
use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/owner_activation.rs"]
mod owner_activation;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    Command as EngineCommand, Simulator,
    action_space::ActionFamily,
    environment::*,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    yields::Yields,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, PlayerId, CityId, DistrictId) {
    let rules = Ruleset::stock();
    let mut g = new_game(&rules, GameConfig::default()).unwrap();
    let p = g.active_player;
    let plot = PlotId(0);
    *g.board.get_mut(plot).unwrap() = Plot {
        owner: Some(p),
        river: true,
        ..Default::default()
    };
    let c = g.cities.insert(City {
        owner: p,
        founder: p,
        plot,
        population: 6,
        hp: 200,
        food: FoodBank::from_hundredths(1000),
        territory: [plot].into(),
        ..Default::default()
    });
    g.board.get_mut(plot).unwrap().city = Some(c);
    g.players.get_mut(p).unwrap().cities.push(c);
    g.players.get_mut(p).unwrap().capital = Some(c);
    let d = g.districts.insert(District {
        city: c,
        kind: DistrictKind::IndustrialZone,
        plot,
        buildings: [
            "factory".into(),
            "coal_power_plant".into(),
            "research_lab".into(),
        ]
        .into(),
        ..Default::default()
    });
    g.cities.get_mut(c).unwrap().districts.push(d);
    g.board.get_mut(plot).unwrap().district = Some(d);
    refresh_city_power(&rules, &mut g, c);
    (rules, g, p, c, d)
}

fn add_power_test_district(
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
    building: Option<&str>,
) -> DistrictId {
    let district = game.districts.insert(District {
        city,
        plot,
        kind,
        buildings: building.into_iter().map(str::to_owned).collect(),
        ..District::default()
    });
    let c = game.cities.get_mut(city).unwrap();
    c.districts.push(district);
    c.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.district = Some(district);
    tile.owner = Some(c.owner);
    district
}

#[test]
fn coal_plant_copies_its_operating_hosts_live_adjacency() {
    use c6_sim::{
        modifier::{DistrictAdjacencyYieldCopy, Operation, Value, YieldChannel},
        production::ConstructionStatus,
        query::{city_yields, district_adjacency},
        rules::BuildingDef,
    };

    let (mut rules, mut game, owner, city, original) = fixture();
    // Isolate adjacency from the additional citizen slot supplied by the plant.
    rules
        .buildings
        .get_mut("coal_power_plant")
        .unwrap()
        .specialist_slots = 0;
    let center = game.districts.get_mut(original).unwrap();
    center.kind = DistrictKind::CityCenter;
    center.buildings = Default::default();
    let state = game.cities.get_mut(city).unwrap();
    state.loyalty = 100;
    state.amenities_bonus = 3;
    let plot = PlotId(4);
    let nearby = game.board.neighbors(plot);
    for tile in std::iter::once(plot).chain(nearby.iter().copied()) {
        *game.board.get_mut(tile).unwrap() = Plot::default();
    }
    let industry =
        add_power_test_district(&mut game, city, plot, DistrictKind::IndustrialZone, None);
    game.board.get_mut(nearby[0]).unwrap().improvement = Some(Improvement {
        kind: "quarry".into(),
        pillaged: false,
    });
    add_power_test_district(
        &mut game,
        city,
        nearby[1],
        DistrictKind::CommercialHub,
        None,
    );
    add_power_test_district(
        &mut game,
        city,
        PlotId(1),
        DistrictKind::Campus,
        Some("research_lab"),
    );
    refresh_city_power(&rules, &mut game, city);

    assert_eq!(
        district_adjacency(&rules, &game, plot, DistrictKind::IndustrialZone).production,
        100
    );
    let baseline = city_yields(&rules, &game, city);
    assert_eq!(city_yield_adjustment(&rules, &game, city), Yields::ZERO);
    game.districts
        .get_mut(industry)
        .unwrap()
        .buildings
        .install("coal_power_plant".into());
    assert_eq!(effective_power(&rules, &game, city).supplied, 0);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 100);
    assert_eq!(
        city_yields(&rules, &game, city).production - baseline.production,
        100
    );

    let player = game.players.get_mut(owner).unwrap();
    player.civilization = "germany".into();
    player.leader = (&rules.civilizations["germany"].default_leader).into();
    player.civics.insert("guilds".into());
    player.policies.insert("craftsmen".into());
    game.districts.get_mut(industry).unwrap().kind = DistrictKind::Hansa;
    assert_eq!(
        district_adjacency(&rules, &game, plot, DistrictKind::Hansa).production,
        400
    );
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 400);

    game.districts
        .get_mut(industry)
        .unwrap()
        .buildings
        .set_pillaged("coal_power_plant", true);
    assert_eq!(city_yield_adjustment(&rules, &game, city), Yields::ZERO);
    let host = game.districts.get_mut(industry).unwrap();
    host.buildings.set_pillaged("coal_power_plant", false);
    host.pillaged = true;
    assert_eq!(city_yield_adjustment(&rules, &game, city), Yields::ZERO);
    let host = game.districts.get_mut(industry).unwrap();
    host.pillaged = false;
    host.construction = ConstructionStatus::Placed;
    assert_eq!(city_yield_adjustment(&rules, &game, city), Yields::ZERO);
    game.districts.get_mut(industry).unwrap().construction = ConstructionStatus::Complete;

    let other = game
        .players
        .iter()
        .find_map(|(id, player)| (id != owner && player.kind == PlayerKind::Major).then_some(id))
        .unwrap();
    c6_sim::engine::transfer_city(&rules, &mut game, city, other).unwrap();
    assert_eq!(
        game.districts.get(industry).unwrap().kind,
        DistrictKind::IndustrialZone
    );
    refresh_city_power(&rules, &mut game, city);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 100);

    let authored = &mut rules
        .buildings
        .get_mut("coal_power_plant")
        .unwrap()
        .modifier_rules[0];
    authored.operations = vec![Operation::Add(Value::DistrictAdjacencyYieldCopy(
        DistrictAdjacencyYieldCopy {
            source: YieldChannel::Production,
            target: YieldChannel::Science,
        },
    ))];
    let bonus = city_yield_adjustment(&rules, &game, city);
    assert_eq!((bonus.production, bonus.science), (0, 100));

    let mut legacy = serde_json::to_value(&rules.buildings["coal_power_plant"]).unwrap();
    legacy.as_object_mut().unwrap().remove("modifier_rules");
    let legacy: BuildingDef = serde_json::from_value(legacy).unwrap();
    rules.buildings.insert("coal_power_plant".into(), legacy);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 100);

    game.players
        .get_mut(other)
        .unwrap()
        .resources
        .insert("coal".into(), 1);
    on_player_turn(&rules, &mut game, other);
    assert!(effective_power(&rules, &game, city).is_powered());
    let bonus = city_yield_adjustment(&rules, &game, city);
    assert_eq!((bonus.production, bonus.science), (100, 500));
}

#[test]
fn coal_plant_adjacency_offsets_competing_regional_plant_production() {
    let (mut rules, mut game, owner, city, industry) = fixture();
    let city_plot = game.cities.get(city).unwrap().plot;
    *game.board.get_mut(city_plot).unwrap() = Plot {
        city: Some(city),
        district: Some(industry),
        owner: Some(owner),
        ..Plot::default()
    };
    game.districts.get_mut(industry).unwrap().buildings = Default::default();
    let neighbors = game.board.neighbors(city_plot);
    for &plot in &neighbors {
        *game.board.get_mut(plot).unwrap() = Plot::default();
    }
    add_power_test_district(&mut game, city, neighbors[0], DistrictKind::Aqueduct, None);
    let source = game.cities.insert(City {
        owner,
        plot: neighbors[1],
        ..City::default()
    });
    add_power_test_district(
        &mut game,
        source,
        neighbors[1],
        DistrictKind::IndustrialZone,
        Some("oil_power_plant"),
    );
    assert_eq!(regional_yields(&rules, &game, city).production, 300);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 300);

    let copy = rules.buildings["coal_power_plant"].modifier_rules[0].clone();
    rules
        .buildings
        .get_mut("workshop")
        .unwrap()
        .modifier_rules
        .push(copy);
    game.districts
        .get_mut(industry)
        .unwrap()
        .buildings
        .install("workshop".into());
    assert_eq!(regional_yields(&rules, &game, city).production, 300);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 600);

    game.districts
        .get_mut(industry)
        .unwrap()
        .buildings
        .install("coal_power_plant".into());
    let adjacency =
        c6_sim::query::district_adjacency(&rules, &game, city_plot, DistrictKind::IndustrialZone)
            .production;
    assert_eq!(adjacency, 300);
    assert_eq!(regional_yields(&rules, &game, city).production, 0);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 600);

    game.districts.get_mut(industry).unwrap().pillaged = true;
    assert_eq!(regional_yields(&rules, &game, city).production, 300);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 300);
    game.districts.get_mut(industry).unwrap().pillaged = false;

    game.cities
        .get_mut(city)
        .unwrap()
        .districts
        .retain(|&id| id != industry);
    assert_eq!(regional_yields(&rules, &game, city).production, 300);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 300);
}

#[test]
fn coal_plant_bonus_requires_an_additive_host_adjacency_rule() {
    use c6_sim::{
        modifier::{
            DistrictAdjacencyYieldCopy, Operation, RecipientCondition, RecipientKind, Rule, Value,
            YieldChannel,
        },
        validation::validate_game,
    };

    let rules = Ruleset::stock();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let copy = Value::DistrictAdjacencyYieldCopy(DistrictAdjacencyYieldCopy {
        source: YieldChannel::Production,
        target: YieldChannel::Production,
    });
    let stock = Rule {
        recipient: RecipientKind::City,
        conditions: vec![RecipientCondition::SameCity],
        operations: vec![Operation::Add(copy)],
    };
    assert_eq!(
        rules.buildings["coal_power_plant"].modifier_rules,
        std::slice::from_ref(&stock)
    );
    let authored = serde_json::to_string(&rules).unwrap();
    validate_game(&serde_json::from_str(&authored).unwrap(), &game).unwrap();

    for rule in [
        Rule {
            recipient: RecipientKind::District,
            ..stock.clone()
        },
        Rule {
            conditions: vec![],
            ..stock.clone()
        },
        Rule {
            conditions: vec![
                RecipientCondition::SameCity,
                RecipientCondition::SourceCityPowered,
            ],
            ..stock.clone()
        },
        Rule {
            operations: vec![Operation::AddPercent(copy)],
            ..stock.clone()
        },
        Rule {
            operations: vec![Operation::Add(Value::Production(100)), Operation::Add(copy)],
            ..stock.clone()
        },
    ] {
        let mut invalid = rules.clone();
        invalid
            .buildings
            .get_mut("coal_power_plant")
            .unwrap()
            .modifier_rules = vec![rule];
        assert!(
            validate_game(&invalid, &game)
                .unwrap_err()
                .contains("invalid building modifier: coal_power_plant: host district adjacency")
        );
    }
}

#[test]
fn stock_powered_building_yields_and_loads_match_the_installed_rules() {
    use c6_sim::modifier::{Operation::Add, RecipientCondition::*, RecipientKind, Rule, Value::*};

    let rules = Ruleset::stock();
    for (key, load, bonus) in [
        ("research_lab", 3, Some(Science(500))),
        ("broadcast_center", 3, Some(Culture(400))),
        ("film_studio", 3, Some(Culture(400))),
        ("stock_exchange", 3, Some(Gold(700))),
        ("food_market", 1, Some(Food(200))),
        ("shopping_mall", 1, Some(Gold(200))),
        ("airport", 1, Some(Production(200))),
        ("factory", 2, Some(Production(300))),
        ("electronics_factory", 2, Some(Production(500))),
        ("stadium", 2, None),
        ("aquatic_center", 2, None),
    ] {
        let definition = &rules.buildings[key];
        assert_eq!(definition.power_load, Some(load), "{key}");
        let expected = bonus.map(|value| Rule {
            recipient: RecipientKind::City,
            conditions: vec![SameOwner, SameCity, SourceCityPowered],
            operations: vec![Add(value)],
        });
        assert_eq!(
            definition
                .modifier_rules
                .iter()
                .filter(|rule| rule.conditions.contains(&SameCity)
                    && rule.conditions.contains(&SourceCityPowered)
                    && rule.conditions.contains(&SameOwner))
                .collect::<Vec<_>>(),
            expected.iter().collect::<Vec<_>>(),
            "{key}",
        );
    }
}

#[test]
fn local_powered_yields_track_the_installed_building_and_full_demand() {
    use c6_sim::{
        modifier::{Operation, RecipientCondition, Value, city_building_modifiers},
        rules::BuildingDef,
    };

    let (mut rules, mut game, actor, city, industrial_zone) = fixture();
    let buildings = &mut game.districts.get_mut(industrial_zone).unwrap().buildings;
    buildings.remove("factory");
    buildings.remove("research_lab");
    let airport = add_power_test_district(
        &mut game,
        city,
        PlotId(1),
        DistrictKind::Aerodrome,
        Some("airport"),
    );
    let campus = add_power_test_district(
        &mut game,
        city,
        PlotId(2),
        DistrictKind::Campus,
        Some("research_lab"),
    );
    refresh_city_power(&rules, &mut game, city);
    assert_eq!(effective_power(&rules, &game, city).demand, 4);
    assert_eq!(city_yield_adjustment(&rules, &game, city), Yields::ZERO);
    assert_eq!(city_building_modifiers(&rules, &game, city).count(), 0);
    game.players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("coal".into(), 1);
    on_player_turn(&rules, &mut game, actor);
    let power = power_breakdown(&rules, &game, city);
    assert_eq!((power.demand, power.supplied), (4, 4));
    assert_eq!(
        power.powered_buildings,
        ["airport".into(), "research_lab".into()].into()
    );
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 200);
    assert_eq!(city_yield_adjustment(&rules, &game, city).science, 500);
    assert_eq!(city_building_modifiers(&rules, &game, city).count(), 2);
    assert_eq!(
        c6_sim::ordinary_content::ordinary_building_yields(&rules, &game, city),
        Yields::ZERO
    );

    let airport_def = rules.buildings.get_mut("airport").unwrap();
    airport_def.power_load = Some(2);
    airport_def
        .modifier_rules
        .iter_mut()
        .find(|rule| {
            rule.conditions
                .contains(&RecipientCondition::SourceCityPowered)
        })
        .unwrap()
        .operations = vec![Operation::Add(Value::Faith(125))];
    refresh_city_power(&rules, &mut game, city);
    assert_eq!(effective_power(&rules, &game, city).demand, 5);
    assert_eq!(city_yield_adjustment(&rules, &game, city), Yields::ZERO);
    game.districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .set_pillaged("research_lab", true);
    refresh_city_power(&rules, &mut game, city);
    assert_eq!(effective_power(&rules, &game, city).demand, 2);
    assert_eq!(city_yield_adjustment(&rules, &game, city).faith, 125);
    game.districts.get_mut(airport).unwrap().pillaged = true;
    refresh_city_power(&rules, &mut game, city);
    assert_eq!(effective_power(&rules, &game, city).demand, 2);
    game.districts.get_mut(airport).unwrap().pillaged = false;

    let airport_def = rules.buildings.get_mut("airport").unwrap();
    airport_def.power_load = Some(0);
    airport_def.modifier_rules.clear();
    let explicit = serde_json::to_value(&*airport_def).unwrap();
    refresh_city_power(&rules, &mut game, city);
    assert_eq!(explicit["power_load"], 0);
    assert_eq!(effective_power(&rules, &game, city).demand, 0);
    assert_eq!(city_yield_adjustment(&rules, &game, city), Yields::ZERO);

    let mut old = explicit;
    old.as_object_mut().unwrap().remove("power_load");
    let old: BuildingDef = serde_json::from_value(old).unwrap();
    assert_eq!(old.power_load, None);
    rules.buildings.insert("airport".into(), old);
    refresh_city_power(&rules, &mut game, city);
    assert_eq!(power_building("airport").0, 3);
    assert_eq!(effective_power(&rules, &game, city).demand, 3);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 200);
}

#[test]
fn stored_power_survives_snapshot_with_sparse_district_ids() {
    use c6_sim::Command;

    let mut rules = Ruleset::stock();
    rules.buildings.get_mut("library").unwrap().power_load = Some(5);
    let rules = Arc::new(rules);
    let mut sim = Simulator::new(
        rules.clone(),
        new_game(&rules, GameConfig::default()).unwrap(),
    )
    .unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let state = sim.game.cities.get(city).unwrap();
    let center = state.districts[0];
    let site = state
        .territory
        .iter()
        .copied()
        .find(|&p| p != state.plot)
        .unwrap();
    let removed = sim.game.districts.insert(District::default());
    sim.game.districts.remove(removed).unwrap();
    let campus = add_power_test_district(
        &mut sim.game,
        city,
        site,
        DistrictKind::Campus,
        Some("library"),
    );
    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .install("research_lab".into());
    assert!(center < removed && removed < campus);
    sim.game.cities.get_mut(city).unwrap().districts.reverse();
    refresh_city_power(&rules, &mut sim.game, city);

    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
    assert!(!restored.game.districts.contains(removed));
    assert_eq!(
        restored.game.cities.get(city).unwrap().districts,
        [campus, center]
    );
    let load = power_breakdown(&rules, &restored.game, city);
    assert_eq!((load.demand, load.supplied), (8, 0));
    assert_eq!(
        load.unpowered_buildings,
        ["library".into(), "research_lab".into()].into()
    );
    assert_eq!(
        restored.player_view().unwrap().city_power_breakdown(city),
        Some(load)
    );
}

#[test]
fn powered_factory_definitions_drive_local_and_regional_production_once() {
    use c6_sim::modifier::{Operation, RecipientCondition, Value};

    let (mut rules, mut game, actor, city, industrial_zone) = fixture();
    let buildings = &mut game.districts.get_mut(industrial_zone).unwrap().buildings;
    buildings.remove("coal_power_plant");
    buildings.remove("research_lab");
    assert!(game.board.distance(PlotId(0), PlotId(3)).unwrap() <= 6);
    let source = game.cities.insert(City {
        owner: actor,
        plot: PlotId(3),
        production: Some(Production::Project("industrial_zone_logistics".into())),
        ..City::default()
    });
    add_power_test_district(
        &mut game,
        source,
        PlotId(3),
        DistrictKind::IndustrialZone,
        Some("electronics_factory"),
    );
    refresh_city_power(&rules, &mut game, source);
    refresh_city_power(&rules, &mut game, city);
    rules
        .buildings
        .get_mut("electronics_factory")
        .unwrap()
        .modifier_rules
        .iter_mut()
        .find(|rule| {
            rule.conditions
                .contains(&RecipientCondition::SourceCityPowered)
        })
        .unwrap()
        .operations = vec![
        Operation::Add(Value::Production(725)),
        Operation::Add(Value::Culture(125)),
    ];
    game.players.get_mut(actor).unwrap().civilization = "england".into();
    assert!(effective_power(&rules, &game, source).is_powered());
    assert!(!effective_power(&rules, &game, city).is_powered());
    assert_eq!(regional_yields(&rules, &game, source), Yields::ZERO);
    let local = city_yield_adjustment(&rules, &game, source);
    assert_eq!((local.production, local.culture), (1125, 525));
    let regional = city_yield_adjustment(&rules, &game, city);
    assert_eq!((regional.production, regional.culture), (1125, 0));

    game.cities.get_mut(city).unwrap().production =
        Some(Production::Project("industrial_zone_logistics".into()));
    assert!(effective_power(&rules, &game, city).is_powered());
    assert_eq!(regional_yields(&rules, &game, city).production, 425);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 1125);
    game.players
        .get_mut(actor)
        .unwrap()
        .governors
        .push(Governor {
            kind: "magnus".into(),
            city: Some(city),
            promotions: ["vertical_integration".into()].into(),
            established_turn: 0,
            ..Governor::default()
        });
    assert_eq!(regional_yields(&rules, &game, city).production, 1425);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 2125);
    game.cities.get_mut(source).unwrap().production = None;
    assert_eq!(regional_yields(&rules, &game, city).production, 300);
    assert_eq!(city_yield_adjustment(&rules, &game, city).production, 1000);
}

#[test]
fn amenity_buildings_require_full_live_power_in_their_source_city() {
    let (rules, mut game, actor, city, plant) = fixture();
    let mall = add_power_test_district(
        &mut game,
        city,
        PlotId(1),
        DistrictKind::Neighborhood,
        Some("shopping_mall"),
    );
    let source = game.cities.insert(City {
        owner: actor,
        plot: PlotId(4),
        ..City::default()
    });
    let player = game.players.get_mut(actor).unwrap();
    player.cities.push(source);
    player.resources.insert("coal".into(), 2);
    add_power_test_district(
        &mut game,
        source,
        PlotId(5),
        DistrictKind::EntertainmentComplex,
        Some("stadium"),
    );
    refresh_city_power(&rules, &mut game, source);
    assert_eq!(city_amenities(&rules, &game, city), 0);
    on_player_turn(&rules, &mut game, actor);
    assert_eq!(city_amenities(&rules, &game, city), 3);
    assert_eq!(city_amenities(&rules, &game, source), 2);

    add_power_test_district(
        &mut game,
        source,
        PlotId(6),
        DistrictKind::WaterPark,
        Some("aquatic_center"),
    );
    refresh_city_power(&rules, &mut game, source);
    let power = effective_power(&rules, &game, source);
    assert_eq!((power.supplied, power.demand), (2, 4));
    assert_eq!(city_amenities(&rules, &game, city), 1);

    let set_lab_pillaged = |game: &mut Game, pillaged| {
        game.districts
            .get_mut(plant)
            .unwrap()
            .buildings
            .set_pillaged("research_lab", pillaged);
        refresh_city_power(&rules, game, city);
    };
    set_lab_pillaged(&mut game, true);
    assert_eq!(city_amenities(&rules, &game, city), 1);
    set_lab_pillaged(&mut game, false);
    assert_eq!(city_amenities(&rules, &game, city), 1);

    add_power_test_district(&mut game, source, PlotId(7), DistrictKind::Hansa, None);
    game.cities.get_mut(source).unwrap().production =
        Some(Production::Project("industrial_zone_logistics".into()));
    assert_eq!(city_amenities(&rules, &game, city), 5);
    let buildings = &mut game.districts.get_mut(mall).unwrap().buildings;
    buildings.set_pillaged("shopping_mall", true);
    assert_eq!(city_amenities(&rules, &game, city), 4);
    let buildings = &mut game.districts.get_mut(mall).unwrap().buildings;
    buildings.remove("shopping_mall");
    buildings.install("food_market".into());
    assert_eq!(city_amenities(&rules, &game, city), 4);
}

#[test]
fn powered_regional_amenities_use_district_range_and_do_not_stack_by_type() {
    use c6_sim::{
        diplomacy::{CityState, CityStateCategory, CityStateIdentity},
        hex::Board,
        production::ConstructionStatus,
    };

    let (rules, mut game, actor, city, _) = fixture();
    game.board = Board::new(32, 12, false, Plot::default());
    let other = game
        .players
        .iter()
        .find(|(id, p)| *id != actor && p.kind == PlayerKind::Major)
        .unwrap()
        .0;
    let add_source = |game: &mut Game, owner, plot, district_plot, kind, building| {
        let source = game.cities.insert(City {
            owner,
            plot: PlotId(plot),
            production: Some(Production::Project("industrial_zone_logistics".into())),
            ..City::default()
        });
        add_power_test_district(
            game,
            source,
            PlotId(plot + 32),
            DistrictKind::IndustrialZone,
            None,
        );
        add_power_test_district(game, source, PlotId(district_plot), kind, Some(building))
    };
    let near = add_source(
        &mut game,
        actor,
        5,
        6,
        DistrictKind::EntertainmentComplex,
        "stadium",
    );
    let far = add_source(
        &mut game,
        actor,
        8,
        9,
        DistrictKind::EntertainmentComplex,
        "stadium",
    );
    let aquatics = add_source(
        &mut game,
        actor,
        11,
        12,
        DistrictKind::WaterPark,
        "aquatic_center",
    );
    let aquatics_city = game.districts.get(aquatics).unwrap().city;
    add_power_test_district(
        &mut game,
        aquatics_city,
        PlotId(10),
        DistrictKind::EntertainmentComplex,
        Some("stadium"),
    );
    add_source(
        &mut game,
        other,
        2,
        3,
        DistrictKind::EntertainmentComplex,
        "stadium",
    );
    assert_eq!(city_amenities(&rules, &game, city), 2);
    game.districts.get_mut(near).unwrap().pillaged = true;
    assert_eq!(city_amenities(&rules, &game, city), 2);
    game.districts
        .get_mut(near)
        .unwrap()
        .buildings
        .set_pillaged("stadium", true);
    assert_eq!(city_amenities(&rules, &game, city), 0);

    let mexico_city = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Player::default()
    });
    game.systems.diplomacy.city_states.insert(
        mexico_city,
        CityState {
            identity: CityStateIdentity::Other("mexico_city".into()),
            category: CityStateCategory::Industrial,
            quests: Default::default(),
        },
    );
    game.players
        .get_mut(actor)
        .unwrap()
        .envoys
        .insert(mexico_city, 3);
    assert_eq!(city_amenities(&rules, &game, city), 4);
    let near_facility = game.districts.get_mut(near).unwrap();
    near_facility.pillaged = false;
    near_facility.buildings.set_pillaged("stadium", false);
    assert_eq!(city_amenities(&rules, &game, city), 4);

    for stadium in [near, far] {
        game.districts
            .get_mut(stadium)
            .unwrap()
            .buildings
            .set_pillaged("stadium", true);
    }
    assert_eq!(city_amenities(&rules, &game, city), 2);
    game.districts.get_mut(aquatics).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(city_amenities(&rules, &game, city), 0);
}

#[test]
fn historical_powered_amenity_rules_fall_back_and_allow_explicit_overrides() {
    use c6_sim::modifier::{Operation, RecipientCondition::SourceCityPowered, Value};

    let (rules, mut game, _, city, _) = fixture();
    game.cities.get_mut(city).unwrap().production =
        Some(Production::Project("industrial_zone_logistics".into()));
    for (plot, district, building) in [
        (1, DistrictKind::Neighborhood, "shopping_mall"),
        (2, DistrictKind::EntertainmentComplex, "stadium"),
        (3, DistrictKind::WaterPark, "aquatic_center"),
    ] {
        add_power_test_district(&mut game, city, PlotId(plot), district, Some(building));
    }
    assert_eq!(city_amenities(&rules, &game, city), 5);

    let mut legacy = rules.clone();
    for key in ["shopping_mall", "stadium", "aquatic_center"] {
        legacy
            .buildings
            .get_mut(key)
            .unwrap()
            .modifier_rules
            .retain(|rule| !rule.conditions.contains(&SourceCityPowered));
    }
    let legacy = serde_json::from_str(&serde_json::to_string(&legacy).unwrap()).unwrap();
    assert_eq!(city_amenities(&legacy, &game, city), 5);

    let mut overridden = rules.clone();
    for (key, amount) in [("shopping_mall", 0), ("stadium", 4)] {
        overridden
            .buildings
            .get_mut(key)
            .unwrap()
            .modifier_rules
            .iter_mut()
            .find(|rule| rule.conditions.contains(&SourceCityPowered))
            .unwrap()
            .operations = vec![Operation::Add(Value::Amenities(amount))];
    }
    assert_eq!(city_amenities(&overridden, &game, city), 6);
    let amenities = |rules| c6_sim::query::amenities(rules, &game, city);
    assert_eq!(amenities(&rules), amenities(&legacy));
    assert_eq!(amenities(&overridden), amenities(&rules) + 1);
}

#[test]
fn custom_powered_amenity_buildings_require_declarations_and_share_family_coverage() {
    use c6_sim::{
        civilization::{ContentKind, UniqueContent},
        hex::Board,
        modifier::{Operation, RecipientCondition::SourceCityPowered, Value},
    };

    let (mut rules, mut game, actor, target, _) = fixture();
    game.board = Board::new(16, 8, false, Plot::default());
    let mut replacement = rules.buildings["stadium"].clone();
    let mut rule = replacement.modifier_rules.remove(
        replacement
            .modifier_rules
            .iter()
            .position(|rule| rule.conditions.contains(&SourceCityPowered))
            .unwrap(),
    );
    rules.buildings.insert("custom_arena".into(), replacement);
    rules.unique_content.insert(
        "custom_arena".into(),
        UniqueContent {
            constructible: true,
            kind: ContentKind::Building,
            civilization: Some("rome".into()),
            leader: None,
            replaces: Some("stadium".into()),
        },
    );
    let logistics = || Some(Production::Project("industrial_zone_logistics".into()));
    let custom_source = game.cities.insert(City {
        owner: actor,
        plot: PlotId(1),
        production: logistics(),
        ..City::default()
    });
    add_power_test_district(
        &mut game,
        custom_source,
        PlotId(2),
        DistrictKind::EntertainmentComplex,
        Some("custom_arena"),
    );
    add_power_test_district(
        &mut game,
        custom_source,
        PlotId(3),
        DistrictKind::IndustrialZone,
        Some("research_lab"),
    );
    refresh_city_power(&rules, &mut game, custom_source);
    assert!(effective_power(&rules, &game, custom_source).is_powered());
    assert_eq!(city_amenities(&rules, &game, target), 0);

    rule.operations = vec![Operation::Add(Value::Amenities(7))];
    rules
        .buildings
        .get_mut("custom_arena")
        .unwrap()
        .modifier_rules
        .push(rule);
    assert_eq!(city_amenities(&rules, &game, target), 7);

    let stock_source = game.cities.insert(City {
        owner: actor,
        plot: PlotId(4),
        production: logistics(),
        ..City::default()
    });
    add_power_test_district(
        &mut game,
        stock_source,
        PlotId(5),
        DistrictKind::EntertainmentComplex,
        Some("stadium"),
    );
    add_power_test_district(
        &mut game,
        stock_source,
        PlotId(6),
        DistrictKind::IndustrialZone,
        None,
    );
    refresh_city_power(&rules, &mut game, stock_source);
    assert_eq!(city_amenities(&rules, &game, target), 7);
    game.cities.get_mut(custom_source).unwrap().production = None;
    assert_eq!(city_amenities(&rules, &game, target), 2);
}

#[test]
fn credited_power_stays_with_the_recipient_when_demand_and_stock_change() {
    let (r, mut g, p, c, d) = fixture();
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert("coal".into(), 2);
    let before = serde_json::to_string(&g).unwrap();
    assert_eq!(power_breakdown(&r, &g, c).supplied, 0);
    assert_eq!(preview_power(&r, &g, p).0[&c].supplied, 5);
    assert_eq!(before, serde_json::to_string(&g).unwrap());

    on_player_turn(&r, &mut g, p);
    assert_eq!(effective_power(&r, &g, c).supplied, 5);
    assert_eq!(g.players.get(p).unwrap().resources["coal"], 0);
    assert_eq!(g.world.co2, 6560);
    let dispatch = &g.systems.environment.power_dispatch[&p];
    assert_eq!(dispatch.turn, g.turn);
    assert_eq!(dispatch.generation[0].source.district, d);
    assert_eq!(dispatch.generation[0].fuel_spent, 2);
    assert_eq!(dispatch.generation[0].generated, 8);

    let mut g: Game = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
    assert!(validate_state(&r, &g).is_ok());
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .extend(["broadcast_center".into(), "airport".into()]);
    assert_eq!(effective_power(&r, &g, c).demand, 5);
    refresh_city_power(&r, &mut g, c);
    assert_eq!(effective_power(&r, &g, c).demand, 9);
    assert_eq!(effective_power(&r, &g, c).supplied, 5);

    let other = g.players.ids().find(|id| *id != p).unwrap();
    let city_state = g
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::CityState)
        .unwrap()
        .0;
    g.players
        .get_mut(other)
        .unwrap()
        .envoys
        .insert(city_state, 1);
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert("coal".into(), 3);
    let before = serde_json::to_string(&g).unwrap();
    assert_eq!(preview_power(&r, &g, p).0[&c].supplied, 9);
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let owner = sim.player_view().unwrap();
    assert_eq!(owner.player(), p);
    assert_eq!(owner.city_power_breakdown(c).unwrap().fuel_power, 5);
    assert_eq!(
        owner.last_power_dispatch().unwrap().generation[0].generated,
        8
    );
    sim.game.active_player = other;
    let rival = sim.player_view().unwrap();
    assert_eq!(rival.player(), other);
    assert!(rival.city_power_breakdown(c).is_none());
    assert!(rival.last_power_dispatch().is_none());
    sim.game.active_player = p;
    let Simulator {
        rules: r,
        game: mut g,
    } = sim;
    on_player_turn(&r, &mut g, p);
    assert_eq!(before, serde_json::to_string(&g).unwrap());

    g.turn += 1;
    on_player_turn(&r, &mut g, p);
    assert_eq!(effective_power(&r, &g, c).supplied, 9);
    assert_eq!(g.players.get(p).unwrap().resources["coal"], 0);
    assert_eq!(g.world.co2, 16_400);
}

#[test]
fn pillage_conversion_and_capture_preserve_power_credited_to_other_cities() {
    let (r, mut g, p, c, d) = fixture();
    let plot = g.board.neighbors(PlotId(0))[0];
    let other = g.players.ids().find(|id| *id != p).unwrap();
    let neighbor = g.cities.insert(City {
        owner: p,
        plot,
        territory: [plot].into(),
        ..Default::default()
    });
    g.players.get_mut(p).unwrap().cities.push(neighbor);
    g.board.get_mut(plot).unwrap().owner = Some(p);
    g.board.get_mut(plot).unwrap().city = Some(neighbor);
    let second_plant = g.districts.insert(District {
        city: neighbor,
        plot,
        kind: DistrictKind::IndustrialZone,
        buildings: ["oil_power_plant".into(), "factory".into()].into(),
        ..Default::default()
    });
    g.cities
        .get_mut(neighbor)
        .unwrap()
        .districts
        .push(second_plant);
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .extend([("coal".into(), 1), ("oil".into(), 2)]);
    g.players
        .get_mut(other)
        .unwrap()
        .resources
        .insert("coal".into(), 9);
    on_player_turn(&r, &mut g, p);
    let dispatch = &g.systems.environment.power_dispatch[&p].generation;
    assert_eq!(dispatch.len(), 1);
    assert_eq!(dispatch[0].source.district, second_plant);
    assert_eq!(dispatch[0].deliveries, [(c, 5), (neighbor, 2)].into());
    assert_eq!(effective_power(&r, &g, c).supplied, 5);
    assert_eq!(effective_power(&r, &g, neighbor).supplied, 2);

    g.districts.get_mut(d).unwrap().pillaged = true;
    assert_eq!(effective_power(&r, &g, c).demand, 5);
    assert_eq!(effective_power(&r, &g, c).supplied, 5);
    assert_eq!(effective_power(&r, &g, neighbor).supplied, 2);
    g.districts.get_mut(d).unwrap().pillaged = false;

    project_completed(&mut g, p, c, "convert_to_oil_power");
    project_completed(&mut g, p, c, "convert_to_coal_power");
    assert_eq!(effective_power(&r, &g, c).supplied, 5);
    assert_eq!(effective_power(&r, &g, neighbor).supplied, 2);

    c6_sim::engine::transfer_city(&r, &mut g, neighbor, other).unwrap();
    assert_eq!(effective_power(&r, &g, c).supplied, 5);
    assert_eq!(g.cities.get(neighbor).unwrap().power, CityPower::default());
    assert_eq!(effective_power(&r, &g, neighbor).supplied, 0);
    c6_sim::engine::transfer_city(&r, &mut g, neighbor, p).unwrap();
    assert_eq!(effective_power(&r, &g, neighbor).supplied, 0);
    assert_eq!(g.players.get(p).unwrap().resources["coal"], 1);
    assert_eq!(g.players.get(other).unwrap().resources["coal"], 9);
    assert_eq!(g.world.co2, 3920);
}

#[test]
fn a_new_free_source_leaves_previous_fuel_credits_with_their_recipients() {
    let (r, mut g, p, c, d) = fixture();
    let cities: Vec<_> = g.board.neighbors(PlotId(0)).into_iter().take(2).collect();
    let city_on = |g: &mut Game, plot| {
        let city = g.cities.insert(City {
            owner: p,
            plot,
            ..Default::default()
        });
        g.players.get_mut(p).unwrap().cities.push(city);
        city
    };
    let new_load = city_on(&mut g, cities[0]);
    let old_load = city_on(&mut g, cities[1]);
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .remove("research_lab");
    add_power_test_district(
        &mut g,
        old_load,
        cities[1],
        DistrictKind::IndustrialZone,
        Some("factory"),
    );
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert("coal".into(), 1);
    on_player_turn(&r, &mut g, p);
    g.players.get_mut(p).unwrap().civilization = "england".into();
    g.players
        .get_mut(p)
        .unwrap()
        .cities
        .retain(|&id| id != new_load);
    let new_factory = add_power_test_district(
        &mut g,
        new_load,
        cities[0],
        DistrictKind::IndustrialZone,
        Some("electronics_factory"),
    );
    refresh_city_power(&r, &mut g, new_load);
    assert_eq!(effective_power(&r, &g, old_load).supplied, 2);
    assert_eq!(effective_power(&r, &g, new_load).supplied, 0);
    assert_eq!(regional_yields(&r, &g, new_load).production, 700);
    assert_eq!(regional_yields(&r, &g, old_load).production, 0);

    g.board.get_mut(PlotId(0)).unwrap().improvement = Some(Improvement {
        kind: "solar_farm".into(),
        pillaged: false,
    });
    refresh_city_power(&r, &mut g, c);
    assert_eq!(power_breakdown(&r, &g, c).renewable, 2);
    assert_eq!(power_breakdown(&r, &g, c).fuel_power, 0);
    assert_eq!(g.cities.get(c).unwrap().power.temporary, 2);
    assert_eq!(power_breakdown(&r, &g, new_load).fuel_power, 0);
    assert_eq!(power_breakdown(&r, &g, old_load).fuel_power, 2);
    assert_eq!(g.world.co2, 3280);
    assert_eq!(regional_yields(&r, &g, old_load).production, 0);
    g.districts
        .get_mut(new_factory)
        .unwrap()
        .buildings
        .set_pillaged("electronics_factory", true);
    assert_eq!(regional_yields(&r, &g, old_load).production, 0);
}

#[test]
fn fuel_priority_uses_base_conversion_initial_stock_income_and_definition_order() {
    let (mut r, mut g, p, c, d) = fixture();
    g.districts.get_mut(d).unwrap().buildings = [
        "factory".into(),
        "coal_power_plant".into(),
        "oil_power_plant".into(),
        "nuclear_power_plant".into(),
    ]
    .into();
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .extend([("coal".into(), 2), ("oil".into(), 1)]);
    let forecast = |r: &Ruleset, g: &Game| preview_power(r, g, p).1;
    assert_eq!(forecast(&r, &g), [("coal".into(), 1)].into());

    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert("oil".into(), 2);
    assert_eq!(forecast(&r, &g), [("oil".into(), 1)].into());

    let plot = g.cities.get(c).unwrap().plot;
    g.board.get_mut(plot).unwrap().resource = Some("coal".into());
    g.players
        .get_mut(p)
        .unwrap()
        .technologies
        .insert("industrialization".into());
    assert_eq!(forecast(&r, &g), [("coal".into(), 1)].into());

    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert("uranium".into(), 1);
    assert_eq!(forecast(&r, &g), [("uranium".into(), 1)].into());

    // Coal stays first after burning enough to tie and then trail Oil.
    r.buildings.get_mut("factory").unwrap().power_load = Some(12);
    let player = g.players.get_mut(p).unwrap();
    player.resources.remove("uranium");
    player.resources.insert("coal".into(), 3);
    assert_eq!(forecast(&r, &g), [("coal".into(), 3)].into());
}

fn add_power_test_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        territory: [plot].into(),
        population: 1,
        hp: 200,
        loyalty: 100,
        ..City::default()
    });
    let tile = game.board.get_mut(plot).unwrap();
    assert!(tile.city.is_none());
    tile.city = Some(city);
    tile.owner = Some(owner);
    game.players.get_mut(owner).unwrap().cities.push(city);
    city
}

#[test]
fn parent_pillage_preserves_stock_power_loads_dispatch_and_industrial_yields() {
    for (building, fuel, emissions, plant_production, plant_science) in [
        ("coal_power_plant", "coal", 3280, 0, 0),
        ("oil_power_plant", "oil", 1960, 300, 0),
        ("nuclear_power_plant", "uranium", 768, 400, 300),
    ] {
        let (rules, mut game, actor, source, industry) = fixture();
        let buildings = &mut game.districts.get_mut(industry).unwrap().buildings;
        buildings.remove("research_lab");
        buildings.remove("coal_power_plant");
        buildings.install(building.into());
        let neighbor = game.board.neighbors(PlotId(0))[0];
        let recipient = add_power_test_city(&mut game, actor, neighbor);
        let entertainment = add_power_test_district(
            &mut game,
            recipient,
            neighbor,
            DistrictKind::EntertainmentComplex,
            Some("stadium"),
        );
        game.players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert(fuel.into(), 2);
        refresh_city_power(&rules, &mut game, source);
        refresh_city_power(&rules, &mut game, recipient);

        let baseline = preview_power(&rules, &game, actor);
        game.districts.get_mut(industry).unwrap().pillaged = true;
        game.districts.get_mut(entertainment).unwrap().pillaged = true;
        assert_eq!(preview_power(&rules, &game, actor), baseline);
        assert_eq!(baseline.1, [(fuel.into(), 1)].into());
        assert_eq!(
            regional_yields(&rules, &game, recipient).production,
            300 + plant_production
        );
        assert_eq!(
            regional_yields(&rules, &game, recipient).science,
            plant_science
        );
        assert_eq!(regional_yields(&rules, &game, source), Yields::ZERO);

        on_player_turn(&rules, &mut game, actor);
        for city in [source, recipient] {
            assert_eq!(
                baseline.0[&city],
                Power {
                    demand: 2,
                    supplied: 2
                }
            );
            assert_eq!(effective_power(&rules, &game, city), baseline.0[&city]);
        }
        assert_eq!(
            power_breakdown(&rules, &game, source).powered_buildings,
            ["factory".into()].into()
        );
        assert_eq!(
            power_breakdown(&rules, &game, recipient).powered_buildings,
            ["stadium".into()].into()
        );
        assert_eq!(city_yield_adjustment(&rules, &game, source).production, 300);
        assert_eq!(
            regional_yields(&rules, &game, recipient).production,
            600 + plant_production
        );
        assert_eq!(game.players.get(actor).unwrap().resources[fuel], 1);
        assert_eq!(game.world.co2, emissions);
        let dispatch = game.systems.environment.power_dispatch[&actor].clone();
        assert_eq!(dispatch.generation[0].source.district, industry);
        assert_eq!(
            dispatch.generation[0].deliveries,
            [(source, 2), (recipient, 2)].into()
        );

        game.districts
            .get_mut(industry)
            .unwrap()
            .buildings
            .set_pillaged(building, true);
        let (power, spend) = preview_power(&rules, &game, actor);
        assert_eq!(
            power[&source],
            Power {
                demand: 2,
                supplied: 0
            }
        );
        assert_eq!(
            power[&recipient],
            Power {
                demand: 2,
                supplied: 0
            }
        );
        assert!(spend.is_empty());
        assert_eq!(regional_yields(&rules, &game, recipient).production, 600);
        assert_eq!(regional_yields(&rules, &game, recipient).science, 0);
        on_player_turn(&rules, &mut game, actor);
        assert_eq!(game.systems.environment.power_dispatch[&actor], dispatch);
        assert_eq!(effective_power(&rules, &game, source).supplied, 2);
        assert_eq!(effective_power(&rules, &game, recipient).supplied, 2);

        game.turn += 1;
        on_player_turn(&rules, &mut game, actor);
        assert_eq!(effective_power(&rules, &game, source), power[&source]);
        assert_eq!(effective_power(&rules, &game, recipient), power[&recipient]);
        assert_eq!(game.players.get(actor).unwrap().resources[fuel], 1);
        assert_eq!(game.world.co2, emissions);

        // Power at the recipient has no bearing on a source's powered Factory bonus.
        game.cities.get_mut(recipient).unwrap().power.free = 2;
        assert_eq!(regional_yields(&rules, &game, recipient).production, 300);
        game.districts
            .get_mut(industry)
            .unwrap()
            .buildings
            .set_pillaged("factory", true);
        assert_eq!(effective_power(&rules, &game, source).demand, 2);
        assert_eq!(preview_power(&rules, &game, actor).0[&source].demand, 0);
        assert_eq!(regional_yields(&rules, &game, recipient).production, 0);
    }
}

#[test]
fn nuclear_plant_powers_its_host_before_an_earlier_city_can_use_its_fuel() {
    let (mut rules, mut game, actor, first, coal_plant) = fixture();
    rules.buildings.get_mut("factory").unwrap().power_load = Some(1);
    rules.buildings.get_mut("research_lab").unwrap().power_load = Some(16);
    game.districts
        .get_mut(coal_plant)
        .unwrap()
        .buildings
        .remove("research_lab");
    let nuclear_city = add_power_test_city(&mut game, actor, PlotId(7));
    let nuclear = add_power_test_district(
        &mut game,
        nuclear_city,
        PlotId(6),
        DistrictKind::IndustrialZone,
        Some("nuclear_power_plant"),
    );
    add_power_test_district(
        &mut game,
        nuclear_city,
        PlotId(8),
        DistrictKind::Campus,
        Some("research_lab"),
    );
    assert_eq!(game.board.distance(PlotId(0), PlotId(6)), Some(6));
    assert_eq!(game.board.distance(PlotId(0), PlotId(7)), Some(7));
    game.players
        .get_mut(actor)
        .unwrap()
        .resources
        .extend([("coal".into(), 4), ("uranium".into(), 1)]);

    let (power, spent) = preview_power(&rules, &game, actor);
    assert_eq!(
        power[&first],
        Power {
            demand: 1,
            supplied: 1
        }
    );
    assert_eq!(
        power[&nuclear_city],
        Power {
            demand: 16,
            supplied: 16
        }
    );
    assert_eq!(spent, [("coal".into(), 1), ("uranium".into(), 1)].into());

    on_player_turn(&rules, &mut game, actor);
    for city in [first, nuclear_city] {
        assert_eq!(effective_power(&rules, &game, city), power[&city]);
    }
    let dispatch = &game.systems.environment.power_dispatch[&actor].generation;
    assert_eq!(dispatch.len(), 2);
    assert_eq!(dispatch[0].source.district, nuclear);
    assert_eq!(dispatch[0].deliveries, [(nuclear_city, 16)].into());
    assert_eq!(dispatch[1].source.district, coal_plant);
    assert_eq!(dispatch[1].deliveries, [(first, 1)].into());
}

#[test]
fn plant_hosts_and_spare_power_follow_owner_city_slots() {
    let (mut rules, mut game, actor, oldest, original) = fixture();
    rules.buildings.get_mut("factory").unwrap().power_load = Some(1);
    game.districts
        .get_mut(original)
        .unwrap()
        .buildings
        .remove("factory");
    let host = add_power_test_city(&mut game, actor, PlotId(2));
    let first_recipient = add_power_test_city(&mut game, actor, PlotId(4));
    let plant = add_power_test_district(
        &mut game,
        host,
        PlotId(3),
        DistrictKind::IndustrialZone,
        Some("coal_power_plant"),
    );
    game.districts
        .get_mut(plant)
        .unwrap()
        .buildings
        .install("factory".into());
    add_power_test_district(
        &mut game,
        first_recipient,
        PlotId(5),
        DistrictKind::Campus,
        Some("research_lab"),
    );
    let player = game.players.get_mut(actor).unwrap();
    player.cities = vec![first_recipient, host, oldest];
    player.resources.insert("coal".into(), 1);

    on_player_turn(&rules, &mut game, actor);
    let dispatch = &game.systems.environment.power_dispatch[&actor].generation;
    assert_eq!(dispatch.len(), 1);
    assert_eq!(dispatch[0].source.district, plant);
    assert_eq!(dispatch[0].fuel_spent, 1);
    assert_eq!(
        dispatch[0].deliveries,
        [(host, 1), (first_recipient, 3)].into()
    );
    assert_eq!(effective_power(&rules, &game, oldest).supplied, 0);
}

#[test]
fn industrialist_changes_fresh_fuel_for_its_recipient_and_respects_stock() {
    let (mut rules, mut game, actor, host, plant) = fixture();
    rules.buildings.get_mut("factory").unwrap().power_load = Some(3);
    rules.buildings.get_mut("research_lab").unwrap().power_load = Some(7);
    game.districts
        .get_mut(plant)
        .unwrap()
        .buildings
        .remove("research_lab");
    let magnus_city = add_power_test_city(&mut game, actor, PlotId(2));
    let last = add_power_test_city(&mut game, actor, PlotId(4));
    for (city, plot) in [(magnus_city, PlotId(3)), (last, PlotId(5))] {
        add_power_test_district(
            &mut game,
            city,
            plot,
            DistrictKind::Campus,
            Some("research_lab"),
        );
    }
    game.cities.get_mut(magnus_city).unwrap().governor = Some("magnus".into());
    let player = game.players.get_mut(actor).unwrap();
    player.resources.insert("coal".into(), 2);
    player.governors.push(Governor {
        kind: "magnus".into(),
        city: Some(magnus_city),
        established_turn: game.turn + 1,
        promotions: ["surplus_logistics".into(), "industrialist".into()].into(),
        ..Governor::default()
    });
    assert_eq!(
        preview_power(&rules, &game, actor).0[&magnus_city].supplied,
        5
    );
    game.turn += 1;
    let (power, spent) = preview_power(&rules, &game, actor);
    assert_eq!(spent, [("coal".into(), 2)].into());
    assert_eq!(
        power[&magnus_city],
        Power {
            demand: 7,
            supplied: 6
        }
    );
    assert_eq!(power[&last].supplied, 0);

    on_player_turn(&rules, &mut game, actor);
    assert_eq!(game.players.get(actor).unwrap().resources["coal"], 0);
    assert_eq!(
        effective_power(&rules, &game, magnus_city),
        power[&magnus_city]
    );
    let ledger = &game.systems.environment.power_dispatch[&actor];
    assert_eq!(ledger.generation.len(), 1);
    let generation = &ledger.generation[0];
    assert_eq!(generation.fuel_spent, 2);
    assert_eq!(generation.generated, 9);
    assert_eq!(generation.deliveries, [(host, 3), (magnus_city, 6)].into());
    let restored: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    validate_state(&rules, &restored).unwrap();
    assert_eq!(&restored.systems.environment.power_dispatch[&actor], ledger);
}

#[test]
fn dispatch_ledger_preserves_output_above_the_city_demand_limit() {
    let (mut rules, mut game, actor, city, _) = fixture();
    rules.buildings.get_mut("factory").unwrap().power_load = Some(u32::MAX);
    let coal = (u32::MAX / 4 + 1) as i32;
    game.players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("coal".into(), coal);

    on_player_turn(&rules, &mut game, actor);
    let generation = &game.systems.environment.power_dispatch[&actor].generation[0];
    assert_eq!(generation.fuel_spent, coal as u32);
    assert_eq!(generation.generated, u64::from(u32::MAX) + 1);
    assert_eq!(generation.deliveries, [(city, u32::MAX)].into());
    validate_state(&rules, &game).unwrap();
}

fn owner_power_fixture(rules: Ruleset) -> (c6_sim::Simulator, PlayerId, CityId) {
    use c6_sim::{Command, Simulator};

    let rules = std::sync::Arc::new(rules);
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, found).unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.gold.set_cents(10_000);
    let capital = player.cities[0];
    (sim, actor, capital)
}

#[test]
fn owner_activation_burns_fuel_in_a_pillaged_stock_industrial_zone() {
    use c6_sim::production;

    let (mut sim, actor, city) = owner_power_fixture(Ruleset::stock());
    let c = sim.game.cities.get(city).unwrap();
    let site = c.territory.iter().copied().find(|&p| p != c.plot).unwrap();
    sim.game.board.get_mut(site).unwrap().resource = None;
    let industry = add_power_test_district(
        &mut sim.game,
        city,
        site,
        DistrictKind::IndustrialZone,
        Some("nuclear_power_plant"),
    );
    let host = sim.game.districts.get_mut(industry).unwrap();
    host.buildings.install("factory".into());
    host.pillaged = true;
    production::select(
        &sim.rules,
        &mut sim.game,
        city,
        Production::Unit("scout".into()),
    )
    .unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("nuclear_fission".into());
    player.resources.insert("uranium".into(), 1);
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    let (power, spent) = preview_power(&sim.rules, &sim.game, actor);
    assert_eq!(
        power[&city],
        Power {
            demand: 2,
            supplied: 2
        }
    );
    assert_eq!(spent, [("uranium".into(), 1)].into());
    assert_eq!(effective_power(&sim.rules, &sim.game, city).supplied, 0);

    owner_activation::next_activation(&mut sim, actor);
    assert_eq!(effective_power(&sim.rules, &sim.game, city), power[&city]);
    let generation = &sim.game.systems.environment.power_dispatch[&actor].generation;
    assert_eq!(generation.len(), 1);
    assert_eq!(generation[0].source.district, industry);
    assert_eq!(generation[0].fuel_spent, 1);
    assert_eq!(sim.game.players.get(actor).unwrap().resources["uranium"], 0);
    assert_eq!(sim.game.world.co2, 768);
}

#[test]
fn demand_only_damage_leaves_stored_power_until_city_activation() {
    let (rules, mut game, actor, city, district) = fixture();
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("research_lab", true);

    assert_eq!(effective_power(&rules, &game, city).demand, 5);
    assert_eq!(preview_power(&rules, &game, actor).0[&city].demand, 2);
    assert_eq!(
        power_breakdown(&rules, &game, city).unpowered_buildings,
        ["factory".into()].into()
    );

    on_player_turn(&rules, &mut game, actor);
    assert_eq!(effective_power(&rules, &game, city).demand, 2);
}

#[test]
fn industrial_zone_logistics_powers_the_city_while_selected() {
    let (rules, mut game, actor, city, district) = fixture();
    game.cities.get_mut(city).unwrap().production =
        Some(Production::Project("industrial_zone_logistics".into()));
    assert!(effective_power(&rules, &game, city).is_powered());

    game.districts.get_mut(district).unwrap().pillaged = true;
    let power = power_breakdown(&rules, &game, city);
    assert_eq!((power.demand, power.project_power), (5, 5));
    assert_eq!(game.cities.get(city).unwrap().power.free, 0);
    assert_eq!(game.cities.get(city).unwrap().power.temporary, 0);
    assert!(preview_power(&rules, &game, actor).1.is_empty());

    game.cities.get_mut(city).unwrap().production = None;
    assert!(!effective_power(&rules, &game, city).is_powered());
}

#[test]
fn building_a_renewable_improvement_refreshes_stored_demand_immediately() {
    use c6_sim::{Command, MovementPoints};

    let (mut sim, actor, city) = owner_power_fixture(Ruleset::stock());
    let rules = sim.rules.clone();
    let state = sim.game.cities.get(city).unwrap();
    let sites: Vec<_> = state
        .territory
        .iter()
        .copied()
        .filter(|&plot| plot != state.plot)
        .take(2)
        .collect();
    let campus = add_power_test_district(
        &mut sim.game,
        city,
        sites[0],
        DistrictKind::Campus,
        Some("research_lab"),
    );
    refresh_city_power(&rules, &mut sim.game, city);
    assert_eq!(effective_power(&rules, &sim.game, city).demand, 3);

    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .set_pillaged("research_lab", true);
    let tile = sim.game.board.get_mut(sites[1]).unwrap();
    tile.terrain = Terrain::Plains;
    tile.feature = None;
    tile.hills = false;
    tile.resource = None;
    tile.improvement = None;
    let unit = sim.game.units.insert(Unit {
        owner: actor,
        plot: sites[1],
        kind: "builder".into(),
        hp: 100,
        charges: 2,
        movement: MovementPoints::from_whole(2),
        ..Unit::default()
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.units.push(unit);
    player.technologies.insert("satellites".into());
    c6_sim::visibility::refresh_visibility(&rules, &mut sim.game);

    assert_eq!(effective_power(&rules, &sim.game, city).demand, 3);
    sim.execute(
        actor,
        Command::ImproveTile {
            builder: unit,
            plot: sites[1],
            improvement: "solar_farm".into(),
        },
    )
    .unwrap();
    let state = sim.game.cities.get(city).unwrap().power;
    assert_eq!((state.required, state.free), (0, 2));
}

#[test]
fn paid_power_is_replaced_after_owner_income_and_all_city_production() {
    use c6_sim::{production, query};

    let mut rules = Ruleset::stock();
    rules.technologies.get_mut("pottery").unwrap().cost = 100_000;
    let (mut sim, actor, first) = owner_power_fixture(rules);
    let rules = sim.rules.clone();
    let center = sim.game.cities.get(first).unwrap().plot;
    let first_sites: Vec<_> = sim
        .game
        .cities
        .get(first)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|&p| p != center)
        .take(2)
        .collect();

    let unclaimed_land = |p| {
        let tile = sim.game.board.get(p).unwrap();
        tile.owner.is_none() && !query::is_water(tile) && tile.terrain != Terrain::Mountain
    };
    let (second_center, second_campus) = sim
        .game
        .board
        .ids()
        .filter(|&p| sim.game.board.distance(center, p) == Some(4) && unclaimed_land(p))
        .find_map(|p| {
            sim.game
                .board
                .neighbors(p)
                .into_iter()
                .find(|&neighbor| unclaimed_land(neighbor))
                .map(|neighbor| (p, neighbor))
        })
        .unwrap();
    let second = sim.game.cities.insert(City {
        name: "Second city".into(),
        owner: actor,
        founder: actor,
        plot: second_center,
        territory: [second_center, second_campus].into(),
        population: 1,
        hp: 200,
        loyalty: 100,
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().cities.push(second);
    sim.game.board.get_mut(second_center).unwrap().city = Some(second);
    let place = |game: &mut Game, city, plot, kind: DistrictKind, buildings: &[&str]| {
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.resource = None;
        let district = game.districts.insert(District {
            city,
            plot,
            kind,
            buildings: buildings.iter().map(|b| (*b).into()).collect(),
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        tile.district = Some(district);
        district
    };
    place(
        &mut sim.game,
        second,
        second_center,
        DistrictKind::CityCenter,
        &[],
    );
    place(
        &mut sim.game,
        second,
        second_campus,
        DistrictKind::Campus,
        &["research_lab"],
    );
    place(
        &mut sim.game,
        first,
        first_sites[0],
        DistrictKind::Campus,
        &["research_lab"],
    );
    let industry = place(
        &mut sim.game,
        first,
        first_sites[1],
        DistrictKind::IndustrialZone,
        &["factory"],
    );
    refresh_city_power(&rules, &mut sim.game, first);
    refresh_city_power(&rules, &mut sim.game, second);

    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("nuclear_fission".into());
    player.resources.insert("uranium".into(), 1);
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    let plant = Production::Building("nuclear_power_plant".into());
    production::select(&rules, &mut sim.game, first, plant.clone()).unwrap();
    let cost = query::production_cost_in_city(&rules, &sim.game, first, &plant).unwrap();
    production::add(&rules, &mut sim.game, first, cost).unwrap();
    let scout = Production::Unit("scout".into());
    production::select(&rules, &mut sim.game, second, scout.clone()).unwrap();
    let science_income = |game: &Game| {
        query::city_yields(&rules, game, first).science
            + query::city_yields(&rules, game, second).science
    };
    let science_progress = |game: &Game| {
        game.players
            .get(actor)
            .unwrap()
            .research
            .invested("pottery")
    };
    let production_progress_q8 = |game: &Game| {
        game.cities
            .get(second)
            .unwrap()
            .production_bank
            .exact_investment(&scout)
            .raw_q8()
    };

    let initial_science = science_progress(&sim.game);
    let unpowered_science = science_income(&sim.game);
    let mut before_dispatch = sim.game.clone();
    before_dispatch
        .districts
        .get_mut(industry)
        .unwrap()
        .buildings
        .install("nuclear_power_plant".into());
    // Completion changes regional Production even before the plant supplies Power.
    // The city center contributes 1, the Factory 3 and the Nuclear Power Plant 4.
    // Displeased Happiness reduces production by 10% in both activations.
    let production_q8 = |base: i64| base * 256 * 90 / 100;
    let unpowered_base = 1 + 3 + 4;
    let unpowered_production_q8 = production_q8(unpowered_base);
    assert_eq!(
        query::city_yields(&rules, &before_dispatch, second).production as i64,
        unpowered_production_q8 * 100 / 256
    );
    owner_activation::next_activation(&mut sim, actor);
    assert_eq!(
        science_progress(&sim.game) - initial_science,
        unpowered_science
    );
    assert_eq!(production_progress_q8(&sim.game), unpowered_production_q8);
    assert!(
        sim.game
            .districts
            .get(industry)
            .unwrap()
            .buildings
            .is_installed("nuclear_power_plant")
    );
    let dispatch = &sim.game.systems.environment.power_dispatch[&actor];
    assert_eq!(dispatch.generation[0].source.district, industry);
    assert_eq!(dispatch.generation[0].fuel_spent, 1);
    assert_eq!(sim.game.players.get(actor).unwrap().resources["uranium"], 0);
    assert_eq!(effective_power(&rules, &sim.game, second).supplied, 3);

    production::select(&rules, &mut sim.game, first, scout.clone()).unwrap();
    let initial_science = science_progress(&sim.game);
    let initial_production_q8 = production_progress_q8(&sim.game);
    let powered_science = science_income(&sim.game);
    let powered_factory_bonus = 3;
    let powered_production_q8 = production_q8(unpowered_base + powered_factory_bonus);
    assert!(powered_science > unpowered_science);
    assert_eq!(
        query::city_yields(&rules, &sim.game, second).production as i64,
        powered_production_q8 * 100 / 256
    );
    owner_activation::next_activation(&mut sim, actor);
    assert_eq!(
        science_progress(&sim.game) - initial_science,
        powered_science
    );
    assert_eq!(
        production_progress_q8(&sim.game) - initial_production_q8,
        powered_production_q8
    );
    assert_eq!(effective_power(&rules, &sim.game, second).supplied, 0);
    assert_eq!(sim.game.world.co2, 768);
}

#[test]
fn resources_collected_after_income_update_stock_gated_city_yields() {
    use c6_sim::{
        Command,
        ordinary_content::{CityCondition, PolicyEffect},
        production, query,
    };

    let mut rules = Ruleset::stock();
    let policy = rules.policies.get_mut("urban_planning").unwrap();
    policy.requirements.resource = Some("iron".into());
    policy.effects.push(PolicyEffect::CityYields(
        CityCondition::All,
        Yields {
            science: 500,
            ..Yields::ZERO
        },
    ));
    let (mut sim, actor, city) = owner_power_fixture(rules);
    let scout = Production::Unit("scout".into());
    production::select(&sim.rules, &mut sim.game, city, scout.clone()).unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("foreign_trade".into());
    player.civics.insert("code_of_laws".into());
    player
        .policies
        .extend(["urban_planning".into(), "discipline".into()]);
    let initial_science = player.research.invested("pottery");
    let without_iron = query::city_yields(&sim.rules, &sim.game, city);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("iron".into(), 1);
    let with_iron = query::city_yields(&sim.rules, &sim.game, city);
    assert!(with_iron.science > without_iron.science);
    assert!(with_iron.production > without_iron.production);

    sim.execute(actor, Command::EndTurn).unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.resources.remove("iron");
    sim.game
        .systems
        .culture
        .people_effects
        .resource_income
        .insert(actor, [("iron".into(), 1)].into());
    let other = sim.game.active_player;
    let player = sim.game.players.get_mut(other).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    sim.execute(other, Command::EndTurn).unwrap();
    let free_cities = sim.game.active_player;
    assert_eq!(
        sim.game.players.get(free_cities).unwrap().kind,
        PlayerKind::FreeCities
    );
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, actor);
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.resources["iron"], 1);

    assert_eq!(
        player.research.invested("pottery") - initial_science,
        without_iron.science
    );
    assert_eq!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&scout),
        with_iron.production
    );
}

#[test]
fn surplus_is_shared_within_one_plant_region_and_fuel_never_negative() {
    let (r, mut g, p, c, d) = fixture();
    g.districts.get_mut(d).unwrap().buildings =
        ["factory".into(), "nuclear_power_plant".into()].into();
    let plot = g.board.neighbors(PlotId(0))[0];
    let c2 = g.cities.insert(City {
        owner: p,
        plot,
        population: 3,
        territory: [plot].into(),
        ..Default::default()
    });
    g.players.get_mut(p).unwrap().cities.push(c2);
    add_power_test_district(&mut g, c2, plot, DistrictKind::Campus, Some("research_lab"));
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert("uranium".into(), 1);
    let (power, burn) = preview_power(&r, &g, p);
    assert_eq!(power[&c].supplied, 2);
    assert_eq!(power[&c2].supplied, 3);
    assert_eq!(burn["uranium"], 1);
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert("uranium".into(), -1);
    assert_eq!(preview_power(&r, &g, p).0[&c].supplied, 0);
}
#[test]
fn hydro_and_recommission_have_real_state_effects() {
    let (r, mut g, p, c, d) = fixture();
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("hydroelectric_dam".into());
    assert!(preview_power(&r, &g, p).1.is_empty());
    refresh_city_power(&r, &mut g, c);
    assert_eq!(effective_power(&r, &g, c).supplied, 5);
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("nuclear_power_plant".into());
    g.systems.environment.reactor_age.insert(d, 42);
    assert!(project_allowed(&g, c, "recommission_nuclear_reactor"));
    project_completed(&mut g, p, c, "recommission_nuclear_reactor");
    assert_eq!(reactor_age(&g, c), Some(0));
    let rng = g.rng.clone();
    on_player_turn(&r, &mut g, p);
    assert_eq!(reactor_age(&g, c), Some(0));
    assert_eq!(rng, g.rng);
    on_round(&r, &mut g);
    assert_eq!(reactor_age(&g, c), Some(1));
    g.world.co2 = 100_000;
    project_completed(&mut g, p, c, "carbon_recapture");
    assert_eq!(g.world.co2, 50_000);
    g.districts.get_mut(d).unwrap().kind = DistrictKind::Hansa;
    assert!(project_allowed(&g, c, "convert_to_oil_power"));
    project_completed(&mut g, p, c, "convert_to_oil_power");
    assert!(
        g.districts
            .get(d)
            .unwrap()
            .buildings
            .is_installed("oil_power_plant")
    );
    assert!(
        !g.districts
            .get(d)
            .unwrap()
            .buildings
            .is_installed("nuclear_power_plant")
    );
    assert!(!project_allowed(&g, c, "convert_to_oil_power"));
}
#[test]
fn every_disaster_family_has_eligibility_and_deterministic_affected_state() {
    for kind in [
        DisasterKind::Flood,
        DisasterKind::Drought,
        DisasterKind::Storm,
        DisasterKind::Volcano,
        DisasterKind::ForestFire,
        DisasterKind::Blizzard,
        DisasterKind::Sandstorm,
        DisasterKind::Tornado,
        DisasterKind::Hurricane,
        DisasterKind::NuclearAccident,
    ] {
        let (r, mut g, owner, c, d) = fixture();
        let center = g.cities.get(c).unwrap().plot;
        let plot = if kind == DisasterKind::ForestFire {
            let forest = g.board.neighbors(center)[0];
            g.cities.get_mut(c).unwrap().territory.insert(forest);
            g.board.get_mut(forest).unwrap().owner = Some(owner);
            forest
        } else {
            center
        };
        let terrain = match kind {
            DisasterKind::Blizzard => Terrain::Snow,
            DisasterKind::Sandstorm => Terrain::Desert,
            DisasterKind::Hurricane => Terrain::Ocean,
            DisasterKind::Storm => Terrain::Coast,
            _ => Terrain::Grassland,
        };
        g.board.cliff_edges.clear();
        for (_, player) in g.players.iter_mut() {
            player.known_cliff_edges.clear();
        }
        for p in &mut g.board.plots {
            p.terrain = terrain;
            p.river = kind == DisasterKind::Flood;
            p.feature = match kind {
                DisasterKind::ForestFire => Some(Feature::Woods),
                DisasterKind::Flood => Some(Feature::Floodplains),
                _ => None,
            };
        }
        g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: "farm".into(),
            pillaged: false,
        });
        g.systems
            .environment
            .hazards
            .entry(plot)
            .or_default()
            .volcano = true;
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .install("nuclear_power_plant".into());
        if kind == DisasterKind::NuclearAccident {
            g.systems.environment.reactor_age.insert(d, 11);
        }
        if kind == DisasterKind::Volcano {
            assert!(!disaster_eligible(&g, kind, plot));
        } else if kind != DisasterKind::Drought {
            assert!(disaster_eligible(&g, kind, plot), "{kind:?}");
        }
        let before = g.rng.clone();
        resolve_disaster(&r, &mut g, kind, plot, 3);
        assert_eq!(before, g.rng);
        assert!(
            matches!(g.systems.environment.events.last(),Some(Event::Disaster{kind:k,affected,..})if *k==kind&&!affected.is_empty())
        );
        if kind == DisasterKind::Drought {
            assert!(g.systems.environment.hazards[&plot].drought_until > g.turn);
            assert!(
                g.board
                    .get(plot)
                    .unwrap()
                    .improvement
                    .as_ref()
                    .is_none_or(|improvement| improvement.pillaged)
            );
            assert!(!g.districts.get(d).unwrap().pillaged);
        } else if kind == DisasterKind::ForestFire {
            let city = g.cities.get(c).unwrap();
            assert_eq!(
                (city.hp, city.population, city.food),
                (200, 5, FoodBank::from_hundredths(1000))
            );
        } else {
            assert!(g.cities.get(c).unwrap().hp < 200);
        }
    }
}
#[test]
fn dam_egypt_and_unit_civilization_immunity_block_damage() {
    let (r, mut g, p, c, d) = fixture();
    let plot = g.cities.get(c).unwrap().plot;
    g.board.get_mut(plot).unwrap().feature = Some(Feature::Floodplains);
    g.players.get_mut(p).unwrap().civilization = "egypt".into();
    resolve_disaster(&r, &mut g, DisasterKind::Flood, plot, 3);
    assert!(!g.districts.get(d).unwrap().pillaged);
    assert_eq!(g.cities.get(c).unwrap().population, 6);
    g.players.get_mut(p).unwrap().civilization = "russia".into();
    let u = g.units.insert(Unit {
        owner: p,
        plot,
        hp: 100,
        ..Default::default()
    });
    resolve_disaster(&r, &mut g, DisasterKind::Blizzard, plot, 3);
    assert_eq!(g.units.get(u).unwrap().hp, 100);
    g.players.get_mut(p).unwrap().civilization = "japan".into();
    g.players.get_mut(p).unwrap().leader = "hojo_tokimune".into();
    resolve_disaster(&r, &mut g, DisasterKind::Hurricane, plot, 3);
    assert_eq!(g.units.get(u).unwrap().hp, 100);
}
#[test]
fn forest_fire_duration_and_snapshot_rng_are_stable() {
    let (r, mut g, _, c, _) = fixture();
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    let tile = g.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Plains;
    tile.feature = Some(Feature::Woods);
    g.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .lowland = None;
    resolve_disaster(&r, &mut g, DisasterKind::ForestFire, plot, 1);
    assert_eq!(g.systems.environment.hazards[&plot].fire_until, g.turn + 3);
    g.turn += 3;
    g.rng.gameplay = c6_sim::rng::Rng::new(0);
    let mut copy: Game = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
    on_round(&r, &mut g);
    on_round(&r, &mut copy);
    assert_eq!(
        serde_json::to_string(&g).unwrap(),
        serde_json::to_string(&copy).unwrap()
    );
    assert_eq!(
        g.board.get(plot).unwrap().feature,
        Some(Feature::BurntWoods)
    );
    assert_eq!(g.systems.environment.hazards[&plot].fertility.food, 100);
    assert_eq!(g.systems.environment.hazards[&plot].fertility.production, 0);
}
#[test]
fn carbon_recapture_credit_survives_zero_and_offsets_later_emissions() {
    let (rules, mut game, actor, city, _) = fixture();
    game.world.co2 = 10_000;
    let favor = game.players.get(actor).unwrap().diplomatic_favor;
    for _ in 0..2 {
        project_completed(&mut game, actor, city, "carbon_recapture");
    }
    assert_eq!(game.world.co2, -90_000);
    assert_eq!(game.systems.environment.emissions[&actor], -100_000);
    assert_eq!(
        game.players.get(actor).unwrap().diplomatic_favor,
        favor + 60
    );
    assert_eq!(climate_phase_for_emissions(&game), 0);
    let mut loaded: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    loaded
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("coal".into(), 20);
    on_player_turn(&rules, &mut loaded, actor);
    let emitted = loaded.world.co2 + 90_000;
    assert!(emitted > 0);
    assert_eq!(
        loaded.systems.environment.emissions[&actor],
        -100_000 + emitted
    );
    assert_eq!(climate_phase_for_emissions(&loaded), 0);
}

#[test]
fn carbon_footprint_carries_fractional_fuel_per_resource_across_rounds_and_loads() {
    let (rules, mut game, actor, _, _) = fixture();
    game.turn += 1;
    record_unit_resource_burn(&mut game, actor, "coal", 1);
    record_unit_resource_burn(&mut game, actor, "oil", 1);
    on_round(&rules, &mut game);
    assert_eq!(cumulative_carbon_footprint(&game, actor), 0);
    assert_eq!(carbon_round_sample(&game).unwrap().changes[&actor], 0);
    let mut game: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();

    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("advanced_power_cells".into());
    game.turn += 1;
    record_unit_resource_burn(&mut game, actor, "coal", 2);
    record_unit_resource_burn(&mut game, actor, "oil", 1);
    on_round(&rules, &mut game);
    assert_eq!(cumulative_carbon_footprint(&game, actor), 3);
    assert_eq!(carbon_round_sample(&game).unwrap().changes[&actor], 3);

    record_unit_resource_burn(&mut game, actor, "oil", 1);
    record_unit_resource_burn(&mut game, actor, "uranium", 3);
    on_round(&rules, &mut game);
    assert_eq!(cumulative_carbon_footprint(&game, actor), 5);
    assert_eq!(carbon_round_sample(&game).unwrap().changes[&actor], 3);
    game.turn += 1;
    on_round(&rules, &mut game);
    assert_eq!(carbon_round_sample(&game).unwrap().changes[&actor], 2);
    game.turn += 1;
    record_unit_resource_burn(&mut game, actor, "uranium", 1);
    on_round(&rules, &mut game);
    assert_eq!(cumulative_carbon_footprint(&game, actor), 6);
    assert_eq!(carbon_round_sample(&game).unwrap().changes[&actor], 1);
}

#[test]
fn carbon_sample_speed_scales_before_sequestration_and_averages_signed_living_changes() {
    let (rules, mut game, actor, city, _) = fixture();
    game.turn += 1;
    game.systems.environment.speed_percent = 67;
    let peers: Vec<_> = game
        .players
        .iter()
        .filter_map(|(id, p)| (id != actor && p.kind == PlayerKind::Major).then_some(id))
        .collect();
    record_resource_burn(&mut game, peers[2], "coal", 100);
    game.players.get_mut(peers[2]).unwrap().alive = false;
    record_resource_burn(&mut game, actor, "coal", 9);
    project_completed(&mut game, actor, city, "carbon_recapture");
    record_resource_burn(&mut game, peers[0], "oil", 1);
    on_round(&rules, &mut game);
    assert_eq!(cumulative_carbon_footprint(&game, actor), -6);
    let sample = carbon_round_sample(&game).unwrap();
    assert_eq!(sample.turn, game.turn);
    assert_eq!(
        sample.changes,
        [(actor, -6), (peers[0], 2), (peers[1], 0)].into()
    );
    assert_eq!(sample.mean, -1);

    game.turn += 1;
    on_round(&rules, &mut game);
    let sample = carbon_round_sample(&game).unwrap();
    assert_eq!(sample.mean, 0);
    assert_eq!(sample.changes[&actor], 0);
    assert_eq!(cumulative_carbon_footprint(&game, actor), -6);
}

#[test]
fn active_weather_uses_the_phase_before_the_rounds_sea_rise() {
    let (rules, mut game, _, _, _) = fixture();
    game.turn += 1;
    vegetation_fixture::set_climate_threshold(&mut game, 7);
    game.systems.environment.weather.push(ActiveWeather {
        kind: DisasterKind::Tornado,
        plot: PlotId(game.board.width * 3 + 3),
        severity: 1,
        remaining: 1,
        direction: 0,
    });
    let before = game.systems.environment.events.len();
    on_round(&rules, &mut game);
    let events = &game.systems.environment.events[before..];
    assert!(matches!(events[1], Event::SeaRise { phase: 1, .. }));
    let Event::Disaster {
        kind: DisasterKind::Tornado,
        affected,
        ..
    } = &events[0]
    else {
        panic!("active weather should resolve before this round’s sea rise");
    };
    assert!(affected.iter().all(|plot| {
        game.systems.environment.hazards[plot].desertifiable_fertility == Yields::ZERO
    }));
}

#[test]
fn public_climate_threshold_table_and_irreversible_sea_levels() {
    let (r, mut g, _, c, _) = fixture();
    vegetation_fixture::neutral_climate(&mut g);
    for (points, phase) in [
        (0, 0),
        (1, 0),
        (2, 1),
        (3, 2),
        (4, 3),
        (5, 4),
        (6, 5),
        (7, 6),
        (8, 7),
    ] {
        if points == 0 {
            g.systems.environment.emissions.clear();
        } else {
            vegetation_fixture::set_climate_threshold(&mut g, points - 1);
        }
        assert_eq!(climate_phase_for_emissions(&g), phase);
    }
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    g.systems
        .environment
        .hazards
        .get_mut(&plot)
        .unwrap()
        .lowland = Some(1);
    vegetation_fixture::advance_climate_to(&r, &mut g, 2);
    assert!(g.systems.environment.hazards[&plot].flooded);
    assert!(!g.systems.environment.hazards[&plot].submerged);
    vegetation_fixture::advance_climate_to(&r, &mut g, 4);
    assert!(g.systems.environment.hazards[&plot].submerged);
    g.systems.environment.emissions.clear();
    on_round(&r, &mut g);
    assert_eq!(g.systems.environment.climate_phase, 4);
}
#[test]
fn full_dedication_catalog_has_four_choices_and_era_gates() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let p = sim.game.active_player;
    let mut all = std::collections::BTreeSet::new();
    for era in [
        Era::Classical,
        Era::Medieval,
        Era::Renaissance,
        Era::Industrial,
        Era::Modern,
        Era::Atomic,
        Era::Information,
        Era::Future,
    ] {
        sim.game.world.era = era;
        let e = sim.game.systems.environment.eras.get_mut(&p).unwrap();
        e.pending_dedication = true;
        e.dedications.clear();
        e.remaining_dedications = 1;
        let family = sim.player_view().unwrap().dedication_options().unwrap();
        let ActionFamily::Environment(choices) = family.choices else {
            panic!("expected dedication choices");
        };
        assert_eq!(choices.len(), 4);
        let advertised: Vec<_> = choices
            .into_iter()
            .map(|choice| match choice {
                Command::ChooseDedication { dedication } => dedication,
                Command::ClaimUnitReward { .. } => panic!("expected a dedication"),
            })
            .collect();
        assert_eq!(advertised, available_dedications(era));
        all.extend(advertised);
    }
    assert_eq!(all.len(), 12);
    sim.game.world.era = Era::Information;
    let unavailable =
        EngineCommand::System(SystemCommand::Environment(Command::ChooseDedication {
            dedication: Dedication::Monumentality,
        }));
    assert!(!sim.player_view().unwrap().allows(&unavailable).unwrap());
    assert!(sim.validate(p, &unavailable).is_err());
}
#[test]
fn semantic_moments_award_once_and_normal_late_dedications_score() {
    let (_, mut g, p, _, _) = fixture();
    let old = g.players.get(p).unwrap().era_score;
    historic_moment(
        &mut g,
        p,
        HistoricMoment::UniqueUnit {
            key: "samurai".into(),
        },
    );
    historic_moment(
        &mut g,
        p,
        HistoricMoment::UniqueUnit {
            key: "samurai".into(),
        },
    );
    assert_eq!(g.players.get(p).unwrap().era_score, old + 4);
    g.systems
        .environment
        .eras
        .get_mut(&p)
        .unwrap()
        .dedications
        .insert(Dedication::BodyguardOfLies);
    historic_moment(&mut g, p, HistoricMoment::SpyOperation { operation: 1 });
    historic_moment(&mut g, p, HistoricMoment::SpyOperation { operation: 1 });
    assert_eq!(g.players.get(p).unwrap().era_score, old + 5);
}
#[test]
fn late_golden_effects_and_player_view_redact_hidden_map() {
    let (r, mut g, p, c, _) = fixture();
    g.world.era = Era::Information;
    let e = g.systems.environment.eras.get_mut(&p).unwrap();
    e.age = Age::Golden;
    e.dedications = [
        Dedication::BodyguardOfLies,
        Dedication::WishYouWereHere,
        Dedication::SkyAndStars,
    ]
    .into();
    assert_eq!(spy_time_percent(&g, p, true), 75);
    assert_eq!(spy_establishment_turns(&g, p, 3), 0);
    assert_eq!(park_tourism_percent(&g, p), 200);
    assert_eq!(air_experience_percent(&g, p), 200);
    dedication_chosen(&r, &mut g, p, Dedication::SkyAndStars);
    assert!(
        g.players
            .get(p)
            .unwrap()
            .boosted_techs
            .contains("satellites")
    );
    let visible = g.players.get(p).unwrap().visible.clone();
    let sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let view = sim.player_view().unwrap();
    assert!(view.city_power_breakdown(c).is_some());
    for &plot in sim.game.systems.environment.hazards.keys() {
        assert_eq!(
            view.visible_hazard_at(plot).is_some(),
            visible.contains(&plot)
        );
    }
}

#[test]
fn automaton_reward_remains_pending_until_an_external_legal_placement() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let p = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap();
    sim.execute(
        p,
        EngineCommand::FoundCity {
            settler: found.settler,
            name: found.suggested_name,
        },
    )
    .unwrap();
    sim.game.world.era = Era::Information;
    let e = sim.game.systems.environment.eras.get_mut(&p).unwrap();
    e.age = Age::Golden;
    e.pending_dedication = true;
    e.remaining_dedications = 1;
    let choose = EngineCommand::System(SystemCommand::Environment(Command::ChooseDedication {
        dedication: Dedication::AutomatonWarfare,
    }));
    sim.validate(p, &choose).unwrap();
    sim.execute(p, choose).unwrap();
    assert_eq!(
        sim.game.systems.environment.pending_unit_rewards[&p],
        vec!["giant_death_robot"]
    );
    let view = sim.player_view().unwrap();
    let family = view.unit_reward_options().unwrap();
    let ActionFamily::Environment(choices) = family.choices else {
        panic!("expected reward placements");
    };
    let claim = choices.into_iter().next().unwrap();
    assert!(matches!(&claim, Command::ClaimUnitReward { kind, .. } if kind == "giant_death_robot"));
    let command = EngineCommand::System(SystemCommand::Environment(claim));
    sim.validate(p, &command).unwrap();
    let units = sim.game.units.len();
    sim.execute(p, command.clone()).unwrap();
    assert_eq!(sim.game.units.len(), units + 1);
    assert!(sim.player_view().unwrap().unit_reward_options().is_none());
    assert!(sim.validate(p, &command).is_err());
}

#[test]
fn borrowed_automaton_reward_uses_disclosed_placement_facts() {
    use c6_sim::{
        Command as EngineCommand, Simulator,
        action_space::Availability,
        engine::Obligation,
        systems::{PendingCapture, SystemCommand},
    };
    use std::sync::Arc;

    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let actor = game.active_player;
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let found = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|command| matches!(command, EngineCommand::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, found).unwrap();
    let (rival, _) = sim
        .game
        .players
        .iter()
        .find(|(id, p)| *id != actor && p.kind == PlayerKind::Major)
        .unwrap();
    let player = sim.game.players.get(actor).unwrap();
    let city = player.capital.unwrap();
    let capital = sim.game.cities.get(city).unwrap().plot;
    let neighbors = sim.game.board.neighbors(capital);
    let [concealed, visible, own_military, mountain, border, ..] = neighbors.as_slice() else {
        panic!("capital needs five adjacent locations");
    };
    let [concealed, visible, own_military, mountain, border] =
        [*concealed, *visible, *own_military, *mountain, *border];
    for &plot in &neighbors {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.owner = Some(actor);
    }
    sim.game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
    sim.game.board.get_mut(border).unwrap().owner = Some(rival);
    for (owner, kind, plot) in [
        (rival, "spy", concealed),
        (rival, "scout", visible),
        (actor, "warrior", own_military),
    ] {
        let id = sim.game.units.insert(Unit {
            owner,
            kind: kind.into(),
            plot,
            hp: 100,
            ..Default::default()
        });
        sim.game.players.get_mut(owner).unwrap().units.push(id);
    }
    sim.game
        .systems
        .environment
        .pending_unit_rewards
        .insert(actor, vec!["giant_death_robot".into()]);
    c6_sim::visibility::refresh_visibility(&rules, &mut sim.game);

    let claim = |kind: &str, plot| {
        EngineCommand::System(SystemCommand::Environment(Command::ClaimUnitReward {
            kind: kind.into(),
            plot,
        }))
    };
    let view = sim.player_view().unwrap();
    let exported = view.action_space().unwrap();
    let candidates = view.unit_reward_options().unwrap();
    assert!(matches!(
        candidates.availability,
        Availability::Conditional { .. }
    ));
    for plot in std::iter::once(capital)
        .chain(neighbors.iter().copied())
        .chain(std::iter::once(PlotId(u32::MAX)))
    {
        let command = claim("giant_death_robot", plot);
        assert_eq!(view.allows(&command).unwrap(), exported.contains(&command));
        assert_eq!(
            view.allows(&command).unwrap(),
            candidates.choices.contains(&command)
        );
    }
    let hidden_blocker = claim("giant_death_robot", concealed);
    assert!(view.allows(&hidden_blocker).unwrap());
    assert!(sim.validate(actor, &hidden_blocker).is_err());
    for plot in [visible, own_military, mountain, border] {
        assert!(!view.allows(&claim("giant_death_robot", plot)).unwrap());
    }
    assert!(!view.allows(&claim("warrior", capital)).unwrap());

    let before = sim.game.rng.clone();
    let session = sim.decision_session();
    let published = session.player_view().unwrap();
    assert!(published.allows(&hidden_blocker).unwrap());
    assert!(
        !published
            .allows(&claim("giant_death_robot", visible))
            .unwrap()
    );
    assert_eq!(session.game().rng, before);
    drop(session);

    sim.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor: actor,
            previous_owner: rival,
        },
    );
    let view = sim.player_view().unwrap();
    assert!(view.obligations().contains(&Obligation::CapturedCity(city)));
    assert!(view.unit_reward_options().is_some());
    assert!(view.allows(&hidden_blocker).unwrap());
    assert!(view.action_space().unwrap().contains(&hidden_blocker));
    assert!(sim.validate(actor, &hidden_blocker).is_err());
}

#[test]
fn denied_environment_commands_preserve_pending_choices_and_rewards() {
    use c6_sim::{Command as EngineCommand, Simulator, engine::Error, systems::SystemCommand};
    use std::sync::Arc;

    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|command| matches!(command, EngineCommand::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, found).unwrap();

    sim.game.world.era = Era::Information;
    let era = sim.game.systems.environment.eras.get_mut(&actor).unwrap();
    era.age = Age::Heroic;
    era.pending_dedication = true;
    era.remaining_dedications = 3;
    let choose = Command::ChooseDedication {
        dedication: Dedication::AutomatonWarfare,
    };
    let missing = PlayerId(u32::MAX);
    let before = serde_json::to_vec(&sim.game).unwrap();
    assert_eq!(
        apply(&rules, &mut sim.game, missing, choose.clone()),
        ["rejected environment command: living major required"]
    );
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);

    let report = sim
        .execute(
            actor,
            EngineCommand::System(SystemCommand::Environment(choose)),
        )
        .unwrap();
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "dedication chosen")
    );
    let era = &sim.game.systems.environment.eras[&actor];
    assert_eq!(era.remaining_dedications, 2);
    assert!(era.pending_dedication);
    assert!(era.dedications.contains(&Dedication::AutomatonWarfare));

    let claim = Command::ClaimUnitReward {
        kind: "giant_death_robot".into(),
        plot: PlotId(u32::MAX),
    };
    let command = EngineCommand::System(SystemCommand::Environment(claim.clone()));
    let before = serde_json::to_vec(&sim.game).unwrap();
    let error = "reward placement is not available";
    assert_eq!(
        sim.validate(actor, &command),
        Err(Error::Invalid(error.into()))
    );
    assert_eq!(
        sim.execute(actor, command).unwrap_err(),
        Error::Invalid(error.into())
    );
    assert_eq!(
        apply(&rules, &mut sim.game, actor, claim),
        [format!("rejected environment command: {error}")]
    );
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);

    let family = sim.player_view().unwrap().unit_reward_options().unwrap();
    let ActionFamily::Environment(choices) = family.choices else {
        panic!("expected reward placements");
    };
    let claim = choices.into_iter().next().unwrap();
    let Command::ClaimUnitReward { plot, .. } = claim else {
        panic!("expected a unit reward");
    };
    let report = sim
        .execute(
            actor,
            EngineCommand::System(SystemCommand::Environment(claim)),
        )
        .unwrap();
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "claimed giant_death_robot reward")
    );
    assert!(sim.game.systems.environment.pending_unit_rewards[&actor].is_empty());
    assert!(sim.game.units.iter().any(|(_, unit)| {
        unit.owner == actor && unit.plot == plot && unit.kind == "giant_death_robot"
    }));
}

#[test]
fn barrier_cost_follows_lowland_count_and_completed_barrier_reclaims_land() {
    let (_, mut g, _, c, d) = fixture();
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    g.cities.get_mut(c).unwrap().territory.insert(plot);
    g.systems
        .environment
        .hazards
        .get_mut(&plot)
        .unwrap()
        .lowland = Some(1);
    // Remove independently generated lowland metadata from the center for this fixture.
    g.systems
        .environment
        .hazards
        .get_mut(&PlotId(0))
        .unwrap()
        .lowland = None;
    assert_eq!(coastal_lowland_count(&g, c), 1);
    assert_eq!(flood_barrier_cost(&g, c), 8000);
    g.systems.environment.climate_phase = 2;
    assert_eq!(flood_barrier_cost(&g, c), 16000);
    g.systems
        .environment
        .hazards
        .get_mut(&plot)
        .unwrap()
        .flooded = true;
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("flood_barrier".into());
    reconcile_barriers(&mut g);
    assert!(!g.systems.environment.hazards[&plot].flooded);
}
#[test]
fn golden_dedications_copy_boosted_adjacency_for_base_and_unique_districts() {
    use c6_sim::{
        modifier::{Condition, Effect, Modifier, Target},
        query::{city_yields, district_adjacency, starting_district_adjacency},
    };

    for (kind, civilization, dedication, civic, policy) in [
        (
            DistrictKind::CommercialHub,
            "mali",
            Dedication::FreeInquiry,
            "guilds",
            "town_charters",
        ),
        (
            DistrictKind::Suguba,
            "mali",
            Dedication::FreeInquiry,
            "guilds",
            "town_charters",
        ),
        (
            DistrictKind::Harbor,
            "phoenicia",
            Dedication::FreeInquiry,
            "naval_tradition",
            "naval_infrastructure",
        ),
        (
            DistrictKind::Cothon,
            "phoenicia",
            Dedication::FreeInquiry,
            "naval_tradition",
            "naval_infrastructure",
        ),
        (
            DistrictKind::Campus,
            "korea",
            Dedication::HeartbeatOfSteam,
            "recorded_history",
            "natural_philosophy",
        ),
        (
            DistrictKind::Seowon,
            "korea",
            Dedication::HeartbeatOfSteam,
            "recorded_history",
            "natural_philosophy",
        ),
    ] {
        let (rules, mut game, owner, city, _) = fixture();
        let plot = PlotId(147);
        let nearby = game.board.neighbors(plot);
        for &id in &nearby {
            *game.board.get_mut(id).unwrap() = Plot::default();
        }
        *game.board.get_mut(plot).unwrap() = Plot::default();
        let district = add_power_test_district(&mut game, city, plot, kind, None);
        match kind {
            DistrictKind::CommercialHub | DistrictKind::Suguba => {
                assert!(game.board.set_river(plot, nearby[0], true));
                if kind == DistrictKind::Suguba {
                    add_power_test_district(
                        &mut game,
                        city,
                        nearby[0],
                        DistrictKind::HolySite,
                        None,
                    );
                }
            }
            DistrictKind::Harbor | DistrictKind::Cothon => {
                game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
                let coast = game.board.get_mut(nearby[0]).unwrap();
                coast.terrain = Terrain::Coast;
                coast.resource = Some("fish".into());
            }
            _ => game.board.get_mut(nearby[0]).unwrap().terrain = Terrain::Mountain,
        }
        let player = game.players.get_mut(owner).unwrap();
        player.civilization = civilization.into();
        player.leader = (&rules.civilizations[civilization].default_leader).into();
        player.civics.insert(civic.into());
        let city_state = game.cities.get_mut(city).unwrap();
        city_state.amenities_bonus = 3;
        city_state.loyalty = 100;
        city_state.modifiers.push(Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::YieldPercent(Yields {
                production: 100,
                science: 100,
                ..Yields::ZERO
            }),
        });
        game.systems.environment.eras.get_mut(&owner).unwrap().age = Age::Golden;
        let base = district_adjacency(&rules, &game, plot, kind);
        assert_ne!(base, Yields::ZERO, "{kind}");

        game.players
            .get_mut(owner)
            .unwrap()
            .policies
            .insert(policy.into());
        let boosted = district_adjacency(&rules, &game, plot, kind);
        assert_eq!(boosted, base.scale_percent(200), "{kind}");
        let before = city_yield_adjustment(&rules, &game, city);
        let city_before = city_yields(&rules, &game, city);
        game.systems
            .environment
            .eras
            .get_mut(&owner)
            .unwrap()
            .dedications
            .insert(dedication);

        let bonus = city_yield_adjustment(&rules, &game, city) - before;
        let expected = if dedication == Dedication::FreeInquiry {
            Yields {
                science: boosted.gold,
                ..Yields::ZERO
            }
        } else {
            Yields {
                production: boosted.science,
                ..Yields::ZERO
            }
        };
        assert_ne!(expected, Yields::ZERO, "{kind}");
        assert_eq!(bonus, expected, "{kind}");
        assert_eq!(
            city_yields(&rules, &game, city) - city_before,
            expected.scale_percent(200),
            "{kind}"
        );
        assert_eq!(
            district_adjacency(&rules, &game, plot, kind),
            boosted,
            "{kind}"
        );
        assert_eq!(
            starting_district_adjacency(&rules, &game, plot, kind),
            base,
            "{kind}"
        );

        game.districts.get_mut(district).unwrap().pillaged = true;
        assert_eq!(city_yield_adjustment(&rules, &game, city), before, "{kind}");
        let district = game.districts.get_mut(district).unwrap();
        district.pillaged = false;
        district.construction = c6_sim::production::ConstructionStatus::Placed;
        assert_eq!(city_yield_adjustment(&rules, &game, city), before, "{kind}");
    }
}

#[test]
fn district_dedications_follow_the_city_owners_age_and_district_eligibility() {
    let (rules, mut game, owner, city, industry) = fixture();
    game.districts.get_mut(industry).unwrap().buildings = Default::default();
    let other = game
        .players
        .iter()
        .find_map(|(id, player)| (id != owner && player.kind == PlayerKind::Major).then_some(id))
        .unwrap();
    let foreign = game.cities.insert(City {
        owner: other,
        plot: PlotId(180),
        ..City::default()
    });
    for (city, plot) in [(city, PlotId(76)), (foreign, PlotId(181))] {
        add_power_test_district(&mut game, city, plot, DistrictKind::CommercialHub, None);
        let bank = game.board.neighbors(plot)[0];
        assert!(game.board.set_river(plot, bank, true));
    }
    let placed = add_power_test_district(&mut game, city, PlotId(77), DistrictKind::Campus, None);
    game.districts.get_mut(placed).unwrap().construction =
        c6_sim::production::ConstructionStatus::Placed;
    let pillaged =
        add_power_test_district(&mut game, city, PlotId(78), DistrictKind::HolySite, None);
    game.districts.get_mut(pillaged).unwrap().pillaged = true;
    add_power_test_district(&mut game, city, PlotId(79), DistrictKind::CityCenter, None);
    let choices = [Dedication::FreeInquiry, Dedication::PenBrushVoice];

    for age in [Age::Normal, Age::Dark, Age::Golden, Age::Heroic] {
        let active = matches!(age, Age::Golden | Age::Heroic);
        let era = game.systems.environment.eras.get_mut(&owner).unwrap();
        era.age = age;
        era.dedications = [Dedication::Monumentality].into();
        assert_eq!(city_yield_adjustment(&rules, &game, city), Yields::ZERO);
        game.systems
            .environment
            .eras
            .get_mut(&owner)
            .unwrap()
            .dedications = choices.into();
        let expected = if active {
            Yields {
                science: c6_sim::query::district_adjacency(
                    &rules,
                    &game,
                    PlotId(76),
                    DistrictKind::CommercialHub,
                )
                .gold,
                culture: 300,
                ..Yields::ZERO
            }
        } else {
            Yields::ZERO
        };
        assert_eq!(city_yield_adjustment(&rules, &game, city), expected);
        assert_eq!(city_yield_adjustment(&rules, &game, foreign), Yields::ZERO);
    }
    let era = game.systems.environment.eras.get_mut(&other).unwrap();
    era.age = Age::Golden;
    era.dedications = [Dedication::PenBrushVoice].into();
    assert_eq!(
        city_yield_adjustment(&rules, &game, foreign),
        Yields {
            culture: 100,
            ..Yields::ZERO
        }
    );
}

#[test]
fn later_dedication_production_and_trade_benefits_use_actual_targets() {
    let (r, mut g, p, c, _) = fixture();
    let other = g.players.ids().find(|id| *id != p).unwrap();
    let plot = g.board.neighbors(PlotId(0))[0];
    let foreign = g.cities.insert(City {
        owner: other,
        plot,
        territory: [plot].into(),
        ..Default::default()
    });
    let campus = g.districts.insert(District {
        city: foreign,
        kind: DistrictKind::Campus,
        plot,
        ..Default::default()
    });
    g.cities.get_mut(foreign).unwrap().districts.push(campus);
    let tile = g.board.get_mut(plot).unwrap();
    tile.owner = Some(other);
    tile.city = Some(foreign);
    tile.district = Some(campus);
    let e = g.systems.environment.eras.get_mut(&p).unwrap();
    e.age = Age::Golden;
    e.dedications = [
        Dedication::ToArms,
        Dedication::ReformTheCoinage,
        Dedication::HeartbeatOfSteam,
    ]
    .into();
    use c6_sim::production_rules::{
        ProductionFactKind, ProductionRuleSource, adapter::unit_production_breakdown,
    };
    let to_arms = ProductionRuleSource::Mechanic(ProductionFactKind::GoldenToArms);
    let dedication_percent = |unit| {
        unit_production_breakdown(&r, &g, c, unit, 100)
            .unwrap()
            .contributions
            .into_iter()
            .filter(|c| c.source == to_arms)
            .map(|c| c.percent)
            .sum::<i32>()
    };
    assert_eq!(dedication_percent("warrior"), 15);
    assert_eq!(dedication_percent("builder"), 0);
    assert_eq!(dedication_trade_yields(&r, &g, p, foreign).gold, 300);
    assert_eq!(dedication_trade_yields(&r, &g, p, c).gold, 0);
    assert!(trader_plunder_immune(&g, p));
}
#[test]
fn era_thresholds_remember_golden_dark_history_at_scaled_world_era_deadlines() {
    let (r, mut g, p, _, _) = fixture();
    g.systems.environment.speed_percent = 200;
    award_era_score(&mut g, p, 30, "score fixture");
    g.turn = 120;
    on_round(&r, &mut g);
    assert_eq!(g.world.era, Era::Ancient);
    g.turn = 121;
    on_round(&r, &mut g);
    let e = &g.systems.environment.eras[&p];
    assert_eq!(e.age, Age::Golden);
    assert_eq!(e.golden_ages, 1);
    assert_eq!(e.dark_threshold, 20);
    assert_eq!(e.golden_threshold, 34);
    assert_eq!(loyalty_pressure_multiplier(&g, p), 150);
    assert!(!dark_policy_available(&g, p));
    g.turn = 241;
    on_round(&r, &mut g);
    assert_eq!(g.systems.environment.eras[&p].age, Age::Dark);
    assert_eq!(loyalty_pressure_multiplier(&g, p), 50);
    assert!(dark_policy_available(&g, p));
}

#[test]
fn great_bath_protects_connected_river_and_adds_city_faith() {
    let (r, mut g, _, c, d) = fixture();
    let plot = g.cities.get(c).unwrap().plot;
    g.board.get_mut(plot).unwrap().feature = Some(Feature::Floodplains);
    g.board.get_mut(plot).unwrap().wonder = Some(WonderKind::GreatBath);
    g.world.wonders.insert(WonderKind::GreatBath, c);
    resolve_disaster(&r, &mut g, DisasterKind::Flood, plot, 3);
    assert!(!g.districts.get(d).unwrap().pillaged);
    assert_eq!(g.cities.get(c).unwrap().population, 6);
    assert_eq!(plot_yield_adjustment(&g, plot).faith, 100);
    assert_eq!(g.systems.environment.hazards[&plot].fertility.food, 50);
}

#[test]
fn natural_drought_centers_require_a_complete_ring_of_dry_grassland_or_plains() {
    let (_, mut game, _, _, _) = fixture();
    let center = PlotId(game.board.width + 3);
    let neighbors = game.board.neighbors(center);
    assert_eq!(neighbors.len(), 6);
    let kind = DisasterKind::Drought;
    game.board.clear_rivers();
    game.systems.geography.river_names.clear();
    for tile in &mut game.board.plots {
        tile.terrain = Terrain::Grassland;
    }
    for id in std::iter::once(center).chain(neighbors.iter().copied()) {
        *game.board.get_mut(id).unwrap() = Plot {
            terrain: Terrain::Plains,
            ..Plot::default()
        };
    }
    assert!(disaster_eligible(&game, kind, center));
    for terrain in [Terrain::Desert, Terrain::Tundra, Terrain::Mountain] {
        game.board.get_mut(center).unwrap().terrain = terrain;
        assert!(!disaster_eligible(&game, kind, center));
        assert!(disaster_footprint(&game, kind, center).is_empty());
    }
    game.board.get_mut(center).unwrap().terrain = Terrain::Grassland;
    game.board.get_mut(center).unwrap().hills = true;
    assert!(disaster_eligible(&game, kind, center));
    game.board.get_mut(center).unwrap().feature = Some(Feature::Marsh);
    assert!(!disaster_eligible(&game, kind, center));
    game.board.get_mut(center).unwrap().feature = None;
    game.board.get_mut(neighbors[0]).unwrap().feature = Some(Feature::Woods);
    assert!(!disaster_eligible(&game, kind, center));
    game.board.get_mut(neighbors[0]).unwrap().feature = None;
    game.board.get_mut(neighbors[1]).unwrap().hills = true;
    assert!(disaster_eligible(&game, kind, center));
    game.board.get_mut(neighbors[2]).unwrap().terrain = Terrain::Desert;
    assert!(!disaster_eligible(&game, kind, center));
    game.board.get_mut(neighbors[2]).unwrap().terrain = Terrain::Plains;
    game.board.get_mut(neighbors[0]).unwrap().river = true;
    assert!(!disaster_eligible(&game, kind, center));
    game.board.get_mut(neighbors[0]).unwrap().river = false;
    game.board.get_mut(neighbors[0]).unwrap().terrain = Terrain::Coast;
    assert!(!disaster_eligible(&game, kind, center));

    let mut affected: Vec<_> = disaster_footprint(&game, kind, center);
    let mut expected = neighbors[1..].to_vec();
    expected.push(center);
    expected.sort_unstable();
    assert_eq!(affected, expected);
    game.board.get_mut(neighbors[0]).unwrap().terrain = Terrain::Plains;
    affected = disaster_footprint(&game, kind, center);
    assert!(affected.contains(&neighbors[0]));
}

#[test]
fn drought_food_protection_preserves_terrain_yields_but_does_not_prevent_damage() {
    use c6_sim::{production::ConstructionStatus, query::tile_yields};
    let (rules, mut game, actor, city, district) = fixture();
    let center = PlotId(game.board.width + 3);
    let neighbors = game.board.neighbors(center);
    let [farm, mine, stepwell, woods, rainforest, marsh] = neighbors[..] else {
        panic!("a full dry ring is required");
    };
    for id in std::iter::once(center).chain(neighbors) {
        *game.board.get_mut(id).unwrap() = Plot {
            terrain: Terrain::Plains,
            owner: Some(actor),
            ..Plot::default()
        };
    }
    for (id, kind) in [
        (farm, "farm"),
        (mine, "mine"),
        (stepwell, "stepwell"),
        (woods, "camp"),
    ] {
        game.board.get_mut(id).unwrap().improvement = Some(Improvement {
            kind: kind.into(),
            pillaged: false,
        });
    }
    for (id, feature) in [
        (woods, Feature::Woods),
        (rainforest, Feature::Rainforest),
        (marsh, Feature::Marsh),
    ] {
        game.board.get_mut(id).unwrap().feature = Some(feature);
    }
    let farm_tile = game.board.get_mut(farm).unwrap();
    farm_tile.road = c6_sim::RouteTier::Ancient;
    game.cities.get_mut(city).unwrap().territory.insert(farm);
    let unit = game.units.iter().next().unwrap().0;
    game.units.get_mut(unit).unwrap().plot = center;
    let unit_hp = game.units.get(unit).unwrap().hp;
    game.districts.get_mut(district).unwrap().kind = DistrictKind::Aqueduct;
    let base_farm = tile_yields(&rules, &game, farm);
    let base_center = tile_yields(&rules, &game, center);
    assert_eq!(base_center.food, 100);
    assert_eq!(base_center.production, 100);

    resolve_disaster(&rules, &mut game, DisasterKind::Drought, center, 1);
    let after_center = tile_yields(&rules, &game, center);
    assert_eq!(after_center.food, 0);
    assert_eq!(after_center.production, base_center.production);
    let pillaged = |plot| {
        game.board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    };
    assert!(pillaged(farm));
    assert!(pillaged(woods));
    assert!(!pillaged(mine));
    assert!(!pillaged(stepwell));
    assert!(!game.board.get(farm).unwrap().route_is_pillaged());
    assert_eq!(game.units.get(unit).unwrap().hp, unit_hp);
    assert_eq!(game.cities.get(city).unwrap().population, 6);
    for plot in [woods, rainforest, marsh, stepwell] {
        assert_eq!(
            plot_yield_adjustment(&game, plot),
            c6_sim::yields::Yields::ZERO
        );
    }
    for protecting_kind in [
        DistrictKind::Aqueduct,
        DistrictKind::Bath,
        DistrictKind::Dam,
    ] {
        game.districts.get_mut(district).unwrap().kind = protecting_kind.into();
        assert_eq!(
            plot_yield_adjustment(&game, farm),
            c6_sim::yields::Yields::ZERO
        );
        assert_eq!(tile_yields(&rules, &game, farm).food, base_farm.food - 100);
    }
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(plot_yield_adjustment(&game, farm).food, -100);
    let district = game.districts.get_mut(district).unwrap();
    district.pillaged = false;
    district.construction = ConstructionStatus::Placed;
    assert_eq!(plot_yield_adjustment(&game, farm).food, -100);
    assert!(game.systems.congress.opportunities.iter().any(|o| matches!(
        o.kind,
        c6_sim::congress::EmergencyKind::Aid { victim } if victim == actor
    )));
}

fn river_board(game: &mut Game) {
    game.board =
        c6_sim::hex::Board::new(game.board.width, game.board.height, true, Plot::default());
    game.systems.environment.hazards.clear();
}

fn at(game: &Game, q: i32, r: i32) -> PlotId {
    game.board.id_at(c6_sim::hex::Hex { q, r }).unwrap()
}

/// An alternating series of edges separating two rows of banks.
fn add_river(game: &mut Game, start: i32, row: i32, length: i32) -> Vec<PlotId> {
    (start..start + length)
        .map(|q| {
            let near = at(game, q, row);
            for offset in 0..2 {
                let far = at(game, q + offset, row - 1);
                assert!(game.board.set_river(near, far, true));
                game.board.get_mut(far).unwrap().feature = Some(Feature::Floodplains);
            }
            game.board.get_mut(near).unwrap().feature = Some(Feature::Floodplains);
            near
        })
        .collect()
}

fn farm(game: &mut Game, plot: PlotId) {
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
}

#[test]
fn river_flood_extent_follows_edges_over_wrap_and_skips_neighboring_rivers() {
    let (rules, mut game, _, _, _) = fixture();
    river_board(&mut game);
    let start = game.board.width as i32 - 3;
    let main = add_river(&mut game, start, 4, 8);
    let other = add_river(&mut game, start, 6, 3);
    let dry_bank = at(&game, start + 2, 3);
    game.board.get_mut(dry_bank).unwrap().feature = None;
    assert!(!disaster_eligible(&game, DisasterKind::Flood, dry_bank));

    let source = main[2];
    assert!(river_corridor(&game, source).contains(&main[0]));
    assert!(river_corridor(&game, source).contains(&dry_bank));
    assert!(
        other
            .iter()
            .all(|p| !river_corridor(&game, source).contains(p)),
        "adjacent rivers with no shared vertices are separate"
    );
    let rng = game.rng.clone();
    for (severity, size) in [(1, 4), (2, 8), (3, 12)] {
        resolve_disaster(&rules, &mut game, DisasterKind::Flood, source, severity);
        let Some(Event::Disaster { affected, .. }) = game.systems.environment.events.last() else {
            panic!("river flood missing");
        };
        assert_eq!(affected.len(), size);
        assert!(affected.contains(&source));
        assert!(!affected.contains(&dry_bank));
        assert!(other.iter().all(|plot| !affected.contains(plot)));
        assert!(affected.windows(2).all(|pair| pair[0] < pair[1]));
    }
    assert_eq!(game.rng, rng);
}

#[test]
fn river_flood_pillages_one_building_by_base_production_cost() {
    let (rules, mut game, actor, city, _) = fixture();
    river_board(&mut game);
    let river = add_river(&mut game, 4, 6, 4);
    let [campus, holy_site, center_plot, encampment] = river[..] else {
        unreachable!()
    };
    let campus_district =
        add_power_test_district(&mut game, city, campus, DistrictKind::Campus, None);
    let holy_district =
        add_power_test_district(&mut game, city, holy_site, DistrictKind::HolySite, None);
    let center_district = add_power_test_district(
        &mut game,
        city,
        center_plot,
        DistrictKind::CityCenter,
        Some("monument"),
    );
    let encampment_district = add_power_test_district(
        &mut game,
        city,
        encampment,
        DistrictKind::Encampment,
        Some("barracks"),
    );
    game.cities.get_mut(city).unwrap().plot = center_plot;
    game.board.get_mut(center_plot).unwrap().city = Some(city);
    for (district, keys) in [
        (campus_district, ["research_lab", "library", "university"]),
        (holy_district, ["temple", "dar_e_mehr", "shrine"]),
    ] {
        for key in keys {
            game.districts
                .get_mut(district)
                .unwrap()
                .buildings
                .install(key.into());
        }
    }
    let civilization = std::mem::replace(
        &mut game.players.get_mut(actor).unwrap().civilization,
        "egypt".into(),
    );
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, campus, 3);
    let district = game.districts.get(campus_district).unwrap();
    assert!(!district.pillaged);
    assert!(district.buildings.is_unpillaged("research_lab"));
    game.players.get_mut(actor).unwrap().civilization = civilization;

    resolve_disaster(&rules, &mut game, DisasterKind::Flood, campus, 3);
    let district = game.districts.get(campus_district).unwrap();
    assert!(district.pillaged);
    assert!(district.buildings.is_pillaged("research_lab"));
    assert!(district.buildings.is_unpillaged("university"));
    assert!(district.buildings.is_unpillaged("library"));
    assert_eq!(
        game.districts
            .get(holy_district)
            .unwrap()
            .buildings
            .pillaged()
            .count(),
        0
    );
    assert!(
        game.districts
            .get(center_district)
            .unwrap()
            .buildings
            .is_unpillaged("monument")
    );
    assert!(
        game.districts
            .get(encampment_district)
            .unwrap()
            .buildings
            .is_unpillaged("barracks")
    );

    let mut loaded: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
    resolve_disaster(&rules, &mut loaded, DisasterKind::Flood, campus, 1);
    let buildings = &loaded.districts.get(campus_district).unwrap().buildings;
    assert!(buildings.is_pillaged("research_lab"));
    assert!(buildings.is_pillaged("university"));
    assert!(buildings.is_unpillaged("library"));
}

#[test]
fn great_bath_faith_counts_all_floods_on_each_city_tiles_river() {
    let (rules, mut game, actor, city, _) = fixture();
    river_board(&mut game);
    let main = add_river(&mut game, 4, 6, 7);
    let other = add_river(&mut game, 4, 8, 2);
    let [bath, outside_city, near_city_plot] = main[..3] else {
        unreachable!()
    };
    let far_city_plot = main[6];
    let other_river_city_plot = other[0];
    let coarse = at(&game, 6, 9);
    game.board.get_mut(coarse).unwrap().river = true;
    for plot in [
        bath,
        near_city_plot,
        far_city_plot,
        other_river_city_plot,
        coarse,
    ] {
        game.cities.get_mut(city).unwrap().territory.insert(plot);
        game.board.get_mut(plot).unwrap().owner = Some(actor);
    }
    let civilization = std::mem::replace(
        &mut game.players.get_mut(actor).unwrap().civilization,
        "egypt".into(),
    );
    assert_eq!(river_flood_protection(&game, bath), (false, false));
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, bath, 2);
    game.players.get_mut(actor).unwrap().civilization = civilization;
    resolve_disaster(
        &rules,
        &mut game,
        DisasterKind::Flood,
        other_river_city_plot,
        2,
    );
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, coarse, 2);

    game.board.get_mut(bath).unwrap().wonder = Some(WonderKind::GreatBath);
    game.world.wonders.insert(WonderKind::GreatBath, city);
    assert_eq!(plot_yield_adjustment(&game, bath).faith, 100);
    assert_eq!(plot_yield_adjustment(&game, far_city_plot).faith, 100);
    assert_eq!(
        plot_yield_adjustment(&game, other_river_city_plot).faith,
        100
    );
    assert_eq!(game.systems.environment.hazards[&coarse].river_floods, 1);
    assert_eq!(plot_yield_adjustment(&game, coarse).faith, 0);
    let campus = add_power_test_district(
        &mut game,
        city,
        near_city_plot,
        DistrictKind::Campus,
        Some("library"),
    );
    farm(&mut game, outside_city);
    farm(&mut game, other_river_city_plot);
    let mut unindexed = game.clone();
    unindexed.systems.environment.river_flood_history = None;
    resolve_disaster(&rules, &mut unindexed, DisasterKind::Flood, bath, 2);
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, bath, 2);
    assert_eq!(
        unindexed.systems.environment.river_flood_history,
        game.systems.environment.river_flood_history
    );
    assert!(
        game.districts
            .get(campus)
            .unwrap()
            .building_operational("library")
    );
    resolve_disaster(
        &rules,
        &mut game,
        DisasterKind::Flood,
        other_river_city_plot,
        2,
    );

    let outside = game.board.get(outside_city).unwrap();
    assert!(!outside.improvement.as_ref().unwrap().pillaged);
    assert_eq!(plot_yield_adjustment(&game, outside_city).faith, 0);
    assert_eq!(plot_yield_adjustment(&game, outside_city).food, 150);
    assert_eq!(plot_yield_adjustment(&game, outside_city).production, 150);
    assert!(
        game.board
            .get(other_river_city_plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(
        plot_yield_adjustment(&game, other_river_city_plot).faith,
        200
    );
    assert_eq!(plot_yield_adjustment(&game, near_city_plot).faith, 200);
    assert_eq!(plot_yield_adjustment(&game, far_city_plot).faith, 200);
    assert_eq!(
        game.systems.environment.hazards[&near_city_plot].river_floods,
        2
    );
    assert!(
        !game
            .systems
            .environment
            .hazards
            .contains_key(&far_city_plot)
    );

    let dam = add_power_test_district(&mut game, city, main[5], DistrictKind::Dam, None);
    assert_eq!(river_flood_protection(&game, bath), (true, false));
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, bath, 2);
    assert_eq!(plot_yield_adjustment(&game, near_city_plot).faith, 300);
    assert_eq!(plot_yield_adjustment(&game, far_city_plot).faith, 300);
    game.districts.get_mut(dam).unwrap().pillaged = true;

    assert_eq!(river_flood_protection(&game, bath), (false, true));
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, bath, 3);
    assert_eq!(plot_yield_adjustment(&game, near_city_plot).faith, 400);
    game.players.get_mut(actor).unwrap().visible.extend([
        coarse,
        far_city_plot,
        outside_city,
        other_river_city_plot,
    ]);
    let sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let view = sim.player_view().unwrap();
    for (plot, faith) in [
        (far_city_plot, 400),
        (other_river_city_plot, 200),
        (outside_city, 0),
        (coarse, 0),
    ] {
        let hazard = view.visible_hazard_at(plot).unwrap();
        assert_eq!(hazard.fertility.faith, faith);
        assert_eq!(hazard.river_floods, 0);
        let serialized = serde_json::to_string(&hazard).unwrap();
        assert!(!serialized.contains("river_floods"));
        assert!(!serialized.contains("river_flood_history"));
    }
    let mut game = sim.game;
    game.cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(outside_city);
    game.board.get_mut(outside_city).unwrap().owner = Some(actor);
    let loaded: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    assert_eq!(plot_yield_adjustment(&loaded, outside_city).faith, 400);
    assert_eq!(plot_yield_adjustment(&loaded, far_city_plot).faith, 400);
}

#[test]
fn great_bath_uses_only_the_first_river_at_an_overlapping_floodplain() {
    let (rules, mut game, actor, city, _) = fixture();
    river_board(&mut game);
    let shared = at(&game, 4, 9);
    let first = at(&game, 5, 8);
    let second = at(&game, 3, 9);
    let second_bank = at(&game, 3, 10);
    assert!(game.board.set_river(shared, first, true));
    assert!(game.board.set_river(shared, second, true));
    assert!(game.board.set_river(shared, second_bank, true));
    for plot in [shared, first, second, second_bank] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.feature = Some(Feature::Floodplains);
        game.cities.get_mut(city).unwrap().territory.insert(plot);
    }
    game.board.get_mut(first).unwrap().wonder = Some(WonderKind::GreatBath);
    game.world.wonders.insert(WonderKind::GreatBath, city);

    resolve_disaster(&rules, &mut game, DisasterKind::Flood, second, 1);
    assert_eq!(plot_yield_adjustment(&game, second).faith, 100);
    assert_eq!(plot_yield_adjustment(&game, shared).faith, 0);
    assert_eq!(game.systems.environment.hazards[&shared].river_floods, 1);
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, first, 1);
    assert_eq!(plot_yield_adjustment(&game, first).faith, 100);
    assert_eq!(plot_yield_adjustment(&game, shared).faith, 100);
    assert_eq!(game.systems.environment.hazards[&shared].river_floods, 1);
}

#[test]
fn explicit_rivers_use_their_own_floodplains_and_history_at_a_shared_bank() {
    let (rules, mut game, actor, city, _) = fixture();
    river_board(&mut game);
    let shared = at(&game, 4, 9);
    let first_bank = at(&game, 5, 8);
    let second_bank = at(&game, 4, 8);
    let extra_bank = at(&game, 2, 8);
    let first = RiverId(12);
    let second = RiverId(2);
    assert!(game.board.register_river(first));
    assert!(game.board.set_river_id(shared, second_bank, second));
    assert!(game.board.set_river_id(shared, first_bank, first));
    assert!(game.board.set_river_id(extra_bank, at(&game, 2, 7), second));
    assert!(
        game.board
            .set_river_floodplains(first, [shared, first_bank])
    );
    assert!(
        game.board
            .set_river_floodplains(second, [shared, second_bank])
    );
    for plot in [shared, first_bank, second_bank, extra_bank] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.feature = Some(Feature::Floodplains);
        game.cities.get_mut(city).unwrap().territory.insert(plot);
    }

    assert_eq!(game.board.river_ids_at(shared), [second, first]);
    assert_eq!(game.board.first_floodplain_river(shared), Some(first));
    assert_eq!(river_flood_candidates(&game, second), [second_bank, shared]);
    assert_eq!(
        river_flood_footprint(&game, second, shared),
        [second_bank, shared]
    );
    assert_eq!(
        disaster_footprint(&game, DisasterKind::Flood, shared),
        [first_bank, shared]
    );
    assert!(!disaster_eligible(&game, DisasterKind::Flood, extra_bank));
    assert!(!resolve_river_flood(
        &rules, &mut game, second, first_bank, 1
    ));
    assert_eq!(river_flood_count(&game, second), 0);

    assert!(resolve_river_flood(&rules, &mut game, second, shared, 1));
    assert!(matches!(
        game.systems.environment.events.last(),
        Some(Event::Disaster { river: Some(id), epicenter, .. })
            if *id == second && *epicenter == shared
    ));
    assert_eq!(river_flood_count(&game, first), 0);
    assert_eq!(river_flood_count(&game, second), 1);
    game.board.get_mut(first_bank).unwrap().wonder = Some(WonderKind::GreatBath);
    game.world.wonders.insert(WonderKind::GreatBath, city);
    assert_eq!(plot_yield_adjustment(&game, first_bank).faith, 0);
    assert_eq!(plot_yield_adjustment(&game, shared).faith, 0);
    assert_eq!(plot_yield_adjustment(&game, second_bank).faith, 100);
    assert_eq!(plot_yield_adjustment(&game, extra_bank).faith, 0);

    assert!(
        game.board
            .set_river_floodplains(second, [shared, second_bank, extra_bank])
    );
    assert_eq!(plot_yield_adjustment(&game, extra_bank).faith, 100);
    let dam = add_power_test_district(&mut game, city, shared, DistrictKind::Dam, None);
    assert_eq!(river_flood_protection_for(&game, first), (true, false));
    assert_eq!(river_flood_protection_for(&game, second), (true, false));
    assert!(
        game.board
            .set_river_floodplains(second, [second_bank, extra_bank])
    );
    assert_eq!(river_flood_protection_for(&game, second), (false, false));
    assert!(
        game.board
            .set_river_floodplains(second, [shared, second_bank, extra_bank])
    );
    assert!(resolve_river_flood(&rules, &mut game, first, shared, 1));
    assert_eq!(river_flood_count(&game, first), 1);
    assert_eq!(river_flood_count(&game, second), 1);
    assert_eq!(plot_yield_adjustment(&game, shared).faith, 100);
    game.districts.get_mut(dam).unwrap().pillaged = true;
    assert_eq!(river_flood_protection_for(&game, first), (false, true));
}

#[test]
fn desertification_removes_capped_credits_and_preserves_regrowth_and_great_bath_faith() {
    let (rules, mut game, actor, city, _) = fixture();
    river_board(&mut game);
    let river = add_river(&mut game, 4, 6, 3);
    let (target, bath, volcano) = (river[0], river[2], at(&game, 3, 6));
    let explicit = Yields {
        food: 125,
        production: 275,
        gold: 50,
        faith: 25,
        ..Yields::ZERO
    };
    game.systems
        .environment
        .hazards
        .entry(target)
        .or_default()
        .fertility = explicit;

    // Start with regrown Woods, then author Floodplains on the same tile for this mixed-credit case.
    game.board.get_mut(target).unwrap().feature = Some(Feature::Woods);
    game.turn = 1;
    resolve_disaster(&rules, &mut game, DisasterKind::ForestFire, target, 1);
    game.turn = 4;
    game.rng.gameplay = c6_sim::rng::Rng::new(0);
    on_round(&rules, &mut game);
    game.turn = 7;
    game.rng.gameplay = c6_sim::rng::Rng::new(0);
    on_round(&rules, &mut game);
    let retained = Yields {
        food: 225,
        production: 375,
        ..explicit
    };
    assert_eq!(
        game.systems.environment.hazards[&target].fertility,
        retained
    );
    game.board.get_mut(target).unwrap().feature = Some(Feature::Floodplains);
    game.board.get_mut(volcano).unwrap().terrain = Terrain::Mountain;
    game.systems
        .environment
        .hazards
        .entry(volcano)
        .or_default()
        .volcano = true;
    game.cities
        .get_mut(city)
        .unwrap()
        .territory
        .extend([bath, target]);
    for plot in [target, bath] {
        game.board.get_mut(plot).unwrap().owner = Some(actor);
    }

    let mut phase_four = game.clone();
    phase_four.systems.environment.climate_phase = 4;
    resolve_disaster(&rules, &mut phase_four, DisasterKind::Flood, target, 2);
    assert_eq!(plot_yield_adjustment(&phase_four, target), retained);
    assert_eq!(
        phase_four.systems.environment.hazards[&target].river_floods,
        1
    );

    let rng = game.rng.clone();
    for (kind, epicenter, severity, food, production) in [
        (DisasterKind::Flood, target, 2, 100, 100),
        (DisasterKind::Volcano, volcano, 1, 200, 125),
        (DisasterKind::Storm, target, 1, 275, 125),
    ] {
        resolve_disaster(&rules, &mut game, kind, epicenter, severity);
        let credits = Yields {
            food,
            production,
            ..Yields::ZERO
        };
        let hazard = &game.systems.environment.hazards[&target];
        assert_eq!(hazard.desertifiable_fertility, credits);
        assert_eq!(hazard.fertility, retained + credits);
    }

    game.board.get_mut(bath).unwrap().wonder = Some(WonderKind::GreatBath);
    game.world.wonders.insert(WonderKind::GreatBath, city);
    game.players.get_mut(actor).unwrap().visible.insert(target);
    game.systems.environment.climate_phase = 4;
    // Select a successful Phase V roll at the round the fire has fully regrown.
    game.seed = 17;
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, target, 2);
    resolve_disaster(&rules, &mut game, DisasterKind::Tornado, target, 1);
    let before = Yields {
        food: 500,
        production: 500,
        faith: 225,
        ..explicit
    };
    assert_eq!(plot_yield_adjustment(&game, target), before);
    let sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let hazard = sim
        .player_view()
        .unwrap()
        .visible_hazard_at(target)
        .unwrap();
    assert_eq!(hazard.fertility, before);
    assert_eq!(hazard.desertifiable_fertility, Yields::ZERO);
    assert!(
        !serde_json::to_string(&hazard)
            .unwrap()
            .contains("weather_fertility")
    );
    let Simulator { rules, game } = sim;

    let mut saved = serde_json::to_value(&game).unwrap();
    let hazards = &mut saved["systems"]["environment"]["hazards"];
    assert_eq!(
        hazards[target.0.to_string()]["weather_fertility"]["food"],
        275
    );
    let mut loaded: Game = serde_json::from_value(saved.clone()).unwrap();
    saved["systems"]["environment"]["hazards"][target.0.to_string()]
        .as_object_mut()
        .unwrap()
        .remove("weather_fertility");
    let mut untracked: Game = serde_json::from_value(saved).unwrap();
    for restored in [&mut loaded, &mut untracked] {
        restored.systems.environment.climate_phase = 5;
        resolve_disaster(&rules, restored, DisasterKind::Tornado, target, 1);
        assert_eq!(restored.rng, rng);
    }
    let hazard = &loaded.systems.environment.hazards[&target];
    assert_eq!(hazard.fertility, retained);
    assert_eq!(hazard.desertifiable_fertility, Yields::ZERO);
    assert_eq!(hazard.river_floods, 2);
    assert!(hazard.volcanic_soil);
    assert_eq!(
        loaded.board.get(target).unwrap().feature,
        Some(Feature::Floodplains)
    );
    assert_eq!(
        plot_yield_adjustment(&loaded, target),
        Yields {
            faith: 225,
            ..retained
        }
    );
    assert_eq!(plot_yield_adjustment(&untracked, target), before);

    resolve_disaster(&rules, &mut loaded, DisasterKind::Volcano, volcano, 1);
    let fresh_credits = Yields {
        food: 100,
        production: 100,
        ..Yields::ZERO
    };
    let enriched = &loaded.systems.environment.hazards[&target];
    assert_eq!(enriched.desertifiable_fertility, fresh_credits);
    assert_eq!(enriched.fertility, retained + fresh_credits);
}

fn dam_order(plot: PlotId) -> Production {
    Production::District {
        kind: DistrictKind::Dam,
        plot,
        layout: Default::default(),
    }
}

fn complete_selection(rules: &Ruleset, game: &mut Game, city: CityId, item: &Production) {
    let cost = c6_sim::query::production_cost_in_city(rules, game, city, item).unwrap();
    c6_sim::production::add(rules, game, city, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        rules,
        game,
        city,
        &mut vec![]
    ));
}

#[test]
fn dam_placement_needs_two_sides_of_one_river_and_protection_follows_completion_and_repair() {
    use c6_sim::{production, query, tactics};

    let (rules, mut game, actor, city, _) = fixture();
    river_board(&mut game);
    let center = at(&game, 5, 8);
    let wet = add_river(&mut game, 4, 8, 2);
    let dam_site = wet[0];
    let target = at(&game, 4, 7);
    let other = add_river(&mut game, 6, 10, 1)[0];
    let dry = at(&game, 4, 9);
    let dry_other = at(&game, 3, 9);
    let dry_bend = at(&game, 5, 7);
    let one_side = at(&game, 5, 9);
    let coarse = at(&game, 6, 8);
    let across = at(&game, 6, 9);

    // Two nonconsecutive sides at one plot are still two separate rivers.
    for neighbor in [center, dry_other] {
        assert!(game.board.set_river(dry, neighbor, true));
    }
    // Use a separate one-edge bank and an adjacent coarse flag.
    assert!(game.board.set_river(one_side, across, true));
    game.board.get_mut(coarse).unwrap().river = true;
    game.cities.get_mut(city).unwrap().plot = center;
    for plot in [
        center, dam_site, target, other, dry, dry_bend, one_side, coarse,
    ] {
        game.cities.get_mut(city).unwrap().territory.insert(plot);
        game.board.get_mut(plot).unwrap().owner = Some(actor);
    }
    for plot in [dry, one_side, coarse] {
        game.board.get_mut(plot).unwrap().feature = Some(Feature::Floodplains);
    }
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(["buttress".into(), "electricity".into()]);
    game.board.get_mut(dry_bend).unwrap().feature = None;
    for plot in [dry, dry_bend, one_side, coarse] {
        assert!(
            query::can_place_district(&rules, &game, city, plot, DistrictKind::Dam).is_err(),
            "{plot:?}"
        );
    }

    let dam = dam_order(dam_site);
    assert!(production::select(&rules, &mut game, city, dam.clone()).is_ok());
    let id = game.board.get(dam_site).unwrap().district.unwrap();
    farm(&mut game, target);
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, target, 2);
    assert!(
        game.board
            .get(target)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(
        game.board.get(dam_site).unwrap().feature,
        Some(Feature::Floodplains)
    );
    complete_selection(&rules, &mut game, city, &dam);
    farm(&mut game, target);
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, target, 2);
    assert!(
        !game
            .board
            .get(target)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );

    let second_dam = dam_order(other);
    production::select(&rules, &mut game, city, second_dam.clone()).unwrap();
    complete_selection(&rules, &mut game, city, &second_dam);
    let second_id = game.board.get(other).unwrap().district.unwrap();
    game.districts.get_mut(id).unwrap().pillaged = true;
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, target, 2);
    assert!(
        game.board
            .get(target)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );

    let hydro = Production::Building("hydroelectric_dam".into());
    production::select(&rules, &mut game, city, hydro.clone()).unwrap();
    complete_selection(&rules, &mut game, city, &hydro);
    assert!(
        game.districts
            .get(second_id)
            .unwrap()
            .buildings
            .is_installed("hydroelectric_dam")
    );
    assert!(
        !game
            .districts
            .get(id)
            .unwrap()
            .buildings
            .is_installed("hydroelectric_dam")
    );

    let repair = Production::Repair(tactics::RepairTarget::District(id));
    production::select(&rules, &mut game, city, repair.clone()).unwrap();
    complete_selection(&rules, &mut game, city, &repair);
    farm(&mut game, target);
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, target, 2);
    assert!(
        !game
            .board
            .get(target)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert!(query::can_produce(&rules, &game, city, &hydro).is_err());
    game.districts.get_mut(second_id).unwrap().pillaged = true;
    assert!(query::can_produce(&rules, &game, city, &hydro).is_err());
}

#[test]
fn hydroelectric_grant_requires_an_operational_dam_and_is_unique_in_its_city() {
    use c6_sim::engine::grant_building;

    let (rules, mut game, _, city, _) = fixture();
    let key = "hydroelectric_dam";
    let damaged = add_power_test_district(&mut game, city, PlotId(1), DistrictKind::Dam, None);
    game.districts.get_mut(damaged).unwrap().pillaged = true;
    let before = serde_json::to_vec(&game).unwrap();
    assert!(grant_building(&rules, &mut game, city, key).is_err());
    assert_eq!(serde_json::to_vec(&game).unwrap(), before);

    let preferred = add_power_test_district(&mut game, city, PlotId(2), DistrictKind::Dam, None);
    let other = add_power_test_district(&mut game, city, PlotId(3), DistrictKind::Dam, None);
    game.cities.get_mut(city).unwrap().districts.reverse();
    assert!(grant_building(&rules, &mut game, city, key).unwrap());
    for id in [damaged, preferred, other] {
        assert_eq!(
            game.districts.get(id).unwrap().buildings.is_installed(key),
            id == preferred,
        );
    }

    game.districts.get_mut(damaged).unwrap().pillaged = false;
    game.districts.get_mut(preferred).unwrap().pillaged = true;
    let before = serde_json::to_vec(&game).unwrap();
    assert!(!grant_building(&rules, &mut game, city, key).unwrap());
    assert_eq!(serde_json::to_vec(&game).unwrap(), before);
}

fn dam_race() -> (c6_sim::Simulator, CityId, CityId, PlotId, PlotId) {
    use std::sync::Arc;

    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            natural_wonder_pool: Some(vec![]),
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = c6_sim::Simulator::new(rules, game).unwrap();
    let game = &mut sim.game;
    river_board(game);
    let sites = add_river(game, 3, 4, 6);
    let mut cities = Vec::new();
    for (actor, q, site) in [(PlayerId(0), 3, sites[0]), (PlayerId(1), 8, sites[5])] {
        let center = at(game, q, 5);
        let city = game.cities.insert(City {
            owner: actor,
            founder: actor,
            name: format!("City {}", actor.0),
            plot: center,
            population: 1,
            hp: 200,
            territory: [center, site].into(),
            ..City::default()
        });
        let district = game.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot: center,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        let t = game.board.get_mut(center).unwrap();
        t.city = Some(city);
        t.district = Some(district);
        t.owner = Some(actor);
        game.board.get_mut(site).unwrap().owner = Some(actor);
        let player = game.players.get_mut(actor).unwrap();
        player.technologies.insert("buttress".into());
        player.cities.push(city);
        player.capital = Some(city);
        cities.push(city);
    }
    (sim, cities[0], cities[1], sites[0], sites[5])
}

#[test]
fn the_first_completed_dam_clears_competing_production_and_queued_sites() {
    use c6_sim::{
        engine::{Command, Currency},
        production, query, tactics,
    };

    for finish in ["production", "purchase", "military engineer"] {
        let (mut sim, city, rival, here, there) = dam_race();
        let first = dam_order(here);
        let second = dam_order(there);
        let actor = sim.game.active_player;
        let rules = sim.rules.clone();
        let waiting_production = Production::Unit("scout".into());
        if finish == "purchase" {
            production::select(&rules, &mut sim.game, rival, second.clone()).unwrap();
            production::select(&rules, &mut sim.game, rival, waiting_production.clone()).unwrap();
            let rival_actor = sim.game.cities.get(rival).unwrap().owner;
            sim.game.active_player = rival_actor;
            c6_sim::visibility::refresh_visibility(&rules, &mut sim.game);
            sim.execute(
                rival_actor,
                Command::EditProductionQueue {
                    city: rival,
                    edit: production::QueueEdit::Append {
                        item: second.clone(),
                    },
                },
            )
            .unwrap();
            assert!(
                sim.game
                    .cities
                    .get(rival)
                    .unwrap()
                    .production_bank
                    .queue
                    .contains(&second)
            );
            sim.game.active_player = actor;
        } else {
            production::select(&rules, &mut sim.game, rival, second.clone()).unwrap();
        }
        let rival_site = sim.game.board.get(there).unwrap().district.unwrap();
        match finish {
            "purchase" => {
                let player = sim.game.players.get_mut(actor).unwrap();
                player.gold.set_cents(1_000_000);
                player.governors.push(Governor {
                    kind: "reyna".into(),
                    city: Some(city),
                    promotions: [
                        "harbormaster".into(),
                        "tax_collector".into(),
                        "contractor".into(),
                    ]
                    .into(),
                    established_turn: sim.game.turn,
                    ..Governor::default()
                });
                sim.game.cities.get_mut(city).unwrap().governor = Some("reyna".into());
                c6_sim::visibility::refresh_visibility(&rules, &mut sim.game);
                sim.execute(
                    actor,
                    Command::Purchase {
                        city,
                        item: first.clone(),
                        currency: Currency::Gold,
                    },
                )
                .unwrap();
            }
            "production" => {
                production::select(&rules, &mut sim.game, city, first.clone()).unwrap();
                complete_selection(&rules, &mut sim.game, city, &first);
            }
            "military engineer" => {
                production::select(&rules, &mut sim.game, city, first.clone()).unwrap();
                let cost = query::production_cost_in_city(&rules, &sim.game, city, &first).unwrap();
                production::add(&rules, &mut sim.game, city, cost - 1).unwrap();
                let worker = sim.game.units.insert(Unit {
                    kind: "military_engineer".into(),
                    owner: actor,
                    plot: here,
                    hp: 100,
                    charges: 1,
                    movement: c6_sim::MovementPoints::from_whole(2),
                    ..Default::default()
                });
                sim.game.players.get_mut(actor).unwrap().units.push(worker);
                let cmd = tactics::Command::Engineer {
                    unit: worker,
                    work: tactics::EngineerWork::Contribute { city },
                };
                tactics::validate(&rules, &sim.game, actor, &cmd).unwrap();
                tactics::apply(&rules, &mut sim.game, actor, cmd);
            }
            _ => unreachable!(),
        }
        let winning_site = sim.game.board.get(here).unwrap().district.unwrap();
        assert!(
            production::district_operational(sim.game.districts.get(winning_site).unwrap()),
            "{finish}"
        );
        assert!(!sim.game.districts.contains(rival_site));
        assert_eq!(sim.game.board.get(there).unwrap().district, None);
        assert_eq!(
            sim.game.board.get(there).unwrap().feature,
            Some(Feature::Floodplains)
        );
        let losing_city = sim.game.cities.get(rival).unwrap();
        assert_eq!(
            losing_city.production.as_ref(),
            (finish == "purchase").then_some(&waiting_production),
        );
        assert!(losing_city.production_bank.investment(&second).is_none());
        assert!(!losing_city.production_bank.queue.contains(&second));
        sim.game.districts.get_mut(winning_site).unwrap().pillaged = true;
        assert!(query::can_produce(&rules, &sim.game, rival, &second).is_ok());
    }
}

fn register_dam_bend(game: &mut Game, plot: PlotId, river: RiverId) {
    let hex = game.board.geometry().hex(plot).unwrap();
    for other in [hex.neighbor(1), hex.neighbor(2)] {
        let other = game.board.id_at(other).unwrap();
        assert!(game.board.set_river_id(plot, other, river));
    }
}

#[test]
fn dam_placement_selects_first_membership_before_checking_its_edges() {
    use c6_sim::query::can_place_district;

    let (mut sim, city, rival, here, there) = dam_race();
    let first = RiverId(90);
    let second = RiverId(2);
    let board = &mut sim.game.board;
    assert!(board.register_river(first));
    assert!(board.register_river(second));
    register_dam_bend(&mut sim.game, here, second);
    let hex = sim.game.board.geometry().hex(here).unwrap();
    let third_bank = sim.game.board.id_at(hex.neighbor(0)).unwrap();
    let board = &mut sim.game.board;
    assert!(board.set_river_id(here, third_bank, first));
    assert!(board.set_river_floodplains(first, [here]));
    assert!(board.set_river_floodplains(second, [here]));
    assert_eq!(board.river_ids_at(here), &[second, first]);

    let placement = |game: &Game, city, plot| {
        can_place_district(&sim.rules, game, city, plot, DistrictKind::Dam)
    };
    assert!(
        placement(&sim.game, city, here)
            .unwrap_err()
            .contains("two sides")
    );
    assert!(placement(&sim.game, rival, there).is_ok());

    assert!(sim.game.board.set_river_floodplains(first, [there]));
    assert!(placement(&sim.game, city, here).is_ok());
    // The earlier membership now overrides the eligible unassigned bend.
    assert!(placement(&sim.game, rival, there).is_err());

    assert!(sim.game.board.set_river_floodplains(first, []));
    register_dam_bend(&mut sim.game, there, first);
    // Explicit edges without a Floodplains membership cannot supply the legacy fallback.
    assert!(placement(&sim.game, rival, there).is_err());
}

#[test]
fn dam_placement_checks_every_selected_river_member_and_owner() {
    use c6_sim::{production, query};

    let (mut sim, city, rival, here, shared) = dam_race();
    let foreign_river = RiverId(50);
    let local_river = RiverId(7);
    register_dam_bend(&mut sim.game, shared, foreign_river);
    register_dam_bend(&mut sim.game, here, local_river);
    assert!(
        sim.game
            .board
            .set_river_floodplains(foreign_river, [shared])
    );
    assert!(
        sim.game
            .board
            .set_river_floodplains(local_river, [here, shared])
    );
    let foreign = dam_order(shared);
    let local = dam_order(here);
    let rules = sim.rules.clone();
    production::select(&rules, &mut sim.game, rival, foreign.clone()).unwrap();
    let dam = sim.game.board.get(shared).unwrap().district.unwrap();

    assert!(query::can_produce(&rules, &sim.game, city, &local).is_ok());
    assert!(query::can_place_district(&rules, &sim.game, rival, shared, DistrictKind::Dam).is_ok());
    complete_selection(&rules, &mut sim.game, rival, &foreign);
    assert!(query::can_produce(&rules, &sim.game, city, &local).is_err());

    sim.game.districts.get_mut(dam).unwrap().pillaged = true;
    assert!(query::can_produce(&rules, &sim.game, city, &local).is_ok());
    let actor = sim.game.active_player;
    let other = sim.game.cities.get(rival).unwrap().owner;
    sim.game.cities.get_mut(rival).unwrap().owner = actor;
    sim.game.board.get_mut(shared).unwrap().owner = Some(actor);
    sim.game.players.get_mut(other).unwrap().cities.clear();
    sim.game.players.get_mut(actor).unwrap().cities.push(rival);
    assert!(query::can_produce(&rules, &sim.game, city, &local).is_err());
    sim.game.districts.get_mut(dam).unwrap().construction = production::ConstructionStatus::Placed;
    assert!(query::can_produce(&rules, &sim.game, city, &local).is_err());
    assert!(query::can_place_district(&rules, &sim.game, rival, shared, DistrictKind::Dam).is_ok());
}

#[test]
fn dam_completion_removes_only_matching_selected_rivers_in_other_cities() {
    use c6_sim::production;

    let (mut sim, city, rival, here, shared) = dam_race();
    let competing = at(&sim.game, 6, 4);
    let same_city = at(&sim.game, 4, 4);
    let operational = at(&sim.game, 5, 4);
    for (site, city) in [(competing, rival), (same_city, city)] {
        let city = sim.game.cities.get_mut(city).unwrap();
        city.territory.insert(site);
        sim.game.board.get_mut(site).unwrap().owner = Some(city.owner);
    }
    let foreign_river = RiverId(90);
    let river = RiverId(4);
    let alternate = RiverId(40);
    register_dam_bend(&mut sim.game, shared, foreign_river);
    register_dam_bend(&mut sim.game, here, river);
    register_dam_bend(&mut sim.game, competing, river);
    register_dam_bend(&mut sim.game, same_city, alternate);
    assert!(
        sim.game
            .board
            .set_river_floodplains(foreign_river, [shared])
    );
    assert!(
        sim.game
            .board
            .set_river_floodplains(river, [here, competing])
    );
    assert!(sim.game.board.set_river_floodplains(alternate, [same_city]));

    let rules = sim.rules.clone();
    for (city, plot) in [
        (rival, shared),
        (rival, competing),
        (city, same_city),
        (city, here),
    ] {
        production::select(&rules, &mut sim.game, city, dam_order(plot)).unwrap();
        production::add(&rules, &mut sim.game, city, 2).unwrap();
    }
    let losing_id = sim.game.board.get(competing).unwrap().district.unwrap();

    // These sites now belong to the same member list. An exact recheck
    // admits the existing site despite the other same-owner commitment.
    assert!(
        sim.game
            .board
            .set_river_floodplains(river, [here, competing, shared, same_city, operational])
    );
    register_dam_bend(&mut sim.game, same_city, river);
    assert!(c6_sim::query::can_produce(&rules, &sim.game, city, &dam_order(here)).is_ok());

    // A completed operational member vetoes rechecking placement, while
    // ready production finishes the previously committed Dam.
    let installed =
        add_power_test_district(&mut sim.game, rival, operational, DistrictKind::Dam, None);
    assert!(c6_sim::query::can_produce(&rules, &sim.game, city, &dam_order(here)).is_err());
    complete_selection(&rules, &mut sim.game, city, &dam_order(here));
    assert!(production::district_operational(
        sim.game.districts.get(installed).unwrap()
    ));
    assert!(!sim.game.districts.contains(losing_id));
    assert_eq!(sim.game.board.get(competing).unwrap().district, None);
    let state = sim.game.cities.get(rival).unwrap();
    assert!(state.production.is_none());
    assert!(
        state
            .production_bank
            .investment(&dam_order(competing))
            .is_none()
    );
    for (city, plot) in [(rival, shared), (city, same_city)] {
        let district = sim.game.board.get(plot).unwrap().district.unwrap();
        assert!(!production::district_completed(
            sim.game.districts.get(district).unwrap()
        ));
        assert_eq!(
            sim.game
                .cities
                .get(city)
                .unwrap()
                .production_bank
                .invested(&dam_order(plot)),
            2
        );
    }
}

#[test]
fn dam_repair_keeps_other_cities_unfinished_dams_on_that_river() {
    use c6_sim::{production, tactics::RepairTarget};

    let (mut sim, city, rival, here, there) = dam_race();
    let river = RiverId(17);
    register_dam_bend(&mut sim.game, here, river);
    register_dam_bend(&mut sim.game, there, river);
    assert!(sim.game.board.set_river_floodplains(river, [here, there]));

    let rules = sim.rules.clone();
    let first = dam_order(here);
    production::select(&rules, &mut sim.game, city, first.clone()).unwrap();
    complete_selection(&rules, &mut sim.game, city, &first);
    let id = sim.game.board.get(here).unwrap().district.unwrap();
    sim.game.districts.get_mut(id).unwrap().pillaged = true;

    let competing = dam_order(there);
    production::select(&rules, &mut sim.game, rival, competing.clone()).unwrap();
    production::add(&rules, &mut sim.game, rival, 2).unwrap();
    let rival_id = sim.game.board.get(there).unwrap().district.unwrap();

    let repair = Production::Repair(RepairTarget::District(id));
    production::select(&rules, &mut sim.game, city, repair.clone()).unwrap();
    complete_selection(&rules, &mut sim.game, city, &repair);
    assert!(production::district_operational(
        sim.game.districts.get(id).unwrap()
    ));
    assert!(!production::district_completed(
        sim.game.districts.get(rival_id).unwrap()
    ));
    let rival = sim.game.cities.get(rival).unwrap();
    assert_eq!(rival.production, Some(competing.clone()));
    assert_eq!(rival.production_bank.invested(&competing), 2);
}

#[test]
fn explicit_dam_offers_are_identical_under_hidden_river_memberships_and_blockers() {
    use c6_sim::{action_space::Availability, engine::Command, player_view::ConstructionMethod};

    let (mut sim, city, rival, here, there) = dam_race();
    let hidden = RiverId(70);
    let river = RiverId(6);
    assert!(sim.game.board.register_river(hidden));
    register_dam_bend(&mut sim.game, here, river);
    assert!(sim.game.board.set_river_floodplains(river, [here, there]));
    let actor = sim.game.active_player;
    let mut concealed = sim.game.board.neighbors(there);
    concealed.push(there);
    let chart = |game: &mut Game, show_all: bool| {
        let known: std::collections::BTreeMap<_, _> = game
            .board
            .ids()
            .filter(|p| show_all || !concealed.contains(p))
            .map(|p| (p, game.board.get(p).unwrap().clone()))
            .collect();
        let player = game.players.get_mut(actor).unwrap();
        player.discovered = known.keys().copied().collect();
        player.visible = known.keys().copied().collect();
        player.known_plots = known.into();
    };
    chart(&mut sim.game, false);
    let item = dam_order(here);
    let command = Command::SetProduction {
        city,
        production: item.clone(),
    };
    let offered = |sim: &Simulator| {
        let view = sim.player_view().unwrap();
        let choice = view.assess_construction(city, &item, ConstructionMethod::Select);
        let offer = view.action_space().unwrap().availability(&command).cloned();
        (choice, offer)
    };
    let baseline = offered(&sim);
    assert!(matches!(baseline.1, Some(Availability::Conditional { .. })));
    sim.validate(actor, &command).unwrap();

    register_dam_bend(&mut sim.game, there, hidden);
    assert!(sim.game.board.set_river_floodplains(hidden, [here, there]));
    assert_eq!(offered(&sim), baseline);
    assert!(
        sim.validate(actor, &command)
            .unwrap_err()
            .to_string()
            .contains("two sides")
    );

    assert!(sim.game.board.set_river_floodplains(hidden, [there]));
    chart(&mut sim.game, true);
    let hide_bank = |game: &mut Game| {
        game.players.get_mut(actor).unwrap().visible.remove(&there);
    };
    hide_bank(&mut sim.game);
    let fogged_baseline = offered(&sim);
    assert!(matches!(
        fogged_baseline.1,
        Some(Availability::Conditional { .. })
    ));
    sim.validate(actor, &command).unwrap();
    let blocker = add_power_test_district(&mut sim.game, rival, there, DistrictKind::Dam, None);
    assert_eq!(offered(&sim), fogged_baseline);
    assert!(
        sim.validate(actor, &command)
            .unwrap_err()
            .to_string()
            .contains("Dam placement unavailable")
    );

    chart(&mut sim.game, true);
    assert!(offered(&sim).1.is_none());
    hide_bank(&mut sim.game);
    assert_eq!(offered(&sim), fogged_baseline);
    sim.game.districts.get_mut(blocker).unwrap().pillaged = true;
    assert_eq!(offered(&sim), fogged_baseline);
    sim.validate(actor, &command).unwrap();
    chart(&mut sim.game, true);
    assert_eq!(offered(&sim).1, Some(Availability::Known));
}

#[test]
fn dam_choices_distinguish_missing_local_edges_from_a_rival_dam_in_fog() {
    use c6_sim::{
        action_space::Availability, engine::Command, player_view::ConstructionMethod, production,
    };
    let (mut sim, city, rival, here, there) = dam_race();
    let actor = sim.game.active_player;
    let rules = sim.rules.clone();
    let item = dam_order(here);
    let command = Command::SetProduction {
        city,
        production: item.clone(),
    };
    let set_chart = |game: &mut Game, uncharted, visible_rival: bool| {
        let known: std::collections::BTreeMap<_, _> = game
            .board
            .ids()
            .filter(|&p| Some(p) != uncharted)
            .map(|p| (p, game.board.get(p).unwrap().clone()))
            .collect();
        let player = game.players.get_mut(actor).unwrap();
        player.discovered = known.keys().copied().collect();
        player.visible = known
            .keys()
            .copied()
            .filter(|&p| p != there || visible_rival)
            .collect();
        player.known_plots = known.into();
        if !visible_rival {
            player.known_plots.get_mut(&there).unwrap().district = None;
        }
    };
    let choice = |sim: &c6_sim::Simulator| {
        sim.player_view()
            .unwrap()
            .assess_construction(city, &item, ConstructionMethod::Select)
            .ok()
            .map(|choice| choice.availability)
    };
    set_chart(&mut sim.game, None, true);
    assert_eq!(choice(&sim), Some(Availability::Known));
    let hidden_local = at(&sim.game, 3, 3);
    set_chart(&mut sim.game, Some(hidden_local), false);
    assert!(matches!(
        choice(&sim),
        Some(Availability::Unconfirmed { .. })
    ));
    assert!(
        sim.validate(actor, &command)
            .unwrap_err()
            .to_string()
            .contains("river sides unconfirmed")
    );

    set_chart(&mut sim.game, None, false);
    assert!(matches!(
        choice(&sim),
        Some(Availability::Conditional { .. })
    ));
    sim.validate(actor, &command).unwrap();
    let order = dam_order(there);
    production::select(&rules, &mut sim.game, rival, order.clone()).unwrap();
    complete_selection(&rules, &mut sim.game, rival, &order);
    set_chart(&mut sim.game, None, false);
    assert!(matches!(
        choice(&sim),
        Some(Availability::Conditional { .. })
    ));
    assert!(
        sim.validate(actor, &command)
            .unwrap_err()
            .to_string()
            .contains("Dam placement unavailable")
    );
    set_chart(&mut sim.game, None, true);
    assert_eq!(choice(&sim), None);
}
