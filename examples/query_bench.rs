//! Synthetic scaling probe, not a full-game benchmark.
//! cargo run --release --example query_bench -- 200
use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::GovernmentKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    MovementPoints,
    action_space::ActionFamily,
    content::stock_ruleset,
    engine::{Command, Currency, Obligation, Simulator},
    environment,
    hex::Board,
    ids::{PlayerId, PlotId},
    model::{City, District, Era, Improvement, PlayerKind, Plot, Production, Terrain, Unit},
    player_view::{ConstructionCategory, ConstructionMethod},
    query,
    research_boosts::{self, Event, Historical},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics,
    visibility::{refresh_visibility, unit_visible},
};
use std::{
    hint::black_box,
    sync::Arc,
    time::{Duration, Instant},
};

fn micros(iterations: u32, mut operation: impl FnMut()) -> f64 {
    for _ in 0..3 {
        operation();
    }
    let started = Instant::now();
    for _ in 0..iterations {
        operation();
    }
    started.elapsed().as_secs_f64() * 1e6 / f64::from(iterations)
}

fn configure_policies(sim: &mut Simulator) -> Result<(), Box<dyn std::error::Error>> {
    let view = sim.player_view()?;
    if view.obligations().contains(&Obligation::PolicyLoadout) {
        let policies = view
            .policy_loadout_options()?
            .and_then(|options| options.first_change())
            .ok_or("no complete stock configuration for query fixture")?;
        sim.execute(view.player(), Command::SetPolicies { policies })?;
    }
    Ok(())
}

fn local_tactics_probe(
    rules: &Arc<Ruleset>,
    iterations: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    use tactics::Command::{CaptureCivilian, FormFormation, LinkEscort};

    let actor = PlayerId(0);
    let rival = PlayerId(1);
    println!(
        "fixture,owned_units,disclosed_units,escorts,formations,captures,ordered_checksum,tactics_us"
    );
    for (fixture, groups) in [("sparse", 2), ("medium", 12), ("dense", 84)] {
        let game = new_game(
            rules,
            GameConfig {
                seed: 42,
                width: 48,
                height: 32,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )?;
        let mut sim = Simulator {
            rules: Arc::clone(rules),
            game,
        };
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert(CivicId::Nationalism);
        configure_policies(&mut sim)?;
        let game = &mut sim.game;
        game.board = Board::new(48, 32, true, Plot::default());
        game.units = Default::default();
        game.systems.geography = Default::default();
        game.systems.entity_knowledge = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.known_cliff_edges.clear();
        }
        game.diplomacy.relation_mut(actor, rival).at_war = true;
        game.players.get_mut(actor).unwrap().met.insert(rival);
        for tile in &mut game.board.plots {
            tile.terrain = Terrain::Grassland;
        }
        // Keep clusters separated. In every second cluster an enemy military
        // unit occupies the Settler's tile, preventing the civilian capture.
        for group in 0..groups {
            let center = PlotId((group / 12 * 4 + 2) * 48 + group % 12 * 4);
            let neighbors = game.board.neighbors(center);
            let capture = neighbors[3];
            let guard = if group % 2 == 0 {
                neighbors[2]
            } else {
                capture
            };
            for (owner, kind, plot) in [
                (actor, UnitKind::Warrior, center),
                (actor, UnitKind::Builder, center),
                (actor, UnitKind::Warrior, neighbors[0]),
                (rival, UnitKind::Settler, capture),
                (rival, UnitKind::Slinger, guard),
            ] {
                let unit = game.units.insert(Unit {
                    owner,
                    kind: kind.into(),
                    plot,
                    hp: 100,
                    movement: MovementPoints::from_whole(2),
                    attacks_remaining: 1,
                    ..Unit::default()
                });
                game.players.get_mut(owner).unwrap().units.push(unit);
            }
        }
        // Capture queries use contacts published from actual unit sight.
        refresh_visibility(rules, game);
        let player = game.players.get_mut(actor).unwrap();
        player.visible = game.board.ids().collect();
        player.discovered = (*player.visible).clone();
        player.known_plots = game
            .board
            .ids()
            .map(|plot| (plot, game.board.get(plot).unwrap().clone()))
            .collect();
        let rng = game.rng.clone();
        let disclosed = game
            .units
            .ids()
            .filter(|&unit| unit_visible(rules, game, actor, unit))
            .count();
        let view = sim.player_view()?;
        let menu = || {
            let orders = view
                .tactical_scopes()
                .into_iter()
                .flat_map(|unit| view.tactical_options(unit))
                .collect::<Vec<_>>();
            let captures = view
                .owned_units()
                .flat_map(|(unit, _)| {
                    view.civilian_capture_options(unit)
                        .into_iter()
                        .map(move |choice| CaptureCivilian {
                            unit,
                            target: choice.target,
                        })
                })
                .collect::<Vec<_>>();
            (orders, captures)
        };
        let (families, capture_orders) = menu();
        let mut escorts = 0;
        let mut formations = 0;
        let captures = capture_orders.len();
        for family in &families {
            if let ActionFamily::Tactics(commands) = &family.choices {
                for command in commands {
                    match command {
                        LinkEscort { .. } => escorts += 1,
                        FormFormation { .. } => formations += 1,
                        _ => {}
                    }
                }
            }
        }
        let groups = groups as usize;
        assert_eq!(
            (escorts, formations, captures),
            (groups, 2 * groups, groups / 2)
        );
        let ordered = serde_json::to_vec(&(families, capture_orders))?;
        let checksum = ordered.iter().fold(0xcbf29ce484222325_u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
        let time = micros(iterations, || {
            black_box(menu());
        });
        assert_eq!(ordered, serde_json::to_vec(&menu())?);
        assert_eq!(sim.game.rng, rng);
        println!(
            "{fixture},{},{disclosed},{escorts},{formations},{captures},{checksum:016x},{time:.3}",
            view.owned_units().count()
        );
    }
    Ok(())
}

fn navigation_probe(
    rules: &Arc<Ruleset>,
    iterations: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    println!("owned_units,disclosed_units,adjacent_orders,move_to_orders,ordered_checksum,menu_us");
    for (owned, foreign) in [(6, 12), (256, 384)] {
        let game = new_game(
            rules,
            GameConfig {
                seed: 42,
                width: 48,
                height: 32,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )?;
        let mut sim = Simulator {
            rules: Arc::clone(rules),
            game,
        };
        configure_policies(&mut sim)?;
        let game = &mut sim.game;
        game.board = Board::new(48, 32, true, Plot::default());
        game.units = Default::default();
        game.systems.geography = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.known_cliff_edges.clear();
        }
        game.diplomacy.relation_mut(actor, rival).at_war = true;
        game.players.get_mut(actor).unwrap().met.insert(rival);
        for (index, tile) in game.board.plots.iter_mut().enumerate() {
            tile.terrain = Terrain::Grassland;
            tile.hills = index % 5 == 0;
        }
        for (index, owner) in std::iter::repeat_n(actor, owned)
            .chain(std::iter::repeat_n(rival, foreign))
            .enumerate()
        {
            let plot = PlotId(((48 + index * 137) % game.board.plots.len()) as u32);
            let id = game.units.insert(Unit {
                owner,
                kind: if index % 3 == 0 {
                    UnitKind::Slinger
                } else {
                    UnitKind::Warrior
                },
                plot,
                hp: 100,
                movement: MovementPoints::ONE,
                movement_start: Some(MovementPoints::from_whole(2)),
                ..Unit::default()
            });
            game.players.get_mut(owner).unwrap().units.push(id);
        }
        let player = game.players.get_mut(actor).unwrap();
        player.visible = game.board.ids().collect();
        player.discovered = (*player.visible).clone();
        player.known_plots = game
            .board
            .ids()
            .map(|plot| (plot, game.board.get(plot).unwrap().clone()))
            .collect();
        let rng = game.rng.clone();
        let disclosed = game
            .units
            .ids()
            .filter(|&unit| unit_visible(rules, game, actor, unit))
            .count();
        assert_eq!(disclosed, owned + foreign);
        let view = sim.player_view()?;
        let menu = || {
            view.owned_units()
                .map(|(unit, _)| {
                    (
                        unit,
                        view.move_unit_destinations(unit),
                        view.move_to_suggestions(unit),
                    )
                })
                .collect::<Vec<_>>()
        };
        let options = menu();
        let adjacent: usize = options
            .iter()
            .map(|(_, destinations, _)| destinations.len())
            .sum();
        let move_to: usize = options
            .iter()
            .map(|(_, _, destinations)| destinations.len())
            .sum();
        assert!(adjacent > 0 && move_to > 0);
        let ordered = serde_json::to_vec(&options)?;
        let checksum = ordered.iter().fold(0xcbf29ce484222325_u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
        let time = micros(iterations, || {
            black_box(menu());
        });
        assert_eq!(ordered, serde_json::to_vec(&menu())?);
        assert_eq!(sim.game.rng, rng);
        println!("{owned},{disclosed},{adjacent},{move_to},{checksum:016x},{time:.3}");
    }
    Ok(())
}

fn trade_probe(rules: &Arc<Ruleset>, iterations: u32) -> Result<(), Box<dyn std::error::Error>> {
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    println!("board,cities,traders,origins,orders,ordered_checksum,trade_orders_us");
    for (coastal, nearby_only, origins) in [
        (false, false, &[][..]),
        (false, true, &[1][..]),
        (false, false, &[1][..]),
        (false, false, &[1, 1, 1][..]),
        (false, false, &[1, 2, 9][..]),
        (true, false, &[2][..]),
    ] {
        let game = new_game(
            rules,
            GameConfig {
                seed: 42,
                width: 64,
                height: 40,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )?;
        let mut sim = Simulator {
            rules: Arc::clone(rules),
            game,
        };
        for (_, player) in sim.game.players.iter_mut() {
            player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
            player.leader = Some(LeaderKind::Trajan);
        }
        let player = sim.game.players.get_mut(actor).unwrap();
        player.civics.insert(CivicId::ForeignTrade);
        player.technologies.insert(TechnologyId::Shipbuilding);
        configure_policies(&mut sim)?;

        let game = &mut sim.game;
        game.board = Board::new(64, 40, false, Plot::default());
        game.units = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.known_cliff_edges.clear();
        }
        let mut cities = Vec::new();
        for (row, y) in [8, 17, 26].into_iter().enumerate() {
            for (col, x) in [16, 22, 28, 40, 46, 52, 58, 63].into_iter().enumerate() {
                if nearby_only && (row != 0 || col > 1) {
                    continue;
                }
                let owner = if col % 3 == 0 { rival } else { actor };
                let plot = PlotId(y * 64 + x);
                let city = game.cities.insert(City {
                    owner,
                    plot,
                    population: 5,
                    ..City::default()
                });
                cities.push(city);
                let tile = game.board.get_mut(plot).unwrap();
                tile.city = Some(city);
                tile.owner = Some(owner);
                game.players.get_mut(owner).unwrap().cities.push(city);
                if coastal && col == 3 {
                    game.systems
                        .trade
                        .trading_posts
                        .entry(city)
                        .or_default()
                        .insert(actor);
                }
            }
        }
        for (i, tile) in game.board.plots.iter_mut().enumerate() {
            if coastal && (29..40).contains(&(i % 64)) {
                tile.terrain = Terrain::Coast;
            } else {
                tile.hills = i % 7 == 0;
            }
        }
        let player = game.players.get_mut(actor).unwrap();
        player.met.insert(rival);
        player.visible = game.board.ids().collect();
        player.discovered = (*player.visible).clone();
        player.known_plots = game
            .board
            .ids()
            .map(|plot| (plot, game.board.get(plot).unwrap().clone()))
            .collect();
        for &origin in origins {
            let city = game.cities.get(cities[origin]).unwrap();
            assert_eq!(city.owner, actor);
            let id = game.units.insert(Unit {
                owner: actor,
                kind: UnitKind::Trader,
                plot: city.plot,
                movement: c6_sim::MovementPoints::from_whole(2),
                ..Unit::default()
            });
            player.units.push(id);
        }
        let view = sim.player_view()?;
        assert_eq!(view.player(), actor);
        assert!(!view.obligations().contains(&Obligation::PolicyLoadout));
        let orders = view.trade_orders();
        let checksum = serde_json::to_vec(&orders)?
            .into_iter()
            .fold(0xcbf29ce484222325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        let time = micros(iterations, || {
            black_box(view.trade_orders());
        });
        let origin_count = origins
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        println!(
            "{},{},{},{origin_count},{},{checksum:016x},{time:.3}",
            if coastal { "coastal" } else { "land" },
            cities.len(),
            origins.len(),
            orders.len()
        );
    }
    Ok(())
}

fn construction_probe(
    rules: Arc<Ruleset>,
    iterations: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    println!("cities,territory_plots,unlocked,candidates,ordered_checksum,construction_us");
    for (count, expanded, unlocked) in [(1, false, false), (4, true, false), (4, true, true)] {
        let game = new_game(
            &rules,
            GameConfig {
                seed: 42,
                width: 48,
                height: 32,
                major_players: 4,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )?;
        let mut sim = Simulator::new(rules.clone(), game)?;
        let actor = sim.game.active_player;
        let settlers: Vec<_> = sim
            .game
            .units
            .iter()
            .filter(|(_, unit)| rules.units[unit.kind].can_found)
            .map(|(id, unit)| (id, unit.owner))
            .take(count)
            .collect();
        for (settler, owner) in settlers {
            if owner != actor {
                sim.game
                    .players
                    .get_mut(owner)
                    .unwrap()
                    .units
                    .retain(|id| *id != settler);
                sim.game.players.get_mut(actor).unwrap().units.push(settler);
                sim.game.units.get_mut(settler).unwrap().owner = actor;
            }
            sim.execute(
                actor,
                Command::FoundCity {
                    settler,
                    name: "Probe".into(),
                },
            )?;
        }
        let game = &mut sim.game;
        let player = game.players.get_mut(actor).unwrap();
        if unlocked {
            player
                .technologies
                .extend(rules.technologies.keys().filter_map(|key| key.technology()));
            player
                .civics
                .extend(rules.civics.keys().filter_map(|key| key.civic()));
        }
        let cities = player.cities.clone();
        assert_eq!(cities.len(), count);
        if expanded {
            // Synthetic three-ring ownership around real city centers. Plots
            // already claimed by another city keep their original assignment.
            for city in &cities {
                let city = game.cities.get_mut(*city).unwrap();
                city.population = 12;
                let nearby: Vec<_> = game
                    .board
                    .ids()
                    .filter(|plot| {
                        game.board
                            .distance(city.plot, *plot)
                            .is_some_and(|distance| distance <= 3)
                            && game
                                .board
                                .get(*plot)
                                .is_some_and(|tile| tile.owner.is_none())
                    })
                    .collect();
                for plot in nearby {
                    city.territory.insert(plot);
                    game.board.get_mut(plot).unwrap().owner = Some(actor);
                }
            }
        }
        let player = game.players.get_mut(actor).unwrap();
        player.visible = game.board.ids().collect();
        player.discovered = (*player.visible).clone();
        player.known_plots = game
            .board
            .ids()
            .map(|id| (id, game.board.get(id).unwrap().clone()))
            .collect();
        let territory = cities
            .iter()
            .map(|city| game.cities.get(*city).unwrap().territory.len())
            .sum::<usize>();
        let view = sim.player_view()?;
        let menu = || {
            use ConstructionCategory::{Buildings, Districts, Projects, Repairs, Units, Wonders};
            use ConstructionMethod::{Append, Purchase, Select};

            let mut candidates = Vec::new();
            for (city, _) in view.owned_cities() {
                for (method_index, method) in [
                    Select,
                    Append,
                    Purchase(Currency::Gold),
                    Purchase(Currency::Faith),
                ]
                .into_iter()
                .enumerate()
                {
                    for category in [Units, Buildings, Projects, Districts, Wonders, Repairs] {
                        candidates.extend(
                            view.construction_candidates(city, category, method)?
                                .into_iter()
                                .map(|(item, choice)| (city, method_index, item, choice)),
                        );
                    }
                }
            }
            Ok::<_, String>(candidates)
        };
        let candidates = menu()?;
        assert!(!candidates.is_empty());
        // Include pricing and availability in the checksum alongside candidate order.
        let ordered = candidates
            .iter()
            .map(|(city, method, item, choice)| {
                (
                    city,
                    method,
                    item,
                    &choice.availability,
                    choice.purchase_cost,
                )
            })
            .collect::<Vec<_>>();
        let checksum = serde_json::to_vec(&ordered)?
            .into_iter()
            .fold(0xcbf29ce484222325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        let time = micros(iterations, || {
            black_box(menu().unwrap());
        });
        assert_eq!(candidates, menu()?);
        println!(
            "{count},{territory},{unlocked},{},{checksum:016x},{time:.3}",
            candidates.len()
        );
    }
    Ok(())
}

fn power_amenities_probe(
    rules: &Ruleset,
    iterations: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    println!("cities,districts,amenity_buildings,ordered_checksum,all_cities_us");
    for (count, amenities) in [(4, true), (24, false), (24, true)] {
        let mut game = new_game(
            rules,
            GameConfig {
                seed: 42,
                width: 48,
                height: 32,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )?;
        game.board = Board::new(48, 32, false, Plot::default());
        let actor = game.active_player;
        let mut cities = Vec::new();
        let mut campuses = Vec::new();
        for i in 0..count {
            let plot = PlotId((7 + 4 * (i / 6)) * 48 + 10 + 4 * (i % 6));
            let city = game.cities.insert(City {
                owner: actor,
                founder: actor,
                plot,
                population: 15,
                territory: [plot].into(),
                ..City::default()
            });
            cities.push(city);
            let tile = game.board.get_mut(plot).unwrap();
            tile.city = Some(city);
            tile.owner = Some(actor);
            game.players.get_mut(actor).unwrap().cities.push(city);
            let sites = game.board.neighbors(plot);
            let buildings = [
                (DistrictKind::Campus, None),
                (DistrictKind::IndustrialZone, Some(BuildingKind::Factory)),
                (
                    DistrictKind::Neighborhood,
                    (amenities && i % 4 == 0).then_some(BuildingKind::ShoppingMall),
                ),
                (
                    DistrictKind::EntertainmentComplex,
                    (amenities && i % 4 == 1).then_some(BuildingKind::Stadium),
                ),
                (
                    DistrictKind::WaterPark,
                    (amenities && i % 4 == 2).then_some(BuildingKind::AquaticCenter),
                ),
            ];
            for (plot, (kind, building)) in sites.into_iter().zip(buildings) {
                let mut d = District {
                    city,
                    kind: kind.into(),
                    plot,
                    buildings: building.into_iter().collect(),
                    ..District::default()
                };
                if kind == DistrictKind::IndustrialZone && i % 3 == 0 {
                    d.buildings.install(BuildingKind::CoalPowerPlant);
                }
                let id = game.districts.insert(d);
                if kind == DistrictKind::Campus && i % 3 == 0 {
                    campuses.push(id);
                }
                let city = game.cities.get_mut(city).unwrap();
                city.districts.push(id);
                city.territory.insert(plot);
                let tile = game.board.get_mut(plot).unwrap();
                tile.district = Some(id);
                tile.owner = Some(actor);
                if kind == DistrictKind::WaterPark {
                    tile.terrain = Terrain::Coast;
                }
            }
        }
        game.players.get_mut(actor).unwrap().resources.insert(
            ResourceKind::Coal,
            i32::try_from((count * if amenities { 4 } else { 2 }).div_ceil(4))?,
        );
        environment::on_player_turn(rules, &mut game, actor);
        // New load after settlement makes the live query revisit some deliveries.
        for campus in campuses {
            game.districts
                .get_mut(campus)
                .unwrap()
                .buildings
                .install(BuildingKind::ResearchLab);
        }
        let query = |city| environment::city_amenities(rules, &game, city);
        let checksum = cities
            .iter()
            .copied()
            .map(query)
            .fold(0xcbf29ce484222325_u64, |hash, value| {
                (hash ^ value as u64).wrapping_mul(0x100000001b3)
            });
        let elapsed = micros(iterations, || {
            for &city in &cities {
                black_box(query(city));
            }
        });
        println!(
            "{count},{},{amenities},{checksum:016x},{elapsed:.3}",
            game.districts.len()
        );
    }
    Ok(())
}

fn research_triggers_probe(
    rules: &Ruleset,
    iterations: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    println!("fixture,cities,districts,units,eligibles,ordered_checksum,research_triggers_us");
    for developed in [false, true] {
        let mut game = new_game(
            rules,
            GameConfig {
                seed: 42,
                width: 48,
                height: 32,
                ..GameConfig::default()
            },
        )?;
        let actor = game.active_player;
        if developed {
            // Synthetic Industrial-era snapshot with owned and foreign assets.
            let rival = game
                .players
                .iter()
                .find(|(id, p)| *id != actor && p.kind == PlayerKind::Major)
                .unwrap()
                .0;
            for i in 0..12 {
                let owner = if i < 6 { actor } else { rival };
                let plot = PlotId((6 + 6 * (i / 6)) * 48 + 5 + 6 * (i % 6));
                let city = game.cities.insert(City {
                    owner,
                    founder: owner,
                    plot,
                    population: 7 + i % 6,
                    territory: [plot].into(),
                    ..City::default()
                });
                game.players.get_mut(owner).unwrap().cities.push(city);
                let tile = game.board.get_mut(plot).unwrap();
                tile.city = Some(city);
                tile.owner = Some(owner);
                for (n, site) in game.board.neighbors(plot).into_iter().enumerate() {
                    game.cities.get_mut(city).unwrap().territory.insert(site);
                    let tile = game.board.get_mut(site).unwrap();
                    tile.owner = Some(owner);
                    if n < 3 {
                        let (kind, building) = [
                            (DistrictKind::Campus, BuildingKind::University),
                            (DistrictKind::CommercialHub, BuildingKind::Bank),
                            (DistrictKind::IndustrialZone, BuildingKind::Workshop),
                        ][n];
                        let district = game.districts.insert(District {
                            city,
                            plot: site,
                            kind: kind.into(),
                            buildings: [building].into(),
                            ..District::default()
                        });
                        game.cities.get_mut(city).unwrap().districts.push(district);
                        tile.district = Some(district);
                    } else {
                        tile.improvement = Some(Improvement {
                            kind: [
                                ImprovementKind::Mine,
                                ImprovementKind::Farm,
                                ImprovementKind::LumberMill,
                            ][n - 3],
                            pillaged: i % 5 == 0,
                        });
                    }
                    let unit = game.units.insert(Unit {
                        owner,
                        plot: site,
                        kind: [
                            UnitKind::Musketman,
                            UnitKind::Crossbowman,
                            UnitKind::Trebuchet,
                        ][n % 3],
                        hp: 100,
                        ..Unit::default()
                    });
                    game.players.get_mut(owner).unwrap().units.push(unit);
                }
            }
            let player = game.players.get_mut(actor).unwrap();
            player.technologies.extend(
                rules
                    .technologies
                    .iter()
                    .filter(|(_, item)| item.era < Era::Renaissance)
                    .filter_map(|(key, _)| key.technology()),
            );
            player.civics.extend(
                rules
                    .civics
                    .iter()
                    .filter(|(_, item)| item.era < Era::Renaissance)
                    .filter_map(|(key, _)| key.civic()),
            );
            player.government = Some(GovernmentKind::MerchantRepublic);
            research_boosts::record(
                &mut game,
                actor,
                Event::WonderCompleted {
                    era: Era::Industrial,
                },
            );
            research_boosts::record(&mut game, actor, Event::Occurred(Historical::OilWellBuilt));
        }

        let rng = game.rng.clone();
        let query = || research_boosts::eligible(rules, &game, actor);
        let boosts = query();
        let ordered: Vec<_> = boosts
            .iter()
            .map(|boost| (boost.civic, &boost.key))
            .collect();
        let checksum = serde_json::to_vec(&ordered)?
            .into_iter()
            .fold(0xcbf29ce484222325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        let time = micros(iterations, || {
            black_box(query());
        });
        assert_eq!(game.rng, rng);
        let fixture = if developed { "developed" } else { "fresh" };
        println!(
            "{fixture},{},{},{},{},{checksum:016x},{time:.3}",
            game.cities.len(),
            game.districts.len(),
            game.units.len(),
            boosts.len()
        );
    }
    Ok(())
}

fn city_yield_settlement_probe(
    rules: Arc<Ruleset>,
    iterations: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    println!("fixture,cities,luxury_types,ordered_checksum,end_turn_us");
    for developed in [false, true] {
        let game = new_game(
            &rules,
            GameConfig {
                seed: 42,
                width: if developed { 48 } else { 24 },
                height: if developed { 32 } else { 16 },
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )?;
        let mut sim = Simulator::new(rules.clone(), game)?;
        let actor = sim.game.active_player;
        let luxuries = [
            ResourceKind::Diamonds,
            ResourceKind::Honey,
            ResourceKind::Silk,
            ResourceKind::Spices,
            ResourceKind::Wine,
        ];
        if developed {
            // Synthetic cities with mixed populations and local Amenity sources.
            let game = &mut sim.game;
            game.board = Board::new(48, 32, false, Plot::default());
            for i in 0..16 {
                let plot = PlotId((5 + 5 * (i / 4)) * 48 + 5 + 5 * (i % 4));
                let city = game.cities.insert(City {
                    owner: actor,
                    founder: actor,
                    plot,
                    population: 7 + i % 6,
                    amenities_bonus: (i % 3) as i32,
                    hp: 200,
                    loyalty: 100,
                    territory: [plot].into(),
                    ..City::default()
                });
                let tile = game.board.get_mut(plot).unwrap();
                tile.terrain = Terrain::Grassland;
                tile.owner = Some(actor);
                tile.city = Some(city);
                game.players.get_mut(actor).unwrap().cities.push(city);
                for (site, (kind, buildings)) in game.board.neighbors(plot).into_iter().zip([
                    (
                        DistrictKind::Campus,
                        &[BuildingKind::Library, BuildingKind::University][..],
                    ),
                    (
                        DistrictKind::EntertainmentComplex,
                        &[BuildingKind::Arena, BuildingKind::Zoo][..],
                    ),
                ]) {
                    let d = game.districts.insert(District {
                        city,
                        plot: site,
                        kind: kind.into(),
                        buildings: buildings.iter().copied().collect(),
                        ..District::default()
                    });
                    let tile = game.board.get_mut(site).unwrap();
                    tile.terrain = Terrain::Grassland;
                    tile.owner = Some(actor);
                    tile.district = Some(d);
                    let city = game.cities.get_mut(city).unwrap();
                    city.districts.push(d);
                    city.territory.insert(site);
                }
            }
            let player = game.players.get_mut(actor).unwrap();
            assert_eq!(player.cities.len(), 16);
            for key in luxuries {
                assert!((1..16).contains(&rules.resources[key].amenity_cities));
                player.resources.insert(key.into(), 1);
            }
            assert!(
                game.players
                    .get(actor)
                    .unwrap()
                    .cities
                    .iter()
                    .any(|&id| query::luxury_amenities(&rules, game, id) > 0)
            );
        } else {
            let founding = sim
                .player_view()?
                .founding_options()
                .next()
                .ok_or("setup actor has no legal founding command")?;
            sim.execute(
                actor,
                Command::FoundCity {
                    settler: founding.settler,
                    name: founding.suggested_name,
                },
            )?;
        }
        let player = sim.game.players.get_mut(actor).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        for city in player.cities.clone() {
            sim.execute(
                actor,
                Command::SetProduction {
                    city,
                    production: Production::Unit(UnitKind::Warrior.into()),
                },
            )?;
        }
        let run = || {
            let mut sample = Simulator {
                rules: rules.clone(),
                game: sim.game.clone(),
            };
            let started = Instant::now();
            let report = sample.execute(actor, Command::EndTurn).unwrap();
            (started.elapsed(), sample.game, report)
        };
        for _ in 0..3 {
            black_box(run());
        }
        let (_, settled, report) = run();
        let checksum = serde_json::to_vec(&(&report, &settled))?
            .into_iter()
            .fold(0xcbf29ce484222325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        let elapsed = (0..iterations)
            .map(|_| black_box(run()).0)
            .sum::<Duration>()
            .as_secs_f64()
            * 1e6
            / f64::from(iterations);
        let fixture = if developed { "developed" } else { "ordinary" };
        let luxury_types = c6_sim::resources::luxury_availability(&rules, &sim.game, actor).len();
        println!(
            "{fixture},{},{luxury_types},{checksum:016x},{elapsed:.3}",
            sim.game.cities.len()
        );
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let iterations = std::env::args()
        .nth(1)
        .map(|v| v.parse::<u32>())
        .transpose()?
        .unwrap_or(200)
        .max(1);
    let hostile = std::env::args().any(|arg| arg == "--hostile");
    let rules = Arc::new(stock_ruleset());
    if std::env::args().any(|arg| arg == "--construction") {
        return construction_probe(rules, iterations);
    }
    if std::env::args().any(|arg| arg == "--navigation") {
        return navigation_probe(&rules, iterations);
    }
    if std::env::args().any(|arg| arg == "--local-tactics") {
        return local_tactics_probe(&rules, iterations);
    }
    if std::env::args().any(|arg| arg == "--trade") {
        return trade_probe(&rules, iterations);
    }
    if std::env::args().any(|arg| arg == "--power-amenities") {
        return power_amenities_probe(&rules, iterations);
    }
    if std::env::args().any(|arg| arg == "--research-triggers") {
        return research_triggers_probe(&rules, iterations);
    }
    if std::env::args().any(|arg| arg == "--city-yield-settlement") {
        return city_yield_settlement_probe(rules, iterations);
    }
    println!(
        "width,height,added_units,total_units,known_tiles,representative_commands,representative_commands_us,known_plots_us,refresh_us,snapshot_us{}",
        if hostile {
            ",attack_targets,attack_options_us"
        } else {
            ""
        }
    );
    for (width, height) in [(24, 16), (48, 32)] {
        for added in [0, 64, 256] {
            let game = new_game(
                &rules,
                GameConfig {
                    seed: 42,
                    width,
                    height,
                    major_players: 2,
                    city_states: 2,
                    barbarians: true,
                    turn_limit: 150,
                    ..GameConfig::default()
                },
            )?;
            let mut sim = Simulator {
                rules: rules.clone(),
                game,
            };
            if hostile {
                configure_policies(&mut sim)?;
            }
            let game = &mut sim.game;
            let players: Vec<_> = game.players.ids().collect();
            if hostile {
                let actor = game.active_player;
                let rival = game
                    .players
                    .iter()
                    .find(|(id, p)| *id != actor && p.kind == PlayerKind::Major)
                    .unwrap()
                    .0;
                game.diplomacy.relation_mut(actor, rival).at_war = true;
                game.players.get_mut(actor).unwrap().met.insert(rival);
                game.players.get_mut(rival).unwrap().met.insert(actor);
            }
            // Deliberately synthetic dense armies: occupancy/terrain are not gameplay fixtures.
            // Every player knows the entire board to expose candidate and snapshot scaling.
            for n in 0..added {
                let owner = players[n % players.len()];
                let plot = c6_sim::ids::PlotId((n * 7 % game.board.plots.len()) as u32);
                let id = game.units.insert(Unit {
                    owner,
                    kind: UnitKind::Warrior,
                    plot,
                    hp: 100,
                    movement: c6_sim::MovementPoints::from_whole(2),
                    attacks_remaining: u32::from(hostile),
                    ..Unit::default()
                });
                game.players.get_mut(owner).unwrap().units.push(id);
            }
            refresh_visibility(&rules, game);
            for (_, player) in game.players.iter_mut() {
                player.visible = game.board.ids().collect();
                player.known_plots = game
                    .board
                    .ids()
                    .map(|id| (id, game.board.get(id).unwrap().clone()))
                    .collect();
                player.discovered = (*player.visible).clone();
            }
            let rng = sim.game.rng.clone();
            let representative_count = sim
                .player_view()?
                .action_space()?
                .representative_commands()
                .len();
            let representatives = micros(iterations, || {
                let actions = sim.player_view().unwrap().action_space().unwrap();
                let commands = actions.representative_commands();
                black_box((actions, commands));
            });
            let view = sim.player_view()?;
            let attack = if hostile {
                let attacks = || {
                    view.owned_units()
                        .flat_map(|(unit, _)| view.attack_options(unit))
                        .collect::<Vec<_>>()
                };
                let targets = attacks()
                    .iter()
                    .filter_map(|f| match &f.choices {
                        ActionFamily::Attack(a) => Some(a.targets.len()),
                        _ => None,
                    })
                    .sum::<usize>();
                let time = micros(iterations, || {
                    black_box(attacks());
                });
                format!(",{targets},{time:.3}")
            } else {
                String::new()
            };
            let known_tiles = view.known_plots().count();
            let known_plots = micros(iterations, || {
                for entry in view.known_plots() {
                    black_box(entry);
                }
            });
            let snapshot = micros(iterations.min(20), || {
                black_box(sim.snapshot_json().unwrap());
            });
            // Refresh changes derived visibility; measure after the immutable all-visible queries.
            let refresh = micros(iterations, || refresh_visibility(&rules, &mut sim.game));
            assert_eq!(rng, sim.game.rng, "queries/visibility must not consume RNG");
            println!(
                "{width},{height},{added},{},{known_tiles},{representative_count},{representatives:.3},{known_plots:.3},{refresh:.3},{snapshot:.3}{attack}",
                sim.game.units.len()
            );
        }
    }
    Ok(())
}
