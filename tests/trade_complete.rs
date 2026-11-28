use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use super::owner_activation::next_activation;
use c6_sim::{
    Command as EngineCommand, RouteTier, Simulator,
    content::stock_ruleset,
    hex::Board,
    ids::*,
    model::*,
    modifier::{
        Operation, RecipientCondition, RecipientKind, TradeRouteCondition, TradeRouteEndpoint,
        TradeRouteResourceClass, TradeRouteResourceConnection, TradeRouteResourceSelector, Value,
    },
    ordinary_content::{PolicyEffect, WonderEffect},
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    systems::{CaptureDisposition, PendingCapture, SystemCommand},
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
            p.civilization = "america".into();
            p.leader = "teddy_roosevelt".into();
            p.civics.insert("foreign_trade".into());
            p.met.insert(PlayerId(1 - id.0));
        }
        p.visible = g.board.ids().collect();
        p.discovered = (*p.visible).clone();
    }
    let a = city(&mut g, PlayerId(0), PlotId(0));
    let b = city(&mut g, PlayerId(0), PlotId(width - 1));
    let u = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: "trader".into(),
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
        player.civic_research.selected = Some("code_of_laws".into());
    }
    game.players.get_mut(other).unwrap().research.selected = Some("pottery".into());
    // Horseback Riding completes at the owner's next opening, after the launch step.
    let research_cost = c6_sim::research::full_cost(
        &rules,
        &game,
        c6_sim::research::ResearchKind::Technology,
        "horseback_riding",
    )
    .unwrap();
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.insert("animal_husbandry".into());
    player.technologies.insert("archery".into());
    player
        .research
        .investments
        .insert("horseback_riding".into(), research_cost - 1);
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
            technology: "horseback_riding".into(),
        },
    )
    .unwrap();
    for city in [origin, destination] {
        sim.execute(
            actor,
            EngineCommand::SetProduction {
                city,
                production: Production::Unit("warrior".into()),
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
    assert!(player.technologies.contains("horseback_riding"));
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
            tile.wonder = Some("golden_gate_bridge".into());
            game.world
                .wonders
                .insert("golden_gate_bridge".into(), origin);
            game.world.wonder_sites.insert(
                plot,
                WonderSite {
                    city: origin,
                    kind: "golden_gate_bridge".into(),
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
                .insert("celestial_navigation".into());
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
    rules.units.get_mut("warrior").unwrap().cost = 100_000;
    for (_, player) in game.players.iter_mut() {
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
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
                production: Production::Unit("warrior".into()),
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
fn trade_policy_embargo_recalls_major_traders_and_preserves_domestic_and_minor_routes() {
    use c6_sim::congress::{
        Agenda, Command as CongressCommand, Enactment, Resolution, Session, Side, Target,
    };

    let (rules, mut game, origin, domestic_destination, outgoing) = fixture_with_city_states(9, 1);
    let (actor, other) = (PlayerId(0), PlayerId(1));
    let foreign = city(&mut game, other, PlotId(3));
    let domestic_origin = city(&mut game, actor, PlotId(5));
    let (minor, _) = game
        .players
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::CityState)
        .unwrap();
    let minor_destination = city(&mut game, minor, PlotId(7));
    let incoming = add_unit(&mut game, other, "trader", PlotId(3));
    let domestic = add_unit(&mut game, actor, "trader", PlotId(5));
    let minor_trader = add_unit(&mut game, actor, "trader", PlotId(5));
    game.players.get_mut(actor).unwrap().met.insert(minor);
    game.players.get_mut(minor).unwrap().met.insert(actor);
    game.players
        .get_mut(actor)
        .unwrap()
        .modifiers
        .push(c6_sim::modifier::Modifier {
            target: c6_sim::modifier::Target::Player,
            condition: c6_sim::modifier::Condition::Always,
            effect: c6_sim::modifier::Effect::TradeCapacity(1),
        });
    for plot in [PlotId(1), PlotId(2)] {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    for (player, city) in [
        (actor, foreign),
        (other, origin),
        (actor, minor_destination),
    ] {
        let plot = game.cities.get(city).unwrap().plot;
        let remembered = game.board.get(plot).unwrap().clone();
        let state = game.players.get_mut(player).unwrap();
        state.known_plots.insert(plot, remembered);
        state.technologies.insert("celestial_navigation".into());
        state.research.selected = Some("pottery".into());
        state.civic_research.selected = Some("code_of_laws".into());
    }
    game.systems.congress.active.push(Enactment {
        resolution: Resolution::TradePolicy,
        side: Side::A,
        target: Target::Player(actor),
        expires: game.turn + 30,
    });
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    for (player, orders) in [
        (
            actor,
            &[
                (outgoing, foreign),
                (domestic, domestic_destination),
                (minor_trader, minor_destination),
            ][..],
        ),
        (other, &[(incoming, origin)][..]),
    ] {
        for &(trader, destination) in orders {
            sim.execute(
                player,
                trade_order(Command::Establish {
                    trader,
                    destination,
                }),
            )
            .unwrap();
        }
        for city in sim.game.players.get(player).unwrap().cities.clone() {
            sim.execute(
                player,
                EngineCommand::SetProduction {
                    city,
                    production: Production::Unit("warrior".into()),
                },
            )
            .unwrap();
        }
        sim.execute(player, EngineCommand::EndTurn).unwrap();
    }
    let domestic_route = trade::unit_route(&sim.game, domestic).unwrap();
    let minor_route = trade::unit_route(&sim.game, minor_trader).unwrap();
    let vote = EngineCommand::System(SystemCommand::Congress(CongressCommand::Vote {
        agenda: 0,
        side: Side::B,
        target: Target::Player(actor),
        votes: 1,
    }));
    sim.game.active_player = actor;
    sim.game.phase = c6_sim::model::Phase::WorldCongress(c6_sim::congress::VotingSession::Regular);
    sim.game.systems.congress.session = Some(Session {
        opened: sim.game.turn,
        participants: vec![actor, other],
        agenda: vec![Agenda {
            resolution: Resolution::TradePolicy,
            ballots: Default::default(),
        }],
    });
    assert_eq!(
        sim.execute(actor, vote.clone()).unwrap().next_player,
        Some(other)
    );
    for trader in [outgoing, incoming] {
        assert!(sim.game.units.get(trader).unwrap().embarked);
        assert!(trade::is_active_trader(&sim.game, trader));
    }
    let unit_count = sim.game.units.len();
    let moments = sim.game.systems.environment.historic_moments.clone();
    let mut replay =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    let mut already_embargoed = Simulator {
        rules: replay.rules.clone(),
        game: replay.game.clone(),
    };
    already_embargoed.game.systems.congress.active[0].side = Side::B;
    let before = already_embargoed
        .game
        .trade_routes
        .ids()
        .collect::<Vec<_>>();
    already_embargoed.execute(other, vote.clone()).unwrap();
    assert_eq!(
        already_embargoed
            .game
            .trade_routes
            .ids()
            .collect::<Vec<_>>(),
        before
    );
    sim.execute(other, vote.clone()).unwrap();
    replay.execute(other, vote).unwrap();

    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    assert_eq!(
        sim.game.trade_routes.ids().collect::<Vec<_>>(),
        [domestic_route, minor_route]
    );
    assert_eq!(sim.game.units.len(), unit_count);
    assert_eq!(
        sim.game.players.get(actor).unwrap().units,
        [outgoing, domestic, minor_trader]
    );
    assert_eq!(sim.game.players.get(other).unwrap().units, [incoming]);
    for (trader, home) in [(outgoing, origin), (incoming, foreign)] {
        let unit = sim.game.units.get(trader).unwrap();
        assert_eq!(unit.plot, sim.game.cities.get(home).unwrap().plot);
        assert!(!unit.embarked);
        if trader == incoming {
            assert!(unit.movement.is_empty());
        }
    }
    assert!(sim.game.systems.trade.trading_posts.is_empty());
    assert_eq!(sim.game.systems.environment.historic_moments, moments);
    assert_eq!(sim.game.active_player, actor);
    assert!(
        sim.execute(
            actor,
            trade_order(Command::Establish {
                trader: outgoing,
                destination: foreign
            })
        )
        .is_err()
    );
    trade::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert!(sim.game.trade_routes.contains(minor_route));
    sim.execute(
        actor,
        trade_order(Command::ChangeOrigin {
            trader: outgoing,
            city: domestic_origin,
        }),
    )
    .unwrap();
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
fn stock_coastal_city_uses_remaining_range_without_an_active_post() {
    let actor = PlayerId(0);
    for edges in [15, 16] {
        let (rules, mut game, origin, destination, _) = fixture(edges + 1);
        city(&mut game, PlayerId(1), PlotId(12));
        for x in 13..edges {
            game.board.get_mut(PlotId(x)).unwrap().terrain = Terrain::Coast;
        }
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert("celestial_navigation".into());
        assert_eq!(
            trade::find_path(&rules, &game, actor, origin, destination).is_some(),
            edges == 15
        );
    }
}

#[test]
fn stock_maritime_to_land_refill_uses_land_range() {
    let actor = PlayerId(0);
    for land_edges in [15, 16] {
        let (rules, mut game, origin, destination, _) = fixture(30 + land_edges + 1);
        let relay = city(&mut game, PlayerId(1), PlotId(30));
        for x in 1..30 {
            game.board.get_mut(PlotId(x)).unwrap().terrain = Terrain::Coast;
        }
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert("celestial_navigation".into());
        assert!(trade::find_path(&rules, &game, actor, origin, destination).is_none());
        trade::establish_post(&rules, &mut game, relay, actor);
        assert_eq!(
            trade::find_path(&rules, &game, actor, origin, destination).is_some(),
            land_edges == 15
        );
    }
}

#[test]
fn stock_hard_domain_switch_uses_the_remaining_edge_without_a_refill() {
    let actor = PlayerId(0);
    let (rules, mut game, origin, destination, _) = fixture(8);
    let harbor_city = city(&mut game, PlayerId(1), PlotId(5));
    for x in [2, 3, 4, 6] {
        game.board.get_mut(PlotId(x)).unwrap().terrain = Terrain::Coast;
    }
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("celestial_navigation".into());
    let harbor = game.districts.insert(District {
        city: harbor_city,
        kind: DistrictKind::Harbor,
        plot: PlotId(2),
        ..Default::default()
    });
    game.board.get_mut(PlotId(2)).unwrap().district = Some(harbor);
    assert!(trade::find_path(&rules, &game, actor, origin, destination).is_none());
    trade::establish_post(&rules, &mut game, harbor_city, actor);
    assert!(trade::find_path(&rules, &game, actor, origin, destination).is_some());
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
            .insert("celestial_navigation".into());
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
        .insert("celestial_navigation".into());
    assert_eq!(
        trade::find_path(&r, &g, PlayerId(0), a, b).unwrap().len(),
        20
    );
    g.board.get_mut(PlotId(10)).unwrap().terrain = Terrain::Ocean;
    assert!(trade::find_path(&r, &g, PlayerId(0), a, b).is_some());
    let mut authored = r.clone();
    authored.id = "authored_trade_ocean_fixture".into();
    assert!(trade::find_path(&authored, &g, PlayerId(0), a, b).is_none());
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("cartography".into());
    assert!(trade::find_path(&authored, &g, PlayerId(0), a, b).is_some());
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
        .unique_content
        .get_mut(DistrictKind::Seowon.as_str())
        .unwrap()
        .replaces = Some(DistrictKind::TheaterSquare.as_str().into());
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
fn authored_destination_district_yields_keep_operating_family_contributions() {
    let (mut rules, mut game, _, destination, trader) = fixture(5);
    rules.id = "authored_trade_districts".into();
    game.ruleset_id = rules.id.clone();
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
        .unique_content
        .get_mut(DistrictKind::Seowon.as_str())
        .unwrap()
        .replaces = Some(DistrictKind::TheaterSquare.as_str().into());
    let route_yields =
        |game: &Game| trade::route_yields(&rules, game, game.trade_routes.get(route).unwrap());
    let base = Yields {
        gold: 300,
        ..Yields::ZERO
    };
    assert_eq!(
        route_yields(&game),
        Yields {
            culture: 100,
            ..base
        }
    );
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(route_yields(&game), base);
}
#[test]
fn cancellation_returns_unit_without_creating_a_post() {
    let (r, mut g, a, b, u) = fixture(5);
    let id = start(&r, &mut g, u, b);
    trade::on_player_turn(&r, &mut g, PlayerId(0));
    trade::cancel(&mut g, id);
    assert!(g.units.contains(u));
    assert_eq!(g.units.get(u).unwrap().plot, g.cities.get(a).unwrap().plot);
    assert!(!trade::has_post(&g, b, PlayerId(0)));
    assert!(!trade::is_active_trader(&g, u));
}

#[test]
fn declaring_war_immediately_recalls_both_traders_to_their_origins() {
    use c6_sim::diplomacy::{self, CasusBelli};

    let (rules, mut game, origin, _, outgoing) = fixture(7);
    let (actor, other) = (PlayerId(0), PlayerId(1));
    let foreign = city(&mut game, other, PlotId(4));
    let incoming = add_unit(&mut game, other, "trader", PlotId(4));
    for plot in [PlotId(1), PlotId(2), PlotId(3)] {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    for (owner, trader, destination) in [(actor, outgoing, foreign), (other, incoming, origin)] {
        let plot = game.cities.get(destination).unwrap().plot;
        let remembered = game.board.get(plot).unwrap().clone();
        let player = game.players.get_mut(owner).unwrap();
        player.known_plots.insert(plot, remembered);
        player.technologies.insert("celestial_navigation".into());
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
        kind: "magnus".into(),
        city: Some(origin),
        established_turn: game.turn + 1,
        ..Governor::default()
    };
    game.players
        .get_mut(former_owner)
        .unwrap()
        .governors
        .push(governor);
    let city = game.cities.get_mut(origin).unwrap();
    city.governor = Some("magnus".into());
    city.worked_plots.insert(origin_plot);
    city.production = Some(Production::Unit("warrior".into()));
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

#[test]
fn active_snapshot_roundtrip_preserves_unit_path_progress() {
    let (r, mut g, _, b, u) = fixture(5);
    let route = start(&r, &mut g, u, b);
    for _ in 0..6 {
        advance_trade_turn(&r, &mut g, PlayerId(0));
    }
    let mut restored: Game = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    trade::validate_state(&restored).unwrap();
    for _ in 0..17 {
        advance_trade_turn(&r, &mut restored, PlayerId(0));
        advance_trade_turn(&r, &mut g, PlayerId(0));
    }
    assert!(!restored.trade_routes.contains(route));
    assert_eq!(
        serde_json::to_value(restored).unwrap(),
        serde_json::to_value(g).unwrap()
    );
}
#[test]
fn plunder_uses_current_trader_position_and_destroys_that_unit() {
    let (r, mut g, a, b, u) = fixture(5);
    let id = start(&r, &mut g, u, b);
    let raider = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "warrior".into(),
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    assert!(trade::validate_plunder(&r, &g, PlayerId(1), raider, id).is_err());
    g.units.get_mut(raider).unwrap().plot = PlotId(1);
    trade::validate_plunder(&r, &g, PlayerId(1), raider, id).unwrap();
    let gold = g.players.get(PlayerId(1)).unwrap().gold.cents();
    let score = g.players.get(PlayerId(1)).unwrap().era_score;
    let exp = g.units.get(raider).unwrap().experience;
    let events = trade::plunder(&r, &mut g, PlayerId(1), raider, id);
    assert_eq!(events, ["Trade route plundered for 50 Gold"]);
    assert_eq!(
        g.players.get(PlayerId(1)).unwrap().gold.cents() - gold,
        5000
    );
    assert_eq!(g.players.get(PlayerId(1)).unwrap().era_score, score);
    assert_eq!(g.units.get(raider).unwrap().experience, exp);
    for endpoint in [a, b] {
        assert!(!trade::has_post(&g, endpoint, PlayerId(0)));
    }
    assert!(!g.units.contains(u));
    assert!(!g.trade_routes.contains(id));
    assert_eq!(
        g.units.get(raider).unwrap().movement,
        c6_sim::MovementPoints::from_whole(0)
    );
}

#[test]
fn plunder_uses_live_endpoint_yields_and_rounds_before_the_reward_modifier() {
    let (mut rules, mut game, _, destination, trader) = fixture(5);
    let (owner, actor) = (PlayerId(0), PlayerId(1));
    let route = start(&rules, &mut game, trader, destination);
    let raider = add_unit(&mut game, actor, "warrior", PlotId(1));
    game.diplomacy.relation_mut(owner, actor).at_war = true;
    configuration_fixture::neutral_government(&mut rules, &mut game, actor, [0, 0, 0, 1]);
    let player = game.players.get_mut(actor).unwrap();
    player.civics.insert("military_training".into());
    player.policies.clear();
    player.policies.insert("raid".into());
    rules.policies.get_mut("raid").unwrap().effects =
        vec![PolicyEffect::TradePlunderYieldPercent(25)];
    let before = player.gold.cents();

    // These live changes increase the route's origin yields and add destination yields.
    let campus = game.districts.insert(District {
        city: destination,
        kind: DistrictKind::Campus,
        plot: PlotId(3),
        ..Default::default()
    });
    game.cities
        .get_mut(destination)
        .unwrap()
        .districts
        .push(campus);
    let definition = rules.wonders.get_mut("alhambra").unwrap();
    definition.effects = vec![WonderEffect::CityTradeIncoming(Yields {
        gold: 50,
        faith: 257,
        ..Yields::ZERO
    })];
    definition.modifier_rules.clear();
    game.world.wonders.insert("alhambra".into(), destination);
    let origin = game.trade_routes.get(route).unwrap().origin;
    let center = game.cities.get(origin).unwrap().districts[0];
    game.districts
        .get_mut(center)
        .unwrap()
        .buildings
        .install("monument".into());
    rules.buildings.get_mut("monument").unwrap().effects.push(
        c6_sim::ordinary_content::BuildingEffect::OriginTradeYields {
            scope: c6_sim::ordinary_content::TradeScope::Domestic,
            yields: Yields {
                gold: 163,
                ..Yields::ZERO
            },
        },
    );
    game.world.era = Era::Future;

    for (speed, expected) in [
        (GameSpeed::Online, 82),
        (GameSpeed::Quick, 98),
        (GameSpeed::Standard, 165),
        (GameSpeed::Epic, 248),
        (GameSpeed::Marathon, 497),
    ] {
        let mut trial = game.clone();
        trial.systems.environment.speed_percent = speed.percent();
        let events = trade::plunder(&rules, &mut trial, actor, raider, route);
        assert_eq!(
            events,
            [format!("Trade route plundered for {expected} Gold")]
        );
        assert_eq!(
            trial.players.get(actor).unwrap().gold.cents() - before,
            expected * 100
        );
    }

    for player in [owner, actor] {
        game.players.get_mut(player).unwrap().government_phase =
            c6_sim::government::GovernmentPhase::Anarchy {
                remaining_owner_settlements: 1,
            };
    }
    assert_eq!(
        trade::route_yields(&rules, &game, game.trade_routes.get(route).unwrap()).gold,
        0
    );
    assert_eq!(
        trade::incoming_yields(&rules, &game, destination),
        Yields::ZERO
    );
    let events = trade::plunder(&rules, &mut game, actor, raider, route);
    assert_eq!(events, ["Trade route plundered for 132 Gold"]);
    assert_eq!(
        game.players.get(actor).unwrap().gold.cents() - before,
        13_200
    );
}

#[test]
fn plunder_keeps_live_origin_transport_yields_and_excludes_transit_income() {
    let (rules, mut game, _, _, trader) = fixture(6);
    let (owner, actor) = (PlayerId(0), PlayerId(1));
    let recipient = game.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().met.insert(recipient);
    let transit = city(&mut game, recipient, PlotId(3));
    let destination_plot = PlotId(4);
    let destination = city(&mut game, recipient, destination_plot);
    let remembered = game.board.get(destination_plot).unwrap().clone();
    game.players
        .get_mut(owner)
        .unwrap()
        .known_plots
        .insert(destination_plot, remembered);
    let route = start(&rules, &mut game, trader, destination);
    let plot = game.units.get(trader).unwrap().plot;
    let raider = add_unit(&mut game, actor, "warrior", plot);
    game.diplomacy.relation_mut(owner, actor).at_war = true;

    // The Railroad scores two points across five path plots for a 1.19 Gold
    // bonus. The post adds 1 Gold and the host cities each earn transit Gold.
    game.board.get_mut(PlotId(2)).unwrap().road = RouteTier::Railroad;
    assert!(trade::establish_post(&rules, &mut game, transit, owner));
    assert_eq!(
        trade::route_yields(&rules, &game, game.trade_routes.get(route).unwrap()).gold,
        519
    );
    assert_eq!(trade::incoming_yields(&rules, &game, transit).gold, 100);
    assert_eq!(trade::incoming_yields(&rules, &game, destination).gold, 100);
    let events = trade::plunder(&rules, &mut game, actor, raider, route);
    assert_eq!(events, ["Trade route plundered for 51 Gold"]);
    assert!(trade::has_post(&game, transit, owner));
    assert!(!trade::has_post(&game, destination, owner));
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
        (false, "mandekalu_cavalry", "warrior"),
        (true, "bireme", "galley"),
    ] {
        let (rules, mut game, _, destination, trader) = fixture(8);
        if sea {
            game.players
                .get_mut(owner)
                .unwrap()
                .technologies
                .insert("celestial_navigation".into());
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
fn golden_gate_plunder_uses_raw_water_immunity_for_land_and_sea_attackers() {
    let owner = PlayerId(0);
    let actor = PlayerId(1);
    let (rules, mut game, origin, destination, trader) = fixture(7);
    let plot = PlotId(3);
    let mut board = Board::new(
        7,
        2,
        false,
        Plot {
            terrain: Terrain::Mountain,
            ..Default::default()
        },
    );
    for id in game.board.ids() {
        *board.get_mut(id).unwrap() = game.board.get(id).unwrap().clone();
    }
    let adjacent_water = board
        .neighbors(plot)
        .into_iter()
        .find(|id| id.0 >= 7)
        .unwrap();
    board.get_mut(adjacent_water).unwrap().terrain = Terrain::Coast;
    game.board = board;
    let tile = game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Coast;
    tile.wonder = Some("golden_gate_bridge".into());
    game.world
        .wonders
        .insert("golden_gate_bridge".into(), origin);
    game.world.wonder_sites.insert(
        plot,
        WonderSite {
            city: origin,
            kind: "golden_gate_bridge".into(),
            layout: WonderLayout::Bridge { axis: 0 },
            status: c6_sim::production::ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
    assert!(c6_sim::bridges::deck(&rules, &game, plot));
    let route = start(&rules, &mut game, trader, destination);
    for _ in 0..2 {
        trade::on_player_turn(&rules, &mut game, owner);
    }
    let unit = game.units.get(trader).unwrap();
    assert_eq!(unit.plot, plot);
    assert!(!unit.embarked);
    assert_eq!(
        game.trade_routes.get(route).unwrap().domain_at(&game, 3),
        trade::RouteDomain::Land
    );
    let warrior = add_unit(&mut game, actor, "warrior", plot);
    let ship = add_unit(&mut game, actor, "viking_longship", plot);
    add_unit(&mut game, owner, "mandekalu_cavalry", PlotId(1));
    game.diplomacy.relation_mut(owner, actor).at_war = true;
    game.active_player = actor;
    game.systems
        .culture
        .people_effects
        .empire
        .entry(actor)
        .or_default()
        .insert(c6_sim::culture::EmpireBonusKind::SeaPlunder, 110);
    assert!(!c6_sim::civilization::complete::trader_protected(
        &rules, &game, trader
    ));
    let rules = Arc::new(rules);
    let mut adjacent = Simulator {
        rules: Arc::clone(&rules),
        game: game.clone(),
    };
    adjacent.game.units.get_mut(ship).unwrap().plot = adjacent_water;
    adjacent
        .game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(adjacent_water);
    let order = plunder_order(ship, route);
    assert!(!adjacent.player_view().unwrap().allows(&order).unwrap());
    assert!(adjacent.execute(actor, order).is_err());

    for attacker in [warrior, ship] {
        let order = plunder_order(attacker, route);
        let mut protected = Simulator {
            rules: Arc::clone(&rules),
            game: game.clone(),
        };
        add_unit(&mut protected.game, owner, "bireme", adjacent_water);
        assert!(c6_sim::civilization::complete::trader_protected(
            &rules,
            &protected.game,
            trader
        ));
        let view = protected.player_view().unwrap();
        assert!(view.allows(&order).unwrap());
        assert!(view.tactical_options(attacker).iter().any(|family| {
            family.choices.contains(&order)
                && matches!(
                    family.availability,
                    c6_sim::action_space::Availability::Conditional { .. }
                )
        }));
        assert!(protected.execute(actor, order.clone()).is_err());
        assert!(protected.game.units.contains(trader));

        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game: game.clone(),
        };
        suzerain(&mut sim.game, "mogadishu");
        assert!(sim.player_view().unwrap().allows(&order).unwrap());
        assert!(sim.execute(actor, order.clone()).is_err());
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game: game.clone(),
        };
        let before = sim.game.players.get(actor).unwrap().gold.cents();
        assert!(sim.player_view().unwrap().allows(&order).unwrap());
        sim.execute(actor, order).unwrap();
        let expected = if attacker == ship { 10_500 } else { 5_000 };
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents() - before,
            expected
        );
        assert!(!sim.game.units.contains(trader));
    }
}

#[test]
fn ordinary_plunder_requires_the_same_plot_even_for_a_longship() {
    let owner = PlayerId(0);
    let actor = PlayerId(1);
    let (mut rules, mut game, _, destination, trader) = fixture(6);
    game.players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("celestial_navigation".into());
    for i in 1..5 {
        game.board.get_mut(PlotId(i)).unwrap().terrain = Terrain::Coast;
    }
    let route = start(&rules, &mut game, trader, destination);
    for _ in 1..10 {
        trade::on_player_turn(&rules, &mut game, owner);
    }
    assert_eq!(game.units.get(trader).unwrap().plot, PlotId(0));
    let longship = add_unit(&mut game, actor, "viking_longship", PlotId(1));
    let aircraft = add_unit(&mut game, actor, "fighter", PlotId(0));
    let embarked = add_unit(&mut game, actor, "warrior", PlotId(1));
    game.units.get_mut(embarked).unwrap().embarked = true;
    let robot = add_unit(&mut game, actor, "giant_death_robot", PlotId(1));
    let robot_unit = game.units.get_mut(robot).unwrap();
    robot_unit.embarked = true;
    robot_unit.attacks_remaining = 0;
    let definition = rules.units.get_mut("giant_death_robot").unwrap();
    definition.melee = 0;
    assert!(definition.ranged > 0);
    game.diplomacy.relation_mut(owner, actor).at_war = true;
    game.active_player = actor;
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    for unit in [longship, aircraft] {
        let order = plunder_order(unit, route);
        assert!(!sim.player_view().unwrap().allows(&order).unwrap());
        assert!(sim.execute(actor, order).is_err());
    }

    trade::on_player_turn(&sim.rules, &mut sim.game, owner);
    assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(1));
    sim.game.units.get_mut(longship).unwrap().plot = PlotId(2);
    for unit in [longship, embarked] {
        let order = plunder_order(unit, route);
        assert!(!sim.player_view().unwrap().allows(&order).unwrap());
        assert!(sim.execute(actor, order).is_err());
    }
    let order = plunder_order(robot, route);
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    sim.execute(actor, order).unwrap();
    assert!(!sim.game.units.contains(trader));
}

#[test]
fn ordinary_plunder_sweeps_enemy_traders_in_plot_entry_order() {
    let (rules, mut game, _, destination, first) = fixture(6);
    let (owner, actor) = (PlayerId(0), PlayerId(1));
    let plot = PlotId(1);
    let entry = add_unit(&mut game, owner, "trader", plot);
    let first_route = start(&rules, &mut game, first, destination);
    assert_eq!(game.units.get(first).unwrap().plot, plot);
    let later = add_unit(&mut game, owner, "trader", plot);
    let mut route = game.trade_routes.get(first_route).unwrap().clone();
    let mut add_route = |trader, endpoint, district: DistrictKind| {
        let mut itinerary = route.clone();
        let destination = city(&mut game, owner, PlotId(endpoint));
        let district = game.districts.insert(District {
            city: destination,
            kind: district,
            ..Default::default()
        });
        game.cities
            .get_mut(destination)
            .unwrap()
            .districts
            .push(district);
        itinerary.destination = destination;
        itinerary.trader = trader;
        itinerary.path.truncate(endpoint as usize + 1);
        itinerary.path_domains.truncate(itinerary.path.len());
        game.trade_routes.insert(itinerary)
    };
    let later_route = add_route(later, 4, DistrictKind::GovernmentPlaza);
    let entry_route = add_route(entry, 3, DistrictKind::Campus);

    let immune_owner = game.players.insert(Player {
        kind: PlayerKind::Major,
        alive: true,
        ..Default::default()
    });
    let protected = add_unit(&mut game, immune_owner, "trader", plot);
    route.owner = immune_owner;
    route.trader = protected;
    let protected_route = game.trade_routes.insert(route);
    let era = game
        .systems
        .environment
        .eras
        .entry(immune_owner)
        .or_default();
    era.age = c6_sim::environment::Age::Golden;
    era.dedications
        .insert(c6_sim::environment::Dedication::ReformTheCoinage);

    let idle = add_unit(&mut game, owner, "trader", plot);
    let raider = add_unit(&mut game, actor, "warrior", plot);
    for enemy in [owner, immune_owner] {
        game.diplomacy.relation_mut(enemy, actor).at_war = true;
    }
    game.active_player = actor;
    game.systems
        .culture
        .people_effects
        .empire
        .entry(actor)
        .or_default()
        .insert(c6_sim::culture::EmpireBonusKind::SeaPlunder, 110);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };

    let view = sim.player_view().unwrap();
    let options = view.tactical_options(raider);
    assert_eq!(
        [first_route, entry_route, later_route, protected_route]
            .into_iter()
            .filter(|&id| options
                .iter()
                .any(|family| family.choices.contains(&plunder_order(raider, id))))
            .count(),
        1
    );
    let order = plunder_order(raider, protected_route);
    assert!(view.allows(&order).unwrap());
    // A direct engine order still works with no visible Trader.
    sim.game.players.get_mut(actor).unwrap().visible.clear();
    assert!(!sim.player_view().unwrap().allows(&order).unwrap());
    let report = sim.execute(actor, order).unwrap();
    assert!(report.events.starts_with(&[
        "Trade route plundered for 60 Gold".into(),
        "Trade route plundered for 50 Gold".into(),
        "Trade route plundered for 80 Gold".into(),
    ]));
    for (trader, route) in [
        (first, first_route),
        (entry, entry_route),
        (later, later_route),
    ] {
        assert!(!sim.game.units.contains(trader));
        assert!(!sim.game.trade_routes.contains(route));
    }
    assert!(sim.game.units.contains(protected));
    assert!(sim.game.units.contains(idle));
    assert!(sim.game.trade_routes.contains(protected_route));
    assert!(sim.game.units.get(raider).unwrap().movement.is_empty());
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
fn delayed_foreign_route_uses_its_saved_launch_turn_and_establishes_owner_posts_on_return() {
    let (rules, mut game, origin, _, trader) = fixture(6);
    let (owner, host) = (PlayerId(0), PlayerId(1));
    let destination_plot = PlotId(4);
    let destination = city(&mut game, host, destination_plot);
    let remembered = game.board.get(destination_plot).unwrap().clone();
    game.players
        .get_mut(owner)
        .unwrap()
        .known_plots
        .insert(destination_plot, remembered);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let start_turn = sim.game.turn;
    let orders = trade_order(Command::Establish {
        trader,
        destination,
    });
    assert_eq!(
        trade::preview(&sim.rules, &sim.game, owner, trader, destination)
            .unwrap()
            .duration,
        24
    );
    sim.execute(owner, orders).unwrap();
    let route_id = trade::unit_route(&sim.game, trader).unwrap();
    for _ in 0..4 {
        next_activation(&mut sim, owner);
    }
    let route = sim.game.trade_routes.get(route_id).unwrap();
    assert_eq!(route.started_turn, Some(start_turn));
    assert_eq!(route.elapsed_turns, 4);
    assert_eq!(sim.game.units.get(trader).unwrap().plot, destination_plot);
    for endpoint in [origin, destination] {
        assert!(!trade::has_post(&sim.game, endpoint, owner));
    }

    let mut interrupted = sim.game.clone();
    trade::cancel(&mut interrupted, route_id);
    assert!(!interrupted.trade_routes.contains(route_id));
    for endpoint in [origin, destination] {
        assert!(!trade::has_post(&interrupted, endpoint, owner));
    }

    // Resume after a gap in movement. The fourth close is the first return
    // and reaches the 20-turn Ancient deadline with only eight steps taken.
    sim.game.turn = start_turn + 17;
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(replay.snapshot_json().unwrap(), snapshot);
    let remaining = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .trade_routes()
            .find(|route| route.id == route_id)
            .unwrap()
            .owned
            .unwrap()
            .remaining_turns
    };
    for moves in (1..=4).rev() {
        assert_eq!(remaining(&sim), moves);
        next_activation(&mut sim, owner);
        next_activation(&mut replay, owner);
        assert_eq!(
            sim.snapshot_json().unwrap(),
            replay.snapshot_json().unwrap()
        );
    }
    assert_eq!(sim.game.turn, start_turn + 21);
    assert!(!sim.game.trade_routes.contains(route_id));
    assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(0));
    for endpoint in [origin, destination] {
        assert!(trade::has_post(&sim.game, endpoint, owner));
        assert!(!trade::has_post(&sim.game, endpoint, host));
    }
}

#[test]
fn foreign_views_never_include_an_itinerary() {
    let (rules, mut game, origin, destination, trader) = fixture(5);
    let route = start(&rules, &mut game, trader, destination);
    let (owner, other) = (PlayerId(0), PlayerId(1));
    trade::establish_post(&rules, &mut game, destination, owner);
    trade::establish_post(&rules, &mut game, origin, other);
    game.active_player = other;
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let view = sim.player_view().unwrap();
    let foreign = view.trade_routes().collect::<Vec<_>>();
    assert_eq!(foreign.len(), 1);
    let sighting = &foreign[0];
    assert_eq!(
        (sighting.id, sighting.owner, sighting.trader, sighting.plot),
        (route, owner, trader, PlotId(1))
    );
    assert!(sighting.owned.is_none());
    assert!(view.trading_posts().eq([origin]));

    sim.game.players.get_mut(other).unwrap().visible.clear();
    assert!(sim.player_view().unwrap().trade_routes().next().is_none());

    sim.game.active_player = owner;
    let view = sim.player_view().unwrap();
    let owned = view.trade_routes().next().unwrap().owned.unwrap();
    assert_eq!((owned.origin, owned.destination), (origin, destination));
    assert_eq!(
        owned.path,
        &[PlotId(0), PlotId(1), PlotId(2), PlotId(3), PlotId(4)]
    );
    assert_eq!(owned.path_domains, [trade::RouteDomain::Land; 5]);
    assert!(!owned.returning);
    assert_eq!(owned.remaining_turns, 23);
    assert!(view.trading_posts().eq([destination]));
}
#[test]
fn sea_plunder_bonus_and_reform_immunity_affect_route_action() {
    let (r, mut g, _, b, u) = fixture(5);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("celestial_navigation".into());
    for i in 1..4 {
        g.board.get_mut(PlotId(i)).unwrap().terrain = Terrain::Coast;
    }
    let id = start(&r, &mut g, u, b);
    let ship = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "galley".into(),
        plot: PlotId(1),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(3),
        ..Default::default()
    });
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let era = g.systems.environment.eras.entry(PlayerId(0)).or_default();
    era.age = c6_sim::environment::Age::Golden;
    era.dedication = Some(c6_sim::environment::Dedication::ReformTheCoinage);
    era.dedications
        .insert(c6_sim::environment::Dedication::ReformTheCoinage);
    assert!(trade::validate_plunder(&r, &g, PlayerId(1), ship, id).is_err());
    g.systems
        .environment
        .eras
        .get_mut(&PlayerId(0))
        .unwrap()
        .age = c6_sim::environment::Age::Normal;
    g.systems
        .culture
        .people_effects
        .empire
        .entry(PlayerId(1))
        .or_default()
        .insert(c6_sim::culture::EmpireBonusKind::SeaPlunder, 110);
    trade::validate_plunder(&r, &g, PlayerId(1), ship, id).unwrap();
    let actor = PlayerId(1);
    g.active_player = actor;
    let raider = g.units.get_mut(ship).unwrap();
    raider.standing_order = StandingOrder::Sleep;
    raider.fortified = true;
    raider.fortified_turns = 2;
    let before = g.players.get(actor).unwrap().gold.cents();
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let order = plunder_order(ship, id);
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    let mut extreme = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    extreme
        .game
        .systems
        .culture
        .people_effects
        .empire
        .get_mut(&actor)
        .unwrap()
        .insert(c6_sim::culture::EmpireBonusKind::SeaPlunder, i32::MAX);
    extreme
        .game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(500);
    extreme.validate(actor, &order).unwrap();
    let extreme_report = extreme.execute(actor, order.clone()).unwrap();
    assert_eq!(
        extreme.game.players.get(actor).unwrap().gold,
        Treasury::from_stock_q8(i32::MAX)
    );
    assert_eq!(
        extreme_report.events[0],
        "Trade route plundered for 21474836 Gold"
    );

    let report = sim.execute(actor, order.clone()).unwrap();
    assert!(report.events.starts_with(&[
        "Trade route plundered for 105 Gold".into(),
        "tactical action completed".into(),
    ]));
    assert!(report.movement.is_none());
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents() - before,
        10_500
    );
    assert!(!sim.game.units.contains(u));
    assert!(
        !sim.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .units
            .contains(&u)
    );
    assert!(!sim.game.trade_routes.contains(id));
    let raider = sim.game.units.get(ship).unwrap();
    assert_eq!(raider.movement, c6_sim::MovementPoints::ZERO);
    assert_eq!(raider.activity, UnitActivity::Active);
    assert_eq!(raider.standing_order, StandingOrder::None);
    assert!(!raider.fortified);
    assert_eq!(raider.fortified_turns, 0);
    assert!(sim.execute(actor, order).is_err());
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents() - before,
        10_500
    );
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
        .insert("celestial_navigation".into());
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
        .insert("caravansaries".into());
    let out = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    assert_eq!(out.gold, 800);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .policies
        .insert("letters_of_marque".into());
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).gold,
        400
    );
}
#[test]
fn malformed_snapshot_cannot_detach_trader_from_route() {
    let (r, mut g, _, b, u) = fixture(5);
    let route = start(&r, &mut g, u, b);
    let mut future = g.clone();
    future.trade_routes.get_mut(route).unwrap().started_turn = Some(future.turn + 1);
    assert!(trade::validate_state(&future).is_err());
    g.units.get_mut(u).unwrap().plot = PlotId(2);
    assert!(trade::validate_state(&g).is_err());
}

#[test]
fn legacy_route_without_a_launch_turn_still_finishes_from_movement_progress() {
    let (rules, mut game, _, destination, trader) = fixture(5);
    let owner = PlayerId(0);
    let id = start(&rules, &mut game, trader, destination);
    game.trade_routes.get_mut(id).unwrap().started_turn = None;
    let mut game: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
    trade::validate_state(&game).unwrap();
    assert_eq!(game.trade_routes.get(id).unwrap().started_turn, None);
    let turn = game.turn;
    for _ in 1..23 {
        trade::on_player_turn(&rules, &mut game, owner);
    }
    assert!(game.trade_routes.contains(id));
    trade::on_player_turn(&rules, &mut game, owner);
    assert!(!game.trade_routes.contains(id));
    assert_eq!(game.turn, turn);
}
#[test]
fn captured_origin_recalls_to_another_city_and_preserves_its_posts() {
    let (r, mut g, a, b, u) = fixture(5);
    let id = start(&r, &mut g, u, b);
    trade::establish_post(&r, &mut g, a, PlayerId(0));
    trade::on_player_turn(&r, &mut g, PlayerId(0));
    trade::city_owner_changed(&mut g, a);
    g.cities.get_mut(a).unwrap().owner = PlayerId(1);
    assert!(!g.trade_routes.contains(id));
    assert_eq!(g.units.get(u).unwrap().plot, g.cities.get(b).unwrap().plot);
    assert!(trade::has_post(&g, a, PlayerId(0)));
}

#[test]
fn stock_recall_from_lost_origin_uses_nearest_city_in_roster_order() {
    let (rules, mut game, origin, destination, trader) = fixture(11);
    let owner = PlayerId(0);
    let left = city(&mut game, owner, PlotId(3));
    let right = city(&mut game, owner, PlotId(5));
    let idle = add_unit(&mut game, owner, "trader", PlotId(0));
    let roster = &mut game.players.get_mut(owner).unwrap().cities;
    assert_eq!(roster, &[origin, destination, left, right]);
    roster.swap(2, 3);

    let route = start(&rules, &mut game, trader, destination);
    for _ in 0..3 {
        advance_trade_turn(&rules, &mut game, owner);
    }
    assert_eq!(game.units.get(trader).unwrap().plot, PlotId(4));
    c6_sim::engine::transfer_city(&rules, &mut game, origin, PlayerId(1)).unwrap();

    assert!(!game.trade_routes.contains(route));
    assert_eq!(game.units.get(trader).unwrap().plot, PlotId(5));
    assert!(game.units.get(trader).unwrap().movement.is_empty());
    assert_eq!(game.units.get(idle).unwrap().plot, PlotId(3));
    assert!(game.units.get(idle).unwrap().movement.is_empty());
    assert_eq!(game.players.get(owner).unwrap().units, [trader, idle]);
    assert!(game.systems.trade.trading_posts.is_empty());
    trade::validate_state(&game).unwrap();
}

#[test]
fn stock_recall_without_relocation_preserves_trader_state() {
    let (rules, mut game, origin, destination, trader) = fixture(3);
    let owner = PlayerId(0);
    c6_sim::engine::transfer_city(&rules, &mut game, destination, PlayerId(1)).unwrap();
    let plot = game.cities.get(destination).unwrap().plot;
    let remembered = game.board.get(plot).unwrap().clone();
    game.players
        .get_mut(owner)
        .unwrap()
        .known_plots
        .insert(plot, remembered);
    let route = start(&rules, &mut game, trader, destination);
    let no_home = game.clone();
    for _ in 0..3 {
        advance_trade_turn(&rules, &mut game, owner);
    }
    assert_eq!(game.units.get(trader).unwrap().plot, PlotId(0));
    assert_eq!(no_home.units.get(trader).unwrap().plot, PlotId(1));
    for (mut game, loses_origin) in [(game, false), (no_home, true)] {
        let unit = game.units.get_mut(trader).unwrap();
        unit.movement = c6_sim::MovementPoints::from_whole(1);
        unit.standing_order = StandingOrder::Hold;
        let before = serde_json::to_value(unit).unwrap();

        if loses_origin {
            trade::city_removed(&mut game, origin);
        } else {
            trade::cancel(&mut game, route);
        }

        assert!(!game.trade_routes.contains(route));
        assert_eq!(
            serde_json::to_value(game.units.get(trader).unwrap()).unwrap(),
            before
        );
        assert!(game.systems.trade.trading_posts.is_empty());
        trade::validate_state(&game).unwrap();
    }
}

#[test]
fn raid_total_war_and_legacy_policy_modifiers_are_scoped_for_trade_plunder() {
    let (mut r, mut g, _, b, u) = fixture(5);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("celestial_navigation".into());
    for i in 1..4 {
        g.board.get_mut(PlotId(i)).unwrap().terrain = Terrain::Coast;
    }
    let id = start(&r, &mut g, u, b);
    let ship = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "galley".into(),
        plot: PlotId(1),
        movement: c6_sim::MovementPoints::from_whole(3),
        hp: 100,
        ..Default::default()
    });
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    configuration_fixture::neutral_government(&mut r, &mut g, PlayerId(1), [0, 0, 0, 2]);
    g.world.era = Era::Modern;
    g.systems
        .environment
        .eras
        .entry(PlayerId(1))
        .or_default()
        .age = c6_sim::environment::Age::Dark;
    let p = g.players.get_mut(PlayerId(1)).unwrap();
    p.policies.clear();
    let before = p.gold.cents();
    for (civic, policies, expected) in [
        ("military_training", &["raid"][..], 5000),
        ("scorched_earth", &["total_war"][..], 7500),
        (
            "scorched_earth",
            &["total_war", "letters_of_marque"][..],
            12500,
        ),
    ] {
        let mut game = g.clone();
        let actor = PlayerId(1);
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert(civic.into());
        let tile_baseline = c6_sim::tactics::scaled_pillage_amount(&r, &game, actor, 50);
        game.players
            .get_mut(actor)
            .unwrap()
            .policies
            .extend(policies.iter().map(|key| (*key).into()));
        assert_eq!(
            c6_sim::tactics::scaled_pillage_amount(&r, &game, actor, 50),
            tile_baseline * 3 / 2
        );
        trade::validate_plunder(&r, &game, actor, ship, id).unwrap();
        trade::plunder(&r, &mut game, actor, ship, id);
        assert_eq!(
            game.players.get(actor).unwrap().gold.cents() - before,
            expected
        );
    }

    r.policies.get_mut("raid").unwrap().effects = serde_json::from_str(
        r#"[
            {"PillageYieldPercent":{"percent":-100,"trade_routes":false}},
            {"PillageYieldPercent":{"percent":12,"trade_routes":true}},
            {"TradePlunderYieldPercent":13}
        ]"#,
    )
    .unwrap();
    let p = g.players.get_mut(PlayerId(1)).unwrap();
    p.civics.insert("military_training".into());
    p.policies.insert("raid".into());
    for (negative_modifier, expected) in [(false, 6200), (true, 5000)] {
        let mut game = g.clone();
        if negative_modifier {
            r.policies
                .get_mut("raid")
                .unwrap()
                .effects
                .push(PolicyEffect::TradePlunderYieldPercent(-500));
        }
        trade::validate_plunder(&r, &game, PlayerId(1), ship, id).unwrap();
        trade::plunder(&r, &mut game, PlayerId(1), ship, id);
        assert_eq!(
            game.players.get(PlayerId(1)).unwrap().gold.cents() - before,
            expected
        );
    }
}
fn suzerain(g: &mut Game, key: &str) -> PlayerId {
    let id = g.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        name: key.into(),
        ..Default::default()
    });
    g.systems.diplomacy.city_states.insert(
        id,
        c6_sim::diplomacy::CityState {
            identity: c6_sim::diplomacy::CityStateIdentity::Other(key.into()),
            category: c6_sim::diplomacy::CityStateCategory::Trade,
            quests: Default::default(),
        },
    );
    g.players.get_mut(PlayerId(0)).unwrap().envoys.insert(id, 3);
    id
}
#[test]
fn venice_grants_gold_for_each_revealed_destination_luxury_plot() {
    let (mut rules, mut game, _, domestic, trader) = fixture(11);
    let (owner, foreign_owner) = (PlayerId(0), PlayerId(1));
    let foreign = city(&mut game, foreign_owner, PlotId(5));
    rules.resources.get_mut("silk").unwrap().reveal_technology = Some("mining".into());
    game.players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("mining".into());

    for (destination, plot, resource) in [
        (foreign, PlotId(5), "diamonds"),
        (foreign, PlotId(4), "diamonds"),
        (foreign, PlotId(6), "silk"),
        (foreign, PlotId(7), "wheat"),
        (foreign, PlotId(1), "diamonds"), // Beyond the city's radius.
        (domestic, PlotId(10), "diamonds"),
    ] {
        let city = game.cities.get_mut(destination).unwrap();
        city.territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(city.owner);
        tile.resource = Some(resource.into());
    }
    let unassigned = game.board.get_mut(PlotId(3)).unwrap();
    unassigned.owner = Some(foreign_owner);
    unassigned.resource = Some("diamonds".into());
    let charted_city = game.board.get(PlotId(5)).unwrap().clone();
    game.players
        .get_mut(owner)
        .unwrap()
        .known_plots
        .insert(PlotId(5), charted_city);

    let gold = |game: &Game, destination| {
        trade::preview(&rules, game, owner, trader, destination)
            .unwrap()
            .yields
            .gold
    };
    let foreign_base = gold(&game, foreign);
    let domestic_base = gold(&game, domestic);
    suzerain(&mut game, "venice");
    assert_eq!(gold(&game, foreign) - foreign_base, 200);
    assert_eq!(gold(&game, domestic), domestic_base);

    game.players
        .get_mut(foreign_owner)
        .unwrap()
        .technologies
        .insert("mining".into());
    assert_eq!(gold(&game, foreign) - foreign_base, 300);
}

#[test]
fn mogadishu_protects_traders_from_sea_plunder_and_leaves_land_plunder_available() {
    let (rules, mut game, _, destination, trader) = fixture(5);
    let (owner, enemy) = (PlayerId(0), PlayerId(1));
    game.players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("celestial_navigation".into());
    for index in 1..4 {
        game.board.get_mut(PlotId(index)).unwrap().terrain = Terrain::Coast;
    }
    let route = start(&rules, &mut game, trader, destination);
    let ship = game.units.insert(Unit {
        owner: enemy,
        kind: "galley".into(),
        plot: PlotId(1),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(3),
        ..Default::default()
    });
    game.diplomacy.relation_mut(owner, enemy).at_war = true;
    trade::validate_plunder(&rules, &game, enemy, ship, route).unwrap();
    suzerain(&mut game, "mogadishu");
    assert!(trade::validate_plunder(&rules, &game, enemy, ship, route).is_err());

    let origin_plot = PlotId(0);
    game.units.get_mut(trader).unwrap().plot = origin_plot;
    game.trade_routes.get_mut(route).unwrap().path_index = 0;
    let soldier = game.units.insert(Unit {
        owner: enemy,
        kind: "warrior".into(),
        plot: origin_plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    trade::validate_plunder(&rules, &game, enemy, soldier, route).unwrap();
}

#[test]
fn hunza_trade_bonus_uses_actual_traversal() {
    let (r, mut g, _, b, u) = fixture(11);
    let id = start(&r, &mut g, u, b);
    let base = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).gold;
    suzerain(&mut g, "hunza");
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).gold - base,
        200
    );
    // A valid detour changes traversed distance without changing city coordinates.
    let path = &mut g.trade_routes.get_mut(id).unwrap().path;
    path.splice(
        2..2,
        [
            PlotId(0),
            PlotId(1),
            PlotId(0),
            PlotId(1),
            PlotId(0),
            PlotId(1),
        ],
    );
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).gold - base,
        300
    );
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
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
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
                    production: Production::Unit("warrior".into()),
                },
            )
            .unwrap();
        }
        next_activation(&mut sim, owner);
        sim.game.players.get(owner).unwrap().gold.cents() - opening_gold
    };
    let baseline_gold = settle_gold(baseline.clone());
    assert_eq!(settle_gold(game.clone()) - baseline_gold, 200);

    suzerain(&mut game, "bandar_brunei");
    suzerain(&mut baseline, "bandar_brunei");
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
    player.civilization = "rome".into();
    player.leader = "trajan".into();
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
    const WONDER: &str = "university_of_sankore";
    let (rules, mut game, origin, other_city, trader) = fixture(9);
    let (actor, neighbor) = (PlayerId(0), PlayerId(1));
    let (host_plot, campus_plot, wonder_plot) = (PlotId(4), PlotId(5), PlotId(6));
    let host = city(&mut game, actor, host_plot);
    let campus = game.districts.insert(District {
        city: host,
        kind: DistrictKind::Campus,
        plot: campus_plot,
        buildings: ["library".into(), "university".into()].into(),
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
        .insert("education".into());

    let order = Production::Wonder {
        kind: WONDER.into(),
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
    assert_eq!(game.world.wonders.get(WONDER), Some(&host));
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
        .set_pillaged("university", true);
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
fn legacy_wonder_route_effects_keep_their_individual_addition_order() {
    use WonderEffect::{CityTradeIncoming, CityTradeIncomingDomestic, CityTradeIncomingForeign};

    let (mut rules, mut game, _, host, trader) = fixture(5);
    let route = start(&rules, &mut game, trader, host);
    let science = |science| Yields {
        science,
        ..Yields::ZERO
    };
    for (key, effects) in [
        (
            "alhambra",
            vec![
                CityTradeIncoming(science(i32::MAX)),
                CityTradeIncomingForeign(science(i32::MAX)),
            ],
        ),
        (
            "university_of_sankore",
            vec![
                CityTradeIncomingDomestic(science(100)),
                CityTradeIncoming(science(-200)),
                CityTradeIncomingForeign(science(100)),
                CityTradeIncomingForeign(science(-200)),
            ],
        ),
    ] {
        let definition = rules.wonders.get_mut(key).unwrap();
        definition.effects = effects;
        definition.modifier_rules.clear();
        *definition = serde_json::from_value(serde_json::to_value(&*definition).unwrap()).unwrap();
        game.world.wonders.insert(key.into(), host);
    }
    let outgoing =
        |game: &Game| trade::route_yields(&rules, game, game.trade_routes.get(route).unwrap());
    assert_eq!(outgoing(&game).science, 0);
    assert_eq!(
        trade::incoming_yields(&rules, &game, host),
        science(i32::MAX - 200)
    );

    game.cities.get_mut(host).unwrap().owner = PlayerId(1);
    assert_eq!(outgoing(&game).science, i32::MAX - 200);
    assert_eq!(
        trade::incoming_yields(&rules, &game, host),
        Yields {
            gold: 100,
            ..science(i32::MAX - 200)
        }
    );
}

#[test]
fn wonder_trade_route_modifiers_validate_only_supported_rule_shapes() {
    use RecipientCondition::TradeRoute;
    use TradeRouteCondition::{
        DestinationIsSourceCity, Domestic, International, OriginIsSourceCity,
    };
    use TradeRouteEndpoint::{Destination, Origin};

    let mut rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let source = TradeRoute(DestinationIsSourceCity);
    let origin_source = TradeRoute(OriginIsSourceCity);
    let domestic = TradeRoute(Domestic);
    let international = TradeRoute(International);
    let add_science = Operation::Add(Value::Science(100));
    let add_gold = Operation::Add(Value::Gold(200));
    let route = RecipientKind::TradeRoute;
    let legacy_selector = serde_json::json!({
        "endpoint": "Destination",
        "class": "Luxury",
        "requires_connection": true,
        "radius": null,
    });
    let selector: TradeRouteResourceSelector = serde_json::from_value(legacy_selector).unwrap();
    assert_eq!(selector.connection, TradeRouteResourceConnection::Physical);
    let counted = RecipientKind::TradeRouteOriginPerResource(selector);
    for (recipient, conditions, operation, valid) in [
        (
            RecipientKind::TradeRouteOriginPerDestinationSpecialtyDistrict,
            Vec::new(),
            add_gold,
            false,
        ),
        (route(Destination), vec![source.clone()], add_science, true),
        (
            route(Destination),
            vec![domestic.clone(), source.clone()],
            add_science,
            true,
        ),
        (
            route(Origin),
            vec![source.clone(), international.clone()],
            add_science,
            true,
        ),
        (
            route(Origin),
            vec![source.clone(), domestic.clone()],
            add_science,
            false,
        ),
        (
            route(Destination),
            vec![domestic.clone()],
            add_science,
            false,
        ),
        (
            route(Destination),
            vec![source.clone(), domestic, international.clone()],
            add_science,
            false,
        ),
        (
            route(Destination),
            vec![source.clone()],
            Operation::AddPercent(Value::Science(100)),
            false,
        ),
        (
            route(Destination),
            vec![source.clone()],
            Operation::Add(Value::Housing(1)),
            false,
        ),
        (
            RecipientKind::City,
            vec![source.clone()],
            add_science,
            false,
        ),
        (counted, vec![origin_source.clone()], add_gold, true),
        (
            counted,
            vec![international.clone(), origin_source.clone()],
            add_gold,
            true,
        ),
        (counted, vec![international], add_gold, false),
        (counted, vec![source], add_gold, false),
        (counted, vec![origin_source.clone()], add_science, false),
        (
            counted,
            vec![origin_source.clone()],
            Operation::AddPercent(Value::Gold(200)),
            false,
        ),
        (route(Origin), vec![origin_source], add_gold, false),
    ] {
        rules
            .wonders
            .get_mut("university_of_sankore")
            .unwrap()
            .modifier_rules = vec![c6_sim::modifier::Rule {
            recipient,
            conditions,
            operations: vec![operation],
        }];
        let result = c6_sim::validation::validate_game(&rules, &game);
        if valid {
            result.unwrap();
        } else {
            assert!(result.unwrap_err().contains("Trade Route"));
        }
    }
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
    player.civilization = "norway".into();
    player.leader = "harald_hardrada".into();
    let site_plot = PlotId(1);
    let site = game.districts.insert(District {
        city: origin,
        kind: DistrictKind::HolySite,
        plot: site_plot,
        buildings: ["shrine".into(), "stave_church".into()].into(),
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
        beliefs: ["religious_community".into()].into(),
        ..Default::default()
    });
    game.players.get_mut(neighbor).unwrap().religion = Some(faith);
    let missionary = add_unit(&mut game, neighbor, "missionary", site_plot);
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
    district.buildings.set_pillaged("stave_church", true);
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
    district.buildings.set_pillaged("stave_church", false);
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
    player.civilization = "russia".into();
    player.leader = "peter".into();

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

    let mut legacy_rules = rules.clone();
    let mut legacy_game = game.clone();
    configuration_fixture::neutral_government(
        &mut legacy_rules,
        &mut legacy_game,
        actor,
        [0, 1, 0, 0],
    );
    legacy_game.players.get_mut(actor).unwrap().policies = ["caravansaries".into()].into();
    let legacy_domestic = quote(&legacy_rules, &legacy_game, domestic).gold;
    let legacy_foreign = quote(&legacy_rules, &legacy_game, foreign).gold;
    legacy_rules
        .policies
        .get_mut("caravansaries")
        .unwrap()
        .effects
        .push(PolicyEffect::TradeDestinationDistrictGold(125));
    assert_eq!(
        quote(&legacy_rules, &legacy_game, domestic).gold,
        legacy_domestic + 125
    );
    assert_eq!(
        quote(&legacy_rules, &legacy_game, foreign).gold,
        legacy_foreign + 250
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
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
        let mut sim = Simulator {
            rules: Arc::new(rules.clone()),
            game,
        };
        for city in [origin, domestic] {
            sim.execute(
                actor,
                EngineCommand::SetProduction {
                    city,
                    production: Production::Unit("warrior".into()),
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
fn follower_trade_modifiers_use_authored_rates_and_fall_back_by_channel() {
    use c6_sim::modifier::Rule;
    use c6_sim::ordinary_content::CityCondition;

    let (mut rules, mut game, origin, domestic, trader) = fixture(8);
    let (actor, neighbor) = (PlayerId(0), PlayerId(1));
    let foreign = city(&mut game, neighbor, PlotId(4));
    let foreign_tile = game.board.get(PlotId(4)).unwrap().clone();
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(PlotId(4), foreign_tile);
    for (city, plot) in [(origin, PlotId(1)), (foreign, PlotId(5))] {
        let owner = game.cities.get(city).unwrap().owner;
        let site = game.districts.insert(District {
            city,
            kind: DistrictKind::HolySite,
            plot,
            buildings: ["shrine".into(), "temple".into()].into(),
            ..Default::default()
        });
        let city = game.cities.get_mut(city).unwrap();
        city.districts.push(site);
        city.territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.district = Some(site);
        tile.owner = Some(owner);
    }
    let mut authored = rules.beliefs["religious_community"].modifier_rules.clone();
    assert_eq!(authored.len(), 2);
    for rule in &mut authored {
        let rate = match rule.recipient {
            RecipientKind::TradeRouteOriginPerOperatingDistrict => 125,
            RecipientKind::TradeRouteOriginPerOperatingBuilding => 75,
            _ => panic!("unexpected Religious Community recipient"),
        };
        rule.operations = vec![Operation::Add(Value::Gold(rate))];
        rule.conditions.reverse();
    }
    rules
        .beliefs
        .get_mut("choral_music")
        .unwrap()
        .modifier_rules = authored;
    let legacy_rule = Rule {
        recipient: RecipientKind::City,
        conditions: vec![RecipientCondition::City(CityCondition::Building(
            "shrine".into(),
        ))],
        operations: vec![Operation::Add(Value::Food(50))],
    };
    let definition = rules.beliefs.get_mut("religious_community").unwrap();
    // An older definition can contain city rules without overriding the route channel.
    definition.modifier_rules = vec![legacy_rule];
    *definition = serde_json::from_value(serde_json::to_value(&*definition).unwrap()).unwrap();

    let quoted_gold = |rules: &Ruleset, game: &Game, destination| {
        trade::preview(rules, game, actor, trader, destination)
            .unwrap()
            .yields
            .gold
    };
    let international_base = quoted_gold(&rules, &game, foreign);
    let domestic_base = quoted_gold(&rules, &game, domestic);
    let religion = game.world.religions.insert(Religion {
        founder: neighbor,
        beliefs: ["religious_community".into()].into(),
        ..Default::default()
    });
    game.players.get_mut(neighbor).unwrap().religion = Some(religion);
    let city = game.cities.get_mut(foreign).unwrap();
    city.religious_pressure.insert(religion, 2_000);
    c6_sim::religion::recompute_followers(city);
    assert_eq!(quoted_gold(&rules, &game, foreign), international_base);
    let city = game.cities.get_mut(origin).unwrap();
    city.religious_pressure.insert(religion, 2_000);
    c6_sim::religion::recompute_followers(city);
    assert_eq!(
        quoted_gold(&rules, &game, foreign),
        international_base + 600
    );
    let mut missing = rules.clone();
    missing.beliefs.remove("religious_community");
    assert_eq!(quoted_gold(&missing, &game, foreign), international_base);
    assert_eq!(quoted_gold(&rules, &game, domestic), domestic_base);

    game.world.religions.get_mut(religion).unwrap().beliefs = ["choral_music".into()].into();
    let preview = quoted_gold(&rules, &game, foreign);
    assert_eq!(preview, international_base + 275);
    assert_eq!(quoted_gold(&rules, &game, domestic), domestic_base);
    assert_eq!(c6_sim::religion::city_yields(&rules, &game, origin).gold, 0);

    let route = start(&rules, &mut game, trader, foreign);
    assert_eq!(
        trade::route_yields(&rules, &game, game.trade_routes.get(route).unwrap()).gold,
        preview
    );

    let activate = |rules, mut game: Game| {
        let player = game.players.get_mut(actor).unwrap();
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
        let opening_gold = player.gold.cents();
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        for city in [origin, domestic] {
            sim.execute(
                actor,
                EngineCommand::SetProduction {
                    city,
                    production: Production::Unit("warrior".into()),
                },
            )
            .unwrap();
        }
        next_activation(&mut sim, actor);
        sim.game.players.get(actor).unwrap().gold.cents() - opening_gold
    };
    let with_modifier = activate(rules.clone(), game.clone());
    rules
        .beliefs
        .get_mut("choral_music")
        .unwrap()
        .modifier_rules
        .clear();
    assert_eq!(with_modifier - activate(rules, game), 275);
}

#[test]
fn follower_trade_modifier_validation_requires_a_supported_recipient() {
    use RecipientCondition::{TradeRoute, TradeRouteDistrictFamily};
    use TradeRouteCondition::{DestinationIsSourceCity, Domestic, International};

    let mut rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let rule = rules.beliefs["religious_community"].modifier_rules[0].clone();
    // An uninstalled district family.
    let observatory = rules.districts.remove(DistrictKind::Observatory).unwrap();
    for (index, invalid) in [
        (0, TradeRoute(DestinationIsSourceCity)),
        (1, TradeRoute(Domestic)),
        (2, TradeRouteDistrictFamily(DistrictKind::Observatory)),
    ] {
        let mut invalid_rule = rule.clone();
        invalid_rule.conditions[index] = invalid;
        rules
            .beliefs
            .get_mut("religious_community")
            .unwrap()
            .modifier_rules = vec![invalid_rule];
        let error = c6_sim::validation::validate_game(&rules, &game).unwrap_err();
        assert!(
            error.contains("follower belief Trade Route modifier"),
            "{error}"
        );
    }
    rules
        .districts
        .insert(DistrictKind::Observatory, observatory);
    let mut invalid_rule = rule.clone();
    invalid_rule.operations = vec![Operation::Add(Value::Food(200))];
    rules
        .beliefs
        .get_mut("religious_community")
        .unwrap()
        .modifier_rules = vec![invalid_rule];
    assert!(c6_sim::validation::validate_game(&rules, &game).is_err());

    let mut valid_rule = rule;
    valid_rule.conditions.rotate_left(1);
    assert!(valid_rule.conditions.contains(&TradeRoute(International)));
    rules
        .beliefs
        .get_mut("choral_music")
        .unwrap()
        .modifier_rules = vec![valid_rule];
    rules
        .beliefs
        .get_mut("religious_community")
        .unwrap()
        .modifier_rules
        .clear();
    c6_sim::validation::validate_game(&rules, &game).unwrap();
}

#[test]
fn great_zimbabwe_counts_live_bonus_resources_within_three_hexes_of_its_origin() {
    let (rules, mut game, origin, destination, trader) = fixture(10);
    let (owner, recipient) = (PlayerId(0), PlayerId(1));
    game.board.wrap_x = true;
    let (hub, wonder, cattle) = (PlotId(1), PlotId(2), PlotId(3));
    let (outer, wrapped, neighbor) = (PlotId(6), PlotId(7), PlotId(8));
    for (plot, city, resource) in [
        (hub, origin, None),
        (wonder, origin, None),
        (cattle, origin, Some("cattle")),
        (outer, origin, Some("rice")),
        (wrapped, origin, Some("stone")),
        (neighbor, destination, Some("sheep")),
    ] {
        game.cities.get_mut(city).unwrap().territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.resource = resource.map(Into::into);
    }
    game.board.get_mut(PlotId(0)).unwrap().resource = Some("silk".into());
    let mut commercial_hub = District {
        city: origin,
        kind: DistrictKind::CommercialHub,
        plot: hub,
        ..Default::default()
    };
    commercial_hub.buildings.install("market".into());
    let district = game.districts.insert(commercial_hub);
    let city = game.cities.get_mut(origin).unwrap();
    city.districts.push(district);
    game.board.get_mut(hub).unwrap().district = Some(district);
    let player = game.players.get_mut(owner).unwrap();
    player.technologies.insert("banking".into());

    let order = Production::Wonder {
        kind: "great_zimbabwe".into(),
        plot: wonder,
        layout: Default::default(),
    };
    let quote = |game: &Game| {
        trade::preview(&rules, game, owner, trader, destination)
            .unwrap()
            .yields
            .gold
    };
    c6_sim::production::select(&rules, &mut game, origin, order.clone()).unwrap();
    assert_eq!(quote(&game), 0);
    let cost = c6_sim::query::production_cost_in_city(&rules, &game, origin, &order).unwrap();
    c6_sim::production::add(&rules, &mut game, origin, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &rules,
        &mut game,
        origin,
        &mut Vec::new()
    ));
    assert_eq!(quote(&game), 400);

    let city_gold = |game: &Game| c6_sim::query::city_yields(&rules, game, origin).gold;
    let before = city_gold(&game);
    let id = start(&rules, &mut game, trader, destination);
    let route_gold =
        |game: &Game| trade::route_yields(&rules, game, game.trade_routes.get(id).unwrap()).gold;
    assert_eq!(route_gold(&game), 400);
    assert_eq!(city_gold(&game), before + 400);
    game.board.get_mut(wrapped).unwrap().resource = None;
    assert_eq!(route_gold(&game), 200);
    assert_eq!(city_gold(&game), before + 200);

    c6_sim::engine::transfer_city(&rules, &mut game, origin, recipient).unwrap();
    assert!(!game.trade_routes.contains(id));
    let new_trader = add_unit(&mut game, recipient, "trader", PlotId(0));
    game.units.get_mut(trader).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    assert_eq!(
        trade::preview(&rules, &game, recipient, new_trader, destination)
            .unwrap()
            .yields
            .gold,
        500
    );
    assert_eq!(
        trade::preview(&rules, &game, owner, trader, origin)
            .unwrap()
            .yields
            .gold,
        600
    );
}

#[test]
fn torre_de_belem_counts_live_connected_luxury_deposits_at_foreign_destinations() {
    let (rules, mut game, origin, domestic, trader) = fixture(10);
    let (actor, neighbor) = (PlayerId(0), PlayerId(1));
    let center = PlotId(5);
    let foreign = city(&mut game, neighbor, center);
    let remembered = game.board.get(center).unwrap().clone();
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(center, remembered);

    for (plot, owner, assigned, resource, improvement) in [
        (2, actor, Some(foreign), "silk", Some("plantation")),
        (3, neighbor, None, "silk", Some("plantation")),
        (4, neighbor, Some(foreign), "silk", Some("plantation")),
        (5, neighbor, Some(foreign), "silk", None),
        (6, neighbor, Some(foreign), "silk", None),
        (7, neighbor, Some(foreign), "cattle", Some("pasture")),
        (9, actor, Some(domestic), "silk", None),
    ] {
        let plot = PlotId(plot);
        if let Some(city) = assigned {
            game.cities.get_mut(city).unwrap().territory.insert(plot);
        }
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.resource = Some(resource.into());
        tile.improvement = improvement.map(|kind| Improvement {
            kind: kind.into(),
            pillaged: false,
        });
    }
    let quote = |game: &Game, destination| {
        trade::preview(&rules, game, actor, trader, destination)
            .unwrap()
            .yields
            .gold
    };
    let wonder = "torre_de_belem";
    let foreign_base = quote(&game, foreign);
    let domestic_base = quote(&game, domestic);
    game.world.wonders.insert(wonder.into(), foreign);
    assert_eq!(quote(&game, foreign), foreign_base);

    game.world.wonders.insert(wonder.into(), origin);
    assert_eq!(quote(&game, domestic), domestic_base);
    assert_eq!(quote(&game, foreign), foreign_base + 400);

    let id = start(&rules, &mut game, trader, foreign);
    let route_gold =
        |game: &Game| trade::route_yields(&rules, game, game.trade_routes.get(id).unwrap()).gold;
    assert_eq!(route_gold(&game), foreign_base + 400);
    game.board
        .get_mut(PlotId(4))
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(route_gold(&game), foreign_base + 200);
    game.cities
        .get_mut(foreign)
        .unwrap()
        .territory
        .remove(&center);
    assert_eq!(route_gold(&game), foreign_base);
}

#[test]
fn market_economy_counts_live_connected_luxury_and_strategic_deposits() {
    const POLICY: &str = "market_economy";
    let (mut rules, mut game, origin, domestic, trader) = fixture(10);
    let (actor, neighbor) = (PlayerId(0), PlayerId(1));
    let foreign = city(&mut game, neighbor, PlotId(5));
    for (id, owner, assigned, resource, improvement) in [
        (1, actor, Some(foreign), "silk", Some("plantation")),
        (2, neighbor, None, "silk", Some("plantation")),
        (3, neighbor, Some(foreign), "iron", None),
        (4, neighbor, Some(foreign), "silk", Some("plantation")),
        (5, neighbor, Some(foreign), "silk", None),
        (6, neighbor, Some(foreign), "silk", None),
        (7, neighbor, Some(foreign), "horses", Some("pasture")),
        (8, neighbor, Some(foreign), "cattle", Some("pasture")),
        (9, actor, Some(domestic), "silk", None),
    ] {
        let plot = PlotId(id);
        if let Some(city) = assigned {
            game.cities.get_mut(city).unwrap().territory.insert(plot);
        }
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.resource = Some(resource.into());
        tile.improvement = improvement.map(|kind| Improvement {
            kind: kind.into(),
            pillaged: false,
        });
    }
    let remembered = game.board.get(PlotId(5)).unwrap().clone();
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(PlotId(5), remembered);
    let reserved = PlotId(3);
    game.board.get_mut(reserved).unwrap().terrain = Terrain::Desert;
    game.players
        .get_mut(neighbor)
        .unwrap()
        .technologies
        .extend(["masonry".into(), "animal_husbandry".into()]);
    c6_sim::production::select(
        &rules,
        &mut game,
        foreign,
        Production::Wonder {
            kind: "pyramids".into(),
            plot: reserved,
            layout: Default::default(),
        },
    )
    .unwrap();

    configuration_fixture::neutral_government(&mut rules, &mut game, actor, [0, 1, 0, 0]);
    let player = game.players.get_mut(actor).unwrap();
    player.policies.clear();
    player.civics.insert("capitalism".into());
    let quote = |rules: &Ruleset, game: &Game, destination| {
        trade::preview(rules, game, actor, trader, destination)
            .unwrap()
            .yields
    };
    let base_foreign = quote(&rules, &game, foreign);
    let base_domestic = quote(&rules, &game, domestic);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    configuration_fixture::select(&mut sim, actor, &[POLICY]);
    let Simulator { rules, mut game } = sim;
    let expected = base_foreign
        + Yields {
            gold: 300,
            science: 200,
            culture: 200,
            ..Yields::ZERO
        };
    assert_eq!(quote(&rules, &game, domestic), base_domestic);
    assert_eq!(quote(&rules, &game, foreign), expected);

    game.players
        .get_mut(neighbor)
        .unwrap()
        .technologies
        .insert("bronze_working".into());
    let expected = Yields {
        gold: expected.gold + 100,
        ..expected
    };
    assert_eq!(quote(&rules, &game, foreign), expected);
    let before_route = c6_sim::query::city_yields(&rules, &game, origin);
    let route = start(&rules, &mut game, trader, foreign);
    let outgoing =
        |game: &Game| trade::route_yields(&rules, game, game.trade_routes.get(route).unwrap());
    assert_eq!(outgoing(&game), expected);
    assert_eq!(
        c6_sim::query::city_yields(&rules, &game, origin) - before_route,
        expected
    );

    game.board
        .get_mut(PlotId(4))
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(outgoing(&game).gold, expected.gold - 100);
}

#[test]
fn market_economy_preserves_legacy_resource_gold_and_policy_effect_order() {
    const POLICY: &str = "market_economy";
    let (mut rules, mut game, _, _, trader) = fixture(6);
    let (actor, neighbor) = (PlayerId(0), PlayerId(1));
    let destination = city(&mut game, neighbor, PlotId(4));
    for (id, resource) in [(3, "iron"), (4, "silk")] {
        let plot = PlotId(id);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(neighbor);
        tile.resource = Some(resource.into());
        game.cities
            .get_mut(destination)
            .unwrap()
            .territory
            .insert(plot);
    }
    let campus = game.districts.insert(District {
        city: destination,
        kind: DistrictKind::Campus,
        plot: PlotId(3),
        ..Default::default()
    });
    game.board.get_mut(PlotId(3)).unwrap().district = Some(campus);
    game.cities
        .get_mut(destination)
        .unwrap()
        .districts
        .push(campus);
    let remembered = game.board.get(PlotId(4)).unwrap().clone();
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(PlotId(4), remembered);
    configuration_fixture::neutral_government(&mut rules, &mut game, actor, [0, 1, 0, 0]);
    let player = game.players.get_mut(actor).unwrap();
    player.policies = [POLICY.into()].into();
    player.civics.insert("capitalism".into());

    let mut definition = rules.policies[POLICY].clone();
    let PolicyEffect::TradeResourceModifier(rule) = &mut definition.effects[1] else {
        panic!("Market Economy uses a counted resource rule");
    };
    let RecipientKind::TradeRouteOriginPerResource(selector) = rule.recipient else {
        panic!("Market Economy pays its origin per resource deposit");
    };
    assert_eq!(selector.class, TradeRouteResourceClass::LuxuryOrStrategic);
    rule.operations = vec![Operation::Add(Value::Gold(i32::MAX))];
    let definition: c6_sim::rules::PolicyDef =
        serde_json::from_value(serde_json::to_value(definition).unwrap()).unwrap();
    let mut legacy = definition.clone();
    legacy.effects[1] = serde_json::from_str(r#"{"TradeResourceGold":2147483647}"#).unwrap();
    let route = start(&rules, &mut game, trader, destination);
    let quote = |rules: &Ruleset| {
        trade::route_yields(rules, &game, game.trade_routes.get(route).unwrap()).gold
    };
    for definition in [definition, legacy] {
        for (district_gold, expected) in [(-70, i32::MAX - 70), (70, i32::MAX)] {
            let mut definition = definition.clone();
            definition
                .effects
                .push(PolicyEffect::TradeDestinationDistrictGold(district_gold));
            rules.policies.insert(POLICY.into(), definition);
            assert_eq!(quote(&rules), expected);
        }
    }
}

#[test]
fn market_economy_rule_validation_checks_route_conditions_and_additive_gold() {
    const POLICY: &str = "market_economy";
    let mut rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let definition = rules.policies.get_mut(POLICY).unwrap();
    let PolicyEffect::TradeResourceModifier(stock) = &definition.effects[1] else {
        panic!("Market Economy uses a counted resource rule");
    };
    let stock = stock.clone();
    for rule in [
        c6_sim::modifier::Rule {
            recipient: RecipientKind::TradeRoute(TradeRouteEndpoint::Origin),
            ..stock.clone()
        },
        c6_sim::modifier::Rule {
            conditions: vec![RecipientCondition::TradeRoute(
                TradeRouteCondition::OriginIsSourceCity,
            )],
            ..stock.clone()
        },
        c6_sim::modifier::Rule {
            operations: vec![Operation::AddPercent(Value::Gold(100))],
            ..stock
        },
    ] {
        rules.policies.get_mut(POLICY).unwrap().effects[1] =
            PolicyEffect::TradeResourceModifier(rule);
        assert!(
            c6_sim::validation::validate_game(&rules, &game)
                .unwrap_err()
                .contains("invalid policy effect: market_economy")
        );
    }
}

#[test]
fn counted_wonder_trade_gold_preserves_legacy_serialization_and_saturated_order() {
    use WonderEffect::{
        CityTradeGoldPerBonus, CityTradeGoldPerDestinationLuxury, CityTradeIncomingForeign,
    };

    let (mut rules, mut game, origin, domestic, trader) = fixture(6);
    let (actor, neighbor) = (PlayerId(0), PlayerId(1));
    let destination_plot = PlotId(4);
    let destination = city(&mut game, neighbor, destination_plot);
    let destination_tile = game.board.get_mut(destination_plot).unwrap();
    destination_tile.resource = Some("silk".into());
    let remembered = destination_tile.clone();
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(destination_plot, remembered);
    for plot in [PlotId(0), PlotId(1)] {
        game.cities.get_mut(origin).unwrap().territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.resource = Some("cattle".into());
    }
    for (key, amounts) in [
        ("great_zimbabwe", vec![i32::MAX, -5]),
        ("torre_de_belem", vec![-70]),
    ] {
        let definition = rules.wonders.get_mut(key).unwrap();
        let rule = definition
            .modifier_rules
            .iter_mut()
            .find(|rule| {
                matches!(
                    rule.recipient,
                    RecipientKind::TradeRouteOriginPerResource(_)
                )
            })
            .unwrap();
        rule.operations = amounts
            .into_iter()
            .map(|amount| Operation::Add(Value::Gold(amount)))
            .collect();
        game.world.wonders.insert(key.into(), origin);
    }
    game.world.wonders.insert("alhambra".into(), destination);
    rules.wonders.get_mut("alhambra").unwrap().effects = vec![CityTradeIncomingForeign(Yields {
        gold: -80,
        ..Yields::ZERO
    })];

    let mut legacy_rules = rules.clone();
    for (key, effects) in [
        (
            "great_zimbabwe",
            vec![CityTradeGoldPerBonus(i32::MAX), CityTradeGoldPerBonus(-5)],
        ),
        (
            "torre_de_belem",
            vec![CityTradeGoldPerDestinationLuxury(-70)],
        ),
    ] {
        let definition = legacy_rules.wonders.get_mut(key).unwrap();
        definition.modifier_rules.clear();
        definition.effects = effects;
        *definition = serde_json::from_value(serde_json::to_value(&*definition).unwrap()).unwrap();
    }
    let quote = |rules: &Ruleset, game: &Game, destination| {
        trade::preview(rules, game, actor, trader, destination)
            .unwrap()
            .yields
            .gold
    };
    for rules in [&rules, &legacy_rules] {
        assert_eq!(quote(rules, &game, domestic), i32::MAX - 10);
        assert_eq!(quote(rules, &game, destination), i32::MAX - 10 - 70 - 80);
    }

    c6_sim::culture::record_culture(&mut game, neighbor, 10000);
    let pressure = c6_sim::culture::tourist_threshold(&game);
    c6_sim::culture::accrue_tourism(&mut game, actor, neighbor, pressure);
    c6_sim::culture::on_player_turn(&rules, &mut game, actor);
    assert!(c6_sim::culture::culturally_dominates(
        &game, actor, neighbor
    ));
    for rules in [&rules, &legacy_rules] {
        assert_eq!(quote(rules, &game, destination), i32::MAX);
    }
}

#[test]
fn nonstandard_speed_scales_duration_before_round_trip_completion() {
    let (r, mut g, _, b, u) = fixture(5);
    g.systems.environment.speed_percent = 50;
    let id = start(&r, &mut g, u, b);
    assert_eq!(
        trade::remaining_turns(&g, g.trade_routes.get(id).unwrap()),
        15
    );
    for _ in 0..14 {
        advance_trade_turn(&r, &mut g, PlayerId(0));
    }
    assert!(g.trade_routes.contains(id));
    advance_trade_turn(&r, &mut g, PlayerId(0));
    assert!(!g.trade_routes.contains(id));
}

#[test]
fn quick_medieval_routes_scale_base_and_era_turns_separately() {
    let (rules, mut game, _, destination, trader) = fixture(6);
    let actor = PlayerId(0);
    game.world.era = Era::Medieval;
    game.systems.environment.speed_percent = 67;
    for (_, player) in game.players.iter_mut() {
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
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
}

#[test]
fn pillaged_tunnel_interrupts_an_authored_route_and_returns_its_trader() {
    let (mut r, mut g, _, b, u) = fixture(5);
    r.id = "authored_trade".into();
    g.ruleset_id = r.id.clone();
    let tile = g.board.get_mut(PlotId(2)).unwrap();
    tile.terrain = Terrain::Mountain;
    tile.improvement = Some(Improvement {
        kind: "mountain_tunnel".into(),
        pillaged: false,
    });
    let id = start(&r, &mut g, u, b);
    g.board
        .get_mut(PlotId(2))
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    let events = trade::on_player_turn(&r, &mut g, PlayerId(0));
    assert!(!g.trade_routes.contains(id));
    assert_eq!(g.units.get(u).unwrap().plot, PlotId(0));
    assert!(!trade::has_post(&g, b, PlayerId(0)));
    assert!(events.iter().any(|e| e.contains("interrupted")));
}

#[test]
fn stock_route_skips_the_mountain_and_keeps_the_established_tunnel_leg() {
    let (rules, mut game, _, destination, trader) = fixture(7);
    let (actor, neighbor) = (PlayerId(0), PlayerId(1));
    let city = game.cities.get_mut(destination).unwrap();
    city.owner = neighbor;
    city.founder = neighbor;
    game.board.get_mut(city.plot).unwrap().owner = Some(neighbor);
    game.players
        .get_mut(actor)
        .unwrap()
        .cities
        .retain(|&city| city != destination);
    let recipient = game.players.get_mut(neighbor).unwrap();
    recipient.cities.push(destination);
    recipient.capital = Some(destination);
    let source = PlotId(3);
    let tile = game.board.get_mut(source).unwrap();
    tile.owner = Some(actor);
    tile.terrain = Terrain::Mountain;
    let engineer = game.units.insert(Unit {
        owner: actor,
        kind: "military_engineer".into(),
        plot: PlotId(2),
        hp: 100,
        charges: 2,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    let player = game.players.get_mut(actor).unwrap();
    player.units.push(engineer);
    player.technologies.insert("chemistry".into());
    player.known_plots.extend(
        game.board
            .ids()
            .map(|plot| (plot, game.board.get(plot).unwrap().clone())),
    );
    let command = c6_sim::tactics::Command::Engineer {
        unit: engineer,
        work: c6_sim::tactics::EngineerWork::MountainTunnel { plot: source },
    };
    c6_sim::tactics::validate(&rules, &game, actor, &command).unwrap();
    c6_sim::tactics::apply(&rules, &mut game, actor, command);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let route = trade::preview(&rules, &game, actor, trader, destination).unwrap();
    assert_eq!(
        route.path,
        [
            PlotId(0),
            PlotId(1),
            PlotId(2),
            PlotId(4),
            PlotId(5),
            PlotId(6)
        ]
    );
    assert_eq!(route.path_domains, [trade::RouteDomain::Land; 6]);

    let id = start(&rules, &mut game, trader, destination);
    trade::validate_state(&game).unwrap();
    let live = game.trade_routes.get(id).unwrap();
    let jump_gold = trade::route_yields(&rules, &game, live).gold;
    let mut adjacent = live.clone();
    adjacent.path.insert(3, source);
    adjacent.path_domains.insert(3, trade::RouteDomain::Land);
    let adjacent_gold = trade::route_yields(&rules, &game, &adjacent).gold;
    let mut bare_mountain = game.clone();
    bare_mountain.board.get_mut(source).unwrap().improvement = None;
    assert_eq!(
        trade::route_yields(&rules, &bare_mountain, &adjacent).gold,
        adjacent_gold
    );
    assert!(jump_gold > adjacent_gold);
    let mut snapshot = serde_json::to_value(&game).unwrap();
    let mut restored: Game = serde_json::from_value(snapshot.clone()).unwrap();
    advance_trade_turn(&rules, &mut restored, actor);
    advance_trade_turn(&rules, &mut restored, actor);
    assert_eq!(restored.units.get(trader).unwrap().plot, PlotId(4));
    trade::validate_state(&restored).unwrap();

    snapshot["systems"]["trade"]
        .as_object_mut()
        .unwrap()
        .remove("portal_legs");
    let invalid = serde_json::from_value(snapshot).unwrap();
    assert!(trade::validate_state(&invalid).is_err());
    c6_sim::geography::place_wonder(
        &mut game,
        c6_sim::geography::NaturalWonder::MountVesuvius,
        [PlotId(4)].into(),
    )
    .unwrap();
    trade::validate_state(&game).unwrap();
    advance_trade_turn(&rules, &mut game, actor);
    assert_eq!(game.units.get(trader).unwrap().plot, PlotId(2));
    advance_trade_turn(&rules, &mut game, actor);
    assert!(game.trade_routes.contains(id));
    assert_eq!(game.units.get(trader).unwrap().plot, PlotId(4));
    trade::validate_state(&game).unwrap();
}

#[test]
fn stock_tunnel_efficiency_counts_the_origin_and_needs_district_gold() {
    let (rules, mut game, origin, destination, trader) = fixture(18);
    let actor = PlayerId(0);
    c6_sim::engine::transfer_city(&rules, &mut game, destination, PlayerId(1)).unwrap();
    let route = trade::TradeRoute {
        owner: actor,
        origin,
        destination,
        trader,
        path: (0..18).filter(|&plot| plot != 3).map(PlotId).collect(),
        path_domains: vec![trade::RouteDomain::Land; 17],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    };
    assert_eq!(trade::route_yields(&rules, &game, &route).gold, 563);
    game.board.get_mut(PlotId(4)).unwrap().road = RouteTier::Railroad;
    assert_eq!(trade::route_yields(&rules, &game, &route).gold, 600);
    game.board.get_mut(PlotId(4)).unwrap().route_pillaged = true;
    assert_eq!(trade::route_yields(&rules, &game, &route).gold, 563);

    let mut adjacent = route.clone();
    adjacent.path.insert(3, PlotId(3));
    adjacent.path_domains.insert(3, trade::RouteDomain::Land);
    let canal_plot = PlotId(5);
    let canal = game.districts.insert(District {
        city: origin,
        plot: canal_plot,
        kind: DistrictKind::Canal,
        ..Default::default()
    });
    game.cities.get_mut(origin).unwrap().districts.push(canal);
    game.board.get_mut(canal_plot).unwrap().district = Some(canal);
    assert_eq!(trade::route_yields(&rules, &game, &adjacent).gold, 549);

    let district = game.districts.insert(District {
        city: destination,
        plot: PlotId(7),
        kind: DistrictKind::CommercialHub,
        pillaged: true,
        ..Default::default()
    });
    let city = game.cities.get_mut(destination).unwrap();
    city.districts.push(district);
    city.territory.insert(PlotId(7));
    let tile = game.board.get_mut(PlotId(7)).unwrap();
    tile.district = Some(district);
    tile.owner = Some(city.owner);
    assert_eq!(trade::route_yields(&rules, &game, &adjacent).gold, 1099);

    game.cities.get_mut(destination).unwrap().owner = actor;
    assert_eq!(trade::route_yields(&rules, &game, &route).gold, 0);
}
#[test]
fn active_route_trader_cannot_be_captured_as_an_idle_civilian() {
    let (r, mut g, _, b, u) = fixture(5);
    start(&r, &mut g, u, b);
    let attacker = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "warrior".into(),
        plot: PlotId(2),
        movement: c6_sim::MovementPoints::from_whole(2),
        hp: 100,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(1)).unwrap().units.push(attacker);
    c6_sim::validation::validate_game(&r, &g).unwrap();
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let before = serde_json::to_value(&g).unwrap();
    assert!(
        c6_sim::tactics::validate(
            &r,
            &g,
            PlayerId(1),
            &c6_sim::tactics::Command::CaptureCivilian {
                unit: attacker,
                target: u
            }
        )
        .is_err()
    );
    assert_eq!(before, serde_json::to_value(&g).unwrap());
    assert_eq!(g.units.get(u).unwrap().owner, PlayerId(0));
    c6_sim::validation::validate_game(&r, &g).unwrap();
}
#[test]
fn destruction_hook_ends_contract_without_creating_or_recalling_a_unit() {
    let (r, mut g, _, b, u) = fixture(5);
    let id = start(&r, &mut g, u, b);
    trade::unit_removed(&mut g, u);
    assert!(!g.trade_routes.contains(id));
    assert_eq!(g.units.get(u).unwrap().plot, PlotId(1));
    g.units.remove(u);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .retain(|id| *id != u);
    trade::validate_state(&g).unwrap();
    assert!(!trade::has_post(&g, b, PlayerId(0)));
}
#[test]
fn origin_transfer_preserves_idle_trader_and_spends_its_turn() {
    let (r, mut g, a, b, u) = fixture(5);
    let command = Command::ChangeOrigin { trader: u, city: b };
    trade::validate(&r, &g, PlayerId(0), &command).unwrap();
    trade::apply(&r, &mut g, PlayerId(0), command);
    assert_eq!(g.units.get(u).unwrap().plot, g.cities.get(b).unwrap().plot);
    assert_eq!(
        g.units.get(u).unwrap().movement,
        c6_sim::MovementPoints::from_whole(0)
    );
    assert!(g.trade_routes.is_empty());
    assert!(
        trade::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Establish {
                trader: u,
                destination: a
            }
        )
        .is_err()
    );
    c6_sim::validation::validate_game(&r, &g).unwrap();
}

fn trade_order(order: Command) -> EngineCommand {
    EngineCommand::System(SystemCommand::Trade(order))
}

fn add_unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let unit = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}

#[test]
fn trader_uses_trade_orders_instead_of_surface_movement_or_an_escort() {
    let (rules, mut game, origin, destination, trader) = fixture(5);
    let actor = PlayerId(0);
    let start = game.cities.get(origin).unwrap().plot;
    let to = PlotId(1);
    let warrior = add_unit(&mut game, actor, "warrior", start);
    let builder = add_unit(&mut game, actor, "builder", to);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let invalid = [
        EngineCommand::MoveUnit { unit: trader, to },
        EngineCommand::MoveTo {
            unit: trader,
            destination: to,
        },
        EngineCommand::AutomateExploration { unit: trader },
        EngineCommand::System(SystemCommand::Tactics(
            c6_sim::tactics::Command::LinkEscort {
                military: warrior,
                civilian: trader,
            },
        )),
    ];
    for cmd in invalid {
        assert!(!sim.player_view().unwrap().allows(&cmd).unwrap(), "{cmd:?}");
        assert!(sim.execute(actor, cmd).is_err());
    }
    assert!(!c6_sim::query::can_enter(&sim.rules, &sim.game, trader, to));
    let view = sim.player_view().unwrap();
    assert!(view.plan_move_to(trader, to).is_none());
    assert_eq!(sim.game.units.get(trader).unwrap().plot, start);
    assert!(view.trade_options(trader).contains(&Command::Establish {
        trader,
        destination,
    }));

    let enter = EngineCommand::MoveUnit {
        unit: builder,
        to: start,
    };
    assert!(sim.player_view().unwrap().allows(&enter).unwrap());
    sim.execute(actor, enter).unwrap();
    assert_eq!(sim.game.units.get(builder).unwrap().plot, start);
    let disband = EngineCommand::DisbandUnit { unit: trader };
    assert!(sim.player_view().unwrap().allows(&disband).unwrap());
    sim.execute(actor, disband).unwrap();
    assert!(!sim.game.units.contains(trader));
}

#[test]
fn trader_outside_an_owned_city_can_transfer_but_cannot_establish() {
    let (rules, mut game, origin, destination, trader) = fixture(5);
    let actor = PlayerId(0);
    let to = PlotId(1);
    game.board.get_mut(to).unwrap().terrain = Terrain::Coast;
    let unit = game.units.get_mut(trader).unwrap();
    unit.plot = to;
    unit.embarked = true;
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let establish = trade_order(Command::Establish {
        trader,
        destination,
    });
    assert!(!sim.player_view().unwrap().allows(&establish).unwrap());
    assert!(sim.execute(actor, establish).is_err());
    for city in [origin, destination] {
        assert!(
            sim.player_view()
                .unwrap()
                .trade_options(trader)
                .contains(&Command::ChangeOrigin { trader, city })
        );
    }
    assert!(
        !sim.player_view()
            .unwrap()
            .allows(&trade_order(Command::ChangeOrigin {
                trader,
                city: CityId(u32::MAX),
            }))
            .unwrap()
    );
    sim.execute(
        actor,
        trade_order(Command::ChangeOrigin {
            trader,
            city: destination,
        }),
    )
    .unwrap();
    let unit = sim.game.units.get(trader).unwrap();
    assert_eq!(unit.plot, sim.game.cities.get(destination).unwrap().plot);
    assert!(!unit.embarked);
    assert!(unit.movement.is_empty());
    assert!(sim.game.trade_routes.is_empty());
}

#[test]
fn stock_idle_trader_is_recalled_when_its_city_changes_owner_or_is_razed() {
    let (rules, mut game, home, lost, trader) = fixture(5);
    let actor = PlayerId(0);
    let recipient = PlayerId(1);
    let lost_plot = game.cities.get(lost).unwrap().plot;
    game.units.get_mut(trader).unwrap().plot = lost_plot;
    let mut transferred = game.clone();
    c6_sim::engine::transfer_city(&rules, &mut transferred, lost, recipient).unwrap();
    let rules = Arc::new(rules);
    let mut razing = Simulator {
        rules: rules.clone(),
        game,
    };
    razing.game.cities.get_mut(lost).unwrap().founder = recipient;
    razing.game.systems.pending_captures.insert(
        lost,
        PendingCapture {
            captor: actor,
            previous_owner: recipient,
        },
    );
    razing
        .execute(
            actor,
            EngineCommand::System(SystemCommand::ResolveCapturedCity {
                city: lost,
                disposition: CaptureDisposition::Raze,
            }),
        )
        .unwrap();
    assert!(!razing.game.cities.contains(lost));
    for game in [transferred, razing.game] {
        let sim = Simulator::new(rules.clone(), game).unwrap();
        let unit = sim.game.units.get(trader).unwrap();
        assert_eq!(unit.plot, sim.game.cities.get(home).unwrap().plot);
        assert!(unit.movement.is_empty());
        let unavailable = trade_order(Command::ChangeOrigin { trader, city: lost });
        assert!(!sim.player_view().unwrap().allows(&unavailable).unwrap());
    }
}

#[test]
fn trained_and_purchased_traders_deploy_in_the_city_center_with_a_civilian() {
    use c6_sim::engine::{self, Currency};

    let (rules, mut game, city, _, trader) = fixture(5);
    let actor = PlayerId(0);
    let plot = game.cities.get(city).unwrap().plot;
    game.players.get_mut(actor).unwrap().gold.set_cents(100_000);
    let builder = add_unit(&mut game, actor, "builder", plot);
    let rules = Arc::new(rules);
    let mut purchased = Simulator::new(rules.clone(), game).unwrap();
    purchased
        .execute(actor, EngineCommand::DisbandUnit { unit: trader })
        .unwrap();
    let mut trained = Simulator::new(rules.clone(), purchased.game.clone()).unwrap();
    let item = Production::Unit("trader".into());
    trained
        .execute(
            actor,
            EngineCommand::SetProduction {
                city,
                production: item.clone(),
            },
        )
        .unwrap();
    let cost = c6_sim::query::production_cost_in_city(&rules, &trained.game, city, &item).unwrap();
    c6_sim::production::add(&rules, &mut trained.game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &rules,
        &mut trained.game,
        city,
        &mut vec![],
    ));

    let purchase = EngineCommand::Purchase {
        city,
        item,
        currency: Currency::Gold,
    };
    assert!(purchased.player_view().unwrap().allows(&purchase).unwrap());
    purchased.execute(actor, purchase.clone()).unwrap();
    assert!(!purchased.player_view().unwrap().allows(&purchase).unwrap());
    assert!(purchased.execute(actor, purchase).is_err());
    for sim in [trained, purchased] {
        assert_eq!(sim.game.units.get(builder).unwrap().plot, plot);
        let traders: Vec<_> = sim
            .game
            .units
            .iter()
            .filter_map(|(_, u)| (u.kind == "trader").then_some(u.plot))
            .collect();
        assert_eq!(traders, [plot]);
    }
}
