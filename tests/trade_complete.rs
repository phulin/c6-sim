use c6_sim::diplomacy::CityStateIdentity;
use c6_sim::diplomacy::GovernorKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::religion::BeliefId;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use super::owner_activation::next_activation;
use c6_sim::{
    Command as EngineCommand, RouteTier, Simulator,
    content::stock_ruleset,
    hex::Board,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    trade::{self, Command},
    yields::Yields,
};
use std::sync::Arc;
fn fixture(width: u32) -> (Ruleset, Game, CityId, CityId, UnitId) {
    fixture_with_city_states(width, 0)
}
fn fixture_with_city_states(
    width: u32,
    city_states: u32,
) -> (Ruleset, Game, CityId, CityId, UnitId) {
    let mut rules = stock_ruleset();
    let mut g = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.board = Board::new(width, 1, false, Plot::default());
    g.units = Default::default();
    g.cities = Default::default();
    g.districts = Default::default();
    g.trade_routes = Default::default();
    g.systems.trade = Default::default();
    g.systems.geography = Default::default();
    g.systems.environment = Default::default();
    g.systems.civilization = Default::default();
    for (id, p) in g.players.iter_mut() {
        p.units.clear();
        p.known_plots.clear();
        p.cities.clear();
        p.capital = None;
        p.capital_identity = None;
        if p.kind == PlayerKind::Major {
            p.civilization = Some(PlayerCivilization::Major(CivilizationKind::America));
            p.leader = Some(LeaderKind::TeddyRoosevelt);
            p.civics.insert(CivicId::ForeignTrade);
            p.met.insert(PlayerId(1 - id.0));
        }
        p.visible = g.board.ids().collect();
        p.discovered = (*p.visible).clone();
    }
    let a = city(&mut g, PlayerId(0), PlotId(0));
    let b = city(&mut g, PlayerId(0), PlotId(width - 1));
    let u = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: UnitKind::Trader,
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().units.push(u);
    configuration_fixture::repair_state(&mut rules, &mut g, PlayerId(0));
    configuration_fixture::repair_state(&mut rules, &mut g, PlayerId(1));
    for (_, p) in g.players.iter_mut() {
        p.visible = g.board.ids().collect();
        p.discovered = (*p.visible).clone();
    }
    (rules, g, a, b, u)
}
fn city(g: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let id = g.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 1,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let capital = g.players.get(owner).unwrap().capital.is_none();
    let center = g.districts.insert(District {
        city: id,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    let c = g.cities.get_mut(id).unwrap();
    c.districts.push(center);
    g.board.get_mut(plot).unwrap().city = Some(id);
    g.board.get_mut(plot).unwrap().district = Some(center);
    g.board.get_mut(plot).unwrap().owner = Some(owner);
    let p = g.players.get_mut(owner).unwrap();
    p.cities.push(id);
    if capital {
        p.capital = Some(id);
    }
    id
}
fn start(r: &Ruleset, g: &mut Game, u: UnitId, b: CityId) -> TradeRouteId {
    let c = Command::Establish {
        trader: u,
        destination: b,
    };
    trade::validate(r, g, PlayerId(0), &c).unwrap();
    trade::apply(r, g, PlayerId(0), c);
    g.trade_routes.iter().next().unwrap().0
}
fn advance_trade_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    game.turn += 1;
    trade::on_player_turn(rules, game, actor);
}

#[test]
fn live_trader_moves_builds_roads_and_returns_same_id() {
    let (r, mut g, a, b, u) = fixture(5);
    let id = start(&r, &mut g, u, b);
    assert!(g.units.contains(u));
    assert_eq!(g.units.get(u).unwrap().plot, PlotId(1));
    assert_eq!(
        trade::remaining_turns(&g, g.trade_routes.get(id).unwrap()),
        23
    );
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
        Yields {
            food: 100,
            production: 100,
            ..Yields::ZERO
        }
    );
    assert_eq!(
        g.board.get(PlotId(1)).unwrap().road,
        c6_sim::RouteTier::Ancient
    );
    assert!(!trade::has_post(&g, b, PlayerId(0)));
    assert!(trade::is_active_trader(&g, u));
    for _ in 1..24 {
        advance_trade_turn(&r, &mut g, PlayerId(0));
    }
    assert!(!g.trade_routes.contains(id));
    assert!(trade::has_post(&g, a, PlayerId(0)));
    assert!(trade::has_post(&g, b, PlayerId(0)));
    assert_eq!(g.units.get(u).unwrap().plot, PlotId(0));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().units, vec![u]);
    assert!(g.units.get(u).unwrap().movement.is_empty());
}
#[test]
fn launch_moves_immediately_and_later_steps_run_on_owner_closing() {
    let (rules, mut game, origin, destination, trader) = fixture(5);
    let (actor, other) = (PlayerId(0), PlayerId(1));
    for (plot, tier) in [
        (PlotId(2), RouteTier::Ancient),
        (PlotId(3), RouteTier::Classical),
        (PlotId(4), RouteTier::Railroad),
    ] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.road = tier;
        tile.route_pillaged = true;
    }
    for (_, player) in game.players.iter_mut() {
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    game.players.get_mut(other).unwrap().research.selected =
        Some(ResearchKey::Technology(TechnologyId::Pottery));
    // Horseback Riding completes at the owner's next opening, after the launch step.
    let research_cost = c6_sim::research::full_cost(
        &rules,
        &game,
        c6_sim::research::ResearchKind::Technology,
        &ResearchKey::Technology(TechnologyId::HorsebackRiding),
    )
    .unwrap();
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.insert(TechnologyId::AnimalHusbandry);
    player.technologies.insert(TechnologyId::Archery);
    player.research.investments.insert(
        ResearchKey::Technology(TechnologyId::HorsebackRiding),
        research_cost - 1,
    );
    let road = |sim: &Simulator, plot: u32| {
        let tile = sim.game.board.get(PlotId(plot)).unwrap();
        (tile.road, tile.route_pillaged)
    };
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(
        actor,
        EngineCommand::ChooseResearch {
            technology: TechnologyId::HorsebackRiding,
        },
    )
    .unwrap();
    for city in [origin, destination] {
        sim.execute(
            actor,
            EngineCommand::SetProduction {
                city,
                production: Production::Unit(UnitKind::Warrior.into()),
            },
        )
        .unwrap();
    }
    sim.execute(
        actor,
        trade_order(Command::Establish {
            trader,
            destination,
        }),
    )
    .unwrap();
    let route = sim.game.trade_routes.iter().next().unwrap().0;
    assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(1));
    assert_eq!(road(&sim, 0), (RouteTier::None, false));
    assert_eq!(sim.game.board.get(PlotId(1)).unwrap().owner, None);
    assert_eq!(road(&sim, 1), (RouteTier::Ancient, false));
    sim.game = serde_json::from_slice(&serde_json::to_vec(&sim.game).unwrap()).unwrap();
    sim.execute(actor, EngineCommand::EndTurn).unwrap();
    assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(1));
    sim.execute(other, EngineCommand::EndTurn).unwrap();
    super::end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.active_player, actor);
    assert_eq!(sim.game.trade_routes.get(route).unwrap().elapsed_turns, 1);
    let unit = sim.game.units.get(trader).unwrap();
    assert_eq!(unit.plot, PlotId(1));
    assert_eq!(unit.movement, c6_sim::MovementPoints::from_whole(0));
    let player = sim.game.players.get(actor).unwrap();
    assert!(player.technologies.contains(&TechnologyId::HorsebackRiding));
    assert_eq!(player.era, Era::Classical);
    assert_eq!(road(&sim, 2), (RouteTier::Ancient, true));
    next_activation(&mut sim, actor);
    assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(2));
    assert_eq!(road(&sim, 1), (RouteTier::Ancient, false));
    assert_eq!(road(&sim, 2), (RouteTier::Classical, false));

    next_activation(&mut sim, actor);
    assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(3));
    assert_eq!(road(&sim, 3), (RouteTier::Classical, true));
    next_activation(&mut sim, actor);
    assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(4));
    assert_eq!(road(&sim, 4), (RouteTier::Railroad, true));

    for plot in (0..4).rev() {
        assert_eq!(road(&sim, 0), (RouteTier::None, false));
        next_activation(&mut sim, actor);
        assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(plot));
    }
    assert_eq!(road(&sim, 1), (RouteTier::Classical, false));
    assert_eq!(road(&sim, 0), (RouteTier::Classical, false));
}

#[test]
fn trader_does_not_build_roads_on_coast_or_golden_gate_deck() {
    let actor = PlayerId(0);
    let plot = PlotId(1);
    for bridge in [false, true] {
        let (rules, mut game, origin, destination, trader) = fixture(3);
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Coast;
        if bridge {
            tile.wonder = Some(WonderKind::GoldenGateBridge);
            game.world
                .wonders
                .insert(WonderKind::GoldenGateBridge, origin);
            game.world.wonder_sites.insert(
                plot,
                WonderSite {
                    city: origin,
                    kind: WonderKind::GoldenGateBridge,
                    layout: WonderLayout::Bridge { axis: 0 },
                    status: c6_sim::production::ConstructionStatus::Complete,
                    admitted_feature: None,
                },
            );
        } else {
            game.players
                .get_mut(actor)
                .unwrap()
                .technologies
                .insert(TechnologyId::CelestialNavigation);
        }
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        sim.execute(
            actor,
            trade_order(Command::Establish {
                trader,
                destination,
            }),
        )
        .unwrap();
        let unit = sim.game.units.get(trader).unwrap();
        assert_eq!(unit.plot, plot);
        assert_eq!(unit.embarked, !bridge);
        assert_eq!(sim.game.board.get(plot).unwrap().road, RouteTier::None);
    }
}

#[test]
fn final_route_step_credits_income_before_releasing_the_original_trader() {
    let (mut rules, mut game, origin, destination, trader) = fixture(5);
    let (actor, other) = (PlayerId(0), PlayerId(1));
    rules.units.get_mut(UnitKind::Warrior).unwrap().cost = 100_000;
    for (_, player) in game.players.iter_mut() {
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    for city in [origin, destination] {
        sim.execute(
            actor,
            EngineCommand::SetProduction {
                city,
                production: Production::Unit(UnitKind::Warrior.into()),
            },
        )
        .unwrap();
    }
    sim.execute(
        actor,
        trade_order(Command::Establish {
            trader,
            destination,
        }),
    )
    .unwrap();
    let start_turn = sim.game.turn;
    let route = sim.game.trade_routes.iter().next().unwrap().0;
    while sim.game.turn < start_turn + 22 {
        next_activation(&mut sim, actor);
    }
    let rate = |sim: &Simulator| {
        let raw = c6_sim::query::city_yields(&sim.rules, &sim.game, origin).production;
        c6_sim::query::production_yield(&sim.rules, &sim.game, origin, raw)
    };
    let progress = |sim: &Simulator| c6_sim::production::progress(&sim.game, origin);

    let first = rate(&sim);
    let before = progress(&sim);
    next_activation(&mut sim, actor);
    assert!(sim.game.trade_routes.contains(route));
    assert_eq!(progress(&sim), before + first);
    assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(1));
    assert!(sim.game.units.get(trader).unwrap().movement.is_empty());
    let report = sim.execute(actor, EngineCommand::EndTurn).unwrap();
    assert!(!sim.game.trade_routes.contains(route));
    assert_eq!(progress(&sim), before + first);
    assert!(
        report
            .events
            .iter()
            .any(|event| event.contains("Trade route completed"))
    );
    assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(0));
    assert!(sim.game.units.get(trader).unwrap().movement.is_empty());

    let next = rate(&sim);
    assert!(next < first);
    sim.execute(other, EngineCommand::EndTurn).unwrap();
    let report = super::end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.turn, start_turn + 24);
    assert_eq!(progress(&sim), before + first + next);
    assert!(!sim.game.units.get(trader).unwrap().movement.is_empty());
    assert!(
        !report
            .events
            .iter()
            .any(|event| event.contains("Trade route completed"))
    );
}

#[test]
fn posts_extend_range_and_expiry_waits_for_home() {
    let (r, mut g, a, b, u) = fixture(25);
    assert!(trade::find_path(&r, &g, PlayerId(0), a, b).is_none());
    let relay = city(&mut g, PlayerId(0), PlotId(12));
    trade::establish_post(&r, &mut g, relay, PlayerId(0));
    let path = trade::find_path(&r, &g, PlayerId(0), a, b).unwrap();
    assert_eq!(path.len(), 25);
    let id = start(&r, &mut g, u, b);
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).gold,
        0
    );
    for _ in 0..46 {
        advance_trade_turn(&r, &mut g, PlayerId(0));
    }
    assert!(g.trade_routes.contains(id));
    assert!(!trade::has_post(&g, b, PlayerId(0)));
    advance_trade_turn(&r, &mut g, PlayerId(0));
    assert!(!g.trade_routes.contains(id));
    assert_eq!(g.units.get(u).unwrap().plot, PlotId(0));
}

#[test]
fn stock_mixed_trade_route_refills_at_the_owners_active_post() {
    let actor = PlayerId(0);
    let host = PlayerId(1);
    for sea_edges in [30, 31] {
        let edges = 15 + sea_edges;
        let (rules, mut game, origin, destination, trader) = fixture(edges + 1);
        let relay = city(&mut game, host, PlotId(15));
        for x in 16..edges {
            game.board.get_mut(PlotId(x)).unwrap().terrain = Terrain::Coast;
        }
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(TechnologyId::CelestialNavigation);
        let reachable =
            |g: &Game| trade::find_itinerary(&rules, g, actor, origin, destination).is_some();
        assert!(!reachable(&game));
        trade::establish_post(&rules, &mut game, relay, host);
        assert!(!reachable(&game));
        trade::establish_post(&rules, &mut game, relay, actor);
        game.diplomacy.relation_mut(actor, host).at_war = true;
        assert!(!reachable(&game));
        assert!(trade::has_post(&game, relay, actor));
        game.diplomacy.relation_mut(actor, host).at_war = false;
        assert_eq!(reachable(&game), sea_edges == 30);
        if sea_edges != 30 {
            continue;
        }

        let mut sim = Simulator {
            rules: Arc::new(rules.clone()),
            game,
        };
        sim.execute(
            actor,
            trade_order(Command::Establish {
                trader,
                destination,
            }),
        )
        .unwrap();
        let mut game = sim.game;
        let id = trade::unit_route(&game, trader).unwrap();
        let route = game.trade_routes.get(id).unwrap();
        let path: Vec<_> = (0..=edges).map(PlotId).collect();
        assert_eq!(route.path, path);
        assert!(
            route.path_domains[..16]
                .iter()
                .all(|d| *d == trade::RouteDomain::Land)
        );
        assert!(
            route.path_domains[16..edges as usize]
                .iter()
                .all(|d| *d == trade::RouteDomain::Sea)
        );
        assert_eq!(route.path_domains.last(), Some(&trade::RouteDomain::Land));

        for _ in 1..15 {
            advance_trade_turn(&rules, &mut game, actor);
        }
        assert_eq!(game.units.get(trader).unwrap().plot, PlotId(15));
        let mut resumed: Game =
            serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        for expected in path[16..].iter().chain(path[..edges as usize].iter().rev()) {
            advance_trade_turn(&rules, &mut game, actor);
            advance_trade_turn(&rules, &mut resumed, actor);
            assert_eq!(game.units.get(trader).unwrap().plot, *expected);
            assert_eq!(resumed.units.get(trader).unwrap().plot, *expected);
        }
        assert!(!game.trade_routes.contains(id));
        assert!(trade::has_post(&game, origin, actor));
        assert!(trade::has_post(&game, destination, actor));
        assert_eq!(
            serde_json::to_string(&game).unwrap(),
            serde_json::to_string(&resumed).unwrap()
        );
    }
}

#[test]
fn sea_routes_require_technology_and_port_change() {
    let (r, mut g, a, b, _) = fixture(20);
    for i in 1..19 {
        g.board.get_mut(PlotId(i)).unwrap().terrain = Terrain::Coast;
    }
    assert!(trade::find_path(&r, &g, PlayerId(0), a, b).is_none());
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert(TechnologyId::CelestialNavigation);
    assert_eq!(
        trade::find_path(&r, &g, PlayerId(0), a, b).unwrap().len(),
        20
    );
    g.board.get_mut(PlotId(10)).unwrap().terrain = Terrain::Ocean;
    assert!(trade::find_path(&r, &g, PlayerId(0), a, b).is_some());
}
#[test]
fn discovered_path_is_required_and_queries_do_not_draw_rng() {
    let (r, mut g, a, b, _) = fixture(6);
    let rng = serde_json::to_value(&g.rng).unwrap();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .discovered
        .remove(&PlotId(2));
    assert!(trade::find_path(&r, &g, PlayerId(0), a, b).is_none());
    assert_eq!(serde_json::to_value(&g.rng).unwrap(), rng);
}
#[test]
fn completed_destination_districts_change_live_domestic_yields() {
    use c6_sim::production::ConstructionStatus::{Complete, Placed};

    let (rules, mut game, origin, destination, trader) = fixture(5);
    let actor = PlayerId(0);
    let district_plot = PlotId(3);
    let district = game.districts.insert(District {
        city: destination,
        kind: DistrictKind::Campus,
        plot: district_plot,
        construction: Placed,
        ..Default::default()
    });
    let city = game.cities.get_mut(destination).unwrap();
    city.districts.push(district);
    city.territory.insert(district_plot);
    let tile = game.board.get_mut(district_plot).unwrap();
    tile.district = Some(district);
    tile.owner = Some(actor);

    let preview = trade::preview(&rules, &game, actor, trader, destination).unwrap();
    assert_eq!(
        preview.yields,
        Yields {
            food: 100,
            production: 100,
            ..Yields::ZERO
        }
    );
    let city_yields = |game: &Game| c6_sim::query::city_yields(&rules, game, origin);
    let before_route = city_yields(&game);
    let route = start(&rules, &mut game, trader, destination);
    let mut sim = Simulator {
        rules: Arc::new(rules.clone()),
        game,
    };
    let owned_yields = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .trade_routes()
            .find(|view| view.id == route)
            .unwrap()
            .owned
            .unwrap()
            .yields
    };
    assert_eq!(owned_yields(&sim), preview.yields);
    assert_eq!(city_yields(&sim.game) - before_route, preview.yields);

    sim.game.districts.get_mut(district).unwrap().construction = Complete;
    let completed = Yields {
        food: 200,
        ..preview.yields
    };
    assert_eq!(owned_yields(&sim), completed);
    assert_eq!(city_yields(&sim.game) - before_route, completed);
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(owned_yields(&sim), completed);
    assert_eq!(city_yields(&sim.game) - before_route, completed);
}

#[test]
fn stock_destination_district_yields_use_actual_installed_district_and_owner() {
    let (mut rules, mut game, _, _, trader) = fixture(6);
    let (actor, teammate) = (PlayerId(0), PlayerId(1));
    for player in [actor, teammate] {
        game.players.get_mut(player).unwrap().team = Some(1);
    }
    let destination_plot = PlotId(4);
    let destination = city(&mut game, teammate, destination_plot);
    let tile = game.board.get(destination_plot).unwrap().clone();
    let center = tile.district.unwrap();
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(destination_plot, tile);
    let foreign_city_center = Yields {
        gold: 300,
        ..Yields::ZERO
    };
    assert_eq!(
        trade::preview(&rules, &game, actor, trader, destination)
            .unwrap()
            .yields,
        foreign_city_center
    );
    let route = start(&rules, &mut game, trader, destination);
    let route_yields = |rules: &Ruleset, game: &Game| {
        trade::route_yields(rules, game, game.trade_routes.get(route).unwrap())
    };
    assert_eq!(route_yields(&rules, &game), foreign_city_center);

    let district = game.districts.insert(District {
        city: destination,
        kind: DistrictKind::Seowon,
        plot: PlotId(3),
        pillaged: true,
        ..Default::default()
    });
    game.cities
        .get_mut(destination)
        .unwrap()
        .districts
        .push(district);
    rules
        .unique_districts
        .get_mut(DistrictKind::Seowon)
        .unwrap()
        .replaces = Some(DistrictKind::TheaterSquare);
    assert_eq!(
        route_yields(&rules, &game),
        Yields {
            science: 100,
            ..foreign_city_center
        }
    );
    rules.districts.remove(DistrictKind::Seowon);
    assert_eq!(route_yields(&rules, &game), foreign_city_center);

    let city = game.cities.get_mut(destination).unwrap();
    city.districts.retain(|&id| id != center);
    assert_eq!(route_yields(&rules, &game), Yields::ZERO);
}

#[test]
fn destination_district_yields_follow_installed_type_even_when_pillaged() {
    let (mut rules, mut game, _, destination, trader) = fixture(5);
    let route = start(&rules, &mut game, trader, destination);
    let district = game.districts.insert(District {
        city: destination,
        kind: DistrictKind::Seowon,
        plot: PlotId(3),
        ..Default::default()
    });
    let city = game.cities.get_mut(destination).unwrap();
    city.districts = vec![district];
    city.owner = PlayerId(1);
    rules
        .unique_districts
        .get_mut(DistrictKind::Seowon)
        .unwrap()
        .replaces = Some(DistrictKind::TheaterSquare);
    let route_yields =
        |game: &Game| trade::route_yields(&rules, game, game.trade_routes.get(route).unwrap());
    let base = Yields {
        science: 100,
        ..Yields::ZERO
    };
    assert_eq!(route_yields(&game), base);
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(route_yields(&game), base);
}

#[test]
fn declaring_war_immediately_recalls_both_traders_to_their_origins() {
    use c6_sim::diplomacy::{self, CasusBelli};

    let (rules, mut game, origin, _, outgoing) = fixture(7);
    let (actor, other) = (PlayerId(0), PlayerId(1));
    let foreign = city(&mut game, other, PlotId(4));
    let incoming = add_unit(&mut game, other, UnitKind::Trader, PlotId(4));
    for plot in [PlotId(1), PlotId(2), PlotId(3)] {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    for (owner, trader, destination) in [(actor, outgoing, foreign), (other, incoming, origin)] {
        let plot = game.cities.get(destination).unwrap().plot;
        let remembered = game.board.get(plot).unwrap().clone();
        let player = game.players.get_mut(owner).unwrap();
        player.known_plots.insert(plot, remembered);
        player
            .technologies
            .insert(TechnologyId::CelestialNavigation);
        let order = Command::Establish {
            trader,
            destination,
        };
        trade::validate(&rules, &game, owner, &order).unwrap();
        trade::apply(&rules, &mut game, owner, order);
        assert!(game.units.get(trader).unwrap().embarked);
    }
    let war = diplomacy::Command::DeclareWar {
        target: other,
        casus_belli: CasusBelli::Surprise,
    };
    diplomacy::apply_checked(&rules, &mut game, actor, war).unwrap();

    assert!(game.trade_routes.is_empty());
    assert!(game.systems.trade.trading_posts.is_empty());
    for (owner, trader, home) in [(actor, outgoing, origin), (other, incoming, foreign)] {
        assert_eq!(game.players.get(owner).unwrap().units, [trader]);
        let unit = game.units.get(trader).unwrap();
        assert_eq!(unit.plot, game.cities.get(home).unwrap().plot);
        assert!(!unit.embarked);
        assert!(unit.movement.is_empty());
        assert_eq!(unit.standing_order, StandingOrder::None);
    }
    trade::validate_state(&game).unwrap();
}

#[test]
fn fallout_ends_trade_and_removes_live_unit_references_immediately() {
    let (rules, mut game, _, destination, trader) = fixture(5);
    let route = start(&rules, &mut game, trader, destination);
    trade::on_player_turn(&rules, &mut game, PlayerId(0));
    let unit = game.units.get_mut(trader).unwrap();
    unit.hp = 50;
    let plot = unit.plot;
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .fallout_until = game.turn + 1;
    game.systems.geography.unit_gifts.insert(
        trader,
        [c6_sim::geography::Gift::WaterOfLife].into_iter().collect(),
    );

    c6_sim::air::on_player_turn(&rules, &mut game, PlayerId(0));

    assert!(!game.units.contains(trader));
    assert!(
        !game
            .players
            .get(PlayerId(0))
            .unwrap()
            .units
            .contains(&trader)
    );
    assert!(!game.trade_routes.contains(route));
    assert!(!game.systems.geography.unit_gifts.contains_key(&trader));
    assert!(!trade::has_post(&game, destination, PlayerId(0)));
    trade::validate_state(&game).unwrap();
}

#[test]
fn city_transfer_recalls_trader_and_releases_owner_bound_state() {
    let (rules, mut game, origin, destination, trader) = fixture(5);
    let former_owner = PlayerId(0);
    let recipient = PlayerId(1);
    let origin_plot = game.cities.get(origin).unwrap().plot;
    let destination_plot = game.cities.get(destination).unwrap().plot;
    let route = start(&rules, &mut game, trader, destination);
    let governor = Governor {
        city: Some(origin),
        established_turn: game.turn + 1,
        ..Governor::new(GovernorKind::Magnus)
    };
    game.players
        .get_mut(former_owner)
        .unwrap()
        .governors
        .push(governor);
    let city = game.cities.get_mut(origin).unwrap();
    city.governor = Some(GovernorKind::Magnus);
    city.worked_plots.insert(origin_plot);
    city.production = Some(Production::Unit(UnitKind::Warrior.into()));
    game.systems.pending_captures.insert(
        origin,
        c6_sim::systems::PendingCapture {
            captor: former_owner,
            previous_owner: recipient,
        },
    );

    let mut rng = game.rng.clone();
    // The only adjacent plot is followed by two available plots before the
    // other City Center. The remaining starter budget has no candidates.
    for _ in 0..2 {
        rng.gameplay.next_u64();
    }
    c6_sim::engine::transfer_city(&rules, &mut game, origin, recipient).unwrap();

    assert_eq!(game.rng, rng);
    assert!(!game.trade_routes.contains(route));
    let trader = game.units.get(trader).unwrap();
    assert_eq!(trader.owner, former_owner);
    assert_eq!(trader.plot, destination_plot);
    assert!(trader.movement.is_empty());
    let city = game.cities.get(origin).unwrap();
    assert_eq!(city.owner, recipient);
    assert!(city.governor.is_none());
    assert_eq!(city.territory, [0, 1, 2, 3].map(PlotId).into());
    assert_eq!(city.worked_plots.len(), 1);
    assert!(!city.worked_plots.contains(&origin_plot));
    assert!(city.production.is_none());
    assert_eq!(game.board.get(origin_plot).unwrap().owner, Some(recipient));
    let old_player = game.players.get(former_owner).unwrap();
    assert_eq!(old_player.cities, vec![destination]);
    assert_eq!(old_player.capital, Some(destination));
    assert!(old_player.governors[0].city.is_none());
    assert_eq!(old_player.governors[0].established_turn, 0);
    let new_player = game.players.get(recipient).unwrap();
    assert_eq!(new_player.cities, vec![origin]);
    assert_eq!(new_player.capital, Some(origin));
    assert!(!game.systems.pending_captures.contains_key(&origin));
}

fn plunder_order(unit: UnitId, route: TradeRouteId) -> EngineCommand {
    EngineCommand::System(SystemCommand::Tactics(
        c6_sim::tactics::Command::PlunderTradeRoute { unit, route },
    ))
}

#[test]
fn friendly_mandekalu_and_bireme_protect_the_trader_within_four_tiles() {
    let owner = PlayerId(0);
    let actor = PlayerId(1);
    let plot = PlotId(1);
    for (sea, guard_kind, raider_kind) in [
        (false, UnitKind::MandekaluCavalry, UnitKind::Warrior),
        (true, UnitKind::Bireme, UnitKind::Galley),
    ] {
        let (rules, mut game, _, destination, trader) = fixture(8);
        if sea {
            game.players
                .get_mut(owner)
                .unwrap()
                .technologies
                .insert(TechnologyId::CelestialNavigation);
            for i in 1..7 {
                game.board.get_mut(PlotId(i)).unwrap().terrain = Terrain::Coast;
            }
        }
        let route = start(&rules, &mut game, trader, destination);
        assert_eq!(game.units.get(trader).unwrap().plot, plot);
        assert_eq!(game.units.get(trader).unwrap().embarked, sea);
        let raider = add_unit(&mut game, actor, raider_kind, plot);
        let guard = add_unit(&mut game, owner, guard_kind, PlotId(5));
        game.diplomacy.relation_mut(owner, actor).at_war = true;
        game.active_player = actor;
        game.players.get_mut(actor).unwrap().visible = [plot].into();
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let order = plunder_order(raider, route);
        let before = sim.game.players.get(actor).unwrap().gold.cents();
        let view = sim.player_view().unwrap();
        assert!(view.tactical_options(raider).iter().any(|family| {
            family.choices.contains(&order)
                && matches!(
                    family.availability,
                    c6_sim::action_space::Availability::Conditional { .. }
                )
        }));
        assert!(!view.is_visible(PlotId(5)));
        assert!(
            view.entity_knowledge()
                .is_none_or(|facts| facts.units.current(guard).is_none())
        );
        let snapshot = sim.snapshot_json().unwrap();
        assert!(matches!(
            sim.execute(actor, order.clone()),
            Err(c6_sim::engine::Error::Invalid(message)) if message == "tactical prerequisites unmet"
        ));
        assert_eq!(sim.snapshot_json().unwrap(), snapshot);

        sim.game.units.get_mut(guard).unwrap().plot = PlotId(6);
        add_unit(&mut sim.game, actor, guard_kind, PlotId(5));
        let report = sim.execute(actor, order).unwrap();
        assert!(
            report
                .events
                .iter()
                .any(|event| event == "Trade route plundered for 50 Gold")
        );
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents() - before,
            5_000
        );
        assert!(!sim.game.trade_routes.contains(route));
        assert!(!sim.game.units.contains(trader));
    }
}

#[test]
fn world_era_extends_running_route() {
    let (r, mut g, _, b, u) = fixture(5);
    let id = start(&r, &mut g, u, b);
    for _ in 1..16 {
        advance_trade_turn(&r, &mut g, PlayerId(0));
    }
    g.world.era = Era::Medieval;
    assert_eq!(
        trade::remaining_turns(&g, g.trade_routes.get(id).unwrap()),
        16
    );
    for _ in 0..15 {
        advance_trade_turn(&r, &mut g, PlayerId(0));
    }
    assert!(g.trade_routes.contains(id));
    advance_trade_turn(&r, &mut g, PlayerId(0));
    assert!(!g.trade_routes.contains(id));
}

#[test]
fn district_gold_alone_receives_transport_multiplier() {
    let (mut r, mut g, _, b, u) = fixture(5);
    for i in 1..4 {
        g.board.get_mut(PlotId(i)).unwrap().terrain = Terrain::Coast;
    }
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert(TechnologyId::CelestialNavigation);
    configuration_fixture::neutral_government(&mut r, &mut g, PlayerId(0), [0, 0, 0, 2]);
    g.players.get_mut(PlayerId(0)).unwrap().policies.clear();
    g.world.era = Era::Renaissance;
    g.systems
        .environment
        .eras
        .entry(PlayerId(0))
        .or_default()
        .age = c6_sim::environment::Age::Dark;
    let id = start(&r, &mut g, u, b);
    g.cities.get_mut(b).unwrap().owner = PlayerId(1);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .policies
        .insert(PolicyKind::Caravansaries);
    let out = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    assert_eq!(out.gold, 800);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .policies
        .insert(PolicyKind::LettersOfMarque);
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).gold,
        400
    );
}

#[test]
fn market_economy_pays_the_origin_for_connected_destination_deposits() {
    use c6_sim::production::ConstructionStatus::Placed;

    let (mut rules, mut game, _, domestic, trader) = fixture(12);
    let (actor, neighbor) = (PlayerId(0), PlayerId(1));
    let destination_plot = PlotId(8);
    let destination = city(&mut game, neighbor, destination_plot);
    let snapshot = game.board.get(destination_plot).unwrap().clone();
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(destination_plot, snapshot);
    configuration_fixture::neutral_government(&mut rules, &mut game, actor, [0, 1, 0, 0]);
    let quote = |game: &Game, destination| {
        trade::preview(&rules, game, actor, trader, destination)
            .unwrap()
            .yields
    };

    let (diamonds, iron, bonus, unrelated) = (PlotId(5), PlotId(6), PlotId(7), PlotId(9));
    for (plot, resource, improvement) in [
        (
            diamonds,
            ResourceKind::Diamonds,
            Some(ImprovementKind::Mine),
        ),
        (iron, ResourceKind::Iron, None),
        (bonus, ResourceKind::Wheat, Some(ImprovementKind::Farm)),
        (
            unrelated,
            ResourceKind::Diamonds,
            Some(ImprovementKind::Mine),
        ),
    ] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(neighbor);
        tile.resource = Some(resource);
        tile.improvement = improvement.map(|kind| Improvement {
            kind,
            pillaged: false,
        });
        if plot != unrelated {
            game.cities
                .get_mut(destination)
                .unwrap()
                .territory
                .insert(plot);
        }
    }
    game.world.wonder_sites.insert(
        iron,
        WonderSite {
            city: destination,
            kind: WonderKind::Pyramids,
            layout: WonderLayout::SinglePlot,
            status: Placed,
            admitted_feature: None,
        },
    );
    let base_foreign = quote(&game, destination);
    let base_domestic = quote(&game, domestic);
    let player = game.players.get_mut(actor).unwrap();
    player.policies = [PolicyKind::MarketEconomy].into();
    player.civics.insert(CivicId::Capitalism);

    let bonus_yields = Yields {
        gold: 100,
        science: 200,
        culture: 200,
        ..Yields::ZERO
    };
    assert_eq!(quote(&game, domestic), base_domestic);
    assert_eq!(quote(&game, destination), base_foreign + bonus_yields);

    let reveal = rules.resources[ResourceKind::Iron]
        .reveal_technology
        .unwrap();
    game.players
        .get_mut(neighbor)
        .unwrap()
        .technologies
        .insert(reveal);
    let connected = base_foreign
        + bonus_yields
        + Yields {
            gold: 100,
            ..Yields::ZERO
        };
    assert_eq!(quote(&game, destination), connected);

    let id = start(&rules, &mut game, trader, destination);
    let yields =
        |game: &Game| trade::route_yields(&rules, game, game.trade_routes.get(id).unwrap());
    assert_eq!(yields(&game), connected);
    game.board
        .get_mut(diamonds)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(yields(&game), base_foreign + bonus_yields);
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .remove(&CivicId::Capitalism);
    assert_eq!(yields(&game), base_foreign);
}

#[test]
fn trade_route_policy_definitions_round_trip_and_reject_city_source_conditions() {
    use c6_sim::modifier::TradeRouteCondition;
    use c6_sim::modifier::recipient::{Modifier, TradeRouteModifier};

    let mut rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let card = rules.policies.get_mut(PolicyKind::MarketEconomy).unwrap();
    let serialized = serde_json::to_value(&card.modifiers).unwrap();
    assert_eq!(
        serde_json::from_value::<Vec<Modifier>>(serialized).unwrap(),
        card.modifiers,
    );
    let Some(Modifier::TradeRoute(TradeRouteModifier::OriginGoldPerResource {
        conditions, ..
    })) = card.modifiers.last_mut()
    else {
        panic!("Market Economy must declare its per-resource Gold as a Trade Route modifier");
    };
    *conditions = vec![TradeRouteCondition::DestinationIsSourceCity];
    let error = c6_sim::validation::validate_game(&rules, &game).unwrap_err();
    assert!(
        error.contains("policy \"market_economy\" modifier")
            && error.contains("invalid or unsupported recipient modifier"),
        "{error}"
    );
}

fn suzerain(g: &mut Game, identity: CityStateIdentity) -> PlayerId {
    let id = g.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        name: c6_sim::diplomacy::city_state_definition(identity)
            .name
            .into(),
        ..Default::default()
    });
    g.systems.diplomacy.city_states.insert(
        id,
        c6_sim::diplomacy::CityState {
            identity,
            category: c6_sim::diplomacy::CityStateCategory::Trade,
            quests: Default::default(),
        },
    );
    g.players.get_mut(PlayerId(0)).unwrap().envoys.insert(id, 3);
    id
}

#[test]
fn foreign_trading_posts_pay_gold_in_route_quotes_and_turn_settlement() {
    let (rules, mut game, origin, domestic, trader) = fixture(11);
    let (owner, other) = (PlayerId(0), PlayerId(1));
    let domestic_relay = city(&mut game, owner, PlotId(2));
    let foreign_relay = city(&mut game, other, PlotId(4));
    let destination_plot = PlotId(8);
    let destination = city(&mut game, other, destination_plot);
    let remembered = game.board.get(destination_plot).unwrap().clone();
    game.players
        .get_mut(owner)
        .unwrap()
        .known_plots
        .insert(destination_plot, remembered);
    let preview_gold = |game: &Game| {
        trade::preview(&rules, game, owner, trader, destination)
            .unwrap()
            .yields
            .gold
    };
    let base_gold = preview_gold(&game);
    trade::establish_post(&rules, &mut game, origin, owner);
    trade::establish_post(&rules, &mut game, domestic_relay, owner);
    trade::establish_post(&rules, &mut game, foreign_relay, other);
    assert_eq!(preview_gold(&game), base_gold);
    let mut baseline = game.clone();

    trade::establish_post(&rules, &mut game, foreign_relay, owner);
    assert_eq!(preview_gold(&game), base_gold + 100);
    trade::establish_post(&rules, &mut game, destination, owner);
    assert_eq!(preview_gold(&game), base_gold + 200);

    let settle_gold = |mut game: Game| {
        let preview = preview_gold(&game);
        let route = start(&rules, &mut game, trader, destination);
        let player = game.players.get_mut(owner).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        let opening_gold = player.gold.cents();
        let mut sim = Simulator {
            rules: Arc::new(rules.clone()),
            game,
        };
        let view = sim.player_view().unwrap();
        let observed = view.trade_routes().find(|view| view.id == route).unwrap();
        assert_eq!(observed.owned.unwrap().yields.gold, preview);
        for city in [origin, domestic_relay, domestic] {
            sim.execute(
                owner,
                EngineCommand::SetProduction {
                    city,
                    production: Production::Unit(UnitKind::Warrior.into()),
                },
            )
            .unwrap();
        }
        next_activation(&mut sim, owner);
        sim.game.players.get(owner).unwrap().gold.cents() - opening_gold
    };
    let baseline_gold = settle_gold(baseline.clone());
    assert_eq!(settle_gold(game.clone()) - baseline_gold, 200);

    suzerain(&mut game, CityStateIdentity::BandarBrunei);
    suzerain(&mut baseline, CityStateIdentity::BandarBrunei);
    assert_eq!(preview_gold(&game), base_gold + 400);
    game.systems.trade.trading_posts.remove(&destination);
    assert_eq!(preview_gold(&game), base_gold + 200);
    trade::establish_post(&rules, &mut game, destination, owner);
    assert_eq!(settle_gold(game) - settle_gold(baseline), 400);
}
#[test]
fn rome_earns_extra_gold_from_posts_in_its_own_cities() {
    let (rules, mut game, origin, destination, trader) = fixture(7);
    let (owner, other) = (PlayerId(0), PlayerId(1));
    let domestic = city(&mut game, owner, PlotId(2));
    let foreign = city(&mut game, other, PlotId(4));
    let preview_gold = |game: &Game| {
        trade::preview(&rules, game, owner, trader, destination)
            .unwrap()
            .yields
            .gold
    };
    let base_gold = preview_gold(&game);
    for post in [origin, domestic, foreign, destination] {
        assert!(trade::establish_post(&rules, &mut game, post, owner));
    }
    assert_eq!(preview_gold(&game) - base_gold, 100);

    let player = game.players.get_mut(owner).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
    player.leader = Some(LeaderKind::Trajan);
    let roman_gold = base_gold + 300;
    assert_eq!(preview_gold(&game), roman_gold);

    let before = c6_sim::query::city_yields(&rules, &game, origin).gold;
    let route = start(&rules, &mut game, trader, destination);
    let active_gold =
        |game: &Game| trade::route_yields(&rules, game, game.trade_routes.get(route).unwrap()).gold;
    assert_eq!(active_gold(&game), roman_gold);
    assert_eq!(
        c6_sim::query::city_yields(&rules, &game, origin).gold - before,
        roman_gold
    );

    c6_sim::engine::transfer_city(&rules, &mut game, domestic, other).unwrap();
    assert!(trade::has_post(&game, domestic, owner));
    assert_eq!(active_gold(&game), roman_gold);
}
#[test]
fn city_economy_collects_current_route_income_once() {
    let (r, mut g, a, b, u) = fixture(5);
    let before = c6_sim::query::city_yields(&r, &g, a);
    let id = start(&r, &mut g, u, b);
    let route = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    let after = c6_sim::query::city_yields(&r, &g, a);
    assert_eq!(after.food - before.food, route.food);
    assert_eq!(after.production - before.production, route.production);
}

#[test]
fn sankore_pays_live_trade_yields_to_the_correct_endpoints() {
    const WONDER: WonderKind = WonderKind::UniversityOfSankore;
    let (rules, mut game, origin, other_city, trader) = fixture(9);
    let (actor, neighbor) = (PlayerId(0), PlayerId(1));
    let (host_plot, campus_plot, wonder_plot) = (PlotId(4), PlotId(5), PlotId(6));
    let host = city(&mut game, actor, host_plot);
    let campus = game.districts.insert(District {
        city: host,
        kind: DistrictKind::Campus,
        plot: campus_plot,
        buildings: [BuildingKind::Library, BuildingKind::University].into(),
        ..Default::default()
    });
    let city = game.cities.get_mut(host).unwrap();
    city.districts.push(campus);
    city.territory.extend([campus_plot, wonder_plot]);
    game.board.get_mut(campus_plot).unwrap().district = Some(campus);
    game.board.get_mut(campus_plot).unwrap().owner = Some(actor);
    let site = game.board.get_mut(wonder_plot).unwrap();
    site.terrain = Terrain::Desert;
    site.owner = Some(actor);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Education);

    let order = Production::Wonder {
        kind: WONDER,
        plot: wonder_plot,
        layout: Default::default(),
    };
    c6_sim::production::select(&rules, &mut game, host, order.clone()).unwrap();
    let domestic_preview = trade::preview(&rules, &game, actor, trader, host)
        .unwrap()
        .yields;
    let domestic = start(&rules, &mut game, trader, host);
    assert_eq!(trade::incoming_yields(&rules, &game, host), Yields::ZERO);
    let cost = c6_sim::query::production_cost_in_city(&rules, &game, host, &order).unwrap();
    c6_sim::production::add(&rules, &mut game, host, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    assert!(rules.wonders[WONDER].effects.is_empty());
    let outgoing = |game: &Game, route| {
        trade::route_yields(&rules, game, game.trade_routes.get(route).unwrap())
    };
    assert_eq!(outgoing(&game, domestic), domestic_preview);
    assert_eq!(
        trade::incoming_yields(&rules, &game, host),
        Yields {
            science: 200,
            faith: 100,
            ..Yields::ZERO
        }
    );
    assert_eq!(trade::incoming_yields(&rules, &game, origin), Yields::ZERO);

    c6_sim::engine::transfer_city(&rules, &mut game, host, neighbor).unwrap();
    assert!(!game.trade_routes.contains(domestic));
    assert_eq!(game.world.wonders.get(&WONDER), Some(&host));
    assert_eq!(trade::incoming_yields(&rules, &game, host), Yields::ZERO);

    let remembered = game.board.get(host_plot).unwrap().clone();
    let player = game.players.get_mut(actor).unwrap();
    player.known_plots.insert(host_plot, remembered);
    player.visible.remove(&host_plot);
    player.visible.remove(&wonder_plot);
    game.units.get_mut(trader).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    let foreign_preview = trade::preview(&rules, &game, actor, trader, host).unwrap();
    assert!(foreign_preview.yields_complete);
    assert_eq!(
        foreign_preview.yields,
        Yields {
            gold: 400,
            science: 200,
            ..Yields::ZERO
        }
    );
    let foreign = start(&rules, &mut game, trader, host);
    assert_eq!(outgoing(&game, foreign), foreign_preview.yields);
    let foreign_incoming = Yields {
        gold: 100,
        science: 200,
        ..Yields::ZERO
    };
    assert_eq!(
        trade::incoming_yields(&rules, &game, host),
        foreign_incoming
    );
    assert_eq!(
        trade::incoming_yields(&rules, &game, other_city),
        Yields::ZERO
    );

    // The completed wonder stays active if its original prerequisite is pillaged.
    game.districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::University, true);
    assert_eq!(outgoing(&game, foreign), foreign_preview.yields);
    assert_eq!(
        trade::incoming_yields(&rules, &game, host),
        foreign_incoming
    );
    // Route queries stop paying before the deferred route cleanup runs.
    game.diplomacy.relation_mut(actor, neighbor).at_war = true;
    assert_eq!(outgoing(&game, foreign), Yields::ZERO);
    assert_eq!(trade::incoming_yields(&rules, &game, host), Yields::ZERO);

    game.diplomacy.relation_mut(actor, neighbor).at_war = false;
    trade::cancel(&mut game, foreign);
    game.units.get_mut(trader).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    let passing = start(&rules, &mut game, trader, other_city);
    assert!(
        game.trade_routes
            .get(passing)
            .unwrap()
            .path
            .contains(&host_plot)
    );
    assert_eq!(outgoing(&game, passing).science, 0);
    assert_eq!(
        trade::incoming_yields(&rules, &game, host),
        Yields {
            gold: 100,
            ..Yields::ZERO
        },
    );
}

#[test]
fn religious_community_pays_live_gold_on_international_routes_from_its_city() {
    let (rules, mut game, origin, domestic, trader) = fixture(8);
    let (actor, neighbor) = (PlayerId(0), PlayerId(1));
    let foreign_plot = PlotId(4);
    let foreign = city(&mut game, neighbor, foreign_plot);
    let remembered = game.board.get(foreign_plot).unwrap().clone();
    let player = game.players.get_mut(actor).unwrap();
    player.known_plots.insert(foreign_plot, remembered);
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Norway));
    player.leader = Some(LeaderKind::HaraldHardrada);
    let site_plot = PlotId(1);
    let site = game.districts.insert(District {
        city: origin,
        kind: DistrictKind::HolySite,
        plot: site_plot,
        buildings: [BuildingKind::Shrine, BuildingKind::StaveChurch].into(),
        ..Default::default()
    });
    let origin_city = game.cities.get_mut(origin).unwrap();
    origin_city.districts.push(site);
    origin_city.territory.insert(site_plot);
    let plot = game.board.get_mut(site_plot).unwrap();
    plot.district = Some(site);
    plot.owner = Some(actor);
    game.board.get_mut(PlotId(2)).unwrap().road = c6_sim::RouteTier::Railroad;
    c6_sim::city_economy::assign_citizens(&rules, &mut game, origin);

    let quote_gold = |game: &Game, destination| {
        trade::preview(&rules, game, actor, trader, destination)
            .unwrap()
            .yields
            .gold
    };
    let international_base = quote_gold(&game, foreign);
    let domestic_gold = quote_gold(&game, domestic);
    assert_eq!(international_base, 419);

    let faith = game.world.religions.insert(Religion {
        founder: neighbor,
        beliefs: [BeliefId::ReligiousCommunity].into(),
        ..Default::default()
    });
    game.players.get_mut(neighbor).unwrap().religion = Some(faith);
    let missionary = add_unit(&mut game, neighbor, UnitKind::Missionary, site_plot);
    let unit = game.units.get_mut(missionary).unwrap();
    unit.religion = Some(faith);
    unit.charges = 1;
    unit.religious_strength = 100;
    let spread = c6_sim::religion::Command::Spread {
        unit: missionary,
        city: origin,
    };
    c6_sim::religion::validate(&rules, &game, neighbor, &spread).unwrap();
    c6_sim::religion::apply(&rules, &mut game, neighbor, spread);
    assert_eq!(
        c6_sim::religion::majority(game.cities.get(origin).unwrap()),
        Some(faith)
    );
    assert_eq!(quote_gold(&game, domestic), domestic_gold);
    assert_eq!(quote_gold(&game, foreign), international_base + 600);

    let city_gold = |game: &Game| c6_sim::query::city_yields(&rules, game, origin).gold;
    let palace_gold = 500;
    assert_eq!(city_gold(&game), palace_gold);
    let route = start(&rules, &mut game, trader, foreign);
    let route_gold =
        |game: &Game| trade::route_yields(&rules, game, game.trade_routes.get(route).unwrap()).gold;
    assert_eq!(route_gold(&game), international_base + 600);
    assert_eq!(
        city_gold(&game),
        stock_city_gold_projection(palace_gold + route_gold(&game))
    );
    assert_eq!(c6_sim::religion::city_yields(&rules, &game, origin).gold, 0);

    let district = game.districts.get_mut(site).unwrap();
    district
        .buildings
        .set_pillaged(BuildingKind::StaveChurch, true);
    assert_eq!(route_gold(&game), international_base + 400);
    assert_eq!(
        city_gold(&game),
        stock_city_gold_projection(palace_gold + route_gold(&game))
    );
    assert_eq!(
        c6_sim::city_economy::specialist_yields(&rules, &game, origin).faith,
        200
    );

    game.districts.get_mut(site).unwrap().pillaged = true;
    c6_sim::city_economy::assign_citizens(&rules, &mut game, origin);
    assert_eq!(route_gold(&game), international_base);
    assert_eq!(
        c6_sim::city_economy::specialist_yields(&rules, &game, origin),
        Yields::ZERO
    );
    assert!(c6_sim::city_economy::citizen_tiles(&rules, &game, origin).is_empty());
    let workforce = game.cities.get(origin).unwrap().workforce.as_ref().unwrap();
    assert_eq!(workforce.unassigned, 1);
    let unemployed_gold = 50;
    assert_eq!(
        city_gold(&game),
        stock_city_gold_projection(palace_gold + route_gold(&game) + unemployed_gold)
    );

    let district = game.districts.get_mut(site).unwrap();
    district.pillaged = false;
    district
        .buildings
        .set_pillaged(BuildingKind::StaveChurch, false);
    c6_sim::city_economy::assign_citizens(&rules, &mut game, origin);
    assert_eq!(route_gold(&game), international_base + 600);
    assert_eq!(
        city_gold(&game),
        stock_city_gold_projection(palace_gold + route_gold(&game))
    );
}

fn stock_city_gold_projection(unscaled_gold: i32) -> i32 {
    // City Gold enters Q8 after local and route yields have been added together.
    let gold_q8 = unscaled_gold * 256 / 100;
    gold_q8 * 100 / 256
}

#[test]
fn reform_the_coinage_pays_live_gold_for_foreign_specialty_districts() {
    use c6_sim::environment::{Age, Dedication, PlayerEra};
    use c6_sim::modifier::recipient::{Modifier, TradeRouteInfrastructure, TradeRouteModifier};
    use c6_sim::production::ConstructionStatus::{Complete, Placed};

    let (rules, mut game, origin, domestic, trader) = fixture(12);
    let (actor, neighbor) = (PlayerId(0), PlayerId(1));
    let foreign_plot = PlotId(6);
    let foreign = city(&mut game, neighbor, foreign_plot);
    let remembered = game.board.get(foreign_plot).unwrap().clone();
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(foreign_plot, remembered);
    let player = game.players.get_mut(neighbor).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Russia));
    player.leader = Some(LeaderKind::Peter);

    game.board.get_mut(PlotId(2)).unwrap().road = c6_sim::RouteTier::Railroad;
    for (city, owner, plot, kind, construction, pillaged) in [
        (
            foreign,
            neighbor,
            3,
            DistrictKind::Encampment,
            Placed,
            false,
        ),
        (foreign, neighbor, 5, DistrictKind::Campus, Complete, false),
        (foreign, neighbor, 7, DistrictKind::Lavra, Complete, false),
        (
            foreign,
            neighbor,
            8,
            DistrictKind::TheaterSquare,
            Complete,
            true,
        ),
        (
            foreign,
            neighbor,
            9,
            DistrictKind::Aqueduct,
            Complete,
            false,
        ),
        (
            domestic,
            actor,
            10,
            DistrictKind::CommercialHub,
            Complete,
            false,
        ),
    ] {
        let plot = PlotId(plot);
        let district = game.districts.insert(District {
            city,
            plot,
            kind: kind.into(),
            construction,
            pillaged,
            ..Default::default()
        });
        let city = game.cities.get_mut(city).unwrap();
        city.districts.push(district);
        city.territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.district = Some(district);
    }

    let quote = |rules: &Ruleset, game: &Game, destination| {
        trade::preview(rules, game, actor, trader, destination)
            .unwrap()
            .yields
    };
    let base_foreign = quote(&rules, &game, foreign);
    let base_domestic = quote(&rules, &game, domestic);
    assert!(base_foreign.gold > 300);

    let dedication = Dedication::ReformTheCoinage;
    let golden = PlayerEra {
        age: Age::Golden,
        dedication: Some(dedication),
        dedications: [dedication].into(),
        ..Default::default()
    };
    game.systems
        .environment
        .eras
        .insert(neighbor, golden.clone());
    assert_eq!(quote(&rules, &game, foreign), base_foreign);
    game.systems.environment.eras.insert(actor, golden);
    let dedication_gold = 600;
    let expected = base_foreign
        + Yields {
            gold: dedication_gold,
            ..Yields::ZERO
        };
    for (age, foreign_yields) in [
        (Age::Normal, base_foreign),
        (Age::Golden, expected),
        (Age::Heroic, expected),
    ] {
        game.systems.environment.eras.get_mut(&actor).unwrap().age = age;
        assert_eq!(quote(&rules, &game, domestic), base_domestic);
        assert_eq!(quote(&rules, &game, foreign), foreign_yields);
    }

    let mut policy_rules = rules.clone();
    let mut policy_game = game.clone();
    configuration_fixture::neutral_government(
        &mut policy_rules,
        &mut policy_game,
        actor,
        [0, 1, 0, 0],
    );
    policy_game.players.get_mut(actor).unwrap().policies = [PolicyKind::Caravansaries].into();
    let policy_domestic = quote(&policy_rules, &policy_game, domestic).gold;
    let policy_foreign = quote(&policy_rules, &policy_game, foreign).gold;
    policy_rules
        .policies
        .get_mut(PolicyKind::Caravansaries)
        .unwrap()
        .modifiers
        .push(Modifier::TradeRoute(
            TradeRouteModifier::OriginGoldPerInfrastructure {
                conditions: vec![],
                infrastructure: TradeRouteInfrastructure::DestinationOperatingSpecialtyDistricts,
                gold: 125,
            },
        ));
    assert_eq!(
        quote(&policy_rules, &policy_game, domestic).gold,
        policy_domestic + 125
    );
    assert_eq!(
        quote(&policy_rules, &policy_game, foreign).gold,
        policy_foreign + 250
    );

    let city_gold = |game: &Game| c6_sim::query::city_yields(&rules, game, origin).gold;
    let local_gold = 500 + 50; // Palace and one unemployed citizen.
    assert_eq!(city_gold(&game), local_gold);
    let route = start(&rules, &mut game, trader, foreign);
    let route_yields =
        |game: &Game| trade::route_yields(&rules, game, game.trade_routes.get(route).unwrap());
    assert_eq!(route_yields(&game), expected);
    assert_eq!(
        city_gold(&game),
        stock_city_gold_projection(local_gold + expected.gold)
    );
    let lavra = game.board.get(PlotId(7)).unwrap().district.unwrap();
    game.districts.get_mut(lavra).unwrap().pillaged = true;
    assert_eq!(route_yields(&game).gold, expected.gold - 300);
    game.districts.get_mut(lavra).unwrap().pillaged = false;
    assert_eq!(route_yields(&game), expected);

    let settle = |mut game: Game, age| {
        game.systems.environment.eras.get_mut(&actor).unwrap().age = age;
        let player = game.players.get_mut(actor).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        let mut sim = Simulator {
            rules: Arc::new(rules.clone()),
            game,
        };
        for city in [origin, domestic] {
            sim.execute(
                actor,
                EngineCommand::SetProduction {
                    city,
                    production: Production::Unit(UnitKind::Warrior.into()),
                },
            )
            .unwrap();
        }
        next_activation(&mut sim, actor);
        sim.game.players.get(actor).unwrap().gold
    };
    let heroic_balance = settle(game.clone(), Age::Heroic);
    let mut expected_heroic_balance = settle(game, Age::Normal);
    expected_heroic_balance.add_cents(i64::from(dedication_gold));
    assert_eq!(heroic_balance, expected_heroic_balance);
}

#[test]
fn quick_medieval_routes_scale_base_and_era_turns_separately() {
    let (rules, mut game, _, destination, trader) = fixture(6);
    let actor = PlayerId(0);
    game.world.era = Era::Medieval;
    game.systems.environment.speed_percent = 67;
    for (_, player) in game.players.iter_mut() {
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    let quote = trade::preview(&rules, &game, actor, trader, destination).unwrap();
    assert_eq!(quote.path.len(), 6);
    // 13 base turns and 6 era turns, plus the first move on the command turn.
    assert_eq!(quote.duration, 20);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(
        actor,
        trade_order(Command::Establish {
            trader,
            destination,
        }),
    )
    .unwrap();
    let (_, launched) = sim.game.trade_routes.iter().next().unwrap();
    assert_eq!(quote.origin, launched.origin);
    assert_eq!(quote.destination, launched.destination);
    assert_eq!(quote.path, launched.path);
    assert_eq!(quote.path_domains, launched.path_domains);
    let start_turn = sim.game.turn;
    for offset in 1..20 {
        next_activation(&mut sim, actor);
        assert_eq!(sim.game.turn, start_turn + offset);
        assert!(trade::is_active_trader(&sim.game, trader));
    }
    assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(1));
    next_activation(&mut sim, actor);
    assert_eq!(sim.game.turn, start_turn + 20);
    assert!(!trade::is_active_trader(&sim.game, trader));
    let unit = sim.game.units.get(trader).unwrap();
    assert_eq!(unit.plot, PlotId(0));
    assert!(!unit.movement.is_empty());

    // The same checked route path at 50% speed leaves 15 turns after its launch move.
    let (rules, mut game, _, destination, trader) = fixture(5);
    game.systems.environment.speed_percent = 50;
    for (_, player) in game.players.iter_mut() {
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(
        actor,
        trade_order(Command::Establish {
            trader,
            destination,
        }),
    )
    .unwrap();
    let route = sim.game.trade_routes.ids().next().unwrap();
    assert_eq!(
        trade::remaining_turns(&sim.game, sim.game.trade_routes.get(route).unwrap()),
        15
    );
    for _ in 0..14 {
        advance_trade_turn(&sim.rules, &mut sim.game, actor);
    }
    assert!(sim.game.trade_routes.contains(route));
    advance_trade_turn(&sim.rules, &mut sim.game, actor);
    assert!(!sim.game.trade_routes.contains(route));
}

fn trade_order(order: Command) -> EngineCommand {
    EngineCommand::System(SystemCommand::Trade(order))
}

fn add_unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let unit = game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}
