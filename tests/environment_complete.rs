use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::membership::CivicId;
use c6_sim::research::membership::TechnologyId;
#[path = "support/founding.rs"]
mod founding;
use c6_sim::city_economy::FoodBank;
use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::BuildingKind;
use c6_sim::model::ImprovementKind;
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
            BuildingKind::Factory,
            BuildingKind::CoalPowerPlant,
            BuildingKind::ResearchLab,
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
    building: Option<BuildingKind>,
) -> DistrictId {
    let district = game.districts.insert(District {
        city,
        plot,
        kind,
        buildings: building.into_iter().collect(),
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
fn stored_power_survives_snapshot_with_sparse_district_ids() {
    let mut rules = Ruleset::stock();
    rules
        .buildings
        .get_mut(BuildingKind::Library)
        .unwrap()
        .power_load = Some(5);
    let rules = Arc::new(rules);
    let mut sim = Simulator::new(
        rules.clone(),
        new_game(&rules, GameConfig::default()).unwrap(),
    )
    .unwrap();
    let actor = sim.game.active_player;
    crate::founding::found_first_city(&mut sim, actor);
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
        Some(BuildingKind::Library),
    );
    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .install(BuildingKind::ResearchLab);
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
        [BuildingKind::Library, BuildingKind::ResearchLab].into()
    );
    assert_eq!(
        restored.player_view().unwrap().city_power_breakdown(city),
        Some(load)
    );
}

fn owner_power_fixture(rules: Ruleset) -> (c6_sim::Simulator, PlayerId, CityId) {
    use c6_sim::Simulator;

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
    crate::founding::found_first_city(&mut sim, actor);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.gold.set_cents(10_000);
    let capital = player.cities[0];
    (sim, actor, capital)
}

#[test]
fn industrial_zone_logistics_powers_the_city_while_selected() {
    let (rules, mut game, actor, city, district) = fixture();
    game.cities.get_mut(city).unwrap().production =
        Some(Production::Project(ProjectKind::IndustrialZoneLogistics));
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
fn regional_industry_tracks_coverage_power_and_live_ownership() {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            city_state_pool: Some(vec!["mexico_city".into()]),
            ..Default::default()
        },
    )
    .unwrap();
    game.board = c6_sim::hex::Board::new(24, 8, true, Plot::default());
    let actor = game.active_player;
    let rival = game
        .players
        .iter()
        .find(|(id, player)| *id != actor && player.kind == PlayerKind::Major)
        .unwrap()
        .0;
    let mexico_city = *game.systems.diplomacy.city_states.keys().next().unwrap();
    game.players.get_mut(actor).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::England));
    let mut add_city = |plot| {
        game.cities.insert(City {
            owner: actor,
            plot: PlotId(plot),
            power: CityPower {
                required: 2,
                ..Default::default()
            },
            ..Default::default()
        })
    };
    let recipient = add_city(24);
    let near = add_city(46);
    let far = add_city(33);
    let near_site = add_power_test_district(
        &mut game,
        near,
        PlotId(47),
        DistrictKind::IndustrialZone,
        Some(BuildingKind::Factory),
    );
    let far_site = add_power_test_district(
        &mut game,
        far,
        PlotId(32),
        DistrictKind::IndustrialZone,
        Some(BuildingKind::ElectronicsFactory),
    );
    for (site, plant) in [
        (near_site, BuildingKind::OilPowerPlant),
        (far_site, BuildingKind::NuclearPowerPlant),
    ] {
        game.districts
            .get_mut(site)
            .unwrap()
            .buildings
            .install(plant);
    }
    let regional = |game: &Game| {
        let yields = regional_yields(&rules, game, recipient);
        (yields.production, yields.science)
    };
    assert_eq!(regional(&game), (600, 0));
    for city in [near, far] {
        game.cities.get_mut(city).unwrap().production =
            Some(Production::Project(ProjectKind::IndustrialZoneLogistics));
    }
    assert_eq!(regional(&game), (1_300, 0));

    let player = game.players.get_mut(actor).unwrap();
    player.envoys.insert(mexico_city, 3);
    assert_eq!(regional(&game), (1_600, 300));
    game.players
        .get_mut(actor)
        .unwrap()
        .governors
        .push(Governor {
            city: Some(recipient),
            promotions: [Promotion::VerticalIntegration].into(),
            established_turn: game.turn,
            ..Governor::new(GovernorKind::Magnus)
        });
    assert_eq!(regional(&game), (2_900, 300));

    let district = game.districts.get_mut(near_site).unwrap();
    // Intact buildings still count when the completed district is pillaged.
    district.pillaged = true;
    district.buildings.set_pillaged(BuildingKind::Factory, true);
    assert_eq!(regional(&game), (1_900, 300));
    game.districts.get_mut(near_site).unwrap().construction =
        c6_sim::production::ConstructionStatus::Placed;
    assert_eq!(regional(&game), (1_600, 300));

    game.cities.get_mut(far).unwrap().owner = rival;
    assert_eq!(regional(&game), (0, 0));
    game.cities.get_mut(far).unwrap().owner = actor;
    assert_eq!(regional(&game), (1_600, 300));
    game.players
        .get_mut(actor)
        .unwrap()
        .envoys
        .remove(&mexico_city);
    assert_eq!(regional(&game), (0, 0));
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
        Some(BuildingKind::ResearchLab),
    );
    refresh_city_power(&rules, &mut sim.game, city);
    assert_eq!(effective_power(&rules, &sim.game, city).demand, 3);

    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::ResearchLab, true);
    let tile = sim.game.board.get_mut(sites[1]).unwrap();
    tile.terrain = Terrain::Plains;
    tile.feature = None;
    tile.hills = false;
    tile.resource = None;
    tile.improvement = None;
    let unit = sim.game.units.insert(Unit {
        owner: actor,
        plot: sites[1],
        kind: UnitKind::Builder,
        hp: 100,
        charges: 2,
        movement: MovementPoints::from_whole(2),
        ..Unit::default()
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.units.push(unit);
    player.technologies.insert(TechnologyId::Satellites);
    c6_sim::visibility::refresh_visibility(&rules, &mut sim.game);

    assert_eq!(effective_power(&rules, &sim.game, city).demand, 3);
    sim.execute(
        actor,
        Command::ImproveTile {
            builder: unit,
            plot: sites[1],
            improvement: ImprovementKind::SolarFarm,
        },
    )
    .unwrap();
    let state = sim.game.cities.get(city).unwrap().power;
    assert_eq!((state.required, state.free), (0, 2));
}

#[test]
fn surplus_is_shared_within_one_plant_region_and_fuel_never_negative() {
    let (r, mut g, p, c, d) = fixture();
    g.districts.get_mut(d).unwrap().buildings =
        [BuildingKind::Factory, BuildingKind::NuclearPowerPlant].into();
    let plot = g.board.neighbors(PlotId(0))[0];
    let c2 = g.cities.insert(City {
        owner: p,
        plot,
        population: 3,
        territory: [plot].into(),
        ..Default::default()
    });
    g.players.get_mut(p).unwrap().cities.push(c2);
    add_power_test_district(
        &mut g,
        c2,
        plot,
        DistrictKind::Campus,
        Some(BuildingKind::ResearchLab),
    );
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert(ResourceKind::Uranium, 1);
    let (power, burn) = preview_power(&r, &g, p);
    assert_eq!(power[&c].supplied, 2);
    assert_eq!(power[&c2].supplied, 3);
    assert_eq!(burn[&ResourceKind::Uranium], 1);
    g.players
        .get_mut(p)
        .unwrap()
        .resources
        .insert(ResourceKind::Uranium, -1);
    assert_eq!(preview_power(&r, &g, p).0[&c].supplied, 0);
}
#[test]
fn hydro_and_recommission_have_real_state_effects() {
    let (r, mut g, p, c, d) = fixture();
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install(BuildingKind::HydroelectricDam);
    assert!(preview_power(&r, &g, p).1.is_empty());
    refresh_city_power(&r, &mut g, c);
    assert_eq!(effective_power(&r, &g, c).supplied, 5);
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install(BuildingKind::NuclearPowerPlant);
    g.systems.environment.reactor_age.insert(d, 42);
    assert!(project_allowed(
        &g,
        c,
        ProjectKind::RecommissionNuclearReactor
    ));
    project_completed(&mut g, p, c, ProjectKind::RecommissionNuclearReactor);
    assert_eq!(reactor_age(&g, c), Some(0));
    let rng = g.rng.clone();
    on_player_turn(&r, &mut g, p);
    assert_eq!(reactor_age(&g, c), Some(0));
    assert_eq!(rng, g.rng);
    on_round(&r, &mut g);
    assert_eq!(reactor_age(&g, c), Some(1));
    g.world.co2 = 100_000;
    project_completed(&mut g, p, c, ProjectKind::CarbonRecapture);
    assert_eq!(g.world.co2, 50_000);
    g.districts.get_mut(d).unwrap().kind = DistrictKind::Hansa;
    assert!(project_allowed(&g, c, ProjectKind::ConvertToOilPower));
    project_completed(&mut g, p, c, ProjectKind::ConvertToOilPower);
    assert!(
        g.districts
            .get(d)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::OilPowerPlant)
    );
    assert!(
        !g.districts
            .get(d)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::NuclearPowerPlant)
    );
    assert!(!project_allowed(&g, c, ProjectKind::ConvertToOilPower));
}
#[test]
fn dam_egypt_and_unit_civilization_immunity_block_damage() {
    let (r, mut g, p, c, d) = fixture();
    let plot = g.cities.get(c).unwrap().plot;
    g.board.get_mut(plot).unwrap().feature = Some(Feature::Floodplains);
    g.players.get_mut(p).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Egypt));
    resolve_disaster(&r, &mut g, DisasterKind::Flood, plot, 3);
    assert!(!g.districts.get(d).unwrap().pillaged);
    assert_eq!(g.cities.get(c).unwrap().population, 6);
    g.players.get_mut(p).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Russia));
    let u = g.units.insert(Unit {
        owner: p,
        plot,
        hp: 100,
        ..Default::default()
    });
    resolve_disaster(&r, &mut g, DisasterKind::Blizzard, plot, 3);
    assert_eq!(g.units.get(u).unwrap().hp, 100);
    g.players.get_mut(p).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Japan));
    g.players.get_mut(p).unwrap().leader = Some(LeaderKind::HojoTokimune);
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
        project_completed(&mut game, actor, city, ProjectKind::CarbonRecapture);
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
        .insert(ResourceKind::Coal, 20);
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
    record_unit_resource_burn(&mut game, actor, ResourceKind::Coal, 1);
    record_unit_resource_burn(&mut game, actor, ResourceKind::Oil, 1);
    on_round(&rules, &mut game);
    assert_eq!(cumulative_carbon_footprint(&game, actor), 0);
    assert_eq!(carbon_round_sample(&game).unwrap().changes[&actor], 0);
    let mut game: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();

    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::AdvancedPowerCells);
    game.turn += 1;
    record_unit_resource_burn(&mut game, actor, ResourceKind::Coal, 2);
    record_unit_resource_burn(&mut game, actor, ResourceKind::Oil, 1);
    on_round(&rules, &mut game);
    assert_eq!(cumulative_carbon_footprint(&game, actor), 3);
    assert_eq!(carbon_round_sample(&game).unwrap().changes[&actor], 3);

    record_unit_resource_burn(&mut game, actor, ResourceKind::Oil, 1);
    record_unit_resource_burn(&mut game, actor, ResourceKind::Uranium, 3);
    on_round(&rules, &mut game);
    assert_eq!(cumulative_carbon_footprint(&game, actor), 5);
    assert_eq!(carbon_round_sample(&game).unwrap().changes[&actor], 3);
    game.turn += 1;
    on_round(&rules, &mut game);
    assert_eq!(carbon_round_sample(&game).unwrap().changes[&actor], 2);
    game.turn += 1;
    record_unit_resource_burn(&mut game, actor, ResourceKind::Uranium, 1);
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
    record_resource_burn(&mut game, peers[2], ResourceKind::Coal, 100);
    game.players.get_mut(peers[2]).unwrap().alive = false;
    record_resource_burn(&mut game, actor, ResourceKind::Coal, 9);
    project_completed(&mut game, actor, city, ProjectKind::CarbonRecapture);
    record_resource_burn(&mut game, peers[0], ResourceKind::Oil, 1);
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
            key: UnitKind::Samurai,
        },
    );
    historic_moment(
        &mut g,
        p,
        HistoricMoment::UniqueUnit {
            key: UnitKind::Samurai,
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
            .contains(&TechnologyId::Satellites)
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
    crate::founding::found_first_city(&mut sim, p);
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
        vec![UnitKind::GiantDeathRobot]
    );
    let view = sim.player_view().unwrap();
    let family = view.unit_reward_options().unwrap();
    let ActionFamily::Environment(choices) = family.choices else {
        panic!("expected reward placements");
    };
    let claim = choices.into_iter().next().unwrap();
    assert!(
        matches!(&claim, Command::ClaimUnitReward { kind, .. } if *kind == UnitKind::GiantDeathRobot)
    );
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
        (rival, UnitKind::Spy, concealed),
        (rival, UnitKind::Scout, visible),
        (actor, UnitKind::Warrior, own_military),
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
        .insert(actor, vec![UnitKind::GiantDeathRobot]);
    c6_sim::visibility::refresh_visibility(&rules, &mut sim.game);

    let claim = |kind: UnitKind, plot| {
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
        let command = claim(UnitKind::GiantDeathRobot, plot);
        assert_eq!(view.allows(&command).unwrap(), exported.contains(&command));
        assert_eq!(
            view.allows(&command).unwrap(),
            candidates.choices.contains(&command)
        );
    }
    let hidden_blocker = claim(UnitKind::GiantDeathRobot, concealed);
    assert!(view.allows(&hidden_blocker).unwrap());
    assert!(sim.validate(actor, &hidden_blocker).is_err());
    for plot in [visible, own_military, mountain, border] {
        assert!(
            !view
                .allows(&claim(UnitKind::GiantDeathRobot, plot))
                .unwrap()
        );
    }
    assert!(!view.allows(&claim(UnitKind::Warrior, capital)).unwrap());

    let before = sim.game.rng.clone();
    let session = sim.decision_session();
    let published = session.player_view().unwrap();
    assert!(published.allows(&hidden_blocker).unwrap());
    assert!(
        !published
            .allows(&claim(UnitKind::GiantDeathRobot, visible))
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
        kind: UnitKind::GiantDeathRobot,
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
        unit.owner == actor && unit.plot == plot && unit.kind == UnitKind::GiantDeathRobot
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
        .install(BuildingKind::FloodBarrier);
    reconcile_barriers(&mut g);
    assert!(!g.systems.environment.hazards[&plot].flooded);
}

#[test]
fn flood_barrier_reclamation_respects_live_district_status_and_territory() {
    use c6_sim::production::ConstructionStatus::{Complete, Placed};

    let (_, mut game, _, city, district) = fixture();
    let plot = game.board.neighbors(game.cities.get(city).unwrap().plot)[0];
    let barrier = BuildingKind::FloodBarrier;
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .flooded = true;
    reconcile_barriers(&mut game);

    let site = game.districts.get_mut(district).unwrap();
    site.buildings.install(barrier);
    site.construction = Placed;
    game.cities.get_mut(city).unwrap().territory.insert(plot);
    reconcile_barriers(&mut game);
    assert!(flood_at(&game, plot));

    let site = game.districts.get_mut(district).unwrap();
    site.construction = Complete;
    site.pillaged = true;
    reconcile_barriers(&mut game);
    assert!(flood_at(&game, plot));

    let site = game.districts.get_mut(district).unwrap();
    site.pillaged = false;
    site.buildings.set_pillaged(barrier, true);
    reconcile_barriers(&mut game);
    assert!(flood_at(&game, plot));

    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(barrier, false);
    game.cities.get_mut(city).unwrap().territory.remove(&plot);
    reconcile_barriers(&mut game);
    assert!(flood_at(&game, plot));

    game.cities.get_mut(city).unwrap().territory.insert(plot);
    reconcile_barriers(&mut game);
    assert!(!game.systems.environment.hazards[&plot].flooded);
}

#[test]
fn flood_barrier_reclamation_handles_bulk_edits_and_legacy_hazard_maps() {
    let (_, mut game, _, city, district) = fixture();
    let neighbors = game.board.neighbors(game.cities.get(city).unwrap().plot);
    let [flooded, submerged, unclaimed] = neighbors[..3] else {
        unreachable!();
    };
    game.cities
        .get_mut(city)
        .unwrap()
        .territory
        .extend([flooded, submerged]);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install(BuildingKind::FloodBarrier);
    let hazards = &mut game.systems.environment.hazards;
    hazards.entry(submerged).or_default().submerged = true;
    let edits: &mut std::collections::BTreeMap<_, _> = hazards;
    for plot in [flooded, submerged, unclaimed] {
        edits.entry(plot).or_default().flooded = true;
    }

    let legacy_hazards = serde_json::to_value(&*edits).unwrap();
    let saved = serde_json::to_vec(&game).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(json["systems"]["environment"]["hazards"], legacy_hazards);
    let mut loaded: Game = serde_json::from_slice(&saved).unwrap();
    assert_eq!(serde_json::to_vec(&loaded).unwrap(), saved);
    for variant in [&mut game, &mut loaded] {
        reconcile_barriers(variant);
        let hazards = &variant.systems.environment.hazards;
        assert!(!hazards[&flooded].flooded);
        assert!(hazards[&submerged].flooded);
        assert!(hazards[&submerged].submerged);
        assert!(hazards[&unclaimed].flooded);
    }
    assert_eq!(
        serde_json::to_vec(&game).unwrap(),
        serde_json::to_vec(&loaded).unwrap()
    );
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
            CivilizationKind::Mali,
            Dedication::FreeInquiry,
            CivicId::Guilds,
            PolicyKind::TownCharters,
        ),
        (
            DistrictKind::Suguba,
            CivilizationKind::Mali,
            Dedication::FreeInquiry,
            CivicId::Guilds,
            PolicyKind::TownCharters,
        ),
        (
            DistrictKind::Harbor,
            CivilizationKind::Phoenicia,
            Dedication::FreeInquiry,
            CivicId::NavalTradition,
            PolicyKind::NavalInfrastructure,
        ),
        (
            DistrictKind::Cothon,
            CivilizationKind::Phoenicia,
            Dedication::FreeInquiry,
            CivicId::NavalTradition,
            PolicyKind::NavalInfrastructure,
        ),
        (
            DistrictKind::Campus,
            CivilizationKind::Korea,
            Dedication::HeartbeatOfSteam,
            CivicId::RecordedHistory,
            PolicyKind::NaturalPhilosophy,
        ),
        (
            DistrictKind::Seowon,
            CivilizationKind::Korea,
            Dedication::HeartbeatOfSteam,
            CivicId::RecordedHistory,
            PolicyKind::NaturalPhilosophy,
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
                coast.resource = Some(ResourceKind::Fish);
            }
            _ => game.board.get_mut(nearby[0]).unwrap().terrain = Terrain::Mountain,
        }
        let player = game.players.get_mut(owner).unwrap();
        player.civilization = Some(PlayerCivilization::Major(civilization));
        player.leader = rules.civilizations[civilization].default_leader;
        player.civics.insert(civic);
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

        game.players.get_mut(owner).unwrap().policies.insert(policy);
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
    assert_eq!(dedication_percent(UnitKind::Warrior), 15);
    assert_eq!(dedication_percent(UnitKind::Builder), 0);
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
        (farm, ImprovementKind::Farm),
        (mine, ImprovementKind::Mine),
        (stepwell, ImprovementKind::Stepwell),
        (woods, ImprovementKind::Camp),
    ] {
        game.board.get_mut(id).unwrap().improvement = Some(Improvement {
            kind,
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
        kind: ImprovementKind::Farm,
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
        Some(BuildingKind::Monument),
    );
    let encampment_district = add_power_test_district(
        &mut game,
        city,
        encampment,
        DistrictKind::Encampment,
        Some(BuildingKind::Barracks),
    );
    game.cities.get_mut(city).unwrap().plot = center_plot;
    game.board.get_mut(center_plot).unwrap().city = Some(city);
    for (district, keys) in [
        (
            campus_district,
            [
                BuildingKind::ResearchLab,
                BuildingKind::Library,
                BuildingKind::University,
            ],
        ),
        (
            holy_district,
            [
                BuildingKind::Temple,
                BuildingKind::DarEMehr,
                BuildingKind::Shrine,
            ],
        ),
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
        Some(PlayerCivilization::Major(CivilizationKind::Egypt)),
    );
    resolve_disaster(&rules, &mut game, DisasterKind::Flood, campus, 3);
    let district = game.districts.get(campus_district).unwrap();
    assert!(!district.pillaged);
    assert!(district.buildings.is_unpillaged(BuildingKind::ResearchLab));
    game.players.get_mut(actor).unwrap().civilization = civilization;

    resolve_disaster(&rules, &mut game, DisasterKind::Flood, campus, 3);
    let district = game.districts.get(campus_district).unwrap();
    assert!(district.pillaged);
    assert!(district.buildings.is_pillaged(BuildingKind::ResearchLab));
    assert!(district.buildings.is_unpillaged(BuildingKind::University));
    assert!(district.buildings.is_unpillaged(BuildingKind::Library));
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
            .is_unpillaged(BuildingKind::Monument)
    );
    assert!(
        game.districts
            .get(encampment_district)
            .unwrap()
            .buildings
            .is_unpillaged(BuildingKind::Barracks)
    );

    let mut loaded: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
    resolve_disaster(&rules, &mut loaded, DisasterKind::Flood, campus, 1);
    let buildings = &loaded.districts.get(campus_district).unwrap().buildings;
    assert!(buildings.is_pillaged(BuildingKind::ResearchLab));
    assert!(buildings.is_pillaged(BuildingKind::University));
    assert!(buildings.is_unpillaged(BuildingKind::Library));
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
        .extend([TechnologyId::Buttress, TechnologyId::Electricity]);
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

    let hydro = Production::Building(BuildingKind::HydroelectricDam);
    production::select(&rules, &mut game, city, hydro.clone()).unwrap();
    complete_selection(&rules, &mut game, city, &hydro);
    assert!(
        game.districts
            .get(second_id)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::HydroelectricDam)
    );
    assert!(
        !game
            .districts
            .get(id)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::HydroelectricDam)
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
    let key = BuildingKind::HydroelectricDam;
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
        player.technologies.insert(TechnologyId::Buttress);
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
        let waiting_production = Production::Unit(UnitKind::Scout.into());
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
                    city: Some(city),
                    promotions: [
                        Promotion::Harbormaster,
                        Promotion::TaxCollector,
                        Promotion::Contractor,
                    ]
                    .into(),
                    established_turn: sim.game.turn,
                    ..Governor::new(GovernorKind::Reyna)
                });
                sim.game.cities.get_mut(city).unwrap().governor = Some(GovernorKind::Reyna);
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
                    kind: UnitKind::MilitaryEngineer,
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
