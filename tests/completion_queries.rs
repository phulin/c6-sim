//! Derived values respond to current authoritative state without consuming RNG.
use c6_sim::{
    diplomacy::{Alliance, AllianceKind},
    hex::Board,
    ids::*,
    model::*,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    store::Store,
    yields::Yields,
};

fn fixture() -> (Ruleset, Game, PlayerId, PlayerId) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = Board::new(12, 12, false, Plot::default());
    game.cities = Store::default();
    game.units = Store::default();
    game.districts = Store::default();
    game.trade_routes = Store::default();
    game.systems.geography = Default::default();
    game.systems.culture.people.clear();
    game.systems.culture.people_effects = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.civilization.clear();
        player.leader.clear();
        player.cities.clear();
        player.units.clear();
        player.capital = None;
        player.modifiers.clear();
        player.policies.clear();
    }
    let owners: Vec<_> = game.players.ids().collect();
    (rules, game, owners[0], owners[1])
}

fn city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let id = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 1,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(id);
    let p = game.board.get_mut(plot).unwrap();
    p.owner = Some(owner);
    p.city = Some(id);
    id
}

#[test]
fn unit_retirement_movement_and_wound_immunity_are_local_and_live() {
    let (rules, mut game, a, b) = fixture();
    let make = |owner, plot| Unit {
        owner,
        plot,
        kind: "warrior".into(),
        hp: 50,
        movement: 2,
        ..Default::default()
    };
    let first = game.units.insert(make(a, PlotId(20)));
    let other = game.units.insert(make(b, PlotId(21)));
    let baseline = query::unit_stats(&rules, &game, first).unwrap();
    game.systems
        .culture
        .people_effects
        .unit_movement
        .insert(first, 2);
    game.units
        .get_mut(first)
        .unwrap()
        .promotions
        .insert("sanjo".into());
    let before = serde_json::to_string(&game).unwrap();
    let actual = query::unit_stats(&rules, &game, first).unwrap();
    assert_eq!(actual.movement, baseline.movement + 2);
    assert_eq!(actual.melee, baseline.melee + 5);
    assert_eq!(
        query::unit_stats(&rules, &game, other).unwrap().movement,
        baseline.movement
    );
    assert_eq!(serde_json::to_string(&game).unwrap(), before);
    game.units.get_mut(first).unwrap().promotions.clear();
    assert_eq!(
        query::unit_stats(&rules, &game, first).unwrap().melee,
        baseline.melee
    );
}

#[test]
fn current_alliance_changes_both_route_endpoints_and_expires() {
    let (rules, mut game, a, b) = fixture();
    let origin = city(&mut game, a, PlotId(20));
    let destination = city(&mut game, b, PlotId(90));
    let trader = game.units.insert(Unit {
        owner: a,
        kind: "trader".into(),
        plot: PlotId(20),
        hp: 100,
        ..Default::default()
    });
    let known: std::collections::BTreeMap<_, _> = game
        .board
        .ids()
        .map(|id| (id, game.board.get(id).unwrap().clone()))
        .collect();
    let player = game.players.get_mut(a).unwrap();
    player.units.push(trader);
    player.discovered = known.keys().copied().collect();
    player.visible = player.discovered.clone();
    player.known_plots = known;
    player.met.insert(b);
    game.players.get_mut(b).unwrap().met.insert(a);
    let path = c6_sim::trade::find_path(&rules, &game, a, origin, destination)
        .expect("revealed land route within range");
    let route = c6_sim::trade::TradeRoute {
        owner: a,
        origin,
        destination,
        trader,
        path,
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
    };
    game.trade_routes.insert(route.clone());
    let before_a = query::city_yields(&rules, &game, origin);
    let before_b = query::city_yields(&rules, &game, destination);
    game.systems.diplomacy.alliances.insert(
        Diplomacy::key(a, b),
        Alliance {
            a,
            b,
            kind: AllianceKind::Research,
            experience: 0,
            until: game.turn + 3,
            boost_elapsed: 0,
        },
    );
    assert_eq!(
        query::trade_route_yields(&rules, &game, &route).science,
        200
    );
    assert_eq!(
        query::city_yields(&rules, &game, origin).science,
        before_a.science + 200
    );
    assert_eq!(
        query::city_yields(&rules, &game, destination).science,
        before_b.science + 100
    );
    game.turn += 3;
    assert_eq!(query::city_yields(&rules, &game, origin), before_a);
    assert_eq!(query::city_yields(&rules, &game, destination), before_b);
}

#[test]
fn improvement_amenities_and_housing_stop_when_pillaged() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let plot = PlotId(21);
    game.cities.get_mut(city_id).unwrap().territory.insert(plot);
    game.board.get_mut(plot).unwrap().owner = Some(a);
    game.players
        .get_mut(a)
        .unwrap()
        .civics
        .insert("cultural_heritage".into());
    let housing = query::housing(&rules, &game, city_id);
    let amenities = query::amenities(&rules, &game, city_id);
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "cahokia_mounds".into(),
        pillaged: false,
    });
    assert!(query::housing(&rules, &game, city_id) > housing);
    assert_eq!(query::amenities(&rules, &game, city_id), amenities + 1);
    game.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(query::housing(&rules, &game, city_id), housing);
    assert_eq!(query::amenities(&rules, &game, city_id), amenities);
}

#[test]
fn nazca_lines_are_not_citizen_assignments_and_foreign_tiles_have_no_city_context() {
    let (rules, mut game, a, b) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let plot = PlotId(21);
    game.cities.get_mut(city_id).unwrap().territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(a);
    tile.improvement = Some(Improvement {
        kind: "nazca_line".into(),
        pillaged: false,
    });
    assert!(!query::workable_plots_with_rules(&rules, &game, city_id).contains(&plot));
    game.board.get_mut(plot).unwrap().owner = Some(b);
    assert_eq!(
        query::worked_plot_yields(&rules, &game, city_id, plot),
        Yields::ZERO
    );
}

#[test]
fn fractional_fishery_housing_and_loyalty_affect_growth_without_rounding_early() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let plot = PlotId(21);
    game.cities.get_mut(city_id).unwrap().territory.insert(plot);
    game.board.get_mut(plot).unwrap().owner = Some(a);
    let before = c6_sim::city_economy::housing_hundredths(&rules, &game, city_id);
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "fishery".into(),
        pillaged: false,
    });
    assert_eq!(
        c6_sim::city_economy::housing_hundredths(&rules, &game, city_id),
        before + 50
    );
    let ordinary = c6_sim::city_economy::growth_percent(&rules, &game, city_id);
    game.cities.get_mut(city_id).unwrap().loyalty = 40;
    assert_eq!(
        c6_sim::city_economy::growth_percent(&rules, &game, city_id),
        ordinary / 4
    );
    game.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(
        c6_sim::city_economy::housing_hundredths(&rules, &game, city_id),
        before
    );
}

#[test]
fn governor_district_currency_is_local_and_requires_establishment() {
    let (rules, mut game, a, b) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let other = city(&mut game, b, PlotId(90));
    let item = Production::District {
        kind: "campus".into(),
        plot: PlotId(21),
    };
    assert!(query::purchase_cost(&rules, &game, a, city_id, &item, false).is_none());
    game.players.get_mut(a).unwrap().governors.push(Governor {
        kind: "reyna".into(),
        city: Some(city_id),
        promotions: ["contractor".into()].into(),
        established_turn: game.turn + 1,
    });
    assert!(query::purchase_cost(&rules, &game, a, city_id, &item, false).is_none());
    game.turn += 1;
    assert_eq!(
        query::purchase_cost(&rules, &game, a, city_id, &item, false),
        query::production_cost_in_city(&rules, &game, city_id, &item).map(|n| n * 4)
    );
    assert!(query::purchase_cost(&rules, &game, a, city_id, &item, true).is_none());
    assert!(query::purchase_cost(&rules, &game, a, other, &item, false).is_none());
}

#[test]
fn earned_ocean_access_is_scoped_to_its_owner() {
    let (rules, mut game, a, b) = fixture();
    game.players.get_mut(a).unwrap().technologies.clear();
    game.players.get_mut(b).unwrap().technologies.clear();
    let first = game.units.insert(Unit {
        owner: a,
        kind: "galley".into(),
        plot: PlotId(20),
        hp: 100,
        ..Default::default()
    });
    let other = game.units.insert(Unit {
        owner: b,
        kind: "galley".into(),
        plot: PlotId(22),
        hp: 100,
        ..Default::default()
    });
    game.board.get_mut(PlotId(21)).unwrap().terrain = Terrain::Ocean;
    assert!(!query::can_enter(&rules, &game, first, PlotId(21)));
    game.systems
        .culture
        .people_effects
        .empire
        .entry(a)
        .or_default()
        .insert(c6_sim::culture::EmpireBonusKind::NavalOcean, 1);
    assert!(query::can_enter(&rules, &game, first, PlotId(21)));
    assert!(!query::can_enter(&rules, &game, other, PlotId(21)));
}

#[test]
fn pantheon_and_policy_share_adjacency_and_preserve_non_adjacency_yields() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let plot = PlotId(21);
    game.board.get_mut(plot).unwrap().owner = Some(a);
    game.cities.get_mut(city_id).unwrap().territory.insert(plot);
    game.players.get_mut(a).unwrap().pantheon = Some("desert_folklore".into());
    for id in game.board.neighbors(plot) {
        game.board.get_mut(id).unwrap().terrain = Terrain::Desert;
    }
    let ordinary = query::district_adjacency(&rules, &game, plot, "holy_site");
    assert!(ordinary.faith >= 600);
    game.players
        .get_mut(a)
        .unwrap()
        .policies
        .insert("scripture".into());
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, "holy_site"),
        ordinary.scale_percent(200)
    );
    game.players.get_mut(a).unwrap().policies.clear();
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, "holy_site"),
        ordinary
    );
}

#[test]
fn happiness_improves_nonfood_yields_and_earned_bonus_uses_current_amenities() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let ordinary = query::city_yields(&rules, &game, city_id);
    game.cities.get_mut(city_id).unwrap().amenities_bonus = 5;
    let ecstatic = query::city_yields(&rules, &game, city_id);
    assert_eq!(ecstatic.food, ordinary.food);
    assert_eq!(ecstatic.production, ordinary.production * 120 / 100);
    game.systems
        .culture
        .people_effects
        .empire
        .entry(a)
        .or_default()
        .insert(c6_sim::culture::EmpireBonusKind::HappinessYields, 40);
    let enhanced = query::city_yields(&rules, &game, city_id);
    assert_eq!(enhanced.production, ordinary.production * 128 / 100);
    game.cities.get_mut(city_id).unwrap().amenities_bonus = 0;
    assert_eq!(query::city_yields(&rules, &game, city_id), ordinary);
}

#[test]
fn pillaging_a_route_preserves_intact_improvement_yields_and_housing() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let plot = PlotId(21);
    game.cities.get_mut(city_id).unwrap().territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(a);
    tile.road = 1;
    tile.improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    let yields = query::tile_yields(&rules, &game, plot);
    let housing = c6_sim::city_economy::housing_hundredths(&rules, &game, city_id);
    game.board.get_mut(plot).unwrap().pillaged = true;
    assert_eq!(query::tile_yields(&rules, &game, plot), yields);
    assert_eq!(
        c6_sim::city_economy::housing_hundredths(&rules, &game, city_id),
        housing
    );
    game.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert!(query::tile_yields(&rules, &game, plot).food < yields.food);
    assert_eq!(
        c6_sim::city_economy::housing_hundredths(&rules, &game, city_id),
        housing - 50
    );
}

#[test]
fn pillaged_buildings_require_repair_instead_of_new_construction() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let district = game.districts.insert(District {
        city: city_id,
        plot: PlotId(21),
        kind: "campus".into(),
        ..Default::default()
    });
    game.cities
        .get_mut(city_id)
        .unwrap()
        .districts
        .push(district);
    game.players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert("writing".into());
    game.systems
        .tactics
        .pillaged_buildings
        .entry(district)
        .or_default()
        .insert("library".into());
    assert!(
        query::can_produce(
            &rules,
            &game,
            city_id,
            &Production::Building("library".into())
        )
        .is_err()
    );
    let repair = Production::Repair(c6_sim::tactics::RepairTarget::Building {
        district,
        building: "library".into(),
    });
    assert!(query::can_produce(&rules, &game, city_id, &repair).is_ok());
    assert!(query::production_cost_in_city(&rules, &game, city_id, &repair).unwrap() > 0);
}

#[test]
fn flooded_worked_tiles_yield_nothing_until_the_city_has_a_barrier() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let plot = PlotId(21);
    game.board.get_mut(plot).unwrap().owner = Some(a);
    game.cities.get_mut(city_id).unwrap().territory.insert(plot);
    let normal = query::worked_plot_yields(&rules, &game, city_id, plot);
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .flooded = true;
    assert_eq!(query::tile_yields(&rules, &game, plot), Yields::ZERO);
    assert_eq!(
        query::worked_plot_yields(&rules, &game, city_id, plot),
        Yields::ZERO
    );
    let center = game.districts.insert(District {
        city: city_id,
        plot: PlotId(20),
        kind: "city_center".into(),
        buildings: ["flood_barrier".into()].into(),
        ..Default::default()
    });
    game.cities.get_mut(city_id).unwrap().districts.push(center);
    assert_eq!(
        query::worked_plot_yields(&rules, &game, city_id, plot),
        normal
    );
}

#[test]
fn custom_granted_luxuries_use_definition_capacity_and_one_source_per_type() {
    let (mut rules, mut game, a, _) = fixture();
    let small = city(&mut game, a, PlotId(20));
    let largest = city(&mut game, a, PlotId(30));
    let middle = city(&mut game, a, PlotId(40));
    game.cities.get_mut(largest).unwrap().population = 5;
    game.cities.get_mut(middle).unwrap().population = 3;
    rules.resources.insert(
        "ceramics".into(),
        c6_sim::rules::ResourceDef {
            name: "Ceramics".into(),
            class: c6_sim::rules::ResourceClass::Luxury,
            acquisition: c6_sim::rules::ResourceAcquisition::Granted,
            amenity_cities: 2,
            ..Default::default()
        },
    );
    game.players
        .get_mut(a)
        .unwrap()
        .resources
        .insert("ceramics".into(), 3);
    assert_eq!(query::luxury_amenities(&rules, &game, largest), 1);
    assert_eq!(query::luxury_amenities(&rules, &game, middle), 1);
    assert_eq!(query::luxury_amenities(&rules, &game, small), 0);
    game.players
        .get_mut(a)
        .unwrap()
        .resources
        .insert("ceramics".into(), 1);
    assert_eq!(query::luxury_amenities(&rules, &game, largest), 1);
    game.cities.get_mut(small).unwrap().population = 6;
    assert_eq!(query::luxury_amenities(&rules, &game, small), 1);
    assert_eq!(query::luxury_amenities(&rules, &game, middle), 0);
}

#[test]
fn warrior_monks_cannot_bypass_religion_purchase_by_training() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    assert!(
        query::can_produce(
            &rules,
            &game,
            city_id,
            &Production::Unit("warrior_monk".into())
        )
        .is_err()
    );
}

#[test]
fn unit_acquisition_context_preserves_shared_checks_and_currency_restrictions() {
    use c6_sim::rules::UnitAcquisition;
    let (mut rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let mut unit = rules.units["warrior"].clone();
    unit.acquisition = UnitAcquisition::PurchaseOnly;
    rules.units.insert("hired_guard".into(), unit);
    let item = Production::Unit("hired_guard".into());
    assert!(query::can_produce(&rules, &game, city_id, &item).is_err());
    assert!(query::can_purchase(&rules, &game, city_id, &item, false).is_ok());
    assert!(query::can_purchase(&rules, &game, city_id, &item, true).is_err());
    rules.units.get_mut("hired_guard").unwrap().acquisition = UnitAcquisition::GrantedOnly;
    assert!(query::can_purchase(&rules, &game, city_id, &item, false).is_err());
    rules.units.get_mut("hired_guard").unwrap().acquisition = UnitAcquisition::Trainable;
    assert!(query::can_produce(&rules, &game, city_id, &item).is_ok());
    rules
        .units
        .get_mut("hired_guard")
        .unwrap()
        .requirements
        .technology = Some("robotics".into());
    assert!(query::can_produce(&rules, &game, city_id, &item).is_err());
    assert!(query::can_purchase(&rules, &game, city_id, &item, false).is_err());
}

#[test]
fn escorts_use_both_derived_speeds_and_both_terrain_costs() {
    let (rules, mut game, a, _) = fixture();
    let scout = game.units.insert(Unit {
        owner: a,
        kind: "scout".into(),
        plot: PlotId(20),
        hp: 100,
        movement: 3,
        promotions: ["ranger".into()].into(),
        ..Default::default()
    });
    let builder = game.units.insert(Unit {
        owner: a,
        kind: "builder".into(),
        plot: PlotId(20),
        hp: 100,
        movement: 2,
        ..Default::default()
    });
    game.systems.tactics.units.entry(scout).or_default().escort = Some(builder);
    game.systems
        .tactics
        .units
        .entry(builder)
        .or_default()
        .escort = Some(scout);
    assert_eq!(query::unit_stats(&rules, &game, scout).unwrap().movement, 2);
    game.systems
        .culture
        .people_effects
        .unit_movement
        .insert(builder, 1);
    assert_eq!(query::unit_stats(&rules, &game, scout).unwrap().movement, 3);
    game.board.get_mut(PlotId(21)).unwrap().feature = Some(Feature::Woods);
    assert_eq!(
        query::movement_cost(&rules, &game, scout, PlotId(21)).unwrap(),
        2
    );
    assert_eq!(
        query::movement_cost(&rules, &game, builder, PlotId(21)).unwrap(),
        2
    );
}

#[test]
fn continuous_process_consumes_effective_production_once_without_a_finite_cost() {
    use c6_sim::{
        modifier::{Condition, Effect, Modifier, Target},
        rules::{ProjectDef, ProjectProcess},
    };
    let (mut rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    game.players.get_mut(a).unwrap().modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::ProductionPercent(50),
    });
    let before = query::city_yields(&rules, &game, city_id);
    rules.projects.insert(
        "mint".into(),
        ProjectDef {
            name: "Mint".into(),
            process: Some(ProjectProcess::Gold),
            ..Default::default()
        },
    );
    let item = Production::Project("mint".into());
    game.cities.get_mut(city_id).unwrap().production = Some(item.clone());
    assert!(query::production_cost(&rules, &item).is_none());
    assert!(query::production_cost_in_city(&rules, &game, city_id, &item).is_none());
    let processed = query::city_yields(&rules, &game, city_id);
    assert_eq!(processed.production, 0);
    assert_eq!(processed.gold, before.gold + before.production);
    assert_eq!(processed.food, before.food);
    rules.projects.get_mut("mint").unwrap().process = Some(ProjectProcess::Faith);
    let faith = query::city_yields(&rules, &game, city_id);
    assert_eq!(faith.faith, before.faith + before.production / 2);
    assert_eq!(faith.gold, before.gold);
}

#[test]
fn rationalism_scales_both_base_and_powered_research_lab_yields() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    game.cities.get_mut(city_id).unwrap().population = 15;
    game.cities.get_mut(city_id).unwrap().amenities_bonus = 100;
    let campus_plot = PlotId(21);
    let power_plot = PlotId(22);
    let district = game.districts.insert(District {
        city: city_id,
        plot: campus_plot,
        kind: "campus".into(),
        buildings: ["library".into(), "university".into(), "research_lab".into()].into(),
        ..Default::default()
    });
    game.cities
        .get_mut(city_id)
        .unwrap()
        .districts
        .push(district);
    game.cities
        .get_mut(city_id)
        .unwrap()
        .territory
        .extend([campus_plot, power_plot]);
    let tile = game.board.get_mut(campus_plot).unwrap();
    tile.owner = Some(a);
    tile.district = Some(district);
    let tile = game.board.get_mut(power_plot).unwrap();
    tile.owner = Some(a);
    tile.feature = Some(Feature::Geothermal);
    tile.improvement = Some(Improvement {
        kind: "geothermal_plant".into(),
        pillaged: false,
    });
    assert_eq!(
        c6_sim::environment::city_yield_adjustment(&rules, &game, city_id).science,
        500
    );
    let before = query::city_yields(&rules, &game, city_id).science;
    game.players
        .get_mut(a)
        .unwrap()
        .policies
        .insert("rationalism".into());
    assert_eq!(
        c6_sim::environment::city_yield_adjustment(&rules, &game, city_id).science,
        750
    );
    let building_science: i32 = ["library", "university", "research_lab"]
        .iter()
        .map(|key| rules.buildings[*key].yields.science)
        .sum();
    assert_eq!(
        query::city_yields(&rules, &game, city_id).science - before,
        (building_science / 2 + 250) * 120 / 100
    );
}

#[test]
fn shared_terrain_capabilities_preserve_entry_rules_without_implying_border_access() {
    use c6_sim::{query::MovementCapabilities, rules::Domain};
    let land = MovementCapabilities {
        domain: Domain::Land,
        can_embark: false,
        can_enter_ocean: false,
    };
    let embarked = MovementCapabilities {
        can_embark: true,
        ..land
    };
    let ocean = MovementCapabilities {
        can_enter_ocean: true,
        ..embarked
    };
    let sea = MovementCapabilities {
        domain: Domain::Sea,
        ..land
    };
    let coast = Plot {
        terrain: Terrain::Coast,
        ..Default::default()
    };
    let deep = Plot {
        terrain: Terrain::Ocean,
        ..Default::default()
    };
    let mountain = Plot {
        terrain: Terrain::Mountain,
        ..Default::default()
    };
    assert!(!query::terrain_entry_allowed(&land, &coast));
    assert!(query::terrain_entry_allowed(&embarked, &coast));
    assert!(!query::terrain_entry_allowed(&embarked, &deep));
    assert!(query::terrain_entry_allowed(&ocean, &deep));
    assert!(query::terrain_entry_allowed(&sea, &coast));
    assert!(!query::terrain_entry_allowed(&sea, &deep));
    assert!(!query::terrain_entry_allowed(&sea, &Plot::default()));
    assert!(query::terrain_entry_allowed(
        &sea,
        &Plot {
            city: Some(CityId(0)),
            ..Default::default()
        }
    ));
    assert!(!query::terrain_entry_allowed(&ocean, &mountain));
    let encoded = serde_json::to_string(&ocean).unwrap();
    assert_eq!(
        serde_json::from_str::<MovementCapabilities>(&encoded).unwrap(),
        ocean
    );

    let (rules, mut game, a, b) = fixture();
    let unit = game.units.insert(Unit {
        owner: a,
        kind: "warrior".into(),
        plot: PlotId(20),
        hp: 100,
        ..Default::default()
    });
    game.players
        .get_mut(a)
        .unwrap()
        .technologies
        .extend(["shipbuilding".into(), "cartography".into()]);
    game.players
        .get_mut(b)
        .unwrap()
        .civics
        .insert("early_empire".into());
    let tile = game.board.get_mut(PlotId(21)).unwrap();
    tile.terrain = Terrain::Ocean;
    tile.owner = Some(b);
    let capabilities = query::movement_capabilities(&rules, &game, unit).unwrap();
    assert_eq!(capabilities, ocean);
    assert!(query::terrain_entry_allowed(
        &capabilities,
        game.board.get(PlotId(21)).unwrap()
    ));
    assert!(
        !query::can_enter(&rules, &game, unit, PlotId(21)),
        "terrain eligibility grants no foreign border access"
    );
    game.board.get_mut(PlotId(21)).unwrap().owner = None;
    assert!(query::can_enter(&rules, &game, unit, PlotId(21)));
}
