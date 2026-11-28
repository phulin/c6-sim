//! Derived values respond to current authoritative state without consuming RNG.
use c6_sim::tactics::PromotionId;
use c6_sim::city_economy::FoodBank;
use c6_sim::model::BuildingKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::membership::TechnologyId;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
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
        player.civilization = None;
        player.leader = None;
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
        kind: UnitKind::Warrior,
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
        .insert_id(PromotionId::Sanjo);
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
fn fractional_fishery_housing_and_loyalty_affect_growth_without_rounding_early() {
    let (rules, mut game, a, _) = fixture();
    let city_id = city(&mut game, a, PlotId(20));
    let plot = PlotId(21);
    game.cities.get_mut(city_id).unwrap().territory.insert(plot);
    game.board.get_mut(plot).unwrap().owner = Some(a);
    let before = c6_sim::city_economy::housing_hundredths(&rules, &game, city_id);
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Fishery,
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
    // Keep the farm-specific yield and housing checks from the consolidated
    // direct-mutation case alongside this checked-command route scenario.
    let farm_city = city(&mut game, defender, PlotId(30));
    let farm_plot = PlotId(31);
    game.cities
        .get_mut(farm_city)
        .unwrap()
        .territory
        .insert(farm_plot);
    let farm_tile = game.board.get_mut(farm_plot).unwrap();
    farm_tile.owner = Some(defender);
    farm_tile.road = RouteTier::Ancient;
    farm_tile.improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    let farm_yields = query::tile_yields(&rules, &game, farm_plot);
    let farm_housing = city_economy::housing_hundredths(&rules, &game, farm_city);
    game.board.get_mut(farm_plot).unwrap().route_pillaged = true;
    assert_eq!(query::tile_yields(&rules, &game, farm_plot), farm_yields);
    assert_eq!(
        city_economy::housing_hundredths(&rules, &game, farm_city),
        farm_housing
    );
    game.board
        .get_mut(farm_plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert!(query::tile_yields(&rules, &game, farm_plot).food < farm_yields.food);
    assert_eq!(
        city_economy::housing_hundredths(&rules, &game, farm_city),
        farm_housing - 50
    );
    let plot = PlotId(21);
    let exit = PlotId(22);
    game.cities.get_mut(city_id).unwrap().territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(defender);
    tile.hills = true;
    tile.road = RouteTier::Ancient;
    tile.resource = Some(ResourceKind::Iron);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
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
            rules.resources[ResourceKind::Iron]
                .reveal_technology
                .clone()
                .unwrap(),
            TechnologyId::Apprenticeship,
        ]);
    game.diplomacy.relation_mut(attacker, defender).at_war = true;
    let warrior = game.units.insert(Unit {
        owner: attacker,
        plot,
        kind: UnitKind::Warrior,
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
    assert_eq!(full.2[&ResourceKind::Iron], 2);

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
    assert!(!damaged.2.contains_key(&ResourceKind::Iron));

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
        kind: UnitKind::Builder,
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
        buildings: [BuildingKind::FloodBarrier].into(),
        ..Default::default()
    });
    game.cities.get_mut(city_id).unwrap().districts.push(center);
    assert_eq!(
        query::worked_plot_yields(&rules, &game, city_id, plot),
        normal
    );
}

#[test]
fn competing_luxuries_keep_owner_order_and_prior_score_ties() {
    let (mut rules, mut game, owner, _) = fixture();
    let cities = [20, 30, 40].map(|plot| city(&mut game, owner, PlotId(plot)));
    game.cities.get_mut(cities[0]).unwrap().amenities_bonus = 1;
    let player = game.players.get_mut(owner).unwrap();
    player.cities = [cities[2], cities[0], cities[1]].into();
    for key in [
        ResourceKind::Amber,
        ResourceKind::Diamonds,
        ResourceKind::Perfume,
    ] {
        rules.resources.get_mut(key).unwrap().amenity_cities = 1;
        player.resources.insert(key, 1);
    }
    let allocation = |game: &Game| cities.map(|id| query::luxury_amenities(&rules, game, id));
    assert_eq!(allocation(&game), [0, 2, 1]);

    game.players
        .get_mut(owner)
        .unwrap()
        .resources
        .remove(ResourceKind::Perfume);
    assert_eq!(allocation(&game), [0, 1, 1]);
    game.players
        .get_mut(owner)
        .unwrap()
        .resources
        .remove(ResourceKind::Diamonds);
    assert_eq!(allocation(&game), [0, 0, 1]);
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
            identity: CityStateIdentity::BuenosAires,
            category: CityStateCategory::Industrial,
            quests: Default::default(),
        },
    );
    let player = game.players.get_mut(owner).unwrap();
    player.envoys.insert(state, 3);
    player
        .resources
        .extend([(ResourceKind::Wheat, 2), (ResourceKind::Rice, 1)]);

    assert_eq!(
        cities.map(|id| query::luxury_amenities(&rules, &game, id)),
        [1, 1, 0]
    );
}

#[test]
fn escorts_use_both_derived_speeds_and_both_terrain_costs() {
    let (rules, mut game, a, _) = fixture();
    let scout = game.units.insert(Unit {
        owner: a,
        kind: UnitKind::Scout,
        plot: PlotId(20),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(3),
        promotions: [PromotionId::Ranger].into(),
        ..Default::default()
    });
    let builder = game.units.insert(Unit {
        owner: a,
        kind: UnitKind::Builder,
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
    player.technologies = rules
        .technologies
        .keys()
        .filter_map(|key| key.technology())
        .collect();
    player.civics = rules.civics.keys().filter_map(|key| key.civic()).collect();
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
    tile.resource = Some(ResourceKind::Uranium);
    tile.terrain = Terrain::Mountain;
    sim.game.units.insert(Unit {
        owner: foreign,
        kind: UnitKind::Warrior,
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
        let item = Production::Unit(UnitKind::SpecOps.into());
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
            .find(|(_, unit)| unit.kind == UnitKind::SpecOps)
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
    let target = Production::Unit(UnitKind::SpecOps.into());
    let builder = Production::Unit(UnitKind::Builder.into());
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
    let item = Production::Unit(UnitKind::AircraftCarrier.into());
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
            kind: UnitKind::Galley,
            plot: harbor,
            hp: 100,
            ..Default::default()
        });
        game.players.get_mut(actor).unwrap().units.push(resident);
        let item = Production::Unit(UnitKind::AircraftCarrier.into());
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
        kind: UnitKind::Warrior,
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
