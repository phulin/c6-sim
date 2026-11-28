//! Canal construction, placement, and naval movement.
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    MovementPoints, Simulator, canals,
    engine::{self, Command},
    hex::{Board, Hex},
    ids::*,
    model::*,
    production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, PlayerId, CityId) {
    let rules = Ruleset::stock();
    let mut sim = Simulator::new(
        Arc::new(rules.clone()),
        new_game(
            &rules,
            GameConfig {
                width: 20,
                height: 14,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap();
    let actor = sim.game.active_player;
    let founding = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler: founding.settler,
            name: founding.suggested_name,
        },
    )
    .unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    // A controlled owned arena preserves entity identities but replaces geography.
    let center = PlotId(6 * 20 + 8);
    let old = sim.game.cities.get(city).unwrap().plot;
    sim.game.board.get_mut(old).unwrap().city = None;
    let relocated = sim.game.cities.get_mut(city).unwrap();
    relocated.plot = center;
    relocated.naval_access = None;
    sim.game.board.clear_rivers();
    sim.game.systems.geography.river_names.clear();
    sim.game.board.cliff_edges.clear();
    sim.game.board.cliff_edges.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut sim.game.board.plots {
        *p = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    sim.game.board.get_mut(center).unwrap().city = Some(city);
    let center_district = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .districts
        .iter()
        .copied()
        .find(|id| sim.game.districts.get(*id).unwrap().kind == DistrictKind::CityCenter)
        .unwrap();
    sim.game.districts.get_mut(center_district).unwrap().plot = center;
    sim.game.board.get_mut(center).unwrap().district = Some(center_district);
    sim.game.cities.get_mut(city).unwrap().territory.clear();
    for i in 0..sim.game.board.plots.len() {
        let p = PlotId(i as u32);
        if sim.game.board.distance(center, p).is_some_and(|d| d <= 3) {
            sim.game.cities.get_mut(city).unwrap().territory.insert(p);
            sim.game.board.get_mut(p).unwrap().owner = Some(actor);
        }
    }
    let player = sim.game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend(rules.technologies.keys().cloned());
    player.civics.extend(rules.civics.keys().cloned());
    player.research = Default::default();
    player.civic_research = Default::default();
    c6_sim::city_economy::assign_citizens(&rules, &mut sim.game, city);
    configuration_fixture::repair(&mut sim, actor);
    let rules = (*sim.rules).clone();
    visibility::refresh_visibility(&rules, &mut sim.game);
    (rules, sim.game, actor, city)
}
fn at(game: &Game, plot: PlotId, direction: usize) -> PlotId {
    game.board
        .id_at(game.board.hex(plot).unwrap().neighbor(direction))
        .unwrap()
}
fn water(game: &mut Game, plot: PlotId) {
    game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
}
fn finish(rules: &Ruleset, game: &mut Game, city: CityId) {
    let item = game.cities.get(city).unwrap().production.clone().unwrap();
    let cost = query::production_cost_in_city(rules, game, city, &item).unwrap();
    production::add(rules, game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        rules,
        game,
        city,
        &mut vec![]
    ));
}
fn ordinary(game: &Game, plot: PlotId) -> Production {
    let ports = canals::ordinary_ports(game.board.geometry(), plot, None, |id| {
        game.board.get(id).cloned()
    })
    .unwrap();
    Production::District {
        kind: DistrictKind::Canal,
        plot,
        layout: DistrictLayout::NavalPassage { ports },
    }
}

fn galley(game: &mut Game, actor: PlayerId, plot: PlotId) -> UnitId {
    let ship = game.units.insert(Unit {
        owner: actor,
        kind: "galley".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(8),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(ship);
    ship
}

#[test]
fn stock_galley_reaches_a_coastal_city_center_off_the_canal_ports() {
    let (rules, mut game, actor, city) = fixture();
    let center = game.cities.get(city).unwrap().plot;
    let plot = at(&game, center, 5);
    let mut ports = [at(&game, plot, 0), at(&game, plot, 3)];
    ports.sort();
    for port in ports {
        water(&mut game, port);
    }
    let district = game.districts.insert(District {
        city,
        kind: DistrictKind::Canal,
        plot,
        layout: DistrictLayout::NavalPassage { ports },
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    game.board.get_mut(plot).unwrap().district = Some(district);
    let ship = galley(&mut game, actor, plot);
    visibility::refresh_visibility(&rules, &mut game);

    assert!(!ports.contains(&center));
    assert!(canals::naval_access(&rules, &game, center));
    assert!(query::can_enter(&rules, &game, ship, center));
    let mut authored = rules.clone();
    authored.id = "authored-canal-test".into();
    assert!(!query::can_enter(&authored, &game, ship, center));

    for order in [
        Command::MoveUnit {
            unit: ship,
            to: center,
        },
        Command::MoveTo {
            unit: ship,
            destination: center,
        },
    ] {
        let mut sim = Simulator::new(Arc::new(rules.clone()), game.clone()).unwrap();
        let view = sim.player_view().unwrap();
        assert!(view.is_visible(center));
        assert!(view.allows(&order).unwrap());
        sim.execute(actor, order).unwrap();
        let unit = sim.game.units.get(ship).unwrap();
        assert_eq!(unit.plot, center);
        assert_eq!(unit.movement, MovementPoints::from_whole(7));
    }
}

#[test]
fn stock_city_center_keeps_canal_access_until_rebuilt_and_reloads_completed_canals() {
    let (rules, mut game, actor, producer) = fixture();
    let home = game.cities.get(producer).unwrap().plot;
    let coast = at(&game, home, 0);
    let plot = at(&game, coast, 0);
    let center = at(&game, plot, 0);
    water(&mut game, coast);
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        name: "Inland City".into(),
        plot: center,
        population: 1,
        hp: 200,
        loyalty: 100,
        territory: [center].into(),
        ..Default::default()
    });
    let home_city = game.cities.get_mut(producer).unwrap();
    home_city.territory.remove(&center);
    let center_district = game.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot: center,
        ..Default::default()
    });
    game.cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(center_district);
    let tile = game.board.get_mut(center).unwrap();
    tile.city = Some(city);
    tile.district = Some(center_district);
    game.players.get_mut(actor).unwrap().cities.push(city);
    c6_sim::city_economy::assign_citizens(&rules, &mut game, producer);
    c6_sim::city_economy::assign_citizens(&rules, &mut game, city);

    assert!(!canals::naval_access(&rules, &game, center));
    let canal = ordinary(&game, plot);
    production::select(&rules, &mut game, producer, canal).unwrap();
    assert!(!canals::naval_access(&rules, &game, center));
    finish(&rules, &mut game, producer);
    assert!(canals::naval_access(&rules, &game, center));

    let district = game.board.get(plot).unwrap().district.unwrap();
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert!(!canals::naval_access(&rules, &game, plot));
    assert!(canals::naval_access(&rules, &game, center));

    let recipient = game
        .players
        .iter()
        .find(|(id, player)| *id != actor && player.kind == PlayerKind::Major)
        .unwrap()
        .0;
    engine::transfer_city(&rules, &mut game, city, recipient).unwrap();
    engine::transfer_city(&rules, &mut game, city, actor).unwrap();
    assert!(!canals::naval_access(&rules, &game, center));

    let ship = galley(&mut game, actor, plot);
    visibility::refresh_visibility(&rules, &mut game);
    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let order = Command::MoveUnit {
        unit: ship,
        to: center,
    };
    assert!(!sim.player_view().unwrap().allows(&order).unwrap());
    assert!(!query::can_enter(&sim.rules, &sim.game, ship, center));
    let snapshot = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(resumed.game.districts.get(district).unwrap().pillaged);
    assert!(canals::naval_access(&resumed.rules, &resumed.game, plot));
    assert!(canals::naval_access(&resumed.rules, &resumed.game, center));
    assert!(resumed.player_view().unwrap().allows(&order).unwrap());
    resumed.execute(actor, order).unwrap();
    assert_eq!(resumed.game.units.get(ship).unwrap().plot, center);

    let repair = Production::Repair(c6_sim::tactics::RepairTarget::District(district));
    production::select(&resumed.rules, &mut resumed.game, producer, repair.clone()).unwrap();
    finish(&resumed.rules, &mut resumed.game, producer);
    assert!(
        !resumed
            .game
            .districts
            .get(district)
            .unwrap()
            .naval_access_while_pillaged
    );

    let mut game = sim.game;
    production::select(&sim.rules, &mut game, producer, repair).unwrap();
    finish(&sim.rules, &mut game, producer);
    assert!(canals::naval_access(&sim.rules, &game, plot));
    assert!(!canals::naval_access(&sim.rules, &game, center));
}

#[test]
fn ordinary_build_snapshot_naval_path_pillage_repair_and_capture() {
    let (rules, mut game, actor, city) = fixture();
    let plot = at(&game, at(&game, game.cities.get(city).unwrap().plot, 0), 0);
    let a = at(&game, plot, 1);
    let b = at(&game, plot, 4);
    water(&mut game, a);
    water(&mut game, b);
    let order = ordinary(&game, plot);
    production::select(&rules, &mut game, city, order).unwrap();
    let id = game.board.get(plot).unwrap().district.unwrap();
    assert!(!canals::naval_passage(&rules, &game, plot));
    production::validate_state(&rules, &game).unwrap();
    finish(&rules, &mut game, city);
    let ship = galley(&mut game, actor, a);
    assert!(query::can_enter(&rules, &game, ship, plot));
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let entry = Command::MoveUnit {
        unit: ship,
        to: plot,
    };
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(plot));
    assert!(view.allows(&entry).unwrap());
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(query::can_enter(&rules, &restored.game, ship, plot));
    sim.execute(actor, entry).unwrap();
    sim.execute(actor, Command::MoveUnit { unit: ship, to: b })
        .unwrap();
    sim.game.districts.get_mut(id).unwrap().pillaged = true;
    assert!(!query::can_enter(&rules, &sim.game, ship, plot));
    production::select(
        &rules,
        &mut sim.game,
        city,
        Production::Repair(c6_sim::tactics::RepairTarget::District(id)),
    )
    .unwrap();
    finish(&rules, &mut sim.game, city);
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: ship,
            to: plot,
        },
    )
    .unwrap();
    sim.game.districts.get_mut(id).unwrap().pillaged = true;
    assert!(query::can_enter(&rules, &sim.game, ship, b));
    sim.execute(actor, Command::MoveUnit { unit: ship, to: b })
        .unwrap();
    production::select(
        &rules,
        &mut sim.game,
        city,
        Production::Repair(c6_sim::tactics::RepairTarget::District(id)),
    )
    .unwrap();
    finish(&rules, &mut sim.game, city);
    let recipient = sim
        .game
        .players
        .iter()
        .find(|(p, _)| *p != actor)
        .unwrap()
        .0;
    engine::transfer_city(&sim.rules, &mut sim.game, city, recipient).unwrap();
    assert!(canals::naval_passage(&rules, &sim.game, plot));
}
#[test]
fn rejects_hills_junctions_adjacent_openings_and_chains() {
    let (rules, mut game, _, city) = fixture();
    let plot = at(&game, at(&game, game.cities.get(city).unwrap().plot, 0), 0);
    let a = at(&game, plot, 1);
    let b = at(&game, plot, 4);
    water(&mut game, a);
    water(&mut game, b);
    let order = ordinary(&game, plot);
    game.board.get_mut(plot).unwrap().hills = true;
    assert!(production::select(&rules, &mut game, city, order.clone()).is_err());
    game.board.get_mut(plot).unwrap().hills = false;
    let third = at(&game, plot, 2);
    for neighbor in game.board.neighbors(plot) {
        water(&mut game, neighbor);
    }
    assert!(production::select(&rules, &mut game, city, order).is_err());
    for neighbor in game.board.neighbors(plot) {
        game.board.get_mut(neighbor).unwrap().terrain = Terrain::Grassland;
    }
    water(&mut game, b);
    let _ = third;
    let adjacent_canal = game.districts.insert(District {
        city,
        kind: DistrictKind::Canal,
        plot: a,
        ..Default::default()
    });
    game.board.get_mut(a).unwrap().district = Some(adjacent_canal);
    assert_eq!(
        canals::ordinary_topology(game.board.geometry(), plot, None, |id| game
            .board
            .get(id)
            .cloned()),
        Some(false)
    );
    let mut board = Board::new(7, 7, false, Plot::default());
    let p = board.id_at(Hex { q: 2, r: 3 }).unwrap();
    let h = board.hex(p).unwrap();
    for direction in [0, 1] {
        let id = board.id_at(h.neighbor(direction)).unwrap();
        board.get_mut(id).unwrap().terrain = Terrain::Coast;
    }
    assert_eq!(
        canals::ordinary_topology(board.geometry(), p, None, |id| board.get(id).cloned()),
        Some(false)
    );
}
#[test]
fn panama_reserves_completes_real_side_canals_and_rejects_forged_axis() {
    let (rules, mut game, _, city) = fixture();
    let center = game.cities.get(city).unwrap().plot;
    let plot = at(&game, center, 0);
    let side = at(&game, plot, 0);
    let outer = at(&game, side, 0);
    water(&mut game, outer);
    // West side is the City Center, east side is a promised Canal.
    let plans = query::construction::canal_wonder_plans(&rules, &game, city, plot);
    let plan = plans.into_iter().find(|p| p.axis == 0).unwrap();
    assert_eq!(plan.districts.len(), 1);
    let mut forged = plan.clone();
    forged.axis = 3;
    let bad = Production::Wonder {
        kind: "panama_canal".into(),
        plot,
        layout: WonderLayout::Canal(forged),
    };
    assert!(production::select(&rules, &mut game, city, bad).is_err());
    let item = Production::Wonder {
        kind: "panama_canal".into(),
        plot,
        layout: WonderLayout::Canal(plan.clone()),
    };
    production::select(&rules, &mut game, city, item.clone()).unwrap();
    let side_id = game.board.get(side).unwrap().district.unwrap();
    assert!(!production::district_completed(
        game.districts.get(side_id).unwrap()
    ));
    production::validate_state(&rules, &game).unwrap();
    let side_order = Production::District {
        kind: DistrictKind::Canal,
        plot: side,
        layout: DistrictLayout::NavalPassage {
            ports: plan.districts[0].ports,
        },
    };
    assert!(production::select(&rules, &mut game, city, side_order).is_err());
    production::select(&rules, &mut game, city, Production::Unit("builder".into())).unwrap();
    production::select(&rules, &mut game, city, item).unwrap();
    finish(&rules, &mut game, city);
    assert!(canals::naval_passage(&rules, &game, side));
    assert!(canals::naval_passage(&rules, &game, plot));
    assert_eq!(game.flow.pending_events.iter().filter(|event|matches!(event,c6_sim::engine::GameEvent::ProductionCompleted{item:Production::District{kind,..},source:c6_sim::engine::ProductionSource::Grant,..} if *kind==DistrictKind::Canal)).count(),1);
    assert!(!engine::complete_city_production(
        &rules,
        &mut game,
        city,
        &mut vec![]
    ));
}

#[test]
fn panama_race_clears_only_incomplete_adjacent_canals_of_the_losing_city() {
    let (rules, mut game, winner, winning_city) = fixture();
    let center = game.cities.get(winning_city).unwrap().plot;
    let winning_plot = at(&game, center, 0);
    let winning_side = at(&game, winning_plot, 0);
    let outer = at(&game, winning_side, 0);
    water(&mut game, outer);
    let plan = query::construction::canal_wonder_plans(&rules, &game, winning_city, winning_plot)
        .into_iter()
        .find(|plan| plan.axis == 0)
        .unwrap();
    production::select(
        &rules,
        &mut game,
        winning_city,
        Production::Wonder {
            kind: "panama_canal".into(),
            plot: winning_plot,
            layout: WonderLayout::Canal(plan.clone()),
        },
    )
    .unwrap();

    let loser = game.players.ids().find(|&actor| actor != winner).unwrap();
    let losing_plot = PlotId(7 * 20 + 16);
    let losing_city = game.cities.insert(City {
        owner: loser,
        founder: loser,
        plot: at(&game, losing_plot, 3),
        territory: [losing_plot].into(),
        ..Default::default()
    });
    let other_city = game.cities.insert(City {
        owner: loser,
        founder: loser,
        plot: at(&game, losing_plot, 4),
        ..Default::default()
    });
    game.players
        .get_mut(loser)
        .unwrap()
        .cities
        .extend([losing_city, other_city]);
    game.board.get_mut(losing_plot).unwrap().owner = Some(loser);
    // Deliberately retain a plan naming no nearby districts. The adjacent plots control cleanup.
    let layout = WonderLayout::Canal(plan);
    let lost = Production::Wonder {
        kind: "panama_canal".into(),
        plot: losing_plot,
        layout: layout.clone(),
    };
    game.world.wonder_sites.insert(
        losing_plot,
        WonderSite {
            kind: "panama_canal".into(),
            city: losing_city,
            layout,
            status: production::ConstructionStatus::Placed,
            admitted_feature: None,
        },
    );
    let losing_state = game.cities.get_mut(losing_city).unwrap();
    losing_state.production_bank.queue.push(lost.clone());
    losing_state
        .production_bank
        .investments
        .push(production::ProductionInvestment {
            item: lost,
            invested: 199.into(),
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
            started_turn: game.turn,
        });

    let mut district = |city, direction, construction| {
        let plot = at(&game, losing_plot, direction);
        let ports = [at(&game, plot, 0), at(&game, plot, 3)];
        let id = game.districts.insert(District {
            city,
            plot,
            kind: DistrictKind::Canal,
            construction,
            layout: DistrictLayout::NavalPassage { ports },
            ..Default::default()
        });
        let state = game.cities.get_mut(city).unwrap();
        state.territory.insert(plot);
        state.districts.push(id);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(loser);
        tile.district = Some(id);
        (plot, id)
    };
    use production::ConstructionStatus::{Complete, Placed};
    let (removed_plot, removed_id) = district(losing_city, 0, Placed);
    let (complete_plot, complete_id) = district(losing_city, 1, Complete);
    let (other_plot, other_id) = district(other_city, 2, Placed);

    finish(&rules, &mut game, winning_city);
    assert!(!game.world.wonder_sites.contains_key(&losing_plot));
    assert!(!game.districts.contains(removed_id));
    assert_eq!(game.board.get(removed_plot).unwrap().district, None);
    assert_eq!(
        game.board.get(complete_plot).unwrap().district,
        Some(complete_id)
    );
    assert_eq!(game.board.get(other_plot).unwrap().district, Some(other_id));
    assert!(canals::naval_passage(&rules, &game, winning_side));
    let bank = &game.cities.get(losing_city).unwrap().production_bank;
    assert!(bank.queue.is_empty() && bank.investments.is_empty());
    assert_eq!(bank.pending_wonder_salvage, 50);
}

#[test]
fn two_side_panama_feature_resource_gates_and_explicit_choice() {
    let (rules, mut game, actor, city) = fixture();
    // Build north of the center, with two land side lots and outer coasts.
    let center = game.cities.get(city).unwrap().plot;
    let plot = at(&game, at(&game, center, 2), 2);
    let a = at(&game, plot, 0);
    let b = at(&game, plot, 3);
    let outer_a = at(&game, a, 0);
    let outer_b = at(&game, b, 3);
    water(&mut game, outer_a);
    water(&mut game, outer_b);
    let plan = query::construction::canal_wonder_plans(&rules, &game, city, plot)
        .into_iter()
        .find(|p| p.axis == 0)
        .unwrap();
    assert_eq!(plan.districts.len(), 2);
    let order = Production::Wonder {
        kind: "panama_canal".into(),
        plot,
        layout: WonderLayout::Canal(plan.clone()),
    };
    let luxury = rules
        .resources
        .iter()
        .find(|(_, r)| {
            r.class == c6_sim::rules::ResourceClass::Luxury && r.reveal_technology.is_none()
        })
        .unwrap()
        .0
        .clone();
    game.board.get_mut(a).unwrap().resource = Some(luxury.into());
    assert!(production::select(&rules, &mut game, city, order.clone()).is_err());
    game.board.get_mut(a).unwrap().resource = None;
    game.board.get_mut(a).unwrap().feature = Some(Feature::Woods);
    game.board.get_mut(a).unwrap().original_vegetation =
        OriginalVegetation::Intact(VegetationKind::Woods);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove("mining");
    assert!(production::select(&rules, &mut game, city, order.clone()).is_err());
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("mining".into());
    // The western Canal's neighboring tiles extend beyond the city's sight.
    let warrior = game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&id| game.units.get(id).unwrap().kind == "warrior")
        .unwrap();
    game.units.get_mut(warrior).unwrap().plot = b;
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let command = Command::SetProduction {
        city,
        production: order,
    };
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    sim.execute(actor, command).unwrap();
    let mut game = sim.game;
    assert_eq!(game.board.get(a).unwrap().feature, None);
    finish(&rules, &mut game, city);
    assert!(
        plan.districts
            .iter()
            .all(|d| canals::naval_passage(&rules, &game, d.plot))
    );
    assert!(canals::naval_edge(&rules, &game, a, plot));
    assert!(!canals::naval_edge(&rules, &game, center, plot));

    let robot = game.units.insert(Unit {
        owner: actor,
        kind: "giant_death_robot".into(),
        plot: outer_a,
        embarked: true,
        hp: 100,
        movement: MovementPoints::from_whole(5),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(robot);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    for to in [a, plot] {
        let order = Command::MoveUnit { unit: robot, to };
        assert!(sim.player_view().unwrap().allows(&order).unwrap());
        sim.execute(actor, order).unwrap();
        let unit = sim.game.units.get(robot).unwrap();
        assert_eq!(unit.plot, to);
        assert!(!unit.embarked);
    }
}

#[test]
fn destroying_a_reserved_side_releases_the_parent_commitment() {
    let (rules, mut game, _, city) = fixture();
    let plot = at(&game, game.cities.get(city).unwrap().plot, 0);
    let side = at(&game, plot, 0);
    let outer = at(&game, side, 0);
    water(&mut game, outer);
    let plan = query::construction::canal_wonder_plans(&rules, &game, city, plot)
        .into_iter()
        .find(|p| p.axis == 0)
        .unwrap();
    let item = Production::Wonder {
        kind: "panama_canal".into(),
        plot,
        layout: WonderLayout::Canal(plan),
    };
    production::select(&rules, &mut game, city, item.clone()).unwrap();
    let id = game.board.get(side).unwrap().district.unwrap();
    let removed = game.districts.remove(id).unwrap();
    game.board.get_mut(side).unwrap().district = None;
    game.cities
        .get_mut(city)
        .unwrap()
        .districts
        .retain(|i| *i != id);
    production::district_removed(&rules, &mut game, id, &removed);
    assert!(
        game.cities
            .get(city)
            .unwrap()
            .production_bank
            .investment(&item)
            .is_none()
    );
    assert_eq!(game.cities.get(city).unwrap().production, None);
    assert!(production::wonder_layout(&game, plot).is_none());
    production::validate_state(&rules, &game).unwrap();
}

#[test]
fn installed_capability_and_effect_follow_custom_keys() {
    let (mut rules, mut game, _, city) = fixture();
    let canal = rules.districts.remove(DistrictKind::Canal).unwrap();
    rules.districts.insert(DistrictKind::Aerodrome, canal);
    let panama = rules.wonders.remove("panama_canal").unwrap();
    rules.wonders.insert("custom_cut".into(), panama);
    let plot = at(&game, game.cities.get(city).unwrap().plot, 0);
    let side = at(&game, plot, 0);
    let outer = at(&game, side, 0);
    water(&mut game, outer);
    let plan = query::construction::canal_wonder_plans(&rules, &game, city, plot)
        .into_iter()
        .find(|p| p.axis == 0)
        .unwrap();
    assert_eq!(plan.districts[0].kind, DistrictKind::Aerodrome);
    let item = Production::Wonder {
        kind: "custom_cut".into(),
        plot,
        layout: WonderLayout::Canal(plan),
    };
    production::select(&rules, &mut game, city, item).unwrap();
    finish(&rules, &mut game, city);
    assert!(canals::naval_passage(&rules, &game, plot));
    assert!(canals::naval_passage(&rules, &game, side));
    game.board.get_mut(plot).unwrap().route_pillaged = true; // Road damage does not pillage a wonder.
    assert!(canals::naval_passage(&rules, &game, plot));
    assert!(
        c6_sim::tactics::pillage_reward(
            &rules,
            &game,
            game.active_player,
            DistrictKind::Aerodrome.as_str(),
            true
        )
        .is_some()
    );
}

#[test]
fn ambiguous_ordinary_lots_enumerate_only_two_port_connections() {
    let (rules, mut game, actor, city) = fixture();
    let plot = at(&game, at(&game, game.cities.get(city).unwrap().plot, 0), 0);
    let openings = [at(&game, plot, 1), at(&game, plot, 2), at(&game, plot, 4)];
    for p in openings {
        water(&mut game, p);
    }
    let pairs = canals::ordinary_port_pairs(game.board.geometry(), plot, None, |id| {
        game.board.get(id).cloned()
    })
    .unwrap();
    assert_eq!(pairs.len(), 2);
    visibility::refresh_visibility(&rules, &mut game);
    let sim = Simulator::new(Arc::new(rules.clone()), game.clone()).unwrap();
    for ports in pairs {
        let item = Production::District {
            kind: DistrictKind::Canal,
            plot,
            layout: DistrictLayout::NavalPassage { ports },
        };
        assert!(
            sim.player_view()
                .unwrap()
                .allows(&Command::SetProduction {
                    city,
                    production: item.clone(),
                })
                .unwrap()
        );
        let mut candidate = game.clone();
        production::select(&rules, &mut candidate, city, item).unwrap();
        finish(&rules, &mut candidate, city);
        let omitted = *openings.iter().find(|p| !ports.contains(p)).unwrap();
        assert!(!canals::naval_edge(&rules, &candidate, omitted, plot));
        assert!(
            ports
                .iter()
                .all(|p| canals::naval_edge(&rules, &candidate, *p, plot))
        );
    }
    assert_eq!(game.players.get(actor).unwrap().cities[0], city);
}

fn trade_arena(length: u32) -> (Ruleset, Game, PlayerId, CityId, CityId, UnitId, Vec<PlotId>) {
    let (rules, mut game, actor, _) = fixture();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    game.board = Board::new(
        length,
        5,
        false,
        Plot {
            terrain: Terrain::Mountain,
            ..Default::default()
        },
    );
    game.cities = Default::default();
    game.districts = Default::default();
    game.units = Default::default();
    game.trade_routes = Default::default();
    game.systems.trade = Default::default();
    game.world.wonders.clear();
    game.world.wonder_sites.clear();
    let line: Vec<_> = (0..length).map(|col| PlotId(2 * length + col)).collect();
    for p in &line {
        game.board.get_mut(*p).unwrap().terrain = Terrain::Coast;
    }
    for (_, p) in game.players.iter_mut() {
        p.cities.clear();
        p.units.clear();
        p.capital = None;
        p.capital_identity = None;
        p.discovered = game.board.ids().collect();
        p.visible = p.discovered.clone().into();
        p.known_plots.clear();
    }
    let other = game.players.iter().find(|(id, _)| *id != actor).unwrap().0;
    let mut cities = Vec::new();
    for (owner, plot) in [(actor, line[0]), (other, *line.last().unwrap())] {
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population: 1,
            hp: 200,
            loyalty: 100,
            territory: [plot].into(),
            ..Default::default()
        });
        let district = game.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        *game.board.get_mut(plot).unwrap() = Plot {
            terrain: Terrain::Grassland,
            city: Some(city),
            district: Some(district),
            owner: Some(owner),
            ..Default::default()
        };
        let p = game.players.get_mut(owner).unwrap();
        p.cities.push(city);
        p.capital = Some(city);
        cities.push(city);
    }
    let trader = game.units.insert(Unit {
        owner: actor,
        kind: "trader".into(),
        plot: line[0],
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(trader);
    let known = game
        .board
        .ids()
        .map(|p| (p, game.board.get(p).unwrap().clone()))
        .collect();
    let p = game.players.get_mut(actor).unwrap();
    p.met.insert(other);
    p.known_plots = known;
    (rules, game, actor, cities[0], cities[1], trader, line)
}
fn installed_panama(
    game: &mut Game,
    city: CityId,
    line: &[PlotId],
    index: usize,
) -> (PlotId, Vec<DistrictId>) {
    let plot = line[index];
    let sides = [line[index - 1], line[index + 1]];
    let plans = [
        (sides[0], [line[index - 2], plot]),
        (sides[1], [plot, line[index + 2]]),
    ];
    let mut districts = Vec::new();
    let mut ids = Vec::new();
    for (side, mut ports) in plans {
        ports.sort();
        let id = game.districts.insert(District {
            city,
            kind: DistrictKind::Canal,
            plot: side,
            layout: DistrictLayout::NavalPassage { ports },
            ..Default::default()
        });
        game.board.get_mut(side).unwrap().terrain = Terrain::Grassland;
        game.board.get_mut(side).unwrap().district = Some(id);
        game.cities.get_mut(city).unwrap().districts.push(id);
        ids.push(id);
        districts.push(canals::CanalDistrictPlan {
            plot: side,
            kind: DistrictKind::Canal,
            ports,
        });
    }
    districts.sort_by_key(|d| d.plot);
    game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    game.board.get_mut(plot).unwrap().wonder = Some("panama_canal".into());
    game.world.wonders.insert("panama_canal".into(), city);
    game.world.wonder_sites.insert(
        plot,
        WonderSite {
            city,
            kind: "panama_canal".into(),
            layout: WonderLayout::Canal(canals::CanalPlan {
                axis: 0,
                sides,
                districts,
            }),
            status: production::ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
    (plot, ids)
}
#[test]
fn maritime_trade_uses_channel_domains_yields_progression_and_no_range_reset() {
    use c6_sim::trade::{self, RouteDomain};
    let (rules, mut game, actor, from, to, trader, line) = trade_arena(25);
    for p in &line[1..12] {
        game.board.get_mut(*p).unwrap().terrain = Terrain::Grassland;
    }
    let relay = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: line[12],
        population: 1,
        hp: 200,
        territory: [line[12]].into(),
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().cities.push(relay);
    let center = game.districts.insert(District {
        city: relay,
        kind: DistrictKind::CityCenter,
        plot: line[12],
        ..Default::default()
    });
    game.cities.get_mut(relay).unwrap().districts.push(center);
    *game.board.get_mut(line[12]).unwrap() = Plot {
        terrain: Terrain::Grassland,
        city: Some(relay),
        district: Some(center),
        owner: Some(actor),
        ..Default::default()
    };
    game.systems
        .trade
        .trading_posts
        .insert(relay, [actor].into());
    let (plot, sides) = installed_panama(&mut game, from, &line, 18);
    let itinerary = trade::find_itinerary(&rules, &game, actor, from, to).unwrap();
    assert_eq!(itinerary.path, line);
    assert!(
        itinerary.domains[17..=19]
            .iter()
            .all(|d| *d == RouteDomain::Sea)
    );
    let preview = trade::preview(&rules, &game, actor, trader, to).unwrap();
    trade::apply(
        &rules,
        &mut game,
        actor,
        trade::Command::Establish {
            trader,
            destination: to,
        },
    );
    let route_id = game.trade_routes.iter().next().unwrap().0;
    let route = game.trade_routes.get(route_id).unwrap().clone();
    assert_eq!(route.path_domains, preview.path_domains);
    trade::validate_state(&game).unwrap();
    let restored: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    assert_eq!(
        restored.trade_routes.get(route_id).unwrap().path_domains,
        route.path_domains
    );
    let enabled = trade::route_yields(&rules, &game, &route).gold;
    game.districts.get_mut(sides[0]).unwrap().pillaged = true;
    let disabled = trade::route_yields(&rules, &game, &route).gold;
    // The remaining Canal surfaces and water plots still reach the Gold cap.
    assert_eq!(enabled, disabled);
    game.districts.get_mut(sides[0]).unwrap().pillaged = false;
    for _ in 1..18 {
        trade::on_player_turn(&rules, &mut game, actor);
    }
    assert_eq!(game.units.get(trader).unwrap().plot, plot);
    assert!(game.units.get(trader).unwrap().embarked);
    let next = route.path[game.trade_routes.get(route_id).unwrap().path_index + 1];
    game.districts.get_mut(sides[1]).unwrap().pillaged = true;
    trade::on_player_turn(&rules, &mut game, actor);
    let retained = game.trade_routes.get(route_id).unwrap();
    assert_eq!(retained.path_domains, route.path_domains);
    assert_eq!(game.units.get(trader).unwrap().plot, next);

    trade::city_owner_changed(&mut game, to);
    assert!(!game.trade_routes.contains(route_id));
    let recalled = game.units.get(trader).unwrap();
    assert_eq!(recalled.plot, line[0]);
    assert!(!recalled.embarked);
    assert!(recalled.movement.is_empty());
    let (rules, mut game, actor, from, to, _, line) = trade_arena(40);
    installed_panama(&mut game, from, &line, 20);
    assert!(trade::find_itinerary(&rules, &game, actor, from, to).is_none());
}

#[test]
fn land_trade_crosses_canal_banks_without_becoming_a_maritime_leg() {
    use c6_sim::trade::{self, RouteDomain};
    let (rules, mut game, actor, from, to, _, line) = trade_arena(7);
    for p in &line[1..6] {
        game.board.get_mut(*p).unwrap().terrain = Terrain::Grassland;
    }
    let plot = line[3];
    let mut ports = [at(&game, plot, 2), at(&game, plot, 5)];
    ports.sort();
    for p in ports {
        water(&mut game, p);
    }
    let district = game.districts.insert(District {
        city: from,
        kind: DistrictKind::Canal,
        plot,
        layout: DistrictLayout::NavalPassage { ports },
        ..Default::default()
    });
    game.board.get_mut(plot).unwrap().district = Some(district);
    game.cities.get_mut(from).unwrap().districts.push(district);
    let itinerary = trade::find_itinerary(&rules, &game, actor, from, to).unwrap();
    assert_eq!(itinerary.path, line);
    assert!(itinerary.domains.iter().all(|d| *d == RouteDomain::Land));
    assert!(!canals::naval_edge(&rules, &game, line[2], plot));
}

#[test]
fn ships_on_canals_keep_naval_movement_costs_and_zones_of_control() {
    use c6_sim::rules::Domain;
    let (rules, mut game, actor, city) = fixture();
    let plot = at(&game, at(&game, game.cities.get(city).unwrap().plot, 0), 0);
    let a = at(&game, plot, 1);
    let b = at(&game, plot, 4);
    water(&mut game, a);
    water(&mut game, b);
    let order = ordinary(&game, plot);
    production::select(&rules, &mut game, city, order).unwrap();
    finish(&rules, &mut game, city);
    game.board.get_mut(plot).unwrap().road = c6_sim::RouteTier::Railroad;
    game.board.get_mut(a).unwrap().road = c6_sim::RouteTier::Railroad;
    let other = game.players.iter().find(|(p, _)| *p != actor).unwrap().0;
    game.diplomacy
        .relations
        .entry(Diplomacy::key(actor, other))
        .or_default()
        .at_war = true;
    let bank = at(&game, plot, 0);
    let enemy = game.units.insert(Unit {
        owner: other,
        kind: "warrior".into(),
        plot: bank,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.players.get_mut(other).unwrap().units.push(enemy);
    assert!(query::zone_of_control_for_domain(
        &rules,
        &game,
        actor,
        plot,
        Domain::Land
    ));
    assert!(!query::zone_of_control_for_domain(
        &rules,
        &game,
        actor,
        plot,
        Domain::Sea
    ));
    let ship = game.units.insert(Unit {
        owner: actor,
        kind: "galley".into(),
        plot: a,
        hp: 100,
        movement: MovementPoints::from_whole(3),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(ship);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: ship,
            to: plot,
        },
    )
    .unwrap();
    assert_eq!(
        sim.game.units.get(ship).unwrap().movement,
        MovementPoints::from_whole(2)
    );
    let enemy = sim.game.units.insert(Unit {
        owner: other,
        kind: "galley".into(),
        plot: b,
        hp: 100,
        ..Default::default()
    });
    sim.game.players.get_mut(other).unwrap().units.push(enemy);
    assert!(query::zone_of_control_for_domain(
        &rules,
        &sim.game,
        actor,
        plot,
        Domain::Sea
    ));
}

#[test]
fn on_map_people_keep_land_canal_surface_and_admiral_maritime_passage() {
    let (rules, mut game, actor, city) = fixture();
    let plot = at(&game, at(&game, game.cities.get(city).unwrap().plot, 0), 0);
    let ports = [at(&game, plot, 1), at(&game, plot, 4)];
    for p in ports {
        water(&mut game, p);
    }
    let selected = ordinary(&game, plot);
    production::select(&rules, &mut game, city, selected).unwrap();
    finish(&rules, &mut game, city);
    let bank = at(&game, plot, 0);
    game.board.get_mut(bank).unwrap().hills = true;
    assert!(game.board.set_cliff(bank, ports[0], true));
    let mut people = Vec::new();
    for (key, position) in [("euclid", bank), ("gaius_duilius", ports[0])] {
        let d = c6_sim::culture::roster()
            .iter()
            .find(|d| d.id == key)
            .unwrap();
        people.push(game.systems.culture.people.len() as u32);
        game.systems.culture.people.push(c6_sim::culture::Person {
            definition: key.into(),
            owner: actor,
            charges: c6_sim::culture::definition_charges(d),
            location: c6_sim::culture::PersonLocation::OnMap {
                plot: position,
                movement: MovementPoints::from_whole(4),
                embarked: false,
            },
            activations: 0,
            charge_grants: Default::default(),
        });
    }
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove("shipbuilding");
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let move_person = |person, to| {
        Command::System(c6_sim::systems::SystemCommand::Culture(
            c6_sim::culture::Command::MovePerson { person, to },
        ))
    };
    for (index, &person) in people.iter().enumerate() {
        let c = move_person(person, plot);
        assert_eq!(
            c6_sim::culture::person_move_cost(&sim.rules, &sim.game, person, plot),
            MovementPoints::ONE
        );
        assert!(sim.player_view().unwrap().allows(&c).unwrap());
        sim.execute(actor, c).unwrap();
        assert!(!sim.game.systems.culture.people[person as usize].embarked(&sim.game));
        if index == 0 {
            assert!(
                !sim.player_view()
                    .unwrap()
                    .allows(&move_person(people[1], plot))
                    .unwrap()
            );
            sim.execute(actor, move_person(person, bank)).unwrap();
        }
    }
}
