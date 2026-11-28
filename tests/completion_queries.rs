//! Derived values respond to current authoritative state without consuming RNG.
use c6_sim::city_economy::FoodBank;
use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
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
    // These derived-value fixtures also exercise snapshots without a stored allocation.
    game.systems.luxury_amenities = None;
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    game.board = Board::new(12, 12, false, Plot::default());
    game.cities = Store::default();
    game.units = Default::default();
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
        movement: c6_sim::MovementPoints::from_whole(2),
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
    assert_eq!(actual.movement, baseline.movement.with_whole_bonus(2));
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
    for city in [origin, destination] {
        game.cities.get_mut(city).unwrap().amenities_bonus = 1;
    }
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
    player.visible = player.discovered.clone().into();
    player.known_plots = known.into();
    player.met.insert(b);
    game.players.get_mut(b).unwrap().met.insert(a);
    let path = c6_sim::trade::find_path(&rules, &game, a, origin, destination)
        .expect("revealed land route within range");
    let route = c6_sim::trade::TradeRoute {
        path_domains: Vec::new(),
        owner: a,
        origin,
        destination,
        trader,
        path,
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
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
    // A 54 Production Campus costs 4x Gold or 2x Faith, rounded down to a
    // multiple of five in the purchase currency.
    for (kind, promotion, faith, price) in [
        ("reyna", "contractor", false, 21_500),
        ("moksha", "divine_architect", true, 10_500),
    ] {
        let (rules, mut game, a, b) = fixture();
        let city_id = city(&mut game, a, PlotId(20));
        let other = city(&mut game, a, PlotId(40));
        let foreign = city(&mut game, b, PlotId(90));
        let campus = |plot| Production::District {
            kind: DistrictKind::Campus,
            plot: PlotId(plot),
            layout: Default::default(),
        };
        let item = campus(21);
        assert_eq!(
            query::production_cost_in_city(&rules, &game, city_id, &item),
            Some(5_400)
        );
        assert!(query::purchase_cost(&rules, &game, a, city_id, &item, faith).is_none());
        game.players.get_mut(a).unwrap().governors.push(Governor {
            kind: kind.into(),
            city: Some(city_id),
            promotions: [promotion.into()].into(),
            established_turn: game.turn + 1,
            ..Governor::default()
        });
        assert!(query::purchase_cost(&rules, &game, a, city_id, &item, faith).is_none());
        game.turn += 1;
        assert_eq!(
            query::purchase_cost(&rules, &game, a, city_id, &item, faith),
            Some(price)
        );
        assert!(query::purchase_cost(&rules, &game, a, city_id, &item, !faith).is_none());
        assert!(query::purchase_cost(&rules, &game, a, other, &campus(41), faith).is_none());
        assert!(query::purchase_cost(&rules, &game, a, foreign, &campus(91), faith).is_none());
    }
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
    let ordinary = query::district_adjacency(&rules, &game, plot, DistrictKind::HolySite);
    assert!(ordinary.faith >= 600);
    game.players
        .get_mut(a)
        .unwrap()
        .policies
        .insert("scripture".into());
    game.players
        .get_mut(a)
        .unwrap()
        .civics
        .insert("theology".into());
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::HolySite),
        ordinary.scale_percent(200)
    );
    game.players.get_mut(a).unwrap().policies.clear();
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::HolySite),
        ordinary
    );
}

#[test]
fn happiness_improves_nonfood_yields_and_earned_bonus_uses_current_amenities() {
    use c6_sim::production::ProductionWork;

    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let demand = 1;
    game.cities.get_mut(city_id).unwrap().amenities_bonus = demand;
    let ordinary = query::city_yields(&rules, &game, city_id);
    // Apply each bonus to the center's 1 Production before displaying hundredths.
    let production_at =
        |percent: i64| ProductionWork::from_raw_q8(256 * percent / 100).hundredths();
    assert_eq!(ordinary.production, production_at(100));
    game.cities.get_mut(city_id).unwrap().amenities_bonus = demand + 5;
    let ecstatic = query::city_yields(&rules, &game, city_id);
    assert_eq!(ecstatic.food, ordinary.food);
    assert_eq!(ecstatic.production, production_at(120));
    game.systems
        .culture
        .people_effects
        .empire
        .entry(a)
        .or_default()
        .insert(c6_sim::culture::EmpireBonusKind::HappinessYields, 40);
    let enhanced = query::city_yields(&rules, &game, city_id);
    assert_eq!(enhanced.production, production_at(128));
    game.cities.get_mut(city_id).unwrap().amenities_bonus = demand;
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
    tile.road = c6_sim::RouteTier::Ancient;
    tile.improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    let yields = query::tile_yields(&rules, &game, plot);
    let housing = c6_sim::city_economy::housing_hundredths(&rules, &game, city_id);
    game.board.get_mut(plot).unwrap().route_pillaged = true;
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
fn route_pillage_and_repair_leave_a_worked_iron_mine_connected() {
    use c6_sim::{
        Command, MovementPoints, RouteTier, Simulator, city_economy,
        systems::SystemCommand,
        tactics::{self, PillageTarget},
        unit_economy::resource_income,
    };
    use std::sync::Arc;

    let (rules, mut game, attacker, defender) = fixture();
    let city_id = city(&mut game, defender, PlotId(20));
    let plot = PlotId(21);
    let exit = PlotId(22);
    game.cities.get_mut(city_id).unwrap().territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(defender);
    tile.hills = true;
    tile.road = RouteTier::Ancient;
    tile.resource = Some("iron".into());
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    let exit_tile = game.board.get_mut(exit).unwrap();
    exit_tile.road = RouteTier::Ancient;
    exit_tile.hills = true;
    game.players
        .get_mut(defender)
        .unwrap()
        .technologies
        .extend([
            rules.resources["iron"].reveal_technology.clone().unwrap(),
            "apprenticeship".into(),
        ]);
    game.diplomacy.relation_mut(attacker, defender).at_war = true;
    let warrior = game.units.insert(Unit {
        owner: attacker,
        plot,
        kind: "warrior".into(),
        hp: 100,
        movement: MovementPoints::from_whole(4),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(attacker).unwrap().units.push(warrior);
    game.active_player = attacker;
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let tactics = |command| Command::System(SystemCommand::Tactics(command));
    let movement =
        |sim: &Simulator| query::movement_cost(&sim.rules, &sim.game, warrior, exit).unwrap();
    let economy = |sim: &Simulator| {
        (
            query::worked_plot_yields(&sim.rules, &sim.game, city_id, plot),
            query::city_yields(&sim.rules, &sim.game, city_id).production,
            resource_income(&sim.rules, &sim.game, defender),
        )
    };
    assert_eq!(
        city_economy::citizen_tiles(&sim.rules, &sim.game, city_id),
        [plot]
    );
    assert_eq!(movement(&sim), MovementPoints::ONE);
    let full = economy(&sim);
    assert_eq!(full.2["iron"], 2);

    sim.execute(
        attacker,
        tactics(tactics::Command::Pillage {
            unit: warrior,
            target: PillageTarget::Route,
        }),
    )
    .unwrap();
    let tile = sim.game.board.get(plot).unwrap();
    assert_eq!(tile.road, RouteTier::Ancient);
    assert!(tile.route_is_pillaged());
    assert!(!tile.improvement.as_ref().unwrap().pillaged);
    let saved = serde_json::to_value(tile).unwrap();
    assert_eq!(saved["pillaged"], true);
    let decoded: Plot = serde_json::from_value(saved).unwrap();
    assert!(decoded.route_is_pillaged());
    assert_eq!(movement(&sim), MovementPoints::from_whole(2));
    assert_eq!(economy(&sim), full);

    sim.game.units.get_mut(warrior).unwrap().movement = MovementPoints::from_whole(2);
    sim.execute(
        attacker,
        tactics(tactics::Command::Pillage {
            unit: warrior,
            target: PillageTarget::Improvement,
        }),
    )
    .unwrap();
    let damaged = economy(&sim);
    assert!(damaged.0.production < full.0.production);
    assert!(damaged.1 < full.1);
    assert!(!damaged.2.contains_key("iron"));

    sim.game.units.get_mut(warrior).unwrap().movement = MovementPoints::from_whole(2);
    sim.execute(
        attacker,
        Command::MoveUnit {
            unit: warrior,
            to: exit,
        },
    )
    .unwrap();
    let builder = sim.game.units.insert(Unit {
        owner: defender,
        plot,
        kind: "builder".into(),
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 3,
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(defender)
        .unwrap()
        .units
        .push(builder);
    sim.game.active_player = defender;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        defender,
        tactics(tactics::Command::Repair {
            unit: builder,
            target: PillageTarget::Route,
        }),
    )
    .unwrap();
    let tile = sim.game.board.get(plot).unwrap();
    assert_eq!(tile.operational_route(), RouteTier::Ancient);
    assert!(tile.improvement.as_ref().unwrap().pillaged);
    assert_eq!(economy(&sim), damaged);

    sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::from_whole(2);
    sim.execute(
        defender,
        tactics(tactics::Command::Repair {
            unit: builder,
            target: PillageTarget::Improvement,
        }),
    )
    .unwrap();
    assert_eq!(sim.game.units.get(builder).unwrap().charges, 3);
    assert_eq!(economy(&sim), full);
}

#[test]
fn pillaged_buildings_require_repair_instead_of_new_construction() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let district = game.districts.insert(District {
        city: city_id,
        plot: PlotId(21),
        kind: DistrictKind::Campus,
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
    game.players.get_mut(a).unwrap().gold.set_cents(100_000);
    let building = Production::Building("library".into());
    assert!(query::can_purchase(&rules, &game, city_id, &building, false).is_ok());
    let inventory = &mut game.districts.get_mut(district).unwrap().buildings;
    inventory.install("library".into());
    inventory.set_pillaged("library", true);
    assert_eq!(
        query::can_produce(&rules, &game, city_id, &building).unwrap_err(),
        "pillaged building requires repair production"
    );
    assert_eq!(
        query::can_purchase(&rules, &game, city_id, &building, false).unwrap_err(),
        "pillaged building requires repair production"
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
        kind: DistrictKind::CityCenter,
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
fn luxury_allocation_tracks_operating_amenities_and_connected_sources() {
    let (rules, mut game, a, b) = fixture();
    let capital = city(&mut game, a, PlotId(20));
    let towns = [30, 40, 50, 60].map(|plot| city(&mut game, a, PlotId(plot)));
    let foreign = city(&mut game, b, PlotId(70));
    game.players.get_mut(a).unwrap().capital = Some(capital);
    let entertainment = game.districts.insert(District {
        city: capital,
        plot: PlotId(21),
        kind: DistrictKind::EntertainmentComplex,
        buildings: ["arena".into()].into(),
        ..Default::default()
    });
    let honey = PlotId(22);
    let c = game.cities.get_mut(capital).unwrap();
    c.population = 7;
    c.districts.push(entertainment);
    c.territory.insert(honey);
    *game.board.get_mut(honey).unwrap() = Plot {
        owner: Some(a),
        terrain: Terrain::Grassland,
        resource: Some("honey".into()),
        improvement: Some(Improvement {
            kind: "camp".into(),
            pillaged: false,
        }),
        ..Default::default()
    };

    assert_eq!(query::luxury_amenities(&rules, &game, capital), 0);
    assert_eq!(query::luxury_amenities(&rules, &game, foreign), 0);
    for town in towns {
        assert_eq!(query::luxury_amenities(&rules, &game, town), 1);
        assert_eq!(query::amenities(&rules, &game, town), 0);
    }

    let last = towns[3];
    let content = query::city_yields(&rules, &game, last);
    game.districts
        .get_mut(entertainment)
        .unwrap()
        .buildings
        .pillage_all();
    assert_eq!(query::luxury_amenities(&rules, &game, capital), 1);
    assert_eq!(query::luxury_amenities(&rules, &game, last), 0);
    assert_eq!(query::amenities(&rules, &game, capital), 0);
    assert_eq!(query::amenities(&rules, &game, last), -1);
    assert_eq!(
        query::city_yields(&rules, &game, last).science,
        content.science * 90 / 100
    );

    let tile = game.board.get_mut(honey).unwrap();
    tile.improvement.as_mut().unwrap().pillaged = true;
    assert_eq!(query::luxury_amenities(&rules, &game, capital), 0);
    let tile = game.board.get_mut(honey).unwrap();
    tile.improvement.as_mut().unwrap().pillaged = false;
    tile.owner = Some(b);
    assert_eq!(query::luxury_amenities(&rules, &game, capital), 0);
    assert_eq!(query::luxury_amenities(&rules, &game, foreign), 1);
}

#[test]
fn competing_stock_luxuries_allocate_larger_grants_first() {
    let (rules, mut game, owner, _) = fixture();
    let cities = [20, 30, 40, 50, 60, 70, 80].map(|plot| city(&mut game, owner, PlotId(plot)));
    for (id, bonus) in cities.into_iter().zip([2, 2, 1, 0, 2, 2, 0]) {
        game.cities.get_mut(id).unwrap().amenities_bonus = bonus;
    }
    let allocation = |game: &Game| cities.map(|id| query::luxury_amenities(&rules, game, id));
    game.players
        .get_mut(owner)
        .unwrap()
        .resources
        .extend([("amber".into(), 1), ("diamonds".into(), 1)]);
    assert_eq!(allocation(&game), [1, 1, 2, 2, 0, 0, 2]);

    game.players
        .get_mut(owner)
        .unwrap()
        .resources
        .insert("perfume".into(), 1);
    assert_eq!(allocation(&game), [1, 1, 3, 3, 1, 2, 3]);
}

#[test]
fn competing_luxuries_keep_owner_order_and_prior_score_ties() {
    let (mut rules, mut game, owner, _) = fixture();
    let cities = [20, 30, 40].map(|plot| city(&mut game, owner, PlotId(plot)));
    game.cities.get_mut(cities[0]).unwrap().amenities_bonus = 1;
    let player = game.players.get_mut(owner).unwrap();
    player.cities = [cities[2], cities[0], cities[1]].into();
    for key in ["amber", "diamonds", "perfume"] {
        rules.resources.get_mut(key).unwrap().amenity_cities = 1;
        player.resources.insert(key.into(), 1);
    }
    let allocation = |game: &Game| cities.map(|id| query::luxury_amenities(&rules, game, id));
    assert_eq!(allocation(&game), [0, 2, 1]);

    game.players
        .get_mut(owner)
        .unwrap()
        .resources
        .remove("perfume");
    assert_eq!(allocation(&game), [0, 1, 1]);
    game.players
        .get_mut(owner)
        .unwrap()
        .resources
        .remove("diamonds");
    assert_eq!(allocation(&game), [0, 0, 1]);
}

#[test]
fn luxury_allocation_uses_earlier_type_grants_and_live_luxury_policy() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};
    use c6_sim::modifier::{Condition, Effect, Modifier, Target as ModifierTarget};
    use c6_sim::rules::{ResourceAcquisition, ResourceClass, ResourceDef};

    let (mut rules, mut game, a, _) = fixture();
    let cities = [20, 30, 40].map(|plot| city(&mut game, a, PlotId(plot)));
    game.cities
        .get_mut(cities[0])
        .unwrap()
        .modifiers
        .push(Modifier {
            target: ModifierTarget::City,
            condition: Condition::Always,
            effect: Effect::Amenities(-1),
        });
    for (key, capacity) in [("ceramics", 1), ("textiles", 2)] {
        rules.resources.insert(
            key.into(),
            ResourceDef {
                class: ResourceClass::Luxury,
                acquisition: ResourceAcquisition::Granted,
                amenity_cities: capacity,
                ..Default::default()
            },
        );
        game.players
            .get_mut(a)
            .unwrap()
            .resources
            .insert(key.into(), 2);
    }
    let allocation = |game: &Game| cities.map(|id| query::luxury_amenities(&rules, game, id));

    // Textiles and Ceramics each favor the city with the lowest current balance.
    assert_eq!(allocation(&game), [2, 1, 0]);
    game.systems.congress.active.push(Enactment {
        resolution: Resolution::LuxuryPolicy,
        side: Side::A,
        target: Target::Resource("ceramics".into()),
        expires: game.turn + 1,
    });
    // The extra copy widens the Ceramics grant to two cities.
    assert_eq!(allocation(&game), [2, 1, 1]);
    game.systems.congress.active[0].side = Side::B;
    assert_eq!(allocation(&game), [1, 1, 0]);
    game.turn += 1;
    assert_eq!(allocation(&game), [2, 1, 0]);
}

#[test]
fn luxury_policy_orders_expanded_grants_and_wraps_through_the_same_cities() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};

    let (rules, mut game, owner, _) = fixture();
    let cities = [20, 30, 40, 50, 60, 70, 80].map(|plot| city(&mut game, owner, PlotId(plot)));
    let allocation = |game: &Game| cities.map(|id| query::luxury_amenities(&rules, game, id));
    game.players
        .get_mut(owner)
        .unwrap()
        .resources
        .insert("diamonds".into(), 2);
    assert_eq!(allocation(&game), [1, 1, 1, 1, 0, 0, 0]);
    game.systems.congress.active.push(Enactment {
        resolution: Resolution::LuxuryPolicy,
        side: Side::A,
        target: Target::Resource("diamonds".into()),
        expires: game.turn + 1,
    });
    assert_eq!(allocation(&game), [2, 1, 1, 1, 1, 1, 1]);

    game.players
        .get_mut(owner)
        .unwrap()
        .resources
        .extend([("amber".into(), 1), ("perfume".into(), 1)]);
    assert_eq!(allocation(&game), [2, 3, 3, 3, 3, 2, 2]);
}

#[test]
fn local_luxury_amenities_contribute_to_totals_but_stay_out_of_allocation_scores() {
    let (mut rules, mut game, owner, _) = fixture();
    let first_plot = PlotId(20);
    let second_plot = PlotId(40);
    let first = city(&mut game, owner, first_plot);
    let second = city(&mut game, owner, second_plot);
    let third = city(&mut game, owner, PlotId(80));
    let adjacent = game.board.neighbors(first_plot)[0];
    game.board.get_mut(adjacent).unwrap().resource = Some("amber".into());
    game.board.get_mut(second_plot).unwrap().resource = Some("amber".into());
    let bazaar = game.districts.insert(District {
        city: second,
        plot: PlotId(41),
        kind: DistrictKind::CommercialHub,
        buildings: ["grand_bazaar".into()].into(),
        ..Default::default()
    });
    game.cities.get_mut(second).unwrap().districts.push(bazaar);
    rules.resources.get_mut("amber").unwrap().amenity_cities = 0;
    rules.resources.get_mut("diamonds").unwrap().amenity_cities = 1;
    let player = game.players.get_mut(owner).unwrap();
    player.civilization = "maya".into();
    let totals = |game: &Game| [first, second, third].map(|id| query::amenities(&rules, game, id));
    assert_eq!(totals(&game), [0, 0, -1]);

    let player = game.players.get_mut(owner).unwrap();
    player.resources.insert("diamonds".into(), 1);
    assert_eq!(totals(&game), [1, 0, -1]);
    game.players.get_mut(owner).unwrap().cities.swap(0, 1);
    assert_eq!(totals(&game), [0, 1, -1]);
}

#[test]
fn buenos_aires_supplies_one_amenity_per_distinct_bonus_resource() {
    use c6_sim::diplomacy::{CityState, CityStateCategory, CityStateIdentity};

    let (rules, mut game, owner, _) = fixture();
    let cities = [20, 40, 80].map(|plot| city(&mut game, owner, PlotId(plot)));
    let state = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    game.systems.diplomacy.city_states.insert(
        state,
        CityState {
            identity: CityStateIdentity::Other("buenos_aires".into()),
            category: CityStateCategory::Industrial,
            quests: Default::default(),
        },
    );
    let player = game.players.get_mut(owner).unwrap();
    player.envoys.insert(state, 3);
    player
        .resources
        .extend([("wheat".into(), 2), ("rice".into(), 1)]);

    assert_eq!(
        cities.map(|id| query::luxury_amenities(&rules, &game, id)),
        [1, 1, 0]
    );
}

#[test]
fn a_city_growing_does_not_reallocate_a_stock_luxury_during_the_city_pass() {
    use c6_sim::{
        city_economy,
        engine::{Command, Simulator},
        modifier::{Condition, Effect, Modifier, Target},
        production::ProductionWork,
        research::ResearchWork,
        rules::{ResourceAcquisition, ResourceClass, ResourceDef},
    };

    let (mut rules, mut game, owner, _) = fixture();
    let first = city(&mut game, owner, PlotId(26));
    let second = city(&mut game, owner, PlotId(76));
    rules.resources.insert(
        "ceramics".into(),
        ResourceDef {
            class: ResourceClass::Luxury,
            acquisition: ResourceAcquisition::Granted,
            amenity_cities: 1,
            ..Default::default()
        },
    );
    let first_food = city_economy::growth_threshold_for_game(&game, 2);
    let first_city = game.cities.get_mut(first).unwrap();
    first_city.population = 2;
    first_city.food = FoodBank::from_hundredths(first_food);
    first_city.modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::Amenities(1),
    });
    let player = game.players.get_mut(owner).unwrap();
    player.resources.insert("ceramics".into(), 1);
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    let production = Production::Unit("warrior".into());
    for id in [first, second] {
        let c = game.cities.get_mut(id).unwrap();
        c.housing_bonus = 10;
        for plot in game.board.neighbors(c.plot).into_iter().take(2) {
            let tile = game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Grassland;
            tile.owner = Some(owner);
            c.territory.insert(plot);
        }
        c6_sim::production::select(&rules, &mut game, id, production.clone()).unwrap();
    }
    assert_eq!(query::luxury_amenities(&rules, &game, first), 0);
    assert_eq!(query::luxury_amenities(&rules, &game, second), 1);
    let opening = query::city_yields(&rules, &game, second);
    let opening_production = ProductionWork::from_raw_q8(256);
    assert_eq!(
        query::production_yield(&rules, &game, second, opening.production),
        opening_production.hundredths()
    );
    // Science comes from the opening populations of two and one, at 0.5 each.
    let expected_opening_science = ResearchWork::from_raw_q8((2 + 1) * 256 / 2);
    let opening_science = query::player_recurring_science(&rules, &game, owner);
    assert_eq!(opening_science, expected_opening_science.hundredths());
    assert!(opening.food > 200);
    let mut after_growth = game.clone();
    after_growth.cities.get_mut(first).unwrap().population = 3;
    let live = query::city_yields(&rules, &after_growth, second);
    let live_production = query::production_yield(&rules, &after_growth, second, live.production);
    let displeased_production = ProductionWork::from_raw_q8(opening_production.raw_q8() * 90 / 100);
    assert_eq!(live_production, displeased_production.hundredths());
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(owner, Command::EndTurn).unwrap();
    let neighbor = sim.game.active_player;
    for command in [
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
        Command::EndTurn,
    ] {
        sim.execute(neighbor, command).unwrap();
    }
    let free_cities = sim.game.active_player;
    assert_eq!(
        sim.game.players.get(free_cities).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(
        sim.execute(free_cities, Command::EndTurn)
            .unwrap()
            .next_player,
        Some(owner)
    );

    assert_eq!(sim.game.cities.get(first).unwrap().population, 3);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, first), 0);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, second), 1);
    let second_city = sim.game.cities.get(second).unwrap();
    assert_eq!(
        second_city.production_bank.exact_investment(&production),
        opening_production
    );
    assert_eq!(
        second_city.food.raw_q8(),
        FoodBank::from_hundredths(opening.food - 200).raw_q8()
    );
    let player = sim.game.players.get(owner).unwrap();
    assert_eq!(
        player.research.invested_work("pottery"),
        expected_opening_science
    );
    assert!(query::player_recurring_science(&sim.rules, &sim.game, owner) > opening_science);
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
        movement: c6_sim::MovementPoints::from_whole(3),
        promotions: ["ranger".into()].into(),
        ..Default::default()
    });
    let builder = game.units.insert(Unit {
        owner: a,
        kind: "builder".into(),
        plot: PlotId(20),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.systems.tactics.units.entry(scout).or_default().escort =
        Some(c6_sim::tactics::EscortMembership::Anchor {
            companions: vec![builder],
        });
    game.systems
        .tactics
        .units
        .entry(builder)
        .or_default()
        .escort = Some(c6_sim::tactics::EscortMembership::Companion { anchor: scout });
    assert_eq!(
        query::unit_stats(&rules, &game, scout).unwrap().movement,
        c6_sim::MovementPoints::from_whole(2)
    );
    game.systems
        .culture
        .people_effects
        .unit_movement
        .insert(builder, 1);
    assert_eq!(
        query::unit_stats(&rules, &game, scout).unwrap().movement,
        c6_sim::MovementPoints::from_whole(3)
    );
    game.board.get_mut(PlotId(21)).unwrap().feature = Some(Feature::Woods);
    assert_eq!(
        query::movement_cost(&rules, &game, scout, PlotId(21)).unwrap(),
        c6_sim::MovementPoints::from_whole(2)
    );
    assert_eq!(
        query::movement_cost(&rules, &game, builder, PlotId(21)).unwrap(),
        c6_sim::MovementPoints::from_whole(2)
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
        kind: DistrictKind::Campus,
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
    c6_sim::environment::refresh_city_power(&rules, &mut game, city_id);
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
    game.players
        .get_mut(a)
        .unwrap()
        .civics
        .insert("enlightenment".into());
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
        archaeologist_borders: false,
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

fn construction_fixture() -> (Ruleset, Game, PlayerId, CityId) {
    let (mut rules, mut game, actor, _) = fixture();
    let center = PlotId(65);
    let id = city(&mut game, actor, center);
    game.cities.get_mut(id).unwrap().population = 7;
    let district = game.districts.insert(District {
        city: id,
        plot: center,
        kind: DistrictKind::CityCenter,
        ..Default::default()
    });
    game.cities.get_mut(id).unwrap().districts.push(district);
    let territory = game.board.neighbors(center);
    for plot in territory {
        game.cities.get_mut(id).unwrap().territory.insert(plot);
        game.board.get_mut(plot).unwrap().owner = Some(actor);
    }
    game.board.get_mut(center).unwrap().district = Some(district);
    game.board.get_mut(center).unwrap().river = true;
    let target = game.board.neighbors(center)[0];
    game.board.get_mut(target).unwrap().hills = true;
    let ids: Vec<_> = game.board.ids().collect();
    game.systems.geography.continents = ids
        .iter()
        .map(|id| (*id, c6_sim::geography::ContinentId(1)))
        .collect();
    let player = game.players.get_mut(actor).unwrap();
    player.capital = Some(id);
    player.technologies = rules.technologies.keys().cloned().collect();
    player.civics = rules.civics.keys().cloned().collect();
    player.gold.set_cents(1_000_000);
    player.faith = 1_000_000.into();
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    reveal_construction_fixture(&mut game, actor);
    (rules, game, actor, id)
}
fn reveal_construction_fixture(game: &mut Game, actor: PlayerId) {
    let known: std::collections::BTreeMap<_, _> = game
        .board
        .ids()
        .map(|id| (id, game.board.get(id).unwrap().clone()))
        .collect();
    let player = game.players.get_mut(actor).unwrap();
    player.visible = known.keys().copied().collect();
    player.discovered = (*player.visible).clone();
    player.known_plots = known.into();
}
fn construction_commands(sim: &c6_sim::Simulator) -> Vec<c6_sim::Command> {
    use c6_sim::Command;
    sim.player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .filter(|command| {
            matches!(
                command,
                Command::SetProduction { .. }
                    | Command::Purchase { .. }
                    | Command::EditProductionQueue { .. }
            )
        })
        .collect()
}

#[test]
fn aqueduct_needs_a_distinct_water_source_and_keeps_its_placed_site() {
    use c6_sim::{Command, Simulator, action_space::Availability};
    use std::sync::Arc;

    let (rules, mut game, actor, city) = construction_fixture();
    let center = game.cities.get(city).unwrap().plot;
    let site = game.board.neighbors(center)[0];
    let source = game
        .board
        .neighbors(site)
        .into_iter()
        .find(|&plot| game.board.distance(center, plot) == Some(2))
        .unwrap();
    game.cities.get_mut(city).unwrap().territory.insert(source);
    game.board.get_mut(source).unwrap().owner = Some(actor);
    let can_place = |game: &Game, plot| {
        query::can_place_district(&rules, game, city, plot, DistrictKind::Aqueduct)
    };
    assert!(
        can_place(&game, source)
            .unwrap_err()
            .contains("City Center")
    );
    assert!(game.board.set_river(site, center, true));
    assert!(can_place(&game, site).unwrap_err().contains("river edge"));
    for (terrain, feature) in [
        (Terrain::Ocean, None),
        (Terrain::Coast, None),
        (Terrain::Desert, Some(Feature::Oasis)),
        (Terrain::Mountain, None),
    ] {
        let tile = game.board.get_mut(source).unwrap();
        tile.terrain = terrain;
        tile.feature = feature;
        assert!(can_place(&game, site).is_ok());
    }
    let source_hex = game.board.hex(source).unwrap();
    let at = |(q, r)| {
        game.board
            .id_at(c6_sim::hex::Hex {
                q: source_hex.q + q,
                r: source_hex.r + r,
            })
            .unwrap()
    };
    let basin = [
        (1, 0),
        (2, 0),
        (3, 0),
        (4, 0),
        (3, 1),
        (2, 1),
        (1, 1),
        (1, 2),
    ]
    .map(at);
    let boundary = at((2, 2));
    for id in basin {
        game.board.get_mut(id).unwrap().terrain = Terrain::Ocean;
    }
    let source_plot = game.board.get_mut(source).unwrap();
    source_plot.terrain = Terrain::Coast;
    assert!(can_place(&game, site).is_ok());
    let selection = Command::SetProduction {
        city,
        production: Production::District {
            kind: DistrictKind::Aqueduct,
            plot: site,
            layout: Default::default(),
        },
    };
    let mut partial = Simulator {
        rules: Arc::new(rules.clone()),
        game: game.clone(),
    };
    partial.game.active_player = actor;
    reveal_construction_fixture(&mut partial.game, actor);
    let player = partial.game.players.get_mut(actor).unwrap();
    player.visible.remove(&boundary);
    player.discovered.remove(&boundary);
    player.known_plots.remove(&boundary);
    let offer = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&selection)
            .cloned()
    };
    assert_eq!(offer(&partial), Some(Availability::Known));
    partial.validate(actor, &selection).unwrap();
    partial.game.board.get_mut(boundary).unwrap().terrain = Terrain::Ocean;
    assert_eq!(offer(&partial), None);
    assert!(partial.validate(actor, &selection).is_err());

    game.board.get_mut(boundary).unwrap().terrain = Terrain::Ocean;
    assert!(can_place(&game, site).is_err());
    for id in basin.into_iter().chain([boundary]) {
        game.board.get_mut(id).unwrap().terrain = Terrain::Grassland;
    }
    game.board.get_mut(source).unwrap().terrain = Terrain::Grassland;
    assert!(game.board.set_river(site, source, true));
    assert!(can_place(&game, site).is_ok());

    game.active_player = actor;
    reveal_construction_fixture(&mut game, actor);
    let player = game.players.get_mut(actor).unwrap();
    player.visible.remove(&source);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&selection)
    );
    let player = sim.game.players.get_mut(actor).unwrap();
    player.discovered.remove(&source);
    player.known_plots.remove(&source);
    for has_river in [true, false] {
        assert!(sim.game.board.set_river(site, source, has_river));
        assert_eq!(offer(&sim), has_river.then_some(Availability::Known));
        assert_eq!(sim.validate(actor, &selection).is_ok(), has_river);
    }
    assert!(sim.game.board.set_river(site, source, true));
    reveal_construction_fixture(&mut sim.game, actor);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&selection)
    );
    sim.execute(actor, selection.clone()).unwrap();
    let reservation = sim.game.board.get(site).unwrap().district.unwrap();
    assert!(sim.game.board.set_river(site, source, false));
    sim.game.cities.get_mut(city).unwrap().production = None;
    reveal_construction_fixture(&mut sim.game, actor);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&selection)
    );
    sim.execute(actor, selection).unwrap();
    assert_eq!(
        sim.game.board.get(site).unwrap().district,
        Some(reservation)
    );
}

#[test]
fn land_and_water_districts_respect_their_family_placement_rules() {
    let (rules, mut game, actor, city) = construction_fixture();
    let center = game.cities.get(city).unwrap().plot;
    let adjacent = game.board.neighbors(center)[0];
    let outer = game
        .board
        .neighbors(adjacent)
        .into_iter()
        .find(|&plot| game.board.distance(center, plot) == Some(2))
        .unwrap();
    game.cities.get_mut(city).unwrap().territory.insert(outer);
    game.board.get_mut(outer).unwrap().owner = Some(actor);
    for (civilization, kind) in [
        ("", DistrictKind::Encampment),
        ("zulu", DistrictKind::Ikanda),
        ("vietnam", DistrictKind::Thanh),
        ("", DistrictKind::Preserve),
    ] {
        game.players.get_mut(actor).unwrap().civilization = civilization.into();
        assert!(
            query::can_place_district(&rules, &game, city, adjacent, kind)
                .unwrap_err()
                .contains("cannot adjoin a City Center")
        );
        assert!(query::can_place_district(&rules, &game, city, outer, kind).is_ok());
    }
    game.players.get_mut(actor).unwrap().civilization.clear();
    assert!(
        query::can_place_district(&rules, &game, city, adjacent, DistrictKind::Aerodrome)
            .unwrap_err()
            .contains("flat land")
    );
    assert!(query::can_place_district(&rules, &game, city, outer, DistrictKind::Aerodrome).is_ok());

    let shore = game.board.neighbors(outer);
    for (civilization, kind) in [
        ("", DistrictKind::Harbor),
        ("england", DistrictKind::RoyalNavyDockyard),
        ("phoenicia", DistrictKind::Cothon),
        ("", DistrictKind::WaterPark),
        ("brazil", DistrictKind::Copacabana),
    ] {
        game.players.get_mut(actor).unwrap().civilization = civilization.into();
        for plot in &shore {
            game.board.get_mut(*plot).unwrap().terrain = Terrain::Coast;
        }
        game.board.get_mut(outer).unwrap().terrain = Terrain::Ocean;
        assert!(query::can_place_district(&rules, &game, city, outer, kind).is_err());
        game.board.get_mut(outer).unwrap().terrain = Terrain::Coast;
        assert!(query::can_place_district(&rules, &game, city, outer, kind).is_err());
        game.board.get_mut(adjacent).unwrap().terrain = Terrain::Grassland;
        assert!(query::can_place_district(&rules, &game, city, outer, kind).is_ok());
        game.board.get_mut(outer).unwrap().feature = Some(Feature::Reef);
        assert!(query::can_place_district(&rules, &game, city, outer, kind).is_err());
        game.board.get_mut(outer).unwrap().feature = None;
    }
    let other_center = shore
        .into_iter()
        .find(|&plot| game.board.distance(center, plot) == Some(3))
        .unwrap();
    let opponent = game.players.ids().find(|&p| p != actor).unwrap();
    game.board.get_mut(other_center).unwrap().terrain = Terrain::Grassland;
    self::city(&mut game, opponent, other_center);
    game.board.get_mut(outer).unwrap().terrain = Terrain::Grassland;
    for kind in [DistrictKind::Encampment, DistrictKind::Preserve] {
        assert!(
            query::can_place_district(&rules, &game, city, outer, kind)
                .unwrap_err()
                .contains("cannot adjoin a City Center")
        );
    }
}

#[test]
fn entertainment_district_reservations_block_production_and_purchase_in_both_directions() {
    use c6_sim::{Command, Simulator, engine::Currency};
    use std::sync::Arc;

    for (active, blocked) in [
        (DistrictKind::StreetCarnival, DistrictKind::Copacabana),
        (DistrictKind::Copacabana, DistrictKind::StreetCarnival),
    ] {
        let (rules, mut game, actor, city) = construction_fixture();
        let center = game.cities.get(city).unwrap().plot;
        let sites = game.board.neighbors(center);
        let item = |kind: DistrictKind| Production::District {
            kind,
            plot: if kind == DistrictKind::Copacabana {
                sites[0]
            } else {
                sites[1]
            },
            layout: Default::default(),
        };
        game.board.get_mut(sites[0]).unwrap().terrain = Terrain::Coast;
        game.board.get_mut(sites[0]).unwrap().hills = false;
        game.active_player = actor;
        let player = game.players.get_mut(actor).unwrap();
        player.civilization = "brazil".into();
        player.governors.push(Governor {
            kind: "reyna".into(),
            city: Some(city),
            promotions: [
                "harbormaster".into(),
                "tax_collector".into(),
                "contractor".into(),
            ]
            .into(),
            established_turn: game.turn,
            ..Governor::default()
        });
        game.cities.get_mut(city).unwrap().governor = Some("reyna".into());
        reveal_construction_fixture(&mut game, actor);
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let select = |kind| Command::SetProduction {
            city,
            production: item(kind),
        };
        let selection = select(blocked);
        let purchase = Command::Purchase {
            city,
            item: item(blocked),
            currency: Currency::Gold,
        };
        for command in [&selection, &purchase] {
            assert!(
                sim.player_view()
                    .unwrap()
                    .action_space()
                    .unwrap()
                    .contains(command)
            );
            sim.validate(actor, command).unwrap();
        }
        sim.execute(actor, select(active)).unwrap();
        for command in [selection, purchase] {
            assert_eq!(
                sim.player_view()
                    .unwrap()
                    .action_space()
                    .unwrap()
                    .availability(&command),
                None
            );
            assert!(
                sim.execute(actor, command)
                    .unwrap_err()
                    .to_string()
                    .contains("city already has")
            );
        }
    }
}

#[test]
fn construction_choices_include_spatial_production_and_unit_purchases_with_known_matching() {
    use c6_sim::{Command, Simulator};
    let (rules, game, actor, city) = construction_fixture();
    let mut sim = Simulator {
        rules: std::sync::Arc::new(rules.clone()),
        game: game.clone(),
    };
    let commands = construction_commands(&sim);
    assert!(commands.iter().any(|c|matches!(c,Command::SetProduction{production:Production::District{kind,..},..}if *kind==DistrictKind::Campus)));
    assert!(commands.iter().any(|c|matches!(c,Command::SetProduction{production:Production::Wonder{kind,..},..}if *kind == WonderKind::Oracle)));
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::Purchase {
            item: Production::Unit(kind),
            currency: c6_sim::engine::Currency::Gold,
            ..
        } if kind.kind == "spec_ops"
    )));
    assert!(!commands.iter().any(|c| matches!(c, Command::Purchase { item: Production::Unit(kind), .. } if kind.kind == "warrior")));
    for command in &commands {
        if matches!(
            command,
            Command::SetProduction {
                production: Production::District { .. } | Production::Wonder { .. },
                ..
            } | Command::Purchase {
                item: Production::District { .. },
                ..
            }
        ) {
            assert!(sim.validate(actor, command).is_ok(), "{command:?}");
        }
        match command {
            Command::SetProduction { city, production } => assert!(
                query::can_produce(&rules, &game, *city, production).is_ok(),
                "{command:?}"
            ),
            Command::Purchase {
                city,
                item,
                currency,
            } => assert!(
                query::can_purchase(
                    &rules,
                    &game,
                    *city,
                    item,
                    *currency == c6_sim::engine::Currency::Faith
                )
                .is_ok(),
                "{command:?}"
            ),
            Command::EditProductionQueue { .. } => {
                assert!(sim.validate(actor, command).is_ok(), "{command:?}");
            }
            _ => panic!("unexpected construction command"),
        }
    }
    for plot in &game.cities.get(city).unwrap().territory {
        for kind in rules.districts.keys() {
            let item = Production::District {
                kind: kind.into(),
                plot: *plot,
                layout: Default::default(),
            };
            let command = Command::SetProduction {
                city,
                production: item.clone(),
            };
            assert_eq!(
                commands.contains(&command),
                query::can_produce(&rules, &game, city, &item).is_ok(),
                "{command:?}"
            );
        }
        for kind in rules.wonders.keys() {
            let item = Production::Wonder {
                kind: kind.into(),
                plot: *plot,
                layout: Default::default(),
            };
            let command = Command::SetProduction {
                city,
                production: item.clone(),
            };
            assert_eq!(
                commands.contains(&command),
                query::can_produce(&rules, &game, city, &item).is_ok(),
                "{command:?}"
            );
        }
    }
    let selected = commands
        .iter()
        .find_map(|command| match command {
            Command::SetProduction {
                production: Production::District { kind, plot, .. },
                ..
            } if *kind == DistrictKind::Campus => Some(Production::District {
                kind: kind.clone(),
                plot: *plot,
                layout: Default::default(),
            }),
            _ => None,
        })
        .unwrap();
    sim.game.cities.get_mut(city).unwrap().production = Some(selected.clone());
    assert!(
        !construction_commands(&sim).contains(&Command::SetProduction {
            city,
            production: selected
        })
    );
}

#[test]
fn construction_is_hidden_state_equivalent_and_stale_placement_is_unconfirmed() {
    use c6_sim::{Simulator, action_space::Availability, player_view::ConstructionMethod};
    let (rules, mut game, actor, city) = construction_fixture();
    let target = game.board.neighbors(game.cities.get(city).unwrap().plot)[0];
    game.players.get_mut(actor).unwrap().visible.remove(&target);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let campus = Production::District {
        kind: DistrictKind::Campus,
        plot: target,
        layout: Default::default(),
    };
    let assess = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .assess_construction(city, &campus, ConstructionMethod::Select)
    };
    let snapshot = sim.snapshot_json().unwrap();
    let before = assess(&sim).unwrap();
    assert!(matches!(
        before.availability,
        Availability::Unconfirmed { .. }
    ));
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);

    let foreign = sim.game.players.ids().find(|id| *id != actor).unwrap();
    let tile = sim.game.board.get_mut(target).unwrap();
    tile.owner = Some(foreign);
    tile.resource = Some("uranium".into());
    tile.terrain = Terrain::Mountain;
    sim.game.units.insert(Unit {
        owner: foreign,
        kind: "warrior".into(),
        plot: target,
        hp: 100,
        ..Default::default()
    });
    assert_eq!(assess(&sim).unwrap(), before);

    let tile = sim.game.board.get(target).unwrap().clone();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.visible.insert(target);
    player.known_plots.insert(target, tile);
    assert!(assess(&sim).is_err());
}

#[test]
fn construction_discovery_applies_known_catalog_gates_to_unconfirmed_sites() {
    use c6_sim::{
        Simulator,
        action_space::Availability,
        player_view::{ConstructionCategory, ConstructionMethod},
    };

    let (rules, mut game, actor, city) = construction_fixture();
    let target = game.board.neighbors(game.cities.get(city).unwrap().plot)[0];
    game.players.get_mut(actor).unwrap().visible.remove(&target);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let campus = Production::District {
        kind: DistrictKind::Campus,
        plot: target,
        layout: Default::default(),
    };
    let oracle = Production::Wonder {
        kind: WonderKind::Oracle,
        plot: target,
        layout: Default::default(),
    };
    let availability = |sim: &Simulator, category, item: &Production| {
        sim.player_view()
            .unwrap()
            .construction_candidates(city, category, ConstructionMethod::Select)
            .unwrap()
            .into_iter()
            .find(|(candidate, _)| candidate == item)
            .map(|(_, choice)| choice.availability)
    };
    let campus_availability =
        |sim: &Simulator| availability(sim, ConstructionCategory::Districts, &campus);
    let oracle_availability =
        |sim: &Simulator| availability(sim, ConstructionCategory::Wonders, &oracle);
    assert!(matches!(
        campus_availability(&sim),
        Some(Availability::Unconfirmed { .. })
    ));
    assert!(matches!(
        oracle_availability(&sim),
        Some(Availability::Unconfirmed { .. })
    ));

    let campus_tech = sim.rules.districts[DistrictKind::Campus]
        .requirements
        .technology
        .as_ref()
        .unwrap();
    let oracle_civic = sim.rules.wonders[WonderKind::Oracle]
        .requirements
        .civic
        .as_ref()
        .unwrap()
        .clone();
    let player = sim.game.players.get_mut(actor).unwrap();
    assert!(player.technologies.remove(campus_tech));
    assert!(player.civics.remove(&oracle_civic));
    assert_eq!(campus_availability(&sim), None);
    assert_eq!(oracle_availability(&sim), None);

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(oracle_civic);
    assert!(matches!(
        oracle_availability(&sim),
        Some(Availability::Unconfirmed { .. })
    ));
    sim.game.world.wonders.insert(WonderKind::Oracle, city);
    assert_eq!(oracle_availability(&sim), None);
}

#[test]
fn construction_requires_confirmed_adjacency_for_discovery_and_execution() {
    use c6_sim::{
        Command, Simulator,
        action_space::{ActionFamily, ActionSpace, Availability},
        engine::Error,
        rng::Rng,
    };
    use std::sync::Arc;

    let (rules, mut game, actor, city) = construction_fixture();
    game.active_player = actor;
    let site = game.board.neighbors(game.cities.get(city).unwrap().plot)[0];
    let neighbors = game.board.neighbors(site);
    let [resource_plot, still_hidden, ..] = neighbors.as_slice() else {
        panic!("expected an interior construction site");
    };
    game.board.get_mut(site).unwrap().hills = false;
    reveal_construction_fixture(&mut game, actor);
    let actor_state = game.players.get_mut(actor).unwrap();
    for plot in [resource_plot, still_hidden] {
        actor_state.visible.remove(plot);
        actor_state.discovered.remove(plot);
        actor_state.known_plots.remove(plot);
    }
    let production = Production::Wonder {
        kind: WonderKind::Stonehenge,
        plot: site,
        layout: Default::default(),
    };
    let command = Command::SetProduction { city, production };
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let space = sim.player_view().unwrap().action_space().unwrap();
    let availability = space.availability(&command).cloned();
    assert!(matches!(
        availability,
        Some(Availability::Unconfirmed { .. })
    ));
    assert!(!space.contains(&command));
    assert!(!space.representative_commands().contains(&command));
    let mut only_unconfirmed = ActionSpace {
        families: space
            .families
            .iter()
            .filter(|family| family.choices.contains(&command))
            .cloned()
            .collect(),
        obligations: space.obligations.clone(),
    };
    assert_eq!(only_unconfirmed.sample(&mut Rng::new(1)), None);
    let mut confirmed_family = only_unconfirmed.families[0].clone();
    confirmed_family.availability = Availability::Known;
    confirmed_family.choices = ActionFamily::Base(vec![command.clone()]);
    only_unconfirmed.families.push(confirmed_family);
    assert_eq!(
        only_unconfirmed.availability(&command),
        Some(&Availability::Known)
    );
    assert!(only_unconfirmed.contains(&command));
    assert_eq!(
        only_unconfirmed.sample(&mut Rng::new(1)),
        Some(command.clone())
    );

    let rejection = sim.validate(actor, &command);
    assert!(
        matches!(&rejection, Err(Error::Invalid(reason)) if reason.starts_with("construction placement unconfirmed:"))
    );
    for hidden_resource in [None, Some("stone".into())] {
        sim.game.board.get_mut(*resource_plot).unwrap().resource = hidden_resource;
        assert_eq!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .availability(&command),
            availability.as_ref()
        );
        let before = sim.snapshot_json().unwrap();
        assert_eq!(sim.validate(actor, &command), rejection);
        assert_eq!(
            sim.execute(actor, command.clone()).unwrap_err(),
            rejection.clone().unwrap_err()
        );
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }

    let plot = sim.game.board.get(*resource_plot).unwrap().clone();
    let actor_state = sim.game.players.get_mut(actor).unwrap();
    actor_state.visible.insert(*resource_plot);
    actor_state.discovered.insert(*resource_plot);
    actor_state.known_plots.insert(*resource_plot, plot);
    let space = sim.player_view().unwrap().action_space().unwrap();
    assert!(!sim.player_view().unwrap().is_visible(*still_hidden));
    assert_eq!(space.availability(&command), Some(&Availability::Known));
    assert!(space.contains(&command));
    sim.validate(actor, &command).unwrap();
    sim.execute(actor, command.clone()).unwrap();

    sim.game.cities.get_mut(city).unwrap().production = None;
    sim.game.board.get_mut(*resource_plot).unwrap().resource = None;
    reveal_construction_fixture(&mut sim.game, actor);
    // A retained site resumes its admitted placement after losing adjacency.
    assert_eq!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&command),
        Some(&Availability::Known)
    );
    sim.validate(actor, &command).unwrap();
    sim.execute(actor, command.clone()).unwrap();
    assert_eq!(sim.game.world.wonder_sites[&site].city, city);

    // Destroying the footprint makes this a fresh placement, so the original
    // known adjacency requirement must reject discovery and execution again.
    c6_sim::production::wonder_site_removed(&sim.rules, &mut sim.game, site);
    reveal_construction_fixture(&mut sim.game, actor);
    assert_eq!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&command),
        None
    );
    assert!(
        matches!(sim.validate(actor, &command), Err(Error::Invalid(reason)) if reason.contains("AdjacentResource") && !reason.contains("unconfirmed"))
    );
    let before = sim.snapshot_json().unwrap();
    assert!(
        matches!(sim.execute(actor, command), Err(Error::Invalid(reason)) if reason.contains("AdjacentResource") && !reason.contains("unconfirmed"))
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn stock_purchase_preview_checks_funds_and_leaves_occupancy_to_execution() {
    use c6_sim::{Command, Simulator, engine::Currency};

    let (rules, mut game, actor, city) = construction_fixture();
    game.players.get_mut(actor).unwrap().gold.set_cents(0);
    game.players.get_mut(actor).unwrap().faith = 0.into();
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    assert!(
        !construction_commands(&sim)
            .iter()
            .any(|c| matches!(c, Command::Purchase { .. }))
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(1_000_000);
    let kind = "spec_ops";
    let command = Command::Purchase {
        city,
        item: Production::Unit(kind.into()),
        currency: Currency::Gold,
    };
    assert!(construction_commands(&sim).contains(&command));
    let center = sim.game.cities.get(city).unwrap().plot;
    let slots: Vec<_> = std::iter::once(center)
        .chain(sim.game.board.neighbors(center))
        .collect();
    for plot in slots {
        let unit = sim.game.units.insert(Unit {
            owner: actor,
            kind: "warrior".into(),
            plot,
            hp: 100,
            ..Default::default()
        });
        sim.game.players.get_mut(actor).unwrap().units.push(unit);
    }
    assert!(construction_commands(&sim).contains(&command));
    assert!(sim.validate(actor, &command).is_err());
}

fn add_deployment_district(
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        plot,
        kind,
        ..Default::default()
    });
    let c = game.cities.get_mut(city).unwrap();
    c.districts.push(id);
    c.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.district = Some(id);
    tile.owner = Some(c.owner);
    id
}

#[test]
fn trained_land_combat_units_prefer_the_operating_encampment_family() {
    use c6_sim::{Command, Simulator, engine, production};
    use std::sync::Arc;

    for kind in [
        DistrictKind::Encampment,
        DistrictKind::Thanh,
        DistrictKind::Ikanda,
        DistrictKind::Oppidum,
    ] {
        let (rules, mut game, actor, city) = construction_fixture();
        game.active_player = actor;
        let center = game.cities.get(city).unwrap().plot;
        let plot = game
            .board
            .ids()
            .find(|&plot| game.board.distance(center, plot) == Some(2))
            .unwrap();
        add_deployment_district(&mut game, city, plot, kind);
        reveal_construction_fixture(&mut game, actor);

        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let item = Production::Unit("spec_ops".into());
        let selection = Command::SetProduction {
            city,
            production: item.clone(),
        };
        sim.execute(actor, selection).unwrap();
        let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
        production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
        assert!(engine::complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut Vec::new()
        ));
        let unit = sim
            .game
            .units
            .iter()
            .find(|(_, unit)| unit.kind == "spec_ops")
            .unwrap()
            .1;
        assert_eq!(
            unit.plot,
            if kind == DistrictKind::Oppidum {
                center
            } else {
                plot
            },
            "{kind}"
        );
    }
}

#[test]
fn land_combat_purchases_follow_the_live_encampment_and_city_center_slots() {
    use c6_sim::production::ConstructionStatus;
    use c6_sim::{Command, Simulator, action_space::Availability, engine::Currency};
    use std::sync::Arc;

    let (rules, mut game, actor, city) = construction_fixture();
    game.active_player = actor;
    let center = game.cities.get(city).unwrap().plot;
    let neighbors = game.board.neighbors(center);
    let outer: Vec<_> = game
        .board
        .ids()
        .filter(|&plot| game.board.distance(center, plot) == Some(2))
        .take(3)
        .collect();
    let [encampment, reserve, other_reserve] = outer[..] else {
        panic!("expected three plots two tiles from the City Center");
    };
    let district = add_deployment_district(&mut game, city, encampment, DistrictKind::Encampment);
    game.districts.get_mut(district).unwrap().buildings =
        ["barracks".into(), "armory".into()].into();
    let plaza =
        add_deployment_district(&mut game, city, neighbors[0], DistrictKind::GovernmentPlaza);
    game.districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .install("grand_masters_chapel".into());
    reveal_construction_fixture(&mut game, actor);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };

    let purchase = |kind: &str, currency| Command::Purchase {
        city,
        item: Production::Unit(kind.into()),
        currency,
    };
    let availability = |sim: &Simulator, command: &Command| {
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(command)
            .cloned()
    };
    let unit_id = |sim: &Simulator, kind: &str, plot| {
        sim.game
            .units
            .iter()
            .find_map(|(id, unit)| (unit.kind == kind && unit.plot == plot).then_some(id))
            .unwrap()
    };

    for (kind, reserve_plot) in [("military_engineer", reserve), ("builder", other_reserve)] {
        sim.execute(actor, purchase(kind, Currency::Gold)).unwrap();
        let id = unit_id(&sim, kind, center);
        sim.game.units.get_mut(id).unwrap().plot = reserve_plot;
    }
    assert_eq!(
        query::deployment_plot(&sim.rules, &sim.game, city, "warrior_monk"),
        Some(center)
    );
    assert_eq!(
        query::deployment_plot(&sim.rules, &sim.game, city, "spec_ops"),
        Some(center)
    );

    let mut block_slot = |plot| {
        let unit = sim.game.units.insert(Unit {
            owner: actor,
            kind: "warrior".into(),
            plot,
            hp: 100,
            ..Default::default()
        });
        sim.game.players.get_mut(actor).unwrap().units.push(unit);
        unit
    };
    let center_blocker = block_slot(center);
    for plot in neighbors {
        block_slot(plot);
    }
    let gold = purchase("spec_ops", Currency::Gold);
    let faith = purchase("spec_ops", Currency::Faith);
    for command in [&gold, &faith] {
        assert_eq!(availability(&sim, command), Some(Availability::Known));
        sim.validate(actor, command).unwrap();
    }
    sim.execute(actor, gold).unwrap();
    let recruited = unit_id(&sim, "spec_ops", encampment);
    assert_eq!(availability(&sim, &faith), Some(Availability::Known));
    assert!(sim.validate(actor, &faith).is_err());

    sim.game.units.get_mut(recruited).unwrap().plot = reserve;
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(availability(&sim, &faith), Some(Availability::Known));
    assert!(sim.validate(actor, &faith).is_err());
    let d = sim.game.districts.get_mut(district).unwrap();
    d.construction = ConstructionStatus::Complete;
    d.pillaged = true;
    assert_eq!(availability(&sim, &faith), Some(Availability::Known));
    assert!(sim.validate(actor, &faith).is_err());

    sim.game.units.get_mut(center_blocker).unwrap().plot = other_reserve;
    assert_eq!(availability(&sim, &faith), Some(Availability::Known));
    sim.execute(actor, faith.clone()).unwrap();
    unit_id(&sim, "spec_ops", center);

    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    assert_eq!(availability(&sim, &faith), Some(Availability::Known));
    sim.execute(actor, faith).unwrap();
    unit_id(&sim, "spec_ops", encampment);
}

#[test]
fn later_military_districts_override_the_tentative_site_or_city_center() {
    use c6_sim::{Command, Simulator, engine::Currency};

    let (rules, mut game, actor, city) = construction_fixture();
    let center = game.cities.get(city).unwrap().plot;
    let sites: Vec<_> = game
        .board
        .ids()
        .filter(|&plot| game.board.distance(center, plot) == Some(2))
        .take(2)
        .collect();
    let [first, last] = sites[..] else {
        panic!("expected two military sites")
    };
    add_deployment_district(&mut game, city, first, DistrictKind::Encampment);
    add_deployment_district(&mut game, city, last, DistrictKind::Thanh);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let command = Command::Purchase {
        city,
        item: Production::Unit("spec_ops".into()),
        currency: Currency::Gold,
    };
    sim.execute(actor, command.clone()).unwrap();
    let unit = sim.game.units.ids().next().unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().plot, last);
    sim.game.units.get_mut(unit).unwrap().plot = first;
    sim.execute(actor, command.clone()).unwrap();
    assert_eq!(sim.game.units.get(UnitId(unit.0 + 1)).unwrap().plot, last);
    let reserve = sim.game.board.neighbors(center)[0];
    sim.game.units.get_mut(unit).unwrap().plot = reserve;
    sim.execute(actor, command).unwrap();
    assert_eq!(sim.game.units.get(UnitId(unit.0 + 2)).unwrap().plot, center);
}

#[test]
fn civilian_purchase_preflight_requires_a_free_city_center_slot() {
    use c6_sim::{Command, Simulator, engine::Currency};

    let (rules, mut game, actor, city) = construction_fixture();
    let center = game.cities.get(city).unwrap().plot;
    let district = game
        .board
        .ids()
        .find(|&plot| game.board.distance(center, plot) == Some(2))
        .unwrap();
    add_deployment_district(&mut game, city, district, DistrictKind::Encampment);
    let blocker = game.units.insert(Unit {
        owner: actor,
        kind: "builder".into(),
        plot: center,
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(blocker);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let purchase = Command::Purchase {
        city,
        item: Production::Unit("builder".into()),
        currency: Currency::Gold,
    };
    assert!(sim.player_view().unwrap().allows(&purchase).unwrap());
    let before = sim.snapshot_json().unwrap();
    assert!(matches!(
        sim.execute(actor, purchase),
        Err(c6_sim::engine::Error::Invalid(reason)) if reason == "no room for purchased unit"
    ));
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn city_center_fallout_checks_active_progress_and_build_charges() {
    use c6_sim::{
        Command, Simulator,
        engine::Currency,
        production::{self, QueueEdit},
    };

    let (rules, game, actor, city) = construction_fixture();
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let center = sim.game.cities.get(city).unwrap().plot;
    let target = Production::Unit("spec_ops".into());
    let builder = Production::Unit("builder".into());
    production::select(&sim.rules, &mut sim.game, city, target.clone()).unwrap();
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append {
                item: builder.clone(),
            },
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &target).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost + 17).unwrap();

    sim.game
        .systems
        .air
        .fallout
        .insert(center, sim.game.turn + 10);
    let buy = |item| Command::Purchase {
        city,
        item,
        currency: Currency::Gold,
    };
    assert!(
        !sim.player_view()
            .unwrap()
            .allows(&buy(target.clone()))
            .unwrap()
    );
    assert!(sim.validate(actor, &buy(target)).is_err());
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&buy(builder.clone()))
            .unwrap()
    );
    assert!(sim.validate(actor, &buy(builder.clone())).is_ok());

    production::add(&sim.rules, &mut sim.game, city, 100).unwrap();
    let c = sim.game.cities.get(city).unwrap();
    assert_eq!(c.production.as_ref(), Some(&builder));
    assert_eq!(c.production_bank.overflow, 0);
    assert_eq!(c.production_bank.invested(&builder), 0);
    assert!(sim.game.units.is_empty());
}

#[test]
fn stock_naval_city_center_access_applies_to_training_and_purchases() {
    use c6_sim::{Command, Simulator, engine, engine::Currency, production};

    for (access, coastal, can_train) in [
        (Some(true), false, true),
        (Some(false), true, false),
        (None, true, true),
        (None, false, false),
    ] {
        let (rules, mut game, actor, city) = construction_fixture();
        let center = game.cities.get(city).unwrap().plot;
        game.cities.get_mut(city).unwrap().naval_access = access;
        if coastal {
            let shore = game.board.neighbors(center)[0];
            game.board.get_mut(shore).unwrap().terrain = Terrain::Coast;
        }
        reveal_construction_fixture(&mut game, actor);
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };
        let item = Production::Unit("aircraft_carrier".into());
        let selection = Command::SetProduction {
            city,
            production: item.clone(),
        };
        let purchase = Command::Purchase {
            city,
            item: item.clone(),
            currency: Currency::Gold,
        };
        let view = sim.player_view().unwrap();
        assert_eq!(view.allows(&selection).unwrap(), can_train, "{access:?}");
        assert_eq!(view.allows(&purchase).unwrap(), can_train, "{access:?}");
        assert_eq!(view.purchase_deployment_blocked(city, &item), !can_train);
        assert_eq!(sim.validate(actor, &purchase).is_ok(), can_train);
        assert_eq!(sim.execute(actor, selection).is_ok(), can_train);
        if can_train {
            let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
            production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
            assert!(engine::complete_city_production(
                &sim.rules,
                &mut sim.game,
                city,
                &mut Vec::new()
            ));
            assert_eq!(sim.game.units.iter().next().unwrap().1.plot, center);
        }
    }
}

#[test]
fn stock_naval_training_legacy_access_quotes_do_not_reveal_hidden_water() {
    use c6_sim::{Command, Simulator, action_space::Availability};

    let (rules, mut game, actor, city) = construction_fixture();
    let center = game.cities.get(city).unwrap().plot;
    let shore = game.board.neighbors(center)[0];
    {
        let player = game.players.get_mut(actor).unwrap();
        player.visible.remove(&shore);
        player.discovered.remove(&shore);
        player.known_plots.remove(&shore);
    }
    let item = Production::Unit("aircraft_carrier".into());
    let command = Command::SetProduction {
        city,
        production: item.clone(),
    };
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    for terrain in [Terrain::Grassland, Terrain::Coast] {
        sim.game.board.get_mut(shore).unwrap().terrain = terrain;
        let view = sim.player_view().unwrap();
        assert!(!view.purchase_deployment_blocked(city, &item));
        assert!(matches!(
            view.action_space().unwrap().availability(&command),
            Some(Availability::Conditional { reason })
                if reason == "naval unit requires coastal city or Harbor"
        ));
        assert_eq!(
            sim.validate(actor, &command).is_ok(),
            terrain == Terrain::Coast
        );
    }
}

#[test]
fn stock_naval_training_checks_a_pillaged_harbor_against_stored_center_access() {
    use c6_sim::{Command, Simulator, production, production::QueueEdit};

    let (rules, mut game, actor, city) = construction_fixture();
    let center = game.cities.get(city).unwrap().plot;
    let harbor_plot = game.board.neighbors(center)[0];
    game.board.get_mut(harbor_plot).unwrap().terrain = Terrain::Coast;
    let harbor = add_deployment_district(&mut game, city, harbor_plot, DistrictKind::Harbor);
    game.districts.get_mut(harbor).unwrap().pillaged = true;
    game.cities.get_mut(city).unwrap().naval_access = Some(true);
    reveal_construction_fixture(&mut game, actor);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let item = Production::Unit("aircraft_carrier".into());
    let builder = Production::Unit("builder".into());
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append {
                item: builder.clone(),
            },
        },
    )
    .unwrap();
    sim.game.cities.get_mut(city).unwrap().naval_access = Some(false);
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.production.as_ref(), Some(&builder));
    assert_eq!(state.production_bank.invested(&builder), 0);
    assert!(sim.game.players.get(actor).unwrap().units.is_empty());
}

#[test]
fn stock_naval_training_factory_chooses_center_geometrically_before_validation() {
    use c6_sim::{Simulator, engine, production};
    use std::collections::BTreeSet;

    for (water_size, expect_at_harbor) in [(9, true), (10, false)] {
        let (rules, mut game, actor, city) = construction_fixture();
        let center = game.cities.get(city).unwrap().plot;
        let harbor = game.board.neighbors(center)[0];
        let mut water = BTreeSet::from([harbor]);
        while water.len() < water_size {
            let next = water
                .iter()
                .flat_map(|&plot| game.board.neighbors(plot))
                .find(|plot| *plot != center && !water.contains(plot))
                .unwrap();
            water.insert(next);
        }
        for plot in water {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        add_deployment_district(&mut game, city, harbor, DistrictKind::Harbor);
        game.cities.get_mut(city).unwrap().naval_access = Some(false);
        let resident = game.units.insert(Unit {
            owner: actor,
            kind: "galley".into(),
            plot: harbor,
            hp: 100,
            ..Default::default()
        });
        game.players.get_mut(actor).unwrap().units.push(resident);
        let item = Production::Unit("aircraft_carrier".into());
        let cost = query::production_cost_in_city(&rules, &game, city, &item).unwrap();
        production::select(&rules, &mut game, city, item.clone()).unwrap();
        production::add(&rules, &mut game, city, cost + 17).unwrap();
        assert!(engine::complete_city_production(
            &rules,
            &mut game,
            city,
            &mut Vec::new()
        ));
        let unit = UnitId(resident.0 + 1);
        assert_eq!(
            game.units.get(unit).map(|unit| unit.plot),
            expect_at_harbor.then_some(harbor)
        );
        let bank = &game.cities.get(city).unwrap().production_bank;
        assert_eq!(bank.invested(&item), 0);
        assert_eq!(bank.overflow, 17);
        let sim = Simulator {
            rules: rules.into(),
            game,
        };
        assert_eq!(
            sim.player_view()
                .unwrap()
                .owned_unplaced_unit(unit)
                .is_some(),
            !expect_at_harbor
        );
    }
}

#[test]
fn city_state_training_factory_skips_an_enemy_occupied_encampment() {
    use c6_sim::{engine, production};

    let (rules, mut game, actor, city) = construction_fixture();
    let enemy = game.players.ids().find(|&id| id != actor).unwrap();
    game.players.get_mut(actor).unwrap().kind = PlayerKind::CityState;
    game.diplomacy.relation_mut(actor, enemy).at_war = true;
    let center = game.cities.get(city).unwrap().plot;
    let encampment = game.board.neighbors(center)[0];
    add_deployment_district(&mut game, city, encampment, DistrictKind::Encampment);
    let resident = game.units.insert(Unit {
        owner: actor,
        kind: "warrior".into(),
        plot: center,
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(resident);
    let occupier = game.units.insert(Unit {
        owner: enemy,
        kind: "warrior".into(),
        plot: encampment,
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(enemy).unwrap().units.push(occupier);

    let item = Production::Unit("spec_ops".into());
    let cost = query::production_cost_in_city(&rules, &game, city, &item).unwrap();
    production::select(&rules, &mut game, city, item).unwrap();
    production::add(&rules, &mut game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        city,
        &mut Vec::new()
    ));
    let recruited = game
        .units
        .iter()
        .find(|(_, unit)| unit.kind == "spec_ops")
        .unwrap()
        .1;
    assert_eq!(recruited.plot, center);
}

#[test]
fn stock_naval_purchase_falls_back_from_harbor_only_to_an_open_sea_center() {
    use c6_sim::{Command, Simulator, engine::Currency};

    for (open_sea, center_access) in [(false, false), (true, true), (true, false)] {
        let (rules, mut game, actor, city) = construction_fixture();
        let center = game.cities.get(city).unwrap().plot;
        let harbor = game
            .board
            .ids()
            .find(|&plot| game.board.distance(center, plot) == Some(2))
            .unwrap();
        if open_sea {
            for (index, tile) in game.board.plots.iter_mut().enumerate() {
                if index != center.0 as usize {
                    tile.terrain = Terrain::Coast;
                }
            }
        }
        game.board.get_mut(harbor).unwrap().terrain = Terrain::Coast;
        add_deployment_district(&mut game, city, harbor, DistrictKind::Harbor);
        game.cities.get_mut(city).unwrap().naval_access = Some(center_access);
        let resident = game.units.insert(Unit {
            owner: actor,
            kind: "galley".into(),
            plot: harbor,
            hp: 100,
            ..Default::default()
        });
        game.players.get_mut(actor).unwrap().units.push(resident);
        assert_eq!(c6_sim::geography::is_lake(&game, harbor), !open_sea);
        reveal_construction_fixture(&mut game, actor);
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };
        let item = Production::Unit("aircraft_carrier".into());
        assert!(
            !sim.player_view()
                .unwrap()
                .purchase_deployment_blocked(city, &item)
        );
        sim.execute(
            actor,
            Command::Purchase {
                city,
                item,
                currency: Currency::Gold,
            },
        )
        .unwrap();
        let ship = sim.game.units.get(UnitId(resident.0 + 1));
        let expected = if open_sea {
            center_access.then_some(center)
        } else {
            Some(harbor)
        };
        assert_eq!(ship.map(|unit| unit.plot), expected);
    }
}

#[test]
fn stock_city_recruitment_without_a_legal_plot_preserves_owner_ids_and_gold_upkeep() {
    use c6_sim::{
        Command, Simulator,
        engine::{self, Currency},
        production, unit_economy,
    };

    let (rules, mut game, actor, city) = construction_fixture();
    let center = game.cities.get(city).unwrap().plot;
    let harbor = game
        .board
        .ids()
        .find(|&plot| game.board.distance(center, plot) == Some(2))
        .unwrap();
    let tile = game.board.get_mut(harbor).unwrap();
    tile.terrain = Terrain::Coast;
    tile.feature = Some(Feature::Ice);
    add_deployment_district(&mut game, city, harbor, DistrictKind::Harbor);
    reveal_construction_fixture(&mut game, actor);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let item = Production::Unit("aircraft_carrier".into());
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    production::select(&sim.rules, &mut sim.game, city, item.clone()).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost + 17).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    let bank = &sim.game.cities.get(city).unwrap().production_bank;
    assert_eq!(bank.invested(&item), 0);
    assert_eq!(bank.overflow, 17);
    let charge = query::purchase_cost(&sim.rules, &sim.game, actor, city, &item, false).unwrap();
    let starting_gold = sim.game.players.get(actor).unwrap().gold.cents();
    sim.execute(
        actor,
        Command::Purchase {
            city,
            item,
            currency: Currency::Gold,
        },
    )
    .unwrap();
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents(),
        starting_gold - charge
    );
    assert!(sim.game.units.is_empty());
    assert_eq!(sim.player_view().unwrap().owned_units().count(), 0);
    assert_eq!(
        unit_economy::total_gold_maintenance(&sim.rules, &sim.game, actor),
        2 * sim.rules.units["aircraft_carrier"].maintenance,
    );
    assert_eq!(
        sim.game.systems.tactics.strongest_melee[&actor],
        sim.rules.units["aircraft_carrier"].melee,
    );

    let saved = serde_json::to_value(&sim.game).unwrap();
    for id in [0, 1] {
        assert_eq!(
            saved["units"]["unplaced"][id.to_string()]["kind"],
            "aircraft_carrier"
        );
        assert!(saved["units"]["slots"][id].is_null());
        assert!(saved["units"]["plot_entries"][id.to_string()].is_null());
        let command = Command::MoveUnit {
            unit: UnitId(id as u32),
            to: harbor,
        };
        assert!(!sim.player_view().unwrap().allows(&command).unwrap());
        assert!(sim.validate(actor, &command).is_err());
    }
    sim.game = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(serde_json::to_value(&sim.game).unwrap(), saved);
    sim.execute(
        actor,
        Command::Purchase {
            city,
            item: Production::Unit("builder".into()),
            currency: Currency::Gold,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.ids().collect::<Vec<_>>(), [UnitId(2)]);
}

#[test]
fn navigation_prunes_known_rough_terrain_at_low_movement() {
    use c6_sim::{Command, engine::Simulator, query::movement::Affordability};
    use std::sync::Arc;

    let (rules, mut game, actor, city) = construction_fixture();
    let from = game.cities.get(city).unwrap().plot;
    let destinations = game.board.neighbors(from);
    let rough = destinations[0];
    let flat = destinations[1];
    let rough_plot = game.board.get_mut(rough).unwrap();
    rough_plot.hills = true;
    rough_plot.feature = Some(Feature::Woods);
    assert!(game.board.set_river(from, rough, true));
    let unit = game.units.insert(Unit {
        owner: actor,
        kind: "warrior".into(),
        plot: from,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(1),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(unit);
    reveal_construction_fixture(&mut game, actor);

    let move_to_rough = Command::MoveUnit { unit, to: rough };
    let move_to_flat = Command::MoveUnit { unit, to: flat };
    // The City Center waives the river surcharge. The hills and Woods still cost movement.
    assert_eq!(
        query::movement_cost(&rules, &game, unit, rough).unwrap(),
        c6_sim::MovementPoints::from_whole(3)
    );
    game.active_player = actor;
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    assert_eq!(
        sim.player_view()
            .unwrap()
            .move_unit_affordability(unit, rough),
        Affordability::Unaffordable
    );
    let space = sim.player_view().unwrap().action_space().unwrap();
    assert!(!space.contains(&move_to_rough));
    assert!(space.contains(&move_to_flat));

    let full = query::unit_stats(&sim.rules, &sim.game, unit)
        .unwrap()
        .movement;
    sim.game.units.get_mut(unit).unwrap().movement = full;
    let space = sim.player_view().unwrap().action_space().unwrap();
    assert!(space.contains(&move_to_rough));

    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::from_whole(1);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&rough);
    assert_eq!(
        sim.player_view()
            .unwrap()
            .move_unit_affordability(unit, rough),
        Affordability::Unresolved
    );
    let space = sim.player_view().unwrap().action_space().unwrap();
    assert!(space.contains(&move_to_rough));
}
