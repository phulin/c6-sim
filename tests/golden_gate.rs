//! Golden Gate Bridge traversal and lifecycle regressions.
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    MovementPoints, Simulator, bridges,
    engine::{self, Command},
    hex::Board,
    ids::*,
    model::*,
    player_view::{ConstructionCategory, ConstructionMethod},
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
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap();
    let found = Command::FoundCity {
        settler: found.settler,
        name: found.suggested_name,
    };
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    // A controlled owned arena preserves entity identities but replaces geography.
    let center = PlotId(6 * 20 + 8);
    let old = sim.game.cities.get(city).unwrap().plot;
    sim.game.board.get_mut(old).unwrap().city = None;
    sim.game.cities.get_mut(city).unwrap().plot = center;
    sim.game.board.clear_rivers();
    sim.game.systems.geography.river_names.clear();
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

fn bridge_order(plot: PlotId, axis: u8) -> Production {
    Production::Wonder {
        kind: "golden_gate_bridge".into(),
        plot,
        layout: WonderLayout::Bridge { axis },
    }
}
fn bridge_arena() -> (Ruleset, Game, PlayerId, CityId, PlotId, [PlotId; 2]) {
    let (rules, mut game, actor, city) = fixture();
    let plot = at(&game, at(&game, game.cities.get(city).unwrap().plot, 0), 0);
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut game.board.plots {
        if p.city.is_none() {
            p.terrain = Terrain::Coast;
        }
    }
    water(&mut game, plot);
    for d in 0..6 {
        let p = at(&game, plot, d);
        water(&mut game, p);
    }
    let ends = [at(&game, plot, 0), at(&game, plot, 3)];
    for p in ends {
        game.board.get_mut(p).unwrap().terrain = Terrain::Grassland;
    }
    (rules, game, actor, city, plot, ends)
}
fn add_unit(game: &mut Game, actor: PlayerId, kind: &str, plot: PlotId, embarked: bool) -> UnitId {
    let id = game.units.insert(Unit {
        owner: actor,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(8),
        attacks_remaining: 1,
        embarked,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(id);
    id
}
#[test]
fn completed_bridge_grants_roads_and_shore_technology_controls_dry_approach() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    game.board.get_mut(ends[0]).unwrap().road = c6_sim::RouteTier::Railroad;
    assert!(production::select(&rules, &mut game, city, bridge_order(plot, 1)).is_err());
    assert!(
        production::select(
            &rules,
            &mut game,
            city,
            Production::Wonder {
                kind: "golden_gate_bridge".into(),
                plot,
                layout: WonderLayout::SinglePlot
            }
        )
        .is_err()
    );
    visibility::refresh_visibility(&rules, &mut game);
    let sim = Simulator::new(Arc::new(rules.clone()), game.clone()).unwrap();
    let view = sim.player_view().unwrap();
    let candidates = view
        .construction_candidates(
            city,
            ConstructionCategory::Wonders,
            ConstructionMethod::Select,
        )
        .unwrap();
    assert!(
        candidates
            .iter()
            .any(|(item, _)| item == &bridge_order(plot, 0))
    );
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    assert!(!bridges::deck(&rules, &game, plot));
    production::select(&rules, &mut game, city, Production::Unit("builder".into())).unwrap();
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    assert_eq!(
        game.board.get(ends[0]).unwrap().road,
        c6_sim::RouteTier::Railroad
    );
    assert_eq!(
        game.board.get(ends[1]).unwrap().road,
        c6_sim::RouteTier::Modern
    );
    assert_eq!(game.board.get(plot).unwrap().terrain, Terrain::Coast);
    game.players.get_mut(actor).unwrap().technologies.clear();
    let unit = add_unit(&mut game, actor, "warrior", ends[0], false);
    assert!(
        !query::movement_capabilities(&rules, &game, unit)
            .unwrap()
            .can_embark
    );
    assert!(!query::can_enter(&rules, &game, unit, plot));
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    assert!(query::can_enter(&rules, &game, unit, plot));
    assert_eq!(
        query::movement_cost(&rules, &game, unit, plot).unwrap(),
        MovementPoints::from_quarters(2)
    );
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    assert_eq!(
        sim.player_view()
            .unwrap()
            .move_unit_affordability(unit, plot),
        query::movement::Affordability::Affordable
    );
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&Command::MoveUnit { unit, to: plot })
            .unwrap()
    );
    let json = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    sim.execute(actor, Command::MoveUnit { unit, to: plot })
        .unwrap();
    assert!(!sim.game.units.get(unit).unwrap().embarked);
    assert_eq!(
        sim.game.units.get(unit).unwrap().movement,
        MovementPoints::from_quarters(30)
    );
    let off = at(&sim.game, plot, 1);
    assert!(query::can_enter(&rules, &sim.game, unit, off));
    sim.execute(actor, Command::MoveUnit { unit, to: ends[1] })
        .unwrap();
    assert!(!sim.game.units.get(unit).unwrap().embarked);
    assert_eq!(
        sim.game.units.get(unit).unwrap().movement,
        MovementPoints::from_whole(7)
    );
}
#[test]
fn naval_arrival_uses_water_and_land_arrival_from_water_clears_embarkation() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    let from = at(&game, plot, 1);
    let to = at(&game, plot, 4);
    let ship = add_unit(&mut game, actor, "galley", from, false);
    let passenger = add_unit(&mut game, actor, "builder", from, true);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    for (unit, deck_remaining, water_remaining) in [
        (
            ship,
            MovementPoints::from_whole(7),
            MovementPoints::from_whole(6),
        ),
        (passenger, MovementPoints::ONE, MovementPoints::ZERO),
    ] {
        assert_eq!(
            query::movement_cost(&sim.rules, &sim.game, unit, plot),
            Ok(MovementPoints::ONE)
        );
        sim.execute(actor, Command::MoveUnit { unit, to: plot })
            .unwrap();
        assert!(!sim.game.units.get(unit).unwrap().embarked);
        assert_eq!(sim.game.units.get(unit).unwrap().movement, deck_remaining);
        assert_eq!(
            query::movement_cost(&sim.rules, &sim.game, unit, to),
            Ok(MovementPoints::ONE)
        );
        sim.execute(actor, Command::MoveUnit { unit, to }).unwrap();
        assert_eq!(
            sim.game.units.get(unit).unwrap().embarked,
            unit == passenger
        );
        assert_eq!(sim.game.units.get(unit).unwrap().movement, water_remaining);
    }
    let recipient = sim
        .game
        .players
        .iter()
        .find(|(p, _)| *p != actor)
        .unwrap()
        .0;
    engine::transfer_city(&sim.rules, &mut sim.game, city, recipient).unwrap();
    assert!(bridges::land_edge(&rules, &sim.game, ends[0], plot));
    assert_eq!(
        production::wonder_layout(&sim.game, plot),
        Some(&WonderLayout::Bridge { axis: 0 })
    );
}
#[test]
fn definition_driven_custom_bridge_and_removed_capability() {
    let (mut rules, mut game, actor, city, plot, ends) = bridge_arena();
    let off = at(&game, plot, 1);
    game.board.get_mut(off).unwrap().terrain = Terrain::Grassland;
    let def = rules.wonders.remove("golden_gate_bridge").unwrap();
    rules.wonders.insert("custom_bridge".into(), def);
    let order = Production::Wonder {
        kind: "custom_bridge".into(),
        plot,
        layout: WonderLayout::Bridge { axis: 0 },
    };
    production::select(&rules, &mut game, city, order).unwrap();
    finish(&rules, &mut game, city);
    assert!(bridges::deck(&rules, &game, plot));
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove("shipbuilding");
    let walker = add_unit(&mut game, actor, "warrior", ends[0], false);
    visibility::refresh_visibility(&rules, &mut game);
    assert!(query::can_enter(&rules, &game, walker, plot));
    let mut sim = Simulator {
        rules: Arc::new(rules.clone()),
        game,
    };
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: walker,
            to: plot,
        },
    )
    .unwrap();
    assert!(!sim.game.units.get(walker).unwrap().embarked);
    assert!(!query::can_enter(&rules, &sim.game, walker, off));
    assert!(query::can_enter(&rules, &sim.game, walker, ends[1]));
    let game = sim.game;
    rules
        .wonders
        .get_mut("custom_bridge")
        .unwrap()
        .placement
        .retain(|p| *p != c6_sim::ordinary_content::WonderPlacement::Bridge);
    assert!(!bridges::deck(&rules, &game, plot));
    let (mut rules, mut game, _, city, plot, _) = bridge_arena();
    rules
        .wonders
        .get_mut("golden_gate_bridge")
        .unwrap()
        .placement
        .retain(|p| *p != c6_sim::ordinary_content::WonderPlacement::Bridge);
    assert!(production::select(&rules, &mut game, city, bridge_order(plot, 0)).is_err());
    production::select(
        &rules,
        &mut game,
        city,
        Production::Wonder {
            kind: "golden_gate_bridge".into(),
            plot,
            layout: WonderLayout::SinglePlot,
        },
    )
    .unwrap();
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

fn complete_trade_bridge(game: &mut Game, city: CityId, plot: PlotId, axis: u8) {
    game.board.get_mut(plot).unwrap().wonder = Some("golden_gate_bridge".into());
    game.world.wonders.insert("golden_gate_bridge".into(), city);
    game.world.wonder_sites.insert(
        plot,
        WonderSite {
            city,
            kind: "golden_gate_bridge".into(),
            layout: WonderLayout::Bridge { axis },
            status: production::ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
}

#[test]
fn a_bridge_connects_dry_trade_and_maritime_trade_without_a_port() {
    use c6_sim::trade::{self, RouteDomain};
    let (rules, mut game, actor, from, to, trader, line) = trade_arena(7);
    for at in &line[3..6] {
        game.board.get_mut(*at).unwrap().terrain = Terrain::Grassland;
    }
    assert!(trade::find_itinerary(&rules, &game, actor, from, to).is_none());
    let bridge = line[2];
    complete_trade_bridge(&mut game, from, bridge, 1);
    let itinerary = trade::find_itinerary(&rules, &game, actor, from, to).unwrap();
    assert_eq!(itinerary.path, line);
    assert_eq!(itinerary.domains[1], RouteDomain::Sea);
    assert_eq!(itinerary.domains[3], RouteDomain::Land);
    trade::apply(
        &rules,
        &mut game,
        actor,
        trade::Command::Establish {
            trader,
            destination: to,
        },
    );
    for expected in line[2..].iter().chain(line[..6].iter().rev()) {
        trade::on_player_turn(&rules, &mut game, actor);
        let trader = game.units.get(trader).unwrap();
        assert_eq!(trader.plot, *expected);
        assert_eq!(trader.embarked, *expected == line[1]);
    }
}

#[test]
fn only_an_eligible_port_before_a_bridge_refills_trade_range() {
    use c6_sim::trade;
    let (rules, mut game, actor, from, to, _, line) = trade_arena(20);
    for &at in &line {
        game.board.get_mut(at).unwrap().terrain = Terrain::Grassland;
    }
    for key in ["celestial_navigation", "shipbuilding"] {
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .remove(key);
    }
    let bridge = line[7];
    water(&mut game, bridge);
    complete_trade_bridge(&mut game, from, bridge, 1);
    assert!(trade::find_itinerary(&rules, &game, actor, from, to).is_none());
    production::wonder_site_removed(&rules, &mut game, bridge);
    game.board.get_mut(bridge).unwrap().terrain = Terrain::Grassland;
    let adjacent = line[1];
    water(&mut game, adjacent);
    complete_trade_bridge(&mut game, from, adjacent, 1);
    assert_eq!(
        trade::find_itinerary(&rules, &game, actor, from, to)
            .unwrap()
            .path,
        line
    );
}

#[test]
fn trade_deck_itinerary_progression_yield_and_connection_loss() {
    use c6_sim::trade::{self, RouteDomain};
    let (rules, mut game, actor, from, to, trader, line) = trade_arena(7);
    for p in &line[1..6] {
        game.board.get_mut(*p).unwrap().terrain = Terrain::Grassland;
    }
    let plot = line[3];
    water(&mut game, plot);
    assert!(trade::find_itinerary(&rules, &game, actor, from, to).is_none());
    game.board.get_mut(plot).unwrap().wonder = Some("golden_gate_bridge".into());
    game.world.wonders.insert("golden_gate_bridge".into(), from);
    game.world.wonder_sites.insert(
        plot,
        WonderSite {
            city: from,
            kind: "golden_gate_bridge".into(),
            layout: WonderLayout::Bridge { axis: 0 },
            status: production::ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
    let itinerary = trade::find_itinerary(&rules, &game, actor, from, to).unwrap();
    assert_eq!(itinerary.path, line);
    assert!(itinerary.domains.iter().all(|d| *d == RouteDomain::Land));
    trade::apply(
        &rules,
        &mut game,
        actor,
        trade::Command::Establish {
            trader,
            destination: to,
        },
    );
    let route = game.trade_routes.iter().next().unwrap().0;
    trade::validate_state(&game).unwrap();
    let mut forged = game.clone();
    forged
        .trade_routes
        .get_mut(route)
        .unwrap()
        .path_domains
        .clear();
    assert!(trade::validate_state(&forged).is_err());
    let retained = game.trade_routes.get(route).unwrap().clone();
    let enabled = trade::route_yields(&rules, &game, &retained).gold;
    game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    assert!(enabled > trade::route_yields(&rules, &game, &retained).gold);
    game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    for _ in 1..3 {
        trade::on_player_turn(&rules, &mut game, actor);
    }
    assert_eq!(game.units.get(trader).unwrap().plot, plot);
    assert!(!game.units.get(trader).unwrap().embarked);
    let wire = serde_json::to_string(&game).unwrap();
    let restored: Game = serde_json::from_str(&wire).unwrap();
    assert_eq!(
        restored.trade_routes.get(route).unwrap().path_domains,
        game.trade_routes.get(route).unwrap().path_domains
    );
    let next = retained.path[game.trade_routes.get(route).unwrap().path_index + 1];
    production::wonder_site_removed(&rules, &mut game, plot);
    trade::on_player_turn(&rules, &mut game, actor);
    assert_eq!(
        game.trade_routes.get(route).unwrap().path_domains,
        retained.path_domains
    );
    assert_eq!(game.units.get(trader).unwrap().plot, next);

    trade::city_owner_changed(&mut game, to);
    assert!(!game.trade_routes.contains(route));
    let recalled = game.units.get(trader).unwrap();
    assert_eq!(recalled.plot, line[0]);
    assert!(!recalled.embarked);
    assert!(recalled.movement.is_empty());
}
#[test]
fn raze_and_submergence_remove_physical_span_and_keep_endpoint_roads() {
    for flood in [false, true] {
        let (rules, mut game, actor, city, plot, ends) = bridge_arena();
        production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
        finish(&rules, &mut game, city);
        let passenger = add_unit(&mut game, actor, "warrior", plot, false);
        if flood {
            game.systems
                .environment
                .hazards
                .entry(plot)
                .or_default()
                .lowland = Some(0);
            vegetation_fixture::advance_climate_to(&rules, &mut game, 7);
        } else {
            let founder = PlayerId(1);
            // The developed site stands in for a captured secondary city.
            game.players.get_mut(actor).unwrap().capital_identity = None;
            let state = game.cities.get_mut(city).unwrap();
            state.founder = founder;
            state.owner_before_occupation = Some(founder);
            game.systems.pending_captures.insert(
                city,
                c6_sim::systems::PendingCapture {
                    captor: actor,
                    previous_owner: founder,
                },
            );
            let mut sim = Simulator {
                rules: Arc::new(rules.clone()),
                game,
            };
            sim.execute(
                actor,
                Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
                    city,
                    disposition: c6_sim::systems::CaptureDisposition::Raze,
                }),
            )
            .unwrap();
            game = sim.game;
        }
        assert!(!bridges::deck(&rules, &game, plot));
        assert!(game.units.get(passenger).unwrap().embarked);
        assert!(!game.world.wonder_sites.contains_key(&plot));
        assert_eq!(
            game.board.get(ends[0]).unwrap().road,
            c6_sim::RouteTier::Modern
        );
    }
}

#[test]
fn stock_placement_offers_one_axis_and_retained_layout_is_immutable() {
    let (rules, mut game, actor, city, plot, _) = bridge_arena();
    for d in [1, 4] {
        let p = at(&game, plot, d);
        game.board.get_mut(p).unwrap().terrain = Terrain::Grassland;
    }
    visibility::refresh_visibility(&rules, &mut game);
    let sim = Simulator::new(Arc::new(rules.clone()), game.clone()).unwrap();
    let view = sim.player_view().unwrap();
    let candidates = view
        .construction_candidates(
            city,
            ConstructionCategory::Wonders,
            ConstructionMethod::Select,
        )
        .unwrap();
    assert!(
        candidates
            .iter()
            .any(|(item, _)| item == &bridge_order(plot, 0))
    );
    assert!(
        !candidates
            .iter()
            .any(|(item, _)| item == &bridge_order(plot, 1))
    );
    production::select(&rules, &mut game, city, bridge_order(plot, 1)).unwrap();
    assert!(production::select(&rules, &mut game, city, bridge_order(plot, 0)).is_err());
    game.world.wonder_sites.get_mut(&plot).unwrap().layout = WonderLayout::Bridge { axis: 3 };
    assert!(Simulator::new(Arc::new(rules), game).is_err());
    let _ = actor;
}
#[test]
fn escort_stays_on_deck_while_ship_passes_below_occupied_span() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    let soldier = add_unit(&mut game, actor, "warrior", ends[0], false);
    let civilian = add_unit(&mut game, actor, "builder", ends[0], false);
    let shore = at(&game, plot, 1);
    let ship = add_unit(&mut game, actor, "galley", shore, false);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::Tactics(
            c6_sim::tactics::Command::LinkEscort {
                military: soldier,
                civilian,
            },
        )),
    )
    .unwrap();
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: soldier,
            to: plot,
        },
    )
    .unwrap();
    assert!(!sim.game.units.get(civilian).unwrap().embarked);
    assert_eq!(sim.game.units.get(civilian).unwrap().plot, plot);
    assert!(query::can_enter(&rules, &sim.game, ship, plot));
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: ship,
            to: plot,
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: soldier,
            to: ends[1],
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(civilian).unwrap().plot, ends[1]);
    assert!(!sim.game.units.get(civilian).unwrap().embarked);
}

#[test]
fn maritime_trade_crosses_bridge_without_a_port_and_reembarks_afterward() {
    use c6_sim::trade::{self, RouteDomain};
    let (rules, mut game, actor, from, to, trader, line) = trade_arena(7);
    let plot = line[3];
    for d in [1, 4] {
        let end = at(&game, plot, d);
        game.board.get_mut(end).unwrap().terrain = Terrain::Grassland;
    }
    game.board.get_mut(plot).unwrap().wonder = Some("golden_gate_bridge".into());
    game.world.wonders.insert("golden_gate_bridge".into(), from);
    game.world.wonder_sites.insert(
        plot,
        WonderSite {
            city: from,
            kind: "golden_gate_bridge".into(),
            layout: WonderLayout::Bridge { axis: 1 },
            status: production::ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
    let itinerary = trade::find_itinerary(&rules, &game, actor, from, to).unwrap();
    assert_eq!(itinerary.path, line);
    assert_eq!(itinerary.domains[3], RouteDomain::Sea);
    trade::apply(
        &rules,
        &mut game,
        actor,
        trade::Command::Establish {
            trader,
            destination: to,
        },
    );
    for _ in 1..3 {
        trade::on_player_turn(&rules, &mut game, actor);
    }
    assert_eq!(game.units.get(trader).unwrap().plot, plot);
    assert!(!game.units.get(trader).unwrap().embarked);
    trade::on_player_turn(&rules, &mut game, actor);
    assert_eq!(game.units.get(trader).unwrap().plot, line[4]);
    assert!(game.units.get(trader).unwrap().embarked);
}

#[test]
fn armed_melee_counts_units_below_the_bridge_before_advancing() {
    for with_ship in [false, true] {
        let (rules, mut game, actor, city, plot, ends) = bridge_arena();
        production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
        finish(&rules, &mut game, city);
        let other = game.players.iter().find(|(p, _)| *p != actor).unwrap().0;
        game.diplomacy
            .relations
            .entry(Diplomacy::key(actor, other))
            .or_default()
            .at_war = true;
        let attacker = add_unit(&mut game, actor, "swordsman", ends[0], false);
        let civilian = add_unit(&mut game, actor, "builder", ends[0], false);
        game.units.get_mut(attacker).unwrap().attacks_remaining = 1;
        // The Swordsman wins plot selection when the Galley is also present.
        let enemy = add_unit(&mut game, other, "swordsman", plot, false);
        game.units.get_mut(enemy).unwrap().hp = 1;
        let ship = with_ship.then(|| add_unit(&mut game, other, "galley", plot, false));
        let admiral = add_person(&mut game, other, "artemisia", plot, false);
        visibility::refresh_visibility(&rules, &mut game);
        let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
        sim.execute(
            actor,
            Command::System(c6_sim::systems::SystemCommand::Tactics(
                c6_sim::tactics::Command::LinkEscort {
                    military: attacker,
                    civilian,
                },
            )),
        )
        .unwrap();
        let attack = Command::Attack {
            attacker,
            target: engine::AttackTarget::Plot(plot),
            mode: engine::AttackMode::Melee,
        };
        assert!(sim.player_view().unwrap().allows(&attack).unwrap());
        if let Some(ship) = ship {
            assert!(
                sim.execute(
                    actor,
                    Command::Attack {
                        attacker,
                        target: engine::AttackTarget::Unit(ship),
                        mode: engine::AttackMode::Melee
                    }
                )
                .is_err()
            );
        }
        sim.execute(actor, attack).unwrap();
        assert!(!sim.game.units.contains(enemy));
        if let Some(ship) = ship {
            assert!(sim.game.units.contains(ship));
        }
        let admiral = &sim.game.systems.culture.people[admiral as usize];
        assert_eq!(
            admiral.on_map().map(|(at, _)| at),
            with_ship.then_some(plot)
        );
        let destination = if with_ship { ends[0] } else { plot };
        for unit in [attacker, civilian] {
            assert_eq!(sim.game.units.get(unit).unwrap().plot, destination);
            assert!(!sim.game.units.get(unit).unwrap().embarked);
        }
    }
}

#[test]
fn civilian_capture_checks_the_stock_shore_and_uses_the_landing_surface() {
    for from_water in [false, true] {
        let (rules, mut game, actor, city, plot, ends) = bridge_arena();
        let coast = at(&game, plot, 1);
        production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
        finish(&rules, &mut game, city);
        let other = game.players.iter().find(|(p, _)| *p != actor).unwrap().0;
        game.diplomacy.relation_mut(actor, other).at_war = true;
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .remove("shipbuilding");
        let origin = if from_water { coast } else { ends[0] };
        let soldier = add_unit(&mut game, actor, "warrior", origin, from_water);
        let target = add_unit(&mut game, other, "builder", plot, false);
        let ship = add_unit(&mut game, other, "galley", plot, false);
        visibility::refresh_visibility(&rules, &mut game);
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        let capture = Command::System(c6_sim::systems::SystemCommand::Tactics(
            c6_sim::tactics::Command::CaptureCivilian {
                unit: soldier,
                target,
            },
        ));
        if !from_water {
            assert!(!sim.player_view().unwrap().allows(&capture).unwrap());
            assert!(sim.execute(actor, capture.clone()).is_err());
            sim.game
                .players
                .get_mut(actor)
                .unwrap()
                .technologies
                .insert("shipbuilding".into());
        }
        assert!(sim.player_view().unwrap().allows(&capture).unwrap());
        sim.execute(actor, capture).unwrap();
        assert!(!sim.game.units.contains(target));
        assert!(sim.game.units.iter().any(|(_, unit)| {
            unit.owner == actor && unit.kind == "builder" && unit.plot == plot && !unit.embarked
        }));
        assert!(sim.game.units.contains(ship));
        assert_eq!(sim.game.units.get(soldier).unwrap().plot, plot);
        assert!(!sim.game.units.get(soldier).unwrap().embarked);
    }
}

#[test]
fn hidden_foreign_layout_does_not_admit_a_guessed_nonembarking_move() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    let recipient = game.players.iter().find(|(p, _)| *p != actor).unwrap().0;
    engine::transfer_city(&rules, &mut game, city, recipient).unwrap();
    game.diplomacy
        .relations
        .entry(Diplomacy::key(actor, recipient))
        .or_default()
        .at_war = true;
    game.players.get_mut(actor).unwrap().technologies.clear();
    let unit = add_unit(&mut game, actor, "warrior", ends[0], false);
    let coast = at(&game, plot, 1);
    let embarked = add_unit(&mut game, actor, "warrior", coast, true);
    visibility::refresh_visibility(&rules, &mut game);
    let visible = Simulator {
        rules: Arc::new(rules.clone()),
        game: game.clone(),
    };
    assert_eq!(
        visible.player_view().unwrap().plan_move_to(embarked, plot),
        Some(vec![plot])
    );
    game.players.get_mut(actor).unwrap().visible.remove(&plot);
    let mut without = game.clone();
    production::wonder_site_removed(&rules, &mut without, plot);
    let command = Command::MoveUnit { unit, to: plot };
    let mut errors = vec![];
    for candidate in [game, without] {
        let mut sim = Simulator {
            rules: Arc::new(rules.clone()),
            game: candidate,
        };
        assert_eq!(
            sim.player_view().unwrap().plan_move_to(embarked, plot),
            None
        );
        errors.push(sim.execute(actor, command.clone()).unwrap_err().to_string());
    }
    assert_eq!(errors[0], errors[1]);
}

#[test]
fn shore_cliffs_block_both_directions_and_city_centers_bypass_them() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    let off_axis = at(&game, plot, 1);
    let land = game.board.get_mut(off_axis).unwrap();
    land.terrain = Terrain::Grassland;
    land.hills = true;
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    assert!(game.board.set_cliff(off_axis, plot, true));
    let walker = add_unit(&mut game, actor, "warrior", off_axis, false);
    let rider = add_unit(&mut game, actor, "builder", plot, false);
    let ship = add_unit(&mut game, actor, "galley", plot, false);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    for (unit, to) in [(walker, plot), (rider, off_axis)] {
        let command = Command::MoveUnit { unit, to };
        assert!(c6_sim::cliffs::blocked(&sim.rules, &sim.game, unit, to));
        assert!(!sim.player_view().unwrap().allows(&command).unwrap());
        assert!(sim.execute(actor, command).is_err());
    }
    let water_exit = at(&sim.game, plot, 4);
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: ship,
            to: water_exit,
        },
    )
    .unwrap();
    assert!(!sim.game.units.get(ship).unwrap().embarked);
    sim.game.board.get_mut(off_axis).unwrap().city = Some(city);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    for (unit, to) in [(walker, plot), (rider, off_axis)] {
        let command = Command::MoveUnit { unit, to };
        assert!(!c6_sim::cliffs::blocked(&sim.rules, &sim.game, unit, to));
        assert!(sim.player_view().unwrap().allows(&command).unwrap());
        sim.execute(actor, command).unwrap();
        assert!(!sim.game.units.get(unit).unwrap().embarked);
    }
    assert!(bridges::land_edge(&sim.rules, &sim.game, ends[0], plot));
}

#[test]
fn stock_bridge_uses_all_land_banks_and_quotes_actual_routes_without_shore_surcharges() {
    let (rules, mut game, actor, city, plot, _) = bridge_arena();
    let bank = at(&game, plot, 1);
    let other_bank = at(&game, plot, 4);
    for at in [bank, other_bank] {
        let tile = game.board.get_mut(at).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.hills = true;
        tile.feature = Some(Feature::Woods);
    }
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    for at in [plot, bank, other_bank] {
        assert_eq!(game.board.get(at).unwrap().road, c6_sim::RouteTier::Modern);
    }
    let unit = add_unit(&mut game, actor, "warrior", bank, false);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(unit, other_bank),
        Some(vec![plot, other_bank])
    );
    let before = sim.game.units.get(unit).unwrap().movement;
    for to in [plot, other_bank] {
        let remaining = sim
            .game
            .units
            .get(unit)
            .unwrap()
            .movement
            .spend(MovementPoints::from_quarters(2));
        assert_eq!(
            sim.player_view().unwrap().move_unit_remaining(unit, to),
            Some(remaining)
        );
        assert_eq!(
            query::movement_cost(&sim.rules, &sim.game, unit, to),
            Ok(MovementPoints::from_quarters(2))
        );
        sim.execute(actor, Command::MoveUnit { unit, to }).unwrap();
        assert_eq!(sim.game.units.get(unit).unwrap().movement, remaining);
        assert!(!sim.game.units.get(unit).unwrap().embarked);
    }
    assert_eq!(
        sim.game.units.get(unit).unwrap().movement,
        before.spend(MovementPoints::ONE)
    );
    sim.game.board.get_mut(plot).unwrap().route_pillaged = true;
    assert!(sim.game.board.set_river(plot, other_bank, true));
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    for (to, cost) in [
        (plot, MovementPoints::ONE),
        (other_bank, MovementPoints::from_whole(3)),
    ] {
        let remaining = sim.game.units.get(unit).unwrap().movement.spend(cost);
        assert_eq!(
            sim.player_view().unwrap().move_unit_remaining(unit, to),
            Some(remaining)
        );
        assert_eq!(
            query::movement_cost(&sim.rules, &sim.game, unit, to),
            Ok(cost)
        );
        sim.execute(actor, Command::MoveUnit { unit, to }).unwrap();
        assert_eq!(sim.game.units.get(unit).unwrap().movement, remaining);
    }
}

#[test]
fn stock_bridge_lands_a_forced_embarked_builder_and_checks_embarkation_on_exit() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    let coast = at(&game, plot, 1);
    let unit = add_unit(&mut game, actor, "builder", coast, true);
    let technologies = &mut game.players.get_mut(actor).unwrap().technologies;
    assert!(technologies.remove("shipbuilding"));
    assert!(technologies.remove("sailing"));
    assert!(
        !query::movement_capabilities(&rules, &game, unit)
            .unwrap()
            .can_embark
    );
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let arrive = Command::MoveUnit { unit, to: plot };
    assert!(sim.player_view().unwrap().allows(&arrive).unwrap());
    sim.execute(actor, arrive).unwrap();
    assert!(!sim.game.units.get(unit).unwrap().embarked);
    for (to, embarked) in [(ends[0], false), (coast, true)] {
        let command = Command::MoveUnit { unit, to };
        assert!(!query::can_enter(&sim.rules, &sim.game, unit, to));
        assert!(!sim.player_view().unwrap().allows(&command).unwrap());
        assert!(sim.execute(actor, command.clone()).is_err());

        let mut with_sailing = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
        with_sailing
            .game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert("sailing".into());
        assert!(query::can_enter(
            &with_sailing.rules,
            &with_sailing.game,
            unit,
            to
        ));
        assert!(
            with_sailing
                .player_view()
                .unwrap()
                .allows(&command)
                .unwrap()
        );
        with_sailing.execute(actor, command).unwrap();
        let builder = with_sailing.game.units.get(unit).unwrap();
        assert_eq!(builder.plot, to);
        assert_eq!(builder.embarked, embarked);
    }
}

fn add_person(game: &mut Game, owner: PlayerId, key: &str, plot: PlotId, embarked: bool) -> u32 {
    let index = game.systems.culture.people.len() as u32;
    let definition = c6_sim::culture::roster()
        .iter()
        .find(|d| d.id == key)
        .unwrap();
    game.systems.culture.people.push(c6_sim::culture::Person {
        definition: key.into(),
        owner,
        charges: c6_sim::culture::definition_charges(definition),
        location: c6_sim::culture::PersonLocation::OnMap {
            plot,
            movement: MovementPoints::from_whole(4),
            embarked,
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    index
}
fn person_move(person: u32, to: PlotId) -> Command {
    Command::System(c6_sim::systems::SystemCommand::Culture(
        c6_sim::culture::Command::MovePerson { person, to },
    ))
}
#[test]
fn great_people_match_stock_bridge_shore_admission_and_embarkation() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    let coast = at(&game, plot, 1);
    let bank = ends[1];
    game.board.get_mut(bank).unwrap().hills = true;
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    assert!(game.board.set_cliff(bank, plot, true));
    let person = add_person(&mut game, actor, "euclid", coast, true);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove("shipbuilding");
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    assert_eq!(
        c6_sim::culture::person_move_cost(&sim.rules, &sim.game, person, plot),
        MovementPoints::ONE
    );
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&person_move(person, plot))
            .unwrap()
    );
    sim.execute(actor, person_move(person, plot)).unwrap();
    assert!(!sim.game.systems.culture.people[person as usize].embarked(&sim.game));
    let leave = person_move(person, bank);
    assert!(!sim.player_view().unwrap().allows(&leave).unwrap());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    assert!(!sim.player_view().unwrap().allows(&leave).unwrap());
    sim.game.board.set_cliff(bank, plot, false);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        c6_sim::culture::person_move_cost(&sim.rules, &sim.game, person, bank),
        MovementPoints::from_quarters(2)
    );
    assert!(sim.player_view().unwrap().allows(&leave).unwrap());
    let rng = sim.game.rng.clone();
    sim.execute(actor, leave).unwrap();
    assert!(!sim.game.systems.culture.people[person as usize].embarked(&sim.game));
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn snapshot_load_clears_legacy_land_embarkation_and_preserves_other_state() {
    let (rules, mut game, actor, city, plot, _) = bridge_arena();
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    let unit = add_unit(&mut game, actor, "builder", plot, true);
    let ship = add_unit(&mut game, actor, "galley", plot, false);
    let person = add_person(&mut game, actor, "euclid", plot, true);
    // The fixture grants both archaeology reveal civics directly. Mark their
    // placement settled before testing normalization of legacy embarkation.
    use c6_sim::culture::SiteKind;
    game.systems
        .culture
        .generated_site_kinds
        .extend([SiteKind::Antiquity, SiteKind::Shipwreck]);
    visibility::refresh_visibility(&rules, &mut game);
    let legacy = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let restored =
        Simulator::from_snapshot_json(legacy.rules.clone(), &legacy.snapshot_json().unwrap())
            .unwrap();
    assert!(!restored.game.units.get(unit).unwrap().embarked);
    assert!(!restored.game.units.get(ship).unwrap().embarked);
    assert!(!restored.game.systems.culture.people[person as usize].embarked(&restored.game));
    assert_eq!(
        restored.game.units.get(unit).unwrap().movement,
        legacy.game.units.get(unit).unwrap().movement
    );
    assert_eq!(
        restored.game.players.get(actor).unwrap().visible,
        legacy.game.players.get(actor).unwrap().visible
    );
    assert_eq!(restored.game.rng, legacy.game.rng);
}

#[test]
fn bridge_people_callbacks_target_only_the_entering_surface_and_loss_embarks_deck_people() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    let rival = game.players.ids().find(|&p| p != actor).unwrap();
    game.diplomacy.relation_mut(actor, rival).at_war = true;
    let land = add_person(&mut game, rival, "euclid", plot, false);
    let water = add_person(&mut game, rival, "artemisia", plot, false);
    // No rival city: retreat resolves as retirement, only on the matching surface.
    let events = c6_sim::culture::on_hostile_person_entry_on_surface(
        &rules,
        &mut game,
        actor,
        plot,
        Some(true),
    );
    assert_eq!(events.len(), 1);
    assert_eq!(
        game.systems.culture.people[land as usize].location,
        c6_sim::culture::PersonLocation::Retired
    );
    assert_eq!(
        game.systems.culture.people[water as usize]
            .on_map()
            .unwrap()
            .0,
        plot
    );
    let refuge = game.cities.insert(City {
        owner: rival,
        founder: rival,
        plot: ends[0],
        hp: 200,
        population: 1,
        territory: [ends[0]].into(),
        ..Default::default()
    });
    let refuge_center = game.districts.insert(District {
        city: refuge,
        kind: DistrictKind::CityCenter,
        plot: ends[0],
        ..Default::default()
    });
    game.cities
        .get_mut(refuge)
        .unwrap()
        .districts
        .push(refuge_center);
    game.players.get_mut(rival).unwrap().cities.push(refuge);
    game.cities
        .get_mut(city)
        .unwrap()
        .territory
        .remove(&ends[0]);
    let refuge_plot = game.board.get_mut(ends[0]).unwrap();
    refuge_plot.city = Some(refuge);
    refuge_plot.district = Some(refuge_center);
    refuge_plot.owner = Some(rival);
    c6_sim::culture::on_hostile_person_entry_on_surface(
        &rules,
        &mut game,
        actor,
        plot,
        Some(false),
    );
    assert_eq!(
        game.systems.culture.people[water as usize]
            .on_map()
            .unwrap()
            .0,
        ends[0]
    );
    assert!(!game.systems.culture.people[water as usize].embarked(&game));
    let owner_person = add_person(&mut game, actor, "hypatia", plot, false);
    let admiral = add_person(&mut game, actor, "gaius_duilius", plot, false);
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .lowland = Some(0);
    vegetation_fixture::advance_climate_to(&rules, &mut game, 7);
    assert!(!bridges::deck(&rules, &game, plot));
    assert!(game.systems.culture.people[owner_person as usize].embarked(&game));
    assert!(!game.systems.culture.people[admiral as usize].embarked(&game));
    assert_eq!(game.board.get(ends[0]).unwrap().terrain, Terrain::Grassland);
}
