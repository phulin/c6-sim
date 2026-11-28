//! Synthetic regional Power probe for the space race.
//! Timings cover one expedition speed query and one pass of Power breakdown
//! queries over the owned cities, using an existing `PlayerView`.
//! Run with `cargo run --release --example late_power_bench -- 10000`.
use c6_sim::model::ResourceKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::GovernmentKind;
use c6_sim::model::PlayerCivilization;

use c6_sim::{
    Simulator,
    environment::{self, PowerBreakdown, PowerPlant},
    hex::Board,
    ids::{CityId, PlayerId, PlotId},
    model::{City, District, Era, Game, Player, Plot, World},
    rng::RngStreams,
    rules::Ruleset,
    space_race::{Expedition, SpaceProject, SpaceRacePhase},
};
use std::{hint::black_box, sync::Arc, time::Instant};

const ACTOR: PlayerId = PlayerId(0);
const WIDTH: u32 = 16;
const HEIGHT: u32 = 27;
const DEMANDS: [u32; 3] = [10, 15, 20];
const FULL: [u32; 12] = [10, 15, 20, 10, 15, 20, 10, 15, 20, 10, 15, 20];
// Within each region, the middle city hosts the plant and receives Power first.
const PARTIAL: [u32; 12] = [10, 15, 20, 0, 4, 0, 1, 15, 0, 1, 15, 0];

fn fixture(rules: &Ruleset) -> Game {
    // Setup is outside the timed probes, including authoritative research facts.
    let mut rng = RngStreams::new(42);
    let research_layout = c6_sim::research::layout::generate(rules, &mut rng.gameplay)
        .expect("valid research layout configuration");
    let mut game = Game {
        research_layout,
        map_size: Default::default(),
        max_religions: None,
        flow: Default::default(),
        schema_version: c6_sim::engine::SNAPSHOT_VERSION,
        seed: 42,
        map_seed: None,
        teams_share_visibility: true,
        turn: 225,
        active_player: ACTOR,
        phase: Default::default(),
        players: Default::default(),
        cities: Default::default(),
        districts: Default::default(),
        units: Default::default(),
        board: Board::new(WIDTH, HEIGHT, false, Plot::default()),
        diplomacy: Default::default(),
        trade_routes: Default::default(),
        world: World {
            era: Era::Future,
            turn_limit: 500,
            ..World::default()
        },
        rng,
        systems: Default::default(),
        bookkeeping: Default::default(),
    };
    assert_eq!(
        game.players.insert(Player {
            name: "Power fixture".into(),
            civilization: Some(PlayerCivilization::Major(CivilizationKind::Rome)),
            leader: rules.civilizations[CivilizationKind::Rome].default_leader,
            government: Some(GovernmentKind::Chiefdom),
            alive: true,
            era: Era::Future,
            space_race: SpaceRacePhase::Expedition(Expedition {
                light_years: 10,
                lagrange_stations: 2,
            }),
            ..Player::default()
        }),
        ACTOR
    );
    game.systems
        .congress
        .bonuses
        .entry(ACTOR)
        .or_default()
        .expedition_speed = 3;

    // Centers are four hexes apart in a row, with seven rows between regions.
    // The middle city's plant reaches all three cities and no other region.
    for (row, plant) in [
        (2, BuildingKind::CoalPowerPlant),
        (9, BuildingKind::CoalPowerPlant),
        (16, BuildingKind::OilPowerPlant),
        (23, BuildingKind::NuclearPowerPlant),
    ] {
        for (column, stations) in [(2, 1), (6, 2), (10, 3)] {
            let plot = PlotId(row * WIDTH + column);
            let capital = game.cities.is_empty();
            let city = game.cities.insert(City {
                owner: ACTOR,
                founder: ACTOR,
                name: format!("City {row}-{column}"),
                plot,
                population: 12,
                hp: 200,
                loyalty: 100,
                founded_turn: 1,
                completed_projects: [(SpaceProject::TerrestrialLaser.kind(), stations)].into(),
                ..City::default()
            });
            let owner = game.players.get_mut(ACTOR).unwrap();
            owner.cities.push(city);
            if capital {
                owner.capital = Some(city);
                owner.capital_identity = Some(c6_sim::capital::CapitalIdentity {
                    first_founded_plot: plot,
                    domination_city: city,
                });
            }
            let neighbors = game.board.neighbors(plot);
            let mut industry = vec![BuildingKind::Factory];
            if column == 6 {
                industry.push(plant);
            }
            for (site, kind, buildings) in [
                (plot, DistrictKind::CityCenter, vec![]),
                (neighbors[0], DistrictKind::IndustrialZone, industry),
                (
                    neighbors[1],
                    DistrictKind::Campus,
                    vec![BuildingKind::University, BuildingKind::ResearchLab],
                ),
                (neighbors[2], DistrictKind::Spaceport, vec![]),
            ] {
                add_district(&mut game, city, site, kind, buildings);
            }
            game.board.get_mut(plot).unwrap().city = Some(city);
        }
    }
    game
}

fn add_district(
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
    buildings: Vec<BuildingKind>,
) {
    let tile = game.board.get_mut(plot).unwrap();
    assert!(tile.owner.is_none());
    let district = game.districts.insert(District {
        city,
        kind: kind,
        plot,
        buildings: buildings.into_iter().collect(),
        ..District::default()
    });
    tile.owner = Some(ACTOR);
    tile.district = Some(district);
    let c = game.cities.get_mut(city).unwrap();
    c.territory.insert(plot);
    c.districts.push(district);
}

fn micros(iterations: u32, mut operation: impl FnMut()) -> f64 {
    for _ in 0..50 {
        operation();
    }
    let start = Instant::now();
    for _ in 0..iterations {
        operation();
    }
    start.elapsed().as_secs_f64() * 1e6 / f64::from(iterations)
}

fn verify_breakdown(load: &PowerBreakdown, demand: u32, supplied: u32) {
    assert_eq!((load.demand, load.supplied), (demand, supplied));
    assert_eq!(
        (load.fuel_power, load.renewable, load.project_power),
        (supplied, 0, 0)
    );
    let buildings = [BuildingKind::Factory, BuildingKind::ResearchLab].into();
    if supplied == demand {
        assert_eq!(load.powered_buildings, buildings);
        assert!(load.unpowered_buildings.is_empty());
    } else {
        assert_eq!(load.unpowered_buildings, buildings);
        assert!(load.powered_buildings.is_empty());
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let iterations = std::env::args()
        .nth(1)
        .map(|arg| arg.parse::<u32>())
        .transpose()?
        .unwrap_or(10_000);
    if iterations == 0 {
        return Err("iterations must be positive".into());
    }
    let rules = Arc::new(Ruleset::stock());
    let base = fixture(&rules);
    println!(
        "case,iterations,cities,districts,plants,coal_burn,oil_burn,uranium_burn,demand,supplied,powered,speed,player_view_expedition_speed_us,player_view_breakdowns_for_all_owned_cities_us"
    );
    for (case, fuel, expected, speed) in [
        ("full", [24, 12, 3], FULL, 30),
        ("partial", [13, 4, 1], PARTIAL, 16),
    ] {
        let mut game = base.clone();
        let stocks = &mut game.players.get_mut(ACTOR).unwrap().resources;
        stocks.extend(
            [ResourceKind::Coal, ResourceKind::Oil, ResourceKind::Uranium]
                .into_iter()
                .zip(fuel),
        );
        environment::on_player_turn(&rules, &mut game, ACTOR);
        let stocks = &game.players.get(ACTOR).unwrap().resources;
        assert!(stocks.values().all(|&stock| stock == 0));
        let sim = Simulator {
            rules: Arc::clone(&rules),
            game,
        };
        let view = sim.player_view().unwrap();
        assert_eq!(view.player(), ACTOR);
        let dispatch = view.last_power_dispatch().unwrap();
        let plants = dispatch.generation.len();
        assert_eq!(plants, 4);
        let mut fuel_spent = [0; 3];
        for generation in &dispatch.generation {
            let index = match generation.source.plant {
                PowerPlant::Coal => 0,
                PowerPlant::Oil => 1,
                PowerPlant::Nuclear => 2,
            };
            fuel_spent[index] += generation.fuel_spent;
        }
        assert_eq!(
            fuel_spent,
            fuel.map(|amount| u32::try_from(amount).unwrap())
        );
        assert_eq!(view.owned_cities().count(), expected.len());
        assert_eq!(view.expedition_speed(), Some(speed));
        let mut powered = 0;
        let mut total_demand = 0;
        for (index, ((city, _), supplied)) in view.owned_cities().zip(expected).enumerate() {
            let demand = DEMANDS[index % DEMANDS.len()];
            let load = view.city_power_breakdown(city).unwrap();
            verify_breakdown(&load, demand, supplied);
            total_demand += load.demand;
            powered += u32::from(supplied == demand);
        }

        let before = serde_json::to_vec(&sim.game)?;
        let rng = sim.game.rng.clone();
        let speed_us = micros(iterations, || {
            black_box(black_box(&view).expedition_speed());
        });
        let city_power_us = micros(iterations, || {
            let view = black_box(&view);
            for (city, _) in view.owned_cities() {
                black_box(view.city_power_breakdown(city).unwrap());
            }
        });
        assert_eq!(rng, sim.game.rng, "query changed RNG");
        assert_eq!(before, serde_json::to_vec(&sim.game)?, "query changed game");
        println!(
            "{case},{iterations},{},{},{plants},{},{},{},{},{},{powered},{speed},{speed_us:.3},{city_power_us:.3}",
            expected.len(),
            sim.game.districts.len(),
            fuel_spent[0],
            fuel_spent[1],
            fuel_spent[2],
            total_demand,
            expected.iter().sum::<u32>(),
        );
    }
    Ok(())
}
