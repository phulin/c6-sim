//! Independent public-reference profile, without native parity claims.
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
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
        .find(|id| sim.game.districts.get(*id).unwrap().kind == "city_center")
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
        embarked,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(id);
    id
}
#[test]
fn build_selected_span_roads_snapshot_no_embark_and_observed_movement() {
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
    assert!(!query::can_enter(&rules, &sim.game, unit, off));
    sim.execute(actor, Command::MoveUnit { unit, to: ends[1] })
        .unwrap();
    assert!(!sim.game.units.get(unit).unwrap().embarked);
    assert_eq!(
        sim.game.units.get(unit).unwrap().movement,
        MovementPoints::from_whole(7)
    );
}
#[test]
fn water_channel_and_embarked_arrival_stay_water_and_capture_keeps_axis() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    let from = at(&game, plot, 1);
    let to = at(&game, plot, 4);
    let ship = add_unit(&mut game, actor, "galley", from, false);
    let passenger = add_unit(&mut game, actor, "builder", from, true);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    for unit in [ship, passenger] {
        sim.execute(actor, Command::MoveUnit { unit, to: plot })
            .unwrap();
        assert_eq!(
            sim.game.units.get(unit).unwrap().embarked,
            unit == passenger
        );
        sim.execute(actor, Command::MoveUnit { unit, to }).unwrap();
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
    let (mut rules, mut game, _, city, plot, _) = bridge_arena();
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
            kind: "city_center".into(),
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
    production::wonder_site_removed(&rules, &mut game, plot);
    trade::on_player_turn(&rules, &mut game, actor);
    assert!(!game.trade_routes.contains(route));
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
            game.world.co2 = i32::MAX;
            c6_sim::environment::on_round(&rules, &mut game);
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
fn ambiguous_axes_are_external_choices_and_retained_layout_is_immutable() {
    let (rules, mut game, actor, city, plot, _) = bridge_arena();
    for d in [1, 4] {
        let p = at(&game, plot, d);
        game.board.get_mut(p).unwrap().terrain = Terrain::Grassland;
    }
    assert_eq!(
        bridges::axes(game.board.geometry(), plot, |p| game.board.get(p).cloned()),
        Some(vec![0, 1])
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
    for axis in [0, 1] {
        assert!(
            candidates
                .iter()
                .any(|(item, _)| item == &bridge_order(plot, axis))
        );
    }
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
fn maritime_trade_passes_beneath_bridge_on_nonspan_edges() {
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
    assert!(game.units.get(trader).unwrap().embarked);
}

#[test]
fn land_melee_uses_deck_without_embark_and_advances_with_escort() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    let other = game.players.iter().find(|(p, _)| *p != actor).unwrap().0;
    game.diplomacy
        .relations
        .entry(Diplomacy::key(actor, other))
        .or_default()
        .at_war = true;
    game.players.get_mut(actor).unwrap().technologies.clear();
    let attacker = add_unit(&mut game, actor, "warrior", ends[0], false);
    let civilian = add_unit(&mut game, actor, "builder", ends[0], false);
    game.units.get_mut(attacker).unwrap().attacks_remaining = 1;
    let enemy = add_unit(&mut game, other, "warrior", plot, false);
    game.units.get_mut(enemy).unwrap().hp = 1;
    let ship = add_unit(&mut game, other, "galley", plot, false);
    let passenger = add_unit(&mut game, other, "builder", plot, true);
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
        target: engine::AttackTarget::Unit(enemy),
        mode: engine::AttackMode::Melee,
    };
    assert!(sim.player_view().unwrap().allows(&attack).unwrap());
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
    sim.execute(actor, attack).unwrap();
    assert!(!sim.game.units.contains(enemy));
    assert!(sim.game.units.contains(ship));
    assert_eq!(sim.game.units.get(passenger).unwrap().owner, other);
    for unit in [attacker, civilian] {
        assert_eq!(sim.game.units.get(unit).unwrap().plot, plot);
        assert!(!sim.game.units.get(unit).unwrap().embarked);
    }
}

#[test]
fn explicit_civilian_capture_uses_bridge_deck_and_ignores_underpass_guard() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    let other = game.players.iter().find(|(p, _)| *p != actor).unwrap().0;
    game.diplomacy
        .relations
        .entry(Diplomacy::key(actor, other))
        .or_default()
        .at_war = true;
    let soldier = add_unit(&mut game, actor, "warrior", ends[0], false);
    let target = add_unit(&mut game, other, "builder", plot, false);
    let ship = add_unit(&mut game, other, "galley", plot, false);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::Tactics(
            c6_sim::tactics::Command::CaptureCivilian {
                unit: soldier,
                target,
            },
        )),
    )
    .unwrap();
    assert!(!sim.game.units.contains(target));
    assert!(sim.game.units.iter().any(|(_, unit)| {
        unit.owner == actor && unit.kind == "builder" && unit.plot == plot && !unit.embarked
    }));
    assert!(sim.game.units.contains(ship));
    assert_eq!(sim.game.units.get(soldier).unwrap().plot, plot);
    assert!(!sim.game.units.get(soldier).unwrap().embarked);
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
    visibility::refresh_visibility(&rules, &mut game);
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
        errors.push(sim.execute(actor, command.clone()).unwrap_err().to_string());
    }
    assert_eq!(errors[0], errors[1]);
}

#[test]
fn ordinary_cliffs_leave_true_land_deck_open_but_block_disembarking_from_below() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    for end in ends {
        game.board.get_mut(end).unwrap().hills = true;
    }
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    for end in ends {
        assert!(game.board.set_cliff(end, plot, true));
    }
    let walker = add_unit(&mut game, actor, "warrior", ends[0], false);
    let swimmer = add_unit(&mut game, actor, "builder", plot, true);
    let ship = add_unit(&mut game, actor, "galley", plot, false);
    visibility::refresh_visibility(&rules, &mut game);
    assert!(!c6_sim::cliffs::blocked(&rules, &game, walker, plot));
    assert!(c6_sim::cliffs::blocked(&rules, &game, swimmer, ends[1]));
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&Command::MoveUnit {
                unit: walker,
                to: plot
            })
            .unwrap()
    );
    assert!(
        !sim.player_view()
            .unwrap()
            .allows(&Command::MoveUnit {
                unit: swimmer,
                to: ends[1]
            })
            .unwrap()
    );
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: walker,
            to: plot,
        },
    )
    .unwrap();
    assert!(!sim.game.units.get(walker).unwrap().embarked);
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: walker,
            to: ends[1],
        },
    )
    .unwrap();
    assert!(!sim.game.units.get(walker).unwrap().embarked);
    // Remembered cliff knowledge must not turn a true deck edge into a fog
    // disembarkation when the bridge tile itself is temporarily unseen.
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&plot);
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&Command::MoveUnit {
                unit: walker,
                to: plot
            })
            .unwrap()
    );
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: walker,
            to: plot,
        },
    )
    .unwrap();
    assert!(!sim.game.units.get(walker).unwrap().embarked);
    let water_exit = at(&sim.game, plot, 1);
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: ship,
            to: water_exit,
        },
    )
    .unwrap();
    assert_eq!(sim.game.board.get(plot).unwrap().terrain, Terrain::Coast);
    assert!(sim.game.units.get(swimmer).unwrap().embarked);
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
fn land_people_retain_deck_while_embarked_people_remain_below_cliff_banks() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    for end in ends {
        game.board.get_mut(end).unwrap().hills = true;
    }
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    for end in ends {
        assert!(game.board.set_cliff(end, plot, true));
    }
    let walker = add_person(&mut game, actor, "euclid", ends[0], false);
    let swimmer = add_person(&mut game, actor, "zhang_qian", plot, true);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove("shipbuilding");
    visibility::refresh_visibility(&rules, &mut game);
    // Owned city territory makes these bridge tiles currently visible.
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    assert_eq!(
        c6_sim::culture::person_move_cost(&sim.rules, &sim.game, walker, plot),
        MovementPoints::from_quarters(2)
    );
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&person_move(walker, plot))
            .unwrap()
    );
    assert!(
        !sim.player_view()
            .unwrap()
            .allows(&person_move(swimmer, ends[1]))
            .unwrap()
    );
    // Changing hidden physical cliffs cannot change actor-observed surfaces.
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&ends[1]);
    let person_choices = |sim: &Simulator| {
        let view = sim.player_view().unwrap();
        [walker, swimmer]
            .map(|person| view.culture_options(c6_sim::culture::DecisionScope::Person(person)))
    };
    let before = person_choices(&sim);
    sim.game.board.set_cliff(plot, ends[1], false);
    assert_eq!(before, person_choices(&sim));
    sim.game.board.set_cliff(plot, ends[1], true);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(ends[1]);
    let rng = sim.game.rng.clone();
    sim.execute(actor, person_move(walker, plot)).unwrap();
    assert!(!sim.game.systems.culture.people[walker as usize].embarked(&sim.game));
    assert!(sim.game.systems.culture.people[swimmer as usize].embarked(&sim.game));
    let saved = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    sim.execute(actor, person_move(walker, ends[1])).unwrap();
    assert!(!sim.game.systems.culture.people[walker as usize].embarked(&sim.game));
    assert!(sim.execute(actor, person_move(swimmer, ends[1])).is_err());
    assert_eq!(sim.game.rng, rng);
    // Ordinary open landing disembarks and teleportation chooses underlying water.
    let exit = at(&sim.game, plot, 1);
    let island = at(&sim.game, exit, 1);
    sim.game.board.get_mut(island).unwrap().terrain = Terrain::Grassland;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    c6_sim::culture::move_person_to(&mut sim.game, swimmer, exit, MovementPoints::from_whole(4));
    assert!(sim.game.systems.culture.people[swimmer as usize].embarked(&sim.game));
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    // Explicit visibility setup for this owned synthetic arena.
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(island);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(island, sim.game.board.get(island).unwrap().clone());
    sim.execute(actor, person_move(swimmer, island)).unwrap();
    assert!(!sim.game.systems.culture.people[swimmer as usize].embarked(&sim.game));
}

#[test]
fn bridge_people_callbacks_target_only_the_entering_surface_and_loss_embarks_deck_people() {
    let (rules, mut game, actor, city, plot, ends) = bridge_arena();
    production::select(&rules, &mut game, city, bridge_order(plot, 0)).unwrap();
    finish(&rules, &mut game, city);
    let rival = game.players.ids().find(|&p| p != actor).unwrap();
    game.diplomacy.relation_mut(actor, rival).at_war = true;
    let land = add_person(&mut game, rival, "euclid", plot, false);
    let water = add_person(&mut game, rival, "zhang_qian", plot, true);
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
    assert!(game.systems.culture.people[water as usize].embarked(&game));
    let refuge = game.cities.insert(City {
        owner: rival,
        founder: rival,
        plot: ends[0],
        hp: 200,
        population: 1,
        territory: [ends[0]].into(),
        ..Default::default()
    });
    game.players.get_mut(rival).unwrap().cities.push(refuge);
    game.cities
        .get_mut(city)
        .unwrap()
        .territory
        .remove(&ends[0]);
    game.board.get_mut(ends[0]).unwrap().city = Some(refuge);
    game.board.get_mut(ends[0]).unwrap().owner = Some(rival);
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
    game.world.co2 = i32::MAX;
    c6_sim::environment::on_round(&rules, &mut game);
    assert!(!bridges::deck(&rules, &game, plot));
    assert!(game.systems.culture.people[owner_person as usize].embarked(&game));
    assert!(!game.systems.culture.people[admiral as usize].embarked(&game));
    assert_eq!(game.board.get(ends[0]).unwrap().terrain, Terrain::Grassland);
}
